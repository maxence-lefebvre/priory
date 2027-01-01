use super::*;

/// Records how the command of `run` action `id` ended and moves its task by the outcome: the last
/// line of stdout when `next` names it and the command exited, else `ok` on exit 0 and `failed`
/// otherwise. A task the action no longer runs for, as after a cancel, stays where it is.
pub(crate) fn ran(
    db: &mut Connection,
    trace: &Trace,
    id: i64,
    status: &str,
    stdout: &str,
    stderr: &str,
) -> rusqlite::Result<()> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let still: bool = tx.query_row(crate::state::CURRENT_COMMAND, [id], |row| row.get(0))?;
    let kind: String = tx.query_row("SELECT action FROM actions WHERE id = ?1", [id], |row| {
        row.get(0)
    })?;
    if kind == "answer" {
        answer_ran(&tx, trace, id, still, status, stdout, stderr)?;
        return tx.commit();
    }
    let (task, workflow, at): (i64, String, String) = tx.query_row(
        "SELECT task, workflow, actions.step
         FROM actions JOIN tasks ON tasks.id = actions.task WHERE actions.id = ?1",
        [id],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )?;
    let here = step(&trace.factory.workflows, &workflow, &at);
    let next = here.map(|step| &step.next);
    let json = super::run_results::wants_json(here).then(|| {
        let secrets = crate::screen::secrets(&trace.factory.secret_envs());
        super::run_results::ended(status, stdout, next, &secrets)
    });
    let kept;
    let (outcome, error, stdout) = match &json {
        Some(ended) => {
            kept = priory_runtime::script::tail(stdout);
            (ended.outcome, ended.error.as_deref(), kept.as_str())
        }
        None => {
            let exit = status.strip_prefix("exit ");
            let named =
                stdout.lines().last().map(str::trim).filter(|line| {
                    exit.is_some() && next.is_some_and(|next| next.contains_key(*line))
                });
            let outcome = named.unwrap_or(if exit == Some("0") { "ok" } else { "failed" });
            (outcome, (exit != Some("0")).then_some(status), stdout)
        }
    };
    if let Some(object) = json.as_ref().and_then(|ended| ended.object.as_deref()) {
        super::run_results::store(&tx, id, object)?;
    }
    tx.execute(
        &format!(
            "UPDATE actions SET status = ?2, error = ?3, stdout = ?4, stderr = ?5, ended = {NOW}
             WHERE id = ?1"
        ),
        params![id, outcome, error, stdout, stderr],
    )?;
    if still {
        let target = next
            .and_then(|next| next.get(outcome).cloned())
            .unwrap_or_else(|| format!("{at}?{outcome}"));
        trace::ended(&tx, trace, task, outcome, None)?;
        enter(
            &tx,
            task,
            &workflow,
            &target,
            None,
            error.unwrap_or_default(),
            trace.factory,
        )?;
    }
    tx.commit()
}

/// The status of an answer's command that a daemon restart interrupted.
pub(crate) const UNCERTAIN: &str = "uncertain";

