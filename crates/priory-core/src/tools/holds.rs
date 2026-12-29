use super::*;

/// Why a live run is stopped with its session kept.
#[derive(Clone, Copy)]
pub(crate) enum Stopped {
    /// To make room for this task.
    For(i64),
    /// For its task's hold, at its turn end.
    Held,
    /// For its task's hold, idle between turns.
    Idle,
    /// For its task's hold, inside its turn.
    Interrupted,
}

/// After the turn of a marked run, or inside it for `Interrupted`: settles it as `stop` does, but
/// stops it wherever its process would have gone on, with the stop prompt ahead of the task's
/// queued prompts. Returns the tmux session to kill.
pub(crate) fn stop_marked(
    tx: &Transaction,
    session: &str,
    trace: &Trace,
    why: Stopped,
) -> rusqlite::Result<Option<String>> {
    let Some(mut run) = run(tx, session)? else {
        return Ok(None);
    };
    // A step over its budget fails, marked or not. A turn that has not ended may have no tokens
    // to price yet: with no result sent, a later turn end prices it.
    let unpriced = matches!(why, Stopped::Idle | Stopped::Interrupted) && !sent(tx, run.id)?;
    if !unpriced && let Some(kill) = over_spent(tx, &run, trace)? {
        return Ok(kill);
    }
    // No process carries on, so a next step of the same agent gets a new run.
    let agent = run.agent.take();
    let settled = settle(tx, &run, trace)?;
    if let Some(kill) = settled {
        let (state, at, ended_as): (String, String, Option<String>) = tx.query_row(
            "SELECT tasks.state, tasks.step, runs.ended_as FROM tasks JOIN runs ON runs.task = tasks.id
             WHERE runs.id = ?1",
            [run.id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )?;
        let carried = state == "ready"
            && ended_as.as_deref() == Some("moved")
            && step(&trace.factory.workflows, &run.workflow, &at).is_some_and(|next| {
                next.decides == Decider::Model
                    && next.agent.is_some()
                    && next.agent == agent
                    && next.effect != Effect::Irreversible
            });
        if !carried {
            return Ok(kill);
        }
    }
    match why {
        Stopped::For(head) => stop_for(tx, trace, run.id, head)?,
        Stopped::Held | Stopped::Idle | Stopped::Interrupted => stop_held(tx, &run)?,
    }
    Ok(Some(run.tmux))
}

/// Ends `run` as `held`, if it is not ended yet, and holds its task with the stop prompt ahead of
/// its queued prompts.
fn stop_held(tx: &Transaction, run: &Run) -> rusqlite::Result<()> {
    let text = crate::hold::prompt(tx, run)?;
    crate::hold::forget_unprompted(tx, run.id)?;
    crate::state::requeue_unready(tx, run.id)?;
    tx.execute(
        "UPDATE outbox SET state = 'uncertain' WHERE run = ?1 AND state = 'attempted'",
        [run.id],
    )?;
    tx.execute(
        &format!("UPDATE runs SET ended = coalesce(ended, {NOW}), ended_as = 'held' WHERE id = ?1"),
        [run.id],
    )?;
    wake(tx, run.task, &text)?;
    set(tx, run.task, "ready", None, None)?;
    crate::hold::park(tx, run.task).map(drop)
}

/// Ends the idle live run of `session` for its task's hold, unless its mark no longer stops it.
/// Returns the tmux session to kill.
pub(crate) fn hold_idle(
    db: &mut Connection,
    trace: &Trace,
    session: &str,
) -> rusqlite::Result<Option<String>> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let Some(run) = run(&tx, session)? else {
        return Ok(None);
    };
    // A timed hold whose time passed while the task was marked stops nothing.
    if !crate::hold::lapse_passed(&tx, run.task)? {
        tx.commit()?;
        return Ok(None);
    }
    match crate::hold::stops_idle(&tx, run.id, trace.factory, &commands)? {
        crate::hold::Idle::Stops => {}
        crate::hold::Idle::Waits => return Ok(None),
        crate::hold::Idle::Protected(why) => {
            crate::hold::show_protected(&tx, run.task, &why)?;
            tx.commit()?;
            return Ok(None);
        }
    }
    trace::account(&tx, trace, run.id, None)?;
    let kill = stop_marked(&tx, session, trace, Stopped::Idle)?;
    tx.commit()?;
    Ok(kill)
}

