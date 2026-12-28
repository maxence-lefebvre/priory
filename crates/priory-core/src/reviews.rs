//! A person's review comments on a pull request (docs/daemon/reviews.md): drafts on lines of a
//! file at a head or on a point of a screenshot, sent together as one review with an optional
//! answer, held for an undo, then told to the task's agent and copied to GitHub.

use crate::tools::Called;
use crate::trace::Trace;
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};

pub mod acts;
mod listed;
mod place;
mod post;
mod send;
mod subject;

pub(crate) use listed::{read, read_pull};
pub use post::Posts;
pub(crate) use post::stop;
pub(crate) use post::tick as post;
pub use send::{Answered, Send};
pub(crate) use send::{answered, pushed, tick, withdrawn_with};
pub(crate) use subject::Subject;
pub use subject::{Event, Pull};

/// The most drafts a person keeps on one pull request.
pub const DRAFTS: i64 = 200;
/// The most bytes of a comment's text, of its quote, and of a review's summary.
pub const TEXT: usize = 4 * 1024;
/// The most bytes of a review's body on GitHub with every comment in it, as a refused line puts
/// them: its summary, and each comment's file, lines, quote and text. GitHub takes 65,536
/// characters in a review's body.
pub const REVIEW: usize = 60_000;
/// Who writes from the web view.
pub(crate) const PERSON: &str = crate::listing::ME;

const NOW_MS: &str = "strftime('%Y-%m-%dT%H:%M:%fZ', 'now')";
/// A review's event, in a query of `reviews`: `COMMENT` unless `review_events` names another.
const EVENT: &str = "coalesce((SELECT event FROM review_events WHERE review_events.call = reviews.call), 'COMMENT')";

/// A review write, as the endpoints under `/api/tasks/{id}/review` and
/// `/api/pulls/{owner}/{name}/{number}/review` send it on the socket.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Line {
    pub review: Write,
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(tag = "act", rename_all = "snake_case")]
pub enum Write {
    Draft(Draft),
    Undraft {
        #[serde(default)]
        task: i64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pull: Option<Pull>,
        draft: i64,
    },
    Send(send::Send),
    Withdraw {
        #[serde(default)]
        task: i64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pull: Option<Pull>,
        call: uuid::Uuid,
    },
    Retry {
        #[serde(default)]
        task: i64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pull: Option<Pull>,
        call: uuid::Uuid,
    },
}

/// A comment to keep as a draft: on lines `first` to `last` of `path` on `side` at `head`, which
/// read `quote`, or on the point `x`, `y` of screenshot `evidence`, each a fraction of its size.
#[derive(serde::Serialize, serde::Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct Draft {
    #[serde(default)]
    pub task: i64,
    /// A pull request no task holds, in place of `task`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pull: Option<Pull>,
    pub head: String,
    pub path: Option<String>,
    pub side: Option<String>,
    pub first: Option<i64>,
    pub last: Option<i64>,
    pub quote: Option<String>,
    pub evidence: Option<i64>,
    pub x: Option<f64>,
    pub y: Option<f64>,
    pub body: String,
}

/// Where a draft sits, once its fields are checked.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Anchor {
    Line {
        path: String,
        side: Side,
        first: i64,
        last: i64,
        quote: String,
    },
    Shot {
        evidence: i64,
        x: f64,
        y: f64,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Side {
    /// The base's side: a removed line.
    Left,
    /// The head's side: an added or unchanged line.
    Right,
}

impl Side {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Side::Left => "LEFT",
            Side::Right => "RIGHT",
        }
    }

    pub(crate) fn of(name: &str) -> Option<Side> {
        match name {
            "LEFT" => Some(Side::Left),
            "RIGHT" => Some(Side::Right),
            _ => None,
        }
    }
}

impl Draft {
    /// The anchor its fields name, or why they name none.
    pub(crate) fn anchor(&self) -> Result<Anchor, String> {
        let line = [
            self.path.is_some(),
            self.side.is_some(),
            self.first.is_some(),
            self.last.is_some(),
            self.quote.is_some(),
        ];
        let shot = [self.evidence.is_some(), self.x.is_some(), self.y.is_some()];
        match (line, shot) {
            ([true, true, true, true, true], [false, false, false]) => {}
            ([false, false, false, false, false], [true, true, true]) => {
                let (x, y) = (self.x.unwrap_or(-1.0), self.y.unwrap_or(-1.0));
                if !(0.0..=1.0).contains(&x) || !(0.0..=1.0).contains(&y) {
                    return Err("x and y are fractions of the screenshot, from 0 to 1".to_owned());
                }
                return Ok(Anchor::Shot {
                    evidence: self.evidence.unwrap_or_default(),
                    x,
                    y,
                });
            }
            _ => {
                return Err(
                    "a comment is on path, side, first, last and quote, or on evidence, x and y"
                        .to_owned(),
                );
            }
        }
        let side = self.side.as_deref().and_then(Side::of);
        let Some(side) = side else {
            return Err("side is LEFT, the base's lines, or RIGHT, the head's".to_owned());
        };
        let (first, last) = (self.first.unwrap_or(0), self.last.unwrap_or(0));
        if first < 1 || last < first {
            return Err(format!(
                "lines {first} to {last}: first is 1 or more, and last is first or more"
            ));
        }
        let path = self.path.clone().unwrap_or_default();
        if path.is_empty() || path.len() > 4096 {
            return Err("path is a file of the diff".to_owned());
        }
        let quote = self.quote.clone().unwrap_or_default();
        if quote.len() > TEXT {
            return Err(format!("quote is over {TEXT} bytes"));
        }
        Ok(Anchor::Line {
            path,
            side,
            first,
            last,
            quote,
        })
    }
}