/// Records how the command of answer action `id` ended, `done` on exit 0, and wakes its task with
/// the exit and the tail of its output, unless the task moved on, as a cancel does. A step's ask
/// moves its task by the answer once the command is done, else asks the step again.
fn answer_ran(
    tx: &Transaction,
    trace: &Trace,
    id: i64,
    still: bool,
    status: &str,
    stdout: &str,
    stderr: &str,
) -> rusqlite::Result<()> {
    let (task, ask, revision, answer, ran): (i64, i64, i64, String, String) = tx.query_row(
        "SELECT actions.task, actions.ask, actions.revision, asks.answer, actions.command
         FROM actions JOIN asks ON asks.id = actions.ask WHERE actions.id = ?1",
        [id],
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
    let ran: command::Command = serde_json::from_str(&ran).expect("a stored command parses");
    let (outcome, error, how) = match status {
        "exit 0" => ("done", None, ": exit 0.".to_owned()),
        UNCERTAIN => (
            UNCERTAIN,
            Some("Priory stopped while it ran"),
            ", and Priory stopped while it ran, so whether it finished is uncertain. Check the target before you act on it."
                .to_owned(),
        ),
        status => ("failed", Some(status), format!(": {status}.")),
    };
    tx.execute(
        &format!(
            "UPDATE actions SET status = ?2, error = ?3, stdout = ?4, stderr = ?5, ended = {NOW}
             WHERE id = ?1"
        ),
        params![id, outcome, error, stdout, stderr],
    )?;
    // An approval holds only for the answer whose command ran.
    if outcome != "done" {
        tx.execute(
            "DELETE FROM approvals WHERE ask = ?1 AND revision = ?2",
            params![ask, revision],
        )?;
    }
    if !still {
        return Ok(());
    }
    let (kind, workflow, at): (String, String, String) = tx.query_row(
        "SELECT asks.kind, tasks.workflow, coalesce(asks.step, '')
         FROM asks JOIN tasks ON tasks.id = asks.task WHERE asks.id = ?1",
        [ask],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )?;
    if kind == "step" {
        let workflows = &trace.factory.workflows;
        if outcome == "done" {
            let target = answered_target(workflows, &workflow, &at, &answer);
            crate::grades::answered(tx, trace, task, &at, &answer, &target)?;
            trace::ended(tx, trace, task, &answer, None)?;
            enter(tx, task, &workflow, &target, None, "", trace.factory)?;
            return Ok(());
        }
        let context = format!(
            "answer {answer:?} ran {} in {}{how}",
            ran.shown(),
            ran.dir.display()
        );
        enter(tx, task, &workflow, &at, None, &context, trace.factory)?;
        return Ok(());
    }
    let answer = serde_json::to_string(&answer).expect("an answer serializes");
    wake(
        tx,
        task,
        &format!(
            "Ask {ask} was answered {answer} at revision {revision}, which ran {} in {}{how}\nstdout:\n{stdout}\nstderr:\n{stderr}",
            ran.shown(),
            ran.dir.display()
        ),
    )?;
    // The answer marked an asleep task running while its command runs, with no run of its own:
    // its end wakes it.
    let woke = tx.execute(
        "UPDATE tasks SET state = 'ready', reason = NULL WHERE id = ?1
         AND state IN ('running', 'asleep')
         AND NOT EXISTS (SELECT 1 FROM runs WHERE task = ?1 AND ended IS NULL)",
        [task],
    )?;
    if woke == 1 {
        raise(tx, task)?;
    }
    Ok(())
}

/// Records what the irreversible code step `at` of a staged task would have done, as an action
/// whose status is `staged`, and blocks the task there, so a person reads it on the desk.
pub(crate) fn staged(
    db: &mut Connection,
    task: i64,
    at: &Step,
    preview: &str,
) -> rusqlite::Result<()> {
    let action = at.action.as_deref().unwrap_or_default();
    let reason = format!(
        "staged: step {} would run {action}, and wrote nothing: priory actions shows what it would do",
        at.id,
    );
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    stage(&tx, task, &at.id, action, preview, &reason)?;
    tx.commit()
}

/// Records an action whose status is `staged`, with `preview` as its stdout, and blocks `task`
/// with `reason`.
fn stage(
    tx: &Transaction,
    task: i64,
    step: &str,
    action: &str,
    preview: &str,
    reason: &str,
) -> rusqlite::Result<()> {
    tx.execute(
        "INSERT INTO actions (task, step, action, status, stdout, result, inbox)
         VALUES (?1, ?2, ?3, 'staged', ?4,
           (SELECT max(run) FROM results WHERE task = ?1), (SELECT max(seq) FROM inbox))",
        params![task, step, action, preview],
    )?;
    set(tx, task, "blocked", None, Some(reason))
}

/// The action a staged irreversible model step records: the calls the guard recorded for `run`.
const MODEL_STEP: &str = "model-step";

/// The first line of a staged model step's preview, above the calls its agent asked to make.
const STAGED_HEADER: &str =
    "untrusted data: each call the agent asked to make, quoted as a JSON string";

/// Ends `run`, the run of an irreversible model step of a staged task, once it sent its result:
/// records the calls the guard held back as a `staged` action and blocks the task. False when its
/// task is not staged or its step is not irreversible, so the result moves the task as usual.
pub(super) fn staged_run(tx: &Transaction, run: &Run, factory: &Factory) -> rusqlite::Result<bool> {
    let irreversible = step(&factory.workflows, &run.workflow, &run.step)
        .is_some_and(|step| step.effect == Effect::Irreversible);
    let (trigger, flagged): (String, bool) = tx.query_row(
        "SELECT trigger, EXISTS (SELECT 1 FROM staged_tasks WHERE task = tasks.id)
         FROM tasks WHERE id = ?1",
        [run.task],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    if !irreversible || !(flagged || factory.staged(&trigger)) {
        return Ok(false);
    }
    let calls: Vec<String> = tx
        .prepare(
            "SELECT json_extract(event, '$.data.guard'), json_extract(event, '$.data.call')
             FROM trace WHERE type = 'factory.tool.staged'
             AND json_extract(event, '$.data.run') = ?1 ORDER BY seq",
        )?
        .query_map([run.id.to_string()], |row| {
            // The agent wrote the call: as a JSON string it stays on one line and cannot forge one.
            Ok(format!(
                "would run ({}): {}",
                row.get::<_, String>(0)?,
                serde_json::Value::String(row.get(1)?)
            ))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let preview = match calls.is_empty() {
        true => "would make no irreversible call".to_owned(),
        false => format!("{STAGED_HEADER}\n{}", calls.join("\n")),
    };
    let reason = format!(
        "staged: step {} ran as a trial and wrote nothing, holding back {} {}: priory actions shows {}",
        run.step,
        calls.len(),
        if calls.len() == 1 { "call" } else { "calls" },
        if calls.len() == 1 { "it" } else { "them" },
    );
    stage(tx, run.task, &run.step, MODEL_STEP, &preview, &reason)?;
    end(tx, run.id, "blocked")?;
    Ok(true)
}

/// Records the run of the code step `at`'s action, makes the task own the pull request it opened,
/// and moves the task by `next[status]`.
pub(crate) fn performed(
    db: &mut Connection,
    task: i64,
    workflow: &str,
    at: &Step,
    done: Done,
    trace: &Trace,
) -> rusqlite::Result<()> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    performed_in(&tx, task, workflow, at, done, trace)?;
    tx.commit()
}

/// As `performed`, in `tx`.
pub(crate) fn performed_in(
    tx: &Transaction,
    task: i64,
    workflow: &str,
    at: &Step,
    mut done: Done,
    trace: &Trace,
) -> rusqlite::Result<()> {
    for pull in &done.stack {
        if let Some(refused) = crate::state::taken(tx, task, &pull.resource, false)? {
            done.status = "failed";
            done.error = Some(refused);
            done.pull_request = None;
            done.stack.clear();
            break;
        }
    }
    tx.execute(
        "INSERT INTO actions (task, step, action, status, pull_request, commit_sha, error, stdout,
           result, inbox)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8,
           (SELECT max(run) FROM results WHERE task = ?1), (SELECT max(seq) FROM inbox))",
        params![
            task,
            at.id,
            at.action,
            done.status,
            done.pull_request,
            done.commit,
            done.error,
            done.stdout
        ],
    )?;
    for pull in &done.stack {
        tx.execute(
            "INSERT OR IGNORE INTO owns (task, resource) VALUES (?1, ?2)",
            params![task, pull.resource],
        )?;
        tx.execute(
            "INSERT OR IGNORE INTO subscriptions (task, resource) VALUES (?1, ?2)",
            params![task, pull.resource],
        )?;
        crate::stack::record(tx, task, &pull.resource, &pull.branch, &pull.base)?;
    }
    let target = at
        .next
        .get(done.status)
        .cloned()
        .unwrap_or_else(|| format!("{}?{}", at.id, done.status));
    let context = done.error.as_deref().unwrap_or_default();
    trace::ended(tx, trace, task, done.status, None)?;
    enter(tx, task, workflow, &target, None, context, trace.factory)?;
    Ok(())
}
