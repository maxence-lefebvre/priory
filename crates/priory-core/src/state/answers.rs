use super::*;
use std::collections::BTreeSet;

/// The memory and disk the agents of live runs declared and do not use yet, with the held memory
/// grants. A run's use is its scope's memory, which measured free memory already leaves out. A run
/// with no scope keeps its whole declaration until it ends.
pub(crate) fn promised(db: &Connection, factory: &Factory) -> rusqlite::Result<room::Need> {
    let mut live = Vec::new();
    let promised = promised_with(db, factory, None, Grants::All, |run, tmux, session| {
        live.push((run, session.to_owned()));
        crate::usage::memory(run, tmux, session)
    })?;
    crate::usage::keep(db, &live);
    Ok(promised)
}

/// Which held memory grants `promised_with` counts.
#[derive(Clone, Copy)]
pub(crate) enum Grants<'a> {
    All,
    /// Every grant but these ids, as when they are about to end.
    Except(&'a BTreeSet<i64>),
    /// None: what the runs alone promise.
    None,
}

impl Grants<'_> {
    fn counts(self, grant: i64) -> bool {
        match self {
            Grants::All => true,
            Grants::Except(ended) => !ended.contains(&grant),
            Grants::None => false,
        }
    }
}

/// `promised` without the runs of task `except`, counting the held grants `grants` names, with
/// `used` measuring what a live run, its tmux session and harness session, uses.
///
/// A grant whose command took it over runs in its run's scope, so the run counts
/// `max(0, memory + those grants - use)`. A grant counts in full when its command has not started,
/// it belongs to a person or to no live run counted here, or its run's use cannot be read.
pub(crate) fn promised_with(
    db: &Connection,
    factory: &Factory,
    except: Option<i64>,
    grants: Grants,
    mut used: impl FnMut(i64, &str, &str) -> Option<u64>,
) -> rusqlite::Result<room::Need> {
    let mut statement = db.prepare(
        "SELECT grants.id, grants.bytes, owner.session,
           EXISTS (SELECT 1 FROM grant_runs WHERE grant_id = grants.id)
         FROM grants LEFT JOIN grant_owners AS owner ON owner.grant_id = grants.id
         WHERE grants.state = 'held'",
    )?;
    let held = statement
        .query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, i64>(1)? as u64,
                row.get::<_, Option<String>>(2)?,
                row.get::<_, bool>(3)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut held: Vec<_> = held
        .into_iter()
        .filter(|(id, ..)| grants.counts(*id))
        .map(|(_, bytes, owner, ran)| (bytes, owner.filter(|_| ran)))
        .collect();
    let mut statement = db.prepare(
        "SELECT id, agent, tmux, session FROM runs WHERE ended IS NULL AND task IS NOT ?1
         AND harness IS NOT 'claude-cloud'",
    )?;
    // A run recorded before schema 5 has no agent.
    let runs = statement
        .query_map([except], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut sum = room::Need::default();
    for (id, agent, tmux, session) in runs {
        let agent = agent.and_then(|name| factory.agents.get(&name));
        let need = room::need(agent.map(|agent| &agent.value));
        let mut started = 0u64;
        held.retain(|(bytes, owner)| {
            let ours = owner.as_deref() == Some(session.as_str());
            if ours {
                started = started.saturating_add(*bytes);
            }
            !ours
        });
        let need = room::Need {
            memory: need.memory.saturating_add(started),
            ..need
        };
        sum = sum.plus(room::unused(need, used(id, &tmux, &session)));
    }
    // What no counted run's scope holds: a person's grant, an ended run's, or one not started yet.
    let rest = held
        .iter()
        .fold(0u64, |sum, (bytes, _)| sum.saturating_add(*bytes));
    Ok(room::Need {
        memory: sum.memory.saturating_add(rest),
        ..sum
    })
}

/// A task at a code step, whose action the daemon runs.
pub(crate) struct Due {
    pub task: i64,
    pub workflow: String,
    pub step: String,
    pub trigger: String,
    pub repo: Option<String>,
    pub branch: Option<String>,
    pub worktree: Option<String>,
    /// From `priory trigger try`: no irreversible step runs, whatever the trigger says.
    pub staged: bool,
}

/// The queued or ready tasks at a code step, oldest first.
pub(crate) fn actionable(
    db: &Connection,
    workflows: &BTreeMap<String, Loaded<Workflow>>,
) -> rusqlite::Result<Vec<Due>> {
    let mut statement = db.prepare(
        "SELECT id, workflow, step, trigger, branch, worktree, repo,
           EXISTS (SELECT 1 FROM staged_tasks WHERE staged_tasks.task = tasks.id) FROM tasks
         WHERE state = 'ready' OR state = 'queued' AND NOT ?1
         ORDER BY id",
    )?;
    let tasks = statement.query_map([is_paused(db)?], |row| {
        Ok(Due {
            task: row.get(0)?,
            workflow: row.get(1)?,
            step: row.get(2)?,
            trigger: row.get(3)?,
            branch: row.get(4)?,
            worktree: row.get(5)?,
            repo: row.get(6)?,
            staged: row.get(7)?,
        })
    })?;
    let mut due = Vec::new();
    for task in tasks {
        let task = task?;
        let code = workflows
            .get(&task.workflow)
            .and_then(|workflow| workflow.value.step(&task.step))
            .is_some_and(|step| step.decides == priory_factory::factory::Decider::Code);
        if code {
            due.push(task);
        }
    }
    Ok(due)
}

/// Records the process group of `run` action `id` and its start time, so a restarted daemon kills
/// it and never a process that reused its pid.
pub(crate) fn command_spawned(
    db: &Connection,
    id: i64,
    pid: u32,
    started: Option<i64>,
) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE actions SET pid = ?2, pid_started = ?3 WHERE id = ?1",
        params![id, pid, started],
    )?;
    Ok(())
}

