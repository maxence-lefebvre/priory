//! A schedule trigger's last firing, read from the inbox: its slot, what its `pre` script or the
//! router decided, and the task it reached.

use priory_intake::intake::request_id;
use priory_intake::pre::DROPPED;
use rusqlite::{Connection, OptionalExtension};
use serde_json::{Value, json};

#[derive(Default)]
struct Last {
    scheduled: Option<String>,
    outcome: Option<String>,
    reason: Option<String>,
    task: Option<i64>,
    state: Option<String>,
    failed: Option<String>,
}

/// The inbox entry that decided a firing: its request, or the `pre` script's drop of it.
struct Decision {
    kind: String,
    data: String,
    task: Option<i64>,
    outcome: String,
    /// The reason routing gave, such as a skip's.
    routed: Option<String>,
}

/// The `last` fields of trigger `name`'s entry in `priory schedules`, each null before a firing
/// reached the inbox.
pub(super) fn of(db: &Connection, name: &str) -> rusqlite::Result<Value> {
    let last = read(db, name)?;
    Ok(json!({
        "last": last.scheduled, "last_outcome": last.outcome, "last_reason": last.reason,
        "last_task": last.task, "last_task_state": last.state, "last_failed": last.failed,
    }))
}

fn read(db: &Connection, name: &str) -> rusqlite::Result<Last> {
    let fired: Option<(String, Option<String>)> = db
        .query_row(
            "SELECT id, json_extract(data, '$.scheduled') FROM inbox
             WHERE type = 'schedule.fired' AND subject >= ?1 AND subject < ?2
               AND json_extract(data, '$.trigger') = ?3
             ORDER BY seq DESC LIMIT 1",
            // `A` follows `@`, so the range holds each `schedule:<name>@<slot>` subject.
            [
                format!("schedule:{name}@"),
                format!("schedule:{name}A"),
                name.to_owned(),
            ],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((source, scheduled)) = fired else {
        return Ok(Last::default());
    };
    let mut last = Last {
        scheduled,
        ..Last::default()
    };
    let Ok(source) = source.parse() else {
        return Ok(last);
    };
    // A request and the drop of it by a `pre` script share one id.
    let request = request_id(name, source).to_string();
    let decided = db
        .query_row(
            "SELECT type, data, task, outcome, reason FROM inbox WHERE id = ?1",
            [&request],
            |row| {
                Ok(Decision {
                    kind: row.get(0)?,
                    data: row.get(1)?,
                    task: row.get(2)?,
                    outcome: row.get(3)?,
                    routed: row.get(4)?,
                })
            },
        )
        .optional()?;
    let Some(Decision {
        kind,
        data,
        task,
        outcome,
        routed,
    }) = decided
    else {
        last.outcome = Some("pending".into());
        return Ok(last);
    };
    let data: Value = serde_json::from_str(&data).unwrap_or(Value::Null);
    if kind == DROPPED {
        last.outcome = Some("dropped".into());
        last.reason = data["reason"].as_str().map(str::to_owned).or(routed);
        last.failed = data["failed"].as_str().map(str::to_owned);
        return Ok(last);
    }
    last.failed = data["pre"]["failed"].as_str().map(str::to_owned);
    last.task = task;
    last.reason = match routed {
        None if outcome == "dropped" => model_drop(db, &request)?,
        routed => routed,
    };
    last.outcome = Some(outcome);
    if let Some(task) = task {
        let (state, reason): (Option<String>, Option<String>) = db
            .query_row(
                "SELECT state, reason FROM tasks WHERE id = ?1",
                [task],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?
            .unwrap_or_default();
        last.state = state;
        // The reason routing gave this firing, such as a skip, wins over the task's own.
        last.reason = last.reason.or(reason);
    }
    Ok(last)
}

/// The reason of the intake model's drop of `request`, such as `noise at 0.97`. A person's drop
/// stores none.
fn model_drop(db: &Connection, request: &str) -> rusqlite::Result<Option<String>> {
    db.query_row(
        "SELECT json_extract(data, '$.reason') FROM inbox
         WHERE type = ?1 AND json_extract(data, '$.request') = ?2
           AND subject = (SELECT subject FROM inbox WHERE id = ?2)
         ORDER BY seq DESC LIMIT 1",
        [DROPPED, request],
        |row| row.get(0),
    )
    .optional()
    .map(Option::flatten)
}