/// A refusal that the endpoint answers with `status`, which the server reads back with `status`.
pub(crate) fn refused(status: u16, why: impl std::fmt::Display) -> String {
    format!("{status}: {why}")
}

/// The status and the sentence of a review write's refusal.
pub fn status(refusal: &str) -> (u16, &str) {
    let parsed = refusal
        .split_once(": ")
        .and_then(|(status, why)| Some((status.parse().ok()?, why)));
    match parsed {
        Some((status @ (404 | 409 | 422), why)) => (status, why),
        _ => (422, refusal),
    }
}

/// The pull request of `task`'s own branch, as `diff::locate` reads it: its repository and number.
/// In a stack, another branch's pull request is never this task's to review now.
pub(crate) fn pull_of(db: &Connection, task: i64) -> rusqlite::Result<Option<(String, u64)>> {
    let resource: Option<String> = db
        .query_row(
            "SELECT resource FROM pull_requests WHERE task = ?1
               AND branch = (SELECT branch FROM tasks WHERE id = ?1)
             ORDER BY rowid DESC LIMIT 1",
            [task],
            |row| row.get(0),
        )
        .optional()?;
    Ok(resource.and_then(|resource| {
        let (repo, number) = resource.strip_prefix("github:")?.rsplit_once('#')?;
        Some((repo.to_owned(), number.parse().ok()?))
    }))
}

/// Applies a review write: one transaction, applied once per call id.
pub(crate) fn apply(
    db: &mut Connection,
    line: &Called<Line>,
    trace: &Trace,
    head: &dyn Fn(&std::path::Path, &str) -> Option<String>,
) -> rusqlite::Result<Result<String, String>> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if let Some(before) = line.before(&tx)? {
        return Ok(before);
    }
    let done = match &line.write.review {
        Write::Draft(draft) => keep(&tx, draft, line.call)?,
        Write::Undraft { task, pull, draft } => match Subject::of(&tx, *task, pull.as_ref())? {
            Ok(subject) => drop_draft(&tx, &subject, *draft)?,
            Err(why) => Err(why),
        },
        Write::Send(sent) => send::send(&tx, sent, line.call, trace, head)?,
        Write::Withdraw { task, pull, call } => match Subject::of(&tx, *task, pull.as_ref())? {
            Ok(subject) => send::withdraw(&tx, &subject, *call)?,
            Err(why) => Err(why),
        },
        Write::Retry { task, pull, call } => match Subject::of(&tx, *task, pull.as_ref())? {
            Ok(subject) => post::retry(&tx, &subject, *call)?,
            Err(why) => Err(why),
        },
    };
    if let Ok(reply) = &done {
        line.applied(&tx, reply)?;
    }
    tx.commit()?;
    Ok(done)
}

