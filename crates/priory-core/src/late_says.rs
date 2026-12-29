//! A say to a done task whose pull request no event named yet, as when the intake has not polled
//! since the agent opened it: the daemon keeps it until one does (docs/daemon/desk.md#say).

use crate::tools::{OWNS_NONE, SAYS, open_pull_request, say_or_hold, say_reopens};
use crate::trace::Trace;
use rusqlite::{OptionalExtension, Transaction, params};

/// How long a say waits for its pull request after the task's newest result: ten intake polls.
const WAIT: &str = "+10 minutes";

/// As `say_reopens`, but keeps `text` when the done `task` owns no pull request yet and its newest
/// result, under `WAIT` old, named a commit or came from a step that may push.
pub(crate) fn say(
    tx: &Transaction,
    trace: &Trace,
    task: i64,
    text: &str,
    wanted: Option<&str>,
) -> rusqlite::Result<Result<String, String>> {
    let until = match wanted {
        None => awaited(tx, &trace.factory.workflows, task)?,
        Some(_) => None,
    };
    let Some(until) = until else {
        return say_reopens(tx, trace, task, text, wanted);
    };
    tx.execute(
        "INSERT INTO late_says (task, text, until) VALUES (?1, ?2, ?3)",
        params![task, text, until],
    )?;
    Ok(Ok(format!(
        "task {task} is done and no event named its pull request yet: the say is kept until {until}, and sent once one does"
    )))
}

/// Until when the done `task` may still learn of a pull request, when it owns none yet.
pub(crate) fn awaited(
    tx: &rusqlite::Connection,
    workflows: &crate::handover::Workflows,
    task: i64,
) -> rusqlite::Result<Option<String>> {
    if open_pull_request(tx, task, None)? != Err(OWNS_NONE.to_owned()) {
        return Ok(None);
    }
    let newest: Option<(String, String, bool, String)> = tx
        .query_row(
            "SELECT tasks.workflow, results.step, results.commit_sha IS NOT NULL,
               strftime('%Y-%m-%dT%H:%M:%SZ', results.created, ?2)
             FROM results JOIN tasks ON tasks.id = results.task
             WHERE results.task = ?1 AND julianday(results.created, ?2) > julianday('now')
             ORDER BY results.run DESC LIMIT 1",
            params![task, WAIT],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .optional()?;
    Ok(newest
        .filter(|(workflow, step, commit, _)| {
            *commit || crate::adopt::pushes_in(workflows, workflow, step)
        })
        .map(|(.., until)| until))
}

/// Sends each kept say once its task owns an open pull request or is active again, and refuses
/// it, with a note to the person, once its pull request merged or closed, its task failed, or its
/// wait ran out.
pub(crate) fn tick(db: &rusqlite::Connection, trace: &Trace) -> rusqlite::Result<()> {
    crate::state::read_first(db, |tx| {
        let kept: Vec<(i64, i64, String, String, bool)> = tx
            .prepare(
                "SELECT id, task, text, until, julianday(until) <= julianday('now')
                 FROM late_says WHERE ended IS NULL ORDER BY id",
            )?
            .query_map([], |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ))
            })?
            .collect::<rusqlite::Result<_>>()?;
        for (id, task, text, until, late) in kept {
            let state: String =
                tx.query_row("SELECT state FROM tasks WHERE id = ?1", [task], |row| {
                    row.get(0)
                })?;
            let reply = match state.as_str() {
                "done" => match open_pull_request(tx, task, None)? {
                    Err(why) if why == OWNS_NONE && !late => continue,
                    Err(why) if why == OWNS_NONE => Err(format!(
                        "task {task} is done and {why}: no event named one by {until}"
                    )),
                    _ => say_reopens(tx, trace, task, &text, None)?,
                },
                _ => say_or_hold(
                    tx,
                    task,
                    &text,
                    &state,
                    &trace.factory.workflows,
                    crate::tools::Speaker::Person,
                )?,
            };
            end(tx, trace, id, task, &text, reply)?;
        }
        Ok(())
    })
}

/// Records how the kept say `id` ended, and tells the person of a refusal.
pub(crate) fn end(
    tx: &Transaction,
    trace: &Trace,
    id: i64,
    task: i64,
    text: &str,
    reply: Result<String, String>,
) -> rusqlite::Result<()> {
    let (ended_as, line) = match &reply {
        Ok(line) => ("sent", line),
        Err(why) => ("refused", why),
    };
    let now: String = tx.query_row(
        "UPDATE late_says SET ended = strftime('%Y-%m-%dT%H:%M:%SZ', 'now'), ended_as = ?2,
           reply = ?3 WHERE id = ?1 RETURNING ended",
        params![id, ended_as, line],
        |row| row.get(0),
    )?;
    let Err(why) = reply else {
        return Ok(());
    };
    unsent(tx, trace, task, &why, text, &now)
}

/// Tells the person that their say `text` to `task` was not sent, and `why`, at `now`.
pub(crate) fn unsent(
    tx: &Transaction,
    trace: &Trace,
    task: i64,
    why: &str,
    text: &str,
    now: &str,
) -> rusqlite::Result<()> {
    let (title, body) = match text.strip_prefix(crate::tools::ANSWER) {
        Some(_) => (
            format!("Your answer to task {task} was not sent"),
            format!("{why}. You gave: {text}"),
        ),
        None => (
            format!("Your say to task {task} was not sent"),
            format!(
                "{why}. You said: {}",
                text.strip_prefix(SAYS).unwrap_or(text)
            ),
        ),
    };
    crate::notes::post(tx, task, &title, Some(&body), trace.runner.as_deref(), now).map(drop)
}
