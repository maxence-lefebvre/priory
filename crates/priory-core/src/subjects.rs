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
    /// Why a request about the holder's subject started nothing: `skipped: <subject> is held by
    /// <key> in workflow <workflow>`, which `reoffer` matches once the holder ends.
    pub fn reason(&self) -> String {
        format!(
            "{SKIPPED}{} is held by {} in workflow {}",
            self.subject, self.key, self.workflow
        )
    }
}

/// The start of the reason of a request another workflow's task held. A hold of a task writes
/// `held: `, so the two never meet.
const SKIPPED: &str = "skipped: ";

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

/// What a task request of `workflow` under `key` about `subjects` does: join the active task or
/// claim of its workflow on one of them, stop for another workflow's active task on one, or start.
#[derive(Debug, PartialEq)]
pub enum Standing {
    /// This runner's active task `task` of its workflow is about `subject` under `key`.
    Active {
        task: i64,
        subject: String,
        key: String,
    },
    /// The claim of `key` by `runner`, of its workflow, has not ended and is about `subject`.
    Claimed {
        key: String,
        runner: String,
        subject: String,
    },
    /// An active task of another workflow holds one of its subjects.
    Held(Holder),
    /// Nothing stops it.
    Free,
}

/// Why the request `about` starts nothing: an active task of another workflow holds one of its
/// subjects, and no active task or claim of its own workflow joins it, as the daemon decides.
pub fn held_elsewhere(
    db: &Connection,
    about: &priory_intake::request::About,
) -> rusqlite::Result<Option<String>> {
    if about.alongside || about.subjects.is_empty() {
        return Ok(None);
    }
    let Standing::Held(holder) = standing(db, &about.key, &about.subjects, &about.workflow, false)?
    else {
        return Ok(None);
    };
    Ok(Some(format!(
        "{} is held by {holder}, so nothing was requested; pass --alongside to start the {} task too",
        holder.subject, about.workflow
    )))
}

/// How a task request stands, in the order the CLI and every daemon path decide it: a join first,
/// then a holder unless the request says `alongside`.
pub fn standing(
    db: &Connection,
    key: &str,
    subjects: &[String],
    workflow: &str,
    alongside: bool,
) -> rusqlite::Result<Standing> {
    if let Some((task, subject, key)) = active(db, subjects, workflow)? {
        return Ok(Standing::Active {
            task: task.id,
            subject,
            key,
        });
    }
    if let Some((key, runner, subject)) = claimed(db, key, subjects, workflow)? {
        return Ok(Standing::Claimed {
            key,
            runner,
            subject,
        });
    }
    if !alongside && let Some(holder) = holder(db, key, subjects, workflow)? {
        return Ok(Standing::Held(holder));
    }
    Ok(Standing::Free)
}

