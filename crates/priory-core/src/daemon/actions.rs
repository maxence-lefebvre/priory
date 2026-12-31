use super::*;

/// Runs the action of the oldest task at a code step that does not wait for disk, once an
/// irreversible step's approval holds. An action that is not built yet blocks the task.
pub(super) fn perform(
    db: &mut Connection,
    trace: &Trace,
    home: &Path,
    commands: &mut Vec<(i64, Script)>,
) -> Result<(), Error> {
    for due in state::actionable(db, &trace.factory.workflows)? {
        if !act(db, trace, home, commands, &due)? {
            break;
        }
    }
    Ok(())
}

/// Runs `due`'s action, or returns true when it waits, for disk to add its worktree back or for
/// the log to say this runner keeps it, so the next task's action may run.
fn act(
    db: &mut Connection,
    trace: &Trace,
    home: &Path,
    commands: &mut Vec<(i64, Script)>,
    due: &state::Due,
) -> Result<bool, Error> {
    // A code step's action is a start like a run's: this runner's filters hold it as they hold a run,
    // and it waits until the log says this runner keeps it.
    let filtered = state::filtered(db, trace.factory, trace.runner.as_deref(), due.task)?;
    if let Some(reason) = filtered.or(crate::person_claims::waits(db, due.task)?) {
        crate::state::set_reason(&*db, due.task, &reason)?;
        return Ok(true);
    }
    if let Some(me) = &trace.runner
        && runners::cleared(db, me, due.task)? != Some(true)
    {
        return Ok(true);
    }
    let factory = trace.factory;
    let step = factory.workflows[&due.workflow]
        .value
        .step(&due.step)
        .expect("actionable checked the step");
    // The sweep or a retirement removed the worktree; its branch still holds the work. Only
    // `open-pr` pushes from it and `run` works in it, so no other action waits for disk to add it back.
    if let Some(repo) = repo_of(factory, &due.trigger, due.repo.as_deref())
        && matches!(step.action.as_deref(), Some("open-pr" | "run"))
        && due
            .worktree
            .as_deref()
            .is_some_and(|worktree| !Path::new(worktree).exists())
    {
        match restore_worktree(
            db,
            trace.factory,
            home,
            repo,
            trace.runner.as_deref(),
            due.task,
        )? {
            Restored::Ready => {}
            Restored::Waits => return Ok(true),
            Restored::Failed(reason) => {
                state::block(db, trace, due.task, "blocked", &reason)?;
                return Ok(false);
            }
        }
    }
    let head = due
        .worktree
        .as_deref()
        .zip(due.branch.as_deref())
        .and_then(|(worktree, branch)| runtime::kept_head(home, Path::new(worktree), branch));
    if !tools::approved(db, due.task, step, head.as_deref())? {
        return Ok(false);
    }
    if step.effect == factory::Effect::Irreversible && (due.staged || factory.staged(&due.trigger))
    {
        let preview = preview(db, factory, due, step, head.as_deref())?;
        tools::staged(db, due.task, step, &preview)?;
        return Ok(false);
    }
    if crate::keep_busy::recheck(db, factory, due.task)? {
        return Ok(true);
    }
    let done = match step.action.as_deref().unwrap_or_default() {
        "open-pr" => open_pr(db, factory, due, head.as_deref())?,
        "open-issue" => open_issue(db, factory, due)?,
        factory::OPEN_MEMORIES_PR => crate::memories::open_pull_request(
            db,
            factory,
            home,
            repo_of(factory, &due.trigger, due.repo.as_deref()),
        )?,
        "start-batch" => {
            start_batch(db, trace, due, step)?;
            return Ok(false);
        }
        "run" => {
            start_command(db, trace, home, due, step, commands)?;
            return Ok(false);
        }
        other => {
            let reason = format!("action {other} is not built yet");
            state::block(db, trace, due.task, "blocked", &reason)?;
            return Ok(false);
        }
    };
    tools::performed(db, due.task, &due.workflow, step, done, trace)?;
    Ok(false)
}

/// The task's worktree folder and branch name, `priory/<name>`: the branch it has, else
/// `<runner>-<task>` with runners, whose task ids overlap, else `<task>`.
pub(super) fn worktree_name(
    db: &Connection,
    runner: Option<&str>,
    task: i64,
) -> rusqlite::Result<String> {
    let branch: Option<String> =
        db.query_row("SELECT branch FROM tasks WHERE id = ?1", [task], |row| {
            row.get(0)
        })?;
    Ok(
        match (
            branch
                .as_deref()
                .and_then(|branch| branch.strip_prefix("priory/")),
            runner,
        ) {
            (Some(name), _) => name.to_owned(),
            (None, Some(runner)) => format!("{runner}-{task}"),
            (None, None) => task.to_string(),
        },
    )
}

