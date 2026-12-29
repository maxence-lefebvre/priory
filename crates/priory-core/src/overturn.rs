//! `priory overturn ASK TEXT`: a person says the daemon's auto answer to an ask was wrong. The
//! trace keeps one record per ask, and the task's agent hears the text as `priory say` sends it.

use crate::tools::{self, AUTO, Act};
use crate::trace::{self, Trace};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior};

/// `{"overturn": ASK, "text": TEXT}`, as `priory overturn` sends it on the socket.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Line {
    pub overturn: i64,
    pub text: String,
}

/// Records the overturn of an auto-answered ask and says its text to the ask's task, or says why
/// not. Returns the reply and a tmux session to kill.
pub(crate) fn apply(
    db: &mut Connection,
    line: &Line,
    trace: &Trace,
) -> rusqlite::Result<(Result<String, String>, Option<String>)> {
    let ask = line.overturn;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if let Some(why) = refusal(&tx, ask, &trace.factory.workflows)? {
        return Ok((Err(why), None));
    }
    let task: i64 = tx.query_row("SELECT task FROM asks WHERE id = ?1", [ask], |row| {
        row.get(0)
    })?;
    trace::overturned(&tx, trace, ask, &line.text)?;
    let say = Act {
        act: "say".to_owned(),
        task,
        step: None,
        hold: None,
        text: Some(line.text.clone()),
        pull_request: None,
        resume: false,
        expected: None,
        now: false,
        prompt: None,
        say: None,
    };
    let (said, kill) = tools::act_in_tx(&tx, &say, trace)?;
    let said = said.map(|said| format!("ask {ask} overturned: {said}"));
    if said.is_ok() {
        tx.commit()?;
    }
    Ok((said, kill))
}

/// Why `priory overturn ASK` would refuse now, or none when it would take it: only an auto answer
/// of a task that can still hear it, once. History shows the same sentence on each answer.
pub(crate) fn refusal(
    db: &Connection,
    ask: i64,
    workflows: &crate::handover::Workflows,
) -> rusqlite::Result<Option<String>> {
    let found = db
        .query_row(
            "SELECT asks.task, asks.answer IS NOT NULL, asks.answered_by,
               asks.withdrawn IS NOT NULL, tasks.state,
               EXISTS (SELECT 1 FROM trace WHERE type = 'factory.ask.overturned'
                 AND json_extract(event, '$.data.ask') = CAST(asks.id AS TEXT))
             FROM asks LEFT JOIN tasks ON tasks.id = asks.task WHERE asks.id = ?1",
            [ask],
            |row| {
                Ok((
                    row.get::<_, Option<i64>>(0)?,
                    row.get::<_, bool>(1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, bool>(3)?,
                    row.get::<_, Option<String>>(4)?,
                    row.get::<_, bool>(5)?,
                ))
            },
        )
        .optional()?;
    let Some((task, answered, by, withdrawn, state, again)) = found else {
        return Ok(Some(format!("there is no ask {ask}")));
    };
    let why = match (task, state.as_deref()) {
        _ if withdrawn => format!("ask {ask} was withdrawn"),
        _ if !answered => format!("ask {ask} is open: answer it with priory answer"),
        _ if by.as_deref() != Some(AUTO) => {
            let by = by.unwrap_or_else(|| "a person".to_owned());
            format!(
                "ask {ask} was answered by {by}, not auto: only an auto answer can be overturned"
            )
        }
        (None, _) => format!("ask {ask} belongs to no task"),
        _ if again => format!("ask {ask} is already overturned"),
        (Some(task), Some(state @ ("failed" | "dropped"))) => format!("task {task} is {state}"),
        (Some(task), Some("done")) => return tools::done_say_refusal(db, workflows, task),
        _ => return Ok(None),
    };
    Ok(Some(why))
}
