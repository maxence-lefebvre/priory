//! A run's screen for a person to watch: what its agent pane shows, with secrets hidden.

use crate::state;
use priory_runtime::runtime;
use regex::Regex;
use rusqlite::Connection;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::ops::Range;
use std::sync::LazyLock;
use std::time::Duration;

const HIDDEN: &str = "[redacted]";
/// How long tmux may take to show a screen.
pub const DEADLINE: Duration = Duration::from_secs(2);
/// The most rows of scrollback a screen shows above its visible rows.
pub const HISTORY: usize = 2000;
/// The most a screen's rows may weigh as JSON; past it the top rows are left out.
const MOST: usize = 256 * 1024;

/// Secrets whose shape gives them away: GitHub, Anthropic, OpenAI, AWS, Slack and Linear keys, and
/// PEM private keys, even one cut off at the bottom row.
static SHAPES: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"-----BEGIN [A-Z ]*PRIVATE KEY-----(?s:.*?)(?:-----END [A-Z ]*PRIVATE KEY-----|\z)",
        // A GitHub token glued to a word, as `Aghp_...`, still counts: no prose word holds `ghp_`.
        r"|gh[pousr]_[A-Za-z0-9]{20,}|github_pat_[A-Za-z0-9_]{20,}",
        r"|\b(?:sk-[A-Za-z0-9_-]{20,}|AKIA[0-9A-Z]{16}",
        r"|xox[abpr]-[A-Za-z0-9-]{10,}|xapp-[A-Za-z0-9-]{10,}|lin_api_[A-Za-z0-9]{20,})",
    ))
    .expect("the secret shapes compile")
});

/// Whether `text` holds a secret by its shape, such as a GitHub token or a PEM private key.
pub(crate) fn holds_secret(text: &str) -> bool {
    SHAPES.is_match(text)
}

/// An escape sequence of ECMA-48, in its 7-bit or 8-bit form: a control sequence such as a colour
/// code, a string such as an OSC 8 link, or a two-byte escape.
static ESCAPE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?:\x1b\[|\u{9b})[0-?]*[ -/]*[@-~]",
        r"|(?:\x1b[\]PX^_]|[\u{90}\u{98}\u{9d}\u{9e}\u{9f}])[^\x07\x1b\u{9c}]*(?:\x07|\x1b\\|\u{9c})",
        r"|\x1b[ -/]*[0-~]",
    ))
    .expect("the escape sequence compiles")
});

/// A control or format character other than a line break or a tab, such as NUL or a zero-width space.
static CONTROL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[[\p{Cc}\p{Cf}]&&[^\n\t]]").expect("the control class compiles"));

/// Whether `text` holds one of the `exact` values or a secret shape once its escape sequences and
/// control characters are gone, so none can split a secret. It looks again with only the control
/// characters gone, for a secret inside a sequence's string, such as a link's address.
pub(crate) fn holds_any_secret(text: &str, exact: &[String]) -> bool {
    readings(text)
        .iter()
        .any(|text| exact.iter().any(|secret| text.contains(secret.as_str())) || holds_secret(text))
}

/// `text` on one line: its escape sequences gone, each line break or tab a space, and every other
/// control or format character gone, right-to-left overrides with them.
pub(crate) fn plain_line(text: &str) -> String {
    let unescaped = ESCAPE.replace_all(text, "");
    let spaced = unescaped.replace(['\n', '\r', '\t'], " ");
    CONTROL.replace_all(&spaced, "").into_owned()
}

/// `text` with its escape sequences and control characters gone, then with only the latter gone.
fn readings(text: &str) -> [String; 2] {
    let unescaped = ESCAPE.replace_all(text, "");
    let plain = CONTROL.replace_all(&unescaped, "");
    [
        plain.into_owned(),
        CONTROL.replace_all(text, "").into_owned(),
    ]
}

