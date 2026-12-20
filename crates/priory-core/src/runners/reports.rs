//! A runner posts each report of its tasks on the log, and every other machine keeps the newest
//! post, so every view shows every runner's reports. A person's pick or comment verb on another
//! runner's report goes to that runner, which applies it and says so (docs/daemon/runners.md).

use super::{Error, send, stamped, submission};
use crate::sections::{self, Choice, Comment, Remark};
use crate::trace::Trace;
use herdr_bus::Message;
use priory_factory::factory::Factory;
use priory_intake::intake::{REPORT_APPLIED, REPORT_COMMENTED, REPORT_POSTED};
use rusqlite::{Transaction, params};
use serde_json::{Value, json};

/// How many reports one tick posts.
const CHUNK: i64 = 20;
/// The most bytes a post's report holds, with room for the other fields: past that its sections
/// stay on its runner.
const POST: usize = 63 * 1024;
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
        let size = serde_json::to_vec(&report).map_or(0, |bytes| bytes.len());
        let mut data = json!({
            "runner": me, "task": task, "key": key, "revision": revision, "written": written,
            "put": put,
        });
        if size > POST {
            report["sections"] = json!([]);
            data["cut"] = json!(size);
        }
        data["report"] = report;
        let message = stamped(
            REPORT_POSTED,
            data,
            &format!("report/{me}/{task}/{revision}"),
        );
        send(tx, &message.subject(&key))?;
        tx.execute(
            "INSERT INTO report_posts (task, revision) VALUES (?1, ?2)
             ON CONFLICT (task) DO UPDATE SET revision = excluded.revision",
            params![task, revision],
        )?;
    }
    Ok(())
}

/// Keeps another runner's report post, its newest revision over the older. The inbox keeps no
/// report post, so a post read again changes nothing.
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
    if !data["report"].is_object() {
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
            data["report"].to_string(),
            data["cut"].as_i64()
        ],
    )?;
    Ok(())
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
