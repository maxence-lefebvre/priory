//! A runner posts each report of its tasks on the log, and every other machine keeps the newest
//! post, so every view shows every runner's reports. A person's pick or comment verb on another
//! runner's report goes to that runner, which applies it and says so (docs/daemon/runners.md).

use super::{Error, send, stamped, submission};
use crate::sections::{self, Choice, Comment, Remark};
use crate::trace::Trace;
use herdr_bus::Message;
use priory_factory::factory::Factory;
use priory_intake::intake::{REPORT_APPLIED, REPORT_COMMENTED, REPORT_POSTED};
use rusqlite::{OptionalExtension, Transaction, params};
use serde_json::{Value, json};

/// How many reports one tick posts.
const CHUNK: i64 = 20;
/// The most bytes of report one post holds, as JSON text in its `body`, which keeps the post
/// under 64 KB like the log's other posts. A longer report goes in numbered parts.
const PART: usize = 60 * 1024;
/// The most bytes a report posts whole, in up to 9 parts: past that its sections stay on its
/// runner.
const WHOLE: usize = 512 * 1024;
/// The most parts a machine reading the log puts back together.
const PARTS: i64 = 16;
/// How old a report a runner posts for the first time may be.
const BACKFILL: &str = "-30 days";

/// Posts each report of runner `me` whose revision moved since it last posted it. A report never
/// posted is posted only when it was written in the last 30 days, so the first tick after the
/// upgrade posts that much history once.
pub(super) fn post(tx: &Transaction, me: &str, factory: &Factory) -> rusqlite::Result<()> {
    if tx.execute("DELETE FROM report_replay", [])? > 0 {
        replay(tx, Some(me), factory)?;
    }
    let changed = tx
        .prepare(&format!(
            "SELECT reports.task, tasks.key, reports.revision,
               coalesce(report_writes.revision, reports.revision), reports.put
             FROM reports JOIN tasks ON tasks.id = reports.task
             LEFT JOIN report_writes ON report_writes.task = reports.task
             LEFT JOIN report_posts ON report_posts.task = reports.task
             WHERE reports.revision IS NOT report_posts.revision
               AND (report_posts.task IS NOT NULL
                 OR reports.put >= strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '{BACKFILL}'))
             ORDER BY reports.put, reports.task LIMIT ?1"
        ))?
        .query_map([CHUNK], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, i64>(3)?,
                row.get::<_, String>(4)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (task, key, revision, written, put) in changed {
        let Some(mut report) = sections::show_local(tx, Some(task))? else {
            continue;
        };
        let text = report.to_string();
        let data = json!({
            "runner": me, "task": task, "key": key, "revision": revision, "written": written,
            "put": put,
        });
        let mut posts = Vec::new();
        if text.len() > WHOLE {
            report["sections"] = json!([]);
            posts.push((json!({"report": report, "cut": text.len()}), String::new()));
        } else if escaped(&text) <= PART {
            posts.push((json!({"report": report}), String::new()));
        } else {
            let parts = pieces(&text, PART);
            for (part, body) in parts.iter().enumerate() {
                let fields = json!({"part": part, "parts": parts.len(), "body": body});
                posts.push((fields, format!("/{part}")));
            }
        }
        for (fields, suffix) in posts {
            let mut data = data.clone();
            for (field, value) in fields.as_object().into_iter().flatten() {
                data[field] = value.clone();
            }
            let message = stamped(
                REPORT_POSTED,
                data,
                &format!("report/{me}/{task}/{revision}{suffix}"),
            );
            send(tx, &message.subject(&key))?;
        }
        tx.execute(
            "INSERT INTO report_posts (task, revision) VALUES (?1, ?2)
             ON CONFLICT (task) DO UPDATE SET revision = excluded.revision",
            params![task, revision],
        )?;
    }
    Ok(())
}

/// How many bytes `text` takes as a JSON string, without its quotes.
fn escaped(text: &str) -> usize {
    text.chars().map(escaped_char).sum()
}

fn escaped_char(c: char) -> usize {
    match c {
        '"' | '\\' | '\n' | '\r' | '\t' | '\u{8}' | '\u{c}' => 2,
        c if c < ' ' => 6,
        c => c.len_utf8(),
    }
}

/// Cuts `text` at character boundaries into pieces that each take at most `max` bytes as JSON
/// strings.
fn pieces(text: &str, max: usize) -> Vec<&str> {
    let mut pieces = Vec::new();
    let (mut start, mut size) = (0, 0);
    for (at, c) in text.char_indices() {
        let width = escaped_char(c);
        if size + width > max {
            pieces.push(&text[start..at]);
            (start, size) = (at, 0);
        }
        size += width;
    }
    pieces.push(&text[start..]);
    pieces
}

