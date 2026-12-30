use super::*;

/// The gates that hold the result of task `?1` after its run ended: its prompt waits for their verdict.
pub(crate) const HELD: &str = "SELECT gates.ask FROM gates JOIN runs ON runs.id = gates.run
  WHERE gates.task = ?1 AND gates.state = 'grading' AND runs.ended IS NOT NULL";

/// Wakes the asleep `task`, unless a gate holds its result on a person's answer: the prompt then
/// waits for the verdict, as it does while a gate grades.
pub(crate) fn set_ready(tx: &Transaction, task: i64) -> rusqlite::Result<()> {
    let woke = tx.execute(
        &format!(
            "UPDATE tasks SET state = 'ready', reason = NULL WHERE id = ?1 AND state = 'asleep'
             AND NOT EXISTS ({HELD})"
        ),
        [task],
    )?;
    if woke == 0 {
        return Ok(());
    }
    raise(tx, task)
}

/// Raises `task`, which a wake just took from asleep to ready, to its workflow's `wake_band` when
/// that band is higher than its own, after the tasks a person ordered there. Every wake calls it:
/// a fired wait, a say, an answer and a dismissal.
pub(super) fn raise(tx: &Transaction, task: i64) -> rusqlite::Result<()> {
    let raised = tx.execute(
        "INSERT INTO woken (task, band)
         SELECT tasks.id, tasks.band FROM tasks
         JOIN wake_bands ON wake_bands.workflow = tasks.workflow
         JOIN bands AS raised ON raised.name = wake_bands.band
         WHERE tasks.id = ?1 AND NOT EXISTS (SELECT 1 FROM woken WHERE task = ?1)
         AND raised.rank < coalesce((SELECT rank FROM bands WHERE name = tasks.band),
           (SELECT count(*) FROM bands))",
        [task],
    )?;
    if raised == 1 {
        tx.execute(
            "UPDATE tasks SET position = NULL,
               band = (SELECT band FROM wake_bands WHERE workflow = tasks.workflow) WHERE id = ?1",
            [task],
        )?;
    }
    Ok(())
}

/// After a run's turn ends: moves its task by its result, or puts it to sleep on its open ask or wait.
/// Returns the tmux session to kill once the hook has its reply.
pub(crate) fn stop(
    tx: &Transaction,
    session: &str,
    trace: &Trace,
) -> rusqlite::Result<Option<String>> {
    let Some(run) = run(tx, session)? else {
        return Ok(None);
    };
    if let Some(kill) = over_spent(tx, &run, trace)? {
        return Ok(kill);
    }
    // A run `priory attach` woke stays live for the person; `unwatched` sleeps it once they leave.
    if run.debate.is_none() && kept_for_attach(tx, run.id, run.task)? {
        return Ok(None);
    }
    if says_first(tx, &run, trace)? {
        return Ok(None);
    }
    if let Some(kill) = heard_out(tx, &run, trace)? {
        return Ok(kill);
    }
    let settled = match run.debate {
        Some(debate) => crate::debate::settle(tx, &run, debate, trace)?,
        None => settle(tx, &run, trace)?,
    };
    if let Some(kill) = settled {
        return Ok(kill);
    }
    nudge(tx, run.id, run.task)?;
    Ok(None)
}

/// Whether a person's `say` that beat this `Stop` must be typed before the run's result moves the
/// task: the result's next step is not a model step, whose first prompt would carry it, and the
/// run's harness takes another turn. The run stays live for it, and its next `Stop` settles the
/// result. Results are immutable, so the follow-up turn keeps it: the journal, progress, message
/// and report tools work, and a tool that would end the step another way is refused.
pub(super) fn says_first(tx: &Transaction, run: &Run, trace: &Trace) -> rusqlite::Result<bool> {
    let outcome: Option<String> = tx
        .query_row(
            "SELECT outcome FROM results WHERE run = ?1",
            [run.id],
            |row| row.get(0),
        )
        .optional()?;
    // A cloud run takes no other turn, so its result settles at once.
    if run.debate.is_some() || crate::cloud::is_cloud_run(tx, run.id)? {
        return Ok(false);
    }
    let Some(outcome) = outcome else {
        return Ok(false);
    };
    let workflows = &trace.factory.workflows;
    let carries = step(workflows, &run.workflow, &run.step)
        .and_then(|at| at.next.get(&outcome))
        .and_then(|target| step(workflows, &run.workflow, target))
        .is_some_and(|next| next.decides == Decider::Model);
    Ok(!carries && said(tx, run.task)?)
}

