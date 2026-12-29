use super::*;

/// The outcomes that grade a task.
pub const GRADES: [&str; 3] = ["red", "yellow", "green"];

/// Moves the run's task by its result, or puts it to sleep on its open ask or wait. `None` when
/// none of them ended the turn; otherwise the tmux session to kill, if any.
pub(crate) fn settle(
    tx: &Transaction,
    run: &Run,
    trace: &Trace,
) -> rusqlite::Result<Option<Option<String>>> {
    let workflows = &trace.factory.workflows;
    let outcome = tx
        .query_row(
            "SELECT outcome, summary, reason FROM results WHERE run = ?1",
            [run.id],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<String>>(2)?,
                ))
            },
        )
        .optional()?;
    if let Some((outcome, summary, reason)) = outcome {
        let target = step(workflows, &run.workflow, &run.step)
            .and_then(|step| step.next.get(&outcome))
            .cloned()
            .unwrap_or_else(|| format!("{}?{outcome}", run.step));
        if GRADES.contains(&outcome.as_str()) {
            let reason = reason.as_deref().unwrap_or(&summary);
            tx.execute(
                "UPDATE tasks SET grade = ?2, grade_reason = ?3 WHERE id = ?1",
                // A tab would split the reason across `priory tasks` columns.
                params![
                    run.task,
                    outcome,
                    reason.lines().next().unwrap_or_default().replace('\t', " ")
                ],
            )?;
        }
        tx.execute(
            "UPDATE tasks SET merge_risk = (SELECT merge_risk FROM results WHERE run = ?2)
             WHERE id = ?1 AND EXISTS (SELECT 1 FROM results WHERE run = ?2 AND merge_risk IS NOT NULL)",
            params![run.task, run.id],
        )?;
        let debate = match run.debate {
            Some(debate) => crate::debate::record(tx, trace.factory, debate)?,
            None => None,
        };
        trace::ended_with(tx, trace, run.task, &outcome, Some(run.id), None, debate)?;
        crate::verdicts::settled(tx, trace, run.task, run.id)?;
        if staged_run(tx, run, trace.factory)? {
            return Ok(Some(Some(run.tmux.clone())));
        }
        if gates_plan(tx, run, &outcome, &target, workflows)? {
            let (confidence, rationale) = stated_by(tx, run.id)?;
            tx.execute(
                "INSERT INTO asks (task, step, kind, question, options, text, recommendation,
                   confidence, rationale)
                 VALUES (?1, ?2, 'step', ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    run.task,
                    run.step,
                    format!("{}: approve the plan graded {outcome}? {summary}", run.step),
                    serde_json::to_string(&PLAN_OPTIONS).expect("options serialize"),
                    ask_text(tx, run.task)?,
                    confidence.map(|_| PLAN_OPTIONS[0]),
                    confidence.map(Confidence::as_str),
                    rationale
                ],
            )?;
            let ask = tx.last_insert_rowid();
            let author = crate::plan::author(tx, run.task, &run.step, |at| {
                step(workflows, &run.workflow, at)
            })?;
            crate::plan::present(tx, ask, run.task, author.as_deref())?;
            let kill = crate::kept::rest(tx, trace.factory, run)?;
            set(tx, run.task, "asleep", None, None)?;
            let eligible = auto_approves(
                tx,
                trace.factory,
                run.task,
                &run.workflow,
                &run.step,
                &outcome,
                confidence,
            )?;
            if eligible && crate::audit::samples(tx, trace.factory.audit(), run.task)? {
                crate::audit::mark(tx, ask)?;
            } else if eligible {
                auto_approve(
                    tx,
                    run,
                    ask,
                    trace,
                    rationale.as_deref().unwrap_or_default(),
                )?;
            }
            return Ok(Some(kill));
        }
        let tmux = enter(
            tx,
            run.task,
            &run.workflow,
            &target,
            Some(run),
            &summary,
            trace.factory,
        )?;
        if target == "stop" {
            stopped(tx, run, &outcome, &summary)?;
        }
        return Ok(Some(tmux));
    }
    // A schedule's tick wakes a task with its ask or wait still open: this run sleeps on them again.
    take_over(tx, run.id, run.task)?;
    // An answer whose command still runs wakes the task with its outcome; until then the task stays
    // `running`, so the sweep leaves its worktree alone.
    if commanding(tx, run.task)? {
        let kill = crate::kept::rest(tx, trace.factory, run)?;
        crate::hold::show_mark(tx, run.task)?;
        return Ok(Some(kill));
    }
    let asked = tx
        .query_row(
            "SELECT 1 FROM asks WHERE run = ?1 AND answer IS NULL AND withdrawn IS NULL",
            [run.id],
            |_| Ok(()),
        )
        .optional()?;
    if asked.is_none()
        && open_wait(tx, run.id)?.is_none()
        && crate::consult::open(tx, run.task)?.is_none()
    {
        return Ok(None);
    }
    // A person's `say` that beat the Stop, or a wait of this run that fired during its turn, is the
    // run's next prompt, as an answer would be.
    if said(tx, run.task)? || woken(tx, run)? {
        return Ok(None);
    }
    let kill = crate::kept::rest(tx, trace.factory, run)?;
    set(tx, run.task, "asleep", None, None)?;
    crate::red::settled(tx, trace, run.task, trace.factory)?;
    Ok(Some(kill))
}
