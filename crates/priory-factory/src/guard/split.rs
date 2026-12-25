//! The character-level reader that splits a script into words and commands.

use super::{
    LITERAL, OPAQUE, PRINTED, SCOPE, SET, SHELLS, STDIN, TARGET, TEXT, VARIABLE, WRITES,
    assignment, body_expands, parse, printed, substitutions, unwrap,
};

pub(super) enum Redirect {
    Read,
    Write,
}

/// One pass over a script: words, the commands they form, and the scripts nested in it.
pub(super) struct Split<'a> {
    pub(super) chars: Vec<char>,
    pub(super) at: usize,
    pub(super) depth: usize,
    pub(super) word: Option<String>,
    pub(super) words: Vec<String>,
    /// Heredocs whose bodies start at the next newline: the delimiter, whether `<<-` strips tabs,
    /// and whether the delimiter was quoted, which keeps the body from expanding.
    pub(super) heredocs: Vec<(String, bool, bool)>,
    /// The next word is a redirection's target, not an argument.
    pub(super) redirect: Option<Redirect>,
    /// A command on this line is a shell reading its script from stdin, as from a heredoc.
    pub(super) stdin_shell: bool,
    /// The next word is a here-string, which a shell would read as its script.
    pub(super) herestring: bool,
    /// Here-strings and the text `echo` or `printf` pipes into this command: a shell's script.
    pub(super) stdin: Vec<String>,
    /// The note the current word needs for an expansion it holds: `OPAQUE` or `VARIABLE`.
    pub(super) expansion: Option<&'static str>,
    /// The current command's words that expand, each with its note.
    pub(super) expanding: Vec<(&'static str, String)>,
    /// The files the current command's redirections write, and each target as written.
    pub(super) writes: Vec<(String, String)>,
    /// The current command reads stdin from a redirection, a heredoc, a here-string or a pipe.
    pub(super) reads_stdin: bool,
    pub(super) found: &'a mut Vec<Vec<String>>,
}

