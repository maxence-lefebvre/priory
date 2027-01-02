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
    if let Some(work) = tools::work(&tx, run.task)? {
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
