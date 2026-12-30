//! The daemon's answer to the tool guard: whether a run may make an irreversible call.

use crate::trace::{self, Trace};
use priory_factory::factory::{Effect, Step};
use priory_factory::guard::{NEED_APPROVAL, PRIVATE, SIGN_IN, STAGED_PUBLISH, UNREADABLE};
use priory_runtime::runtime;
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use std::path::Path;

/// The hook's line: `{"guard": {...}}`.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Line {
    pub guard: Call,
}

/// A guarded call a run is about to make.
#[derive(serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Call {
    pub session: String,
    pub guard: String,
    pub call: String,
    pub tool: String,
    /// The same tool call also moves the branch's commit, as `git commit && gh pr merge` does.
    #[serde(default)]
    pub moves_head: bool,
}

struct Run {
    id: i64,
    task: i64,
    workflow: String,
    step: String,
    worktree: Option<String>,
    branch: Option<String>,
    agent: Option<String>,
    /// The task is a trial: its trigger is `staged`, or `priory trigger try` started it.
    staged: bool,
}

/// Allows the call when its workflow allows the guard, or when the task's step is irreversible,
/// names the guard in its own `guard.allow`, and is approved at the task's current commit or
/// autonomous; `NEED_APPROVAL` guards need the approval. Every call let through of a guard with a
/// `[guard.caps]` entry is counted, and so is one of a guard a capped irreversible step names,
/// also when its workflow allows it; no other workflow-allowed call is recorded. A denial is the
/// reason the agent reads, and it is recorded on the task as `factory.tool.denied`. At the
/// irreversible step of a staged task, a call it would let through is denied and recorded as
/// `factory.tool.staged`.
pub(crate) fn decide(
    db: &mut Connection,
    call: &Call,
    trace: &Trace,
) -> rusqlite::Result<Result<String, String>> {
    let denied = |why: &str| {
        format!(
            "Priory denied `{}`: it is irreversible (guard `{}`) and {why}. Do not try it another way. If a person must do or approve it, call the ask tool of the priory MCP server; otherwise end the step with the result tool.",
            call.call, call.guard
        )
    };
    let run = db
        .query_row(
            "SELECT runs.id, runs.task, tasks.workflow, tasks.step, tasks.worktree, tasks.branch, runs.agent,
               tasks.trigger, EXISTS (SELECT 1 FROM staged_tasks WHERE staged_tasks.task = tasks.id)
             FROM runs JOIN tasks ON tasks.id = runs.task
             WHERE runs.session = ?1 AND runs.ended IS NULL ORDER BY runs.id DESC LIMIT 1",
            [&call.session],
            |row| {
                Ok(Run {
                    id: row.get(0)?,
                    task: row.get(1)?,
                    workflow: row.get(2)?,
                    step: row.get(3)?,
                    worktree: row.get(4)?,
                    branch: row.get(5)?,
                    agent: row.get(6)?,
                    staged: row.get::<_, bool>(8)?
                        || trace.factory.staged(&row.get::<_, String>(7)?),
                })
            },
        )
        .optional()?;
    let Some(run) = run else {
        return Ok(Err(denied("this session runs no task step")));
    };
    // Fail closed: what the guard cannot read, nothing grants.
    if call.guard == UNREADABLE {
        let reason = denied("is too deeply nested for the guard to read");
        let tx = db.transaction()?;
        trace::tool_denied(&tx, trace, run.task, run.id, call, &reason)?;
        tx.commit()?;
        return Ok(Err(reason));
    }
    if call.guard == PRIVATE {
        let reason = denied("would publish a private term");
        let tx = db.transaction()?;
        trace::tool_denied(&tx, trace, run.task, run.id, call, &reason)?;
        tx.commit()?;
        return Ok(Err(reason));
    }
    if call.guard == SIGN_IN {
        return sign_in(db, call, &run, trace);
    }
    let workflow = trace
        .factory
        .workflows
        .get(&run.workflow)
        .map(|flow| &flow.value);
    let step = workflow
        .and_then(|flow| flow.step(&run.step))
        .filter(|step| step.effect == Effect::Irreversible);
    // A hook sends a call no guard matches only at the step of a staged task.
    if call.guard == STAGED_PUBLISH {
        return match step.filter(|_| run.staged) {
            Some(_) => stage(db, call, &run, trace),
            None => Ok(Ok(format!("task {} is not staged", run.task))),
        };
    }
    if workflow.is_some_and(|flow| flow.guard.allow.contains(&call.guard)) {
        let why = format!("workflow {} allows {}", run.workflow, call.guard);
        let counted = trace.factory.guards().caps.contains_key(&call.guard)
            || step.is_some_and(|step| step_caps(step, call).is_some());
        if counted {
            return grant(db, call, &run, step, trace, why);
        }
        if run.staged && step.is_some() {
            return stage(db, call, &run, trace);
        }
        return Ok(Ok(why));
    }
    let why = match step {
        None => format!(
            "step `{}` is not irreversible, so no person approved a call like this",
            run.step
        ),
        Some(step) if !step.guard.allow.contains(&call.guard) => format!(
            "step `{}` does not name `{}` in its `guard.allow`",
            run.step, call.guard
        ),
        Some(step) if step.autonomous.is_some() => {
            if !NEED_APPROVAL.contains(&call.guard.as_str()) {
                let why = format!("step {} is autonomous", run.step);
                return grant(db, call, &run, Some(step), trace, why);
            }
            format!(
                "only a person's approval grants it, and step `{}` is autonomous",
                run.step
            )
        }
        Some(step) => {
            let head = run
                .worktree
                .as_deref()
                .zip(run.branch.as_deref())
                .and_then(|(worktree, branch)| runtime::head(Path::new(worktree), branch));
            let approved: Option<Option<String>> = db
                .query_row(
                    "SELECT commit_sha FROM approvals WHERE task = ?1 AND step = ?2
                     AND generation IS (SELECT generation FROM tasks WHERE id = ?1)
                     ORDER BY id DESC LIMIT 1",
                    params![run.task, run.step],
                    |row| row.get(0),
                )
                .optional()?;
            match approved {
                Some(commit) if head.is_some() && commit == head && !call.moves_head => {
                    let why = format!("step {} is approved", run.step);
                    return grant(db, call, &run, Some(step), trace, why);
                }
                Some(_) if call.moves_head => format!(
                    "the same call also moves the branch's commit, which step `{}`'s approval is bound to: run it in a call of its own",
                    run.step
                ),
                Some(None) => format!(
                    "step `{}`'s approval is void: a person wrote an answer since, or the branch had no commit then",
                    run.step
                ),
                Some(Some(commit)) => format!(
                    "step `{}` was approved at commit {commit}, but the task's branch is now at {}",
                    run.step,
                    head.as_deref().unwrap_or("-")
                ),
                None => format!("no person approved step `{}`", run.step),
            }
        }
    };
    let reason = denied(&why);
    let tx = db.transaction()?;
    trace::tool_denied(&tx, trace, run.task, run.id, call, &reason)?;
    tx.commit()?;
    Ok(Err(reason))
}

