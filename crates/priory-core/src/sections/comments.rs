//! A person's comments on one report sent together: stored all or none on the revision the person
//! read, with one prompt that wakes the report's agent once.

use super::anchors::{self, Anchor, Located};
use super::readers::{self, Reader};
use super::{Report, abbot, threads};
use crate::tools::Called;
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The most comments one send holds.
pub const MOST: usize = 20;
/// The longest text of a comment sent with others, in bytes.
pub const TEXT_BYTES: usize = 4 * 1024;

/// One comment of a send: a new thread on a row, by its id or key, or on the part `anchor` names.
#[derive(Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Draft {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor: Option<Anchor>,
    pub text: String,
}

/// A person's comments on one report, on the revision they read.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Comments {
    /// The report's task, as `report show` names it: a number for this machine's report,
    /// `RUNNER:TASK` for another runner's.
    pub report: String,
    pub expected: i64,
    pub comments: Vec<Draft>,
}

/// `{"report_comments": {...}}`, as `POST /api/reports/comments` and `priory report comment
/// --batch` send it on the socket, with the press's call id beside it.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Line {
    pub report_comments: Comments,
}

/// The body `POST /api/reports/comments` takes, and the file `priory report comment --batch` reads:
/// the report, the revision the person read, the press's call id and the comments.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Body {
    pub report: String,
    pub revision: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub call: Option<uuid::Uuid>,
    pub comments: Vec<Draft>,
}

impl Body {
    /// The socket line of the body, with its call id, or a new one when it sends none.
    pub fn line(self) -> Called<Line> {
        Called {
            write: Line {
                report_comments: Comments {
                    report: self.report,
                    expected: self.revision,
                    comments: self.comments,
                },
            },
            call: Some(self.call.unwrap_or_else(uuid::Uuid::new_v4)),
        }
    }
}

/// Why comment `number` of a send, counted from 1, is refused, as a refusal of all of them.
pub fn refusal(number: usize, why: &str) -> String {
    format!("comment {number}: {why}")
}

/// The number of the comment a refusal from `refusal` names, else `None` for a refusal of the send
/// as a whole.
pub fn refused_at(refused: &str) -> Option<usize> {
    let (number, _) = refused.strip_prefix("comment ")?.split_once(": ")?;
    number
        .parse()
        .ok()
        .filter(|number| (1..=MOST).contains(number))
}

/// Why `comments` is refused before any report is read: its count, or a comment's shape or size.
pub fn misshapen(comments: &[Draft]) -> Option<String> {
    if comments.is_empty() {
        return Some("send at least one comment".to_owned());
    }
    if comments.len() > MOST {
        return Some(format!(
            "send at most {MOST} comments at once, not {}",
            comments.len()
        ));
    }
    comments.iter().enumerate().find_map(|(at, draft)| {
        let why = match (&draft.row, &draft.anchor) {
            (Some(_), Some(_)) | (None, None) => "send a row or an anchor, and not both".to_owned(),
            _ if draft.text.trim().is_empty() => "a comment needs a text".to_owned(),
            _ if draft.text.len() > TEXT_BYTES => format!(
                "its text is {} bytes, past the {TEXT_BYTES} a comment sent with others takes",
                draft.text.len()
            ),
            _ => return None,
        };
        Some(refusal(at + 1, &why))
    })
}

/// The anchor a draft names its part with: a row's id or key takes the row form.
pub(super) fn anchor_of(draft: &Draft) -> Anchor {
    match &draft.row {
        Some(row) => Anchor::row(row),
        None => draft
            .anchor
            .clone()
            .expect("a checked draft has a row or an anchor"),
    }
}

/// Stores `line`'s comments, or none, and tells the report's agent of them in one prompt, or once its
/// task ended queues one message to the abbot that wrote it, which `published` sends. A call sent
/// again gets the reply it had.
pub(crate) fn send(
    db: &mut Connection,
    line: &Called<Line>,
    factory: &priory_factory::factory::Factory,
) -> rusqlite::Result<Result<String, String>> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if let Some(before) = line.before(&tx)? {
        return Ok(before);
    }
    let done = send_in(&tx, &line.write.report_comments, factory)?;
    let reply = match done {
        Ok(reply) => reply,
        Err(refused) => return Ok(Err(refused)),
    };
    line.applied(&tx, &reply)?;
    tx.commit()?;
    Ok(Ok(reply))
}

