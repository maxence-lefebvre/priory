//! Whose costs `priory costs` counts: each runner of the factory, and how late its costs may be.

use priory_intake::intake::STEP_COST;
use rusqlite::{Connection, OptionalExtension};
use serde_json::{Value, json};

/// Each of `runners` with `last_seen`, when its lease was last renewed, and `last_cost`, the time
/// of its newest cost this machine holds, or null.
pub(super) fn runners(db: &Connection, runners: &[String]) -> rusqlite::Result<Vec<Value>> {
    let me = crate::runners::me(db)?;
    runners
        .iter()
        .map(|runner| {
            let sent: Option<String> = db.query_row(
                "SELECT max(json_extract(data, '$.time')) FROM inbox
                 WHERE type = ?1 AND json_extract(data, '$.runner') = ?2",
                [STEP_COST, runner],
                |row| row.get(0),
            )?;
            let own = match me.as_deref() == Some(runner.as_str()) {
                true => own(db)?,
                false => None,
            };
            Ok(json!({
                "runner": runner,
                "last_seen": crate::runners::last_seen(db, runner)?,
                "last_cost": sent.max(own),
            }))
        })
        .collect()
}

/// The time of this runner's newest priced record.
fn own(db: &Connection) -> rusqlite::Result<Option<String>> {
    db.query_row(
        "SELECT time FROM trace
         WHERE type IN ('factory.handler.called', 'factory.summarizer.called',
             'factory.guide.called', 'factory.debate.turn_ended')
           OR (type = 'factory.step.ended'
           AND json_extract(event, '$.data.decider') = 'model'
           AND json_extract(event, '$.data.debate') IS NULL)
         ORDER BY seq DESC LIMIT 1",
        [],
        |row| row.get(0),
    )
    .optional()
}