/// Lets through `call` unless it is past a write cap, and records it as `factory.tool.allowed`.
/// The caps are the irreversible `step`'s `max_per_run` and `max_per_day` when it names the guard,
/// and the guard's own in `[guard.caps]`. At the irreversible step of a staged task, the call is
/// recorded as `factory.tool.staged` instead, and denied.
fn grant(
    db: &mut Connection,
    call: &Call,
    run: &Run,
    step: Option<&Step>,
    trace: &Trace,
    why: String,
) -> rusqlite::Result<Result<String, String>> {
    let tx = db.transaction()?;
    let guard_cap = trace
        .factory
        .guards()
        .caps
        .remove(&call.guard)
        .unwrap_or_default();
    let mut caps = Vec::new();
    if let Some(capped) = step.and_then(|step| step_caps(step, call)) {
        // A step's caps count the calls of every guard it names, a guard's cap only its own.
        let named = &capped.guard.allow;
        caps.push((capped.max_per_run, named.clone(), Span::StepTask));
        caps.push((capped.max_per_day, named.clone(), Span::StepDay));
    }
    let own = vec![call.guard.clone()];
    caps.push((guard_cap.max_per_task, own.clone(), Span::Task));
    caps.push((guard_cap.max_per_day, own, Span::Day));
    let mut past = None;
    for (cap, guards, span) in caps {
        let Some(cap) = cap else { continue };
        let made = counted(&tx, run, &guards, &span)?;
        if usize::try_from(made).is_ok_and(|made| made < cap.get()) {
            continue;
        }
        let (step, guard) = (&run.step, &call.guard);
        past = Some(match span {
            Span::StepTask => format!(
                "step `{step}` made {made} guarded calls in this task, its `max_per_run` of {cap}"
            ),
            Span::StepDay => format!(
                "step `{step}` made {made} guarded calls today across its trigger's tasks, its `max_per_day` of {cap}"
            ),
            Span::Task => format!(
                "this task made {made} calls of guard `{guard}` across its steps, the guard's `max_per_task` of {cap} in `[guard.caps]`"
            ),
            Span::Day => format!(
                "its trigger's tasks made {made} calls of guard `{guard}` today, the guard's `max_per_day` of {cap} in `[guard.caps]`"
            ),
        });
        break;
    }
    let decision = match past {
        Some(why) => {
            let reason = format!(
                "Priory denied `{}`: it is irreversible (guard `{}`) and {why}. Do not try it another way. List what you held back in your result, and end the step with the result tool.",
                call.call, call.guard
            );
            trace::tool_denied(&tx, trace, run.task, run.id, call, &reason)?;
            Err(reason)
        }
        None if run.staged && step.is_some() => {
            trace::tool_staged(&tx, trace, run.task, run.id, call)?;
            Err(staged(call, run))
        }
        None => {
            trace::tool_allowed(&tx, trace, run.task, run.id, call)?;
            Ok(why)
        }
    };
    tx.commit()?;
    Ok(decision)
}

