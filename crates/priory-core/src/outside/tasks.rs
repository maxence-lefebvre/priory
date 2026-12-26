//! An outside ask that a session asked as an MCP task. Only the session that asked reads the task.
//! A poll is one indexed read until the ask is decided; that poll collects the queued delivery, so
//! the answer reaches the session once.

use super::Call;
use crate::deliver;
use priory_runtime::mcp::tasks::{POLL_MS, UNKNOWN};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

const NOW: &str = "strftime('%Y-%m-%dT%H:%M:%SZ', 'now')";

/// Starts the task that follows ask `ask` for `owner`, and returns it. The owner's older tasks of
/// the same ask end, so a revised ask wakes the session once.
pub(super) fn create(db: &Connection, ask: i64, owner: &str) -> rusqlite::Result<String> {
    db.execute(
        &format!(
            "UPDATE ask_tasks SET cancelled = {NOW}
             WHERE ask = ?1 AND owner = ?2 AND cancelled IS NULL"
        ),
        params![ask, owner],
    )?;
    let id = format!("ask-{ask}-{}", uuid::Uuid::new_v4().simple());
    db.execute(
        "INSERT INTO ask_tasks (id, ask, owner) VALUES (?1, ?2, ?3)",
        params![id, ask, owner],
    )?;
    let task = read(db, &id, owner)?.expect("the task was just stored");
    Ok(task.to_string())
}

/// Answers `tasks/get`: the task's state, with the answer once a person decided the ask.
pub(super) fn get(db: &Connection, call: &Call) -> rusqlite::Result<Result<String, String>> {
    let (Some(id), Some(owner)) = (call.arguments["taskId"].as_str(), call.task.as_deref()) else {
        return Ok(Err(UNKNOWN.to_owned()));
    };
    Ok(read(db, id, owner)?
        .map(|task| task.to_string())
        .ok_or_else(|| UNKNOWN.to_owned()))
}

/// Answers `tasks/cancel`: the session stops following the ask, which stays on the desk. A
/// delivery that waited for this session's poll starts now.
pub(super) fn cancel(db: &Connection, call: &Call) -> rusqlite::Result<Result<String, String>> {
    let (Some(id), Some(owner)) = (call.arguments["taskId"].as_str(), call.task.as_deref()) else {
        return Ok(Err(UNKNOWN.to_owned()));
    };
    let ask: Option<i64> = db
        .query_row(
            "SELECT ask FROM ask_tasks WHERE id = ?1 AND owner = ?2",
            params![id, owner],
            |row| row.get(0),
        )
        .optional()?;
    let Some(ask) = ask else {
        return Ok(Err(UNKNOWN.to_owned()));
    };
    db.execute(
        &format!("UPDATE ask_tasks SET cancelled = {NOW} WHERE id = ?1 AND cancelled IS NULL"),
        [id],
    )?;
    db.execute(
        &format!(
            "UPDATE deliveries SET due = {NOW}
             WHERE ask = ?1 AND state = 'queued' AND due > {NOW}
               AND NOT EXISTS (SELECT 1 FROM ask_tasks
                 WHERE ask_tasks.ask = ?1 AND ask_tasks.cancelled IS NULL)"
        ),
        [ask],
    )?;
    Ok(Ok("{}".to_owned()))
}

/// What one poll reads: the task, its ask, and the ask's latest delivery and who collected it.
struct Row {
    created: String,
    cancelled: Option<String>,
    name: String,
    revision: i64,
    answer: Option<String>,
    answered: Option<String>,
    withdrawn: Option<String>,
    withdrawn_at: Option<String>,
    by: Option<String>,
    delivery: Option<i64>,
    delivery_state: Option<String>,
    collected_by: Option<String>,
}

