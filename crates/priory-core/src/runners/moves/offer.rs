//! The owner's side of a move: since when each task waits for room, whether every runner reads
//! offers, and the offer of each task that waited `offer_after` to a runner with a live want.

use super::super::{HOLDER, lease, refusal, send, stamped, wants};
use super::FEATURE;
use jiff::Timestamp;
use priory_factory::factory::Factory;
use priory_factory::filters::Labels;
use priory_intake::intake::TASK_OFFERED as OFFERED;
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::{Value, json};
use std::collections::BTreeSet;

/// A task waits for room while its reason says so, or says it waits behind a task that does.
const WAITS_FOR_ROOM: &str = "state IN ('queued', 'ready')
  AND (substr(reason, 1, 14) = 'waits for room'
    OR (substr(reason, 1, 18) = 'waits behind task ' AND reason LIKE '%, which waits for room'))";

/// Another runner's live want, newest first by runner.
struct Want {
    runner: String,
    want: String,
    full: Value,
    clones: Vec<String>,
}

/// A task of this runner that may be offered.
struct Task {
    key: String,
    request: String,
    generation: i64,
    band: Option<String>,
    placed: bool,
    queued: String,
    since: Timestamp,
    reason: String,
    lane: Option<String>,
    trigger: String,
    repo: Option<String>,
    labels: Labels,
}

/// Each pass of the queue: notes since when each task waits for room, and with `[moves]` set,
/// offers each task that waited `offer_after` without a break to another runner's live want, in
/// queue order, one task per want, while every live runner reads offers.
pub(crate) fn offer(
    db: &mut Connection,
    factory: &Factory,
    me: &str,
    at: Timestamp,
) -> rusqlite::Result<()> {
    if factory.runners.len() < 2 {
        return Ok(());
    }
    let Some(moves) = factory.moves(me) else {
        return forget(db);
    };
    track(db, at)?;
    let tx = db.transaction()?;
    let off = gate(&tx, factory, me)?;
    note_off(&tx, off.as_deref())?;
    if off.is_some() || !moves.offer {
        return tx.commit();
    }
    let mut wants = live_wants(&tx, me)?;
    let after = moves.offer_after().as_secs() as i64;
    for task in candidates(&tx, me, at, after)? {
        if wants.is_empty() {
            break;
        }
        if pinned(factory, &task.labels) {
            continue;
        }
        let Some(index) = choose(&tx, factory, &task, &wants, moves.prefer_clones, at)? else {
            continue;
        };
        let want = wants.remove(index);
        let waited = at.duration_since(task.since).as_secs().max(0);
        let reason = task
            .reason
            .strip_prefix("waits for room: ")
            .unwrap_or(&task.reason);
        let data = json!({
            "key": task.key, "runner": me, "to": want.runner, "want": want.want,
            "generation": task.generation, "request": task.request, "reason": reason,
            "waited": waited, "band": task.band, "placed": task.placed, "queued": task.queued,
        });
        let name = format!("offer/{}/{}/{}", task.key, task.generation, want.want);
        send(
            &tx,
            &stamped(OFFERED, data, &name).subject(&task.key).time(at),
        )?;
    }
    tx.commit()
}

/// Without `[moves]`: drops the desk's note that moves are off and every wait for room, so that
/// `[moves]` set again starts each wait over. It reads first, so a pass with neither writes nothing.
fn forget(db: &Connection) -> rusqlite::Result<()> {
    let held: bool = db.query_row(
        "SELECT EXISTS (SELECT 1 FROM moves_off) OR EXISTS (SELECT 1 FROM room_waits)",
        [],
        |row| row.get(0),
    )?;
    if held {
        db.execute_batch("DELETE FROM moves_off; DELETE FROM room_waits;")?;
    }
    Ok(())
}

/// Keeps since when each task waits for room: a task that stops waiting, even once, starts over.
/// It reads first, so a pass that finds them as they were takes no write lock.
fn track(db: &Connection, at: Timestamp) -> rusqlite::Result<()> {
    let ids = |sql: &str| -> rusqlite::Result<BTreeSet<i64>> {
        db.prepare(sql)?.query_map([], |row| row.get(0))?.collect()
    };
    let waiting = ids(&format!("SELECT id FROM tasks WHERE {WAITS_FOR_ROOM}"))?;
    let kept = ids("SELECT task FROM room_waits")?;
    for task in kept.difference(&waiting) {
        db.execute("DELETE FROM room_waits WHERE task = ?1", [task])?;
    }
    for task in waiting.difference(&kept) {
        db.execute(
            "INSERT INTO room_waits (task, since) VALUES (?1, ?2)",
            params![task, at.to_string()],
        )?;
    }
    Ok(())
}

