//! Other runners' reports as this machine mirrors them from the log, and the person's picks and
//! comment verbs on them, which go to the report's runner (docs/daemon/runners.md).

use super::{Choice, Comment, Pick, Remark, refused};
use crate::runners::{self, Unsent};
use priory_factory::factory::EventLog;
use priory_intake::intake::{REPORT_COMMENTED, REPORT_PICKED};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

/// The order of the reports, newest first: by when they were written, this machine's first.
pub(super) const NEWEST: &str = "put DESC, runner IS NOT NULL, number DESC";

/// How long a person's write waits for the report's runner to apply or refuse it.
pub const WAIT: Duration = Duration::from_secs(15);

/// The runner and task of the report written last, when another runner's is newer than every
/// report of this machine.
pub(super) fn newest(db: &Connection) -> rusqlite::Result<Option<(String, i64)>> {
    db.query_row(
        &format!(
            "SELECT runner, number FROM (
               SELECT put, NULL AS runner, task AS number FROM reports
               UNION ALL SELECT put, runner, task FROM remote_reports)
             ORDER BY {NEWEST} LIMIT 1"
        ),
        [],
        |row| Ok((row.get::<_, Option<String>>(0)?, row.get::<_, i64>(1)?)),
    )
    .optional()
    .map(|found| found.and_then(|(runner, task)| Some((runner?, task))))
}

/// Runner `runner`'s report of task `task`, as `show` prints a report: its `task` is
/// `<runner>:<task>` and each comment's `id` is `<runner>:<id>`, with its `runner`, its `key` and
/// `cut`, the report's size when it was too big to carry its sections.
pub(super) fn show(db: &Connection, runner: &str, task: i64) -> rusqlite::Result<Option<Value>> {
    let found = db
        .query_row(
            "SELECT key, revision, report, cut FROM remote_reports WHERE runner = ?1 AND task = ?2",
            params![runner, task],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, Option<i64>>(3)?,
                ))
            },
        )
        .optional()?;
    let Some((key, revision, text, cut)) = found else {
        return Ok(None);
    };
    let mut report: Value = serde_json::from_str(&text).unwrap_or_else(|_| json!({}));
    report["task"] = json!(format!("{runner}:{task}"));
    report["runner"] = json!(runner);
    report["key"] = json!(key);
    report["revision"] = json!(revision);
    if let Some(cut) = cut {
        report["cut"] = json!(cut);
    }
    for thread in threads(&mut report) {
        let named = |id: &Value| json!(format!("{runner}:{id}"));
        thread["id"] = named(&thread["id"]);
        for reply in thread["replies"].as_array_mut().into_iter().flatten() {
            reply["id"] = named(&reply["id"]);
        }
    }
    Ok(Some(report))
}

/// Every thread of every row of `report`.
fn threads(report: &mut Value) -> impl Iterator<Item = &mut Value> {
    report["sections"]
        .as_array_mut()
        .into_iter()
        .flatten()
        .flat_map(|section| section["rows"].as_array_mut().into_iter().flatten())
        .flat_map(|row| row["comments"].as_array_mut().into_iter().flatten())
}

/// A write this machine sent to another runner's report.
pub struct Sent {
    pub runner: String,
    /// The message's id, which that runner's `priory.report.applied` names.
    pub submission: String,
}

/// Why this machine sent no write to another runner's report.
pub enum Refused {
    /// No report this machine mirrors holds what it names.
    Gone(String),
    /// The report moved past the revision the person saw, or the pick holds that choice already.
    Stale(String),
    /// Any other refusal.
    Other(String),
    Unsent(Unsent),
}

/// A mirrored report that holds what a write names: its runner and task, revision, the revision
/// its agent wrote last, and the report.
struct Found {
    runner: String,
    task: i64,
    revision: i64,
    written: i64,
    report: Value,
}

fn found(row: &rusqlite::Row) -> rusqlite::Result<Found> {
    Ok(Found {
        runner: row.get(0)?,
        task: row.get(1)?,
        revision: row.get(2)?,
        written: row.get(3)?,
        report: serde_json::from_str(&row.get::<_, String>(4)?).unwrap_or_default(),
    })
}