/// Keeps `draft` on the pull request of its task, or on the pull request it names, under the cap.
fn keep(
    tx: &Transaction,
    draft: &Draft,
    call: Option<uuid::Uuid>,
) -> rusqlite::Result<Result<String, String>> {
    let anchor = match draft.anchor() {
        Ok(anchor) => anchor,
        Err(why) => return Ok(Err(refused(422, why))),
    };
    if draft.body.trim().is_empty() || draft.body.len() > TEXT {
        return Ok(Err(refused(
            422,
            format!("body is a text that is not blank, of at most {TEXT} bytes"),
        )));
    }
    if !is_sha(&draft.head) {
        return Ok(Err(refused(
            422,
            "head is the full sha of the commit the page read",
        )));
    }
    let subject = match Subject::of(tx, draft.task, draft.pull.as_ref())? {
        Ok(subject) => subject,
        Err(why) => return Ok(Err(why)),
    };
    let (repo, pull) = (&subject.repo, subject.pull);
    if let Anchor::Shot { evidence, .. } = &anchor {
        let Some(task) = subject.task else {
            return Ok(Err(refused(
                422,
                "a pull request no task holds has no screenshots to comment on",
            )));
        };
        let of_task: bool = tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM evidence WHERE id = ?1 AND task = ?2)",
            params![evidence, task],
            |row| row.get(0),
        )?;
        if !of_task {
            return Ok(Err(refused(
                422,
                format!("task {task} has no evidence {evidence}"),
            )));
        }
    }
    let kept: i64 = tx.query_row(
        "SELECT count(*) FROM review_drafts WHERE repo = ?1 AND pull = ?2 AND by = ?3
         AND review IS NULL",
        params![repo, pull as i64, PERSON],
        |row| row.get(0),
    )?;
    if kept >= DRAFTS {
        return Ok(Err(refused(
            422,
            format!("{repo}#{pull} holds {DRAFTS} drafts already: send or delete some first"),
        )));
    }
    let (path, side, first, last, quote, evidence, x, y) = match anchor {
        Anchor::Line {
            path,
            side,
            first,
            last,
            quote,
        } => (
            Some(path),
            Some(side.name()),
            Some(first),
            Some(last),
            Some(quote),
            None,
            None,
            None,
        ),
        Anchor::Shot { evidence, x, y } => (
            None,
            None,
            None,
            None,
            None,
            Some(evidence),
            Some(x),
            Some(y),
        ),
    };
    let kind = if evidence.is_some() { "shot" } else { "line" };
    tx.execute(
        "INSERT INTO review_drafts (call, repo, pull, head, task, by, kind, path, side, first, last,
           quote, evidence, x, y, body)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)",
        params![
            call.map(|call| call.to_string()),
            repo,
            pull as i64,
            draft.head,
            subject.task,
            PERSON,
            kind,
            path,
            side,
            first,
            last,
            quote,
            evidence,
            x,
            y,
            draft.body
        ],
    )?;
    let id = tx.last_insert_rowid();
    Ok(Ok(format!("draft {id} kept on {repo}#{pull}")))
}

/// Deletes draft `draft` of the subject's pull request, unless a review took it.
fn drop_draft(
    tx: &Transaction,
    subject: &Subject,
    draft: i64,
) -> rusqlite::Result<Result<String, String>> {
    let (repo, pull) = (&subject.repo, subject.pull);
    let found: Option<Option<String>> = tx
        .query_row(
            "SELECT review FROM review_drafts WHERE id = ?1 AND repo = ?2 AND pull = ?3 AND by = ?4",
            params![draft, repo, pull as i64, PERSON],
            |row| row.get(0),
        )
        .optional()?;
    match found {
        None => Ok(Err(refused(
            404,
            format!("{repo}#{pull} has no draft {draft}"),
        ))),
        Some(Some(review)) => Ok(Err(refused(
            409,
            format!("draft {draft} went with review {review}: undo it to edit the draft"),
        ))),
        Some(None) => {
            tx.execute("DELETE FROM review_drafts WHERE id = ?1", [draft])?;
            Ok(Ok(format!("draft {draft} deleted")))
        }
    }
}

/// Why `task` takes no review: it is not a task here, or it has no pull request yet.
fn no_pull(tx: &Transaction, task: i64) -> rusqlite::Result<String> {
    let known: bool = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM tasks WHERE id = ?1)",
        [task],
        |row| row.get(0),
    )?;
    Ok(match known {
        true => refused(
            422,
            format!("task {task} has no pull request to review yet"),
        ),
        false => refused(404, format!("there is no task {task}")),
    })
}