/// Whether the run sent its result.
pub(super) fn sent(tx: &Transaction, run: i64) -> rusqlite::Result<bool> {
    tx.query_row(
        "SELECT count(*) > 0 FROM results WHERE run = ?1",
        [run],
        |row| row.get(0),
    )
}

/// Fails the run's task when its step went over its budget, before its result moves it. Returns
/// the tmux session to kill when it did.
pub(super) fn over_spent(
    tx: &Transaction,
    run: &Run,
    trace: &Trace,
) -> rusqlite::Result<Option<Option<String>>> {
    // Priced before the result moves the task, since a move resets the step's tokens.
    let Some((over, reason)) = over_budget(tx, run, trace)? else {
        return Ok(None);
    };
    // The money of a turn that sent its result is spent: the result stands, and its step's
    // trace record carries the overrun.
    if over && sent(tx, run.id)? {
        return Ok(None);
    }
    end(tx, run.id, "budget")?;
    set(tx, run.task, "failed", None, Some(&reason))?;
    Ok(Some(Some(run.tmux.clone())))
}

/// After a turn that ended while a gate grades its run's held result: checks the step's budget as
/// for a sent result, then leaves the run idle for the gate's verdict. Returns the tmux session to
/// kill when a cost that cannot be read fails the task.
pub(crate) fn held_stop(
    tx: &Transaction,
    session: &str,
    trace: &Trace,
) -> rusqlite::Result<Option<String>> {
    let Some(run) = run(tx, session)? else {
        return Ok(None);
    };
    // A held result was sent, so an overrun stands, as for a stored one.
    if let Some((false, reason)) = over_budget(tx, &run, trace)? {
        end(tx, run.id, "budget")?;
        set(tx, run.task, "failed", None, Some(&reason))?;
        return Ok(Some(run.tmux.clone()));
    }
    crate::gates::stopped(tx, run.id)?;
    Ok(None)
}

