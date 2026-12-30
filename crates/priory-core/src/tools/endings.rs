use super::*;

/// Fails the blocked task of `run`, then makes it ready with the cause in its prompt when `repair` allows.
pub(crate) fn fail(
    db: &mut Connection,
    trace: &Trace,
    task: i64,
    run: i64,
    reason: &str,
    repair: Option<&Repair>,
) -> rusqlite::Result<()> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    fail_in(&tx, trace, task, run, reason, repair)?;
    tx.commit()
}

/// [`fail`] inside `tx`, for a caller that blocks the task in the same transaction.
pub(crate) fn fail_in(
    tx: &Transaction,
    trace: &Trace,
    task: i64,
    run: i64,
    reason: &str,
    repair: Option<&Repair>,
) -> rusqlite::Result<()> {
    let blocked: bool = tx.query_row(
        "SELECT state = 'blocked' FROM tasks WHERE id = ?1",
        [task],
        |row| row.get(0),
    )?;
    if !blocked {
        return Ok(());
    }
    let Some(repair) = repair else {
        let reason = format!(
            "{reason}; it failed again after its repair, so Priory did not restart the agent"
        );
        return set(tx, task, "failed", None, Some(&reason));
    };
    let outcome = if repair.gone { "ready" } else { "failed" };
    trace::repaired(
        tx,
        trace,
        task,
        run,
        [&repair.cause, repair.action, outcome],
    )?;
    let found = format!("Cause: {}. Action: {}.", repair.cause, repair.action);
    if repair.gone {
        let text = format!(
            "Priory repaired this task after: {reason}. {found} Check the worktree, then continue."
        );
        wake(tx, task, &text)?;
        set(tx, task, "ready", None, None)
    } else {
        let reason =
            format!("{reason}. {found} The cause persists, so Priory did not restart the agent.");
        set(tx, task, "failed", None, Some(&reason))
    }
}

/// Records `answer` as the approval of each step in `approved`, at the task's commit.
pub(super) fn approve(
    tx: &Transaction,
    task: i64,
    answer: &Answer,
    approved: &[&String],
    head: &dyn Fn(&Path, &str) -> Option<String>,
) -> rusqlite::Result<()> {
    if approved.is_empty() {
        return Ok(());
    }
    let (worktree, branch): (Option<String>, Option<String>) = tx.query_row(
        "SELECT worktree, branch FROM tasks WHERE id = ?1",
        [task],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let commit = worktree
        .zip(branch)
        .and_then(|(worktree, branch)| head(Path::new(&worktree), &branch));
    for step in approved {
        tx.execute(
            "INSERT INTO approvals (task, step, ask, revision, commit_sha, generation)
             VALUES (?1, ?2, ?3, ?4, ?5, (SELECT generation FROM tasks WHERE id = ?1))",
            params![task, step, answer.ask, answer.revision, commit],
        )?;
        crate::evidence::approved(tx, task, tx.last_insert_rowid())?;
    }
    Ok(())
}

/// Whether the irreversible step `at` may run at the task's commit `head`. With no commit or no
/// approval, the task blocks. With an approval given at another commit or in an earlier generation,
/// its ask gets a new revision and the task sleeps at the approving step until a person answers it
/// again.
pub(crate) fn approved(
    db: &mut Connection,
    task: i64,
    at: &Step,
    head: Option<&str>,
) -> rusqlite::Result<bool> {
    if at.effect != Effect::Irreversible || at.autonomous.is_some() {
        return Ok(true);
    }
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let Some(head) = head else {
        let reason = format!(
            "step {} is irreversible and the task's branch has no commit",
            at.id
        );
        set(&tx, task, "blocked", None, Some(&reason))?;
        tx.commit()?;
        return Ok(false);
    };
    let approval = tx
        .query_row(
            "SELECT approvals.ask, approvals.commit_sha, asks.step,
               approvals.generation IS tasks.generation FROM approvals
             JOIN asks ON asks.id = approvals.ask JOIN tasks ON tasks.id = approvals.task
             WHERE approvals.task = ?1 AND approvals.step = ?2 ORDER BY approvals.id DESC LIMIT 1",
            params![task, at.id],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, bool>(3)?,
                ))
            },
        )
        .optional()?;
    let Some((ask, commit, approving, current)) = approval else {
        let reason = format!("step {} is irreversible and no answer approved it", at.id);
        set(&tx, task, "blocked", None, Some(&reason))?;
        tx.commit()?;
        return Ok(false);
    };
    if current && commit.as_deref() == Some(head) {
        return Ok(true);
    }
    let moved = match commit {
        _ if !current => "\nasked again: this was answered in an earlier generation of the task, or before Priory kept generations".to_owned(),
        Some(commit) => format!(
            "\nasked again: the branch moved from {commit} to {head} since this was answered"
        ),
        None => "\nasked again: a person wrote an answer since this was answered, or the branch had no commit then".to_owned(),
    };
    let unplanned = crate::plan::missing(&tx, ask)?;
    tx.execute(
        // Asked again, an ask that a revive withdrew belongs to the current generation.
        "UPDATE asks SET revision = revision + 1, answer = NULL, answered = NULL, answered_by = NULL, withdrawn = NULL,
         withdrawn_reason = NULL, question = question || ?2, text = ?3 WHERE id = ?1",
        params![ask, moved, ask_text(&tx, task)?],
    )?;
    crate::plan::again(&tx, ask)?;
    if unplanned {
        crate::plan::present(&tx, ask, task, None)?;
    }
    unqueue(&tx, task, &entry_prompt(&tx, task, at)?)?;
    set(&tx, task, "asleep", Some(&approving), None)?;
    tx.commit()?;
    Ok(false)
}