/// The branch of the own pull request of the task that `task` stacks on, while it is open, as an
/// adopted one from a branch of another name. Once it merged or closed, `task` starts from and
/// lands on the default branch.
pub(super) fn base_branch(db: &Connection, task: i64) -> rusqlite::Result<Option<String>> {
    db.query_row(
        &format!(
            "SELECT pr.branch FROM tasks AS child
             JOIN pull_requests AS pr ON pr.rowid = {} AND pr.state = 'open'
             WHERE child.id = ?1",
            crate::listing::own_pull_of("child.base_task")
        ),
        [task],
        |row| row.get(0),
    )
    .optional()
}

/// The line that tells a stacked task's first run where it starts, while the own pull request of
/// the task it stacks on is open.
pub(super) fn stacked_line(db: &Connection, task: i64) -> rusqlite::Result<Option<String>> {
    db.query_row(
        &format!(
            "SELECT child.base_task, pr.branch, pr.resource FROM tasks AS child
             JOIN pull_requests AS pr ON pr.rowid = {} AND pr.state = 'open'
             WHERE child.id = ?1",
            crate::listing::own_pull_of("child.base_task")
        ),
        [task],
        |row| {
            let (base, branch, resource): (i64, String, String) =
                (row.get(0)?, row.get(1)?, row.get(2)?);
            Ok(format!(
                "You start from task {base}'s branch {branch}, whose pull request {resource} is open. \
                 Your pull request goes into {branch}, so it shows only your own commits."
            ))
        },
    )
    .optional()
}

/// The branch of the own pull request of the task that `task` stacks on, whatever its state, else
/// that task's branch, and the commits `task` started from: its worktree's first one, and the
/// parent's one it last followed.
pub(super) fn parent_branch(
    db: &Connection,
    task: i64,
) -> rusqlite::Result<Option<(String, Vec<String>)>> {
    db.query_row(
        &format!(
            "SELECT coalesce(pr.branch, base.branch), child.base_sha, child.parent_head
             FROM tasks AS child JOIN tasks AS base ON base.id = child.base_task
             LEFT JOIN pull_requests AS pr ON pr.rowid = {}
             WHERE child.id = ?1 AND base.branch IS NOT NULL",
            crate::listing::own_pull_of("base.id")
        ),
        [task],
        |row| {
            let commits: [Option<String>; 2] = [row.get(1)?, row.get(2)?];
            Ok((row.get(0)?, commits.into_iter().flatten().collect()))
        },
    )
    .optional()
}

