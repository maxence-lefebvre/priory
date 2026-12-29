use super::*;

/// The done task that feedback in `message` reopens: the newest that owns the pull request, issue,
/// Linear issue or Slack thread it is on, done before the feedback was written, with no close of
/// that pull request in the inbox since it was last read open, no merged pull request and no
/// active task on its key. A task that only waited on it comes after every task that worked on it. Feedback the intake read on an open pull request is itself that read.
/// Feedback on a pull request the intake read as merged or closed skips the close and merge rules,
/// and reaches a task whose subscription the close ended, if that task ended under 7 days before.
pub(crate) fn reopenable(
    tx: &Transaction,
    message: &herdr_bus::Message,
) -> rusqlite::Result<Option<i64>> {
    let data = &message.data;
    let Some(resource) = feedback_on(&message.kind, data) else {
        return Ok(None);
    };
    // Feedback on a pull request the intake read as merged or closed reaches its owner; any other
    // read as closed may reopen nothing before its close arrives.
    let closed = closed_pull(&message.kind, data).is_some();
    // An agent's marked reply reopens nothing, whatever its time says against a skewed clock.
    if settles(&message.kind, data) || (data["open"] == false && !closed) || data["agent"] == true {
        return Ok(None);
    }
    // Pull request feedback reaches what the task owns; a comment elsewhere, its subscriptions only.
    let owner = match (FEEDBACK.contains(&message.kind.as_str()), closed) {
        (true, true) => {
            "(SELECT task, resource FROM owned UNION SELECT task, resource FROM closed_subscriptions)"
        }
        (true, false) => "owned",
        (false, _) => "subscriptions",
    };
    tx.query_row(
        &format!(
            "SELECT tasks.id FROM {owner} AS held JOIN tasks ON tasks.id = held.task
             WHERE held.resource = ?1 AND tasks.state = 'done'
             AND julianday(?2) >= julianday(tasks.changed)
             AND (?5 OR NOT EXISTS (SELECT 1 FROM inbox AS close WHERE type IN (?3, ?4) AND 'github:'
               || json_extract(data, '$.repo') || '#'
               || coalesce(json_extract(data, '$.pull_request'), json_extract(data, '$.issue')) = ?1
               AND NOT EXISTS (SELECT 1 FROM inbox AS open WHERE open.seq > close.seq
                 AND open.type NOT IN (?3, ?4) AND json_extract(open.data, '$.open') = 1
                 AND 'github:' || json_extract(open.data, '$.repo') || '#'
                   || coalesce(json_extract(open.data, '$.pull_request'),
                     json_extract(open.data, '$.issue')) = ?1)))
             AND NOT EXISTS (SELECT 1 FROM tasks AS other WHERE other.key = tasks.key
               AND other.state NOT IN ('done', 'failed', 'dropped'))
             AND (?6 OR NOT EXISTS (SELECT 1 FROM pull_requests WHERE task = tasks.id
               AND state = 'merged'))
             AND (NOT ?6 OR julianday(?2) - julianday(tasks.changed) < ?7)
             ORDER BY {}, tasks.id DESC LIMIT 1",
            crate::state::WAITS_ONLY
        ),
        params![
            resource,
            message.time.to_string(),
            CLOSED,
            ISSUE_CLOSED,
            data["open"] == true || closed,
            closed,
            priory_intake::intake::CLOSED_FEEDBACK_DAYS
        ],
        |row| row.get(0),
    )
    .optional()
}

/// Whether the intake knows no agent wrote a GitHub comment or review: another login wrote it, or
/// the person's login without the agent comment marker. It wakes its task whenever it was written.
pub(crate) fn not_agents(data: &Value) -> bool {
    data["own"] == false || data["agent"] == false
}

/// The report a comment in `message` posts when it lands on the own key of the newest task on that
/// key, which failed or was dropped before the comment was written, with no active task on the key:
/// nothing reopens such a task, so a person decides whether to revive it.
pub(crate) fn unheard(
    tx: &Transaction,
    message: &herdr_bus::Message,
) -> rusqlite::Result<Option<String>> {
    let data = &message.data;
    let Some(resource) = feedback_on(&message.kind, data).filter(|_| data["own"] != true) else {
        return Ok(None);
    };
    tx.query_row(
        "SELECT id, state FROM tasks WHERE key = ?1 AND state IN ('failed', 'dropped')
         AND julianday(?2) >= julianday(changed)
         AND id = (SELECT max(id) FROM tasks AS newest WHERE newest.key = ?1)",
        params![resource, message.time.to_string()],
        |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)),
    )
    .optional()
    .map(|task| {
        task.map(|(task, state)| {
            format!("{resource} has a new comment; its task {task} {state}: priory revive {task}")
        })
    })
}

