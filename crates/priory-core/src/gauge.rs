//! The context gauge (docs/daemon/sessions.md): a Claude Code run hears how full its context is
//! from its agent's `contextGauge` percent of the model's window, and the daemon compacts the
//! conversation at the next boundary with a focus that names what the task must keep.

use crate::trace::{Context, Trace};
use priory_factory::factory::Agent;
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use serde_json::json;
use std::path::Path;

/// The percent points between two warnings.
const STEP: u64 = 5;

/// The longest goal the focus after `/compact` names, in characters.
const GOAL_LIMIT: usize = 300;

/// The longest branch, pull request or journal trigger the focus names, in characters.
const FIELD_LIMIT: usize = 120;

/// The longest finding key the focus names, of at most 10, in characters.
const KEY_LIMIT: usize = 40;

/// The longest transcript path the focus names, in characters.
const PATH_LIMIT: usize = 300;

/// The hook's reading of its transcript: `{"gauge": {"session": ..., "context": N, "model": ...}}`.
/// The hook sends it again with `"heard": true` once it shows the warning, and the daemon records
/// the warning only then, so a late answer loses nothing.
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
    #[serde(default)]
    pub heard: bool,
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
/// gauge that no run of the session heard yet. A heard reading records it as
/// `factory.context.warned`. Empty otherwise.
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
    let text = format!(
        "Context at {percent}%. Finish the current step, then record what the next step needs in the journal or your handoff."
    );
    if !reading.heard {
        return Ok(Ok(text));
    }
    tx.execute(
        "INSERT INTO gauge_sessions (session, warned) VALUES (?1, ?2)
         ON CONFLICT (session) DO UPDATE SET warned = excluded.warned",
        params![reading.session, step as i64],
    )?;
    let fields = json!({ "percent": percent, "tokens": reading.context, "window": window });
    crate::trace::terminal(&tx, trace, "factory.context.warned", run.id, fields)?;
    tx.commit()?;
    Ok(Ok(text))
}

/// The context size, in tokens, from which `agent`'s gauge compacts a run whose transcript names
/// `model`: its `contextGauge` percent of that model's window.
pub(crate) fn limit(agent: &Agent, model: Option<&str>) -> Option<u64> {
    let percent = agent.gauge()?;
    Some(agent.window(model)? * u64::from(percent) / 100)
}

/// Keeps the reading of a `Stop` whose result a gate holds, for the verdict to compact with.
pub(crate) fn keep(tx: &Transaction, session: &str, context: &Context) -> rusqlite::Result<()> {
    tx.execute(
        "INSERT INTO gauge_sessions (session, context, model) VALUES (?1, ?2, ?3)
         ON CONFLICT (session) DO UPDATE SET context = excluded.context, model = excluded.model",
        params![session, context.0.map(|tokens| tokens as i64), context.1],
    )?;
    Ok(())
}

/// The reading `keep` kept for `session`.
pub(crate) fn kept(tx: &Transaction, session: &str) -> rusqlite::Result<Context> {
    Ok(tx
        .query_row(
            "SELECT context, model FROM gauge_sessions WHERE session = ?1",
            [session],
            |row| {
                Ok((
                    row.get::<_, Option<i64>>(0)?.map(|tokens| tokens as u64),
                    row.get(1)?,
                ))
            },
        )
        .optional()?
        .unwrap_or((None, None)))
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
    // Each field has its own budget, so a long goal never cuts the references after it.
    let mut parts = vec![format!("Keep what task {task} needs next.")];
    parts.extend(goal.map(|goal| format!("Goal: {}.", clip(&goal, GOAL_LIMIT))));
    parts.extend(branch.map(|branch| format!("Branch: {}.", clip(&branch, FIELD_LIMIT))));
    parts.extend(pull_request.map(|pull| format!("Pull request: {}.", clip(&pull, FIELD_LIMIT))));
    if !findings.is_empty() {
        let keys: Vec<String> = findings.iter().map(|key| clip(key, KEY_LIMIT)).collect();
        parts.push(format!("Open findings: {}.", keys.join(", ")));
    }
    parts.push(format!("Journal trigger: {}.", clip(&trigger, FIELD_LIMIT)));
    parts.extend(transcript.map(|path| {
        format!(
            "The full transcript stays at {}: read it back for any detail you need.",
            clip(&path, PATH_LIMIT)
        )
    }));
    Ok(parts.join(" "))
}