/// Stores how `step` ends, or nothing when it is no model step, for the wake prompts of `task`.
pub(crate) fn set_ending(tx: &Transaction, task: i64, step: Option<&Step>) -> rusqlite::Result<()> {
    let ending = step
        .filter(|step| step.decides == Decider::Model)
        .map(ending);
    tx.execute(
        "UPDATE tasks SET ending = ?2 WHERE id = ?1",
        params![task, ending],
    )
    .map(drop)
}

/// Removes the line that ends the task's current step from its queued prompts, as before it enters
/// another step: a prompt queued for the old step, such as a person's `say`, must not name its
/// outcomes.
pub(super) fn drop_ending(tx: &Transaction, task: i64) -> rusqlite::Result<()> {
    let ending: Option<String> =
        tx.query_row("SELECT ending FROM tasks WHERE id = ?1", [task], |row| {
            row.get(0)
        })?;
    let Some(ending) = ending else {
        return Ok(());
    };
    let queued = tx
        .prepare(
            "SELECT id, text FROM outbox WHERE task = ?1 AND state = 'queued' AND compact = 0",
        )?
        .query_map([task], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (id, text) in queued {
        let kept: Vec<&str> = text.lines().filter(|line| *line != ending).collect();
        // A prompt always says something before the ending, so none is left empty.
        if kept.len() != text.lines().count() && !kept.is_empty() {
            tx.execute(
                "UPDATE outbox SET text = ?2 WHERE id = ?1",
                params![id, kept.join("\n")],
            )?;
        }
    }
    Ok(())
}

/// Removes a queued nudge from the task's prompts, as before it enters another step: it asks for
/// the old step's outcomes, and the new step's prompt says how to end it.
pub(super) fn drop_nudge(tx: &Transaction, task: i64) -> rusqlite::Result<()> {
    let queued = tx
        .prepare("SELECT id, text FROM outbox WHERE task = ?1 AND state = 'queued' AND nudge = 1")?
        .query_map([task], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (id, text) in queued {
        // A copy of a nudge typed once already opens with the note that says so.
        let (note, nudge) = match text.strip_prefix(crate::state::RESENT_PREFACE) {
            Some(nudge) => (crate::state::RESENT_PREFACE, nudge),
            None => ("", text.as_str()),
        };
        let Some(rest) = nudge.strip_prefix(NUDGE.trim_end()) else {
            continue;
        };
        let rest = rest.trim_start_matches('\n');
        if rest.is_empty() {
            tx.execute("DELETE FROM outbox WHERE id = ?1", [id])?;
        } else {
            tx.execute(
                "UPDATE outbox SET text = ?2, nudge = 0 WHERE id = ?1",
                params![id, format!("{note}{rest}")],
            )?;
        }
    }
    Ok(())
}

/// Fills `ending` for tasks stored before it existed.
pub fn backfill_endings(db: &mut Connection, workflows: &Workflows) -> rusqlite::Result<()> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let tasks: Vec<(i64, String, String)> = {
        let mut statement = tx.prepare(
            "SELECT id, workflow, step FROM tasks
             WHERE ending IS NULL AND state NOT IN ('done', 'failed', 'dropped')",
        )?;
        statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
            .collect::<rusqlite::Result<_>>()?
    };
    for (task, workflow, at) in tasks {
        set_ending(&tx, task, step(workflows, &workflow, &at))?;
    }
    tx.commit()
}

/// The line that tells a model step's agent how to end the step.
pub(crate) fn ending(step: &Step) -> String {
    if step.debate.is_some() {
        return crate::debate::ending(step);
    }
    let outcomes: Vec<_> = step.next.keys().map(String::as_str).collect();
    let end = format!(
        "End this step by calling the result tool of the priory MCP server with one of these outcomes: {}.",
        outcomes.join(", ")
    );
    let proved: Vec<_> = step.proof.keys().map(String::as_str).collect();
    if proved.is_empty() {
        return end;
    }
    format!(
        "{end} Before outcome {}, run `priory gate` in the worktree: Priory takes it only once the gate passed at the head commit.",
        proved.join(" or ")
    )
}

/// What a model step's run reads first: the step's prompt, then how to end the step.
pub(crate) fn step_prompt(step: &Step) -> String {
    let end = ending(step);
    match step.prompt.as_deref() {
        Some(prompt) if !prompt.is_empty() => format!("{prompt}\n{end}"),
        _ => end,
    }
}

/// Takes `prompt`, which entering a step queued first, out of the task's queued prompt, keeping the
/// events it carries after it.
fn unqueue(tx: &Transaction, task: i64, prompt: &str) -> rusqlite::Result<()> {
    let queued = tx
        .query_row(
            "SELECT id, text FROM outbox WHERE task = ?1 AND state = 'queued' ORDER BY id LIMIT 1",
            [task],
            |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)),
        )
        .optional()?;
    let Some((id, text)) = queued else {
        return Ok(());
    };
    // Text written on a hold's ask may precede the prompt.
    let Some((before, after)) = text
        .match_indices(prompt)
        .map(|(at, _)| (&text[..at], &text[at + prompt.len()..]))
        .find(|(before, after)| {
            (before.is_empty() || before.ends_with('\n'))
                && (after.is_empty() || after.starts_with('\n'))
        })
    else {
        return Ok(());
    };
    let kept = match after.strip_prefix('\n') {
        Some(after) => format!("{before}{after}"),
        None => before.trim_end_matches('\n').to_owned(),
    };
    if kept.is_empty() {
        tx.execute("UPDATE inbox SET outbox = NULL WHERE outbox = ?1", [id])?;
        tx.execute("DELETE FROM outbox WHERE id = ?1", [id])?;
        return Ok(());
    }
    tx.execute(
        "UPDATE outbox SET text = ?2 WHERE id = ?1",
        params![id, kept],
    )
    .map(drop)
}

