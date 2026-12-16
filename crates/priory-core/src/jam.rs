//! A jammed queue: its head waited for room, for any cause, longer than `[queue] jam_after`.
//! See `docs/design/queue-jams.md`.

use crate::room::Short;
use jiff::Timestamp;
use priory_factory::factory::{Factory, JAM};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde_json::{Value, json};
use std::time::Duration;

/// The trigger a jam agent's task names. No trigger file has a `/` in its name, so none collides.
pub const TRIGGER: &str = "priory/jam";
/// The key of every jam agent's task, so at most one is active.
const KEY: &str = "priory:jam";

const GB: f64 = (1u64 << 30) as f64;

/// What holds the room: each live run's memory promise and each held memory grant, oldest first.
/// The sweeper's and the jam agent's own runs free room, so they hold none.
fn holders(db: &Connection, factory: &Factory) -> rusqlite::Result<Vec<Value>> {
    let mut runs = db.prepare(
        "SELECT runs.task, tasks.band, runs.step, runs.agent, runs.started, runs.marked IS NOT NULL
         FROM runs JOIN tasks ON tasks.id = runs.task
         WHERE runs.ended IS NULL AND runs.harness IS NOT 'claude-cloud'
           AND tasks.trigger NOT IN (?1, ?2)
         ORDER BY runs.started, runs.id",
    )?;
    let mut holders = runs
        .query_map(params![crate::stall::TRIGGER, TRIGGER], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, Option<String>>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, bool>(5)?,
            ))
        })?
        .map(|run| {
            let (task, band, step, agent, since, marked) = run?;
            let declared = agent.as_ref().and_then(|name| factory.agents.get(name));
            let memory = crate::room::need(declared.map(|agent| &agent.value)).memory;
            Ok(json!({
                "holds": "run", "task": task, "band": band, "step": step, "agent": agent,
                "memory": format!("{:.1} GB", memory as f64 / GB), "since": since,
                "marked": marked,
            }))
        })
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut grants = db.prepare(
        "SELECT id, task, bytes, command, coalesce(granted, created) FROM grants
         WHERE state = 'held' ORDER BY coalesce(granted, created), id",
    )?;
    let grants = grants.query_map([], |row| {
        Ok(json!({
            "holds": "grant", "grant": row.get::<_, i64>(0)?,
            "task": row.get::<_, Option<i64>>(1)?,
            "memory": format!("{:.1} GB", row.get::<_, i64>(2)? as f64 / GB),
            "command": row.get::<_, String>(3)?, "since": row.get::<_, String>(4)?,
        }))
    })?;
    for grant in grants {
        holders.push(grant?);
    }
    Ok(holders)
}

/// One holder as the desk names it, such as `task 7 holds a 10.0 GB grant since 08:12`.
fn holder_line(holder: &Value) -> String {
    let since = holder["since"].as_str().unwrap_or_default();
    let since = since.get(11..16).unwrap_or(since);
    let memory = holder["memory"].as_str().unwrap_or_default();
    match (holder["holds"].as_str(), holder["task"].as_i64()) {
        (Some("grant"), Some(task)) => format!("task {task} holds a {memory} grant since {since}"),
        (Some("grant"), None) => format!("a person holds a {memory} grant since {since}"),
        (_, task) => {
            let task = task.unwrap_or_default();
            let marked = if holder["marked"] == true {
                ", stops at its next turn end"
            } else {
                ""
            };
            format!("task {task}'s run promises {memory} since {since}{marked}")
        }
    }
}

/// The jam's desk line: the head, what it lacks, and what holds the room.
fn line(task: i64, short: &Short, holders: &[Value]) -> String {
    let held = match holders {
        [] => "no run or grant holds room".to_owned(),
        holders => {
            let holders: Vec<_> = holders.iter().map(holder_line).collect();
            format!("held by {}", holders.join(", "))
        }
    };
    if short.resource == crate::room::UNMEASURED {
        return format!("task {task} waits for room it cannot measure; {held}");
    }
    format!(
        "task {task} waits for {}, short {}; {held}",
        short.resource, short.missing
    )
}

/// Opens, updates or ends the queue's jam. A jam keeps its start while some head waits for room,
/// whichever task heads the queue and whatever it lacks, and ends when no head waits.
pub(crate) fn record(
    db: &Connection,
    factory: &Factory,
    head: Option<(i64, &Short)>,
) -> rusqlite::Result<()> {
    let Some((task, short)) = head else {
        db.execute(
            "UPDATE jams SET ended = strftime('%Y-%m-%dT%H:%M:%SZ', 'now') WHERE ended IS NULL",
            [],
        )?;
        return Ok(());
    };
    let holders = holders(db, factory)?;
    let line = line(task, short, &holders);
    let holders = Value::from(holders).to_string();
    // Writing only a change keeps the state revision still while the queue stays jammed.
    db.execute(
        "UPDATE jams SET task = ?1, resource = ?2, missing = ?3, holders = ?4, line = ?5
         WHERE ended IS NULL AND (task IS NOT ?1 OR resource IS NOT ?2 OR missing IS NOT ?3
           OR holders IS NOT ?4 OR line IS NOT ?5)",
        params![task, short.resource, short.missing, holders, line],
    )?;
    db.execute(
        "INSERT INTO jams (task, resource, missing, holders, line) SELECT ?1, ?2, ?3, ?4, ?5
         WHERE NOT EXISTS (SELECT 1 FROM jams WHERE ended IS NULL)",
        params![task, short.resource, short.missing, holders, line],
    )?;
    Ok(())
}