/// `done`, the outcome of a write that may have queued a message to an abbot, once the daemon tried
/// to publish what is queued.
pub(crate) fn published(
    db: &Connection,
    factory: &priory_factory::factory::Factory,
    done: Result<String, String>,
) -> rusqlite::Result<Result<String, String>> {
    let Ok(reply) = done else {
        return Ok(done);
    };
    Ok(Ok(match abbot::publish(db, factory)?.pop() {
        None => reply,
        Some(error) => {
            format!("{reply}, but {error}; the daemon publishes it again once the log takes it")
        }
    }))
}

/// `send` in `tx`, as the runner that holds the report applies comments another machine sent. A
/// refusal may leave writes in `tx`, which the caller rolls back.
pub(crate) fn send_in(
    tx: &Transaction,
    sent: &Comments,
    factory: &priory_factory::factory::Factory,
) -> rusqlite::Result<Result<String, String>> {
    if let Some(refused) = misshapen(&sent.comments) {
        return Ok(Err(refused));
    }
    let Ok(task) = sent.report.parse::<i64>() else {
        return Ok(Err(format!("there is no report {}", sent.report)));
    };
    let found = tx
        .query_row(
            "SELECT reports.revision, reports.report, tasks.state
             FROM reports JOIN tasks ON tasks.id = reports.task WHERE reports.task = ?1",
            [task],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            },
        )
        .optional()?;
    let Some((revision, text, state)) = found else {
        return Ok(Err(format!("task {task} has no report")));
    };
    if sent.expected != revision {
        return Ok(Err(format!(
            "task {task}'s report is at revision {revision}, not {}",
            sent.expected
        )));
    }
    let reader = readers::local(tx, factory, task, &state)?;
    if let Reader::Nobody(why) = &reader {
        return Ok(Err(format!("comments are closed: {why}")));
    }
    let report = serde_json::from_str::<Report>(&text);
    let mut woken = Vec::with_capacity(sent.comments.len());
    for (at, draft) in sent.comments.iter().enumerate() {
        let located = match &report {
            Ok(report) => anchors::locate(report, &anchor_of(draft)),
            Err(error) => Err(format!("task {task}'s report: {error}")),
        };
        let located = match located {
            Ok(located) => located,
            Err(why) => return Ok(Err(refusal(at + 1, &why))),
        };
        woken.push(store(tx, task, &located, &draft.text)?);
    }
    let mut to = String::new();
    if let Reader::Abbot(id) = &reader {
        let named = abbot::named(tx, task, &state)?;
        if let Some(at) = abbot::too_long(&woken, &named) {
            let why = format!(
                "it takes the message to abbot {id} past {} KB, the most one log post holds: send \
                 it and the rest in another call",
                abbot::MESSAGE_BYTES / 1024
            );
            return Ok(Err(refusal(at, &why)));
        }
        abbot::queue(tx, id, &threads::wake_block(&woken, &named))?;
        to = format!(", for abbot {id}");
    } else {
        let block = threads::wake_block(&woken, &threads::Named::yours());
        if let Err(why) = crate::tools::say(tx, task, &block, &state, &factory.workflows)? {
            return Ok(Err(why));
        }
    }
    tx.execute(
        "UPDATE reports SET revision = revision + 1 WHERE task = ?1",
        [task],
    )?;
    let ids: Vec<String> = woken.iter().map(|woken| woken.thread.to_string()).collect();
    Ok(Ok(format!(
        "comments {} on task {task}'s report at revision {}{to}",
        ids.join(", "),
        revision + 1
    )))
}

/// Stores a person's new thread on the part `located` names, and what the wake block says of it.
fn store(
    tx: &Transaction,
    task: i64,
    located: &Located,
    text: &str,
) -> rusqlite::Result<threads::Woken> {
    let thread: i64 = tx.query_row(
        "INSERT INTO row_comments (task, row, reply_to, author, text)
         VALUES (?1, ?2, NULL, 'person', ?3) RETURNING id",
        params![task, located.row(), text],
        |row| row.get(0),
    )?;
    threads::store(tx, thread, located)?;
    Ok(threads::Woken {
        thread,
        kind: located.kind,
        place: located.place(),
        quote: located.quote.clone(),
        text: text.to_owned(),
    })
}

/// The comments of a `priory.report.commented` message that sends several, as its `comments`.
pub(crate) fn from_message(data: &Value) -> Result<Comments, String> {
    let comments = serde_json::from_value(data["comments"].clone())
        .map_err(|error| format!("malformed comments: {error}"))?;
    Ok(Comments {
        report: data["task"].as_i64().unwrap_or_default().to_string(),
        expected: data["expected"].as_i64().unwrap_or_default(),
        comments,
    })
}

#[cfg(test)]
#[path = "comments_tests.rs"]
pub(crate) mod tests;
