//! Kept runs: a run of a step with `keep = true` that ends asleep keeps its agent process and tmux
//! session, and its task's next wake starts a run in that process (docs/daemon/kept-runs.md).

use crate::tools::Run;
use priory_factory::factory::{Checkout, Effect, Factory, Step};
use rusqlite::{Connection, OptionalExtension, Transaction, params};

/// Ends `run` asleep. Returns the tmux session to kill, or none when its step keeps the process. A
/// run with no agent has no process to keep: its process is gone, or the caller does not hold it.
pub(crate) fn rest(
    tx: &Transaction,
    factory: &Factory,
    run: &Run,
) -> rusqlite::Result<Option<String>> {
    crate::tools::end(tx, run.id, "asleep")?;
    let keeps = factory
        .workflows
        .get(&run.workflow)
        .and_then(|workflow| workflow.value.step(&run.step))
        .is_some_and(|step| step.keep);
    if !keeps || run.agent.is_none() || run.debate.is_some() {
        return Ok(Some(run.tmux.clone()));
    }
    tx.execute(
        "INSERT OR REPLACE INTO kept_runs (run, task) VALUES (?1, ?2)",
        params![run.id, run.task],
    )?;
    Ok(None)
}

/// The kept run of `task`, if it has one.
pub(crate) struct Kept {
    pub agent: Option<String>,
    pub step: String,
    pub workflow: String,
    pub tmux: String,
    pub session: String,
}

/// The kept run of `task`.
pub(crate) fn of(db: &Connection, task: i64) -> rusqlite::Result<Option<Kept>> {
    db.query_row(
        "SELECT runs.agent, runs.step, tasks.workflow, runs.tmux, runs.session FROM kept_runs
         JOIN runs ON runs.id = kept_runs.run JOIN tasks ON tasks.id = kept_runs.task
         WHERE kept_runs.task = ?1",
        [task],
        |row| {
            Ok(Kept {
                agent: row.get(0)?,
                step: row.get(1)?,
                workflow: row.get(2)?,
                tmux: row.get(3)?,
                session: row.get(4)?,
            })
        },
    )
    .optional()
}

/// Whether a run of `step` can start in the process of `kept`, as a carried run does: the same
/// agent, a step that is not irreversible and no debate, both in the task's worktree, and the
/// same skills.
pub(crate) fn carries(factory: &Factory, kept: &Kept, step: &Step) -> bool {
    let in_task = |step: Option<&Step>| step.is_none_or(|step| step.checkout == Checkout::Task);
    let from = factory
        .workflows
        .get(&kept.workflow)
        .and_then(|workflow| workflow.value.step(&kept.step));
    kept.agent.is_some()
        && kept.agent == step.agent
        && step.effect != Effect::Irreversible
        && step.debate.is_none()
        && in_task(Some(step))
        && in_task(from)
        && same_skills(from, step)
}

/// Whether a run of `to` gets the skills a run of `from` got: their `skills`, equal as sets.
/// A process cannot reload its plugins, so a change starts a new one.
pub(crate) fn same_skills(from: Option<&Step>, to: &Step) -> bool {
    fn set(step: Option<&Step>) -> Option<std::collections::BTreeSet<&String>> {
        step.and_then(|step| step.skills.as_ref())
            .map(|skills| skills.iter().collect())
    }
    set(from) == set(Some(to))
}

