use super::*;

/// A person's `priory dismiss`: it closes an open ask with no answer, at `revision` if given.
#[derive(serde::Serialize, serde::Deserialize)]
pub struct Dismiss {
    pub dismiss: i64,
    pub revision: Option<i64>,
}

/// Closes an ask with no answer. An agent's asleep task wakes with a line that says so; a step's
/// ask, which only its options move on, is refused.
pub(crate) fn dismiss(
    db: &mut Connection,
    dismiss: &Called<Dismiss>,
    factory: &priory_factory::factory::Factory,
) -> rusqlite::Result<Result<String, String>> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if let Some(before) = dismiss.before(&tx)? {
        return Ok(before);
    }
    let dismissed = dismiss_in_tx(&tx, &dismiss.write, factory, None)?;
    if let Ok(reply) = &dismissed {
        dismiss.applied(&tx, reply)?;
        tx.commit()?;
    }
    Ok(dismissed)
}

/// Dismisses an ask in `tx`, writing nothing when it refuses. `by` names an outside session that
/// dismissed it, as `answered_by` does; `None` is a person.
pub(crate) fn dismiss_in_tx(
    tx: &Transaction,
    dismiss: &Dismiss,
    factory: &priory_factory::factory::Factory,
    by: Option<&str>,
) -> rusqlite::Result<Result<String, String>> {
    if let Some(waiting) = super::undo::waiting(tx, dismiss.dismiss)? {
        return Ok(Err(waiting));
    }
    let ask = match open_ask(tx, dismiss.dismiss, dismiss.revision)? {
        Ok(ask) => ask,
        Err(error) => return Ok(Err(error)),
    };
    let label = &ask.label;
    if ask.kind == "step" || crate::hold::of_ask(tx, dismiss.dismiss)?.is_some() {
        return Ok(Err(format!(
            "ask {label} moves its task on by its options: answer it instead"
        )));
    }
    if let Some(task) = ask.task
        && let Some(refused) = crate::abbots::caps::refused(tx, task)?
    {
        return Ok(Err(format!("ask {label} is not dismissed: {refused}")));
    }
    tx.execute(
        "UPDATE asks SET withdrawn = 1, withdrawn_reason = 'dismissed', answered_by = ?2 WHERE id = ?1",
        params![dismiss.dismiss, by],
    )?;
    withdraw_waits(tx, dismiss.dismiss, "dismissed")?;
    drop_lead(tx, dismiss.dismiss, &format!("ask {label} was dismissed"))?;
    crate::deliver::queue(tx, dismiss.dismiss, None, by, factory)?;
    if let Some(task) = ask.task {
        wake(
            tx,
            task,
            &format!(
                "{} dismissed ask {label} without an answer. Continue your task.",
                decider(by.unwrap_or_default())
            ),
        )?;
        if ask.state == "asleep" {
            set(tx, task, "ready", None, None)?;
            raise(tx, task)?;
        }
    }
    Ok(Ok(format!("ask {label} dismissed")))
}

/// A person's desk action on a task, as `priory resume`, `cancel`, `revive`, `fresh`, `hold` or
/// `release` sends it on the socket.
#[derive(serde::Serialize, serde::Deserialize)]
pub struct Act {
    pub act: String,
    pub task: i64,
    /// The step `revive` restarts at, instead of the one the task ended on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hold: Option<priory_factory::factory::Hold>,
    /// What `say` tells the task's agent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// The pull request `say` reopens a done task on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pull_request: Option<String>,
    /// Whether `say` also resumes a blocked task, and queues nothing while its text is still queued.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub resume: bool,
    /// The state revision a person's `hold`, `release` or `cancel` was made on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected: Option<i64>,
    /// Whether `hold` ends a running task's turn at once.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub now: bool,
    /// The kept prompt `unsay` takes back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt: Option<i64>,
    /// The say `unsay` takes back, by its id on every runner: `<runner>:<prompt>`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub say: Option<String>,
}

/// Applies a desk action. `resume` makes a blocked task `ready`, with a prompt that says why it
/// stopped. `cancel` drops an active task and ends its live run. `revive` restarts a failed or
/// dropped task as its next generation. `fresh` starts a task's next run in a new session. `hold`
/// and `release` hold a queued, ready or running task and let it go. Returns the reply and a tmux
/// session to kill.
pub(crate) fn act(
    db: &mut Connection,
    act: &Act,
    trace: &Trace,
) -> rusqlite::Result<(Result<String, String>, Option<String>)> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if let Err(stale) = crate::state::expect_revision(&tx, act.expected) {
        return Ok((Err(stale), None));
    }
    let acted = act_in_tx(&tx, act, trace)?;
    if acted.0.is_ok() {
        tx.commit()?;
    }
    Ok(acted)
}