/// The runner that holds moves off, if one does: its newest alive message names no `offers`, so
/// its views would read a move as the task's end. A runner whose lease ended holds them off too,
/// as it may wake with that build and read the log since. A runner with no alive message holds
/// nothing off.
fn gate(tx: &Transaction, factory: &Factory, me: &str) -> rusqlite::Result<Option<String>> {
    for runner in factory.runners.keys().filter(|runner| *runner != me) {
        if lease(tx, runner)?.is_some() && !wants::has(tx, runner, FEATURE)? {
            return Ok(Some(runner.clone()));
        }
    }
    Ok(None)
}

/// The newest alive message this machine read: the log's own time.
pub(super) fn log_time(tx: &Connection) -> rusqlite::Result<Option<Timestamp>> {
    let log: Option<i64> = tx.query_row("SELECT max(alive) FROM leases", [], |row| row.get(0))?;
    Ok(log.and_then(|second| Timestamp::from_second(second).ok()))
}

/// Keeps the runner that holds moves off for the desk, writing only a change.
fn note_off(tx: &Transaction, off: Option<&str>) -> rusqlite::Result<()> {
    let noted: Option<String> = tx
        .query_row("SELECT runner FROM moves_off", [], |row| row.get(0))
        .optional()?;
    if noted.as_deref() == off {
        return Ok(());
    }
    match off {
        Some(runner) => tx.execute(
            "INSERT OR REPLACE INTO moves_off (id, runner) VALUES (1, ?1)",
            [runner],
        )?,
        None => tx.execute("DELETE FROM moves_off", [])?,
    };
    Ok(())
}

/// The other runners' live wants that no offer on the log or in the queue took yet, oldest first.
fn live_wants(tx: &Transaction, me: &str) -> rusqlite::Result<Vec<Want>> {
    let Some(log) = log_time(tx)? else {
        return Ok(Vec::new());
    };
    let rows = tx
        .prepare(
            "SELECT runner, want, time, data FROM runner_wants WHERE runner != ?1
               AND NOT EXISTS (SELECT 1 FROM offer_answers WHERE offer_answers.want = runner_wants.want)
               AND NOT EXISTS (SELECT 1 FROM sends
                 WHERE json_extract(sends.message, '$.type') = ?2
                   AND json_extract(sends.message, '$.data.want') = runner_wants.want)
             ORDER BY julianday(time), runner",
        )?
        .query_map(params![me, OFFERED], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows
        .into_iter()
        .filter(|(_, _, time, _)| {
            time.parse::<Timestamp>()
                .is_ok_and(|time| log.duration_since(time) < wants::LIFE)
        })
        .map(|(runner, want, _, data)| {
            let data: Value = serde_json::from_str(&data).unwrap_or_default();
            Want {
                runner,
                want,
                clones: serde_json::from_value(data["clones"].clone()).unwrap_or_default(),
                full: data["full"].clone(),
            }
        })
        .collect())
}