/// `text` on one line, cut to `limit` characters.
fn clip(text: &str, limit: usize) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match text.char_indices().nth(limit) {
        Some((cut, _)) => text[..cut].to_owned(),
        None => text,
    }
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

/// The live runs whose gauge `/compact` no hook ended within 5 minutes.
pub(crate) const LATE_COMPACTS: &str =
    "SELECT outbox.run FROM outbox JOIN runs ON runs.id = outbox.run
             JOIN gauge_compactions AS gauge ON gauge.outbox = outbox.id
             WHERE outbox.compact = 1 AND outbox.state IN ('attempted', 'uncertain')
             AND runs.ended IS NULL
             AND julianday(outbox.attempted) < julianday('now', '-300 seconds')";

/// Ends each gauge `/compact` typed into a live run that no hook ended within 5 minutes, as its end
/// would, so the prompts held behind it go out, and records it as timed out.
pub(crate) fn time_out(db: &mut Connection, trace: &Trace) -> rusqlite::Result<()> {
    crate::state::read_first(db, |tx| {
        let late: Vec<i64> = tx
            .prepare(LATE_COMPACTS)?
            .query_map([], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        for run in late {
            crate::tools::compacted(tx, trace, run, true)?;
        }
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::trace::Trace;
    use priory_factory::factory::Factory;

    /// A factory whose implementer warns from 85% of a 10,000 token window, and whose `build`
    /// workflow carries a passed `implement` into `polish` on the same agent. In a folder of its
    /// own, since tests run in parallel.
    fn factory() -> Factory {
        let dir = std::env::temp_dir().join(format!("priory-gauge-{}", uuid::Uuid::new_v4()));
        let file = dir.join("agents/implementer/agent.md");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(
            file,
            "+++\ndescription = \"Implements.\"\nharness = \"claude-code\"\ncontextWindow = 10000\n+++\nWork.\n",
        )
        .unwrap();
        std::fs::write(dir.join("factory.toml"), "name = \"demo\"\n").unwrap();
        std::fs::create_dir_all(dir.join("workflows")).unwrap();
        std::fs::write(
            dir.join("workflows/build.toml"),
            "start = \"implement\"\n\n[[steps]]\nid = \"implement\"\ndecides = \"model\"\nagent = \"implementer\"\nprompt = \"Do it.\"\neffect = \"reversible\"\nnext = { passed = \"polish\", failed = \"stop\" }\n\n[[steps]]\nid = \"polish\"\ndecides = \"model\"\nagent = \"implementer\"\nprompt = \"Polish it.\"\neffect = \"reversible\"\nnext = { passed = \"done\", failed = \"stop\" }\n",
        )
        .unwrap();
        let factory = priory_factory::factory::load(&dir).0;
        std::fs::remove_dir_all(&dir).unwrap();
        factory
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

    /// The hook's reading of `context`, then its `heard` line once the reading warned, as the hook sends them.
    fn read(db: &mut Connection, trace: &Trace, context: u64) -> String {
        let mut reading = Reading {
            session: "s".into(),
            context,
            model: None,
            heard: false,
        };
        let text = warned(db, &reading, trace).unwrap().unwrap();
        if !text.is_empty() {
            reading.heard = true;
            warned(db, &reading, trace).unwrap().unwrap();
        }
        text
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
    fn a_warning_the_hook_never_heard_warns_again_on_the_next_reading() {
        let factory = factory();
        let trace = trace(&factory);
        let mut db = running();
        let late = Reading {
            session: "s".into(),
            context: 8600,
            model: None,
            heard: false,
        };

        assert!(
            warned(&mut db, &late, &trace)
                .unwrap()
                .unwrap()
                .starts_with("Context at 86%.")
        );

        assert!(read(&mut db, &trace, 8600).starts_with("Context at 86%."));
        assert_eq!(read(&mut db, &trace, 8600), "");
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
    fn a_long_goal_is_cut_and_never_drops_the_references_after_it() {
        let mut db = running();
        db.execute("UPDATE tasks SET plan_goal = ?1", [&"g".repeat(5000)])
            .unwrap();
        let tx = db.transaction().unwrap();

        let focus = focus(&tx, 1, 1).unwrap();

        assert!(
            focus.contains(&format!("Goal: {}.", "g".repeat(GOAL_LIMIT))),
            "{focus}"
        );
        assert!(!focus.contains(&"g".repeat(GOAL_LIMIT + 1)), "{focus}");
        assert!(focus.ends_with("Branch: priory/1. Journal trigger: cli. The full transcript stays at /t/s.jsonl: read it back for any detail you need."), "{focus}");
    }

    /// A state whose run 1 had a `/compact` typed 6 minutes ago, as a gauge compaction when
    /// `gauged`, with a say queued behind it.
    fn timed_out(gauged: bool) -> Connection {
        let db = running();
        db.execute_batch(
            "UPDATE tasks SET ending = 'End the step.';
             INSERT INTO outbox (task, run, text, compact, state, attempted)
             VALUES (1, 1, '/compact Keep it.', 1, 'attempted',
               strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-6 minutes'));
             INSERT INTO outbox (task, text) VALUES (1, 'A person says: read the review');
             UPDATE runs SET idle = 0, turn = strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-6 minutes');",
        )
        .unwrap();
        if gauged {
            db.execute(
                "INSERT INTO gauge_compactions (outbox, before) VALUES (1, 9000)",
                [],
            )
            .unwrap();
        }
        db
    }

    #[test]
    fn a_time_out_leaves_a_turn_started_after_the_compact_busy_and_queues_what_waits() {
        let factory = factory();
        let trace = trace(&factory);
        let mut db = timed_out(true);
        // A person interrupted the compaction and started a turn of their own in the same second
        // the `/compact` was typed: the turn's hook marks it, whatever the clock says.
        db.execute(
            "UPDATE runs SET turn = (SELECT attempted FROM outbox WHERE id = 1)",
            [],
        )
        .unwrap();
        let signal = crate::state::Signal {
            event: "UserPromptSubmit".into(),
            session: "s".into(),
            prompt: Some("stop that".into()),
            message: None,
            transcript: None,
            thread: None,
            source: None,
            error: None,
        };
        crate::state::signal(&mut db, &signal, None, &trace, &|_| false).unwrap();
        db.execute(
            "UPDATE runs SET turn = (SELECT attempted FROM outbox WHERE id = 1)",
            [],
        )
        .unwrap();

        time_out(&mut db, &trace).unwrap();

        let (idle, turn): (bool, Option<String>) = db
            .query_row("SELECT idle, turn FROM runs WHERE id = 1", [], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .unwrap();
        assert!(!idle);
        assert!(turn.is_some());
        let queued: String = db
            .query_row(
                "SELECT group_concat(text, '|') FROM outbox WHERE state = 'queued'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert!(
            queued.contains("A person says: read the review"),
            "{queued}"
        );
    }

    #[test]
    fn a_codex_compact_is_never_timed_out() {
        let factory = factory();
        let trace = trace(&factory);
        let mut db = timed_out(false);

        time_out(&mut db, &trace).unwrap();

        let state: String = db
            .query_row("SELECT state FROM outbox WHERE id = 1", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(state, "attempted");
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
             INSERT INTO gauge_compactions (outbox, before) VALUES (1, 9000);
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

    /// A trace whose every transcript reads at 9,000 tokens, over the implementer's 8,500.
    fn full(factory: &Factory) -> Trace<'_> {
        Trace {
            usage: |_, _| {
                Some(priory_runtime::transcript::Usage {
                    messages: 1,
                    input: 0,
                    output: 0,
                    cache_read: 0,
                    cache_write: 0,
                    cache_write_1h: 0,
                    model: None,
                    context: Some(9000),
                    end: 10,
                })
            },
            ..trace(factory)
        }
    }

    fn hook(db: &mut Connection, trace: &Trace, event: &str, source: Option<&str>) {
        let signal = crate::state::Signal {
            event: event.into(),
            session: "s".into(),
            prompt: None,
            message: None,
            transcript: Some("/t/s.jsonl".into()),
            thread: None,
            source: source.map(Into::into),
            error: None,
        };
        crate::state::signal(db, &signal, None, trace, &|_| false).unwrap();
    }

    /// Types the next prompt the outbox picks, as the daemon would, and returns its text.
    fn type_next(db: &mut Connection) -> String {
        db.execute(
            "UPDATE runs SET session_started = strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-5 seconds')
             WHERE session_started IS NOT NULL",
            [],
        )
        .unwrap();
        let typed = crate::state::next_attempt(db, &[]).unwrap().unwrap();
        assert!(crate::state::attempt(db, &typed).unwrap().is_some());
        db.execute(
            "UPDATE outbox SET state = 'confirmed' WHERE id = ?1",
            [typed.outbox],
        )
        .unwrap();
        typed.text
    }

    #[test]
    fn a_resumed_sessions_compaction_goes_before_a_say_sent_during_its_first_turn() {
        let factory = factory();
        let trace = full(&factory);
        let mut db = running();
        db.execute_batch(
            "UPDATE runs SET idle = 0; INSERT INTO outbox (task, text) VALUES (1, 'Do it.');",
        )
        .unwrap();
        hook(&mut db, &trace, "SessionStart", Some("resume"));
        assert_eq!(
            type_next(&mut db),
            "Do it.",
            "a first prompt is never the /compact"
        );
        let tx = db.transaction().unwrap();
        crate::tools::wake(&tx, 1, "A person says: also add b.txt").unwrap();
        tx.commit().unwrap();

        hook(&mut db, &trace, "Stop", None);

        assert!(type_next(&mut db).starts_with("/compact "));
    }

    #[test]
    fn a_gate_that_lets_a_result_through_to_the_next_step_compacts_before_its_prompt() {
        let factory = factory();
        let trace = full(&factory);
        let mut db = running();
        db.execute_batch(
            "UPDATE runs SET idle = 0;
             INSERT INTO outbox (task, run, text, state) VALUES (1, 1, 'Do it.', 'confirmed');
             INSERT INTO gates (run, task, step, outcome, arguments, result, scorers)
             VALUES (1, 1, 'implement', 'passed', '{}', '{}', '[]');",
        )
        .unwrap();
        hook(&mut db, &trace, "Stop", None);
        let tx = db.transaction().unwrap();
        let passed = json!({ "outcome": "passed", "summary": "Done." });

        let released = crate::tools::release(&tx, 1, &passed, true, &trace, &|_, _| None);

        assert_eq!(released.unwrap(), Ok(None));
        tx.execute("UPDATE gates SET state = 'passed'", []).unwrap();
        tx.commit().unwrap();
        let step: String = db
            .query_row("SELECT step FROM tasks WHERE id = 1", [], |row| row.get(0))
            .unwrap();
        assert_eq!(step, "polish");
        let typed = type_next(&mut db);
        assert!(typed.starts_with("/compact "), "{typed}");
    }
}
