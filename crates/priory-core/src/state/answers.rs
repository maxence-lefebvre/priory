use super::*;
use std::collections::BTreeSet;

/// The memory and disk the agents of live runs declared and do not use yet, with the held memory
/// grants. A run's use is its scope's memory, which measured free memory already leaves out. A run
/// with no scope keeps its whole declaration until it ends.
pub(crate) fn promised(db: &Connection, factory: &Factory) -> rusqlite::Result<room::Need> {
    let mut live = Vec::new();
    let mut seen = BTreeSet::new();
    let used = |run, tmux: &str, session: &str| {
        live.push((run, session.to_owned()));
        crate::usage::memory(run, tmux, session)
    };
    let tree = |_, pid| priory_runtime::room::tree(pid, &mut seen);
    let promised = promised_with(db, factory, None, Grants::All, used, tree)?;
    crate::usage::keep(db, &live);
    let sessions = socket_sessions(db)?;
    priory_runtime::runtime::keep_runs(&sessions.iter().map(String::as_str).collect::<Vec<_>>());
    Ok(promised)
}

/// The sessions whose process may still run, so a jailed run's own socket stays: each live run's,
/// and each kept run's, whose run ended while its process sleeps.
pub(crate) fn socket_sessions(db: &Connection) -> rusqlite::Result<Vec<String>> {
    let mut sessions = db.prepare_cached(
        "SELECT session FROM runs WHERE ended IS NULL
         UNION SELECT session FROM runs WHERE id IN (SELECT run FROM kept_runs)",
    )?;
    sessions
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()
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
/// `used` measuring what a live run, its tmux session and harness session, uses, and `tree` what a
/// grant's process and its descendants use.
///
/// A grant whose command took it over counts `max(0, bytes - tree)`, and its run counts
/// `max(0, memory - (use - its grants' trees))`, since those commands run in the run's scope. A
/// grant counts in full when its command has not started or it belongs to a person.
pub(crate) fn promised_with(
    db: &Connection,
    factory: &Factory,
    except: Option<i64>,
    grants: Grants,
    mut used: impl FnMut(i64, &str, &str) -> Option<u64>,
    mut tree: impl FnMut(i64, u32) -> u64,
) -> rusqlite::Result<room::Need> {
    // A nested grant is the newer one, so its processes count for it and not for its parent's.
    let mut statement = db.prepare_cached(
        "SELECT grants.id, grants.bytes, grants.pid, owner.session,
           EXISTS (SELECT 1 FROM grant_runs WHERE grant_id = grants.id)
         FROM grants LEFT JOIN grant_owners AS owner ON owner.grant_id = grants.id
         WHERE grants.state = 'held' ORDER BY grants.id DESC",
    )?;
    let held = statement
        .query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, i64>(1)? as u64,
                row.get::<_, u32>(2)?,
                row.get::<_, Option<String>>(3)?,
                row.get::<_, bool>(4)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut granted = 0u64;
    // The tree use of each run's started grants, by the run's session.
    let mut trees = BTreeMap::<String, u64>::new();
    for (id, bytes, pid, owner, ran) in held {
        if !grants.counts(id) {
            continue;
        }
        // A tree that cannot be read measures 0, so its grant counts in full.
        let used = match owner.filter(|_| ran) {
            Some(session) => {
                let used = tree(id, pid);
                let sum = trees.entry(session).or_default();
                *sum = sum.saturating_add(used);
                used
            }
            None => 0,
        };
        granted = granted.saturating_add(bytes.saturating_sub(used));
    }
    let mut statement = db.prepare_cached(
        "SELECT id, agent, tmux, session FROM runs WHERE ended IS NULL AND task IS NOT ?1
         AND harness IS NOT 'claude-cloud'",
    )?;
    // A run recorded before schema 5 has no agent.
    let mut runs = statement.query_map([except], |row| {
        Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, Option<String>>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, String>(3)?,
        ))
    })?;
    let mut granted = room::Need {
        memory: granted,
        disk: 0,
    };
    // A start whose worktree a thread makes holds all its run's need.
    let mut starts = db.prepare_cached(&format!(
        "SELECT agent FROM starts WHERE task IS NOT ?1 AND {}",
        super::LIVE_START
    ))?;
    for agent in starts.query_map([except], |row| row.get::<_, String>(0))? {
        let agent = factory.agents.get(&agent?);
        granted = granted.plus(room::need(agent.map(|agent| &agent.value)));
    }
    runs.try_fold(granted, |sum, run| {
        let (id, agent, tmux, session) = run?;
        let agent = agent.and_then(|name| factory.agents.get(&name));
        let need = room::need(agent.map(|agent| &agent.value));
        let builds = trees.get(&session).copied().unwrap_or(0);
        let used = used(id, &tmux, &session).map(|used| used.saturating_sub(builds));
        Ok(sum.plus(room::unused(need, used)))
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
         WHERE (state = 'ready' OR state = 'queued' AND NOT ?1)
           -- A code step waits while a thread makes the worktree it would use.
           AND NOT EXISTS (SELECT 1 FROM starts WHERE starts.task = tasks.id)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_code_step_waits_while_a_thread_makes_its_tasks_worktree() {
        let dir = std::env::temp_dir().join(format!("priory-actionable-{}", std::process::id()));
        let workflow = "start = \"open\"\n\n[[steps]]\nid = \"open\"\ndecides = \"code\"\n\
                        action = \"open-pr\"\neffect = \"irreversible\"\nnext = { opened = \"done\" }\n";
        for (path, text) in [
            ("factory.toml", "name = \"demo\"\n"),
            ("workflows/ship.toml", workflow),
        ] {
            let file = dir.join(path);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text).unwrap();
        }
        let (factory, problems) = priory_factory::factory::load(&dir);
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(problems.is_empty(), "{problems:?}");
        let db = crate::state::memory();
        db.execute_batch(
            "INSERT INTO tasks (id, key, workflow, step, state, trigger, source)
               VALUES (1, 'k', 'ship', 'open', 'ready', 't', 's');
             INSERT INTO starts (task, agent) VALUES (1, 'a');",
        )
        .unwrap();

        assert!(actionable(&db, &factory.workflows).unwrap().is_empty());
        db.execute("DELETE FROM starts", []).unwrap();
        assert_eq!(actionable(&db, &factory.workflows).unwrap().len(), 1);
    }
}
