use super::*;

/// Puts the attempted prompt of `attempt` back in the queue, and its run back as `attempt` found
/// it, when nothing of it reached the pane: tmux refused the paste, or the pane is gone.
pub(crate) fn unattempted(db: &mut Connection, attempt: &Attempt) -> rusqlite::Result<()> {
    let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let queued = tx.execute(
        "UPDATE outbox SET state = 'queued', run = NULL, attempted = NULL
         WHERE id = ?1 AND state = 'attempted'",
        [attempt.outbox],
    )?;
    if queued == 1 {
        tx.execute(
            "DELETE FROM outbox_typed WHERE outbox = ?1",
            [attempt.outbox],
        )?;
        tx.execute(
            "UPDATE runs SET idle = 1, turn = ?2 WHERE id = ?1 AND ended IS NULL",
            params![attempt.run, attempt.turn],
        )?;
    }
    tx.commit()
}

/// Records `why` the paste of the prompt `outbox` failed. Returns whether it differs from the
/// reason recorded last, so the daemon logs each reason once.
pub(crate) fn paste_failed(db: &Connection, outbox: i64, why: &str) -> rusqlite::Result<bool> {
    let changed = db.execute(
        "INSERT INTO outbox_failures (outbox, why, at)
         VALUES (?1, ?2, strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
         ON CONFLICT (outbox) DO UPDATE SET why = excluded.why, at = excluded.at
         WHERE outbox_failures.why IS NOT excluded.why",
        params![outbox, why],
    )?;
    Ok(changed == 1)
}
