use super::*;

/// Whether the resumed `run`, whose pane died before `SessionStart`, found its harness's session
/// gone. Read before the kill, which takes the dead pane's last screen.
pub(super) fn lost(
    db: &Connection,
    factory: &Factory,
    run: &state::LiveRun,
) -> rusqlite::Result<bool> {
    if run.ready || !run.resumes {
        return Ok(false);
    }
    let rows = runtime::last_words(&run.tmux);
    if harness_of(factory, &run.agent).lost(&rows.join("\n"), &run.session) {
        return Ok(true);
    }
    // A transcript gone from the path the harness reported is evidence; an unread path is not.
    if rows.iter().any(|row| !row.starts_with("Pane is dead")) {
        return Ok(false);
    }
    Ok(
        state::transcript(db, &run.session)?.is_some_and(|transcript| {
            std::fs::metadata(transcript)
                .is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound)
        }),
    )
}

/// Ends `run` as `unresumed`, so its session is never resumed again, and repairs its task once
/// with a new session whose first prompt says the conversation is lost.
pub(super) fn repair(
    db: &mut Connection,
    factory: &Factory,
    trace: &Trace,
    run: &state::LiveRun,
) -> rusqlite::Result<()> {
    let program = harness_of(factory, &run.agent).program();
    let reason = format!(
        "run {} exited: {program} has no conversation of session {} to resume",
        run.id, run.session
    );
    eprintln!("priory daemon: {reason}");
    // One transaction, so no reader sees the task blocked on a loss that it is repairing.
    let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    state::block_in(&tx, trace, run.task, "unresumed", &reason)?;
    let mut cause = format!("{program} no longer has the earlier conversation, so it is lost");
    if let Some(work) = work(&tx, run.task)? {
        cause.push_str(&format!("; this task works on {work}"));
    }
    let repair = (tools::interrupted_before(&tx, run.id)? != Some(tools::Interrupted::Repaired))
        .then_some(Repair {
            cause,
            action: "new session",
            gone: true,
        });
    tools::fail_in(&tx, trace, run.task, run.id, &reason, repair.as_ref())?;
    tx.commit()
}

/// The task's latest pull request and its branch, else its branch, as the new session's prompt
/// names them.
fn work(db: &Connection, task: i64) -> rusqlite::Result<Option<String>> {
    let pull = db
        .query_row(
            "SELECT resource, branch FROM pull_requests WHERE task = ?1
             ORDER BY state = 'open' DESC, created DESC LIMIT 1",
            [task],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
        )
        .optional()?;
    if let Some((resource, branch)) = pull {
        let name = resource.strip_prefix("github:").unwrap_or(&resource);
        return Ok(Some(format!("pull request {name} on branch {branch}")));
    }
    let branch: Option<String> =
        db.query_row("SELECT branch FROM tasks WHERE id = ?1", [task], |row| {
            row.get(0)
        })?;
    Ok(branch.map(|branch| format!("branch {branch}")))
}
