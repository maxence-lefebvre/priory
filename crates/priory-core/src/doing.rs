//! What each task's agent is doing, in one sentence: its last tool call or message, read from its
//! transcript, or the `latestChange` of its progress. The newest source wins. Nothing is made up:
//! with no source, a task has no `doing` (docs/daemon/doing.md).

mod text;
mod words;

use crate::trace::Trace;
use jiff::Timestamp;
use priory_runtime::transcript::{self, Act, Cursor};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::Path;
use std::time::{Duration, Instant};

use text::LONGEST;

/// How often a live run's transcript is read at most.
const READ_EVERY: Duration = Duration::from_secs(10);
/// The sources, as `doing.source` names them.
pub(crate) const SOURCES: [&str; 3] = ["tool", "message", "progress"];

/// Where each live run's transcript was last read, and when.
#[derive(Default)]
pub(crate) struct Reading(HashMap<i64, (Cursor, Instant)>);

/// Reads the new end of each live run's transcript, at most once per `READ_EVERY`, and keeps its
/// newest tool call or message as its task's `doing` when it changed. A missing or unreadable
/// transcript keeps the task's last `doing`.
pub(crate) fn read(
    db: &Connection,
    trace: &Trace,
    reading: &mut Reading,
    now: Timestamp,
    at: Instant,
) -> rusqlite::Result<()> {
    let live: Vec<(i64, i64, String, Option<String>)> = db
        .prepare(
            "SELECT runs.id, runs.task, runs.transcript, tasks.worktree
             FROM runs JOIN tasks ON tasks.id = runs.task
             WHERE runs.ended IS NULL AND runs.transcript IS NOT NULL",
        )?
        .query_map([], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    reading
        .0
        .retain(|run, _| live.iter().any(|(id, ..)| id == run));
    let mut secrets = None;
    for (run, task, path, worktree) in live {
        let last = reading.0.get(&run);
        if last.is_some_and(|(_, read)| at.duration_since(*read) < READ_EVERY) {
            continue;
        }
        let Ok((latest, cursor)) =
            transcript::latest(Path::new(&path), last.map(|(cursor, _)| cursor))
        else {
            continue;
        };
        reading.0.insert(run, (cursor, at));
        let Some(latest) = latest else {
            continue;
        };
        let secrets =
            secrets.get_or_insert_with(|| crate::screen::secrets(&trace.factory.secret_envs()));
        let (source, said) = match &latest.act {
            Act::Message(said) => ("message", text::message(said, secrets)),
            act => (
                "tool",
                words::tool(act, worktree.as_deref().map(Path::new))
                    .and_then(|said| text::tool(&said, secrets)),
            ),
        };
        let Some(said) = said else {
            continue;
        };
        let time = latest
            .time
            .and_then(|time| time.parse::<Timestamp>().ok())
            .filter(|time| *time <= now)
            .unwrap_or(now);
        put(db, task, source, &said, time)?;
    }
    Ok(())
}

/// Keeps `latestChange` of a progress call as task `task`'s `doing`, at `now`.
pub(crate) fn progressed(
    db: &Connection,
    trace: &Trace,
    task: i64,
    latest_change: &str,
    now: Timestamp,
) -> rusqlite::Result<()> {
    let secrets = crate::screen::secrets(&trace.factory.secret_envs());
    match text::message(latest_change, &secrets) {
        Some(said) => put(db, task, "progress", &said, now),
        None => Ok(()),
    }
}

/// Keeps `said` from `source` as task `task`'s `doing`, unless its `doing` is newer, or the same.
fn put(
    db: &Connection,
    task: i64,
    source: &str,
    said: &str,
    time: Timestamp,
) -> rusqlite::Result<()> {
    db.execute(
        "INSERT INTO doings (task, source, text, time) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT (task) DO UPDATE SET source = excluded.source, text = excluded.text,
           time = excluded.time
         WHERE excluded.time >= doings.time
           AND (excluded.source, excluded.text) IS NOT (doings.source, doings.text)",
        params![task, source, said, second(time)],
    )?;
    Ok(())
}

/// `time` to the second, so the stored times compare as text.
fn second(time: Timestamp) -> String {
    Timestamp::from_second(time.as_second())
        .unwrap_or(time)
        .to_string()
}

/// Task `task`'s `doing`, as the task view serves it: its text, source and time. None with no source.
pub(crate) fn json(db: &Connection, task: i64) -> rusqlite::Result<Option<Value>> {
    db.query_row(
        "SELECT source, text, time FROM doings WHERE task = ?1",
        [task],
        |row| {
            Ok(json!({
                "text": row.get::<_, String>(1)?,
                "source": row.get::<_, String>(0)?,
                "time": row.get::<_, String>(2)?,
            }))
        },
    )
    .optional()
}

/// `doing` from another machine, cleaned as this one cleans its own: a known source, a time, and a
/// text on one line with no escape or control character, at most `LONGEST` characters. None when
/// it is not of that shape.
pub(crate) fn received(doing: &Value) -> Option<Value> {
    let source = doing["source"]
        .as_str()
        .filter(|source| SOURCES.contains(source))?;
    let time = doing["time"].as_str()?.parse::<Timestamp>().ok()?;
    let said = crate::screen::plain_line(doing["text"].as_str()?);
    let said: String = said.split_whitespace().collect::<Vec<_>>().join(" ");
    let said: String = said.chars().take(LONGEST).collect();
    (!said.is_empty()).then(|| json!({ "text": said, "source": source, "time": second(time) }))
}

#[cfg(test)]
mod tests;
