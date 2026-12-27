//! A jammed queue: its head waited for room, for any cause, longer than `[queue] jam_after`.
//! See `docs/design/queue-jams.md`.

use crate::room::Short;
use herdr_bus::Message;
use jiff::Timestamp;
use priory_factory::factory::{Factory, JAM};
use priory_intake::intake::JAM_POSTED;
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use serde_json::{Value, json};
use std::time::Duration;

pub(crate) mod tools;
mod words;

pub(crate) use words::attach as words;

/// The trigger a jam agent's task names. No trigger file has a `/` in its name, so none collides.
pub const TRIGGER: &str = "priory/jam";

/// The key of the jam agent's task on `runner`, so at most one is active per runner, and one
/// runner's claim never drops another runner's agent.
fn key(runner: Option<&str>) -> String {
    match runner {
        Some(runner) => format!("priory:jam:{runner}"),
        None => "priory:jam".to_owned(),
    }
}

/// This machine's own open jam: a jam with a runner is another runner's, kept from the log.
const OWN: &str = "runner IS NULL AND ended IS NULL";

const GB: f64 = (1u64 << 30) as f64;

/// What holds the room: each live run's memory promise and each held memory grant, oldest first.
/// It names every run the room counts, the sweeper's and the jam agent's too, with `is` set on
/// those two, so the list adds up to what the head lacks.
fn holders(db: &Connection, factory: &Factory) -> rusqlite::Result<Vec<Value>> {
    let mut runs = db.prepare(&format!(
        "SELECT runs.task, tasks.band, runs.step, runs.agent, runs.started, runs.marked IS NOT NULL,
           CASE tasks.trigger WHEN ?1 THEN 'sweeper' WHEN ?2 THEN 'jam agent' END, tasks.key,
           {}
         FROM runs JOIN tasks ON tasks.id = runs.task
         WHERE runs.ended IS NULL AND runs.harness IS NOT 'claude-cloud'
         ORDER BY runs.started, runs.id",
        crate::listing::TITLE
    ))?;
    let mut holders = runs
        .query_map(params![crate::stall::TRIGGER, TRIGGER], |row| {
            Ok((
                (
                    row.get::<_, i64>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, Option<String>>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, bool>(5)?,
                    row.get::<_, Option<String>>(6)?,
                ),
                (row.get::<_, String>(7)?, row.get::<_, Option<String>>(8)?),
            ))
        })?
        .map(|run| {
            let ((task, band, step, agent, since, marked, is), (key, title)) = run?;
            let declared = agent.as_ref().and_then(|name| factory.agents.get(name));
            let memory = crate::room::need(declared.map(|agent| &agent.value)).memory;
            Ok(json!({
                "holds": "run", "task": task, "key": key, "title": title, "band": band,
                "step": step, "agent": agent, "bytes": memory,
                "memory": format!("{:.1} GB", memory as f64 / GB), "since": since,
                "marked": marked, "is": is,
            }))
        })
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut grants = db.prepare(&format!(
        "SELECT grants.id, grants.task, grants.bytes, grants.command,
           coalesce(grants.granted, grants.created), tasks.key, {}
         FROM grants LEFT JOIN tasks ON tasks.id = grants.task
         WHERE grants.state = 'held' ORDER BY coalesce(grants.granted, grants.created), grants.id",
        crate::listing::TITLE
    ))?;
    let grants = grants.query_map([], |row| {
        let bytes = row.get::<_, i64>(2)?;
        Ok(json!({
            "holds": "grant", "grant": row.get::<_, i64>(0)?,
            "task": row.get::<_, Option<i64>>(1)?,
            "key": row.get::<_, Option<String>>(5)?, "title": row.get::<_, Option<String>>(6)?,
            "bytes": bytes, "memory": format!("{:.1} GB", bytes as f64 / GB),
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
            let is = holder["is"]
                .as_str()
                .map(|is| format!(" ({is})"))
                .unwrap_or_default();
            format!("task {task}{is}'s run promises {memory} since {since}{marked}")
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

/// Opens, updates or ends this machine's jam. A jam keeps its start while some head waits for
/// room, whichever task heads the queue and whatever it lacks, and ends when no head waits. On a
/// runner, the end of a jam that turned an alarm goes on the log.
pub(crate) fn record(
    db: &Connection,
    factory: &Factory,
    runner: Option<&str>,
    head: Option<(i64, &Short)>,
) -> rusqlite::Result<()> {
    let Some((task, short)) = head else {
        let alarmed: Option<i64> = db
            .query_row(
                &format!("SELECT id FROM jams WHERE {OWN} AND alarmed IS NOT NULL"),
                [],
                |row| row.get(0),
            )
            .optional()?;
        if let (Some(me), Some(jam)) = (runner, alarmed) {
            post(db, me, jam, "ended")?;
        }
        crate::state::update_any(
            db,
            "jams",
            "ended = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')",
            OWN,
            &[],
        )?;
        return Ok(());
    };
    let holders = holders(db, factory)?;
    let line = line(task, short, &holders);
    let holders = Value::from(holders).to_string();
    // Writing only a change keeps the state revision still while the queue stays jammed.
    crate::state::update_any(
        db,
        "jams",
        "task = ?1, resource = ?2, missing = ?3, holders = ?4, line = ?5",
        &format!(
            "{OWN} AND (task IS NOT ?1 OR resource IS NOT ?2 OR missing IS NOT ?3
               OR holders IS NOT ?4 OR line IS NOT ?5)"
        ),
        params![task, short.resource, short.missing, holders, line],
    )?;
    let open: bool = db.query_row(
        &format!("SELECT EXISTS (SELECT 1 FROM jams WHERE {OWN})"),
        [],
        |row| row.get(0),
    )?;
    if !open {
        db.execute(
            "INSERT INTO jams (task, resource, missing, holders, line) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![task, short.resource, short.missing, holders, line],
        )?;
    }
    Ok(())
}

/// Queues jam `jam` of runner `me` for the log as `state`, `opened` or `ended`, so a diocese shows
/// it.
fn post(db: &Connection, me: &str, jam: i64, state: &str) -> rusqlite::Result<()> {
    let data = db.query_row(
        &format!(
            "SELECT coalesce(tasks.key, ''), jams.resource, jams.missing, jams.line, jams.since,
               (SELECT json_group_array(json_object('holds', value ->> 'holds',
                   'task', value ->> 'task', 'key', value ->> 'key',
                   'title', nullif(value ->> 'title', ''),
                   'bytes', coalesce(value ->> 'bytes', 0), 'memory', value ->> 'memory',
                   'since', value ->> 'since', 'is', value ->> 'is',
                   'marked', json(CASE WHEN value ->> 'marked' THEN 'true' ELSE 'false' END)))
                 FROM json_each(jams.holders)), {}
             FROM jams LEFT JOIN tasks ON tasks.id = jams.task WHERE jams.id = ?1",
            crate::listing::TITLE
        ),
        [jam],
        |row| {
            let holders = row.get::<_, String>(5)?;
            Ok(json!({
                "runner": me, "state": state, "key": row.get::<_, String>(0)?,
                "title": row.get::<_, Option<String>>(6)?.filter(|title| !title.is_empty()),
                "resource": row.get::<_, String>(1)?, "missing": row.get::<_, Option<String>>(2)?,
                "line": row.get::<_, String>(3)?, "since": row.get::<_, String>(4)?,
                "holders": serde_json::from_str::<Value>(&holders).unwrap_or(json!([])),
            }))
        },
    )?;
    let posted =
        crate::runners::stamped(JAM_POSTED, data, &format!("jam/{me}/{jam}/{state}")).subject(me);
    crate::runners::send(db, &posted)
}

/// Keeps another runner's posted jam on this view-only machine's desk, at `now`. An opened jam
/// queues its push only when it is fresh: one older than `GAP` came from a backlog after an
/// outage, when its runner sent the push itself. An ended jam leaves the desk.
pub(crate) fn mirror(tx: &Transaction, message: &Message, now: Timestamp) -> rusqlite::Result<()> {
    let data = &message.data;
    let (Some(runner), Some(key), Some(resource), Some(line), Some(since)) = (
        data["runner"].as_str(),
        data["key"].as_str(),
        data["resource"].as_str(),
        data["line"].as_str(),
        data["since"].as_str(),
    ) else {
        return Ok(());
    };
    // A new posted jam ends the one before it, whose end may be lost or still on its way.
    forget(tx, runner)?;
    if data["state"] != "opened" {
        return Ok(());
    }
    let alarmed = message.time.strftime("%Y-%m-%dT%H:%M:%SZ").to_string();
    // An older runner sends no holders: its jam then draws its short title alone.
    let holders = data["holders"]
        .as_array()
        .map_or_else(|| json!([]), |holders| json!(holders));
    tx.execute(
        "INSERT INTO jams (runner, task, resource, missing, holders, line, since, alarmed)
         VALUES (?1, coalesce((SELECT id FROM tasks WHERE key = ?2), 0), ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            runner,
            key,
            resource,
            data["missing"].as_str(),
            holders.to_string(),
            format!("on {runner}: {line}"),
            since,
            alarmed
        ],
    )?;
    let jam = tx.last_insert_rowid();
    tx.execute(
        "INSERT INTO jam_heads (jam, key, title) VALUES (?1, nullif(?2, ''), ?3)",
        params![jam, key, data["title"].as_str()],
    )?;
    if now.duration_since(message.time) > crate::runners::GAP {
        return Ok(());
    }
    let queued = tx.execute(
        "INSERT INTO push_queue (kind, item, state) SELECT 'alarm', ?1, 'jam'
         WHERE EXISTS (SELECT 1 FROM push_subscriptions)",
        [jam],
    )?;
    if queued > 0 {
        tx.execute(
            "UPDATE jams SET row = ?2 WHERE id = ?1",
            params![jam, tx.last_insert_rowid()],
        )?;
    }
    Ok(())
}

/// Whether this runner has an open jam that turned an alarm, which its alive message says, so a
/// diocese ends its copy once the runner says it has none.
pub(crate) fn open(db: &Connection) -> rusqlite::Result<bool> {
    db.query_row(
        &format!("SELECT EXISTS (SELECT 1 FROM jams WHERE {OWN} AND alarmed IS NOT NULL)"),
        [],
        |row| row.get(0),
    )
}

/// Ends the open jam this view-only machine keeps for `runner`.
pub(crate) fn forget(db: &Connection, runner: &str) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE jams SET ended = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')
         WHERE runner = ?1 AND ended IS NULL",
        [runner],
    )?;
    Ok(())
}

/// Ends each kept jam whose runner is gone at `now`, retired or lost, since no message of its
/// will end it.
pub(crate) fn forget_gone(
    db: &Connection,
    factory: &Factory,
    now: Timestamp,
) -> rusqlite::Result<()> {
    let runners: Vec<String> = db
        .prepare("SELECT DISTINCT runner FROM jams WHERE runner IS NOT NULL AND ended IS NULL")?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for runner in runners {
        if crate::runners::gone(db, factory, &runner, now)? {
            forget(db, &runner)?;
        }
    }
    Ok(())
}

/// No stall is open: a stall has its own alarm and its sweeper, so a jam stays silent during one.
const UNSTALLED: &str = "NOT EXISTS (SELECT 1 FROM stalls WHERE stalls.ended IS NULL)";

/// Turns this machine's open jam into an alarm once its head waited `after` at `now`, with no stall
/// open, and queues its one push. On a runner, the jam goes on the log. `alarmed` outlives a
/// restart, so the push is queued once.
pub(crate) fn alarm(
    db: &Connection,
    runner: Option<&str>,
    after: Duration,
    now: Timestamp,
) -> rusqlite::Result<()> {
    let due = (now - jiff::SignedDuration::try_from(after).unwrap_or_default())
        .strftime("%Y-%m-%dT%H:%M:%SZ")
        .to_string();
    let jam = |db: &Connection| -> rusqlite::Result<Option<i64>> {
        db.query_row(
            &format!(
                "SELECT id FROM jams WHERE {OWN} AND alarmed IS NULL AND since <= ?1
                   AND {UNSTALLED}"
            ),
            [&due],
            |row| row.get(0),
        )
        .optional()
    };
    // Read first, so a pass with no alarm due takes no write lock.
    if jam(db)?.is_none() {
        return Ok(());
    }
    let tx = rusqlite::Transaction::new_unchecked(db, TransactionBehavior::Immediate)?;
    let Some(jam) = jam(&tx)? else {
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
    if let Some(me) = runner {
        post(&tx, me, jam, "opened")?;
    }
    tx.commit()
}

/// Whether jam `jam` is this machine's own, when `push_queue` row `row` is the push it queued on
/// turning an alarm, or on a diocese, on coming from the log. None for any other row.
pub(crate) fn pushed(db: &Connection, jam: i64, row: i64) -> rusqlite::Result<Option<bool>> {
    db.query_row(
        "SELECT runner IS NULL FROM jams WHERE id = ?1 AND row = ?2",
        params![jam, row],
        |row| row.get(0),
    )
    .optional()
}

/// Starts the jam agent's task at `start` of the `jam` workflow for this machine's alarmed jam,
/// once, unless a stall is open. While an earlier jam agent of this runner is active, the jam waits
/// for it to end. Its source event carries the jam's facts, so the first prompt names them.
pub(crate) fn call_agent(
    db: &mut Connection,
    runner: Option<&str>,
    band: Option<&str>,
    start: &str,
    now: Timestamp,
) -> rusqlite::Result<()> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let due: Option<i64> = tx
        .query_row(
            &format!(
                "SELECT id FROM jams WHERE {OWN} AND alarmed IS NOT NULL
                   AND agent IS NULL AND {UNSTALLED}
                   AND NOT EXISTS (SELECT 1 FROM tasks WHERE key = ?1
                     AND state NOT IN ('done', 'failed', 'dropped'))"
            ),
            [key(runner)],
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
        params![key(runner), JAM, start, band, TRIGGER, source],
    )?;
    let task = tx.last_insert_rowid();
    tx.execute(
        "INSERT INTO owns (task, resource) VALUES (?1, ?2)",
        params![task, key(runner)],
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