/// Whether action `id`'s command is still wanted. A `run` action is its task's current attempt: the
/// task runs the action's step, and no later action exists, as one a cancel and revive would start.
/// An answer's command belongs to the task's generation it was answered in, while the task is active,
/// whatever the task does meanwhile.
pub(crate) const CURRENT_COMMAND: &str = "SELECT CASE actions.action
     WHEN 'answer' THEN tasks.generation IS actions.generation
       AND tasks.state NOT IN ('done', 'failed', 'dropped')
     ELSE tasks.state = 'running'
       AND tasks.step = actions.step
       AND actions.id = (SELECT max(id) FROM actions AS later WHERE later.task = actions.task) END
   FROM actions JOIN tasks ON tasks.id = actions.task WHERE actions.id = ?1";

pub(crate) fn command_wanted(db: &Connection, id: i64) -> rusqlite::Result<bool> {
    db.query_row(CURRENT_COMMAND, [id], |row| row.get(0))
}

/// The answers whose command waits to start: stored, never spawned, so never run.
pub(crate) fn unstarted_answers(db: &Connection) -> rusqlite::Result<Vec<(i64, i64, String)>> {
    let mut statement = db.prepare(
        "SELECT id, task, command FROM actions
         WHERE action = 'answer' AND ended IS NULL AND pid IS NULL ORDER BY id",
    )?;
    statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect()
}

/// The answer commands a stopped daemon left running, each with its process group and that
/// group's start time when recorded.
pub(crate) fn orphan_answers(
    db: &Connection,
) -> rusqlite::Result<Vec<(i64, Option<crate::stall::Group>)>> {
    let mut statement = db.prepare(
        "SELECT id, pid, pid_started FROM actions
         WHERE action = 'answer' AND ended IS NULL AND pid IS NOT NULL",
    )?;
    statement
        .query_map([], |row| {
            let pid: Option<u32> = row.get(1)?;
            Ok((row.get(0)?, pid.zip(row.get(2)?)))
        })?
        .collect()
}

/// The `run` actions a stopped daemon left running, each with its process group and that group's
/// start time when both were recorded.
pub(crate) fn orphan_commands(
    db: &Connection,
) -> rusqlite::Result<Vec<(i64, Option<crate::stall::Group>)>> {
    let mut statement = db.prepare(
        "SELECT id, pid, pid_started FROM actions WHERE action = 'run' AND ended IS NULL",
    )?;
    statement
        .query_map([], |row| {
            let pid: Option<u32> = row.get(1)?;
            Ok((row.get(0)?, pid.zip(row.get(2)?)))
        })?
        .collect()
}