/// Each line of `text`, from 1, that one of the labelled `terms` matches, read as a secret is.
pub(crate) fn labels<'t>(text: &str, terms: &'t [(String, Regex)]) -> Vec<(usize, &'t str)> {
    let mut found = Vec::new();
    for (at, line) in text.lines().enumerate() {
        let readings = readings(line);
        for (label, term) in terms {
            let hit = (at + 1, label.as_str());
            if readings.iter().any(|line| term.is_match(line)) && !found.contains(&hit) {
                found.push(hit);
            }
        }
    }
    found
}

static PEM_END: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"-----END [A-Z ]*PRIVATE KEY-----").expect("the PEM end compiles")
});

/// An SGR colour code, which `capture-pane -e` writes into a row's text and the page draws.
static SGR: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\x1b\[[0-9;:]*m").expect("the SGR code compiles"));
/// An OSC 8 link's start or end, the other escape `capture-pane -e` writes; the page shows no links.
static LINK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\x1b\]8;[^\x07\x1b]*(?:\x07|\x1b\\)").expect("the link code compiles")
});

/// The values of the environment variables `names`, and the parts of each that are secrets on their
/// own: a URL's password and each value of a `key=value,...` list, each also percent-decoded. Values
/// under 8 bytes are left out, since they would match ordinary text.
pub fn secrets(names: &[String]) -> Vec<String> {
    let values = names.iter().filter_map(|name| std::env::var(name).ok());
    let parts = values.flat_map(|value| {
        let password = value
            .split_once("://")
            .and_then(|(_, rest)| rest.split_once('@'))
            .and_then(|(user, _)| user.split_once(':'))
            .map(|(_, password)| password.to_owned());
        let listed: Vec<_> = value
            .split(',')
            .filter_map(|pair| pair.split_once('=').map(|(_, part)| part.to_owned()))
            .collect();
        let decoded: Vec<_> = password
            .iter()
            .chain(&listed)
            .filter_map(|part| crate::serve::decode(part))
            .collect();
        std::iter::once(value)
            .chain(password)
            .chain(listed)
            .chain(decoded)
    });
    parts.filter(|part| part.len() >= 8).collect()
}

/// `text` with each of the `exact` values and each secret shape replaced by `[redacted]`, and how
/// many it replaced. A hidden span keeps its line breaks, so rows stay rows. Secrets are found in
/// the text without its SGR colour codes, so a code cannot split one; a code inside a hidden span
/// moves after it. With the pane's `width`, a row exactly that wide wrapped onto the next one, so
/// a second search leaves its line break out of the text as it does a code, and finds a secret
/// that wraps whole. A value that `[redacted]` holds cannot be hidden and is skipped. None when a
/// secret still shows after 8 passes.
pub fn redact(text: &str, exact: &[String], width: Option<usize>) -> Option<(String, usize)> {
    let (mut shown, mut count) = redact_rows(text, exact, None)?;
    if width.is_none() {
        return Some((shown, count));
    }
    for _ in 0..8 {
        let (wrapped, more) = redact_rows(&shown, exact, width)?;
        if more == 0 {
            return Some((shown, count));
        }
        // A value with a line break of its own is found only with the rows kept apart.
        let (rows, again) = redact_rows(&wrapped, exact, None)?;
        (shown, count) = (rows, count + more + again);
    }
    None
}

/// One search of `redact`, which joins the rows exactly `width` wide to the next.
fn redact_rows(text: &str, exact: &[String], width: Option<usize>) -> Option<(String, usize)> {
    let exact: Vec<_> = exact
        .iter()
        .filter(|secret| !HIDDEN.contains(secret.as_str()))
        .collect();
    let mut moved: Vec<Range<usize>> = SGR.find_iter(text).map(|code| code.range()).collect();
    if let Some(width) = width.filter(|width| *width > 0) {
        let mut start = 0;
        for (at, _) in text.match_indices('\n') {
            if plain(&text[start..at]).chars().count() == width {
                moved.push(at..at + 1);
            }
            start = at + 1;
        }
        moved.sort_by_key(|code| code.start);
    }
    let (mut plain, mut codes, mut at) = (String::new(), Vec::new(), 0);
    for code in moved {
        plain.push_str(&text[at..code.start]);
        codes.push((plain.len(), &text[code.clone()]));
        at = code.end;
    }
    plain.push_str(&text[at..]);
    let mut count = 0;
    // A replacement can join with its neighbours into a secret again, so repeat until none shows.
    for pass in 0..=8 {
        let spans = secret_spans(&plain, &exact);
        if spans.is_empty() {
            let mut out = String::with_capacity(text.len());
            let mut at = 0;
            for (offset, code) in &codes {
                out.push_str(&plain[at..*offset]);
                out.push_str(code);
                at = *offset;
            }
            out.push_str(&plain[at..]);
            return Some((out, count));
        }
        if pass == 8 {
            return None;
        }
        plain = hide(&plain, &spans, &mut codes);
        count += spans.len();
    }
    unreachable!("the last pass returns")
}