impl Split<'_> {
    pub(super) fn peek(&self, offset: usize) -> Option<char> {
        self.chars.get(self.at + offset).copied()
    }

    fn push(&mut self, c: char) {
        self.word.get_or_insert_default().push(c);
    }

    fn end_word(&mut self) {
        let expansion = self.expansion.take();
        if let Some(word) = self.word.take() {
            if let Some(redirect) = self.redirect.take() {
                if matches!(redirect, Redirect::Write) {
                    let path = expansion.map_or(word.clone(), |_| String::new());
                    self.writes.push((path, word));
                }
                return;
            }
            self.expanding
                .extend(expansion.map(|note| (note, word.clone())));
            if std::mem::take(&mut self.herestring) {
                self.found.push(vec![TEXT.to_owned(), word.clone()]);
                self.stdin.push(word);
                return;
            }
            self.words.push(word);
        }
    }

    fn end_command(&mut self) {
        self.end_word();
        let words = std::mem::take(&mut self.words);
        let reads_stdin = std::mem::take(&mut self.reads_stdin);
        self.note_writes(&words);
        for (note, word) in std::mem::take(&mut self.expanding) {
            self.found.push(vec![note.to_owned(), word]);
        }
        if words.is_empty() {
            return;
        }
        let lasts = words.iter().all(|word| assignment(word));
        for word in words.iter().take_while(|word| assignment(word)) {
            let mut text = vec![TEXT.to_owned(), word.clone()];
            text.extend(lasts.then(|| SET.to_owned()));
            self.found.push(text);
        }
        if !matches!(words[0].as_str(), "cd" | "pushd") {
            self.scope();
        }
        if reads_stdin {
            self.found.push(vec![STDIN.to_owned()]);
        }
        let before = self.found.len();
        unwrap(&words, self.depth, self.found);
        let shell = self.found[before..].iter().any(|command| {
            SHELLS.contains(&command[0].as_str())
                && command[1..].iter().all(|arg| arg.starts_with('-'))
        });
        self.stdin_shell |= shell;
        for script in std::mem::take(&mut self.stdin) {
            if shell {
                parse(&script, self.depth + 1, self.found);
            }
        }
    }

    /// Ends a command whose output a single `|` pipes into the next, keeping what `echo` or
    /// `printf` prints for it.
    fn end_piped(&mut self) {
        self.end_word();
        // The guard does not format: it reads the format and the arguments joined as scripts.
        let printed = match self.words.split_first() {
            Some((program, args)) if program.ends_with("echo") => {
                let options = args.iter().take_while(|arg| arg.starts_with('-')).count();
                vec![args[options..].join(" ")]
            }
            Some((program, [format, args @ ..])) if program.ends_with("printf") => {
                vec![format.clone(), args.join(" ")]
            }
            _ => Vec::new(),
        };
        self.end_command();
        self.stdin.extend(printed);
        self.reads_stdin = true;
    }

    fn scope(&mut self) {
        self.found.push(vec![SCOPE.to_owned()]);
    }

    /// Notes the files the command `words` writes: the call holds what a literal `echo`, `printf`
    /// or `cat` of a heredoc prints.
    fn note_writes(&mut self, words: &[String]) {
        let literal = match words.first().map(String::as_str) {
            Some("echo" | "printf") => self.expanding.is_empty(),
            Some("cat") => words.len() == 1 && !self.heredocs.is_empty(),
            _ => false,
        };
        for (path, target) in std::mem::take(&mut self.writes) {
            let expanded = path.is_empty();
            let mut note = vec![WRITES.to_owned(), path];
            note.extend(literal.then(|| LITERAL.to_owned()));
            self.found.push(note);
            if expanded {
                self.found.push(vec![TARGET.to_owned(), target]);
            }
        }
    }

    /// Notes that the current word expands, as the `$` just read makes it.
    fn expands(&mut self) {
        let name = |c: char| c.is_ascii_alphanumeric() || "_{@*?!#$-[".contains(c);
        if self.peek(0).is_some_and(name) {
            self.expansion.get_or_insert(VARIABLE);
        }
    }

    fn nested(&mut self, script: &str) {
        let before = self.found.len();
        self.scope();
        parse(script, self.depth + 1, self.found);
        match printed(&self.found[before..]) {
            Some(files) => self
                .found
                .push(std::iter::once(PRINTED.to_owned()).chain(files).collect()),
            None => self.expansion = Some(OPAQUE),
        }
        // The substitution's output is unknown, but it is part of a word.
        self.word.get_or_insert_default();
    }

    pub(super) fn run(&mut self) {
        while let Some(c) = self.peek(0) {
            self.at += 1;
            match c {
                '\n' => {
                    self.end_command();
                    self.skip_heredocs();
                }
                ' ' | '\t' | '\r' => self.end_word(),
                // `2>` or `10<`: the number is the redirection's, not an argument.
                '<' | '>'
                    if self.word.as_deref().is_some_and(|word| {
                        !word.is_empty() && word.chars().all(|c| c.is_ascii_digit())
                    }) =>
                {
                    self.word = None;
                    self.redirection(c);
                }
                '#' if self.word.is_none() => {
                    while self.peek(0).is_some_and(|c| c != '\n') {
                        self.at += 1;
                    }
                }
                '|' => {
                    // Before the command it ends, which may be a `cd` in the pipe's own shell.
                    self.scope();
                    let previous = self.at.checked_sub(2).and_then(|at| self.chars.get(at));
                    if self.peek(0) == Some('|') || previous == Some(&'|') {
                        self.end_command();
                    } else {
                        self.end_piped();
                    }
                }
                '&' => {
                    let previous = self.at.checked_sub(2).and_then(|at| self.chars.get(at));
                    if self.peek(0) != Some('&') && previous != Some(&'&') {
                        self.scope();
                    }
                    self.end_command();
                }
                ';' => self.end_command(),
                '(' | ')' => {
                    self.end_command();
                    self.scope();
                }
                '<' | '>' => self.redirection(c),
                '\'' => {
                    let start = self.at;
                    while self.peek(0).is_some_and(|c| c != '\'') {
                        self.at += 1;
                    }
                    let quoted: String = self.chars[start..self.at].iter().collect();
                    self.word.get_or_insert_default().push_str(&quoted);
                    self.at += 1;
                }
                '"' => self.double_quoted(),
                '\\' => match self.peek(0) {
                    Some('\n') => self.at += 1,
                    Some(next) => {
                        self.push(next);
                        self.at += 1;
                    }
                    None => {}
                },
                '`' => {
                    let inner = self.until_backtick();
                    self.nested(&inner);
                }
                '$' if self.peek(0) == Some('(') => {
                    self.at += 1;
                    let inner = self.balanced();
                    self.nested(&inner);
                }
                '$' if self.peek(0) == Some('\'') => {
                    self.at += 1;
                    self.ansi_c_quoted();
                }
                '$' => {
                    self.expands();
                    self.push('$');
                }
                c => self.push(c),
            }
        }
        self.end_command();
    }

    /// The rest of a `$'...'` word, with its backslash escapes decoded.
    fn ansi_c_quoted(&mut self) {
        let word = self.word.get_or_insert_default();
        let start = word.len();
        while let Some(c) = self.peek(0) {
            self.at += 1;
            match c {
                '\'' => {
                    // Bash ends the quote's text at a NUL byte.
                    let word = self.word.get_or_insert_default();
                    if let Some(nul) = word[start..].find('\0') {
                        word.truncate(start + nul);
                    }
                    return;
                }
                '\\' => {
                    let Some(next) = self.peek(0) else {
                        return;
                    };
                    self.at += 1;
                    let (radix, digits) = match next {
                        'x' => (16, 2),
                        '0'..='7' => {
                            self.at -= 1;
                            (8, 3)
                        }
                        _ => (0, 0),
                    };
                    if radix != 0 {
                        let start = self.at;
                        while self.at - start < digits
                            && self.peek(0).is_some_and(|c| c.is_digit(radix))
                        {
                            self.at += 1;
                        }
                        let code: String = self.chars[start..self.at].iter().collect();
                        // Bash keeps the low byte of a value past 255, as `\547` is `g`.
                        if let Ok(value) = u32::from_str_radix(&code, radix) {
                            self.push(char::from(value as u8));
                        }
                        continue;
                    }
                    self.push(match next {
                        'n' => '\n',
                        't' => '\t',
                        'r' => '\r',
                        next => next,
                    });
                }
                c => self.push(c),
            }
        }
    }

    fn redirection(&mut self, c: char) {
        self.end_word();
        if self.peek(0) == Some('(') {
            self.at += 1;
            let inner = self.balanced();
            self.nested(&inner);
            return;
        }
        if c == '<' && self.peek(0) == Some('<') && self.peek(1) != Some('<') {
            self.at += 1;
            let heredoc = self.heredoc();
            self.heredocs.push(heredoc);
            self.reads_stdin = true;
            return;
        }
        if c == '<' && self.peek(0) == Some('<') {
            self.at += 2;
            self.herestring = true;
            self.reads_stdin = true;
            return;
        }
        let mut writes = c == '>';
        while let Some(next) = self.peek(0).filter(|c| "<>&|".contains(*c)) {
            writes |= next == '>';
            self.at += 1;
        }
        if self.chars[self.at - 1] == '&' {
            while self.peek(0).is_some_and(|c| c.is_ascii_digit() || c == '-') {
                self.at += 1;
            }
            return;
        }
        // A plain `<` reads stdin; `<>` both reads and writes the file.
        self.reads_stdin |= c == '<';
        self.redirect = Some(if writes {
            Redirect::Write
        } else {
            Redirect::Read
        });
    }

    /// Reads the heredoc bodies that start here: as a script when a shell on the line reads its
    /// stdin, else as text whose substitutions run unless the delimiter was quoted.
    fn skip_heredocs(&mut self) {
        let script = std::mem::take(&mut self.stdin_shell);
        for (delimiter, strip, quoted) in std::mem::take(&mut self.heredocs) {
            let body = self.heredoc_body(&delimiter, strip);
            self.found.push(vec![TEXT.to_owned(), body.clone()]);
            if script {
                parse(&body, self.depth + 1, self.found);
            } else if !quoted {
                if body_expands(&body) {
                    self.found.push(vec![OPAQUE.to_owned(), body.clone()]);
                }
                substitutions(&body, self.depth, self.found);
            }
        }
    }

    /// Reads a heredoc's operator after `<<`: its delimiter, whether `<<-` strips tabs, and whether
    /// the delimiter was quoted.
    fn heredoc(&mut self) -> (String, bool, bool) {
        let strip = self.peek(0) == Some('-');
        if strip {
            self.at += 1;
        }
        while self.peek(0).is_some_and(|c| c == ' ' || c == '\t') {
            self.at += 1;
        }
        let mut delimiter = String::new();
        let mut quoted = false;
        while let Some(c) = self.peek(0).filter(|c| !" \t\n;&|()<>".contains(*c)) {
            self.at += 1;
            match c {
                '\'' | '"' => {
                    quoted = true;
                    while let Some(inner) = self.peek(0) {
                        self.at += 1;
                        if inner == c {
                            break;
                        }
                        delimiter.push(inner);
                    }
                }
                '\\' => {
                    quoted = true;
                    if let Some(escaped) = self.peek(0) {
                        delimiter.push(escaped);
                        self.at += 1;
                    }
                }
                c => delimiter.push(c),
            }
        }
        (delimiter, strip, quoted)
    }

    /// Reads a heredoc's body lines up to and past its delimiter line.
    fn heredoc_body(&mut self, delimiter: &str, strip: bool) -> String {
        let mut body = String::new();
        while self.at < self.chars.len() {
            let end = self.chars[self.at..]
                .iter()
                .position(|&c| c == '\n')
                .map_or(self.chars.len(), |end| self.at + end);
            let line: String = self.chars[self.at..end].iter().collect();
            self.at = (end + 1).min(self.chars.len());
            let line = if strip {
                line.trim_start_matches('\t')
            } else {
                &line
            };
            if line == delimiter {
                break;
            }
            body.push_str(line);
            body.push('\n');
        }
        body
    }

    fn double_quoted(&mut self) {
        self.word.get_or_insert_default();
        while let Some(c) = self.peek(0) {
            self.at += 1;
            match c {
                '"' => return,
                '\\' => {
                    if let Some(next) = self.peek(0) {
                        if !"\"\\$`\n".contains(next) {
                            self.push('\\');
                        }
                        if next != '\n' {
                            self.push(next);
                        }
                        self.at += 1;
                    }
                }
                '`' => {
                    let inner = self.until_backtick();
                    self.nested(&inner);
                }
                '$' if self.peek(0) == Some('(') => {
                    self.at += 1;
                    let inner = self.balanced();
                    self.nested(&inner);
                }
                '$' => {
                    self.expands();
                    self.push('$');
                }
                c => self.push(c),
            }
        }
    }

    pub(super) fn until_backtick(&mut self) -> String {
        let mut inner = String::new();
        while let Some(c) = self.peek(0) {
            self.at += 1;
            match c {
                '`' => break,
                '\\' if self.peek(0).is_some() => {
                    inner.push(self.chars[self.at]);
                    self.at += 1;
                }
                c => inner.push(c),
            }
        }
        inner
    }

    /// The text up to the parenthesis that closes one just read, skipping quoted parentheses and
    /// heredoc bodies.
    pub(super) fn balanced(&mut self) -> String {
        let start = self.at;
        let mut depth = 1;
        let mut quote = None;
        let mut heredocs = Vec::new();
        while let Some(c) = self.peek(0) {
            self.at += 1;
            match (quote, c) {
                (Some(q), c) if c == q => quote = None,
                (Some('"'), '\\') | (None, '\\') => self.at += 1,
                (Some(_), _) => {}
                (None, '<') if self.peek(0) == Some('<') && self.peek(1) == Some('<') => {
                    self.at += 2
                }
                (None, '<') if self.peek(0) == Some('<') => {
                    self.at += 1;
                    heredocs.push(self.heredoc());
                }
                (None, '\n') => {
                    for (delimiter, strip, _) in std::mem::take(&mut heredocs) {
                        self.heredoc_body(&delimiter, strip);
                    }
                }
                (None, '\'' | '"') => quote = Some(c),
                (None, '(') => depth += 1,
                (None, ')') => {
                    depth -= 1;
                    if depth == 0 {
                        return self.chars[start..self.at - 1].iter().collect();
                    }
                }
                _ => {}
            }
        }
        self.at = self.at.min(self.chars.len());
        self.chars[start..].iter().collect()
    }
}
