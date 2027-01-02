//! Kept runs: a run of a step with `keep = true` that ends asleep keeps its agent process and tmux
//! session, and its task's next wake starts a run in that process (docs/daemon/sessions.md#kept-runs).

use crate::tools::Run;
use crate::trace::Trace;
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
    /// The sandbox its process started in.
    pub sandbox: Option<String>,
}

/// The kept run of `task`.
pub(crate) fn of(db: &Connection, task: i64) -> rusqlite::Result<Option<Kept>> {
    db.query_row(
        "SELECT runs.agent, runs.step, tasks.workflow, runs.tmux, runs.session, runs.sandbox
         FROM kept_runs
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
                sandbox: row.get(5)?,
            })
        },
    )
    .optional()
}

/// Whether the process of `kept` started in the sandbox a new run of its task would get now, with
/// the same network list.
pub(crate) fn same_sandbox(
    factory: &priory_factory::factory::Factory,
    home: &std::path::Path,
    kept: &Kept,
) -> bool {
    let now = factory.sandbox_of(&kept.workflow);
    now.map(|(name, _)| name) == kept.sandbox.as_deref()
        && now.and_then(|(_, sandbox)| sandbox.network.clone())
            == priory_runtime::runtime::network_of(home, &kept.session)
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

/// Why the daemon stopped a kept process, as `factory.kept.stopped` records it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Stop {
    /// Its task left its sleep for anything but a wake.
    Left,
    Idle,
    Max,
    /// A queued task waited for memory.
    Memory,
    /// A runner filter excludes its task now.
    Filter,
    /// Its pane was gone.
    Pane,
    /// It started with another kit than a new run of its agent would get.
    Kit,
    /// It started in another sandbox, or with another network list, than a new run would get.
    Sandbox,
    /// A person started its task's next run in a new session.
    Fresh,
}

impl Stop {
    fn name(self) -> &'static str {
        match self {
            Stop::Left => "left",
            Stop::Idle => "idle",
            Stop::Max => "max",
            Stop::Memory => "memory",
            Stop::Filter => "filter",
            Stop::Pane => "pane",
            Stop::Kit => "kit",
            Stop::Sandbox => "sandbox",
            Stop::Fresh => "fresh",
        }
    }

    fn why(self) -> &'static str {
        match self {
            Stop::Left => "its task left its sleep",
            Stop::Idle => "it stayed idle past [keep] idle",
            Stop::Max => "the runner held more than [keep] max kept runs",
            Stop::Memory => "a queued task waited for memory",
            Stop::Filter => "a runner filter excludes its task",
            Stop::Pane => "its pane was gone",
            Stop::Kit => "it started with another kit than a new run would get",
            Stop::Sandbox => {
                "it started in another sandbox or network list than a new run would get"
            }
            Stop::Fresh => "a person started its task's next run in a new session",
        }
    }
}

/// Forgets the kept run of `task`, records why in the trace, and returns its tmux session to kill.
/// `why` replaces the reason's own text, as a filter's refusal does.
pub(crate) fn stop(
    db: &Connection,
    trace: &Trace,
    task: i64,
    reason: Stop,
    why: Option<&str>,
) -> rusqlite::Result<Option<String>> {
    let tx = db.unchecked_transaction()?;
    let tmux = stop_in(&tx, trace, task, reason, why)?;
    tx.commit()?;
    Ok(tmux)
}

/// Forgets the kept run of `task` inside the caller's transaction, as `stop` does.
pub(crate) fn stop_in(
    tx: &Transaction,
    trace: &Trace,
    task: i64,
    reason: Stop,
    why: Option<&str>,
) -> rusqlite::Result<Option<String>> {
    let stopped: Option<(i64, String)> = tx
        .query_row(
            "DELETE FROM kept_runs WHERE task = ?1
             RETURNING run, (SELECT tmux FROM runs WHERE runs.id = kept_runs.run)",
            [task],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((run, tmux)) = stopped else {
        return Ok(None);
    };
    crate::trace::kept_stopped(tx, trace, run, reason.name(), why.unwrap_or(reason.why()))?;
    Ok(Some(tmux))
}

/// Why this runner's filters exclude the kept run of `task` now, if they do. A lead's, an
/// investigator's or a sweeper's task stays on its runner, so no filter excludes it.
fn excluded(db: &Connection, trace: &Trace, task: i64) -> rusqlite::Result<Option<String>> {
    let (labels, exempt): (Option<String>, bool) = db.query_row(
        "SELECT labels, trigger IN (?2, ?3, ?4, ?5) FROM tasks WHERE id = ?1",
        params![
            task,
            crate::tools::LEAD_TRIGGER,
            crate::consult::TRIGGER,
            crate::stall::TRIGGER,
            crate::jam::TRIGGER
        ],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    if exempt {
        return Ok(None);
    }
    let labels = labels
        .and_then(|labels| serde_json::from_str(&labels).ok())
        .unwrap_or_default();
    Ok(crate::state::refused(
        trace.factory,
        trace.runner.as_deref(),
        &labels,
    ))
}

/// The tmux sessions of the kept runs that must stop now, which it forgets: a task that left its
/// sleep for anything but a wake, a run idle past `[keep] idle`, the longest idle past
/// `[keep] max`, and a task this runner's filters exclude now.
pub(crate) fn due(db: &Connection, trace: &Trace) -> rusqlite::Result<Vec<String>> {
    let factory = trace.factory;
    let idle = format!("-{} seconds", factory.keep_idle().as_secs());
    let kept = db
        .prepare(
            "SELECT kept_runs.task, tasks.state NOT IN ('asleep', 'ready'),
               julianday(kept_runs.kept) <= julianday('now', ?1),
               kept_runs.task IN (SELECT task FROM kept_runs ORDER BY kept DESC, run DESC
                 LIMIT -1 OFFSET ?2)
             FROM kept_runs JOIN tasks ON tasks.id = kept_runs.task ORDER BY kept_runs.task",
        )?
        .query_map(params![idle, factory.keep_max()], |row| {
            Ok((row.get::<_, i64>(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })?
        .collect::<rusqlite::Result<Vec<(i64, bool, bool, bool)>>>()?;
    let mut tmux = Vec::new();
    for (task, left, idle, over) in kept {
        let (reason, why) = match (left, idle, over) {
            (true, _, _) => (Stop::Left, None),
            (_, true, _) => (Stop::Idle, None),
            (_, _, true) => (Stop::Max, None),
            _ => match excluded(db, trace, task)? {
                Some(why) => (Stop::Filter, Some(why)),
                None => continue,
            },
        };
        tmux.extend(stop(db, trace, task, reason, why.as_deref())?);
    }
    Ok(tmux)
}

/// Forgets the longest idle kept run and returns its tmux session, so a task that waits for memory
/// gets what it uses.
pub(crate) fn yield_one(db: &Connection, trace: &Trace) -> rusqlite::Result<Option<String>> {
    let task: Option<i64> = db
        .query_row(
            "SELECT task FROM kept_runs ORDER BY kept, run LIMIT 1",
            [],
            |row| row.get(0),
        )
        .optional()?;
    match task {
        Some(task) => stop(db, trace, task, Stop::Memory, None),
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
