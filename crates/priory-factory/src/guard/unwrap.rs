//! Removes the wrappers, such as `env`, `sudo` and `bash -c`, in front of a program.

use super::{DEPTH, SCOPE, TEXT, TOO_DEEP, UNSPLIT, parse};

/// Words that start a command without being its program.
const KEYWORDS: &[&str] = &[
    "!", "{", "}", "if", "then", "else", "elif", "do", "while", "until", "builtin", "coproc", "fi",
    "done",
];

/// Shells whose `-c` script, or stdin, the guard reads.
pub(super) const SHELLS: &[&str] = &["sh", "bash", "zsh", "dash", "ksh"];

/// Strips the assignments, keywords and wrappers in front of `words`' program, then adds the
/// command, or the commands of the script a shell or `eval` runs.
pub(super) fn unwrap(words: &[String], depth: usize, found: &mut Vec<Vec<String>>) {
    if depth > DEPTH {
        return found.push(vec![TOO_DEEP.to_owned()]);
    }
    let mut at = 0;
    while let Some(word) = words.get(at) {
        if assignment(word) {
            // `end_command` notes the ones that come first.
            if !words[..at].iter().all(|word| assignment(word)) {
                found.push(vec![TEXT.to_owned(), word.clone()]);
            }
            at += 1;
            continue;
        }
        if KEYWORDS.contains(&word.as_str()) {
            at += 1;
            continue;
        }
        let program = word.rsplit('/').next().unwrap_or(word);
        let rest = &words[at + 1..];
        if let Some(list) = word
            .strip_prefix('{')
            .and_then(|word| word.strip_suffix('}'))
            && list.contains(',')
        {
            let expanded: Vec<String> = list
                .split(',')
                .map(str::to_owned)
                .chain(rest.iter().cloned())
                .collect();
            return unwrap(&expanded, depth + 1, found);
        }
        let skip = |values: &[&str]| options(rest, values);
        match program {
            "function" => at += 2,
            "find" => {
                let mut args = rest.iter();
                while args
                    .find(|arg| ["-exec", "-execdir", "-ok", "-okdir"].contains(&arg.as_str()))
                    .is_some()
                {
                    let command: Vec<String> = args
                        .by_ref()
                        .take_while(|arg| *arg != ";" && *arg != "+")
                        .cloned()
                        .collect();
                    unwrap(&command, depth + 1, found);
                }
                break;
            }
            "env" => {
                let mut index = 0;
                while let Some(arg) = rest.get(index) {
                    let (value, after) = if arg == "-S" || arg == "--split-string" {
                        (rest.get(index + 1).map(String::as_str), index + 2)
                    } else if let Some(value) = arg
                        .strip_prefix("--split-string=")
                        .or_else(|| arg.strip_prefix("-S").filter(|value| !value.is_empty()))
                    {
                        (Some(value), index + 1)
                    } else {
                        (None, 0)
                    };
                    if after > 0 {
                        let Some(split) = env_split(value.unwrap_or_default()) else {
                            return found.push(vec![UNSPLIT.to_owned()]);
                        };
                        // env reads the split words as its own arguments, options included.
                        let words: Vec<String> = std::iter::once("env".to_owned())
                            .chain(split)
                            .chain(rest.iter().skip(after).cloned())
                            .collect();
                        return unwrap(&words, depth + 1, found);
                    }
                    let dir = match arg.as_str() {
                        "-C" | "--chdir" => rest.get(index + 1).map(String::as_str),
                        _ => arg
                            .strip_prefix("--chdir=")
                            .or_else(|| arg.strip_prefix("-C").filter(|dir| !dir.is_empty())),
                    };
                    if let Some(dir) = dir {
                        found.push(vec![SCOPE.to_owned()]);
                        found.push(vec!["cd".to_owned(), dir.to_owned()]);
                    }
                    if ["-u", "-C", "--unset", "--chdir"].contains(&arg.as_str()) {
                        index += 2;
                    } else if assignment(arg) {
                        found.push(vec![TEXT.to_owned(), arg.clone()]);
                        index += 1;
                    } else if arg.starts_with('-') {
                        index += 1;
                    } else {
                        break;
                    }
                }
                at += 1 + index;
            }
            "sudo" | "doas" => {
                let count = skip(&[
                    "-u",
                    "-g",
                    "-h",
                    "-p",
                    "-C",
                    "-D",
                    "-r",
                    "-t",
                    "-U",
                    "-T",
                    "--user",
                    "--group",
                    "--host",
                    "--prompt",
                    "--close-from",
                    "--chdir",
                    "--role",
                    "--type",
                    "--other-user",
                    "--command-timeout",
                ]);
                moves(
                    &rest[..count.min(rest.len())],
                    &["-D", "--chdir"],
                    &[],
                    found,
                );
                at += 1 + count;
            }
            "nsenter" => {
                // `-w` and `-r` take a value only when it is attached.
                let count = skip(&[
                    "-t", "-S", "-G", "-W", "--target", "--setuid", "--setgid", "--wdns",
                ]);
                moves(
                    &rest[..count.min(rest.len())],
                    &["-W", "--wdns"],
                    &["-w", "--wd", "-r", "--root"],
                    found,
                );
                at += 1 + count;
            }
            "command" | "time" => at += 1 + skip(&[]),
            "exec" => at += 1 + skip(&["-a"]),
            "nice" => at += 1 + skip(&["-n"]),
            "stdbuf" | "nohup" | "setsid" => at += 1 + skip(&[]),
            "xargs" => at += 1 + skip(&["-I", "-n", "-P", "-L", "-d", "-E", "-s", "-a"]),
            "timeout" => at += 2 + skip(&["-s", "-k", "--signal", "--kill-after"]),
            _ if SHELLS.contains(&program) => {
                let flag = rest.iter().position(|arg| {
                    arg.starts_with('-') && !arg.starts_with("--") && arg.contains('c')
                });
                match flag {
                    Some(flag) => {
                        if let Some(script) =
                            rest[flag + 1..].iter().find(|arg| !arg.starts_with('-'))
                        {
                            // An empty script came from a substitution, whose output is unknown.
                            if script.is_empty() {
                                let mut command = vec![program.to_owned()];
                                command.extend_from_slice(rest);
                                found.push(command);
                            }
                            parse(script, depth + 1, found);
                        }
                        return;
                    }
                    None => break,
                }
            }
            "eval" => return parse(&rest.join(" "), depth + 1, found),
            _ => break,
        }
    }
    if let Some(word) = words.get(at) {
        let mut command = vec![word.rsplit('/').next().unwrap_or(word).to_owned()];
        command.extend_from_slice(&words[at + 1..]);
        found.push(command);
    }
}

