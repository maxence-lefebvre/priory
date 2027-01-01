//! Other runners' reports as this machine mirrors them from the log, and the person's picks and
//! comment verbs on them, which go to the report's runner (docs/daemon/runners.md).

use super::comments::{self, Comments};
use super::{Choice, Comment, Pick, Remark, Report, anchors, refused};
use crate::runners::{self, Unsent};
use priory_factory::factory::EventLog;
use priory_intake::intake::{REPORT_COMMENTED, REPORT_PICKED};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::time::Duration;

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
    super::heads::headed(db, Some(runner), task, report).map(Some)
}

/// Every thread of every row of `report`, then every thread of the report's parts.
fn threads(report: &mut Value) -> impl Iterator<Item = &mut Value> {
    let fields = report
        .as_object_mut()
        .into_iter()
        .flat_map(|fields| fields.iter_mut());
    fields.flat_map(|(field, value)| match field.as_str() {
        "sections" => {
            let sections = value.as_array_mut().into_iter().flatten();
            let rows =
                sections.flat_map(|section| section["rows"].as_array_mut().into_iter().flatten());
            let threads = rows.flat_map(|row| row["comments"].as_array_mut().into_iter().flatten());
            Box::new(threads) as Box<dyn Iterator<Item = &mut Value>>
        }
        "comments" => Box::new(value.as_array_mut().into_iter().flatten()),
        _ => Box::new(std::iter::empty()),
    })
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
    let found = holder(
        db,
        &format!("SELECT 1 FROM reports WHERE {holds}"),
        &format!(
            "SELECT runner, task, revision, written, report FROM remote_reports WHERE {holds}
               AND (?2 IS NULL OR runner = ?2) AND (?3 IS NULL OR task = ?3)
             ORDER BY put DESC, runner, task DESC"
        ),
        &choice.pick,
        choice.report.as_deref(),
        &format!("the pick {}", choice.pick),
        |row| Ok((row.get(0)?, found(row)?)),
    )?;
    let found = match found {
        Ok(found) => found,
        Err(refused) => return Some(Err(refused)),
    };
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
    Some(send(log, REPORT_PICKED, &found, data, None))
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
    // A row named in an anchor takes the row form, which a runner on an older release takes too.
    let row_named = comment
        .anchor
        .as_ref()
        .and_then(super::anchors::Anchor::row_named);
    let row = row_named.unwrap_or(comment.on.as_str());
    let anchor = comment.anchor.as_ref().filter(|_| row_named.is_none());
    if let (Remark::Comment, Some(anchor)) = (comment.comment, anchor) {
        let (runner, task) = match named(comment.report.as_deref()) {
            Named::Report(runner, task) => (runner, task),
            Named::Unknown(why) => return Some(Err(Refused::Gone(why))),
            Named::Any | Named::Local => return None,
        };
        let found = db
            .query_row(
                "SELECT runner, task, revision, written, report FROM remote_reports
                 WHERE runner = ?1 AND task = ?2",
                params![runner, task],
                found,
            )
            .optional()
            .ok()?;
        let Some(found) = found else {
            return Some(Err(Refused::Gone(format!(
                "there is no report {runner}:{task}"
            ))));
        };
        return Some(sent(
            log,
            comment,
            found,
            by,
            json!({ "comment": "anchor", "on": "", "anchor": anchor }),
        ));
    }
    let (found, on) = match comment.comment {
        Remark::Comment => {
            // A row is named by its id, or by its key when it has an id to take comments.
            let rows = "json_each(report, '$.sections') AS section,
                json_each(section.value, '$.rows') AS row
              WHERE json_extract(row.value, '$.id') IS NOT NULL
                AND ?1 IN (json_extract(row.value, '$.id'), json_extract(row.value, '$.key'))";
            let found = holder(
                db,
                &format!("SELECT 1 FROM reports, {rows}"),
                &format!(
                    "SELECT runner, task, revision, written, report, json_extract(row.value, '$.id')
                     FROM remote_reports, {rows}
                       AND (?2 IS NULL OR runner = ?2) AND (?3 IS NULL OR task = ?3)
                     ORDER BY json_extract(row.value, '$.id') = ?1 DESC, put DESC, runner,
                       task DESC"
                ),
                row,
                comment.report.as_deref(),
                &format!("the row {row}"),
                |row| Ok((row.get(0)?, (found(row)?, row.get::<_, String>(5)?))),
            )?;
            match found {
                Ok(found) => found,
                Err(refused) => return Some(Err(refused)),
            }
        }
        _ => {
            let (runner, id) = comment.on.split_once(':')?;
            let named = match named(comment.report.as_deref()) {
                Named::Local => return None,
                Named::Unknown(why) => return Some(Err(Refused::Gone(why))),
                Named::Report(named, task) if named != runner => {
                    return Some(Err(Refused::Gone(format!(
                        "comment {} is not on report {named}:{task}",
                        comment.on
                    ))));
                }
                Named::Report(_, task) => Some(task),
                Named::Any => None,
            };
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
                .filter(|found| named.is_none_or(|task| found.task == task))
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
    let named = json!({ "comment": comment.comment, "on": on });
    Some(sent(log, comment, found, by, named))
}

/// Sends `comment` to the runner of `found`, its report, once its revision and text pass, naming
/// what it is on with the fields of `named`.
fn sent(
    log: impl FnOnce() -> Result<EventLog, String>,
    comment: &Comment,
    found: Found,
    by: &str,
    named: Value,
) -> Result<Sent, Refused> {
    if let Some(expected) = comment
        .expected
        .filter(|expected| *expected != found.revision)
    {
        return Err(Refused::Stale(format!(
            "task {}'s report is at revision {}, not {expected}",
            found.task, found.revision
        )));
    }
    let writes = matches!(comment.comment, Remark::Comment | Remark::Reply);
    if writes
        && comment
            .text
            .as_deref()
            .is_none_or(|text| text.trim().is_empty())
    {
        return Err(Refused::Other("a comment needs a text".to_owned()));
    }
    let mut data = json!({
        "task": found.task, "text": comment.text, "expected": comment.expected, "by": by,
    });
    for (field, value) in named.as_object().into_iter().flatten() {
        data[field] = value.clone();
    }
    send(log, REPORT_COMMENTED, &found, data, None)
}

/// The most bytes of comments one post to another runner holds, which keeps the post under 64 KB
/// like the log's other posts.
const COMMENTS_BYTES: usize = 60 * 1024;

/// Sends `sent`, comments on another runner's report, to that runner in one message, once this
/// machine's copy of the report takes each of them. A call sent again is the same message, which
/// the log holds once, and gets that runner's outcome once this machine read it. None for a
/// report of this machine.
pub fn comments(
    db: &Connection,
    log: impl FnOnce() -> Result<EventLog, String>,
    sent: &Comments,
    call: Option<uuid::Uuid>,
    by: &str,
) -> Option<Result<Sent, Refused>> {
    let (runner, task) = match named(Some(&sent.report)) {
        Named::Report(runner, task) => (runner, task),
        Named::Unknown(why) => return Some(Err(Refused::Gone(why))),
        Named::Any | Named::Local => return None,
    };
    let found = db
        .query_row(
            "SELECT runner, task, revision, written, report FROM remote_reports
             WHERE runner = ?1 AND task = ?2",
            params![runner, task],
            found,
        )
        .optional()
        .ok()?;
    let Some(found) = found else {
        return Some(Err(Refused::Gone(format!(
            "there is no report {runner}:{task}"
        ))));
    };
    let data = json!({
        "task": found.task, "comment": "several", "on": "", "comments": sent.comments,
        "expected": sent.expected, "by": by,
    });
    if let Some(call) = call {
        let subject = format!("{runner}:{task}");
        let submission = runners::called(call, REPORT_COMMENTED, &subject, &data).to_string();
        if let Ok(Some(_)) = outcome(db, &submission) {
            return Some(Ok(Sent {
                runner: runner.to_owned(),
                submission,
            }));
        }
    }
    Some(checked(&found, sent).and_then(|()| send(log, REPORT_COMMENTED, &found, data, call)))
}

/// Why this machine's copy `found` of a report refuses `sent`, which its runner checks again.
fn checked(found: &Found, sent: &Comments) -> Result<(), Refused> {
    if let Some(why) = comments::misshapen(&sent.comments) {
        return Err(Refused::Other(why));
    }
    if sent.expected != found.revision {
        return Err(Refused::Stale(format!(
            "task {}'s report is at revision {}, not {}",
            found.task, found.revision, sent.expected
        )));
    }
    // A mirrored report in a shape this release does not read is left to its runner to check.
    let mut report = found.report.clone();
    if let Some(fields) = report.as_object_mut() {
        let kept = [
            "date", "since", "greeting", "headline", "line", "sections", "links",
        ];
        fields.retain(|field, _| kept.contains(&field.as_str()));
    }
    let report = serde_json::from_value::<Report>(report).ok();
    let mut bytes = 0;
    for (at, draft) in sent.comments.iter().enumerate() {
        if let Some(Err(why)) = report
            .as_ref()
            .map(|report| anchors::locate(report, &comments::anchor_of(draft)))
        {
            return Err(Refused::Other(comments::refusal(at + 1, &why)));
        }
        bytes += serde_json::to_string(draft).map_or(0, |text| text.len());
        if bytes > COMMENTS_BYTES {
            let why = "it takes the comments past 60 KB, the most one log post holds: send it and \
                       the rest in another call";
            return Err(Refused::Other(comments::refusal(at + 1, why)));
        }
    }
    Ok(())
}

/// Which report a write names.
enum Named<'a> {
    /// None: the one machine whose reports hold what it names.
    Any,
    /// A number: this machine's report.
    Local,
    /// Runner `0`'s report of task `1`.
    Report(&'a str, i64),
    /// A name that is neither.
    Unknown(String),
}

fn named(report: Option<&str>) -> Named<'_> {
    let Some(report) = report else {
        return Named::Any;
    };
    match report.split_once(':') {
        None if report.parse::<i64>().is_ok() => Named::Local,
        Some((runner, task)) if !runner.is_empty() => match task.parse() {
            Ok(task) => Named::Report(runner, task),
            Err(_) => Named::Unknown(format!("there is no report {report}")),
        },
        _ => Named::Unknown(format!("there is no report {report}")),
    }
}

/// The mirrored report that holds `on`, by the query `remote` over runner `?2` and task `?3`,
/// newest first: the one `report` names, else the newest of the one runner whose reports hold
/// it. None for this machine's report, named or the only one that holds it, or when no report
/// holds it. Refused when the named report lacks it, or reports of more than one machine hold it,
/// since ids are unique per machine only.
fn holder<T>(
    db: &Connection,
    local: &str,
    remote: &str,
    on: &str,
    report: Option<&str>,
    what: &str,
    row: impl FnMut(&rusqlite::Row) -> rusqlite::Result<(String, T)>,
) -> Option<Result<T, Refused>> {
    let (runner, task) = match named(report) {
        Named::Local => return None,
        Named::Unknown(why) => return Some(Err(Refused::Gone(why))),
        Named::Report(runner, task) => (Some(runner), Some(task)),
        Named::Any => (None, None),
    };
    let here =
        runner.is_none() && !matches!(db.query_row(local, [on], |_| Ok(())).optional(), Ok(None));
    let held = db
        .prepare(remote)
        .and_then(|mut query| {
            query
                .query_map(params![on, runner, task], row)?
                .collect::<rusqlite::Result<Vec<_>>>()
        })
        .ok()?;
    let mut machines: Vec<&str> = held.iter().map(|(runner, _)| runner.as_str()).collect();
    machines.sort_unstable();
    machines.dedup();
    if here {
        machines.insert(0, "this machine");
    }
    if machines.len() > 1 {
        return Some(Err(Refused::Other(format!(
            "{what} is on reports of {}: name one with --task RUNNER:TASK",
            machines.join(", ")
        ))));
    }
    if here {
        return None;
    }
    match (held.into_iter().next(), report) {
        (Some((_, found)), _) => Some(Ok(found)),
        (None, Some(report)) => Some(Err(Refused::Gone(format!(
            "report {report} does not hold {what}"
        )))),
        (None, None) => None,
    }
}

/// Refuses a write on another runner's report or ask from a process inside a run. The daemon
/// refuses a `line` from a run on its socket, and the log cannot tell who published a message.
pub fn from_run(line: priory_factory::outside::SocketLine) -> Result<(), String> {
    priory_runtime::peer::run_marker().map_or(Ok(()), |marker| {
        Err(crate::outside::refusal(line.name(), &marker))
    })
}

/// Publishes a write for the runner of `found`, with the factory's log that `log` loads.
fn send(
    log: impl FnOnce() -> Result<EventLog, String>,
    kind: &str,
    found: &Found,
    mut data: Value,
    call: Option<uuid::Uuid>,
) -> Result<Sent, Refused> {
    let log = log().map_err(Refused::Other)?;
    if let Some(fields) = data.as_object_mut() {
        fields.retain(|_, value| !value.is_null());
    }
    let subject = format!("{}:{}", found.runner, found.task);
    runners::send_to(&log, kind, &found.runner, &subject, data, call)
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
    let deadline = priory_runtime::clock::stopwatch() + WAIT;
    while priory_runtime::clock::stopwatch() < deadline {
        if let Ok(Some(outcome)) = outcome(db, &sent.submission) {
            return Some(outcome);
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    None
}

/// Whether the runner's refusal `why` says the report moved or the pick holds that choice, as a
/// mirrored copy would refuse it with `Refused::Stale`.
fn stale(why: &str) -> bool {
    why.contains("'s report is at revision") || why.contains(" is already ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sections::comments::{Draft, TEXT_BYTES};

    #[test]
    fn comments_for_another_runner_past_one_log_posts_size_are_refused_at_the_one_that_crosses_it()
    {
        let found = Found {
            runner: "a".into(),
            task: 1,
            revision: 1,
            written: 1,
            report: Value::Null,
        };
        let sent = |count: usize| Comments {
            report: "a:1".into(),
            expected: 1,
            comments: (0..count)
                .map(|_| Draft {
                    row: Some("r1".into()),
                    anchor: None,
                    text: "x".repeat(TEXT_BYTES),
                })
                .collect(),
        };

        assert!(checked(&found, &sent(14)).is_ok());
        let Err(Refused::Other(why)) = checked(&found, &sent(20)) else {
            panic!("twenty comments of 4 KB fit no post");
        };
        assert_eq!(comments::refused_at(&why), Some(15), "{why}");
    }
}