pub(crate) fn is_sha(text: &str) -> bool {
    matches!(text.len(), 40 | 64) && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// Whether the GitHub feedback of type `kind` with `data` is a person's review that Priory copied
/// to GitHub: the intake marked it, or its mark names a review this state posted and its author is
/// the login that posted it. The second holds when `gh`'s login changed after the intake read it.
pub(crate) fn copied(
    db: &Connection,
    kind: &str,
    data: &serde_json::Value,
) -> rusqlite::Result<bool> {
    if !priory_intake::intake::FEEDBACK.contains(&kind) {
        return Ok(false);
    }
    if data["copy"] == true {
        return Ok(true);
    }
    let (Some(body), Some(actor)) = (data["body"].as_str(), data["actor"].as_str()) else {
        return Ok(false);
    };
    for call in post::marked(body) {
        let ours: bool = db.query_row(
            "SELECT EXISTS (SELECT 1 FROM reviews WHERE call = ?1 AND login = ?2)",
            params![call, actor],
            |row| row.get(0),
        )?;
        if ours {
            return Ok(true);
        }
    }
    Ok(false)
}

/// A file's name as the agent reads it: quoted, with a newline or a quote escaped, so a name
/// never passes as the person's words.
pub(crate) fn quoted(path: &str) -> String {
    format!("{path:?}")
}

/// The longest run of backticks in `text`.
fn ticks(text: &str) -> usize {
    text.split(|letter| letter != '`')
        .map(str::len)
        .max()
        .unwrap_or(0)
}

/// `path` as GitHub's Markdown shows it: escaped, in a code span longer than any run of backticks
/// in it, so it renders as one line of code and mentions nobody.
pub(crate) fn code_span(path: &str) -> String {
    let escaped = path.escape_debug().to_string();
    let fence = "`".repeat(ticks(&escaped) + 1);
    // A space keeps a name that starts or ends with a backtick from joining the fence.
    let pad = match escaped.starts_with('`') || escaped.ends_with('`') {
        true => " ",
        false => "",
    };
    format!("{fence}{pad}{escaped}{pad}{fence}")
}

/// `quote` in a fenced block longer than any run of backticks in it: GitHub renders it as code,
/// where `@name` mentions nobody and `#1` links nothing.
pub(crate) fn fenced(quote: &str) -> String {
    let quote = broken(quote).join("\n");
    let fence = "`".repeat((ticks(&quote) + 1).max(3));
    format!("{fence}\n{quote}\n{fence}")
}

/// The lines of `text`, split at every character a reader may take for a line's end: a newline, a
/// carriage return alone or before a newline, a vertical tab, a form feed, and Unicode's next
/// line, line and paragraph separators. So a line framed as code or as the person's never holds
/// another that starts afresh.
pub(crate) fn broken(text: &str) -> Vec<&str> {
    let ends = [
        '\n', '\r', '\u{0B}', '\u{0C}', '\u{85}', '\u{2028}', '\u{2029}',
    ];
    let mut lines = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find(ends) {
        lines.push(&rest[..at]);
        let end = rest[at..].chars().next().map_or(1, char::len_utf8);
        let crlf = rest[at..].starts_with("\r\n");
        rest = &rest[at + if crlf { 2 } else { end }..];
    }
    if !rest.is_empty() {
        lines.push(rest);
    }
    lines
}

/// A comment as the review's body on GitHub holds it: its file, lines and why it is not on a line,
/// its quote as code, then the person's text.
pub(crate) fn in_body(
    path: &str,
    first: i64,
    last: i64,
    why: &str,
    quote: &str,
    body: &str,
) -> String {
    let lines = match first == last {
        true => format!("line {first}"),
        false => format!("lines {first} to {last}"),
    };
    format!(
        "{} {lines}, {why}:\n\n{}\n\n{body}",
        code_span(path),
        fenced(quote)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    proptest! {
        #[test]
        fn a_review_line_parses_or_is_refused_without_panicking(text in "\\PC{0,200}") {
            if let Ok(line) = serde_json::from_str::<Line>(&text)
                && let Write::Draft(draft) = &line.review
            {
                let _ = draft.anchor();
            }
        }

        #[test]
        fn a_draft_names_a_line_range_or_a_point_and_nothing_else(
            first in -3i64..6, last in -3i64..6, x in -1.0f64..2.0, shot: bool, side in "LEFT|RIGHT|up",
        ) {
            let draft = match shot {
                true => Draft { evidence: Some(4), x: Some(x), y: Some(0.5), ..Draft::default() },
                false => Draft {
                    path: Some("a.rs".into()), side: Some(side.clone()), first: Some(first),
                    last: Some(last), quote: Some(String::new()), ..Draft::default()
                },
            };
            let fits = match shot {
                true => (0.0..=1.0).contains(&x),
                false => side != "up" && first >= 1 && last >= first,
            };
            prop_assert_eq!(draft.anchor().is_ok(), fits);
        }
    }

    #[test]
    fn every_line_end_a_reader_may_see_breaks_a_line_and_none_stays_inside_one() {
        let text = "a\r\nb\rc\nd\u{2028}e\u{0B}f\n";
        assert_eq!(broken(text), ["a", "b", "c", "d", "e", "f"]);
        assert_eq!(broken("a\n\nb"), ["a", "", "b"]);
        assert!(broken("").is_empty());
        assert_eq!(fenced("x\ry"), "```\nx\ny\n```");
    }

    proptest::proptest! {
        #[test]
        fn no_broken_line_holds_a_line_end(text in "\\PC*|[\\r\\n\\u{2028}a`]*") {
            for line in broken(&text) {
                let ends = ['\n', '\r', '\u{2028}'];
                proptest::prop_assert!(!line.contains(ends), "{:?}", line);
            }
        }
    }

    #[test]
    fn a_refusal_carries_its_status_and_another_text_is_unprocessable() {
        assert_eq!(status(&refused(409, "moved")), (409, "moved"));
        assert_eq!(status("ask 3: no"), (422, "ask 3: no"));
    }
}