/// What an action did: its status, a key of the step's `next`, and what it opened or why it failed.
pub(crate) struct Done {
    pub status: &'static str,
    pub pull_request: Option<String>,
    pub commit: Option<String>,
    pub error: Option<String>,
    /// What the action reports beyond its status, shown as its stdout.
    pub stdout: Option<String>,
    /// The pull requests `open-pr` opened, bottom first; the last is `pull_request`.
    pub stack: Vec<Stacked>,
}

/// One pull request of a task's stack.
pub(crate) struct Stacked {
    pub resource: String,
    pub branch: String,
    pub base: String,
}

/// Stores the `run` action of the code step `at` as `running` before its command starts, and the
/// task as `running` with it. Returns the action's id.
pub(crate) fn launched(db: &mut Connection, task: i64, at: &Step) -> rusqlite::Result<i64> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    tx.execute(
        "INSERT INTO actions (task, step, action, status, result, inbox)
         VALUES (?1, ?2, 'run', 'running',
           (SELECT max(run) FROM results WHERE task = ?1), (SELECT max(seq) FROM inbox))",
        params![task, at.id],
    )?;
    let id = tx.last_insert_rowid();
    set(&tx, task, "running", None, None)?;
    tx.commit()?;
    Ok(id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::RESENT_PREFACE;

    #[test]
    fn a_queued_copy_of_a_nudge_is_dropped_and_a_copy_with_more_keeps_the_rest() {
        let mut db = crate::state::memory();
        db.execute_batch(
            "INSERT INTO tasks
               (key, workflow, step, state, band, lane, lane_derived, trigger, source, entered, branch)
             VALUES ('cli:a', 'build', 'implement', 'running', 'now', 'cli', 0, 'cli', 'a',
               strftime('%Y-%m-%dT%H:%M:%fZ', 'now'), 'priory/1');",
        )
        .unwrap();
        let nudge = NUDGE.trim_end();
        for text in [
            format!("{RESENT_PREFACE}{nudge}"),
            format!("{RESENT_PREFACE}{nudge}\n\nA person says: push."),
        ] {
            db.execute(
                "INSERT INTO outbox (task, text, nudge) VALUES (1, ?1, 1)",
                [text],
            )
            .unwrap();
        }

        let tx = db.transaction().unwrap();
        drop_nudge(&tx, 1).unwrap();
        tx.commit().unwrap();

        let left: Vec<(i64, String, bool)> = db
            .prepare("SELECT id, text, nudge FROM outbox ORDER BY id")
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(
            left,
            [(2, format!("{RESENT_PREFACE}A person says: push."), false)]
        );
    }
}