/// Applies a desk action in `tx`. A refusal may leave writes in `tx`, which the caller drops.
pub(crate) fn act_in_tx(
    tx: &Transaction,
    act: &Act,
    trace: &Trace,
) -> rusqlite::Result<(Result<String, String>, Option<String>)> {
    let factory = trace.factory;
    let host = crate::abbots::caps::host_of(tx, act.task)?;
    if act.act != "cancel"
        && let Some(refused) = crate::abbots::caps::refused(tx, act.task)?
    {
        return Ok((Err(refused), None));
    }
    if let ("hold", Some(hold), true) = (act.act.as_str(), &act.hold, act.now) {
        return hold_now(tx, act.task, hold, trace);
    }
    let held = match (act.act.as_str(), &act.hold) {
        ("hold", Some(hold)) => Some(crate::hold::hold(tx, act.task, hold, factory)?),
        ("release", _) => Some(crate::hold::release_task(tx, act.task)?),
        _ => None,
    };
    if let Some(reply) = held {
        return Ok((reply, None));
    }
    let Some((state, reason)) = tx
        .query_row(
            "SELECT state, reason FROM tasks WHERE id = ?1",
            [act.task],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?)),
        )
        .optional()?
    else {
        return Ok((Err(format!("there is no task {}", act.task)), None));
    };
    match act.act.as_str() {
        "resume" if state == "blocked" => Ok((Ok(resume(tx, act.task, reason.as_deref())?), None)),
        "resume" => Ok((
            Err(format!("task {} is {state}, not blocked", act.task)),
            None,
        )),
        "say" => {
            let Some(text) = act.text.as_deref().filter(|text| !text.trim().is_empty()) else {
                return Ok((Err("say needs a text".to_owned()), None));
            };
            // A fixed first line keeps a text starting with `/` from running as a slash command.
            let text = format!("{SAYS}{text}");
            if act.resume && still_queued(tx, act.task, &text)? {
                let said = format!("task {} already has this say queued", act.task);
                if state != "blocked" {
                    return Ok((Ok(said), None));
                }
                let resumed = resume(tx, act.task, reason.as_deref())?;
                return Ok((Ok(format!("{said}; {resumed}")), None));
            }
            let said = match state.as_str() {
                "done" => {
                    crate::late_says::say(tx, trace, act.task, &text, act.pull_request.as_deref())?
                }
                _ => say_or_hold(
                    tx,
                    act.task,
                    &text,
                    &state,
                    &factory.workflows,
                    Speaker::Person,
                )?,
            };
            if !(act.resume && state == "blocked") {
                return Ok((said, None));
            }
            let Ok(said) = said else {
                return Ok((said, None));
            };
            let resumed = resume(tx, act.task, reason.as_deref())?;
            Ok((Ok(format!("{said}; {resumed}")), None))
        }
        "unsay" => Ok((
            unsay(
                tx,
                trace.runner.as_deref(),
                act.task,
                act.prompt,
                act.say.as_deref(),
            )?,
            None,
        )),
        "wake" => {
            wake_for_attach(tx, act.task, &state, &factory.workflows).map(|woke| (woke, None))
        }
        "cancel" if ["done", "failed", "dropped"].contains(&state.as_str()) => {
            Ok((Err(format!("task {} is already {state}", act.task)), None))
        }
        "cancel" => {
            let still = crate::cloud::left(tx, act.task)?;
            let tmux = cancel(tx, act.task, "cancelled from the desk")?;
            let still = still.map_or_else(String::new, |still| format!("; {still}"));
            let again = host.map_or_else(String::new, |abbot| {
                format!(
                    "; abbot {abbot}'s breaker asks again on the next tick. {}",
                    crate::abbots::caps::RELEASE
                )
            });
            Ok((Ok(format!("task {} dropped{still}{again}", act.task)), tmux))
        }
        "revive" => Ok((revive(tx, act, factory)?, None)),
        "fresh" => super::fresh::fresh(tx, act.task, &state, trace),
        other => Ok((Err(format!("unknown action {other}")), None)),
    }
}

