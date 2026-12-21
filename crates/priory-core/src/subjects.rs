//! One subject, one active task per workflow. A task request's `subjects` name the tracker items
//! it is about, such as `linear:ENG-7`: a second request of one subject and workflow joins the
//! active task under any key. A repeat that brings nothing new, a pool's refill of an item after
//! its issue left the view, settles with no run once the issue's last task ended done.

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

/// The workflow a task request's message `data` names.
pub(crate) fn workflow(data: &Value) -> &str {
    data["workflow"].as_str().unwrap_or_default()
}

/// The active task here of `workflow` about any of `subjects`, with the subject and the task's key.
pub(crate) fn active(
    tx: &Connection,
    subjects: &[String],
    workflow: &str,
) -> rusqlite::Result<Option<(Task, String, String)>> {
    let subjects = serde_json::to_string(subjects).expect("subjects serialize");
    tx.query_row(
        "SELECT tasks.id, task_subjects.subject, tasks.key FROM task_subjects
         JOIN tasks ON tasks.id = task_subjects.task
         WHERE task_subjects.subject IN (SELECT value FROM json_each(?1))
           AND tasks.workflow = ?2 AND tasks.state NOT IN ('done', 'failed', 'dropped')
         ORDER BY tasks.id LIMIT 1",
        params![subjects, workflow],
        |row| Ok((Task { id: row.get(0)? }, row.get(1)?, row.get(2)?)),
    )
    .optional()
}

/// The claim of another key of `workflow` that has not ended and holds any of `subjects`: its
/// key, runner and the subject, as `waiting: <subject> is active as <key>` names them.
pub(crate) fn claimed(
    tx: &Connection,
    key: &str,
    subjects: &[String],
    workflow: &str,
) -> rusqlite::Result<Option<(String, String, String)>> {
    let subjects = serde_json::to_string(subjects).expect("subjects serialize");
    tx.query_row(
        "SELECT claims.key, claims.runner, claim_subjects.subject FROM claim_subjects
         JOIN claims ON claims.key = claim_subjects.key
         WHERE claim_subjects.subject IN (SELECT value FROM json_each(?1))
           AND claim_subjects.workflow = ?3 AND claims.key != ?2 AND claims.hold != 'ended'
         ORDER BY claims.won LIMIT 1",
        params![subjects, key, workflow],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )
    .optional()
}

/// An active task of another workflow about a subject of a request, on this runner or another.
#[derive(Debug, PartialEq)]
pub struct Holder {
    pub subject: String,
    pub key: String,
    pub workflow: String,
    pub step: Option<String>,
    pub runner: Option<String>,
    /// Its id, when it runs on this runner.
    pub task: Option<i64>,
}

impl Holder {
    /// Why a request about the holder's subject started nothing.
    pub fn reason(&self) -> String {
        format!(
            "held: {} is active as {} in workflow {}",
            self.subject, self.key, self.workflow
        )
    }
}

impl std::fmt::Display for Holder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.task {
            Some(id) => write!(f, "task {id} ({})", self.key)?,
            None => write!(f, "task {}", self.key)?,
        }
        write!(f, " of workflow {}", self.workflow)?;
        if let Some(step) = &self.step {
            write!(f, ", at step {step}")?;
        }
        if let Some(runner) = &self.runner {
            write!(f, ", on runner {runner}")?;
        }
        Ok(())
    }
}

/// The active task of a workflow other than `workflow`, under a key other than `key`, about any of
/// `subjects`: this runner's first, then another runner's claim that has not ended.
pub fn holder(
    db: &Connection,
    key: &str,
    subjects: &[String],
    workflow: &str,
) -> rusqlite::Result<Option<Holder>> {
    if subjects.is_empty() {
        return Ok(None);
    }
    let me = crate::runners::me(db)?;
    let subjects = serde_json::to_string(subjects).expect("subjects serialize");
    let here = db
        .query_row(
            "SELECT tasks.id, task_subjects.subject, tasks.key, tasks.workflow, tasks.step
             FROM task_subjects JOIN tasks ON tasks.id = task_subjects.task
             WHERE task_subjects.subject IN (SELECT value FROM json_each(?1))
               AND tasks.workflow != ?2 AND tasks.key != ?3
               AND tasks.state NOT IN ('done', 'failed', 'dropped')
             ORDER BY tasks.id LIMIT 1",
            params![subjects, workflow, key],
            |row| {
                Ok(Holder {
                    task: row.get(0)?,
                    subject: row.get(1)?,
                    key: row.get(2)?,
                    workflow: row.get(3)?,
                    step: row.get(4)?,
                    runner: me.clone(),
                })
            },
        )
        .optional()?;
    if here.is_some() {
        return Ok(here);
    }
    db.query_row(
        "SELECT claim_subjects.subject, claims.key, claim_subjects.workflow, held_states.step,
           claims.runner
         FROM claim_subjects JOIN claims ON claims.key = claim_subjects.key
           LEFT JOIN held_states ON held_states.key = claims.key
             AND held_states.runner = claims.runner
         WHERE claim_subjects.subject IN (SELECT value FROM json_each(?1))
           AND claim_subjects.workflow != ?2 AND claims.key != ?3 AND claims.hold != 'ended'
           AND claims.runner IS NOT ?4
         ORDER BY claims.won LIMIT 1",
        params![subjects, workflow, key, me],
        |row| {
            Ok(Holder {
                subject: row.get(0)?,
                key: row.get(1)?,
                workflow: row.get(2)?,
                step: row.get(3)?,
                runner: row.get(4)?,
                task: None,
            })
        },
    )
    .optional()
}