/// Sends `choice` to the runner whose report holds its pick, once this machine's copy of that
/// report takes it as `priory report pick` would. None when this machine's own report holds the
/// pick, or no report it mirrors does: the daemon then answers as for a local pick.
pub fn pick(
    db: &Connection,
    log: impl FnOnce() -> Result<EventLog, String>,
    choice: &Choice,
    by: &str,
) -> Option<Result<Sent, Refused>> {
    let holds = "EXISTS (SELECT 1 FROM json_each(report, '$.sections') AS section,
        json_each(section.value, '$.rows') AS row WHERE json_extract(row.value, '$.pick.id') = ?1)";
    let local = db
        .query_row(
            &format!("SELECT 1 FROM reports WHERE {holds}"),
            [&choice.pick],
            |_| Ok(()),
        )
        .optional();
    if !matches!(local, Ok(None)) {
        return None;
    }
    let found = db
        .query_row(
            &format!(
                "SELECT runner, task, revision, written, report FROM remote_reports WHERE {holds}
                 ORDER BY put DESC, runner, task DESC LIMIT 1"
            ),
            [&choice.pick],
            found,
        )
        .optional()
        .ok()
        .flatten()?;
    let pick = found.report["sections"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|section| section["rows"].as_array().into_iter().flatten())
        .find(|row| row["pick"]["id"] == choice.pick.as_str())
        .and_then(|row| serde_json::from_value::<Pick>(row["pick"].clone()).ok());
    let Some(pick) = pick else {
        return Some(Err(Refused::Gone(format!(
            "no report has the pick {}",
            choice.pick
        ))));
    };
    if let Some(why) = refused(found.task, &pick, found.revision, found.written, choice) {
        return Some(Err(if stale(&why) {
            Refused::Stale(why)
        } else {
            Refused::Other(why)
        }));
    }
    let data = json!({
        "task": found.task, "pick": choice.pick, "option": choice.option,
        "expected": choice.expected, "by": by,
    });
    Some(send(log, REPORT_PICKED, &found, data))
}

