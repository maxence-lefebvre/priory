//! Retired abbots: `priory abbot retire` and `resume` publish `priory.abbot.set`, which every
//! runner applies in log order, and a retired abbot's triggers request no task but its messages.

use crate::route::TASK_REQUESTED;
use herdr_bus::Message;
use priory_factory::abbots::{message_abbot, owner};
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
pub(crate) fn retired(db: &Connection, id: &str) -> rusqlite::Result<bool> {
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
    let Some(abbot) = owner(factory, trigger) else {
        return Ok(false);
    };
    if message_abbot(factory, trigger).is_some() || !retired(tx, abbot)? {
        return Ok(false);
    }
    crate::state::record(tx, message, None, "retired", None)?;
    Ok(true)
}
