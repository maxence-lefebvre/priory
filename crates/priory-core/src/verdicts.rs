//! Comment verdicts: a person's review comment that says a task's work was wrong labels the step
//! that wrote the commented commit `commented-wrong`. Code decides from what the task records, as
//! `docs/daemon/verdicts.md` explains.

use crate::label::COMMENTED_WRONG;
use crate::trace::{self, Trace};
use rusqlite::{OptionalExtension, Transaction, params};
use serde_json::{Value, json};

/// The most characters of a comment a verdict keeps as its `reason`.
const REASON: usize = 500;
/// The associations with write access, as the comment triggers read them.
const WRITERS: [&str; 3] = ["OWNER", "MEMBER", "COLLABORATOR"];

/// Whether a comment's event `data` may give a verdict: not an agent's or a bot's, and written by
/// someone with write access.
fn counts(data: &Value) -> bool {
    let bot = |field: &str| {
        data[field]
            .as_str()
            .is_some_and(|login| login.ends_with("[bot]"))
    };
    data["agent"] != true
        && data["bot"] != true
        && !bot("actor")
        && !bot("author")
        && data["association"]
            .as_str()
            .is_some_and(|association| WRITERS.contains(&association))
}

/// The commit a comment was written on: a review's `commit`, else the head its pull request had.
fn commented(data: &Value) -> Option<&str> {
    data["commit"]
        .as_str()
        .or_else(|| data["head_sha"].as_str())
        .filter(|commit| !commit.is_empty())
}

/// The `factory.step.ended` record of the model step that the comment on `commit` judges, with how
/// it was found: the last result of `task` that named `commit`, else the last that named a commit
/// before the comment. `None` leaves the step that graded the task.
fn judged(
    tx: &Transaction,
    task: i64,
    commit: Option<&str>,
    happened: &str,
) -> rusqlite::Result<Option<(String, &'static str)>> {
    let run_of = |sql: &str, value: &str| {
        tx.query_row(sql, params![task, value], |row| row.get::<_, i64>(0))
            .optional()
    };
    let named = match commit {
        Some(commit) => run_of(
            "SELECT run FROM results WHERE task = ?1 AND commit_sha = ?2 ORDER BY run DESC LIMIT 1",
            commit,
        )?
        .map(|run| (run, "commit")),
        None => None,
    };
    let found = match named {
        Some(found) => Some(found),
        None => run_of(
            "SELECT run FROM results WHERE task = ?1 AND commit_sha IS NOT NULL
             AND julianday(created) <= julianday(?2) ORDER BY run DESC LIMIT 1",
            happened,
        )?
        .map(|run| (run, "earlier-commit")),
    };
    let Some((run, by)) = found else {
        return Ok(None);
    };
    let event = tx
        .query_row(
            "SELECT id FROM trace WHERE type = 'factory.step.ended'
             AND json_extract(event, '$.data.task') = ?1 AND json_extract(event, '$.data.run') = ?2
             ORDER BY seq DESC LIMIT 1",
            params![task.to_string(), run.to_string()],
            |row| row.get::<_, String>(0),
        )
        .optional()?;
    Ok(event.map(|event| (event, by)))
}

/// Labels `task` `commented-wrong` by the comment whose event is `data`, such as a review that
/// requests changes, once per comment, when the comment counts.
pub(crate) fn verdict(
    tx: &Transaction,
    trace: &Trace,
    task: i64,
    data: &Value,
) -> rusqlite::Result<()> {
    let (Some(url), Some(happened)) = (data["url"].as_str(), data["time"].as_str()) else {
        return Ok(());
    };
    if !trace.factory.comment_verdicts() || !counts(data) {
        return Ok(());
    }
    let secrets = crate::screen::secrets(&trace.factory.secret_envs());
    let body: String = data["body"]
        .as_str()
        .unwrap_or_default()
        .chars()
        .take(REASON)
        .collect();
    let reason = crate::screen::redact(&body, &secrets, None)
        .map_or_else(|| "[redacted]".to_owned(), |(text, _)| text);
    let mut extra = json!({ "reason": reason, "judged_by": "grade" });
    if let Some((event, by)) = judged(tx, task, commented(data), happened)? {
        extra["step_event"] = json!(event);
        extra["judged_by"] = json!(by);
    }
    trace::labeled_with(tx, trace, task, COMMENTED_WRONG, url, Some(happened), extra)
}

/// The verdicts that run `run`'s result gives `task`'s sorted feedback: each item it sorted
/// `trivial`, and each `persons-call` whose answer this result is the first to follow, when it
/// names another commit than the comment's. The person's own comment needs no ask: the result
/// follows the comment. An item sorted `nothing-to-do`, or a `persons-call` that left the commit,
/// is discussion.
pub(crate) fn settled(
    tx: &Transaction,
    trace: &Trace,
    task: i64,
    run: i64,
) -> rusqlite::Result<()> {
    if !trace.factory.comment_verdicts() {
        return Ok(());
    }
    let commit: Option<String> = tx
        .query_row(
            "SELECT commit_sha FROM results WHERE run = ?1",
            [run],
            |row| row.get(0),
        )
        .optional()?
        .flatten();
    let items: Vec<(String, String, i64, String)> = tx
        .prepare(
            "SELECT feedback_triage.class, feedback_triage.item, feedback_triage.run, inbox.data
             FROM feedback_triage JOIN inbox ON inbox.seq = (SELECT max(seq) FROM inbox
               WHERE inbox.task = feedback_triage.task
               AND json_extract(inbox.data, '$.url') = feedback_triage.item)
             WHERE feedback_triage.task = ?1 AND feedback_triage.class != 'nothing-to-do'",
        )?
        .query_map([task], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    for (class, item, sorted, data) in items {
        let data: Value = serde_json::from_str(&data).unwrap_or(Value::Null);
        let wrong = match class.as_str() {
            "trivial" => sorted == run,
            _ => {
                let changed = commit
                    .as_deref()
                    .is_some_and(|commit| commented(&data).is_some_and(|at| at != commit));
                let since = match data["own"] == true {
                    true => data["time"].as_str().map(str::to_owned),
                    false => answered(tx, task, &item)?,
                };
                changed && since.is_some_and(|since| first_after(tx, task, &since) == Ok(Some(run)))
            }
        };
        if wrong {
            verdict(tx, trace, task, &data)?;
        }
    }
    Ok(())
}

/// When a person first answered an ask of `task` that names the feedback item `url`.
fn answered(tx: &Transaction, task: i64, url: &str) -> rusqlite::Result<Option<String>> {
    tx.query_row(
        "SELECT min(answered) FROM asks WHERE task = ?1 AND answered IS NOT NULL
         AND withdrawn IS NULL
         AND instr(question || ' ' || coalesce(title, '') || ' ' || coalesce(text, ''), ?2) > 0",
        params![task, url],
        |row| row.get(0),
    )
}

/// The run of `task`'s first result after `since`.
fn first_after(tx: &Transaction, task: i64, since: &str) -> rusqlite::Result<Option<i64>> {
    tx.query_row(
        "SELECT min(run) FROM results WHERE task = ?1 AND julianday(created) > julianday(?2)",
        params![task, since],
        |row| row.get(0),
    )
}

#[cfg(test)]
mod tests;