/// What the task has spent at its current step, priced with `prices.toml`, against the step's
/// `budget`: `None` under it or without one, else whether it is over, or its cost unknown, and why.
fn over_budget(
    tx: &Transaction,
    run: &Run,
    trace: &Trace,
) -> rusqlite::Result<Option<(bool, String)>> {
    let factory = trace.factory;
    let Some(budget) = step(&factory.workflows, &run.workflow, &run.step).and_then(Step::budget)
    else {
        return Ok(None);
    };
    let (tokens, model): (Option<String>, Option<String>) = tx.query_row(
        "SELECT tokens, model FROM tasks WHERE id = ?1",
        [run.task],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let tokens = tokens.and_then(|tokens| serde_json::from_str::<Value>(&tokens).ok());
    Ok(judged(factory, run, budget, tokens, model))
}

/// `tokens` of `model`, a step's count, priced against the step's `budget`: `None` under it, else
/// whether it is over, or its cost unknown, and why.
fn judged(
    factory: &Factory,
    run: &Run,
    budget: f64,
    tokens: Option<Value>,
    model: Option<String>,
) -> Option<(bool, String)> {
    let unknown = |why: String| {
        Some((
            false,
            format!(
                "step {} has a budget, and run {}'s cost is unknown: {why}",
                run.step, run.id
            ),
        ))
    };
    let Some(tokens) = tokens else {
        return unknown("its transcript gave no tokens".to_owned());
    };
    let Some(model) = model else {
        return unknown("its transcript named no model".to_owned());
    };
    let Some(price) = factory.prices.get(&model) else {
        return unknown(format!("price missing for {model}"));
    };
    let spent = trace::priced(&tokens, price);
    if spent <= budget {
        return None;
    }
    Some((
        true,
        format!(
            "step {} spent {}, over its budget of ${budget:.2}",
            run.step,
            dollars(spent, budget)
        ),
    ))
}

/// How often the daemon reads a turning run's transcript for its step's budget.
pub(crate) const BUDGET_EVERY: std::time::Duration = std::time::Duration::from_secs(60);

/// When the daemon last read each turning run's transcript for its budget, and its size then.
#[derive(Default)]
pub(crate) struct Peeked(std::collections::HashMap<i64, (std::time::Instant, u64)>);

impl Peeked {
    /// Whether to read the transcript of `run`, `size` bytes long with `read` of them counted: once
    /// it grew past the count, at once the first time, then at most once per `BUDGET_EVERY`.
    fn due(&mut self, run: i64, size: u64, read: u64, now: std::time::Instant) -> bool {
        if size <= read {
            return false;
        }
        match self.0.get(&run) {
            Some(&(_, seen)) if seen == size => false,
            Some(&(at, _)) if now.duration_since(at) < BUDGET_EVERY => false,
            _ => {
                self.0.insert(run, (now, size));
                true
            }
        }
    }
}

/// A run mid-turn, with its transcript, the bytes of it counted, its task's step count and model,
/// and whether a person holds its keyboard.
type Turning = (Run, String, i64, Option<String>, Option<String>, bool);

/// Ends each run mid-turn whose step has a budget once its step's tokens, with those its
/// transcript gained since its last count, pass the budget or cannot be priced, and fails its task
/// as a turn end would. The read counts nothing: a later read may end inside the message this one
/// ends in, so the turn end still counts the turn. A run that sent or holds its result, that
/// `preempt::guarded` protects, or that a person may be watching in tmux, is left to its turn end,
/// where the overrun stands. Returns the tmux sessions to kill.
pub(crate) fn over_budget_in_turn(
    db: &mut Connection,
    trace: &Trace,
    peeked: &mut Peeked,
    watched: &dyn Fn(&str) -> bool,
) -> rusqlite::Result<Vec<String>> {
    let factory = trace.factory;
    let turning: Vec<Turning> = db
        .prepare(&format!(
            "SELECT runs.id, runs.task, runs.step, runs.agent, tasks.workflow, runs.tmux,
             runs.session, runs.debate, runs.transcript, runs.read, tasks.tokens, tasks.model,
             {}
             FROM runs JOIN tasks ON tasks.id = runs.task
             WHERE runs.ended IS NULL AND runs.ready AND runs.idle = 0
             AND runs.transcript IS NOT NULL
             AND NOT EXISTS (SELECT 1 FROM results WHERE results.run = runs.id)
             AND NOT EXISTS (SELECT 1 FROM gates WHERE gates.run = runs.id AND gates.state = 'grading')
             ORDER BY runs.id",
            crate::preempt::KEYBOARD_HELD
        ))?
        .query_map([], |row| {
            Ok((
                Run {
                    id: row.get(0)?,
                    task: row.get(1)?,
                    step: row.get(2)?,
                    agent: row.get(3)?,
                    workflow: row.get(4)?,
                    tmux: row.get(5)?,
                    session: row.get(6)?,
                    debate: row.get(7)?,
                },
                row.get(8)?,
                row.get(9)?,
                row.get(10)?,
                row.get(11)?,
                row.get(12)?,
            ))
        })?
        .collect::<rusqlite::Result<_>>()?;
    peeked
        .0
        .retain(|id, _| turning.iter().any(|(run, ..)| run.id == *id));
    let now = priory_runtime::clock::instant();
    let mut killed = Vec::new();
    for (run, transcript, read, tokens, model, keyboard_held) in turning {
        let Some(budget) =
            step(&factory.workflows, &run.workflow, &run.step).and_then(Step::budget)
        else {
            continue;
        };
        let path = Path::new(&transcript);
        let size = std::fs::metadata(path).map_or(0, |file| file.len());
        if !peeked.due(run.id, size, read as u64, now) {
            continue;
        }
        // An unreadable transcript, or one with no whole message yet, waits for the turn end.
        let Some(usage) = (trace.usage)(path, read as u64).filter(|usage| usage.messages > 0)
        else {
            continue;
        };
        let counted = tokens
            .and_then(|tokens| serde_json::from_str::<Value>(&tokens).ok())
            .unwrap_or_else(|| json!({}));
        let count = |field: &str| counted[field].as_u64().unwrap_or(0);
        let tokens = json!({
            "input": count("input") + usage.input,
            "output": count("output") + usage.output,
            "cache_read": count("cache_read") + usage.cache_read,
            "cache_write": count("cache_write") + usage.cache_write,
            "cache_write_1h": count("cache_write_1h") + usage.cache_write_1h,
        });
        let model = usage.model.or(model);
        let price = model.as_ref().and_then(|model| factory.prices.get(model));
        if let Some(price) = price {
            let spent = trace::priced(&tokens, price);
            if (budget * crate::notice::SHARE..=budget).contains(&spent)
                && crate::notice::first(db, run.id)?
            {
                crate::notice::leave(&run.session, &crate::notice::text(spent, budget));
            }
        }
        let Some((_, reason)) = judged(factory, &run, budget, Some(tokens), model) else {
            continue;
        };
        let agent = run.agent.as_deref().unwrap_or_default();
        let guarded = crate::preempt::guarded(
            factory,
            run.task,
            &run.workflow,
            &run.step,
            agent,
            keyboard_held,
        );
        // Read last, since it runs tmux.
        if guarded.is_some() || watched(&run.tmux) {
            continue;
        }
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        trace::account(&tx, trace, run.id, None)?;
        end(&tx, run.id, "budget")?;
        set(&tx, run.task, "failed", None, Some(&reason))?;
        tx.commit()?;
        killed.push(run.tmux);
    }
    Ok(killed)
}

/// `spent` in dollars, to cents unless cents would hide that it passed `budget`.
fn dollars(spent: f64, budget: f64) -> String {
    if (spent * 100.0).round() > (budget * 100.0).round() {
        return format!("${spent:.2}");
    }
    format!("${spent:.6}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_turning_runs_transcript_is_read_once_it_grows_then_once_a_minute() {
        let mut peeked = Peeked::default();
        let start = priory_runtime::clock::stopwatch();
        assert!(!peeked.due(1, 100, 100, start), "nothing past the count");
        assert!(
            peeked.due(1, 200, 100, start),
            "the first growth reads at once"
        );
        let soon = start + std::time::Duration::from_secs(5);
        assert!(!peeked.due(1, 300, 100, soon), "a minute has not passed");
        let later = start + BUDGET_EVERY;
        assert!(!peeked.due(1, 200, 100, later), "it did not grow since");
        assert!(peeked.due(1, 300, 100, later));
        assert!(peeked.due(2, 50, 0, soon), "each run has its own minute");
    }

    /// Whether a `Stop` of run 1 of `harness`, whose result `passed` leads to done, waits to type a
    /// `say` queued during its turn.
    fn says_first_on(harness: &str) -> bool {
        let dir =
            std::env::temp_dir().join(format!("priory-says-{harness}-{}", std::process::id()));
        let files = [
            ("factory.toml", "name = \"demo\"\n"),
            (
                "agents/implementer/agent.md",
                "+++\ndescription = \"Implements.\"\nharness = \"claude-code\"\n+++\nWork.\n",
            ),
            (
                "workflows/build.toml",
                "start = \"implement\"\n\n[[steps]]\nid = \"implement\"\ndecides = \"model\"\nagent = \"implementer\"\nprompt = \"Do it.\"\neffect = \"reversible\"\nnext = { passed = \"done\", failed = \"stop\" }\n",
            ),
        ];
        for (path, text) in files {
            let file = dir.join(path);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text).unwrap();
        }
        let factory = priory_factory::factory::load(&dir).0;
        let trace = Trace {
            factory: &factory,
            revision: None,
            machine: None,
            runner: None,
            usage: |_, _| None,
        };
        let mut db = crate::state::memory();
        db.execute_batch(&format!(
            "INSERT INTO tasks
               (key, workflow, step, state, band, lane, lane_derived, trigger, source, entered)
             VALUES ('cli:a', 'build', 'implement', 'running', 'now', 'cli', 0, 'cli', 'a',
               strftime('%Y-%m-%dT%H:%M:%fZ', 'now'));
             INSERT INTO runs (task, step, agent, tmux, session, harness)
             VALUES (1, 'implement', 'implementer', 'priory-1', 's', '{harness}');
             INSERT INTO results (run, task, step, outcome, summary) VALUES (1, 1, 'implement', 'passed', 'Done');
             INSERT INTO outbox (task, text, wakes) VALUES (1, 'A person says: wait', 1);"
        ))
        .unwrap();
        let tx = db.transaction().unwrap();
        let run = run(&tx, "s").unwrap().unwrap();
        says_first(&tx, &run, &trace).unwrap()
    }

    #[test]
    fn a_say_waits_for_a_turn_of_a_local_run_and_never_for_a_cloud_one() {
        assert!(says_first_on("claude-code"));
        assert!(!says_first_on("claude-cloud"));
    }
}
