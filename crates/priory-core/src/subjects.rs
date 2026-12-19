//! One subject, one active task. A task request's `subjects` name the tracker items it is about,
//! such as `linear:ENG-7`: a second request of one subject joins the active task under any key,
//! and a repeat of a subject whose last task ended done settles with no run.

use crate::state::Task;
use herdr_bus::Message;
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::Value;

/// The `subjects` of a task request; none for a request from a build before them.
pub(crate) fn of(message: &Message) -> Vec<String> {
    if message.kind != crate::route::TASK_REQUESTED {
        return Vec::new();
    }
    message.data["subjects"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}

/// Records that task `task` is about `subjects`.
pub(crate) fn created(tx: &Transaction, task: i64, subjects: &[String]) -> rusqlite::Result<()> {
    for subject in subjects {
        tx.execute(
            "INSERT OR IGNORE INTO task_subjects (task, subject) VALUES (?1, ?2)",
            params![task, subject],
        )?;
    }
    Ok(())
}

/// The active task here about any of `subjects`, with the subject and the task's key.
pub(crate) fn active(
    tx: &Connection,
    subjects: &[String],
) -> rusqlite::Result<Option<(Task, String, String)>> {
    let subjects = serde_json::to_string(subjects).expect("subjects serialize");
    tx.query_row(
        "SELECT tasks.id, task_subjects.subject, tasks.key FROM task_subjects
         JOIN tasks ON tasks.id = task_subjects.task
         WHERE task_subjects.subject IN (SELECT value FROM json_each(?1))
           AND tasks.state NOT IN ('done', 'failed', 'dropped')
         ORDER BY tasks.id LIMIT 1",
        [subjects],
        |row| Ok((Task { id: row.get(0)? }, row.get(1)?, row.get(2)?)),
    )
    .optional()
}

/// The claim of another key that has not ended and holds any of `subjects`: its key, runner and
/// the subject, as `refused: <subject> is active as <key>` names them.
pub(crate) fn claimed(
    tx: &Connection,
    key: &str,
    subjects: &[String],
) -> rusqlite::Result<Option<(String, String, String)>> {
    let subjects = serde_json::to_string(subjects).expect("subjects serialize");
    tx.query_row(
        "SELECT claims.key, claims.runner, claim_subjects.subject FROM claim_subjects
         JOIN claims ON claims.key = claim_subjects.key
         WHERE claim_subjects.subject IN (SELECT value FROM json_each(?1))
           AND claims.key != ?2 AND claims.hold != 'ended'
         ORDER BY claims.won LIMIT 1",
        params![subjects, key],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )
    .optional()
}

/// Whether a fresh claim of `key` for `request`, its message `data`, loses to an earlier claim of
/// another key about one of its subjects. Every runner reads the claims in one order, so all agree;
/// each records the request as refused with the active key.
pub(crate) fn loses(
    tx: &Transaction,
    key: &str,
    request: &str,
    data: &Value,
) -> rusqlite::Result<bool> {
    let subjects: Vec<String> = data["subjects"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect();
    let Some((active, _, subject)) = claimed(tx, key, &subjects)? else {
        return Ok(false);
    };
    tx.execute(
        "UPDATE inbox SET outcome = 'refused', reason = ?2
         WHERE id = ?1 AND outcome IN ('claiming', 'unaccepted', 'elsewhere')",
        params![request, format!("refused: {subject} is active as {active}")],
    )?;
    Ok(true)
}

/// Keeps how a claim's task ended, from an `ended` hold message's `data`. A settled repeat keeps
/// the end it settled against, so the next repeat names that one too.
pub(crate) fn held(tx: &Transaction, data: &Value) -> rusqlite::Result<()> {
    let Some(outcome) = data["outcome"]
        .as_str()
        .filter(|_| data["hold"] == "ended" && data["by"] != "settled")
    else {
        return Ok(());
    };
    tx.execute(
        "INSERT INTO claim_ends (key, outcome, decided_by, ended)
         SELECT ?1, ?3, ?4, ?5 WHERE EXISTS (SELECT 1 FROM claims WHERE key = ?1 AND runner = ?2)
         ON CONFLICT (key) DO UPDATE SET outcome = excluded.outcome,
           decided_by = excluded.decided_by, ended = excluded.ended",
        params![
            data["key"].as_str(),
            data["runner"].as_str(),
            outcome,
            data["by"].as_str(),
            data["changed"].as_str()
        ],
    )
    .map(drop)
}

/// Records the subjects of the claim that won `key`. A takeover or a gift names none, so the
/// key keeps the subjects of its first claim.
pub(crate) fn won(tx: &Transaction, key: &str, data: &Value) -> rusqlite::Result<()> {
    let Some(subjects) = data["subjects"].as_array() else {
        return Ok(());
    };
    tx.execute("DELETE FROM claim_subjects WHERE key = ?1", [key])?;
    for subject in subjects.iter().filter_map(Value::as_str) {
        tx.execute(
            "INSERT OR IGNORE INTO claim_subjects (key, subject) VALUES (?1, ?2)",
            params![key, subject],
        )?;
    }
    Ok(())
}

/// How a task ended, from its state and reason: `done`, `failed`, `person` for a person's drop,
/// `moved` for a drop because another runner took its key, else `workflow`.
pub(crate) fn outcome(state: &str, reason: Option<&str>) -> &'static str {
    let reason = reason.unwrap_or_default();
    let by_person = ["cancelled from the desk", "dropped by a person"];
    let moved = [
        "given to runner",
        "moved to runner",
        "claimed by runner",
        "owned by runner",
    ];
    match state {
        "done" => "done",
        "failed" => "failed",
        _ if by_person.iter().any(|prefix| reason.starts_with(prefix)) => "person",
        _ if moved.iter().any(|prefix| reason.starts_with(prefix)) => "moved",
        _ => "workflow",
    }
}

/// The task's `outcome` and who decided it, for its `ended` hold: `person`, `settled` for a
/// settled repeat, else `<workflow>/<step>`.
pub(crate) fn ended(tx: &Connection, task: i64) -> rusqlite::Result<(&'static str, String)> {
    let (state, reason, workflow, step): (String, Option<String>, String, String) = tx.query_row(
        "SELECT state, reason, workflow, step FROM tasks WHERE id = ?1",
        [task],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
    )?;
    let outcome = outcome(&state, reason.as_deref());
    let by = match outcome {
        "person" => "person".to_owned(),
        _ if reason
            .as_deref()
            .is_some_and(|reason| reason.starts_with(SETTLED)) =>
        {
            "settled".to_owned()
        }
        _ => format!("{workflow}/{step}"),
    };
    Ok((outcome, by))
}

const SETTLED: &str = "settled: ";

/// The last end of any of `subjects`, here or on another runner, when it settles a repeat: done,
/// or dropped by its workflow. A settled repeat is not an end of its own.
pub(crate) fn settles(tx: &Connection, subjects: &[String]) -> rusqlite::Result<Option<String>> {
    if subjects.is_empty() {
        return Ok(None);
    }
    let subjects = serde_json::to_string(subjects).expect("subjects serialize");
    let ends = tx
        .prepare(
            "SELECT subject, key, state, reason, changed FROM (
               SELECT task_subjects.subject, tasks.key, tasks.state, tasks.reason, tasks.changed
               FROM task_subjects JOIN tasks ON tasks.id = task_subjects.task
               WHERE task_subjects.subject IN (SELECT value FROM json_each(?1))
                 AND tasks.state IN ('done', 'failed', 'dropped')
                 AND coalesce(tasks.reason, '') NOT LIKE 'settled: %'
               UNION ALL
               SELECT claim_subjects.subject, claims.key,
                 CASE ends.outcome WHEN 'done' THEN 'done' WHEN 'failed' THEN 'failed'
                   ELSE 'dropped' END,
                 CASE ends.outcome WHEN 'person' THEN 'dropped by a person'
                   WHEN 'moved' THEN 'moved to runner' END,
                 ends.ended
               FROM claim_subjects JOIN claims ON claims.key = claim_subjects.key
                 JOIN claim_ends AS ends ON ends.key = claims.key
               WHERE claim_subjects.subject IN (SELECT value FROM json_each(?1))
                 AND claims.hold = 'ended')
             ORDER BY changed DESC LIMIT 1",
        )?
        .query_map([subjects], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, Option<String>>(3)?,
                row.get::<_, Option<String>>(4)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let Some((subject, key, state, reason, changed)) = ends.into_iter().next() else {
        return Ok(None);
    };
    let how = match outcome(&state, reason.as_deref()) {
        "done" => "done",
        "workflow" => "dropped by its workflow",
        _ => return Ok(None),
    };
    let date = changed
        .as_deref()
        .and_then(|changed| changed.get(..10))
        .unwrap_or("an unknown date");
    Ok(Some(format!(
        "{SETTLED}{subject} ended {how} as {key} on {date}"
    )))
}