/// What runs under the agent of tmux session `tmux` that runs harness session `session` with
/// `harness`. Claude Code runs each command through a shell that sources its snapshot; another
/// harness's commands cannot be told from its tool servers.
fn commands(tmux: &str, session: &str, harness: Option<&str>) -> crate::hold::Commands {
    use crate::hold::Commands;
    if harness != Some("claude-code") {
        let harness = harness.unwrap_or("unknown");
        return Commands::Unknown(format!(
            "Priory cannot tell whether its {harness} agent still runs a command"
        ));
    }
    let pid = match priory_runtime::runtime::pane_pid(tmux, session) {
        priory_runtime::runtime::Found::Live(pid) => pid,
        _ => {
            return Commands::Unknown("tmux did not name its agent's process".to_owned());
        }
    };
    match priory_runtime::room::descendants(pid) {
        None => Commands::Unknown("its agent's processes cannot be read".to_owned()),
        Some(lines)
            if lines
                .iter()
                .any(|line| line.contains("/shell-snapshots/snapshot")) =>
        {
            Commands::Running
        }
        Some(_) => Commands::Quiet,
    }
}

/// Holds `task` as `hold` does, and ends its live run at once rather than at its turn end. Refused
/// for a run that `preempt::guarded` protects. Returns the reply and the tmux session to kill.
pub(super) fn hold_now(
    tx: &Transaction,
    task: i64,
    hold: &priory_factory::factory::Hold,
    trace: &Trace,
) -> rusqlite::Result<(Result<String, String>, Option<String>)> {
    let state = tx
        .query_row("SELECT state FROM tasks WHERE id = ?1", [task], |row| {
            row.get::<_, String>(0)
        })
        .optional()?;
    let live: Option<(i64, String)> = tx
        .query_row(
            "SELECT id, session FROM runs WHERE task = ?1 AND ended IS NULL",
            [task],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    if state.as_deref() == Some("running") {
        let refused = match &live {
            None => Some(format!(
                "task {task} has no live run to interrupt: leave out --now to hold it once its command ends"
            )),
            Some((run, _)) => crate::hold::guarded(tx, *run, trace.factory)?
                .map(|why| format!("{why}: leave out --now to hold it after its turn")),
        };
        if let Some(why) = refused {
            return Ok((Err(why), None));
        }
    }
    let marked = crate::hold::hold(tx, task, hold, trace.factory)?;
    let Some((run, session)) =
        live.filter(|_| marked.is_ok() && state.as_deref() == Some("running"))
    else {
        return Ok((marked, None));
    };
    // Ending the run would drop the result its gate grades: the verdict moves the task first.
    if crate::gates::grading(tx, run)?.is_some() {
        let until = if crate::gates::turn_over(tx, run)? {
            "its process goes on until the gate's verdict"
        } else {
            "its turn still runs, and its process goes on until the turn's end and the gate's verdict"
        };
        return Ok((marked.map(|marked| format!("{marked}; {until}")), None));
    }
    trace::account(tx, trace, run, None)?;
    let kill = stop_marked(tx, &session, trace, Stopped::Interrupted)?;
    let (state, reason): (String, Option<String>) = tx.query_row(
        "SELECT state, reason FROM tasks WHERE id = ?1",
        [task],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let reply = match (state.as_str(), reason) {
        ("held", Some(reason)) => format!("task {task} {reason}"),
        _ if crate::hold::is_marked(tx, task)? => {
            format!("task {task} is {state}; the hold still applies")
        }
        _ => format!("task {task} is {state}; the hold no longer applies"),
    };
    Ok((Ok(reply), kill))
}

/// Ends the run `run` as `preempted` for task `head`, if it is not ended yet, and makes its task
/// `ready` with the stop prompt ahead of its queued prompts.
pub(crate) fn stop_for(
    tx: &Transaction,
    trace: &Trace,
    run: i64,
    head: i64,
) -> rusqlite::Result<()> {
    let (task, waited): (i64, Option<i64>) = tx.query_row(
        "SELECT task, CAST(round((julianday('now') - julianday(marked)) * 86400000) AS INTEGER)
         FROM runs WHERE id = ?1",
        [run],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    tx.execute(
        &format!(
            "UPDATE runs SET ended = coalesce(ended, {NOW}), ended_as = 'preempted' WHERE id = ?1"
        ),
        [run],
    )?;
    let (band, text) = crate::preempt::prompt(tx, trace.factory, head)?;
    wake(tx, task, &text)?;
    tx.execute(
        "UPDATE tasks SET state = 'ready', reason = ?2, preempted = ?3 WHERE id = ?1",
        params![
            task,
            format!("stopped for task {head} ({band}); resumes when there is room"),
            head
        ],
    )?;
    trace::preempted(tx, trace, run, head, &band, waited)
}

/// Ends the idle live run of `session`, marked to stop, as `preempted`, unless its mark no longer
/// holds. Returns the tmux session to kill.
pub(crate) fn preempt_idle(
    db: &mut Connection,
    trace: &Trace,
    session: &str,
    watched: &dyn Fn(&str) -> bool,
) -> rusqlite::Result<Option<String>> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let Some(run) = run(&tx, session)? else {
        return Ok(None);
    };
    let idle: bool = tx.query_row("SELECT idle FROM runs WHERE id = ?1", [run.id], |row| {
        row.get(0)
    })?;
    let Some(head) = crate::preempt::due(&tx, run.id, watched)?.filter(|_| idle) else {
        tx.commit()?;
        return Ok(None);
    };
    trace::account(&tx, trace, run.id, None)?;
    stop_for(&tx, trace, run.id, head)?;
    tx.commit()?;
    Ok(Some(run.tmux))
}

/// Stores the result a gate held for run `run`, live or asleep on the gate's ask, once the gate
/// refused none of it, and, when the run's turn already ended, moves its task as its `Stop` would
/// have. Returns why the
/// result cannot be stored, or the tmux session to kill.
pub(crate) fn release(
    tx: &Transaction,
    run: i64,
    arguments: &Value,
    stopped: bool,
    trace: &Trace,
    head: &dyn Fn(&Path, &str) -> Option<String>,
) -> rusqlite::Result<Result<Option<String>, String>> {
    let live = tx
        .query_row(
            "SELECT session FROM runs WHERE id = ?1 AND ended IS NULL",
            [run],
            |row| row.get::<_, String>(0),
        )
        .optional()?;
    let live = live
        .map(|session| self::run(tx, &session))
        .transpose()?
        .flatten();
    let parked = live.is_none();
    let Some(run) = live.map_or_else(|| asleep(tx, run), |live| Ok(Some(live)))? else {
        return Ok(Err(format!("run {run} ended before its gate graded it")));
    };
    if let Err(refused) = result(tx, &run, arguments, trace.factory, head, None)? {
        return Ok(Err(refused));
    }
    tx.execute("UPDATE runs SET nudgeable = 0 WHERE id = ?1", [run.id])?;
    if !stopped {
        return Ok(Ok(None));
    }
    if !parked {
        if says_first(tx, &run, trace)? {
            return Ok(Ok(None));
        }
        let kill = settle(tx, &run, trace)?.flatten();
        // As at a `Stop`: a run carried into the next step compacts before that step's prompt.
        overflow(
            tx,
            &run.session,
            &crate::gauge::kept(tx, &run.session)?,
            trace,
        )?;
        return Ok(Ok(kill));
    }
    // The run ended when it slept on the gate's ask; the answer only says how.
    let ended: String = tx.query_row("SELECT ended FROM runs WHERE id = ?1", [run.id], |row| {
        row.get(0)
    })?;
    let unread = says_first(tx, &run, trace)?;
    settle(tx, &run, trace)?;
    tx.execute(
        "UPDATE runs SET ended = ?2 WHERE id = ?1",
        params![run.id, ended],
    )?;
    if unread {
        keep_unread(tx, trace, &run)?;
    }
    Ok(Ok(None))
}

/// Records the `say` prompts left queued for the task of `run`, which slept on its gate's ask,
/// once the gate's verdict ended the task: no process carries on to type them, so they wait for
/// the first prompt of the task's next generation. Records `factory.say.kept`.
fn keep_unread(tx: &Transaction, trace: &Trace, run: &Run) -> rusqlite::Result<()> {
    let ended: bool = tx.query_row(
        "SELECT state IN ('done', 'failed', 'dropped') FROM tasks WHERE id = ?1",
        [run.task],
        |row| row.get(0),
    )?;
    if !ended {
        return Ok(());
    }
    let unread: i64 = tx.query_row(
        "SELECT count(*) FROM says CROSS JOIN outbox ON outbox.id = says.outbox
         WHERE task = ?1 AND state = 'queued'",
        [run.task],
        |row| row.get(0),
    )?;
    let fields = json!({ "prompts": unread });
    trace::terminal(tx, trace, "factory.say.kept", run.id, fields)
}

/// The run `id` that slept while its gate's ask waited on a person, with its task still asleep on
/// it. No process carries on, so its next step needs a new run.
fn asleep(tx: &Transaction, id: i64) -> rusqlite::Result<Option<Run>> {
    tx.query_row(
        "SELECT runs.id, runs.task, runs.step, tasks.workflow, runs.tmux, runs.session, runs.debate
         FROM runs JOIN tasks ON tasks.id = runs.task
         WHERE runs.id = ?1 AND runs.ended_as = 'asleep' AND tasks.state = 'asleep'",
        [id],
        |row| {
            Ok(Run {
                id: row.get(0)?,
                task: row.get(1)?,
                step: row.get(2)?,
                agent: None,
                workflow: row.get(3)?,
                tmux: row.get(4)?,
                session: row.get(5)?,
                debate: row.get(6)?,
            })
        },
    )
    .optional()
}

/// Ends the live run `run` as asleep and puts its running task to sleep, as an open ask does.
/// Returns the tmux session to kill.
pub(crate) fn sleep(
    tx: &Transaction,
    run: i64,
    factory: &Factory,
) -> rusqlite::Result<Option<String>> {
    let session: Option<String> = tx
        .query_row(
            "SELECT session FROM runs WHERE id = ?1 AND ended IS NULL",
            [run],
            |row| row.get(0),
        )
        .optional()?;
    let Some(run) = session
        .map(|session| self::run(tx, &session))
        .transpose()?
        .flatten()
    else {
        return Ok(None);
    };
    let kill = crate::kept::rest(tx, factory, &run)?;
    tx.execute(
        "UPDATE tasks SET state = 'asleep' WHERE id = ?1 AND state = 'running'",
        [run.task],
    )?;
    crate::hold::show_mark(tx, run.task)?;
    Ok(kill)
}

/// Queues the reason a gate refused a result as the task's next prompt, with how to end its step.
pub(crate) fn refused(tx: &Transaction, task: i64, text: &str) -> rusqlite::Result<()> {
    wake(tx, task, text).map(drop)
}

/// Measure a change to it first with `nudge.eval.toml` (docs/evaluating-a-prompt.md).
pub(super) const NUDGE: &str = include_str!("../nudge.txt");

/// Queues one nudge, ahead of any queued event, after a silent turn that Priory typed.
pub(super) fn nudge(tx: &Transaction, run: i64, task: i64) -> rusqlite::Result<()> {
    let (nudgeable, ending, debate): (bool, Option<String>, bool) = tx.query_row(
        "SELECT runs.nudgeable, tasks.ending, runs.debate IS NOT NULL FROM runs
         JOIN tasks ON tasks.id = runs.task WHERE runs.id = ?1",
        [run],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )?;
    if !nudgeable {
        return Ok(());
    }
    // A debate turn has one tool to end it, so its nudge names only that one.
    let nudge = if debate {
        crate::debate::NUDGE
    } else {
        NUDGE.trim_end()
    };
    let text = match ending {
        Some(ending) => format!("{nudge}\n{ending}"),
        None => nudge.to_owned(),
    };
    let id = queue_first(tx, task, &text)?;
    tx.execute("UPDATE outbox SET nudge = 1 WHERE id = ?1", [id])
        .map(drop)
}

/// Settles the live run of `session`, whose agent process is gone, as its `Stop` would have, when a
/// result, ask or wait ended its turn. Says whether one did; otherwise nothing changes.
pub(crate) fn gone(db: &mut Connection, session: &str, trace: &Trace) -> rusqlite::Result<bool> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let Some(mut run) = run(&tx, session)? else {
        return Ok(false);
    };
    // No process carries on, so even a next step of the same agent needs a new run.
    run.agent = None;
    trace::account(&tx, trace, run.id, None)?;
    let settled = settle(&tx, &run, trace)?.is_some();
    tx.commit()?;
    Ok(settled)
}