/// The query of one poll, by the task's primary key and the deliveries' index on the ask.
pub(crate) const POLL: &str = "SELECT ask_tasks.created, ask_tasks.cancelled,
   coalesce(asks.name, CAST(asks.id AS TEXT)), asks.revision, asks.answer, asks.answered,
   asks.withdrawn_reason, asks.withdrawn_at, asks.answered_by,
   deliveries.id, deliveries.state, delivery_collections.task
 FROM ask_tasks JOIN asks ON asks.id = ask_tasks.ask
 LEFT JOIN deliveries ON deliveries.id = (SELECT max(id) FROM deliveries
   WHERE deliveries.ask = asks.id AND deliveries.revision = asks.revision)
 LEFT JOIN delivery_collections ON delivery_collections.delivery = deliveries.id
 WHERE ask_tasks.id = ?1 AND ask_tasks.owner = ?2";

/// The task `id` as `owner` sees it, or none when it is not theirs.
fn read(db: &Connection, id: &str, owner: &str) -> rusqlite::Result<Option<Value>> {
    let row = db
        .query_row(POLL, params![id, owner], |row| {
            Ok(Row {
                created: row.get(0)?,
                cancelled: row.get(1)?,
                name: row.get(2)?,
                revision: row.get(3)?,
                answer: row.get(4)?,
                answered: row.get(5)?,
                withdrawn: row.get(6)?,
                withdrawn_at: row.get(7)?,
                by: row.get(8)?,
                delivery: row.get(9)?,
                delivery_state: row.get(10)?,
                collected_by: row.get(11)?,
            })
        })
        .optional()?;
    let Some(row) = row else {
        return Ok(None);
    };
    let mut task = json!({
        "taskId": id,
        "createdAt": row.created,
        "lastUpdatedAt": row.created,
        "ttlMs": null,
        "pollIntervalMs": POLL_MS,
    });
    let name = &row.name;
    if let Some(cancelled) = &row.cancelled {
        task["status"] = json!("cancelled");
        task["statusMessage"] = json!(format!(
            "This session no longer follows ask {name}. It stays on the desk: read its answer with asks."
        ));
        task["lastUpdatedAt"] = json!(cancelled);
        return Ok(Some(task));
    }
    let decided = match (&row.answer, row.withdrawn.as_deref()) {
        (Some(answer), _) => Some((
            row.answered.clone(),
            deliver::message(name, row.revision, Some(answer), row.by.as_deref()),
        )),
        (None, Some("dismissed")) => Some((
            row.withdrawn_at.clone(),
            deliver::message(name, row.revision, None, row.by.as_deref()),
        )),
        (None, Some(_)) => Some((
            row.withdrawn_at.clone(),
            format!("Ask {name} was withdrawn without an answer. Continue your task."),
        )),
        (None, None) => None,
    };
    let Some((at, text)) = decided else {
        task["status"] = json!("working");
        task["statusMessage"] = json!(format!("Ask {name} waits for a person on the desk."));
        return Ok(Some(task));
    };
    let reached = match (row.delivery, row.delivery_state, row.collected_by) {
        (_, _, Some(_)) | (None, _, _) => Reached::NotYet,
        (Some(delivery), Some(state), None) if state == "queued" => {
            match collect(db, delivery, id)? {
                true => Reached::NotYet,
                // The delivery started after this poll read it: answer as for its state now.
                false => Reached::of(&delivery_state(db, delivery)?),
            }
        }
        (Some(_), state, None) => Reached::of(&state.unwrap_or_default()),
    };
    let text = match reached {
        Reached::NotYet => text,
        Reached::Typing => {
            task["status"] = json!("working");
            task["statusMessage"] = json!(format!(
                "The answer to ask {name} is being typed into this session as a message."
            ));
            return Ok(Some(task));
        }
        Reached::Already => format!(
            "The answer to ask {name} (revision {}) already reached this session as a message: act on it once.",
            row.revision
        ),
    };
    task["status"] = json!("completed");
    task["lastUpdatedAt"] = json!(at.unwrap_or(row.created));
    task["result"] = json!({ "content": [{ "type": "text", "text": text }], "isError": false });
    Ok(Some(task))
}