/// Keeps another runner's report post, its newest revision over the older. A report in parts
/// waits in `report_parts` until every part of its revision is there, and the older revision
/// shows until then. The inbox keeps no report post, so a post read again changes nothing.
pub(crate) fn mirror(
    tx: &Transaction,
    data: &Value,
    me: Option<&str>,
    factory: &Factory,
) -> rusqlite::Result<()> {
    let runner = data["runner"]
        .as_str()
        .filter(|runner| me != Some(*runner) && factory.runners.contains_key(*runner));
    let (Some(runner), Some(task), Some(key), Some(revision), Some(written), Some(put)) = (
        runner,
        data["task"].as_i64(),
        data["key"].as_str(),
        data["revision"].as_i64(),
        data["written"].as_i64(),
        data["put"].as_str(),
    ) else {
        return Ok(());
    };
    let report = match (
        data["part"].as_i64(),
        data["parts"].as_i64(),
        data["body"].as_str(),
    ) {
        (Some(part), Some(parts), Some(body)) if (0..parts).contains(&part) && parts <= PARTS => {
            let Some(report) = assembled(tx, runner, task, revision, part, parts, body)? else {
                return Ok(());
            };
            report
        }
        _ => data["report"].clone(),
    };
    if !report.is_object() {
        return Ok(());
    }
    tx.execute(
        "INSERT INTO remote_reports (runner, task, key, revision, written, put, report, cut)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
         ON CONFLICT (runner, task) DO UPDATE SET key = excluded.key,
           revision = excluded.revision, written = excluded.written, put = excluded.put,
           report = excluded.report, cut = excluded.cut
         WHERE excluded.revision > remote_reports.revision",
        params![
            runner,
            task,
            key,
            revision,
            written,
            put,
            report.to_string(),
            data["cut"].as_i64()
        ],
    )?;
    tx.execute(
        "DELETE FROM report_parts WHERE runner = ?1 AND task = ?2 AND revision <=
           (SELECT revision FROM remote_reports WHERE runner = ?1 AND task = ?2)",
        params![runner, task],
    )?;
    Ok(())
}

