//! What holds a run's prompts back: a dialog on its pane, or a pane tmux cannot read.

use super::*;
use priory_factory::factory::Resume;
use priory_runtime::runtime::Dialog;

/// How long a dialog, or a pane tmux cannot read, holds a run's prompts back before the desk shows
/// it and a push says so.
pub(crate) const HELD_BACK: &str = "30 seconds";

/// How long after the first push a wait that still stands pushes its one repeat.
pub(crate) const PUSHED_AGAIN: &str = "15 minutes";

/// What holds a run's prompts back.
#[derive(Clone, Copy)]
pub(crate) enum Hold<'a> {
    /// tmux cannot read the run's pane.
    Unread,
    /// The pane shows this dialog.
    Dialog(&'a Dialog),
}

/// Notes that the prompts of `run` wait for `hold`, with the question and lines of its dialog. A
/// new wait counts from `silent`, when tmux went silent, or from the oldest queued prompt when that
/// came later. Once they waited `HELD_BACK`, queues one push for the oldest, as the desk then shows
/// it as an alarm, and one more `PUSHED_AGAIN` after it. Returns whether the wait is new or its
/// reason changed.
pub(crate) fn held_back(
    db: &Connection,
    run: i64,
    hold: Hold,
    silent: Option<jiff::Timestamp>,
) -> rusqlite::Result<bool> {
    let unread = matches!(hold, Hold::Unread);
    let known: Option<bool> = db
        .query_row(
            "SELECT unread FROM run_dialogs WHERE run = ?1",
            [run],
            |row| row.get(0),
        )
        .optional()?;
    match known {
        None => {
            // SQLite's max of a NULL is NULL, so no silence or no queued prompt counts from now.
            let silent = silent.map(|at| at.strftime("%Y-%m-%dT%H:%M:%SZ").to_string());
            db.execute(
                &format!(
                    "INSERT INTO run_dialogs (run, since, unread) VALUES (?1, coalesce(max(?3,
                       (SELECT min(outbox.created) FROM outbox JOIN runs ON runs.task = outbox.task
                        WHERE runs.id = ?1 AND outbox.state = 'queued')), {NOW}), ?2)"
                ),
                params![run, unread, silent],
            )?;
        }
        Some(was) if was != unread => {
            db.execute(
                "UPDATE run_dialogs SET unread = ?2 WHERE run = ?1",
                params![run, unread],
            )?;
        }
        Some(_) => {}
    }
    if let Hold::Dialog(dialog) = hold {
        // Written only when it changed, since each write bumps the desk's revision.
        db.execute(
            &format!(
                "INSERT INTO run_dialog_screens (run, question, shown, moved) VALUES (?1, ?2, ?3, {NOW})
                 ON CONFLICT (run) DO UPDATE SET question = excluded.question, shown = excluded.shown,
                   moved = excluded.moved,
                   answered = CASE WHEN question IS excluded.question THEN answered END
                 WHERE question IS NOT excluded.question OR shown IS NOT excluded.shown"
            ),
            params![run, dialog.question, dialog.shown],
        )?;
    }
    let due: bool = db.query_row(
        &format!(
            "SELECT EXISTS (SELECT 1 FROM run_dialogs WHERE run = ?1
               AND (pushed = 0 AND julianday(since) <= julianday('now', '-{HELD_BACK}')
                 OR pushed = 1 AND julianday(since) <= julianday('now', '-{HELD_BACK}', '-{PUSHED_AGAIN}')))"
        ),
        [run],
        |row| row.get(0),
    )?;
    if due {
        let tx = db.unchecked_transaction()?;
        tx.execute(
            "UPDATE run_dialogs SET pushed = pushed + 1 WHERE run = ?1",
            [run],
        )?;
        tx.execute(
            "INSERT INTO push_queue (kind, item, state)
             SELECT 'alarm', min(outbox.id), 'prompt' FROM outbox JOIN runs ON runs.task = outbox.task
             WHERE runs.id = ?1 AND outbox.state = 'queued' AND EXISTS (SELECT 1 FROM push_subscriptions)
             HAVING min(outbox.id) IS NOT NULL",
            [run],
        )?;
        tx.commit()?;
    }
    Ok(known != Some(unread))
}

/// The task of `run` and the question of the dialog that has held back its prompts, unchanged,
/// for `timeout`, or None while it has not. A pane tmux cannot read never runs out.
pub(crate) fn dialog_ran_out(
    db: &Connection,
    run: i64,
    timeout: Duration,
) -> rusqlite::Result<Option<(i64, String)>> {
    db.query_row(
        "SELECT runs.task, screens.question
         FROM run_dialogs JOIN run_dialog_screens AS screens USING (run)
         JOIN runs ON runs.id = run_dialogs.run
         WHERE run_dialogs.run = ?1 AND NOT run_dialogs.unread
           AND julianday(screens.moved) <= julianday('now', ?2)",
        params![run, format!("-{} seconds", timeout.as_secs())],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
    .optional()
}

/// Notes that Priory answered the offer to resume `run`'s session from a summary with `choice`.
/// False when it already answered this dialog, which then waits for a person.
pub(crate) fn resume_answered(db: &Connection, run: i64, choice: Resume) -> rusqlite::Result<bool> {
    let choice = match choice {
        Resume::Summary => "summary",
        Resume::Full => "full",
    };
    let changed = db.execute(
        "UPDATE run_dialog_screens SET answered = ?2 WHERE run = ?1 AND answered IS NULL",
        params![run, choice],
    )?;
    Ok(changed == 1)
}

/// Takes back the answer Priory noted for `run`'s offer to resume, as its key never reached the
/// pane, so a later tick presses it again.
pub(crate) fn resume_unanswered(db: &Connection, run: i64) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE run_dialog_screens SET answered = NULL WHERE run = ?1",
        [run],
    )
    .map(drop)
}

/// Starts the timeout of the dialog on `run`'s pane again, as a person can type there. Written at
/// most once a minute, since each write bumps the desk's revision.
pub(crate) fn dialog_watched(db: &Connection, run: i64) -> rusqlite::Result<()> {
    db.execute(
        &format!(
            "UPDATE run_dialog_screens SET moved = {NOW}
             WHERE run = ?1 AND julianday(moved) <= julianday('now', '-1 minute')"
        ),
        [run],
    )
    .map(drop)
}

/// Notes that nothing holds back the prompts of `run`.
pub(crate) fn dialog_gone(db: &Connection, run: i64) -> rusqlite::Result<()> {
    delete_any(db, "run_dialogs WHERE run = ?1", &[&run]).map(drop)
}

/// Forgets the waits of runs that ended or have no queued prompt left, so the desk stops asking.
pub(crate) fn dialogs_settled(db: &Connection) -> rusqlite::Result<()> {
    delete_any(
        db,
        "run_dialogs WHERE run NOT IN (SELECT runs.id FROM runs JOIN outbox
           ON outbox.task = runs.task AND outbox.state = 'queued' WHERE runs.ended IS NULL)",
        &[],
    )
    .map(drop)
}