/// Whether the branch of the task that `task` stacks on moved since the `waiting` moment recorded
/// it, before `task`'s first run: then `task` is held until a person answers its ask.
pub(super) fn parent_moved(db: &mut Connection, home: &Path, task: i64) -> rusqlite::Result<bool> {
    let recorded: Option<(i64, String, String, Option<String>)> = db
        .query_row(
            "SELECT tasks.base_task, tasks.parent_branch, tasks.parent_head, parent.worktree
             FROM tasks JOIN tasks AS parent ON parent.id = tasks.base_task
             WHERE tasks.id = ?1 AND tasks.parent_head IS NOT NULL
             -- A start records only the head, which a later pass's start then reads back.
             AND tasks.parent_branch IS NOT NULL
             AND NOT EXISTS (SELECT 1 FROM runs WHERE runs.task = tasks.id)",
            [task],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .optional()?;
    let Some((parent, branch, was, worktree)) = recorded else {
        return Ok(false);
    };
    // A branch that is gone refuses the start when the worktree is added.
    let Some(now) = worktree
        .and_then(|worktree| runtime::kept_tip(home, Path::new(&worktree), &branch))
        .filter(|now| *now != was)
    else {
        return Ok(false);
    };
    let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    crate::hold::parent_moved(&tx, task, parent, &branch, &was, &now)?;
    tx.commit()?;
    Ok(true)
}

/// Starts `due`'s batch and records the action in one transaction, so a crash between them never
/// creates its tasks twice.
fn start_batch(
    db: &mut Connection,
    trace: &Trace,
    due: &state::Due,
    step: &factory::Step,
) -> Result<(), Error> {
    let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let done = match crate::batch::start(&tx, due.task, trace.factory)? {
        Ok(note) => Done {
            status: "started",
            pull_request: None,
            commit: None,
            error: None,
            stdout: note,
            stack: Vec::new(),
        },
        Err(error) => failed(error),
    };
    tools::performed_in(&tx, due.task, &due.workflow, step, done, trace)?;
    tx.commit()?;
    Ok(())
}

/// Where a removed worktree stands once `restore_worktree` looked at it.
enum Restored {
    Ready,
    Waits,
    Failed(String),
}

pub(super) fn set_reason(db: &Connection, task: i64, reason: &str) -> rusqlite::Result<()> {
    crate::state::set_reason(db, task, reason).map(drop)
}

/// Adds back the worktree of `task`, which the sweep or a retirement removed, from its branch once
/// there is disk room; a task waiting for room says so in its reason.
fn restore_worktree(
    db: &Connection,
    factory: &Factory,
    home: &Path,
    repo: &str,
    runner: Option<&str>,
    task: i64,
) -> Result<Restored, Error> {
    // A resurrected task goes through the room check, which a code step otherwise skips.
    let waits = match room::measure(home) {
        Err(error) => Some(format!(
            "{}: cannot measure it: {error}",
            crate::room::RESTORES
        )),
        Ok(room) if crate::room::short_of_disk(&room) => Some(crate::room::RESTORES.to_owned()),
        Ok(_) => None,
    };
    let name = worktree_name(db, runner, task)?;
    let waits = waits.or_else(|| runtime::fetch_waits(home, repo, &name));
    if let Some(reason) = waits {
        set_reason(db, task, &reason)?;
        return Ok(Restored::Waits);
    }
    match runtime::worktree(
        home,
        repo,
        &name,
        None,
        factory.trust_worktrees(),
        factory.cloud_repo(repo),
    ) {
        Ok((worktree, _, added)) => {
            state::set_base(db, task, added.base(), factory.trust_worktrees())?;
            db.execute(
                "UPDATE tasks SET reason = NULL WHERE id = ?1
                 AND (substr(reason, 1, length(?2)) = ?2 OR substr(reason, 1, length(?3)) = ?3
                      OR substr(reason, 1, length(?4)) = ?4)",
                rusqlite::params![
                    task,
                    crate::room::RESTORES,
                    runtime::FETCH_WAITS,
                    runtime::ORPHAN_WAITS
                ],
            )?;
            // The code step needs no resume; the task's next run starts it first.
            let resume = factory.recipe(repo, factory::Moment::Resume);
            if let (runtime::Added::Restored, Some(recipe)) = (&added, resume) {
                crate::recipe::owe(
                    db,
                    factory,
                    task,
                    factory::Moment::Resume,
                    &worktree,
                    recipe,
                )?;
            }
        }
        Err(reason) if runtime::waits(&reason) => {
            set_reason(db, task, &reason)?;
            return Ok(Restored::Waits);
        }
        Err(reason) => return Ok(Restored::Failed(reason)),
    }
    db.execute("UPDATE tasks SET retired = NULL WHERE id = ?1", [task])?;
    Ok(Restored::Ready)
}

/// Stores the task's `run` action, then starts its command with `sh -c` in the task's worktree, or
/// the factory folder when it has none, bounded by the step's `timeout` or `command_timeout`.
fn start_command(
    db: &mut Connection,
    trace: &Trace,
    home: &Path,
    due: &state::Due,
    step: &factory::Step,
    commands: &mut Vec<(i64, Script)>,
) -> Result<(), Error> {
    let factory = trace.factory;
    let id = tools::launched(db, due.task, step)?;
    let folder = std::path::absolute(&factory.dir)?;
    let dir = due.worktree.as_deref().map(Path::new).unwrap_or(&folder);
    let env = match crate::secrets::command_env(
        home,
        factory,
        due.task,
        &format!("step {}", step.id),
        step.secrets.as_deref(),
        repo_of(factory, &due.trigger, due.repo.as_deref()),
    ) {
        // In the task's worktree it runs what the agent wrote; in the factory folder, the author's.
        Ok(env) if due.worktree.is_some() => env.agents(format!("step {}", step.id)),
        Ok(env) => env,
        Err(error) => {
            tools::ran(db, trace, id, &format!("cannot start: {error}"), "", "")?;
            return Ok(());
        }
    };
    let run = step.run.as_deref().unwrap_or_default();
    let argv = ["sh", "-c", run, "sh"];
    let (out, err) = outputs_of(home, id);
    let timeout = step.timeout.unwrap_or(factory.command_timeout());
    match script::spawn_held(&argv, &env, dir, &out, &err, timeout) {
        Ok(mut child) => {
            state::command_spawned(db, id, child.pid(), memory::start_time(child.pid()))?;
            if step.result.is_some() {
                // The tail may end with blank lines, which the last line does not count.
                child.keep(tools::RESULT_LIMIT + 64);
            }
            child.release();
            commands.push((id, child));
        }
        Err(error) => tools::ran(db, trace, id, &format!("cannot start: {error}"), "", "")?,
    }
    Ok(())
}

/// Starts the command of each answer stored to run it, in the folder it was asked with, bounded by
/// its step's `timeout` or `command_timeout`. Its argv is exec'd, never parsed by a shell.
pub(super) fn start_answers(
    db: &mut Connection,
    trace: &Trace,
    home: &Path,
    commands: &mut Vec<(i64, Script)>,
) -> Result<(), Error> {
    for (id, task, stored) in state::unstarted_answers(db)? {
        let ran: crate::command::Command =
            serde_json::from_str(&stored).expect("a stored command parses");
        // A cancel or a revive between the answer and this tick leaves it unwanted: it never starts.
        if !state::command_wanted(db, id)? {
            tools::ran(db, trace, id, "not started: the task moved on", "", "")?;
            continue;
        }
        if ran.target == crate::command::WORKTREE && !ran.dir.exists() {
            let (trigger, repo): (String, Option<String>) = db.query_row(
                "SELECT trigger, repo FROM tasks WHERE id = ?1",
                [task],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )?;
            let restored = match repo_of(trace.factory, &trigger, repo.as_deref()) {
                Some(repo) => {
                    restore_worktree(db, trace.factory, home, repo, trace.runner.as_deref(), task)?
                }
                None => Restored::Failed(format!("task {task} names no repo")),
            };
            match restored {
                Restored::Ready => {}
                Restored::Waits => continue,
                Restored::Failed(reason) => {
                    tools::ran(db, trace, id, &format!("cannot start: {reason}"), "", "")?;
                    continue;
                }
            }
        }
        let env = match answer_env(db, trace.factory, home, id, task)? {
            Ok(env) => env,
            Err(error) => {
                tools::ran(db, trace, id, &format!("cannot start: {error}"), "", "")?;
                continue;
            }
        };
        // In the worktree the program is a file the agent may change after the person read the
        // words, so it is a run's own, unless it is the daemon's own `priory`. A folder that
        // `[asks.targets]` names holds the factory's own programs.
        let (program, env) = match ran.persons_priory() {
            Some(priory) => (priory.to_string_lossy().into_owned(), env),
            None if ran.target == crate::command::WORKTREE => (
                ran.program(),
                env.agents(format!("{}{id}", priory_runtime::peer::ANSWER)),
            ),
            None => (ran.program(), env),
        };
        let argv: Vec<&str> = std::iter::once(program.as_str())
            .chain(ran.argv[1..].iter().map(String::as_str))
            .collect();
        let (out, err) = outputs_of(home, id);
        let timeout = ran
            .timeout
            .map_or_else(|| trace.factory.command_timeout(), Duration::from_secs);
        match script::spawn_held(&argv, &env, &ran.dir, &out, &err, timeout) {
            Ok(mut child) => {
                state::command_spawned(db, id, child.pid(), memory::start_time(child.pid()))?;
                child.release();
                commands.push((id, child));
            }
            Err(error) => tools::ran(db, trace, id, &format!("cannot start: {error}"), "", "")?,
        }
    }
    Ok(())
}

/// The environment of answer `id`'s command: the secrets the agent whose run asked it names, for
/// the task's repository.
fn answer_env(
    db: &Connection,
    factory: &Factory,
    home: &Path,
    id: i64,
    task: i64,
) -> Result<Result<script::Env, String>, Error> {
    let (trigger, repo, agent): (String, Option<String>, Option<String>) = db.query_row(
        "SELECT t.trigger, t.repo, r.agent FROM actions a JOIN tasks t ON t.id = a.task
         LEFT JOIN asks k ON k.id = a.ask LEFT JOIN runs r ON r.id = k.run WHERE a.id = ?1",
        [id],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )?;
    let named = agent
        .as_deref()
        .and_then(|agent| factory.agents.get(agent))
        .and_then(|agent| agent.value.secrets.as_deref());
    let who = format!("the command of answer {id}");
    let repo = repo_of(factory, &trigger, repo.as_deref());
    Ok(crate::secrets::command_env(
        home, factory, task, &who, named, repo,
    ))
}

/// Where `run` action `id` writes its stdout and its stderr.
pub(super) fn outputs_of(home: &Path, id: i64) -> (std::path::PathBuf, std::path::PathBuf) {
    let dir = home.join("actions");
    (dir.join(format!("{id}.out")), dir.join(format!("{id}.err")))
}

/// Records each `run` command that ended and moves its task. A command whose task left its step, as
/// a cancel does, is killed. `commands` keeps those still running.
pub(super) fn run_commands(
    db: &mut Connection,
    trace: &Trace,
    home: &Path,
    commands: &mut Vec<(i64, Script)>,
) -> Result<(), Error> {
    let mut index = 0;
    while let Some((id, command)) = commands.get_mut(index) {
        let id = *id;
        if !state::command_wanted(db, id)? {
            script::kill(command.pid());
        }
        let Some((status, stdout)) = command.poll() else {
            index += 1;
            continue;
        };
        let stderr = script::collect(&outputs_of(home, id).1);
        // Kept until recorded, so an error never drops a command that ran.
        tools::ran(db, trace, id, &status, &stdout, &stderr)?;
        commands.remove(index);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_task_stacks_on_the_branch_of_its_bases_adopted_pull_request() {
        let db = crate::state::memory();
        db.execute_batch(
            "INSERT INTO tasks (id, key, workflow, step, state, trigger, source, branch)
               VALUES (1, 'github:owner/repo#7', 'w', 's', 'done', 'cli', 'a', 'priory/1');
             INSERT INTO tasks (id, key, workflow, step, state, trigger, source, base_task)
               VALUES (2, 'cli:b', 'w', 's', 'queued', 'cli', 'b', 1);
             INSERT INTO pull_requests (task, resource, branch, base)
               VALUES (1, 'github:owner/repo#7', 'feature', 'main');",
        )
        .unwrap();

        assert_eq!(base_branch(&db, 2).unwrap().as_deref(), Some("feature"));

        db.execute(
            "INSERT INTO pull_requests (task, resource, branch, base)
               VALUES (1, 'github:owner/repo#8', 'priory/1-api', 'main')",
            [],
        )
        .unwrap();
        db.execute(
            "UPDATE pull_requests SET state = 'merged' WHERE resource LIKE '%#7'",
            [],
        )
        .unwrap();
        assert_eq!(
            base_branch(&db, 2).unwrap(),
            None,
            "a stack's lower branch is not its own"
        );
    }

    /// Task 2 stacks on task 1, whose pull requests are `rows` of (resource, branch, state).
    fn stacked_on(rows: &[(&str, &str, &str)]) -> Connection {
        let db = crate::state::memory();
        db.execute_batch(
            "INSERT INTO tasks (id, key, workflow, step, state, trigger, source, branch)
               VALUES (1, 'cli:a', 'w', 's', 'done', 'cli', 'a', 'priory/1');
             INSERT INTO tasks (id, key, workflow, step, state, trigger, source, base_task)
               VALUES (2, 'cli:b', 'w', 's', 'queued', 'cli', 'b', 1);",
        )
        .unwrap();
        for (resource, branch, state) in rows {
            db.execute(
                "INSERT INTO pull_requests (task, resource, branch, base, state)
                 VALUES (1, ?1, ?2, 'main', ?3)",
                [resource, branch, state],
            )
            .unwrap();
        }
        db
    }

    #[test]
    fn a_stacked_tasks_prompt_and_parent_branch_name_its_bases_adopted_pull_request() {
        let db = stacked_on(&[("github:owner/repo#7", "feature", "open")]);

        let line = stacked_line(&db, 2).unwrap().unwrap_or_default();
        assert!(
            line.contains("task 1's branch feature, whose pull request github:owner/repo#7"),
            "{line:?}"
        );
        let parent = parent_branch(&db, 2).unwrap().map(|(branch, _)| branch);
        assert_eq!(parent.as_deref(), Some("feature"));
    }

    #[test]
    fn a_stack_on_a_task_whose_own_pull_request_merged_starts_from_the_default_branch() {
        let db = stacked_on(&[
            ("github:owner/repo#7", "feature", "open"),
            ("github:owner/repo#8", "priory/1", "merged"),
        ]);

        let own = crate::listing::own_pull_request(&db, 1).unwrap();
        assert_eq!(own.as_deref(), Some("owner/repo#8"));
        assert_eq!(base_branch(&db, 2).unwrap(), None, "the own one merged");
        assert_eq!(stacked_line(&db, 2).unwrap(), None);
    }
}
