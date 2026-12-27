//! How agent text becomes a sentence that may leave the machine: on one line, with no escape or
//! control character, with every secret hidden, and only then cut.

use crate::screen;
use regex::Regex;
use std::sync::LazyLock;

/// The longest sentence, in characters.
pub(super) const LONGEST: usize = 140;
/// The most of a message that is read: its first sentence lies well inside it.
const READ: usize = 16 * 1024;

/// Secrets in prose that have no shape of their own: a URL's password, an `Authorization` header
/// or a bearer token, and the value of a secret-like name such as `GITHUB_TOKEN=...` or
/// `--password x`.
static PROSE: LazyLock<[(Regex, &str); 5]> = LazyLock::new(|| {
    let names = concat!(
        r"[a-z0-9_-]*(?:token|secret|passw(?:or)?d|pwd|api[_-]?key|private[_-]?key|access[_-]?key|",
        r"_key|credentials?|auth)[a-z0-9_-]*",
    );
    let compiled = |pattern: &str| Regex::new(pattern).expect("the prose secrets compile");
    [
        (
            compiled(r"(?i)\b([a-z][a-z0-9+.-]*://)[^\s/?#@]*@"),
            "${1}[redacted]@",
        ),
        (
            compiled(
                r"(?i)\b((?:proxy-)?authorization)\s*[:=]\s*(?:(?:bearer|basic|token|digest)\s+)?\S+",
            ),
            "${1}: [redacted]",
        ),
        (
            compiled(r"(?i)\b(bearer|token)\s+[A-Za-z0-9._~+/=-]{8,}"),
            "${1} [redacted]",
        ),
        (
            compiled(&format!(
                r#"(?i)\b({names})(\s*[=:]\s*)("[^"]*"|'[^']*'|\S+)"#
            )),
            "${1}${2}[redacted]",
        ),
        (
            compiled(&format!(r#"(?i)(\s--?{names})(\s+)("[^"]*"|'[^']*'|\S+)"#)),
            "${1}${2}[redacted]",
        ),
    ]
});

/// A message's first sentence, as it may leave the machine, or None when it holds no word or a
/// secret would still show.
pub(super) fn message(text: &str, exact: &[String]) -> Option<String> {
    let mut end = text.len().min(READ);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let shown = hidden(&screen::plain_line(&text[..end]), exact)?;
    sentence(&first_sentence(&shown), exact)
}

/// Priory's own sentence about a tool call, as it may leave the machine.
pub(super) fn tool(text: &str, exact: &[String]) -> Option<String> {
    let shown = hidden(&screen::plain_line(text), exact)?;
    sentence(&shown, exact)
}

/// `text` cut to `LONGEST` characters and checked once more, since the cut may end the text inside
/// what a pattern reads around.
fn sentence(text: &str, exact: &[String]) -> Option<String> {
    let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if words.is_empty() {
        return None;
    }
    let cut = match words.chars().count() > LONGEST {
        true => {
            words
                .chars()
                .take(LONGEST - 1)
                .collect::<String>()
                .trim_end()
                .to_owned()
                + "…"
        }
        false => words,
    };
    hidden(&cut, exact)
}

/// `text` with every secret the terminal's tail hides, and every prose secret, replaced.
fn hidden(text: &str, exact: &[String]) -> Option<String> {
    let mut shown = text.to_owned();
    for (pattern, replacement) in PROSE.iter() {
        shown = pattern.replace_all(&shown, *replacement).into_owned();
    }
    screen::redact(&shown, exact, None).map(|(shown, _)| shown)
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
