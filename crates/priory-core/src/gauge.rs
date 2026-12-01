//! The context gauge (docs/daemon/sessions.md): a Claude Code run hears how full its context is
//! from its agent's `contextGauge` percent of the model's window, and the daemon compacts the
//! conversation at the next boundary with a focus that names what the task must keep.

use crate::trace::Trace;
use priory_factory::factory::Agent;
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use serde_json::json;
use std::path::Path;

/// The percent points between two warnings.
const STEP: u64 = 5;

/// The longest focus the daemon types after `/compact`, in characters.
const FOCUS_LIMIT: usize = 1000;

/// The hook's reading of its transcript: `{"gauge": {"session": ..., "context": N, "model": ...}}`.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Line {
    pub gauge: Reading,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Reading {
    pub session: String,
    pub context: u64,
    #[serde(default)]
    pub model: Option<String>,
}

/// What a run's hook reads its gauge from: `PRIORY_CONTEXT_GAUGE`, and `PRIORY_CONTEXT_WINDOW`
/// when the agent sets `contextWindow`. Nothing for an agent without a gauge.
pub(crate) fn env(agent: &Agent) -> Vec<String> {
    let Some(percent) = agent.gauge() else {
        return Vec::new();
    };
    std::iter::once(format!("PRIORY_CONTEXT_GAUGE={percent}"))
        .chain(
            agent
                .context_window
                .map(|window| format!("PRIORY_CONTEXT_WINDOW={window}")),
        )
        .collect()
}

/// The share of `window` that `context` takes, in whole percent.
pub fn percent(context: u64, window: u64) -> u64 {
    context.saturating_mul(100) / window.max(1)
}

/// The step a reading of `percent` reached past `threshold`, in 5 point steps; none below it.
fn step(percent: u64, threshold: u8) -> Option<u64> {
    let threshold = u64::from(threshold);
    (percent >= threshold).then(|| percent - (percent - threshold) % STEP)
}

/// The line the run's hook adds to its context when `reading` reaches a step past its agent's
/// gauge that no run of the session heard yet, recorded as `factory.context.warned`. Empty
/// otherwise.
pub(crate) fn warned(
    db: &mut Connection,
    reading: &Reading,
    trace: &Trace,
) -> rusqlite::Result<Result<String, String>> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let Some(run) = crate::tools::live_run(&tx, &reading.session)? else {
        return Ok(Ok(String::new()));
    };
    let agent = run
        .agent
        .as_ref()
        .and_then(|agent| trace.factory.agents.get(agent));
    let Some((threshold, window)) = agent.and_then(|agent| {
        Some((
            agent.value.gauge()?,
            agent.value.window(reading.model.as_deref())?,
        ))
    }) else {
        return Ok(Ok(String::new()));
    };
    let percent = percent(reading.context, window);
    let Some(step) = step(percent, threshold) else {
        return Ok(Ok(String::new()));
    };
    let heard: i64 = tx.query_row(
        "SELECT coalesce((SELECT warned FROM gauge_sessions WHERE session = ?1), 0)",
        [&reading.session],
        |row| row.get(0),
    )?;
    if step as i64 <= heard {
        return Ok(Ok(String::new()));
    }
    tx.execute(
        "INSERT INTO gauge_sessions (session, warned) VALUES (?1, ?2)
         ON CONFLICT (session) DO UPDATE SET warned = excluded.warned",
        params![reading.session, step as i64],
    )?;
    let fields = json!({ "percent": percent, "tokens": reading.context, "window": window });
    crate::trace::terminal(&tx, trace, "factory.context.warned", run.id, fields)?;
    tx.commit()?;
    Ok(Ok(format!(
        "Context at {percent}%. Finish the current step, then record what the next step needs in the journal or your handoff."
    )))
}

/// The context size, in tokens, from which `agent`'s gauge compacts a run of task `task`: its
/// `contextGauge` percent of the window of the task's model.
pub(crate) fn limit(tx: &Transaction, task: i64, agent: &Agent) -> rusqlite::Result<Option<u64>> {
    let Some(percent) = agent.gauge() else {
        return Ok(None);
    };
    let model: Option<String> =
        tx.query_row("SELECT model FROM tasks WHERE id = ?1", [task], |row| {
            row.get(0)
        })?;
    Ok(agent
        .window(model.as_deref())
        .map(|window| window * u64::from(percent) / 100))
}

/// Lets the session's runs hear the gauge again, once a reading is below it.
pub(crate) fn reset(tx: &Transaction, session: &str) -> rusqlite::Result<()> {
    tx.execute(
        "UPDATE gauge_sessions SET warned = 0 WHERE session = ?1",
        [session],
    )?;
    Ok(())
}