/// This runner's tasks that waited for room `after` seconds or more at `at`, in start order, that
/// nothing pins here: no run of them started, no person gave them, no lead, consult, investigator
/// or sweeper serves another task here, no batch holds them, none stacks on a task here, none has
/// an ask, whose answer stays here, and none of their messages waits to go out.
fn candidates(
    tx: &Transaction,
    me: &str,
    at: Timestamp,
    after: i64,
) -> rusqlite::Result<Vec<Task>> {
    let sql = format!(
        "SELECT tasks.key, claims.request, tasks.generation, tasks.band, tasks.position IS NOT NULL,
           coalesce(tasks.changed, tasks.created), room_waits.since, tasks.reason, tasks.lane,
           tasks.trigger, tasks.repo, tasks.labels
         FROM claims JOIN tasks ON tasks.id = {HOLDER}
           JOIN room_waits ON room_waits.task = tasks.id
         WHERE claims.runner = ?1 AND claims.hold = 'waiting' AND claims.published IS NOT 'kept'
           AND tasks.state IN ('queued', 'ready') AND tasks.batch IS NULL
           AND tasks.trigger NOT IN (?2, ?3, ?4, ?5)
           AND NOT EXISTS (SELECT 1 FROM runs WHERE runs.task = tasks.id)
           AND NOT EXISTS (SELECT 1 FROM actions WHERE actions.task = tasks.id)
           AND tasks.base_task IS NULL
           AND NOT EXISTS (SELECT 1 FROM asks WHERE asks.task = tasks.id)
           AND NOT EXISTS (SELECT 1 FROM task_offers WHERE task_offers.key = claims.key
             AND (claim IS NOT NULL OR unixepoch(?6) - unixepoch(task_offers.at) < 180))
           AND NOT EXISTS (SELECT 1 FROM inbox AS won WHERE won.seq = claims.won
             AND json_extract(won.data, '$.given') = 1)
           AND NOT EXISTS (SELECT 1 FROM sends
             WHERE json_extract(sends.message, '$.subject') = claims.key)
           AND unixepoch(?6) - unixepoch(room_waits.since) >= ?7
         ORDER BY {}",
        crate::state::START_ORDER
    );
    tx.prepare(&sql)?
        .query_map(
            params![
                me,
                crate::tools::LEAD_TRIGGER,
                crate::consult::TRIGGER,
                crate::stall::TRIGGER,
                crate::jam::TRIGGER,
                at.to_string(),
                after
            ],
            |row| {
                let since: String = row.get(6)?;
                let labels: Option<String> = row.get(11)?;
                Ok(Task {
                    key: row.get(0)?,
                    request: row.get(1)?,
                    generation: row.get(2)?,
                    band: row.get(3)?,
                    placed: row.get(4)?,
                    queued: row.get(5)?,
                    since: since.parse().unwrap_or(at),
                    reason: row.get::<_, Option<String>>(7)?.unwrap_or_default(),
                    lane: row.get(8)?,
                    trigger: row.get(9)?,
                    repo: row.get(10)?,
                    labels: labels
                        .and_then(|labels| serde_json::from_str(&labels).ok())
                        .unwrap_or_default(),
                })
            },
        )?
        .collect()
}

/// Whether a person pinned the task here: it came from a pool that names this runner.
fn pinned(factory: &Factory, labels: &Labels) -> bool {
    let Some(pool) = labels.get("pool") else {
        return false;
    };
    factory.keep_busy.as_ref().is_some_and(|keep_busy| {
        keep_busy
            .value
            .pools
            .iter()
            .any(|named| named.name == *pool && named.runner.is_some())
    })
}

/// The want `task` goes to, if one fits: its runner's filters accept the task now, as this
/// machine reads them, it is not full for the task's lane or trigger, and it declined the task
/// no more than an hour ago. With `prefer_clones`, a runner with a clone of the task's repository
/// goes first.
fn choose(
    tx: &Transaction,
    factory: &Factory,
    task: &Task,
    wants: &[Want],
    prefer_clones: bool,
    at: Timestamp,
) -> rusqlite::Result<Option<usize>> {
    let listed = |full: &Value, list: &str, name: Option<&str>| {
        name.is_some_and(|name| {
            full[list]
                .as_array()
                .is_some_and(|names| names.iter().any(|listed| listed == name))
        })
    };
    let mut fits = Vec::new();
    for (index, want) in wants.iter().enumerate() {
        let lane = task.lane.as_deref();
        let trigger = Some(task.trigger.as_str());
        let full = ["lanes", "review_lanes", "spend_lanes"]
            .iter()
            .any(|list| listed(&want.full, list, lane))
            || ["triggers", "spend_triggers"]
                .iter()
                .any(|list| listed(&want.full, list, trigger))
            || (lane.is_none() && want.full["review_no_lane"] == true);
        let declined: bool = tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM offer_declines WHERE key = ?1 AND runner = ?2
               AND unixepoch(?3) - unixepoch(at) < 3600)",
            params![task.key, want.runner, at.to_string()],
            |row| row.get(0),
        )?;
        if full || declined || refusal(factory, &want.runner, &task.labels, at).is_some() {
            continue;
        }
        fits.push(index);
    }
    let cloned = |index: &&usize| {
        task.repo
            .as_ref()
            .is_some_and(|repo| wants[**index].clones.contains(repo))
    };
    Ok(match prefer_clones {
        true => fits.iter().find(cloned).or(fits.first()).copied(),
        false => fits.first().copied(),
    })
}