/// Records a `cd` for each option in `options` that changes the directory the wrapped program
/// runs in: `takes` options take the next word or an attached value, `attached` ones only an
/// attached value. A directory the guard cannot know is recorded empty.
fn moves(options: &[String], takes: &[&str], attached: &[&str], found: &mut Vec<Vec<String>>) {
    let mut args = options.iter();
    while let Some(arg) = args.next() {
        let (option, value) = match arg.split_once('=') {
            Some((option, value)) if arg.starts_with("--") => (option, Some(value.to_owned())),
            _ => (arg.as_str(), None),
        };
        let short = |names: &[&str]| {
            names
                .iter()
                .filter(|name| name.len() == 2 && !arg.starts_with("--"))
                .find_map(|name| arg.strip_prefix(name).filter(|rest| !rest.is_empty()))
                .map(str::to_owned)
        };
        let dir = if takes.contains(&option) {
            Some(value.or_else(|| args.next().cloned()).unwrap_or_default())
        } else if attached.contains(&option) {
            Some(value.unwrap_or_default())
        } else {
            short(takes).or_else(|| short(attached))
        };
        if let Some(dir) = dir {
            found.push(vec![SCOPE.to_owned()]);
            found.push(vec!["cd".to_owned(), dir]);
        }
    }
}

/// How many leading words of `args` are options, counting the values of those in `values`.
/// What a backslash and the character after it make in an `env -S` string.
enum Escape {
    Char(char),
    Separator,
    Stop,
}

fn escape(c: char) -> Option<Escape> {
    Some(match c {
        '\\' | '"' | '\'' | '#' | '$' => Escape::Char(c),
        'f' => Escape::Char('\x0c'),
        'n' => Escape::Char('\n'),
        'r' => Escape::Char('\r'),
        't' => Escape::Char('\t'),
        'v' => Escape::Char('\x0b'),
        '_' => Escape::Separator,
        'c' => Escape::Stop,
        _ => return None,
    })
}

/// `text` split into words as GNU `env -S` splits it, or None where it expands a variable, whose
/// value the guard cannot know, or where env refuses it.
pub(super) fn env_split(text: &str) -> Option<Vec<String>> {
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut quote = None;
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match quote {
            Some('\'') => match c {
                '\'' => quote = None,
                '\\' => {
                    let next = chars.next()?;
                    let word = word.get_or_insert_default();
                    if next != '\\' && next != '\'' {
                        word.push('\\');
                    }
                    word.push(next);
                }
                _ => word.get_or_insert_default().push(c),
            },
            Some(_) => match c {
                '"' => quote = None,
                '\\' => match escape(chars.next()?)? {
                    Escape::Char(c) => word.get_or_insert_default().push(c),
                    Escape::Separator => word.get_or_insert_default().push(' '),
                    Escape::Stop => return None,
                },
                '$' => return None,
                _ => word.get_or_insert_default().push(c),
            },
            None => match c {
                ' ' | '\t' | '\n' | '\x0b' | '\x0c' | '\r' => words.extend(word.take()),
                '#' if word.is_none() => break,
                '\'' | '"' => {
                    quote = Some(c);
                    word.get_or_insert_default();
                }
                '\\' => match escape(chars.next()?)? {
                    Escape::Char(c) => word.get_or_insert_default().push(c),
                    Escape::Separator => words.extend(word.take()),
                    Escape::Stop => break,
                },
                '$' => return None,
                _ => word.get_or_insert_default().push(c),
            },
        }
    }
    if quote.is_some() {
        return None;
    }
    words.extend(word);
    Some(words)
}