/// Whether the daemon must not compact `session` now: one of its compactions ended less than 10
/// minutes ago, or its agent is inside a tool call.
pub(crate) fn held(tx: &Transaction, session: &str) -> rusqlite::Result<bool> {
    let (recent, transcript): (bool, Option<String>) = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM gauge_sessions WHERE session = ?1
           AND julianday(compacted) > julianday('now', '-10 minutes')),
         (SELECT transcript FROM runs WHERE session = ?1 AND ended IS NULL)",
        [session],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let calling = transcript.is_some_and(|path| {
        priory_runtime::transcript::in_tool_call_at(Path::new(&path))
            .ok()
            .flatten()
            == Some(true)
    });
    Ok(recent || calling)
}

/// What the daemon's `/compact` asks Claude to keep of task `task`: its goal, branch, pull
/// request, open findings and journal trigger, and the transcript that keeps every detail.
pub(crate) fn focus(tx: &Transaction, task: i64, run: i64) -> rusqlite::Result<String> {
    let (goal, branch, trigger, transcript): (
        Option<String>,
        Option<String>,
        String,
        Option<String>,
    ) = tx.query_row(
        "SELECT coalesce(tasks.plan_goal, json_extract(tasks.progress, '$.goal'),
           (SELECT nullif(title, '') FROM task_text WHERE task = tasks.id), tasks.tldr),
         tasks.branch, tasks.trigger, (SELECT transcript FROM runs WHERE id = ?2)
         FROM tasks WHERE id = ?1",
        params![task, run],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
    )?;
    let findings: Vec<String> = tx
        .prepare("SELECT key FROM findings WHERE task = ?1 ORDER BY key LIMIT 10")?
        .query_map([task], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let pull_request = crate::tools::pull_request(tx, task)?;
    let mut parts = vec![format!("Keep what task {task} needs next.")];
    parts.extend(goal.map(|goal| format!("Goal: {goal}.")));
    parts.extend(branch.map(|branch| format!("Branch: {branch}.")));
    parts.extend(pull_request.map(|pull| format!("Pull request: {pull}.")));
    if !findings.is_empty() {
        parts.push(format!("Open findings: {}.", findings.join(", ")));
    }
    parts.push(format!("Journal trigger: {trigger}."));
    parts.extend(transcript.map(|path| {
        format!("The full transcript stays at {path}: read it back for any detail you need.")
    }));
    let focus = parts
        .join(" ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    Ok(match focus.char_indices().nth(FOCUS_LIMIT) {
        Some((cut, _)) => focus[..cut].to_owned(),
        None => focus,
    })
}

