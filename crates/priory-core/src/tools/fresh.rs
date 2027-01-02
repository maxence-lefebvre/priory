use super::*;
use priory_factory::factory::Session;

/// A person's `priory fresh`: drops the session the task's next run would resume, so that run
/// starts a new session, which picks its account as any new session does. The task keeps its
/// state, asks and waits. Returns the reply and the kept process's tmux session to kill.
pub(super) fn fresh(
    tx: &Transaction,
    task: i64,
    state: &str,
    trace: &Trace,
) -> rusqlite::Result<(Result<String, String>, Option<String>)> {
    let refused = |why: String| Ok((Err(why), None));
    let live: bool = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM runs WHERE task = ?1 AND ended IS NULL)",
        [task],
        |row| row.get(0),
    )?;
    if state == "running" || live {
        return refused(format!(
            "task {task} is running: a new session starts only between its runs"
        ));
    }
    let (workflow, at): (String, String) = tx.query_row(
        "SELECT workflow, step FROM tasks WHERE id = ?1",
        [task],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let factory = trace.factory;
    let Some(step) = step(&factory.workflows, &workflow, &at) else {
        return refused(format!("step {at} is not in workflow {workflow}"));
    };
    let Some(name) = step
        .agent
        .as_deref()
        .filter(|_| step.decides == Decider::Model)
    else {
        return refused(format!(
            "task {task} is at step {at}, which runs no agent of its own, so it has no session to drop"
        ));
    };
    let Some(agent) = factory.agents.get(name).map(|agent| &agent.value) else {
        return refused(format!("agent {name} is not in the factory"));
    };
    if matches!(agent.session, Session::Shared) {
        return refused(format!(
            "agent {name} shares one session with every task, so task {task} has no session of its own to drop"
        ));
    }
    if matches!(agent.harness, Harness::ClaudeCloud) {
        return refused(format!(
            "agent {name} runs in the cloud, whose sessions priory fresh does not drop"
        ));
    }
    let (session, _) = crate::starts::resumed(tx, task, step, (name, agent), None, |_| Ok(None))?;
    let Some(session) = session else {
        return refused(format!(
            "task {task} has no session of agent {name} to drop: its next run starts a new one"
        ));
    };
    tx.execute(
        "INSERT INTO dropped_sessions (session, task) VALUES (?1, ?2)",
        params![session, task],
    )?;
    let on =
        work(tx, task)?.map_or_else(String::new, |work| format!(" This task works on {work}."));
    wake(
        tx,
        task,
        &format!(
            "A person started this task in a new session: an earlier session did the work so far, and its conversation is not carried over.{on} Before you continue, read the worktree, the branch's commits, `.priory/` and the task's pull request."
        ),
    )?;
    let kept = crate::kept::stop_in(tx, trace, task, crate::kept::Stop::Fresh, None)?;
    let stopped = match kept {
        Some(_) => "; its kept process stopped",
        None => "",
    };
    Ok((
        Ok(format!(
            "task {task} stays {state}, and its next run starts a new session: session {session} is dropped{stopped}"
        )),
        kept,
    ))
}

/// The task's latest pull request and its branch, else its branch, as a new session's first prompt
/// names them.
pub(crate) fn work(db: &Connection, task: i64) -> rusqlite::Result<Option<String>> {
    let pull = db
        .query_row(
            "SELECT resource, branch FROM pull_requests WHERE task = ?1
             ORDER BY state = 'open' DESC, created DESC LIMIT 1",
            [task],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
        )
        .optional()?;
    if let Some((resource, branch)) = pull {
        let name = resource.strip_prefix("github:").unwrap_or(&resource);
        return Ok(Some(format!("pull request {name} on branch {branch}")));
    }
    let branch: Option<String> =
        db.query_row("SELECT branch FROM tasks WHERE id = ?1", [task], |row| {
            row.get(0)
        })?;
    Ok(branch.map(|branch| format!("branch {branch}")))
}
