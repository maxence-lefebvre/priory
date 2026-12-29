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
    let found = tx
        .query_row(
            "SELECT task, answer, answered_by, withdrawn FROM asks WHERE id = ?1",
            [ask],
            |row| {
                Ok((
                    row.get::<_, Option<i64>>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, Option<i64>>(3)?.is_some(),
                ))
            },
        )
        .optional()?;
    let refused = |why: String| Ok((Err(why), None));
    let task = match found {
        None => return refused(format!("there is no ask {ask}")),
        Some((_, _, _, true)) => return refused(format!("ask {ask} was withdrawn")),
        Some((_, None, _, _)) => {
            return refused(format!("ask {ask} is open: answer it with priory answer"));
        }
        Some((_, Some(_), by, _)) if by.as_deref() != Some(AUTO) => {
            let by = by.unwrap_or_else(|| "a person".to_owned());
            return refused(format!(
                "ask {ask} was answered by {by}, not auto: only an auto answer can be overturned"
            ));
        }
        Some((None, ..)) => return refused(format!("ask {ask} belongs to no task")),
        Some((Some(task), ..)) => task,
    };
    let again: bool = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM trace WHERE type = 'factory.ask.overturned'
           AND json_extract(event, '$.data.ask') = CAST(?1 AS TEXT))",
        [ask],
        |row| row.get(0),
    )?;
    if again {
        return refused(format!("ask {ask} is already overturned"));
    }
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