/// Makes the blocked `task` ready with a prompt that says why it stopped, or queued when no run
/// ever took its step prompt.
fn resume(tx: &Transaction, task: i64, reason: Option<&str>) -> rusqlite::Result<String> {
    let unstarted: bool = tx.query_row(
        "SELECT NOT EXISTS (SELECT 1 FROM runs WHERE task = ?1)
         AND NOT EXISTS (SELECT 1 FROM outbox WHERE task = ?1 AND state = 'queued')",
        [task],
        |row| row.get(0),
    )?;
    if unstarted {
        set(tx, task, "queued", None, None)?;
        return Ok(format!("task {task} is queued"));
    }
    // A reason from a run that never started describes the launch, not the agent's work.
    let started: bool = tx.query_row(
        "SELECT coalesce((SELECT ready FROM runs WHERE task = ?1 ORDER BY id DESC LIMIT 1), 0)",
        [task],
        |row| row.get(0),
    )?;
    let text = match reason.filter(|_| started) {
        Some(reason) => format!("{RESUMED} after: {reason}. {CONTINUE}"),
        None => format!("{RESUMED}. {CONTINUE}"),
    };
    unresume(tx, task)?;
    wake(tx, task, &text)?;
    set(tx, task, "ready", None, None)?;
    Ok(format!("task {task} is ready"))
}

/// Whether `text` is still in a prompt of `task` that no run has taken, or that a run typed and
/// never submitted: a run that ends before the submit queues a copy of it, which carries the text.
fn still_queued(tx: &Transaction, task: i64, text: &str) -> rusqlite::Result<bool> {
    tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM outbox WHERE task = ?1
           AND state IN ('queued', 'held', 'attempted') AND instr(text, ?2) > 0)",
        params![task, text],
        |row| row.get(0),
    )
}

/// Drops an active task with `reason`, ends its live run and its holds, and returns the run's tmux
/// session to kill once the transaction commits.
pub(crate) fn cancel(
    tx: &Transaction,
    task: i64,
    reason: &str,
) -> rusqlite::Result<Option<String>> {
    let left = crate::cloud::left(tx, task)?;
    let tmux = tx
        .query_row(
            "SELECT tmux FROM runs WHERE task = ?1 AND ended IS NULL",
            [task],
            |row| row.get::<_, String>(0),
        )
        .optional()?;
    tx.execute(
        &format!(
            "UPDATE runs SET ended = {NOW}, ended_as = 'cancelled' WHERE task = ?1 AND ended IS NULL"
        ),
        [task],
    )?;
    crate::hold::close_asks(tx, task)?;
    tx.execute(
        &format!(
            "UPDATE holds SET released = {NOW}, released_as = 'cancelled' WHERE task = ?1 AND released IS NULL"
        ),
        [task],
    )?;
    let reason = match left {
        Some(left) => format!("{reason}; {left}"),
        None => reason.to_owned(),
    };
    set(tx, task, "dropped", None, Some(&reason))?;
    Ok(tmux)
}

/// Wakes the asleep, unretired `task` so its next run resumes its agent's session for a person
/// who attaches. Its open asks and waits stay open. A task already `ready` or `running` needs no
/// wake. It refuses any other task, and a wake that would start no run, as `say` at a step no agent
/// runs or with a result a gate holds.
fn wake_for_attach(
    tx: &Transaction,
    task: i64,
    state: &str,
    workflows: &Workflows,
) -> rusqlite::Result<Result<String, String>> {
    let retired: bool = tx.query_row(
        "SELECT retired IS NOT NULL FROM tasks WHERE id = ?1",
        [task],
        |row| row.get(0),
    )?;
    match state {
        "ready" | "running" => return Ok(Ok(format!("task {task} is {state}"))),
        "asleep" if !retired => {}
        _ => return Ok(Err(format!("task {task} is {state}, with no live run"))),
    }
    if let Err(refused) = say(tx, task, WOKEN, state, workflows)? {
        return Ok(Err(refused));
    }
    tx.execute(
        "INSERT OR IGNORE INTO attach_prompts (outbox)
         SELECT id FROM outbox WHERE task = ?1 AND state = 'queued' AND compact = 0 AND wakes",
        [task],
    )?;
    let woke: String = tx.query_row("SELECT state FROM tasks WHERE id = ?1", [task], |row| {
        row.get(0)
    })?;
    Ok(match woke.as_str() {
        "ready" => Ok(format!("task {task} is ready")),
        _ => Err(format!(
            "task {task} is asleep, and a wake starts no run of it now"
        )),
    })
}

/// Records `said`, a person's `say`, as carried by the outbox row `prompt`, after any it carries.
pub(super) fn hear(tx: &Transaction, prompt: i64, said: Option<&str>) -> rusqlite::Result<()> {
    let Some(said) = said else {
        return Ok(());
    };
    tx.execute(
        "INSERT INTO says (outbox, said) VALUES (?1, ?2)
         ON CONFLICT (outbox) DO UPDATE SET said = said || char(10) || excluded.said",
        params![prompt, said],
    )
    .map(drop)
}