/// Where `text` shows a secret shape or one of the `exact` values, overlaps merged, in order.
fn secret_spans(text: &str, exact: &[&String]) -> Vec<Range<usize>> {
    let mut spans: Vec<Range<usize>> = SHAPES.find_iter(text).map(|found| found.range()).collect();
    // A key whose start is above the first row: hide everything down to its end.
    if let Some(end) = PEM_END.find(text)
        && !text[..end.start()].contains("-----BEGIN ")
    {
        spans.push(0..end.end());
    }
    for secret in exact {
        let mut at = 0;
        while let Some(found) = text[at..].find(secret.as_str()) {
            let start = at + found;
            spans.push(start..start + secret.len());
            at = start + text[start..].chars().next().map_or(1, char::len_utf8);
        }
    }
    spans.sort_by_key(|span| span.start);
    let mut merged: Vec<Range<usize>> = Vec::new();
    for span in spans {
        match merged.last_mut() {
            Some(last) if span.start < last.end => last.end = last.end.max(span.end),
            _ => merged.push(span),
        }
    }
    merged
}

/// `text` with each of `spans` replaced by `[redacted]` and its line breaks, and each code's offset
/// moved to match: a code inside a span lands right after its replacement.
fn hide(text: &str, spans: &[Range<usize>], codes: &mut [(usize, &str)]) -> String {
    let mut out = String::with_capacity(text.len());
    let (mut at, mut next) = (0, codes.iter_mut().peekable());
    for span in spans {
        while let Some(code) = next.next_if(|code| code.0 <= span.start) {
            code.0 = out.len() + code.0 - at;
        }
        out.push_str(&text[at..span.start]);
        out.push_str(HIDDEN);
        out.extend(text[span.clone()].matches('\n'));
        while let Some(code) = next.next_if(|code| code.0 < span.end) {
            code.0 = out.len();
        }
        at = span.end;
    }
    for code in next {
        code.0 = out.len() + code.0 - at;
    }
    out.push_str(&text[at..]);
    out
}

/// Why a run's screen was not read: its run is gone, or the live run's pane could not be read or
/// shown this time.
#[derive(Debug)]
pub enum Unread {
    Gone(String),
    Unreadable(String),
}

impl From<Unread> for String {
    fn from(unread: Unread) -> String {
        match unread {
            Unread::Gone(why) | Unread::Unreadable(why) => why,
        }
    }
}

