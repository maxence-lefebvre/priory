use super::*;

/// A typed compact needs no check, since an agent mid-compaction calls no tool.
pub(super) fn compact_queued(tx: &Transaction, task: i64) -> rusqlite::Result<bool> {
    tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM outbox WHERE task = ?1 AND compact = 1 AND state = 'queued')",
        [task],
        |row| row.get(0),
    )
}

/// Queues `/compact` for the outbox to type once the run is idle. Codex's `/compact` takes no focus.
pub(super) fn compact(
    tx: &Transaction,
    run: &Run,
    arguments: &Value,
    factory: &Factory,
) -> rusqlite::Result<Result<String, String>> {
    let focus = match optional(arguments, "focus") {
        Ok(focus) => focus,
        Err(error) => return Ok(Err(error)),
    };
    if compact_queued(tx, run.task)? {
        return Ok(Err(
            "a compact is already queued for this run; end your turn".to_owned(),
        ));
    }
    let codex = run
        .agent
        .as_ref()
        .and_then(|agent| factory.agents.get(agent))
        .is_some_and(|agent| matches!(agent.value.harness, Harness::Codex));
    let text = match focus {
        Some(focus) if !codex => {
            format!(
                "/compact {}",
                focus.split_whitespace().collect::<Vec<_>>().join(" ")
            )
        }
        _ => "/compact".to_owned(),
    };
    tx.execute(
        "INSERT INTO outbox (task, text, compact) VALUES (?1, ?2, 1)",
        params![run.task, text.trim_end()],
    )?;
    Ok(Ok(format!(
        "Queued {text}. End your turn now: Priory types it once you are idle, then a prompt to carry on."
    )))
}

/// Queues `/compact` once per crossing when the session's `context` reaches its agent's
/// `compactAt`, or its `contextGauge` percent of the window of the model the reading names. Every
/// run of the session shares the crossing. A run with a result is skipped, since the result may
/// move the task to another conversation, and so is a task whose answer's command runs. A Claude
/// Code run's `/compact` is a gauge compaction: it names what the task must keep, waits 10 minutes
/// after the session's last one and while the agent is inside a tool call, and goes ahead of the
/// prompts already queued once the process took its first prompt, holding them until the
/// compaction ends. Says
/// whether the compact it queued for the crossing is still queued, so the run must not sleep yet.
/// A reading below the limit withdraws that compact if it was never typed.
pub(crate) fn overflow(
    tx: &Transaction,
    session: &str,
    context: &trace::Context,
    trace: &Trace,
) -> rusqlite::Result<bool> {
    let (context, model) = (context.0, context.1.as_deref());
    let Some(run) = run(tx, session)? else {
        return Ok(false);
    };
    let Some(agent) = run
        .agent
        .as_ref()
        .and_then(|agent| trace.factory.agents.get(agent))
    else {
        return Ok(false);
    };
    let gauge = crate::gauge::limit(&agent.value, model);
    if context.is_some_and(|context| gauge.is_some_and(|gauge| context < gauge)) {
        crate::gauge::reset(tx, session)?;
    }
    let Some(limit) = [agent.value.compact_at.map(|limit| limit.get()), gauge]
        .into_iter()
        .flatten()
        .min()
    else {
        return Ok(false);
    };
    if context.is_some_and(|context| context < limit) {
        tx.execute(
            "DELETE FROM outbox WHERE state = 'queued'
             AND id IN (SELECT crossed FROM runs WHERE session = ?1)",
            [session],
        )?;
        tx.execute("UPDATE runs SET crossed = 0 WHERE session = ?1", [session])?;
        return Ok(false);
    }
    if commanding(tx, run.task)? {
        return Ok(false);
    }
    let (crossed, pending): (bool, bool) = tx.query_row(
        "SELECT max(crossed) > 0, EXISTS (SELECT 1 FROM outbox WHERE state = 'queued'
           AND id = (SELECT max(crossed) FROM runs WHERE session = ?1))
         FROM runs WHERE session = ?1",
        [session],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    if crossed {
        return Ok(pending);
    }
    let result: bool = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM results WHERE run = ?1)",
        [run.id],
        |row| row.get(0),
    )?;
    let Some(context) = context else {
        return Ok(false);
    };
    let gauged = matches!(agent.value.harness, Harness::ClaudeCode);
    if result || compact_queued(tx, run.task)? || (gauged && crate::gauge::held(tx, session)?) {
        return Ok(false);
    }
    // Codex's `/compact` takes no focus.
    let text = match gauged {
        true => format!("/compact {}", crate::gauge::focus(tx, run.task, run.id)?),
        false => "/compact".to_owned(),
    };
    tx.execute(
        "INSERT INTO outbox (task, text, compact) VALUES (?1, ?2, 1)",
        params![run.task, text],
    )?;
    let outbox = tx.last_insert_rowid();
    if gauged {
        tx.execute(
            "INSERT INTO gauge_compactions (outbox, before) VALUES (?1, ?2)",
            params![outbox, context as i64],
        )?;
    }
    tx.execute(
        "UPDATE runs SET crossed = ?2 WHERE session = ?1",
        params![session, outbox],
    )?;
    Ok(true)
}

/// Ends a `/compact` Priory typed into `run`, at its harness's hook or, `timed_out`, when none came
/// in time; a compaction it did not type changes nothing. A gauge compaction starts the session's
/// 10 minutes, and leaves its tokens before for the next turn's reading, or records the time out.
/// A time out leaves alone the run of a turn that started after the `/compact` was typed, as when
/// a person typed into the pane: what waits goes out once that turn ends.
pub(crate) fn compacted(
    tx: &Transaction,
    trace: &Trace,
    run: i64,
    timed_out: bool,
) -> rusqlite::Result<()> {
    let Some((id, task, step, before, newer)) = tx
        .query_row(
            "SELECT outbox.id, runs.task, tasks.step, gauge.before, coalesce(gauge.interrupted, 0)
             FROM outbox
             JOIN runs ON runs.id = outbox.run JOIN tasks ON tasks.id = runs.task
             LEFT JOIN gauge_compactions AS gauge ON gauge.outbox = outbox.id
             WHERE outbox.run = ?1 AND outbox.compact = 1 AND outbox.state IN ('attempted', 'uncertain')",
            [run],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, Option<i64>>(3)?,
                    row.get::<_, bool>(4)?,
                ))
            },
        )
        .optional()?
    else {
        return Ok(());
    };
    tx.execute(
        &format!(
            "UPDATE outbox SET state = 'confirmed', confirmed = {} WHERE id = ?1",
            crate::state::CONFIRMED
        ),
        [id],
    )?;
    if !(timed_out && newer) {
        tx.execute(
            "UPDATE runs SET idle = 1, turn = NULL, nudgeable = 0 WHERE id = ?1",
            [run],
        )?;
    }
    if before.is_some() {
        tx.execute(
            &format!(
                "INSERT INTO gauge_sessions (session, compacted)
                 SELECT session, {NOW} FROM runs WHERE id = ?1
                 ON CONFLICT (session) DO UPDATE SET compacted = excluded.compacted"
            ),
            [run],
        )?;
    }
    if timed_out {
        tx.execute(
            "UPDATE gauge_compactions SET recorded = 1 WHERE outbox = ?1",
            [id],
        )?;
        let fields = json!({ "before": before, "timed_out": true });
        crate::trace::terminal(tx, trace, "factory.context.compacted", run, fields)?;
    }
    wake(
        tx,
        task,
        &format!(
            "Priory compacted this conversation, as you asked. You are on task {task}, at step {step}. Carry on with the step."
        ),
    )
    .map(drop)
}