/// The holder that stops the task request `message` about `subjects` under `key`, unless it says
/// `alongside`, which a person passes to start a task of its workflow anyway.
pub(crate) fn stopped_by(
    db: &Connection,
    message: &Message,
    key: &str,
    subjects: &[String],
) -> rusqlite::Result<Option<Holder>> {
    if message.data["alongside"] == true {
        return Ok(None);
    }
    holder(db, key, subjects, workflow(&message.data))
}

/// Whether the request `id` already has a task here, or was kept by one or created one.
pub(crate) fn routed(tx: &Connection, id: &str) -> rusqlite::Result<bool> {
    Ok(tx
        .query_row(
            "SELECT 1 FROM inbox WHERE id = ?1
               AND (task IS NOT NULL OR outcome IN ('kept', 'created'))",
            [id],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
}

/// Routes into the new task `task` each request that waited for its key's claim of one of its
/// subjects while the intake model decided the request, so it joins the task as had it come later.
pub(crate) fn join_waiting(
    tx: &Transaction,
    task: i64,
    trace: &crate::trace::Trace,
    counter: Option<&crate::embed::Counter>,
) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    let waiting = tx
        .prepare(
            "SELECT inbox.id FROM inbox, tasks, task_subjects
             WHERE tasks.id = ?1 AND task_subjects.task = tasks.id
               AND inbox.outcome = 'elsewhere'
               AND inbox.reason = 'waiting: ' || task_subjects.subject || ' is active as '
                 || tasks.key
             ORDER BY inbox.seq",
        )?
        .query_map([task], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut kill = Vec::new();
    for id in waiting {
        if let Some(stored) = crate::runners::stored(tx, &id)? {
            kill.extend(crate::state::route_in(tx, &stored, trace, counter)?);
        }
    }
    Ok(kill)
}

/// Why a request waits for another key's claim of its subject: until that claim ends, the runner
/// with its task joins the request, else every runner offers it again.
pub(crate) fn waiting(subject: &str, key: &str) -> String {
    format!("waiting: {subject} is active as {key}")
}

/// Whether a fresh claim of `key` for `request`, its message `data`, loses to an earlier claim of
/// another key about one of its subjects in the request's workflow. Every runner reads the claims
/// in one order, so all agree; each records the request as waiting for the active key.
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
    let workflow: Option<String> = tx
        .query_row(
            "SELECT json_extract(data, '$.workflow') FROM inbox WHERE id = ?1",
            [request],
            |row| row.get(0),
        )
        .optional()?
        .flatten();
    let Some((active, _, subject)) =
        claimed(tx, key, &subjects, workflow.as_deref().unwrap_or_default())?
    else {
        return Ok(false);
    };
    tx.execute(
        "UPDATE inbox SET outcome = 'elsewhere', reason = ?2
         WHERE id = ?1 AND outcome IN ('claiming', 'unaccepted', 'elsewhere')",
        params![request, waiting(&subject, &active)],
    )?;
    Ok(true)
}

/// Offers again each request that waits for a claim of its subject that has ended, and returns how
/// many: no runner joined it, so it goes back to the requests that wait for a claim.
pub(crate) fn reoffer(tx: &Transaction) -> rusqlite::Result<usize> {
    tx.execute(
        "UPDATE inbox SET outcome = 'unaccepted', reason = NULL
         WHERE outcome = 'elsewhere' AND reason LIKE 'waiting: % is active as %'
           AND NOT EXISTS (SELECT 1 FROM claims
             JOIN claim_subjects ON claim_subjects.key = claims.key
             WHERE claims.hold != 'ended'
               AND inbox.reason = 'waiting: ' || claim_subjects.subject || ' is active as '
                 || claims.key)",
        [],
    )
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
            "INSERT OR IGNORE INTO claim_subjects (key, subject, workflow) VALUES (?1, ?2,
               (SELECT json_extract(data, '$.workflow') FROM inbox WHERE id = ?3))",
            params![key, subject, data["request"].as_str()],
        )?;
    }
    Ok(())
}

