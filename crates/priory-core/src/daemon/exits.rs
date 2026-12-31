use super::*;

/// Ends the ready `run`, whose agent exited, as `exited` and repairs its task with `repair`, in one
/// transaction, so no reader sees the task blocked on an exit that Priory repairs. Writes nothing
/// when the run ended since its caller looked.
pub(super) fn exited(
    db: &mut Connection,
    trace: &Trace,
    run: &state::LiveRun,
    reason: &str,
    repair: Option<Repair>,
) -> rusqlite::Result<()> {
    let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let live: bool = tx.query_row(
        "SELECT ended IS NULL FROM runs WHERE id = ?1",
        [run.id],
        |row| row.get(0),
    )?;
    if !live {
        return Ok(());
    }
    // The diagnosis ran before the write lock: a repair recorded since makes this exit the last.
    let repair = match tools::interrupted_before(&tx, run.id)? {
        Some(tools::Interrupted::Repaired) => None,
        _ => repair,
    };
    state::block_in(&tx, trace, run.task, "exited", reason)?;
    tools::fail_in(&tx, trace, run.task, run.id, reason, repair.as_ref())?;
    tx.commit()
}

/// Ends `run` as `ended_as`, the verdict on a run that still lives, and in the same transaction
/// repairs its task when `overwrote` names the harness that overwrote its trust grant, or when the
/// run did not start its resumed session. The caller kills the session after the commit, so a
/// crash before the kill leaves an ended run, not a lost one.
pub(super) fn ended(
    db: &mut Connection,
    trace: &Trace,
    run: &state::LiveRun,
    ended_as: &str,
    reason: &str,
    overwrote: Option<&str>,
) -> rusqlite::Result<()> {
    let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    state::block_in(&tx, trace, run.task, ended_as, reason)?;
    let repair = if let Some(program) = overwrote {
        Some((
            format!("{program} overwrote Priory's trust grant"),
            "restart",
        ))
    } else if ended_as == "unresumed" {
        eprintln!("priory daemon: run {}: {reason}", run.id);
        let cause = match state::transcript(&tx, &run.session)? {
            Some(transcript) => format!(
                "it did not start the resumed session; its transcript is {transcript}, \
                 so read its end for where you were"
            ),
            None => "it did not start the resumed session, and Priory recorded no \
                     transcript of it"
                .to_owned(),
        };
        Some((cause, "new session"))
    } else {
        None
    };
    // The next start writes the grant again or starts a new session; a second failure fails the task.
    if let Some((cause, action)) = repair {
        let repair = (tools::interrupted_before(&tx, run.id)?
            != Some(tools::Interrupted::Repaired))
        .then_some(Repair {
            cause,
            action,
            gone: true,
        });
        tools::fail_in(&tx, trace, run.task, run.id, reason, repair.as_ref())?;
    }
    tx.commit()
}