/// Moves the done `task` back, as its next generation, to its workflow's `reopen` step, else the
/// step that opened its pull request, else its last step, with the feedback of the inbox entry
/// `seq` as its prompt.
pub(crate) fn reopen(tx: &Transaction, trace: &Trace, task: i64, seq: i64) -> rusqlite::Result<()> {
    let (workflow, at, generation, kind, data): (String, String, i64, String, String) = tx
        .query_row(
            "SELECT tasks.workflow, tasks.step, tasks.generation, inbox.type, inbox.data
             FROM tasks, inbox WHERE tasks.id = ?1 AND inbox.seq = ?2",
            params![task, seq],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ))
            },
        )?;
    let data: Value = serde_json::from_str(&data).expect("inbox data is JSON");
    let resource = feedback_on(&kind, &data).unwrap_or_default();
    let generation = reenter(tx, trace, task, &workflow, &at, generation, &resource)?;
    let place = crate::stack::place(tx, task, &resource)?;
    let said = reopened_by(&resource, place.as_deref(), &kind, &data);
    let mut text = format!("Feedback reopened this done task as generation {generation}: {said}");
    if let Some(note) = after_close(&kind, &data) {
        text = format!("{text}\n{note}");
    }
    wake_on(tx, task, &text, Some(seq))?;
    crate::state::restart(tx, task)?;
    let pull_request = FEEDBACK
        .contains(&kind.as_str())
        .then_some(resource.as_str());
    trace::reopened(tx, trace, task, &resource, pull_request)
}

/// Moves the done `task` back as `reopen` does, for the red checks `said` names at the head of
/// its pull request `resource`, with the red check of the inbox entry `seq` as its prompt. With
/// no `said`, a breaker's ask took the checks: the task sleeps until its answer.
pub(crate) fn reopen_red(
    tx: &Transaction,
    trace: &Trace,
    task: i64,
    seq: i64,
    resource: &str,
    said: Option<&str>,
) -> rusqlite::Result<()> {
    let (workflow, at, generation): (String, String, i64) = tx.query_row(
        "SELECT workflow, step, generation FROM tasks WHERE id = ?1",
        [task],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )?;
    let generation = reenter(tx, trace, task, &workflow, &at, generation, resource)?;
    match said {
        Some(said) => {
            let text = format!("Red CI reopened this done task as generation {generation}: {said}");
            wake_on(tx, task, &text, Some(seq))?;
        }
        None => {
            tx.execute("UPDATE tasks SET state = 'asleep' WHERE id = ?1", [task])?;
        }
    }
    crate::state::restart(tx, task)?;
    trace::reopened(tx, trace, task, resource, Some(resource))
}

/// Makes the done `task` its next generation at the step whose result opened `resource`, or its
/// workflow's `reopen` step, else the step it ended at, `at`. Returns the new generation.
pub(super) fn reenter(
    tx: &Transaction,
    trace: &Trace,
    task: i64,
    workflow: &str,
    at: &str,
    generation: i64,
    resource: &str,
) -> rusqlite::Result<i64> {
    let workflows = &trace.factory.workflows;
    let target = reentry(tx, workflows, task, workflow, at, resource)?;
    let generation = generation + 1;
    regenerate(tx, task, generation)?;
    enter(tx, task, workflow, &target, None, "", trace.factory)?;
    Ok(generation)
}

/// The step a done task reopens at.
pub(super) fn reentry(
    tx: &Connection,
    workflows: &Workflows,
    task: i64,
    workflow: &str,
    at: &str,
    resource: &str,
) -> rusqlite::Result<String> {
    let opened: Option<String> = tx
        .query_row(
            "SELECT results.step FROM actions JOIN results ON results.run = actions.result
             WHERE actions.task = ?1 AND actions.pull_request = ?2 AND actions.status = 'opened'
             ORDER BY actions.id DESC LIMIT 1",
            params![task, resource],
            |row| row.get(0),
        )
        .optional()?;
    let named = workflows
        .get(workflow)
        .and_then(|flow| flow.value.reopen.clone());
    Ok(named.or(opened).unwrap_or_else(|| at.to_owned()))
}

