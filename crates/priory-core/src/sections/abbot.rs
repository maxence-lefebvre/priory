//! A person's comments, reply or reopen on a report whose task ended, as one message to the abbot
//! that wrote it: queued in the write's transaction, then published on the log as `priory abbot
//! say` publishes a message, under a key that makes a second publish the same message.

use super::threads::{self, Named, Woken};
use priory_factory::factory::Factory;
use rusqlite::{Connection, Transaction, params};

/// The longest message to an abbot, in bytes, which keeps each of its log posts under 64 KB.
pub const MESSAGE_BYTES: usize = 60 * 1024;

/// How the message to the abbot names task `task`'s report: by what Priory knows, its date when it
/// is one, its task and the task's state, with its headline to quote under them.
pub(super) fn named(tx: &Transaction, task: i64, state: &str) -> rusqlite::Result<Named> {
    let (date, headline): (Option<String>, Option<String>) = tx.query_row(
        "SELECT json_extract(report, '$.date'),
           coalesce(json_extract(report, '$.headline'), json_extract(report, '$.greeting'))
         FROM reports WHERE task = ?1",
        [task],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let date = date.filter(|date| date.parse::<jiff::civil::Date>().is_ok());
    let of = date.map(|date| format!(" of {date}")).unwrap_or_default();
    Ok(Named {
        words: format!("your report{of}, from task {task}, which is {state}"),
        headline: headline.filter(|headline| !headline.is_empty()),
    })
}

/// The number of the first comment of `woken` that takes the block for `report` past
/// `MESSAGE_BYTES`, if one does.
pub(super) fn too_long(woken: &[Woken], report: &Named) -> Option<usize> {
    (1..=woken.len())
        .find(|count| threads::wake_block(&woken[..*count], report).len() > MESSAGE_BYTES)
}

/// Why a message of `bytes` to abbot `abbot` is refused, if it is.
pub(super) fn refused(bytes: usize) -> Option<String> {
    (bytes > MESSAGE_BYTES).then(|| {
        format!("the message to its abbot would be {bytes} bytes, past the {MESSAGE_BYTES} a log post holds")
    })
}

/// Queues `text` for abbot `abbot`, under a new key, to publish once `tx` commits.
pub(super) fn queue(tx: &Transaction, abbot: &str, text: &str) -> rusqlite::Result<()> {
    tx.execute(
        "INSERT INTO abbot_deliveries (key, abbot, text) VALUES (?1, ?2, ?3)",
        params![uuid::Uuid::new_v4().to_string(), abbot, text],
    )?;
    Ok(())
}

/// Publishes every queued message to its abbot, each under its key, so publishing one twice adds
/// nothing, and drops it once published. A message whose abbot no longer takes messages is dropped
/// too. Returns why each one that failed is not published, or was dropped.
pub(crate) fn publish(db: &Connection, factory: &Factory) -> rusqlite::Result<Vec<String>> {
    let queued = db
        .prepare("SELECT key, abbot, text FROM abbot_deliveries ORDER BY rowid")?
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut failed = Vec::new();
    for (key, abbot, text) in queued {
        let trigger = factory
            .triggers
            .get(&priory_factory::abbots::messages(&abbot))
            .map(|trigger| &trigger.value);
        let Some(trigger) = trigger else {
            db.execute("DELETE FROM abbot_deliveries WHERE key = ?1", [&key])?;
            failed.push(format!(
                "a message to abbot {abbot} is dropped: the factory has no message trigger for it now"
            ));
            continue;
        };
        let id = uuid::Uuid::parse_str(&key).ok();
        match priory_intake::abbot::say_on(factory.log(), &abbot, Some(trigger), &text, id, None) {
            Ok(_) => {
                db.execute("DELETE FROM abbot_deliveries WHERE key = ?1", [&key])?;
            }
            Err(error) => failed.push(format!(
                "a message to abbot {abbot} is not published: {error}"
            )),
        }
    }
    Ok(failed)
}

#[cfg(test)]
#[path = "abbot_tests.rs"]
mod tests;
