//! The daemon's answer to the tool guard: whether a run may make an irreversible call.

use crate::trace::{self, Trace};
use priory_factory::factory::{Effect, Step};
use priory_factory::guard::{NEED_APPROVAL, PRIVATE, SIGN_IN, STAGED_PUBLISH, UNREADABLE};
use priory_runtime::runtime;
use rusqlite::{Connection, OptionalExtension, params};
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
/// autonomous; `NEED_APPROVAL` guards need the approval. An irreversible step's caps count every
/// call of a guard it names, also one its workflow allows; an uncapped step does not record that. A denial is the reason the agent
/// reads, and it is recorded on the task as `factory.tool.denied`. At the irreversible step of a
/// staged task, a call it would let through is denied and recorded as `factory.tool.staged`.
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
        // A capped step's caps still count a call of a guard it names itself.
        let guard_capped = trace.factory.guards().caps.contains_key(&call.guard);
        let capped = step.filter(|step| {
            step.guard.allow.contains(&call.guard)
                && (step.max_per_run.is_some() || step.max_per_day.is_some() || guard_capped)
        });
        return match capped {
            Some(step) => grant(db, call, &run, step, trace, why),
            None if run.staged && step.is_some() => stage(db, call, &run, trace),
            None => Ok(Ok(why)),
        };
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
                return grant(db, call, &run, step, trace, why);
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
                    return grant(db, call, &run, step, trace, why);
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

/// Lets through a call of a guard the irreversible `step` names, unless it is past the step's
/// `max_per_run` or `max_per_day`, or the guard's own in `[guard.caps]`, and records each call it
/// lets through as `factory.tool.allowed`. A staged task's call is recorded as
/// `factory.tool.staged` instead, and denied.
fn grant(
    db: &mut Connection,
    call: &Call,
    run: &Run,
    step: &Step,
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
    // The step's caps count every guard it names, a guard's cap only its own calls.
    let caps = [
        (step.max_per_run, Window::Run, None),
        (step.max_per_day, Window::Day, None),
        (
            guard_cap.max_per_run,
            Window::Run,
            Some(call.guard.as_str()),
        ),
        (
            guard_cap.max_per_day,
            Window::Day,
            Some(call.guard.as_str()),
        ),
    ];
    let mut past = None;
    for (cap, window, guard) in caps {
        let Some(cap) = cap else { continue };
        let made: i64 = match window {
            Window::Run => tx.query_row(
                "SELECT COUNT(*) FROM trace WHERE type = 'factory.tool.allowed'
                 AND json_extract(event, '$.data.task') = ?1 AND json_extract(event, '$.data.step') = ?2
                 AND (?3 IS NULL OR json_extract(event, '$.data.guard') = ?3)",
                params![run.task.to_string(), run.step, guard],
                |row| row.get(0),
            )?,
            Window::Day => tx.query_row(
                "SELECT COUNT(*) FROM trace JOIN tasks
                   ON tasks.id = CAST(json_extract(trace.event, '$.data.task') AS INTEGER)
                 WHERE trace.type = 'factory.tool.allowed' AND julianday(trace.time) >= julianday(?1)
                 AND json_extract(trace.event, '$.data.workflow') = ?2
                 AND json_extract(trace.event, '$.data.step') = ?3
                 AND tasks.trigger IS (SELECT trigger FROM tasks WHERE id = ?4)
                 AND (?5 IS NULL OR json_extract(trace.event, '$.data.guard') = ?5)",
                params![midnight(), run.workflow, run.step, run.task, guard],
                |row| row.get(0),
            )?,
        };
        if usize::try_from(made).is_ok_and(|made| made < cap.get()) {
            continue;
        }
        let step = &run.step;
        past = Some(match (window, guard) {
            (Window::Run, None) => format!(
                "step `{step}` made {made} guarded calls in this task, its `max_per_run` of {cap}"
            ),
            (Window::Day, None) => format!(
                "step `{step}` made {made} guarded calls today across its trigger's tasks, its `max_per_day` of {cap}"
            ),
            (Window::Run, Some(guard)) => format!(
                "step `{step}` made {made} calls of guard `{guard}` in this task, the guard's `[guard.caps]` `max_per_run` of {cap}"
            ),
            (Window::Day, Some(guard)) => format!(
                "step `{step}` made {made} calls of guard `{guard}` today across its trigger's tasks, the guard's `[guard.caps]` `max_per_day` of {cap}"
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
        None if run.staged => {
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

/// The span a write cap counts calls over.
enum Window {
    /// The task's calls at the step, across every run and generation of it.
    Run,
    /// The step's calls since local midnight, across its trigger's tasks of the workflow.
    Day,
}

/// The start of today on this machine's clock, as UTC for the trace's times.
fn midnight() -> String {
    let now = jiff::Zoned::now();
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