/// Ends the live run of `session`, whose tmux session was lost with its server, as `lost`.
/// Its task becomes `ready` with a prompt that says so, unless the task's previous run was lost or
/// repaired and this one stored no ask or wait: then the task blocks. A result would have settled
/// it instead.
pub(crate) fn lost(
    db: &mut Connection,
    trace: &Trace,
    session: &str,
    tmux: &str,
) -> rusqlite::Result<()> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let Some(run) = run(&tx, session)? else {
        return Ok(());
    };
    trace::account(&tx, trace, run.id, None)?;
    end(&tx, run.id, "lost")?;
    crate::state::requeue_unready(&tx, run.id)?;
    if let Some(before) = interrupted_before(&tx, run.id)? {
        let again = match before {
            Interrupted::Lost => "again",
            Interrupted::Repaired => "right after its repair,",
        };
        let reason = format!(
            "run {} was lost {again} before it made progress: tmux session {tmux} is gone",
            run.id
        );
        set(&tx, run.task, "blocked", None, Some(&reason))?;
    } else {
        let text = format!(
            "Priory found tmux session {tmux} gone, as after a reboot or a killed tmux server, so this run was interrupted. Check the worktree, then continue."
        );
        wake(&tx, run.task, &text)?;
        set(&tx, run.task, "ready", None, None)?;
    }
    tx.commit()
}

/// Ends the stalled run `run` as `restarted` and makes its task ready, so its next run resumes the
/// same session. Returns the tmux session to kill.
pub(crate) fn restart(
    tx: &Transaction,
    trace: &Trace,
    run: i64,
    why: &str,
) -> rusqlite::Result<String> {
    let text = format!(
        "Priory's handler restarted this run after it stalled: {why}. Check the worktree, then continue."
    );
    rest(tx, trace, run, "restarted", &text)
}

/// Ends `run` as `ended_as` and makes its task `ready` with `text` ahead of its other prompts: its
/// next run resumes the session once the room and the caps admit it. Returns the tmux session.
pub(crate) fn rest(
    tx: &Transaction,
    trace: &Trace,
    run: i64,
    ended_as: &str,
    text: &str,
) -> rusqlite::Result<String> {
    let (task, tmux): (i64, String) =
        tx.query_row("SELECT task, tmux FROM runs WHERE id = ?1", [run], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })?;
    trace::account(tx, trace, run, None)?;
    end(tx, run, ended_as)?;
    wake(tx, task, text)?;
    set(tx, task, "ready", None, None)?;
    Ok(tmux)
}

/// Queues the handler's `text` for the stalled run `run`, ahead of the task's other prompts, and
/// marks the run idle: the handler read on its screen that it waits for input.
pub(crate) fn nudge_stalled(tx: &Transaction, run: i64, text: &str) -> rusqlite::Result<()> {
    let task: i64 = tx.query_row("SELECT task FROM runs WHERE id = ?1", [run], |row| {
        row.get(0)
    })?;
    let id = queue_first(
        tx,
        task,
        &format!("Priory's handler read your screen after this run stalled: {text}"),
    )?;
    tx.execute("UPDATE outbox SET nudge = 1 WHERE id = ?1", [id])?;
    tx.execute("UPDATE runs SET idle = 1 WHERE id = ?1", [run])
        .map(drop)
}

/// What a repair found about a failed run, what it did, and whether the agent may start again.
pub(crate) struct Repair {
    pub cause: String,
    pub action: &'static str,
    pub gone: bool,
}

/// How the run before `run` was interrupted, when `run` stored no result, ask or wait: a repair
/// of this generation restarted it after an exit, or it was lost. An exit restarts nothing right
/// after a repair, and a loss nothing right after either.
pub(crate) fn interrupted_before(
    db: &Connection,
    run: i64,
) -> rusqlite::Result<Option<Interrupted>> {
    let before: Option<Option<String>> = db
        .query_row(
            "SELECT CASE
               WHEN EXISTS (SELECT 1 FROM results WHERE run = ?1)
                 OR EXISTS (SELECT 1 FROM asks WHERE run = ?1)
                 OR EXISTS (SELECT 1 FROM waits WHERE run = ?1) THEN NULL
               WHEN before.ended_as = 'lost' THEN 'lost'
               WHEN EXISTS (SELECT 1 FROM trace WHERE type = 'factory.task.repaired'
                 AND json_extract(event, '$.data.outcome') = 'ready'
                 AND json_extract(event, '$.data.generation') = tasks.generation
                 AND json_extract(event, '$.data.run') = CAST(before.id AS TEXT)) THEN 'repaired'
             END
             FROM runs AS this JOIN tasks ON tasks.id = this.task
             JOIN runs AS before ON before.task = this.task AND before.id < this.id
             WHERE this.id = ?1 ORDER BY before.id DESC LIMIT 1",
            [run],
            |row| row.get(0),
        )
        .optional()?;
    Ok(match before.flatten().as_deref() {
        Some("lost") => Some(Interrupted::Lost),
        Some(_) => Some(Interrupted::Repaired),
        None => None,
    })
}

/// How a run was interrupted before the next run of its task started.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Interrupted {
    Repaired,
    Lost,
}