/// How a task ended, from its state and reason: `done`, `failed`, `person` for a person's drop,
/// `moved` for a drop because another runner took its key, else `workflow`.
pub(crate) fn outcome(state: &str, reason: Option<&str>) -> &'static str {
    let reason = reason.unwrap_or_default();
    // A drop because a person moved or closed the issue, or removed the review request, is theirs.
    let by_person = [
        "cancelled from the desk",
        "dropped by a person",
        "dropped: its issue ",
        "duplicate: a person moved ",
        "review request removed",
    ];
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

/// Whether the picked request whose message `data` this is refills its pool after its issue
/// left the view: its source is an `issue.left` event, which brings no new transition.
fn refill(tx: &Connection, data: &Value) -> rusqlite::Result<bool> {
    let kind: Option<String> = tx
        .query_row(
            "SELECT type FROM inbox WHERE id = ?1",
            [data["source"].as_str().unwrap_or_default()],
            |row| row.get(0),
        )
        .optional()?;
    Ok(kind.is_some_and(|kind| kind.ends_with(".issue.left")))
}

/// One end of a task: its subject, key, state, reason and when it changed.
type End = (String, String, String, Option<String>, Option<String>);

/// The last end of any of `subjects` in `workflow`, here or on another runner. A settled repeat, or
/// a request another workflow's task held, is not an end of its own.
fn subject_ends(
    tx: &Connection,
    subjects: &[String],
    workflow: &str,
) -> rusqlite::Result<Vec<End>> {
    if subjects.is_empty() {
        return Ok(Vec::new());
    }
    let subjects = serde_json::to_string(subjects).expect("subjects serialize");
    tx.prepare(
        "SELECT subject, key, state, reason, changed FROM (
           SELECT task_subjects.subject, tasks.key, tasks.state, tasks.reason, tasks.changed
           FROM task_subjects JOIN tasks ON tasks.id = task_subjects.task
           WHERE task_subjects.subject IN (SELECT value FROM json_each(?1))
             AND tasks.workflow = ?2 AND tasks.state IN ('done', 'failed', 'dropped')
             AND coalesce(tasks.reason, '') NOT LIKE 'settled: %'
             AND coalesce(tasks.reason, '') NOT LIKE 'held: %'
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
             AND claim_subjects.workflow = ?2 AND claims.hold = 'ended')
         ORDER BY changed DESC LIMIT 1",
    )?
    .query_map(params![subjects, workflow], end)?
    .collect()
}

fn end(row: &rusqlite::Row) -> rusqlite::Result<End> {
    Ok((
        row.get(0)?,
        row.get(1)?,
        row.get(2)?,
        row.get(3)?,
        row.get(4)?,
    ))
}

/// Why the new task `new`, from the request `message`, settles with no run: it is a pool's refill
/// after its issue left the view, which brings nothing new, and the last task of its subjects in
/// its workflow, here or on another runner, ended done or was dropped by its workflow. A trigger's
/// own event, a fresh pick and a CLI request always run: the log already drops a CLI request with
/// the key and text of an earlier one.
pub(crate) fn settles(
    tx: &Connection,
    message: &Message,
    new: &crate::route::NewTask,
) -> rusqlite::Result<Option<String>> {
    if new.again || message.data["picked"] != true || !refill(tx, &message.data)? {
        return Ok(None);
    }
    let ends = subject_ends(tx, &new.subjects, &new.workflow)?;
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

#[cfg(test)]
mod tests {
    use super::outcome;

    #[test]
    fn a_drop_for_a_persons_move_close_or_removed_review_is_theirs_and_settles_nothing() {
        for reason in [
            "cancelled from the desk",
            "dropped by a person",
            "dropped: its issue ENG-7 moved to Canceled",
            "dropped: its issue ENG-7 was already Done",
            "duplicate: a person moved ENG-7 to In Progress",
            "review request removed",
        ] {
            assert_eq!(outcome("dropped", Some(reason)), "person", "{reason}");
        }
        assert_eq!(outcome("dropped", Some("triage: noise")), "workflow");
        assert_eq!(outcome("dropped", Some("moved to runner server")), "moved");
    }
}