fn options(args: &[String], values: &[&str]) -> usize {
    let mut index = 0;
    while let Some(arg) = args.get(index) {
        if arg == "--" {
            return index + 1;
        }
        if !arg.starts_with('-') {
            break;
        }
        index += if values.contains(&arg.as_str()) { 2 } else { 1 };
    }
    index
}

/// Whether `word` is `NAME=value`.
pub(super) fn assignment(word: &str) -> bool {
    word.split_once('=').is_some_and(|(name, _)| {
        !name.is_empty()
            && !name.starts_with(|c: char| c.is_ascii_digit())
            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}

#[cfg(test)]
mod tests {

    use crate::guard::tests::hit;
    use crate::guard::{CommandGuard, Guards, UNREADABLE, commands};

    #[test]
    fn wrappers_in_front_of_the_program_are_removed() {
        for command in [
            "sudo -u me gh pr merge 12",
            "timeout -s KILL 30 gh pr merge 12",
            "echo 12 | xargs -n 1 gh pr merge",
            "cd repo && /usr/bin/gh pr merge 12",
            "nice -n 5 nohup gh pr merge 12 > out.log 2>&1",
            "eval 'gh pr merge 12'",
            "sh -ec \"gh pr merge 12\"",
            "env -S 'gh pr merge 12'",
            "env --split-string=gh pr merge 12",
            "env --split-string='gh pr' merge 12",
            "env -Sgh pr merge 12",
            r"env -S 'gh\_pr\_merge\_12'",
            r"env --split-string='gh\_pr' merge 12",
            r#"env -S 'g"h" pr merge 12'"#,
            r"env -S '-i gh pr merge\_12'",
            r"env -S 'FOO=1 gh pr merge 12 \c # rest'",
            r"env -S 'env -S gh\\_pr\\_merge\\_12'",
            "if true; then gh pr merge 12; fi",
        ] {
            assert_eq!(hit(command).as_deref(), Some("gh-pr-merge"), "{command}");
        }
    }

    #[test]
    fn wrapper_options_and_ansi_c_quotes_are_read() {
        for command in [
            "command -- gh pr merge 12",
            "exec -- gh pr merge 12",
            "time -p gh pr merge 12",
            "sudo --user root gh pr merge 12",
            "bash -c $'gh pr merge 12'",
            "bash -c $'echo hi\\ngh pr merge 12'",
        ] {
            assert_eq!(hit(command).as_deref(), Some("gh-pr-merge"), "{command}");
        }
    }

    #[test]
    fn an_env_split_string_is_split_as_env_splits_it() {
        assert_eq!(
            commands(r"env -S 'gh\_pr\_merge\_12'"),
            [["gh", "pr", "merge", "12"]]
        );
        assert_eq!(
            commands(r#"env -S "a\\'b \"c d\\_e\" 'f\\_g\\'h' \\#i #j" j"#),
            [["a'b", "c d e", "f\\_g'h", "#i", "j"]]
        );
        for command in [
            r"env -S 'echo gh\_pr\_merge'",
            r"env -S 'echo hi #gh pr merge 12'",
            r"env -S 'echo hi \c gh pr merge 12'",
        ] {
            assert_eq!(hit(command), None, "{command}");
        }
        for command in [
            r"env -S 'gh pr ${VERB} 12'",
            r"env -S 'gh pr $VERB 12'",
            r"env -S 'gh pr merge \q 12'",
            r#"env -S 'gh pr "merge 12'"#,
        ] {
            assert_eq!(hit(command).as_deref(), Some(UNREADABLE), "{command}");
        }
    }

    #[test]
    fn find_keeps_its_own_guard_and_its_exec_nesting_is_bounded() {
        let guards = Guards {
            commands: vec![CommandGuard {
                name: "find-delete".into(),
                run: vec!["find".into()],
                flags: vec!["-delete".into()],
            }],
            tools: Vec::new(),
            ..Guards::default()
        };
        let git = |_: Option<&str>, _: &[&str]| None;
        let hits = guards.hits("Bash", Some("find . -name x -delete"), &git, &|_| None);
        assert_eq!(hits[0].guard, "find-delete");
        let nested = format!("{}gh pr merge 12", "find . -exec ".repeat(5000));
        guards.hits("Bash", Some(&nested), &git, &|_| None);
    }
}