/// Sends `comment` to the runner whose report holds its row, or its thread named
/// `<runner>:<comment>`, once this machine's copy of that report takes it. None when this
/// machine's own report holds the row, the comment is a number of this machine, or no report it
/// mirrors holds the row.
pub fn comment(
    db: &Connection,
    log: impl FnOnce() -> Result<EventLog, String>,
    comment: &Comment,
    by: &str,
) -> Option<Result<Sent, Refused>> {
    let (found, on) = match comment.comment {
        Remark::Comment => {
            // A row is named by its id, or by its key when it has an id to take comments.
            let rows = "json_each(report, '$.sections') AS section,
                json_each(section.value, '$.rows') AS row
              WHERE json_extract(row.value, '$.id') IS NOT NULL
                AND ?1 IN (json_extract(row.value, '$.id'), json_extract(row.value, '$.key'))";
            let local = db
                .query_row(
                    &format!("SELECT 1 FROM reports, {rows}"),
                    [&comment.on],
                    |_| Ok(()),
                )
                .optional();
            if !matches!(local, Ok(None)) {
                return None;
            }
            db.query_row(
                &format!(
                    "SELECT runner, task, revision, written, report, json_extract(row.value, '$.id')
                     FROM remote_reports, {rows}
                     ORDER BY json_extract(row.value, '$.id') = ?1 DESC, put DESC, runner,
                       task DESC LIMIT 1"
                ),
                [&comment.on],
                |row| Ok((found(row)?, row.get::<_, String>(5)?)),
            )
            .optional()
            .ok()
            .flatten()?
        }
        _ => {
            let (runner, id) = comment.on.split_once(':')?;
            let gone = || {
                Some(Err(Refused::Gone(format!(
                    "there is no comment {}",
                    comment.on
                ))))
            };
            let Ok(id) = id.parse::<i64>() else {
                return gone();
            };
            let mut reports = db
                .prepare(
                    "SELECT runner, task, revision, written, report FROM remote_reports
                     WHERE runner = ?1 ORDER BY put DESC",
                )
                .ok()?;
            let mirrored = reports
                .query_map([runner], found)
                .ok()?
                .filter_map(Result::ok)
                .collect::<Vec<_>>();
            let held = mirrored.into_iter().find_map(|mut found| {
                let thread = threads(&mut found.report).find(|thread| {
                    thread["id"] == id
                        || thread["replies"]
                            .as_array()
                            .is_some_and(|replies| replies.iter().any(|reply| reply["id"] == id))
                })?;
                let (root, resolved) = (thread["id"].clone(), thread["resolved"] == true);
                Some((found, root, resolved))
            });
            let Some((found, root, resolved)) = held else {
                return gone();
            };
            if comment.comment == Remark::Reply && resolved {
                return Some(Err(Refused::Other(format!(
                    "thread {runner}:{root} is resolved: reopen it to reply"
                ))));
            }
            (found, id.to_string())
        }
    };
    if let Some(expected) = comment
        .expected
        .filter(|expected| *expected != found.revision)
    {
        return Some(Err(Refused::Stale(format!(
            "task {}'s report is at revision {}, not {expected}",
            found.task, found.revision
        ))));
    }
    let writes = matches!(comment.comment, Remark::Comment | Remark::Reply);
    if writes
        && comment
            .text
            .as_deref()
            .is_none_or(|text| text.trim().is_empty())
    {
        return Some(Err(Refused::Other("a comment needs a text".to_owned())));
    }
    let data = json!({
        "task": found.task, "comment": comment.comment, "on": on, "text": comment.text,
        "expected": comment.expected, "by": by,
    });
    Some(send(log, REPORT_COMMENTED, &found, data))
}

/// Publishes a write for the runner of `found`, with the factory's log that `log` loads.
fn send(
    log: impl FnOnce() -> Result<EventLog, String>,
    kind: &str,
    found: &Found,
    mut data: Value,
) -> Result<Sent, Refused> {
    let log = log().map_err(Refused::Other)?;
    if let Some(fields) = data.as_object_mut() {
        fields.retain(|_, value| !value.is_null());
    }
    let subject = format!("{}:{}", found.runner, found.task);
    runners::send_to(&log, kind, &found.runner, &subject, data, None)
        .map(|submission| Sent {
            runner: found.runner.clone(),
            submission,
        })
        .map_err(Refused::Unsent)
}

/// What runner `runner` made of write `submission`, once this machine read it: the line the
/// local verb prints, or why it was refused.
pub fn outcome(
    db: &Connection,
    submission: &str,
) -> rusqlite::Result<Option<Result<String, String>>> {
    Ok(db
        .query_row(
            "SELECT outcome, line, why FROM report_outcomes WHERE submission = ?1",
            [submission],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, Option<String>>(2)?,
                ))
            },
        )
        .optional()?
        .map(|(outcome, line, why)| match outcome.as_str() {
            "applied" => Ok(line.unwrap_or(outcome)),
            _ => Err(why.unwrap_or(outcome)),
        }))
}

/// Waits up to `WAIT` for the outcome of `sent`, unless its runner is not alive. None when none
/// came: the write still applies once that runner reads it.
pub fn wait(db: &Connection, sent: &Sent) -> Option<Result<String, String>> {
    if runners::away(db, &sent.runner).ok().flatten().is_some() {
        return None;
    }
    let deadline = Instant::now() + WAIT;
    while Instant::now() < deadline {
        if let Ok(Some(outcome)) = outcome(db, &sent.submission) {
            return Some(outcome);
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    None
}

/// Whether the runner's refusal `why` says the report moved or the pick holds that choice, as a
/// mirrored copy would refuse it with `Refused::Stale`.
pub fn stale(why: &str) -> bool {
    why.contains("'s report is at revision") || why.contains(" is already ")
}