/// The active task of a workflow other than `workflow`, under a key other than `key`, about any of
/// `subjects`. A key with a claim stands as its claim's hold says, on every runner alike, its own
/// runner too, so all read one log order and agree; a key with no claim, as in a factory with no
/// runners, as its task here says.
fn holder(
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
    let claimed = db
        .query_row(
            &format!(
                "SELECT claim_subjects.subject, claims.key, claim_subjects.workflow,
                   held_states.step, claims.runner, CASE WHEN claims.runner IS ?4 THEN {} END
                 FROM claim_subjects JOIN claims ON claims.key = claim_subjects.key
                   LEFT JOIN held_states ON held_states.key = claims.key
                     AND held_states.runner = claims.runner
                 WHERE claim_subjects.subject IN (SELECT value FROM json_each(?1))
                   AND claim_subjects.workflow != ?2 AND claims.key != ?3
                   AND claims.hold != 'ended'
                 ORDER BY claims.won LIMIT 1",
                crate::runners::HOLDER
            ),
            params![subjects, workflow, key, me],
            |row| {
                Ok(Holder {
                    subject: row.get(0)?,
                    key: row.get(1)?,
                    workflow: row.get(2)?,
                    step: row.get(3)?,
                    runner: row.get(4)?,
                    task: row.get(5)?,
                })
            },
        )
        .optional()?;
    if claimed.is_some() {
        return Ok(claimed);
    }
    db.query_row(
        "SELECT tasks.id, task_subjects.subject, tasks.key, tasks.workflow, tasks.step
         FROM task_subjects JOIN tasks ON tasks.id = task_subjects.task
         WHERE task_subjects.subject IN (SELECT value FROM json_each(?1))
           AND tasks.workflow != ?2 AND tasks.key != ?3
           AND tasks.state NOT IN ('done', 'failed', 'dropped')
           AND NOT EXISTS (SELECT 1 FROM claims WHERE claims.key = tasks.key)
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
    let alongside = message.data["alongside"] == true;
    match standing(db, key, subjects, workflow(&message.data), alongside)? {
        Standing::Held(holder) => Ok(Some(holder)),
        _ => Ok(None),
    }
}

/// Records that the task request `message` started nothing because `holder` holds its subject,
/// and, for a trigger's request, posts a report line that names it, so its work is not lost
/// unseen. `reoffer` offers it again if the holder ends failed or dropped.
pub(crate) fn skipped(tx: &Connection, message: &Message, holder: &Holder) -> rusqlite::Result<()> {
    let Some(trigger) = message.data["trigger"].as_str() else {
        return Ok(());
    };
    let key = crate::route::resources(message)
        .into_iter()
        .next()
        .unwrap_or_default();
    let line = format!(
        "Skipped the {} request of trigger {trigger} for {key}: {} is held by {holder}. It runs if \
         that task fails or is dropped.",
        workflow(&message.data),
        holder.subject
    );
    crate::post::report(tx, "priory", &line)
        .map_err(|error| rusqlite::Error::ToSqlConversionFailure(error.into()))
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

/// Offers again each request that waits for a claim of its subject that has ended, and each
/// request another workflow's claim held once that claim ended failed or dropped, and returns how
/// many: they go back to the requests that wait for a claim. A holder that ended done leaves its
/// request skipped, since it did the work.
pub(crate) fn reoffer(tx: &Transaction) -> rusqlite::Result<usize> {
    let waited = tx.execute(REOFFER_WAITED, [])?;
    let held = tx.execute(REOFFER_HELD, [])?;
    Ok(waited + held)
}

/// Offers again each request that waits for a claim of its subject that has ended. Its literal
/// outcome lets SQLite read the partial index `inbox_offered`, as `REOFFER_HELD`'s does.
pub(crate) const REOFFER_WAITED: &str = "UPDATE inbox SET outcome = 'unaccepted', reason = NULL
     WHERE outcome = 'elsewhere' AND reason LIKE 'waiting: % is active as %'
       AND NOT EXISTS (SELECT 1 FROM claims
         JOIN claim_subjects ON claim_subjects.key = claims.key
         WHERE claims.hold != 'ended'
           AND inbox.reason = 'waiting: ' || claim_subjects.subject || ' is active as '
             || claims.key)";

/// Offers again each request another workflow's claim held, once that claim ended failed or
/// dropped.
pub(crate) const REOFFER_HELD: &str =
    "UPDATE inbox SET outcome = 'unaccepted', reason = NULL, task = NULL
     WHERE outcome = 'skipped' AND reason LIKE 'skipped: % is held by % in workflow %'
       AND EXISTS (SELECT 1 FROM claims
         JOIN claim_subjects ON claim_subjects.key = claims.key
         JOIN claim_ends ON claim_ends.key = claims.key
         WHERE claims.hold = 'ended' AND claim_ends.outcome != 'done'
           AND inbox.reason = 'skipped: ' || claim_subjects.subject || ' is held by '
             || claims.key || ' in workflow ' || claim_subjects.workflow)";

/// The requests another workflow's task here held, in a factory with no runners, whose holder
/// then ended failed or dropped: each made a `dropped` task as it was skipped. A holder that ended
/// done leaves its request skipped.
pub(crate) fn skipped_here(db: &Connection) -> rusqlite::Result<Vec<String>> {
    db.prepare(
        "SELECT inbox.id FROM tasks AS skipped JOIN inbox ON inbox.task = skipped.id
         WHERE skipped.state = 'dropped'
           AND skipped.reason LIKE 'skipped: % is held by % in workflow %'
           AND inbox.outcome = 'skipped'
           AND EXISTS (SELECT 1 FROM tasks JOIN task_subjects ON task_subjects.task = tasks.id
             WHERE tasks.id = (SELECT max(id) FROM tasks AS last WHERE last.key = tasks.key)
               AND tasks.state IN ('failed', 'dropped')
               AND skipped.reason = 'skipped: ' || task_subjects.subject || ' is held by '
                 || tasks.key || ' in workflow ' || tasks.workflow)
         ORDER BY inbox.seq",
    )?
    .query_map([], |row| row.get::<_, String>(0))?
    .collect()
}

/// Routes the requests `skipped_here` found again, and returns the tmux sessions to kill.
pub(crate) fn reoffer_here(
    tx: &Transaction,
    requests: &[String],
    trace: &crate::trace::Trace,
    counter: Option<&crate::embed::Counter>,
) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    let mut kill = Vec::new();
    for id in requests {
        // `record` keeps a row's reason, so the `skipped:` one would outlive the route.
        tx.execute("UPDATE inbox SET reason = NULL WHERE id = ?1", [id])?;
        if let Some(stored) = crate::runners::stored(tx, id)? {
            kill.extend(crate::state::route_in(tx, &stored, trace, counter)?);
        }
    }
    Ok(kill)
}

/// Keeps how a claim's task ended, from an `ended` hold message's `data`. A settled repeat keeps
/// the end it settled against, so the next repeat names that one too, and a skipped task is no
/// end of its subject.
pub(crate) fn held(tx: &Transaction, data: &Value) -> rusqlite::Result<()> {
    let Some(outcome) = data["outcome"].as_str().filter(|_| {
        data["hold"] == "ended"
            && !["settled", "skipped"].contains(&data["by"].as_str().unwrap_or_default())
    }) else {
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
/// settled repeat, `skipped` for a task another workflow's task held, else `<workflow>/<step>`.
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
        _ if reason
            .as_deref()
            .is_some_and(|reason| reason.starts_with(SKIPPED)) =>
        {
            "skipped".to_owned()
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
             AND coalesce(tasks.reason, '') NOT LIKE 'skipped: % is held by %'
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
    use super::{outcome, subject_ends};

    #[test]
    fn a_task_ended_while_held_is_an_end_of_its_subject_and_a_skipped_one_is_not() {
        let db = crate::state::memory();
        for (key, state, reason, changed) in [
            (
                "cli:cap-7",
                "failed",
                "held: spent past its cap, until a person raises the cap or stops the task",
                "2026-12-01T00:00:00Z",
            ),
            (
                "cli:skip-7",
                "dropped",
                "skipped: linear:ENG-7 is held by cli:groom-7 in workflow groom",
                "2026-12-02T00:00:00Z",
            ),
        ] {
            db.execute(
                "INSERT INTO tasks (key, workflow, step, state, trigger, source, reason, changed)
                 VALUES (?1, 'implement', 'implement', ?2, 'cli', 'cli', ?3, ?4)",
                [key, state, reason, changed],
            )
            .unwrap();
            db.execute(
                "INSERT INTO task_subjects (task, subject) VALUES (last_insert_rowid(), 'linear:ENG-7')",
                [],
            )
            .unwrap();
        }

        let ends = subject_ends(&db, &["linear:ENG-7".to_owned()], "implement").unwrap();

        let keys: Vec<_> = ends.iter().map(|end| end.1.as_str()).collect();
        assert_eq!(keys, ["cli:cap-7"]);
    }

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
