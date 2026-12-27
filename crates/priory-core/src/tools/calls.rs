use super::*;

/// Applies a tool call from the run whose harness session is `call.session`. The inner error is
/// the tool's error, returned to the agent with nothing stored. Also returns the tmux session of a
/// run the call ended, to kill once the agent has its reply.
pub(crate) fn call(
    db: &mut Connection,
    call: &Call,
    trace: &Trace,
    kit: crate::kit::Current<'_>,
    head: &dyn Fn(&Path, &str) -> Option<String>,
) -> rusqlite::Result<(Result<String, String>, Option<String>)> {
    let factory = trace.factory;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let Some(run) = run(&tx, &call.session)? else {
        return Ok((
            Err(format!("no live run has session {}", call.session)),
            None,
        ));
    };
    if let Some(outcome) = tx
        .query_row(
            "SELECT outcome FROM results WHERE run = ?1",
            [run.id],
            |row| row.get::<_, String>(0),
        )
        .optional()?
    {
        return Ok((
            Err(format!(
                "run {} already has a result, {outcome}; a result is final",
                run.id
            )),
            None,
        ));
    }
    if let Some(outcome) = crate::gates::grading(&tx, run.id)? {
        return Ok((
            Err(format!(
                "run {} holds outcome {outcome} while its gate grades it: end your turn, and Priory sends the verdict",
                run.id
            )),
            None,
        ));
    }
    // An ask and a wait may sit side by side: an answer withdraws the wait, an event leaves the ask.
    // Until Stop takes an earlier run's open ask over, a call that ends the run would withdraw it.
    let open_ask = tx
        .query_row(
            "SELECT id FROM asks WHERE answer IS NULL AND withdrawn IS NULL
             AND (run = ?1 OR (?3 AND task = ?2 AND run IS NOT NULL)) ORDER BY id LIMIT 1",
            params![
                run.id,
                run.task,
                matches!(call.tool.as_str(), "result" | "compact" | "hand_over")
            ],
            |row| row.get::<_, i64>(0),
        )
        .optional()?;
    let open_wait = open_wait(&tx, run.id)?;
    // A consult ends the turn as an ask does: nothing else may end it or sleep it meanwhile.
    if let Some(consult) = crate::consult::open(&tx, run.task)?
        && matches!(
            call.tool.as_str(),
            "result" | "compact" | "ask" | "wait" | "consult" | "hand_over"
        )
    {
        return Ok((
            Err(format!(
                "run {} already waits on consult {consult}: end your turn; the report arrives as your next prompt",
                run.id
            )),
            None,
        ));
    }
    let cloud = crate::cloud::is_cloud_run(&tx, run.id)?;
    // News refuses the call once and is then read, so this refusal commits. No cloud session reads
    // it, so the ask its step leads to shows it.
    if !cloud
        && matches!(
            call.tool.as_str(),
            "result" | "ask" | "wait" | "consult" | "hand_over"
        )
        && run.debate.is_none()
        && let Some(held) = crate::news::refusal(&tx, &run.session)?
    {
        tx.commit()?;
        return Ok((Err(held), None));
    }
    let refused = match (call.tool.as_str(), open_ask, open_wait) {
        ("result" | "ask" | "wait" | "consult" | "hand_over", ..) if run.debate.is_some() => {
            Some(crate::debate::ENDS_WITH_POSITION.to_owned())
        }
        ("ask" | "consult", Some(ask), _) | ("result" | "compact" | "hand_over", Some(ask), _) => {
            Some(format!("run {} already waits on ask {ask}", run.id))
        }
        ("wait" | "consult", _, Some(wait))
        | ("result" | "compact" | "hand_over", _, Some(wait)) => {
            Some(format!("run {} already waits on wait {wait}", run.id))
        }
        ("ask" | "wait" | "consult" | "hand_over", ..) if woken(&tx, &run)? => {
            Some("an answer or event for this run is queued: end your turn to read it".to_owned())
        }
        // A result, ask or wait would end or sleep the task over feedback it has not read yet.
        // A cloud run reads nothing after its start: its next step does.
        ("result" | "ask" | "wait" | "consult" | "hand_over", ..)
            if !cloud && kept(&tx, run.task)? =>
        {
            Some("feedback for this run is queued: end your turn to read it".to_owned())
        }
        // A hand-over drops the task, and what a person said to it.
        ("hand_over", ..) if said(&tx, run.task)? => {
            Some("a message for this run is queued: end your turn to read it".to_owned())
        }
        // Its end would wake the task at whatever step the result moved it to.
        ("result" | "hand_over", ..) if commanding(&tx, run.task)? => Some(
            "an answer's command for this task runs: end your turn, and its end wakes the task"
                .to_owned(),
        ),
        _ => None,
    };
    if let Some(refused) = refused {
        return Ok((Err(refused), None));
    }
    // A result is final, so a person's words that wait must reach the agent before it.
    if call.tool == "result"
        && !cloud
        && let Some(words) = unread_words(&tx, run.task)?
    {
        return Ok((
            Err(format!(
                "a person's words for this run are queued: end your turn, read them as your next prompt, then call result again. They say:\n{words}"
            )),
            None,
        ));
    }
    // A result moves the task, maybe to another agent's conversation, before the compact is typed.
    if !cloud
        && matches!(call.tool.as_str(), "result" | "hand_over")
        && compact_queued(&tx, run.task)?
    {
        return Ok((
            Err(format!(
                "a compact is queued for this run; end your turn and call {} after the compaction",
                call.tool
            )),
            None,
        ));
    }
    // A refused answer is kept, with the ask's next revision when its plan changed.
    if call.tool == "result"
        && let Err(refused) = lead_answer(&tx, &run, &call.arguments, trace, head)?
    {
        tx.commit()?;
        return Ok((Err(refused), None));
    }
    // The run moves on from the asks and waits of earlier runs. A refused call rolls this back.
    // A wait does not move the task on: this run takes over the asks of earlier runs, before the
    // wait can fire, so an answer withdraws its wait and its firing wakes the task with them open.
    let asks = if call.tool == "wait" {
        "UPDATE asks SET run = ?2 WHERE task = ?1
         AND run IS NOT NULL AND run != ?2 AND answer IS NULL AND withdrawn IS NULL"
    } else {
        "UPDATE asks SET withdrawn = 1, withdrawn_reason = 'moved-on' WHERE task = ?1
         AND run IS NOT NULL AND run != ?2 AND answer IS NULL AND withdrawn IS NULL"
    };
    tx.execute(asks, params![run.task, run.id])?;
    tx.execute(
        "UPDATE waits SET withdrawn = 1, withdrawn_reason = 'moved-on' WHERE task = ?1 AND run != ?2
         AND fired IS NULL AND withdrawn IS NULL AND NOT daemon",
        params![run.task, run.id],
    )?;
    let mut kill = None;
    let stored = match call.tool.as_str() {
        "result" => {
            let arguments = crate::abbots::wakes::heard(
                &tx,
                run.task,
                (&run.workflow, &run.step),
                &call.arguments,
                factory,
            )?;
            match result(&tx, &run, &arguments, factory, head, Some(kit))? {
                Ok(stored) => {
                    crate::abbots::wakes::triaged(
                        &tx,
                        run.task,
                        &run.workflow,
                        &run.step,
                        &arguments,
                        trace,
                    )?;
                    crate::consult::answer(&tx, run.task, run.id, &arguments, trace)?
                        .map(|()| stored)
                }
                Err(refused) => Err(refused),
            }
        }
        "ask" => ask(&tx, &run, &call.arguments, trace, head)?,
        "consult" => {
            let asker = crate::consult::Asker {
                task: run.task,
                run: run.id,
                step: &run.step,
                agent: run.agent.as_deref(),
            };
            crate::consult::ask(&tx, &asker, &call.arguments, trace)?
        }
        "wait" => {
            let (stored, ended) = wait(&tx, &run, &call.arguments, factory)?;
            kill = ended;
            stored
        }
        "hand_over" => {
            let (stored, ended) = crate::talk::hand_over(&tx, &run, &call.arguments, factory)?;
            kill = ended;
            stored
        }
        "compact" => compact(&tx, &run, &call.arguments, factory)?,
        "position" => crate::debate::position(&tx, &run, &call.arguments, factory)?,
        tool => Err(format!("unknown tool {tool}")),
    };
    if stored.is_ok() {
        tx.execute("UPDATE runs SET nudgeable = 0 WHERE id = ?1", [run.id])?;
        // A result, ask or wait is progress: the task may be stopped for an urgent wake again.
        if call.tool != "compact" {
            tx.execute(
                "UPDATE tasks SET preempted = NULL WHERE id = ?1 AND preempted IS NOT NULL",
                [run.task],
            )?;
        }
        tx.commit()?;
        return Ok((stored, kill));
    }
    Ok((stored, None))
}

/// The scorers that would read `outcome` of the live run of `session` before it is stored, were it
/// local: those of its gate, and the pre-review.
pub(crate) fn graders(
    tx: &Transaction,
    session: &str,
    outcome: &str,
    factory: &Factory,
    kit: crate::kit::Current<'_>,
) -> rusqlite::Result<Vec<String>> {
    let Some(run) = run(tx, session)? else {
        return Ok(Vec::new());
    };
    let Some(step) = step(&factory.workflows, &run.workflow, &run.step) else {
        return Ok(Vec::new());
    };
    let (id, task, workflow) = (run.id, run.task, run.workflow.as_str());
    // A cloud session has no `result` tool to state a confidence with.
    let mut names = crate::gates::scorers(tx, task, workflow, step, outcome, None, factory)?;
    let reviews = crate::gates::pre_review(tx, id, task, workflow, step, outcome, factory, kit)?;
    names.extend(
        reviews
            .map(|(name, _)| name)
            .filter(|name| !names.contains(name)),
    );
    Ok(names)
}