/// `step` when it names the guard of `call` in its own `guard.allow` and caps it.
fn step_caps<'a>(step: &'a Step, call: &Call) -> Option<&'a Step> {
    let capped = step.max_per_run.is_some() || step.max_per_day.is_some();
    (capped && step.guard.allow.contains(&call.guard)).then_some(step)
}

/// The calls of `guards` that `span` counts for `run`: those let through, and the staged ones of
/// `run`'s own task, so a staged trial meets a cap where a real run would.
fn counted(tx: &Transaction, run: &Run, guards: &[String], span: &Span) -> rusqlite::Result<i64> {
    let at_step = matches!(span, Span::StepTask | Span::StepDay);
    let day = matches!(span, Span::StepDay | Span::Day);
    let guards = serde_json::Value::from(guards).to_string();
    tx.query_row(
        "SELECT COUNT(*) FROM trace JOIN tasks
           ON tasks.id = CAST(json_extract(trace.event, '$.data.task') AS INTEGER)
         WHERE (trace.type = 'factory.tool.allowed'
                OR (trace.type = 'factory.tool.staged' AND tasks.id = ?1))
         AND json_extract(trace.event, '$.data.guard') IN (SELECT value FROM json_each(?2))
         AND (NOT ?3 OR (json_extract(trace.event, '$.data.workflow') = ?4
                         AND json_extract(trace.event, '$.data.step') = ?5))
         AND CASE WHEN ?6 THEN julianday(trace.time) >= julianday(?7)
                    AND tasks.trigger IS (SELECT trigger FROM tasks WHERE id = ?1)
             ELSE tasks.id = ?1 END",
        params![
            run.task,
            guards,
            at_step,
            run.workflow,
            run.step,
            day,
            midnight()
        ],
        |row| row.get(0),
    )
}

/// Records `call` as what the irreversible step of a staged task would do, and denies it.
fn stage(
    db: &mut Connection,
    call: &Call,
    run: &Run,
    trace: &Trace,
) -> rusqlite::Result<Result<String, String>> {
    let tx = db.transaction()?;
    trace::tool_staged(&tx, trace, run.task, run.id, call)?;
    tx.commit()?;
    Ok(Err(staged(call, run)))
}

fn staged(call: &Call, run: &Run) -> String {
    format!(
        "Priory recorded `{}` and did not run it: task {} is a staged trial, so step `{}` writes nothing, and a person reads the calls it would make. Do not try it another way. Carry on with the rest of the step, and list the call in your result.",
        call.call, run.task, run.step
    )
}

/// The calls a write cap counts.
enum Span {
    /// A step's `max_per_run`: the task's calls at the step, across every run and generation.
    StepTask,
    /// A step's `max_per_day`: the step's calls since local midnight, across its trigger's tasks.
    StepDay,
    /// A guard's `max_per_task`: the task's calls of the guard, at every step.
    Task,
    /// A guard's `max_per_day`: its trigger's calls of the guard since local midnight, in every
    /// workflow and step.
    Day,
}

/// The start of today on this machine's clock, as UTC for the trace's times.
fn midnight() -> String {
    let now = priory_runtime::clock::zoned();
    now.start_of_day()
        .map_or_else(|_| now.timestamp(), |day| day.timestamp())
        .to_string()
}

/// An unattended run never signs in: the denial tells it to go on and records the connector as a
/// to-do for a person, unless the run's agent opted in with `connectorSignIn`.
fn sign_in(
    db: &mut Connection,
    call: &Call,
    run: &Run,
    trace: &Trace,
) -> rusqlite::Result<Result<String, String>> {
    let opted_in = run
        .agent
        .as_deref()
        .and_then(|agent| trace.factory.agents.get(agent))
        .is_some_and(|agent| agent.value.connector_sign_in);
    if opted_in {
        return Ok(Ok(format!(
            "agent {} may sign in",
            run.agent.as_deref().unwrap_or("")
        )));
    }
    let connector = connector(&call.tool);
    let reason = format!(
        "Priory denied `{}`: an unattended run never signs in to `{connector}`, because signing in clears the token every later run needs. Carry on with your other sources, and name `{connector}` in your result as a connector a person must sign in to.",
        call.call
    );
    let tx = db.transaction()?;
    tx.execute(
        "INSERT OR IGNORE INTO todos (text, connector) VALUES (?1, ?2)",
        params![format!("Sign in to {connector}"), connector],
    )?;
    crate::consult::signed_in(&tx, run.task, connector)?;
    trace::tool_denied(&tx, trace, run.task, run.id, call, &reason)?;
    tx.commit()?;
    Ok(Err(reason))
}

/// The MCP server of a tool named `mcp__<server>__<tool>`.
pub(crate) fn connector(tool: &str) -> &str {
    let name = tool.strip_prefix("mcp__").unwrap_or(tool);
    name.rsplit_once("__").map_or(name, |(server, _)| server)
}