/// The screen of the live run `target` names after up to `history` rows of its scrollback, with
/// `exact` and the secret shapes hidden, its colour codes kept and its links dropped, and a hash of
/// it; or why there is none. `cut` counts the top rows left out to keep it under 256 KiB.
pub fn read(
    db: &Connection,
    target: &state::Attach,
    exact: &[String],
    history: usize,
) -> Result<Value, Unread> {
    let run = state::live_run(db, target).map_err(Unread::Gone)?;
    let snapshot = runtime::snapshot(&run.tmux, &run.session, history, DEADLINE)
        .ok_or_else(|| Unread::Unreadable(state::no_pane(&run)))?;
    let rows = LINK
        .replace_all(&snapshot.lines.join("\n"), "")
        .into_owned();
    let (shown, redacted) =
        redact(&rows, exact, Some(usize::from(snapshot.width))).ok_or_else(|| {
            Unread::Unreadable(
                "a secret on this screen stays visible after redaction, so it is not shown"
                    .to_owned(),
            )
        })?;
    let mut lines: Vec<&str> = shown.split('\n').collect();
    let mut weight: usize = lines
        .iter()
        .map(|line| json!(line).to_string().len() + 1)
        .sum();
    let mut cut = 0;
    while weight > MOST && !lines.is_empty() {
        weight -= json!(lines.remove(0)).to_string().len() + 1;
        cut += 1;
    }
    let mut screen = json!({
        "run": run.id,
        "task": run.task,
        "width": snapshot.width,
        "height": snapshot.height,
        "cursor": snapshot.cursor.map(|(x, y)| json!({ "x": x, "y": y })),
        "earlier": snapshot.earlier.saturating_sub(cut),
        "lines": lines,
        "cut": cut,
        "redacted": redacted,
    });
    let hash: String = Sha256::digest(screen.to_string().as_bytes())[..8]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    screen["hash"] = json!(hash);
    // Left out of the hash: a clear pushes the screen into scrollback, which a redraw does not change.
    screen["scrollback"] = json!(snapshot.scrollback);
    Ok(screen)
}

/// The most characters a run's tail keeps.
pub const TAIL: usize = 200;

/// The last row with text on the visible screen of the pane of tmux session `name` running harness
/// session `session`, redacted as [`read`] redacts a screen. None when redaction cannot clear the
/// screen or every row is blank; none at all when tmux answers no screen within [`DEADLINE`].
pub fn tail(name: &str, session: &str, exact: &[String]) -> Option<Option<String>> {
    let snapshot = runtime::snapshot(name, session, 0, DEADLINE)?;
    let rows = snapshot.lines.join("\n");
    let rows = LINK.replace_all(&rows, "");
    let Some((shown, _)) = redact(&rows, exact, Some(usize::from(snapshot.width))) else {
        return Some(None);
    };
    Some(last_line(&shown).filter(|line| !holds_any_secret(line, exact)))
}

/// The last row of `shown` with text once its escape sequences and control codes are gone, trimmed
/// and cut to [`TAIL`] characters.
fn last_line(shown: &str) -> Option<String> {
    shown.split('\n').rev().find_map(|row| {
        let unescaped = ESCAPE.replace_all(row, "");
        let text = CONTROL.replace_all(&unescaped, "").replace('\t', " ");
        let text = text.trim();
        (!text.is_empty()).then(|| text.chars().take(TAIL).collect())
    })
}

/// A row without its colour codes.
pub fn plain(row: &str) -> std::borrow::Cow<'_, str> {
    SGR.replace_all(row, "")
}

/// `screen`, or only its hash, `same` and its scrollback when the client already has it.
pub fn reply(screen: Value, have: Option<&str>) -> Value {
    match have {
        Some(have) if screen["hash"] == have => {
            json!({ "hash": have, "same": true, "scrollback": screen["scrollback"] })
        }
        _ => screen,
    }
}

#[cfg(test)]
mod tests {
    use super::{HIDDEN, TAIL, holds_any_secret, holds_secret, last_line, redact};

    #[test]
    fn a_github_token_glued_to_a_word_still_holds_a_secret() {
        assert!(holds_secret("A.Aghp_abcdefghijklmnopqrstuvwxyz0123456789"));
        assert!(
            !holds_secret("the task-abcdefghijklmnopqrstuvwxyz label"),
            "sk- needs a word start"
        );
    }

    #[test]
    fn a_tail_is_the_last_row_with_text_without_escapes_or_control_codes_and_cut() {
        let shown =
            "first\n\x1b[1mrunning\x1b[0m \x1b[2K14\x07\ttests\x1b]0;title\x07\r\n  \x1b[0m \n\n";
        assert_eq!(last_line(shown).as_deref(), Some("running 14 tests"));
        assert_eq!(last_line(" \n\x1b[0m\n"), None);
        let long = "y".repeat(TAIL + 50);
        assert_eq!(
            last_line(&long).map(|line| line.chars().count()),
            Some(TAIL)
        );
        let (redacted, _) =
            redact("ok\nT=ghp_aaaaaaaaaaaaaaaaaaaaaaaaaaaa\x1b[0m", &[], None).unwrap();
        assert_eq!(last_line(&redacted).as_deref(), Some("T=[redacted]"));
    }
    use proptest::prelude::*;

