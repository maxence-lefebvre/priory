//! The issues a batch's plan leaves to the other active tasks that hold them.

use super::{Plan, TAKEN, issue_key};
use rusqlite::{OptionalExtension, Transaction, params};

/// The oldest active task other than `planning` that holds `issue`, with its state.
fn holder(tx: &Transaction, issue: &str, planning: i64) -> rusqlite::Result<Option<(i64, String)>> {
    tx.query_row(TAKEN, params![issue, issue, planning], |row| {
        Ok((row.get(0)?, row.get(1)?))
    })
    .optional()
}

/// Why `plan` leaves out an issue of `issues` that an active task holds without listing it in
/// `held`, if it does.
pub(super) fn left_out(
    tx: &Transaction,
    plan: &Plan,
    issues: &[String],
    planning: i64,
) -> rusqlite::Result<Option<String>> {
    for issue in issues {
        let named = |other: &String| issue_key(other) == *issue;
        if plan.entries.iter().any(|entry| named(&entry.issue))
            || plan.close.iter().any(|close| named(&close.issue))
            || plan.held.iter().any(|held| named(&held.issue))
        {
            continue;
        }
        if let Some((other, state)) = holder(tx, issue, planning)? {
            return Ok(Some(format!(
                "issue {issue} of the batch is in no entry, no close and not in held; task {other} ({state}) holds it, so list it in held with task {other}"
            )));
        }
    }
    Ok(None)
}

/// Why an issue of `plan`'s `held` is not held by the task it names, if one is not.
pub(super) fn refused(
    tx: &Transaction,
    plan: &Plan,
    planning: i64,
) -> rusqlite::Result<Option<String>> {
    for held in &plan.held {
        let issue = issue_key(&held.issue);
        match holder(tx, &issue, planning)? {
            None => {
                return Ok(Some(format!(
                    "{issue} is in held, but no active task holds it; put it in an entry or a close"
                )));
            }
            Some((other, state)) if other != held.task => {
                return Ok(Some(format!(
                    "{issue} is held by task {other} ({state}), not task {}",
                    held.task
                )));
            }
            Some(_) => {}
        }
    }
    Ok(None)
}

/// The go ask's lines for `plan`'s held issues, each with its task and that task's state now.
pub(super) fn listed(tx: &Transaction, plan: &Plan) -> rusqlite::Result<String> {
    if plan.held.is_empty() {
        return Ok(String::new());
    }
    let mut text = "\n\nHeld by other tasks:\n".to_owned();
    for held in &plan.held {
        let state: Option<String> = tx
            .query_row(
                "SELECT state FROM tasks WHERE id = ?1",
                [held.task],
                |row| row.get(0),
            )
            .optional()?;
        text.push_str(&format!(
            "\n- {}: task {} ({})",
            issue_key(&held.issue),
            held.task,
            state.as_deref().unwrap_or("gone")
        ));
    }
    Ok(text)
}

/// A note naming each held issue of `plan` that no active task holds any more, if any.
pub(super) fn ended(
    tx: &Transaction,
    plan: &Plan,
    planning: i64,
) -> rusqlite::Result<Option<String>> {
    let mut notes = Vec::new();
    for held in &plan.held {
        let issue = issue_key(&held.issue);
        if holder(tx, &issue, planning)?.is_none() {
            notes.push(format!(
                "{issue} is in no task: task {} ended since the plan",
                held.task
            ));
        }
    }
    Ok((!notes.is_empty()).then(|| notes.join("\n")))
}
