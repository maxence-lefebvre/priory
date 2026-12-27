//! How agent text becomes a sentence that may leave the machine. Only what is known to be safe
//! shows: a plain word, a short number, a file of the worktree or an issue number. Every other word
//! reads "…", and a sentence that names a credential does not show at all.

use crate::screen;
use std::path::Path;

/// The longest sentence, in characters.
pub(super) const LONGEST: usize = 140;
/// The most of a message that is read: its first sentence lies well inside it.
const READ: usize = 16 * 1024;
/// What a word that is not known to be safe reads as.
const ELIDED: &str = "…";
/// The longest plain word, in characters: a longer run of letters may be a key.
const WORD: usize = 24;
/// Words that name a credential, as a whole word or as a part of a name such as `GITHUB_TOKEN`.
const CREDENTIALS: &[&str] = &[
    "password",
    "passwords",
    "passwd",
    "passphrase",
    "secret",
    "secrets",
    "token",
    "tokens",
    "jwt",
    "authorization",
    "authorisation",
    "bearer",
    "credential",
    "credentials",
    "cookie",
    "cookies",
    "apikey",
    "apikeys",
];
/// Words that name a credential only inside a name or with a value, as `DB_PASS=` or `key:`, since
/// "tests pass" and "the key point" are plain English.
const WITH_A_VALUE: &[&str] = &["pass", "pwd", "key", "keys", "auth"];

/// Where a word may name a file.
#[derive(Clone, Copy)]
pub(super) enum Files<'a> {
    /// A relative path that exists in this worktree.
    In(&'a Path),
    /// A relative path of plain parts: another machine cannot see the worktree.
    Shaped,
    /// No word names a file.
    None,
}

/// A message's first sentence as it may leave the machine, or None when its text holds one of the
/// `exact` secret values or a secret's shape, when the sentence names a credential, or when no word
/// of it is plain.
pub(super) fn message(text: &str, exact: &[String], files: Files) -> Option<String> {
    let mut end = text.len().min(READ);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let text = &text[..end];
    if holds_secret(text, exact) {
        return None;
    }
    let sentence = first_sentence(&screen::plain_line(text));
    let words: Vec<&str> = sentence.split_whitespace().collect();
    if names_credential(&words) {
        return None;
    }
    let mut shown: Vec<&str> = Vec::new();
    for word in words {
        let word = if plain(word, files) { word } else { ELIDED };
        if !(word == ELIDED && shown.last() == Some(&ELIDED)) {
            shown.push(word);
        }
    }
    if shown.iter().all(|word| *word == ELIDED) {
        return None;
    }
    Some(cut(&shown))
}

/// Whether `text` holds one of the `exact` values or a secret's shape: as it is, with its escapes
/// and control characters gone, and with its spaces and line breaks gone too, so neither a code
/// nor a line break can split one.
fn holds_secret(text: &str, exact: &[String]) -> bool {
    let plain = screen::plain_line(text);
    let joined: String = plain.chars().filter(|c| !c.is_whitespace()).collect();
    [text, plain.as_str(), joined.as_str()]
        .iter()
        .any(|text| screen::holds_any_secret(text, exact))
}

/// Whether one of `words` names a credential.
fn names_credential(words: &[&str]) -> bool {
    words.iter().enumerate().any(|(at, word)| {
        let lower = word.to_lowercase();
        let parts: Vec<&str> = lower
            .split(|c: char| !c.is_alphanumeric())
            .filter(|part| !part.is_empty())
            .collect();
        let valued = lower.contains(['=', ':', '_'])
            || words
                .get(at + 1)
                .is_some_and(|next| next.starts_with(['=', ':']));
        parts
            .iter()
            .any(|part| CREDENTIALS.contains(part) || (valued && WITH_A_VALUE.contains(part)))
    })
}

/// Whether `word` is known to be safe to show: a plain word with ordinary punctuation around it, a
/// short number, an issue or pull request number, or a file `files` allows.
fn plain(word: &str, files: Files) -> bool {
    if word == ELIDED {
        return true;
    }
    let core = word
        .trim_start_matches(['(', '"', '\'', '`', '['])
        .trim_end_matches(['.', ',', ';', ':', '!', '?', ')', '"', '\'', '`', ']']);
    if core.is_empty() {
        return word.chars().all(|c| ".,;:!?()-–—'\"".contains(c));
    }
    letters(core) || number(core) || file(core, files)
}

/// Letters, with `'` or `-` between them, as "don't" and "read-only".
fn letters(core: &str) -> bool {
    core.chars().count() <= WORD
        && core.starts_with(char::is_alphabetic)
        && core.ends_with(char::is_alphabetic)
        && core
            .chars()
            .all(|c| c.is_alphabetic() || c == '\'' || c == '-')
}

/// A number of at most 6 digits, such as `#1202`, `80%`, `1,543` or `1.3.142`.
fn number(core: &str) -> bool {
    let digits = core.chars().filter(char::is_ascii_digit).count();
    let core = core.strip_prefix('#').unwrap_or(core);
    let core = core.strip_suffix('%').unwrap_or(core);
    (1..=6).contains(&digits)
        && core.starts_with(|c: char| c.is_ascii_digit())
        && core.ends_with(|c: char| c.is_ascii_digit())
        && core
            .chars()
            .all(|c| c.is_ascii_digit() || c == '.' || c == ',')
}

/// A relative path of plain parts, of letters, digits, `.`, `_` and `-`, that `files` allows.
fn file(core: &str, files: Files) -> bool {
    let shaped = core.len() <= 60
        && core.contains(['/', '.'])
        && core.split('/').all(|part| {
            !part.is_empty()
                && part != ".."
                && part
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        });
    match files {
        Files::In(worktree) => shaped && worktree.join(core).exists(),
        Files::Shaped => shaped,
        Files::None => false,
    }
}

/// `words` joined, cut to `LONGEST` characters at a word.
fn cut(words: &[&str]) -> String {
    let mut out = String::new();
    for word in words {
        let more = usize::from(!out.is_empty()) + word.chars().count();
        if out.chars().count() + more > LONGEST - 2 {
            if !out.ends_with(ELIDED) {
                out.push(' ');
                out.push_str(ELIDED);
            }
            break;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }
    out
}

/// Up to the end of the first sentence: a `.`, `!` or `?` that a space or the end follows.
fn first_sentence(text: &str) -> String {
    let text = text.trim();
    let mut chars = text.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        let next = chars.peek().map(|(_, c)| *c);
        if matches!(c, '.' | '!' | '?') && next.is_none_or(char::is_whitespace) {
            return text[..at + c.len_utf8()].to_owned();
        }
    }
    text.to_owned()
}