/// Starts the run of `task` at `step` in its kept process, as a carried run starts: a new run row
/// on the kept run's tmux and harness sessions, which the outbox types the task's queued prompt
/// into.
pub(crate) fn wake(db: &mut Connection, task: i64, step: &str) -> rusqlite::Result<i64> {
    let tx = db.transaction()?;
    let kept: i64 = tx.query_row(
        "DELETE FROM kept_runs WHERE task = ?1 RETURNING run",
        [task],
        |row| row.get(0),
    )?;
    tx.execute(
        "INSERT INTO runs (task, step, agent, tmux, session, idle, ready, transcript, read, thread,
           kit_hash, kit_commit, memories_commit, harness, resumes, sandbox)
         SELECT task, ?2, agent, tmux, session, 1, 1, transcript, read, thread, kit_hash, kit_commit,
           memories_commit, harness, resumes, sandbox
         FROM runs WHERE id = ?1",
        params![kept, step],
    )?;
    let run = tx.last_insert_rowid();
    tx.execute(
        "UPDATE outbox SET run = ?2 WHERE run = ?1 AND state IN ('attempted', 'uncertain')",
        params![kept, run],
    )?;
    tx.execute(
        "UPDATE tasks SET state = 'running', reason = NULL WHERE id = ?1",
        [task],
    )?;
    crate::state::first_prompt(&tx, task, None, None, None, None)?;
    tx.commit()?;
    Ok(run)
}

/// Forgets the kept run of `task` and returns its tmux session to kill.
pub(crate) fn stop(db: &Connection, task: i64) -> rusqlite::Result<Option<String>> {
    db.query_row(
        "DELETE FROM kept_runs WHERE task = ?1
         RETURNING (SELECT tmux FROM runs WHERE runs.id = kept_runs.run)",
        [task],
        |row| row.get(0),
    )
    .optional()
}

/// The tmux sessions of the kept runs that must stop now, which it forgets: a task that left its
/// sleep for anything but a wake, a run idle past `[keep] idle`, and the longest idle past
/// `[keep] max`.
pub(crate) fn due(db: &Connection, factory: &Factory) -> rusqlite::Result<Vec<String>> {
    let idle = format!("-{} seconds", factory.keep_idle().as_secs());
    let mut stops = db
        .prepare(
            "SELECT kept_runs.task FROM kept_runs JOIN tasks ON tasks.id = kept_runs.task
             WHERE tasks.state NOT IN ('asleep', 'ready')
             OR julianday(kept_runs.kept) <= julianday('now', ?1)
             OR kept_runs.task IN (SELECT task FROM kept_runs ORDER BY kept DESC, run DESC
               LIMIT -1 OFFSET ?2)",
        )?
        .query_map(params![idle, factory.keep_max()], |row| {
            row.get::<_, i64>(0)
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    stops.sort_unstable();
    stops.dedup();
    let mut tmux = Vec::new();
    for task in stops {
        tmux.extend(stop(db, task)?);
    }
    Ok(tmux)
}

/// Forgets the longest idle kept run and returns its tmux session, so a task that waits for memory
/// gets what it uses.
pub(crate) fn yield_one(db: &Connection) -> rusqlite::Result<Option<String>> {
    let task: Option<i64> = db
        .query_row(
            "SELECT task FROM kept_runs ORDER BY kept, run LIMIT 1",
            [],
            |row| row.get(0),
        )
        .optional()?;
    match task {
        Some(task) => stop(db, task),
        None => Ok(None),
    }
}

/// Each kept run's task, tmux session, harness session, agent and kit hash, for the daemon's start.
pub(crate) struct Held {
    pub task: i64,
    pub tmux: String,
    pub session: String,
    pub agent: Option<String>,
    pub kit_hash: Option<String>,
    pub workflow: String,
    pub step: String,
}

/// Every kept run.
pub(crate) fn all(db: &Connection) -> rusqlite::Result<Vec<Held>> {
    db.prepare(
        "SELECT kept_runs.task, runs.tmux, runs.session, runs.agent, runs.kit_hash, tasks.workflow,
           runs.step FROM kept_runs JOIN runs ON runs.id = kept_runs.run
         JOIN tasks ON tasks.id = kept_runs.task ORDER BY kept_runs.task",
    )?
    .query_map([], |row| {
        Ok(Held {
            task: row.get(0)?,
            tmux: row.get(1)?,
            session: row.get(2)?,
            agent: row.get(3)?,
            kit_hash: row.get(4)?,
            workflow: row.get(5)?,
            step: row.get(6)?,
        })
    })?
    .collect()
}