/// No stall is open: a stall has its own alarm and its sweeper, so a jam stays silent during one.
const UNSTALLED: &str = "NOT EXISTS (SELECT 1 FROM stalls WHERE stalls.ended IS NULL)";

/// Turns the open jam into an alarm once its head waited `after` at `now`, with no stall open,
/// and queues its one push. `alarmed` outlives a restart, so the push is queued once.
pub(crate) fn alarm(db: &Connection, after: Duration, now: Timestamp) -> rusqlite::Result<()> {
    let tx = rusqlite::Transaction::new_unchecked(db, TransactionBehavior::Immediate)?;
    let due = (now - jiff::SignedDuration::try_from(after).unwrap_or_default())
        .strftime("%Y-%m-%dT%H:%M:%SZ")
        .to_string();
    let jam: Option<i64> = tx
        .query_row(
            &format!(
                "SELECT id FROM jams WHERE ended IS NULL AND alarmed IS NULL AND since <= ?1
                   AND {UNSTALLED}"
            ),
            [due],
            |row| row.get(0),
        )
        .optional()?;
    let Some(jam) = jam else {
        return tx.commit();
    };
    let queued = tx.execute(
        "INSERT INTO push_queue (kind, item, state) SELECT 'alarm', ?1, 'jam'
         WHERE EXISTS (SELECT 1 FROM push_subscriptions)",
        [jam],
    )?;
    tx.execute(
        "UPDATE jams SET alarmed = ?2, row = ?3 WHERE id = ?1",
        params![
            jam,
            now.strftime("%Y-%m-%dT%H:%M:%SZ").to_string(),
            (queued > 0).then(|| tx.last_insert_rowid())
        ],
    )?;
    tx.commit()
}

/// Whether `push_queue` row `row` is the push jam `jam` queued when it turned an alarm.
pub(crate) fn pushed(db: &Connection, jam: i64, row: i64) -> rusqlite::Result<bool> {
    db.query_row(
        "SELECT EXISTS (SELECT 1 FROM jams WHERE id = ?1 AND row = ?2)",
        params![jam, row],
        |row| row.get(0),
    )
}

/// Starts the jam agent's task at `start` of the `jam` workflow for the alarmed jam, once, unless a
/// stall is open. While an earlier jam agent is active, the jam waits for it to end. Its source
/// event carries the jam's facts, so the first prompt names them.
pub(crate) fn call_agent(
    db: &mut Connection,
    band: Option<&str>,
    start: &str,
    now: Timestamp,
) -> rusqlite::Result<()> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let due: Option<i64> = tx
        .query_row(
            &format!(
                "SELECT id FROM jams WHERE ended IS NULL AND alarmed IS NOT NULL
                   AND agent IS NULL AND {UNSTALLED}
                   AND NOT EXISTS (SELECT 1 FROM tasks WHERE key = ?1
                     AND state NOT IN ('done', 'failed', 'dropped'))"
            ),
            [KEY],
            |row| row.get(0),
        )
        .optional()?;
    let Some(jam) = due else {
        return Ok(());
    };
    let source = uuid::Uuid::new_v4().to_string();
    tx.execute(
        "INSERT INTO tasks
           (key, workflow, step, state, band, lane, lane_derived, trigger, source, entered)
         VALUES (?1, ?2, ?3, 'queued', ?4, 'priory/jam', 0, ?5, ?6,
           strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))",
        params![KEY, JAM, start, band, TRIGGER, source],
    )?;
    let task = tx.last_insert_rowid();
    tx.execute(
        "INSERT INTO owns (task, resource) VALUES (?1, ?2)",
        params![task, KEY],
    )?;
    let now = now.strftime("%Y-%m-%dT%H:%M:%SZ").to_string();
    tx.execute(
        "INSERT INTO inbox (id, type, time, data, links, task, outcome)
         SELECT ?2, 'priory.queue.jammed', strftime('%Y-%m-%dT%H:%M:%SZ', 'now'),
           json_object('task', task, 'resource', resource, 'missing', missing, 'since', since,
             'waited', CAST(round((julianday(?4) - julianday(since)) * 86400) AS INTEGER),
             'line', line, 'holders', json(holders)),
           '[]', ?3, 'created'
         FROM jams WHERE id = ?1",
        params![jam, source, task, now],
    )?;
    tx.execute(
        "UPDATE jams SET agent = ?2 WHERE id = ?1",
        params![jam, task],
    )?;
    tx.commit()
}

#[cfg(test)]
mod tests;