/// Whether the `deliver` command brought a decided ask's answer to the session.
enum Reached {
    /// It did not, and will not: no delivery, a collected one, or a failed one. The poll gives the
    /// answer.
    NotYet,
    /// Its command runs, and may still fail: the task waits for its end.
    Typing,
    /// It typed the answer: the poll gives no second copy.
    Already,
}

impl Reached {
    fn of(state: &str) -> Reached {
        match state {
            "delivered" => Reached::Already,
            "failed" => Reached::NotYet,
            _ => Reached::Typing,
        }
    }
}

fn delivery_state(db: &Connection, delivery: i64) -> rusqlite::Result<String> {
    db.query_row(
        "SELECT state FROM deliveries WHERE id = ?1",
        [delivery],
        |row| row.get(0),
    )
}

/// Marks the queued delivery `delivery` delivered by the poll of task `task`, so `deliver` never
/// types it, and says whether it did. A delivery that started meanwhile is left to run.
fn collect(db: &Connection, delivery: i64, task: &str) -> rusqlite::Result<bool> {
    let taken = db.execute(
        &format!(
            "UPDATE deliveries SET state = 'delivered', ended = {NOW}, error = NULL
             WHERE id = ?1 AND state = 'queued'"
        ),
        [delivery],
    )?;
    if taken == 1 {
        db.execute(
            "INSERT OR IGNORE INTO delivery_collections (delivery, task) VALUES (?1, ?2)",
            params![delivery, task],
        )?;
    }
    Ok(taken == 1)
}

#[cfg(test)]
mod tests {
    use rusqlite::Connection;

    /// A state with ask 1 answered, followed by task `t` of session `s`, and its queued delivery.
    fn answered() -> Connection {
        let db = crate::state::memory();
        db.execute_batch(
            "INSERT INTO asks (id, kind, name, question, options, session, answer, answered, answered_by)
               VALUES (1, 'outside', 'cache.ship', 'Ship?', '[]', 't9', 'ship', '2026-12-26T00:00:00Z', 'person');
             INSERT INTO ask_tasks (id, ask, owner) VALUES ('t', 1, 's');
             INSERT INTO deliveries (ask, revision, session, answer) VALUES (1, 1, 't9', 'ship');",
        )
        .unwrap();
        db
    }

    fn polled(db: &Connection) -> serde_json::Value {
        super::read(db, "t", "s").unwrap().unwrap()
    }

    #[test]
    fn a_poll_collects_a_queued_delivery_and_says_the_answer() {
        let db = answered();

        let task = polled(&db);

        assert_eq!(task["status"], "completed");
        assert_eq!(
            task["result"]["content"][0]["text"],
            "A person answered ask cache.ship (revision 1): ship"
        );
        let state: String = db
            .query_row("SELECT state FROM deliveries", [], |row| row.get(0))
            .unwrap();
        assert_eq!(state, "delivered");
    }

    #[test]
    fn a_delivery_that_starts_while_the_poll_reads_it_keeps_the_task_working() {
        let db = answered();
        // The deliver command starts between the poll's read and its update.
        db.execute_batch(
            "CREATE TEMP TRIGGER started BEFORE UPDATE OF state ON deliveries
               WHEN NEW.state = 'delivered' AND OLD.state = 'queued'
             BEGIN
               UPDATE deliveries SET state = 'running' WHERE id = OLD.id;
               SELECT RAISE(IGNORE);
             END;",
        )
        .unwrap();

        let task = polled(&db);

        assert_eq!(task["status"], "working", "{task}");
        assert_eq!(
            task["statusMessage"],
            "The answer to ask cache.ship is being typed into this session as a message."
        );
    }

    #[test]
    fn a_poll_reads_the_task_by_its_key_and_the_delivery_by_its_index() {
        let db = crate::state::memory();

        let plan = crate::state::query_plan(&db, super::POLL);

        assert!(!plan.contains("SCAN"), "{plan}");
        assert!(plan.contains("deliveries_of_ask"), "{plan}");
    }
}