/// Keeps one part of a report's revision, and returns the report once all `parts` are there. A
/// part of a revision older than the one shown is dropped.
fn assembled(
    tx: &Transaction,
    runner: &str,
    task: i64,
    revision: i64,
    part: i64,
    parts: i64,
    body: &str,
) -> rusqlite::Result<Option<Value>> {
    let shown: Option<i64> = tx
        .query_row(
            "SELECT revision FROM remote_reports WHERE runner = ?1 AND task = ?2",
            params![runner, task],
            |row| row.get(0),
        )
        .optional()?;
    if shown.is_some_and(|shown| shown >= revision) {
        return Ok(None);
    }
    tx.execute(
        "INSERT OR IGNORE INTO report_parts (runner, task, revision, part, parts, body)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![runner, task, revision, part, parts, body],
    )?;
    let bodies = tx
        .prepare(
            "SELECT body FROM report_parts
             WHERE runner = ?1 AND task = ?2 AND revision = ?3 AND parts = ?4 ORDER BY part",
        )?
        .query_map(params![runner, task, revision, parts], |row| {
            row.get::<_, String>(0)
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    if bodies.len() as i64 != parts {
        return Ok(None);
    }
    Ok(serde_json::from_str(&bodies.concat()).ok())
}

/// Mirrors every report post that a build before report posts recorded as `ignored`, in log
/// order, and removes it from the inbox, which keeps none.
pub(crate) fn replay(
    tx: &Transaction,
    me: Option<&str>,
    factory: &Factory,
) -> rusqlite::Result<()> {
    let read = tx
        .prepare(
            "SELECT seq, data FROM inbox WHERE type = ?1 AND outcome = 'ignored' ORDER BY seq",
        )?
        .query_map([REPORT_POSTED], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<Vec<(i64, String)>>>()?;
    for (seq, data) in read {
        mirror(
            tx,
            &serde_json::from_str(&data).unwrap_or_default(),
            me,
            factory,
        )?;
        tx.execute("DELETE FROM inbox WHERE seq = ?1", [seq])?;
    }
    Ok(())
}

/// Applies a pick or comment verb another machine sent to a report of runner `me`, through the
/// checks of the local verb, and queues its outcome for the log. Returns the inbox outcome.
pub(super) fn apply(
    tx: &Transaction,
    message: &Message,
    me: &str,
    trace: &Trace,
) -> Result<&'static str, Error> {
    let data = &message.data;
    let task = data["task"].as_i64().unwrap_or_default();
    // A refused write leaves nothing behind, while the message itself is still recorded.
    tx.execute_batch("SAVEPOINT reported")?;
    let done = match message.kind.as_str() {
        REPORT_COMMENTED => match serde_json::from_value::<Remark>(data["comment"].clone()) {
            Ok(remark) => {
                let comment = Comment {
                    comment: remark,
                    on: data["on"].as_str().unwrap_or_default().to_owned(),
                    text: data["text"].as_str().map(str::to_owned),
                    expected: data["expected"].as_i64(),
                    session: None,
                };
                sections::comment_in(tx, &comment, None, trace.factory)?
            }
            Err(_) => Err(format!(
                "a malformed comment: {} is none of comment, reply, resolve and reopen",
                data["comment"]
            )),
        },
        _ => match (
            data["pick"].as_str(),
            data["option"].as_str(),
            data["expected"].as_i64(),
        ) {
            (Some(pick), Some(option), Some(expected)) => {
                let choice = Choice {
                    pick: pick.to_owned(),
                    option: option.to_owned(),
                    expected,
                };
                sections::pick_in(tx, &choice, trace)?
            }
            _ => Err("a malformed pick: it needs a pick, an option and expected".to_owned()),
        },
    };
    match &done {
        Ok(_) => tx.execute_batch("RELEASE reported")?,
        Err(_) => tx.execute_batch("ROLLBACK TO reported; RELEASE reported")?,
    }
    let submission = submission(message);
    let (outcome, line, why) = match &done {
        Ok(line) => ("applied", Some(line.as_str()), None),
        Err(why) => ("refused", None, Some(why.as_str())),
    };
    let data = json!({
        "runner": me, "task": task, "submission": submission, "outcome": outcome,
        "line": line, "why": why,
    });
    let applied = stamped(
        REPORT_APPLIED,
        data,
        &format!("report-applied/{submission}"),
    );
    send(tx, &applied.subject(format!("{me}:{task}")))?;
    Ok(outcome)
}

/// Records what a runner made of a pick or comment verb sent to one of its reports.
pub(super) fn outcome(tx: &Transaction, message: &Message) -> rusqlite::Result<()> {
    let data = &message.data;
    let outcome = data["outcome"].as_str();
    if !matches!(outcome, Some("applied" | "refused")) {
        return Ok(());
    }
    tx.execute(
        "INSERT OR IGNORE INTO report_outcomes (submission, runner, outcome, line, why)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            data["submission"].as_str(),
            data["runner"].as_str(),
            outcome,
            data["line"].as_str(),
            data["why"].as_str()
        ],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pieces_join_back_to_the_text_and_each_stays_under_its_size_as_a_json_string() {
        let text = "a \"quote\", é, a \\ and a \u{1} control ".repeat(40);
        let pieces = pieces(&text, 64);
        assert_eq!(pieces.concat(), text);
        assert!(pieces.len() > 1);
        for piece in &pieces {
            let json = serde_json::to_string(piece).unwrap();
            assert!(json.len() - 2 <= 64, "{json}");
        }
    }

    #[test]
    fn a_report_in_parts_shows_once_every_part_is_there_and_the_older_revision_until_then() {
        let mut db = crate::state::memory();
        let tx = db.transaction().unwrap();
        tx.execute(
            "INSERT INTO remote_reports (runner, task, key, revision, written, put, report)
             VALUES ('a', 1, 'cli:1', 1, 1, 'now', '{\"greeting\":\"old\"}')",
            [],
        )
        .unwrap();
        let text = json!({"greeting": "new"}).to_string();
        let (head, tail) = text.split_at(5);

        let first = assembled(&tx, "a", 1, 2, 1, 2, tail).unwrap();
        let shown: String = tx
            .query_row("SELECT report FROM remote_reports", [], |row| row.get(0))
            .unwrap();
        let second = assembled(&tx, "a", 1, 2, 0, 2, head).unwrap();
        let stale = assembled(&tx, "a", 1, 1, 0, 2, head).unwrap();

        assert_eq!(
            (first, shown.as_str(), second, stale),
            (
                None,
                "{\"greeting\":\"old\"}",
                Some(json!({"greeting": "new"})),
                None
            )
        );
    }
}