    #[test]
    fn a_secret_split_by_escape_sequences_or_control_characters_is_found() {
        let exact = ["s3cret-serve-token-41".to_owned()];
        for text in [
            "s3cret-\x1b[1;31mserve-token-41",
            "s3cret-\u{9b}0mserve-token-41",
            "s3cret-\x1b]8;;https://x\x1b\\serve-\x1b7token-41",
            "s3cret-\u{200b}serve\r-token\x00-41",
            "\x1b]8;;s3cret-serve-token-41\x07link\x1b]8;;\x07",
            "\x1b]0;unended s3cret-serve-token-41",
        ] {
            assert!(holds_any_secret(text, &exact), "{text:?}");
        }
        assert!(holds_any_secret(
            "ghp_abcdefghij\x1b[0mklmnopqrstuvwxyz",
            &[]
        ));
        assert!(!holds_any_secret(
            "\x1b[1mRelease\x1b[0m 4.2.\n\tDone.",
            &exact
        ));
    }

    #[test]
    fn a_secret_the_marker_holds_is_skipped_and_one_that_keeps_coming_back_hides_the_screen() {
        assert_eq!(
            redact("x [redacted] y", &["[redacted]".to_owned()], None),
            Some(("x [redacted] y".to_owned(), 0))
        );
        let returning = format!("{}[redacted]", "a".repeat(9));
        assert_eq!(redact(&returning, &["a[redacted]".to_owned()], None), None);
        assert_eq!(
            redact(
                "a pem\n-----BEGIN RSA PRIVATE KEY-----\nMIIE\nabc",
                &[],
                None
            ),
            Some(("a pem\n[redacted]\n\n".to_owned(), 1))
        );
    }

    #[test]
    fn a_pem_key_whose_start_is_above_the_rows_hides_every_row_down_to_its_end() {
        assert_eq!(
            redact(
                "MIIEpAIB\nabcd\n-----END RSA PRIVATE KEY-----\nafter",
                &[],
                None
            ),
            Some(("[redacted]\n\n\nafter".to_owned(), 1))
        );
        assert_eq!(
            redact(
                "a\n-----BEGIN EC PRIVATE KEY-----\nx\n-----END EC PRIVATE KEY-----\nb",
                &[],
                None
            ),
            Some(("a\n[redacted]\n\n\nb".to_owned(), 1))
        );
    }

    #[test]
    fn a_secret_split_by_colour_codes_is_hidden_and_the_codes_after_it_stay() {
        let token = "abcdefghij".to_owned();
        assert_eq!(
            redact("T=\x1b[1mabc\x1b[31mdefghij\x1b[0m ok", &[token], None),
            Some(("T=\x1b[1m[redacted]\x1b[31m\x1b[0m ok".to_owned(), 1))
        );
        assert_eq!(
            redact(
                "\x1b[32mghp_\x1b[1mabcdefghijklmnopqrstuvwxyz\x1b[0m",
                &[],
                None
            ),
            Some(("\x1b[32m[redacted]\x1b[1m\x1b[0m".to_owned(), 1))
        );
    }

    #[test]
    fn a_secret_that_wraps_to_the_next_row_is_hidden_and_the_rows_stay() {
        let token = "ghp_ABCDEFGHIJKLMNOPQRSTUV";
        let text = format!(
            "{} {}\n{} ok\nnext",
            "x".repeat(9),
            &token[..10],
            &token[10..]
        );
        assert_eq!(
            redact(&text, &[], Some(20)),
            Some((format!("{} [redacted]\n ok\nnext", "x".repeat(9)), 1))
        );
        let exact = "s3cr3t-value-0123".to_owned();
        let text = format!("{}s3cr3t\n-value-0123 ok", "y".repeat(14));
        assert_eq!(
            redact(&text, std::slice::from_ref(&exact), Some(20)),
            Some((format!("{}[redacted]\n ok", "y".repeat(14)), 1))
        );
        assert_eq!(
            redact("short ghp_ABCDEFGHIJ\nKLMNOPQRSTUVWXYZ", &[], Some(40)),
            Some(("short ghp_ABCDEFGHIJ\nKLMNOPQRSTUVWXYZ".to_owned(), 0)),
            "a row shorter than the pane ended where the application broke it"
        );
    }

