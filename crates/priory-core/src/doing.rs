//! What each task's agent is doing, in one sentence: its last tool call or message, read from its
//! transcript, or the `latestChange` of its progress. The newest source wins. Nothing is made up:
//! with no source, a task has no `doing` (docs/daemon/doing.md).

mod text;
mod words;

use crate::trace::Trace;
use jiff::Timestamp;
use priory_runtime::transcript::{self, Act, Cursor, Latest};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::Path;
use std::time::{Duration, Instant};

use text::Files;

/// How often a live run's transcript is read at most.
const READ_EVERY: Duration = Duration::from_secs(10);
pub(crate) use text::holds_secret;
pub(crate) use words::servers;
/// How much later the same sentence must be said for its new time to be kept.
const NEW_TIME: Duration = Duration::from_secs(60);
/// The sources, as `doing.source` names them.
pub(crate) const SOURCES: [&str; 3] = ["tool", "message", "progress"];

/// Where each live run's transcript was last read, and when.
#[derive(Default)]
pub(crate) struct Reading(HashMap<i64, (Cursor, Instant)>);

/// Reads the new end of each live run's transcript, at most once per `READ_EVERY`, and keeps its
/// newest tool call or message that may show as its task's `doing`, when it changed. A message
/// that may not show gives way to the act before it. A missing or unreadable transcript keeps the
/// task's last `doing`.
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
    let mut servers = None;
    for (run, task, path, worktree) in live {
        let last = reading.0.get(&run);
        if last.is_some_and(|(_, read)| at.duration_since(*read) < READ_EVERY) {
            continue;
        }
        let secrets =
            secrets.get_or_insert_with(|| crate::screen::secrets(&trace.factory.secret_envs()));
        let servers = servers.get_or_insert_with(|| words::servers(trace.factory));
        let worktree = worktree.as_deref().map(Path::new);
        let shown = |latest: &Latest| said(latest, worktree, secrets, servers, now);
        let Ok((said, cursor)) =
            transcript::latest(Path::new(&path), last.map(|(cursor, _)| cursor), shown)
        else {
            continue;
        };
        reading.0.insert(run, (cursor, at));
        if let Some((source, said, time)) = said {
            put(db, task, source, &said, time)?;
        }
    }
    Ok(())
}

/// The source, sentence and time `latest` shows as, or None when it may not show: a message whose
/// words may not, or a call whose file or tool name holds a secret. A time after `now` is `now`.
fn said(
    latest: &Latest,
    worktree: Option<&Path>,
    secrets: &[String],
    servers: &[String],
    now: Timestamp,
) -> Option<(&'static str, String, Timestamp)> {
    let (source, said) = match &latest.act {
        Act::Message(said) => {
            let files = worktree.map_or(Files::None, Files::In);
            ("message", text::message(said, secrets, files)?)
        }
        Act::File(_, name) | Act::Tool(name) if text::holds_secret(name, secrets) => return None,
        act => {
            let said = crate::screen::plain_line(&words::tool(act, worktree, servers)?);
            (
                "tool",
                Some(said).filter(|said| !text::holds_secret(said, secrets))?,
            )
        }
    };
    let time = latest
        .time
        .as_deref()
        .and_then(|time| time.parse::<Timestamp>().ok())
        .map_or(now, |time| time.min(now));
    Some((source, said, time))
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
    let worktree: Option<String> = db
        .query_row("SELECT worktree FROM tasks WHERE id = ?1", [task], |row| {
            row.get(0)
        })
        .optional()?
        .flatten();
    let files = worktree
        .as_deref()
        .map(Path::new)
        .map_or(Files::None, Files::In);
    match text::message(latest_change, &secrets, files) {
        Some(said) => put(db, task, "progress", &said, now),
        None => Ok(()),
    }
}

/// Keeps `said` from `source` at `time` as task `task`'s `doing`, unless its `doing` is newer or
/// the same. The same sentence said later keeps the later time once it is `NEW_TIME` later, since
/// each write raises the revision and makes every open page read again.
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
           AND ((excluded.source, excluded.text) IS NOT (doings.source, doings.text)
             OR unixepoch(excluded.time) >= unixepoch(doings.time) + ?5)",
        params![task, source, said, second(time), NEW_TIME.as_secs() as i64],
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

/// `doing` from another machine, posted at `posted`, kept only as this machine would show its
/// own, since that machine may run another release: a known source, a time no later than the post,
/// and a sentence that `words` would write for a tool, or whose every word may show for a
/// message, with no secret's shape and an MCP server of `servers`. None when it is not of that
/// shape.
pub(crate) fn received(doing: &Value, posted: Timestamp, servers: &[String]) -> Option<Value> {
    let source = doing["source"]
        .as_str()
        .filter(|source| SOURCES.contains(source))?;
    let time = doing["time"]
        .as_str()?
        .parse::<Timestamp>()
        .ok()?
        .min(posted);
    let said = crate::screen::plain_line(doing["text"].as_str()?);
    let said = match source {
        "tool" => Some(said)
            .filter(|said| words::written(said, servers) && !text::holds_secret(said, &[]))?,
        _ => text::message(&said, &[], Files::Shaped)?,
    };
    Some(json!({ "text": said, "source": source, "time": second(time) }))
}

#[cfg(test)]
mod tests;