/// Records the compaction that ended in `run` once a turn after it reads `context`:
/// `factory.context.compacted` with the tokens before and after.
pub(crate) fn after(
    tx: &Transaction,
    trace: &Trace,
    run: i64,
    context: Option<u64>,
) -> rusqlite::Result<()> {
    let Some(after) = context else {
        return Ok(());
    };
    let ended: Option<(i64, i64)> = tx
        .query_row(
            "SELECT gauge.outbox, gauge.before FROM gauge_compactions AS gauge
             JOIN outbox ON outbox.id = gauge.outbox
             WHERE outbox.run = ?1 AND outbox.state = 'confirmed' AND NOT gauge.recorded",
            [run],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((outbox, before)) = ended else {
        return Ok(());
    };
    tx.execute(
        "UPDATE gauge_compactions SET recorded = 1 WHERE outbox = ?1",
        [outbox],
    )?;
    let fields = json!({ "before": before, "after": after });
    crate::trace::terminal(tx, trace, "factory.context.compacted", run, fields)
}

/// Ends each `/compact` typed into a live run that no hook ended within 5 minutes, as its end
/// would, so the prompts held behind it go out, and records it as timed out.
pub(crate) fn time_out(db: &mut Connection, trace: &Trace) -> rusqlite::Result<()> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let late: Vec<i64> = tx
        .prepare(
            "SELECT outbox.run FROM outbox JOIN runs ON runs.id = outbox.run
             WHERE outbox.compact = 1 AND outbox.state IN ('attempted', 'uncertain')
             AND runs.ended IS NULL
             AND julianday(outbox.attempted) < julianday('now', '-300 seconds')",
        )?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for run in late {
        crate::tools::compacted(&tx, trace, run, true)?;
    }
    tx.commit()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::trace::Trace;
    use priory_factory::factory::Factory;

    /// A factory whose implementer warns from 85% of a 10,000 token window.
    fn factory() -> Factory {
        let dir = std::env::temp_dir().join(format!("priory-gauge-{}", std::process::id()));
        let file = dir.join("agents/implementer/agent.md");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(
            file,
            "+++\ndescription = \"Implements.\"\nharness = \"claude-code\"\ncontextWindow = 10000\n+++\nWork.\n",
        )
        .unwrap();
        std::fs::write(dir.join("factory.toml"), "name = \"demo\"\n").unwrap();
        priory_factory::factory::load(&dir).0
    }

    fn trace(factory: &Factory) -> Trace<'_> {
        Trace {
            factory,
            revision: None,
            machine: None,
            runner: None,
            usage: |_, _| None,
        }
    }

    /// A state whose task 1 has the live run 1 of the implementer, in session `s`.
    fn running() -> Connection {
        let db = crate::state::memory();
        db.execute_batch(
            "INSERT INTO tasks
               (key, workflow, step, state, band, lane, lane_derived, trigger, source, entered, branch)
             VALUES ('cli:a', 'build', 'implement', 'running', 'now', 'cli', 0, 'cli', 'a',
               strftime('%Y-%m-%dT%H:%M:%fZ', 'now'), 'priory/1');
             INSERT INTO runs (task, step, agent, tmux, session, transcript)
             VALUES (1, 'implement', 'implementer', 'priory-1', 's', '/t/s.jsonl');",
        )
        .unwrap();
        db
    }

    fn read(db: &mut Connection, trace: &Trace, context: u64) -> String {
        let reading = Reading {
            session: "s".into(),
            context,
            model: None,
        };
        warned(db, &reading, trace).unwrap().unwrap()
    }

    #[test]
    fn the_gauge_is_silent_below_its_percent_then_warns_once_per_five_points() {
        let factory = factory();
        let trace = trace(&factory);
        let mut db = running();

        assert_eq!(read(&mut db, &trace, 8400), "");
        assert_eq!(
            read(&mut db, &trace, 8500),
            "Context at 85%. Finish the current step, then record what the next step needs in the journal or your handoff."
        );
        assert_eq!(read(&mut db, &trace, 8700), "");
        assert!(read(&mut db, &trace, 9000).starts_with("Context at 90%."));
        let warnings: i64 = db
            .query_row(
                "SELECT count(*) FROM trace WHERE type = 'factory.context.warned'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(warnings, 2);
    }

    #[test]
    fn the_focus_names_the_goal_branch_pull_request_findings_trigger_and_transcript() {
        let mut db = running();
        db.execute_batch(
            "UPDATE tasks SET plan_goal = 'Ship   the gauge';
             INSERT INTO actions (task, step, action, status, pull_request)
             VALUES (1, 'open-pr', 'open-pr', 'opened', 'github:o/r#7');
             INSERT INTO findings (task, key, title, generation, streak, run)
             VALUES (1, 'f1', 'A bug', 1, 1, 1);",
        )
        .unwrap();
        let tx = db.transaction().unwrap();

        let focus = focus(&tx, 1, 1).unwrap();

        assert_eq!(
            focus,
            "Keep what task 1 needs next. Goal: Ship the gauge. Branch: priory/1. Pull request: github:o/r#7. Open findings: f1. Journal trigger: cli. The full transcript stays at /t/s.jsonl: read it back for any detail you need."
        );
    }

    #[test]
    fn a_compaction_with_no_end_after_five_minutes_delivers_the_held_say() {
        let factory = factory();
        let trace = trace(&factory);
        let mut db = running();
        db.execute_batch(
            "UPDATE tasks SET ending = 'End the step.';
             INSERT INTO outbox (task, run, text, compact, state, attempted)
             VALUES (1, 1, '/compact Keep it.', 1, 'attempted',
               strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-6 minutes'));
             INSERT INTO gauge_compactions (outbox, before, first) VALUES (1, 9000, 1);
             INSERT INTO outbox (task, text) VALUES (1, 'A person says: read the review');
             UPDATE runs SET idle = 0;",
        )
        .unwrap();

        time_out(&mut db, &trace).unwrap();

        let queued: Vec<String> = db
            .prepare("SELECT text FROM outbox WHERE state = 'queued' ORDER BY id")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(queued.len(), 1, "{queued:?}");
        assert!(queued[0].starts_with("Priory compacted this conversation"));
        assert!(queued[0].contains("A person says: read the review"));
        let (idle, state): (bool, String) = db
            .query_row(
                "SELECT runs.idle, outbox.state FROM runs JOIN outbox ON outbox.run = runs.id",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert!(idle);
        assert_eq!(state, "confirmed");
        let timed_out: String = db
            .query_row(
                "SELECT event FROM trace WHERE type = 'factory.context.compacted'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert!(timed_out.contains(r#""timed_out":true"#), "{timed_out}");
        assert!(timed_out.contains(r#""before":9000"#), "{timed_out}");
    }

    #[test]
    fn a_compaction_that_ended_holds_the_next_one_for_ten_minutes() {
        let mut db = running();
        db.execute_batch(
            "INSERT INTO gauge_sessions (session, compacted)
             VALUES ('s', strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-9 minutes'))",
        )
        .unwrap();
        let tx = db.transaction().unwrap();
        assert!(held(&tx, "s").unwrap());
        tx.execute(
            "UPDATE gauge_sessions SET compacted = strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-11 minutes')",
            [],
        )
        .unwrap();
        assert!(!held(&tx, "s").unwrap());
    }
}
