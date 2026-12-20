//! Retired abbots: `priory abbot retire` and `resume` publish `priory.abbot.set`, which every
//! runner applies in log order, and a retired abbot's triggers start no task but its messages,
//! whether their request reaches routing or admission after the retire. Only its message wakes
//! start workers.

use crate::route::TASK_REQUESTED;
use herdr_bus::Message;
use priory_factory::abbots::{message_abbot, messages, owner};
use priory_factory::factory::Factory;
use priory_intake::intake::ABBOT_SET;
use rusqlite::{Connection, OptionalExtension, Transaction, params};

/// Applies a retire or resume read from the log, or leaves another message to routing. Anyone can
/// publish on the log, so a malformed one is refused, never fatal.
pub(crate) fn handle(tx: &Transaction, message: &Message) -> rusqlite::Result<Option<()>> {
    if message.kind != ABBOT_SET {
        return Ok(None);
    }
    let abbot = message.data["abbot"].as_str().filter(|id| !id.is_empty());
    let outcome = match (abbot, message.data["retired"].as_bool()) {
        (Some(abbot), Some(retired)) => {
            tx.execute(
                "INSERT INTO abbot_states (abbot, retired, at, message) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (abbot) DO UPDATE SET retired = excluded.retired, at = excluded.at,
                   message = excluded.message",
                params![
                    abbot,
                    retired,
                    message.time.to_string(),
                    message.id.to_string()
                ],
            )?;
            "noted"
        }
        _ => "refused",
    };
    crate::state::record(tx, message, None, outcome, None)?;
    Ok(Some(()))
}

/// Whether the abbot `id` is retired.
fn retired(db: &Connection, id: &str) -> rusqlite::Result<bool> {
    Ok(db
        .query_row(
            "SELECT retired FROM abbot_states WHERE abbot = ?1",
            [id],
            |row| row.get(0),
        )
        .optional()?
        .unwrap_or(false))
}

/// Records a task request of a retired abbot's trigger as `retired`, with no task, and returns
/// whether it did. Its message trigger still starts a wake.
pub(crate) fn refused(
    tx: &Transaction,
    factory: &Factory,
    message: &Message,
) -> rusqlite::Result<bool> {
    if message.kind != TASK_REQUESTED {
        return Ok(false);
    }
    let trigger = message.data["trigger"].as_str().unwrap_or_default();
    if retired_wake(tx, factory, trigger)?.is_none() {
        return Ok(false);
    }
    crate::state::record(tx, message, None, "retired", None)?;
    Ok(true)
}

/// The retired abbot that owns `trigger`, unless it is the abbot's message trigger.
pub(crate) fn retired_wake<'a>(
    db: &Connection,
    factory: &'a Factory,
    trigger: &str,
) -> rusqlite::Result<Option<&'a str>> {
    let Some(abbot) = owner(factory, trigger) else {
        return Ok(None);
    };
    if message_abbot(factory, trigger).is_some() || !retired(db, abbot)? {
        return Ok(None);
    }
    Ok(Some(abbot))
}

/// Why the wake `wake` of the abbot `abbot` may not start a worker, if it may not: the abbot is
/// retired and `wake` is not its message wake.
pub(crate) fn worker_refused(
    db: &Connection,
    abbot: &str,
    wake: i64,
) -> rusqlite::Result<Option<String>> {
    if !retired(db, abbot)? {
        return Ok(None);
    }
    let trigger: Option<String> = db
        .query_row("SELECT trigger FROM tasks WHERE id = ?1", [wake], |row| {
            row.get(0)
        })
        .optional()?;
    if trigger.is_some_and(|trigger| trigger == messages(abbot)) {
        return Ok(None);
    }
    Ok(Some(format!(
        "retired: abbot {abbot} is retired; only its message wakes start workers"
    )))
}

/// Drops the new task `task` of a retired abbot's trigger, which its request reached before the
/// retire did, or a worker that a wake other than its message wake added, and returns whether it
/// did.
pub(crate) fn dropped(
    db: &Connection,
    factory: &Factory,
    task: i64,
    trigger: &str,
) -> rusqlite::Result<bool> {
    let reason = match trigger {
        "cli" => worker_dropped(db, task)?,
        _ => retired_wake(db, factory, trigger)?
            .map(|abbot| format!("retired: abbot {abbot} is retired")),
    };
    let Some(reason) = reason else {
        return Ok(false);
    };
    db.execute(
        "UPDATE tasks SET state = 'dropped', reason = ?2 WHERE id = ?1",
        params![task, reason],
    )?;
    Ok(true)
}

/// Why the worker `task` of a retired abbot may not start, if it may not: the wake it relates to
/// is not the abbot's message wake.
fn worker_dropped(db: &Connection, task: i64) -> rusqlite::Result<Option<String>> {
    let added: Option<(String, i64)> = db
        .query_row(
            "SELECT json_extract(tasks.labels, '$.abbot'), relations.other FROM tasks
             JOIN relations ON relations.task = tasks.id AND relations.kind = 'relates'
             JOIN tasks AS wakes ON wakes.id = relations.other
               AND json_extract(wakes.labels, '$.abbot') = json_extract(tasks.labels, '$.abbot')
               AND wakes.trigger != 'cli'
             WHERE tasks.id = ?1 AND json_extract(tasks.labels, '$.abbot') IS NOT NULL
             ORDER BY relations.other LIMIT 1",
            [task],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((abbot, wake)) = added else {
        return Ok(None);
    };
    worker_refused(db, &abbot, wake)
}