    #[test]
    fn a_term_is_found_by_line_whatever_hides_it_in_the_text() {
        let term =
            |label: &str, pattern: &str| (label.to_owned(), regex::Regex::new(pattern).unwrap());
        let terms = [term("host", "(?i)vault9"), term("ticket", r"\bZED-\d+")];
        assert_eq!(
            super::labels(
                "ok\nVAULT9 and ZED-1\nva\u{200b}ult9\nva\x1b[1mult9",
                &terms
            ),
            [(2, "host"), (2, "ticket"), (3, "host"), (4, "host")]
        );
        assert_eq!(super::labels("clean\n", &terms), []);
    }

    proptest! {
        #[test]
        fn labels_never_panics_and_finds_a_term_anywhere(before in "(?s).{0,40}", after in "(?s).{0,40}") {
            let terms = [("host".to_owned(), regex::Regex::new("vault9").unwrap())];
            let text = format!("{before}\nvault9\n{after}");
            prop_assert!(!super::labels(&text, &terms).is_empty());
        }

        #[test]
        fn redact_never_panics_and_leaves_no_secret_on_screen(
            secrets in prop::collection::vec("[a-z\\]\\[ é\n-]{8,12}", 0..3),
            pieces in prop::collection::vec(".{0,12}|ghp_[a-z]{20}|\\[redacted\\]", 0..12),
            picks in prop::collection::vec(0usize..3, 0..12),
            width in prop::option::of(0usize..16),
        ) {
            let mut text = String::new();
            for (piece, pick) in pieces.iter().zip(picks.iter().chain(std::iter::repeat(&0))) {
                text.push_str(piece);
                if let Some(secret) = secrets.get(*pick) {
                    text.extend(secret.chars().take(4));
                    text.push_str(secret);
                }
            }
            let Some((shown, _)) = redact(&text, &secrets, width) else { return Ok(()) };
            for secret in secrets.iter().filter(|secret| !HIDDEN.contains(secret.as_str())) {
                prop_assert!(!shown.contains(secret.as_str()), "{secret:?} in {shown:?}");
            }
            prop_assert_eq!(shown.matches('\n').count(), text.matches('\n').count());
        }

        #[test]
        fn colour_codes_anywhere_never_change_what_is_hidden(
            secret in "[a-z]{8,12}",
            pieces in prop::collection::vec(".{0,6}|ghp_[a-z]{20}|\\[redacted\\]|\n", 0..10),
            codes in prop::collection::vec((0usize..200, "\x1b\\[[0-9;]{0,6}m"), 0..8),
        ) {
            let mut plain: String = pieces.concat();
            let middle = plain.char_indices().map(|(at, _)| at).find(|at| *at >= plain.len() / 2).unwrap_or(plain.len());
            plain.insert_str(middle, &secret);
            let mut text = plain.clone();
            for (at, code) in &codes {
                let at = text.char_indices().map(|(at, _)| at).chain([text.len()]).nth(at % (text.chars().count() + 1)).unwrap_or(0);
                // Never inside another code, which would make it something else.
                if super::SGR.find_iter(&text).any(|found| found.start() < at && at < found.end()) {
                    continue;
                }
                text.insert_str(at, code);
            }
            let plain = super::SGR.replace_all(&text, "").into_owned();
            let Some((bare, count)) = redact(&plain, std::slice::from_ref(&secret), None) else { return Ok(()) };
            let (shown, coloured) = redact(&text, std::slice::from_ref(&secret), None).expect("the plain text redacts");
            prop_assert_eq!(super::SGR.replace_all(&shown, "").into_owned(), bare);
            prop_assert_eq!(coloured, count);
            prop_assert_eq!(super::SGR.find_iter(&shown).count(), super::SGR.find_iter(&text).count());
        }
    }
}
