use crate::trace::Trace;
use priory_factory::factory::{Effect, Harness};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::Value;

/// The seconds before each carry-on prompt after an error that passes by itself. One more error
/// in a row blocks the task.
const WAITS: [i64; 3] = [30, 120, 480];

/// What the daemon does about an API error that ended a turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// It passes by itself: a cut stream, an overloaded or failing server, a network fault.
    Passing,
    /// Claude's usage or rate limit.
    Limit,
    /// Only a person can fix it: a login, an account, billing, or a request the API refuses.
    Person,
}

/// The kind of the `error` Claude Code's `StopFailure` hook names. A value it adds later passes,
/// since the count of tries bounds a wrong guess.
pub fn kind(error: &str) -> Kind {
    match error {
        "rate_limit" => Kind::Limit,
        "authentication_failed"
        | "oauth_org_not_allowed"
        | "account_on_hold"
        | "billing_error"
        | "cloud_credential_error"
        | "invalid_request"
        | "model_not_found" => Kind::Person,
        _ => Kind::Passing,
    }
}

/// The error of a `StopFailure` hook's input that ended the main agent's turn: `None` for a
/// subagent's, which leaves the turn going. The error is its letters, digits and `_`, at most 40,
/// and `unknown` when it names none.
pub fn failure(input: &Value) -> Option<String> {
    if input["agent_id"].as_str().is_some_and(|id| !id.is_empty()) {
        return None;
    }
    let error: String = input["error"]
        .as_str()
        .unwrap_or_default()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
        .take(40)
        .collect();
    Some(match error.is_empty() {
        true => "unknown".to_owned(),
        false => error,
    })
}

/// What a person reads about an error only a person can fix, and what to do.
fn cause(error: &str) -> (&'static str, &'static str) {
    match error {
        "authentication_failed" => (
            "Claude's login ended or was refused",
            "Log in again on the runner",
        ),
        "oauth_org_not_allowed" => (
            "Claude's login belongs to an organization that may not use Claude Code",
            "Log in with another account on the runner",
        ),
        "account_on_hold" => (
            "the Claude account is on hold",
            "Clear the hold on the account",
        ),
        "billing_error" => (
            "Claude refused the request over billing",
            "Fix the account's billing",
        ),
        "cloud_credential_error" => (
            "the cloud provider's credentials failed",
            "Renew the credentials on the runner",
        ),
        "model_not_found" => ("the API knows no such model", "Check the agent's model"),
        _ => ("the API refused the request", "Read the run's transcript"),
    }
}

/// The prompt that tells the agent its last response was cut, and to carry on.
fn carry_on(error: &str) -> String {
    format!(
        "Priory: an API error ({error}) cut your last response, so it may be incomplete. Check what your last calls did, then carry on."
    )
}

/// Settles the turn of `run` that an API error ended, at its `StopFailure`. `None` when the turn
/// already sent its result, ask or wait, or is a debate's or a cloud session's, so it settles as
/// a `Stop`. Otherwise the error passes, waits for a usage cap, or blocks the task, and the inner
/// value is the tmux session to kill.
pub(crate) fn ended(
    tx: &Transaction,
    trace: &Trace,
    session: &str,
    error: &str,
) -> rusqlite::Result<Option<Option<String>>> {
    let Some(run) = crate::tools::live_run(tx, session)? else {
        return Ok(None);
    };
    let settled: bool = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM results WHERE run = ?1)
           OR EXISTS (SELECT 1 FROM asks WHERE run = ?1 AND answer IS NULL AND withdrawn IS NULL)
           OR EXISTS (SELECT 1 FROM waits WHERE run = ?1 AND fired IS NULL AND withdrawn IS NULL)",
        [run.id],
        |row| row.get(0),
    )?;
    if settled || run.debate.is_some() || crate::cloud::is_cloud_run(tx, run.id)? {
        return Ok(None);
    }
    let count: i64 = tx.query_row(
        "INSERT INTO api_errors (task, run, error) VALUES (?1, ?2, ?3)
         ON CONFLICT (task) DO UPDATE SET run = excluded.run, error = excluded.error,
           count = count + 1, retry_at = NULL, blocks = NULL
         RETURNING count",
        params![run.task, run.id, error],
        |row| row.get(0),
    )?;
    let factory = trace.factory;
    let at = factory
        .workflows
        .get(&run.workflow)
        .and_then(|flow| flow.value.step(&run.step));
    let harness = run
        .agent
        .as_deref()
        .and_then(|agent| factory.agents.get(agent))
        .map(|agent| &agent.value.harness);
    let kind = kind(error);
    let tries = count.unsigned_abs() as usize;
    let blocks = if at
        .is_some_and(|at| at.effect == Effect::Irreversible && at.autonomous.is_none())
    {
        Some(format!(
            "run {} stopped on an API error ({error}) at irreversible step {}. Priory never retries an irreversible step by itself: check what the run did, then resume the task",
            run.id, run.step
        ))
    } else if kind == Kind::Person {
        let (what, fix) = cause(error);
        let account = crate::state::session_account(tx, session)?;
        let on = match account.as_str() {
            crate::plan_usage::accounts::MAIN => String::new(),
            name => format!(" on account {name}"),
        };
        Some(format!(
            "run {}{on} stopped on an API error: {what} ({error}). {fix}, then resume the task",
            run.id
        ))
    } else if tries > WAITS.len() {
        let what = match kind {
            Kind::Limit => "Claude's usage limit",
            _ => "an API error",
        };
        Some(format!(
            "{what} ({error}) cut run {} {count} times in a row. Resume the task to try again",
            run.id
        ))
    } else {
        None
    };
    if let Some(reason) = blocks {
        tx.execute(
            "UPDATE api_errors SET blocks = ?2 WHERE task = ?1",
            params![run.task, reason],
        )?;
        return Ok(Some(None));
    }
    // A usage limit the daemon can see waits as a new run waits for its usage cap.
    let limited = kind == Kind::Limit
        && matches!(harness, Some(Harness::ClaudeCode | Harness::ClaudeCloud))
        && {
            let account = crate::state::session_account(tx, session)?;
            crate::plan_usage::pick::Usage::of(factory)
                .choose(crate::plan_usage::pick::Wanted::Session(&account))
                .is_err()
        };
    if limited {
        return crate::tools::rest(tx, trace, run.id, "capped", &carry_on(error))
            .map(|tmux| Some(Some(tmux)));
    }
    let queued: bool = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM outbox WHERE task = ?1 AND state = 'queued' AND compact = 0)",
        [run.task],
        |row| row.get(0),
    )?;
    // A prompt already waits, so the carry-on joins it now rather than after it.
    if queued {
        crate::tools::steps::wake(tx, run.task, &carry_on(error))?;
        return Ok(Some(None));
    }
    tx.execute(
        "UPDATE api_errors SET retry_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now', ?2) WHERE task = ?1",
        params![run.task, format!("+{} seconds", WAITS[tries - 1])],
    )?;
    Ok(Some(None))
}

/// Forgets the API errors of the task of `run`, whose turn ended well.
pub(crate) fn cleared(tx: &Transaction, run: i64) -> rusqlite::Result<()> {
    tx.execute(
        "DELETE FROM api_errors WHERE task = (SELECT task FROM runs WHERE id = ?1)",
        [run],
    )
    .map(drop)
}

/// Blocks each task whose API error needs a person, then queues the carry-on prompt of each live,
/// idle run whose wait passed and that no other prompt reached meanwhile. Returns the tmux sessions
/// to kill.
pub(crate) fn tick(db: &mut Connection, trace: &Trace) -> rusqlite::Result<Vec<String>> {
    let blocked: Vec<(i64, String, String)> = db
        .prepare(
            "SELECT api_errors.task, api_errors.blocks, runs.tmux FROM api_errors
             JOIN runs ON runs.id = api_errors.run
             WHERE api_errors.blocks IS NOT NULL AND runs.ended IS NULL",
        )?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut kills = Vec::new();
    for (task, reason, tmux) in blocked {
        // Committed first, so a crash before the kill leaves an ended run, not a lost one.
        crate::state::block(db, trace, task, "api-error", &reason)?;
        db.execute("DELETE FROM api_errors WHERE task = ?1", [task])?;
        kills.push(tmux);
    }
    crate::state::read_first(db, |tx| {
        let due: Vec<(i64, String)> = tx
            .prepare(
                "SELECT api_errors.task, api_errors.error FROM api_errors
                 JOIN runs ON runs.id = api_errors.run
                 WHERE api_errors.retry_at <= strftime('%Y-%m-%dT%H:%M:%SZ', 'now')
                 AND api_errors.blocks IS NULL AND runs.ended IS NULL AND runs.idle = 1
                 AND NOT EXISTS (SELECT 1 FROM outbox WHERE outbox.task = api_errors.task
                   AND outbox.state IN ('queued', 'attempted', 'uncertain'))",
            )?
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        for (task, error) in due {
            crate::tools::steps::wake(tx, task, &carry_on(&error))?;
            tx.execute(
                "UPDATE api_errors SET retry_at = NULL WHERE task = ?1",
                [task],
            )?;
        }
        Ok(())
    })?;
    Ok(kills)
}

/// The API error that ended the last turn of `run`, as its transcript shows it, for a stall
/// report: a Claude Code that sends no `StopFailure` leaves only this sign.
pub(crate) fn in_transcript(db: &Connection, run: i64) -> rusqlite::Result<Option<String>> {
    let path: Option<String> = db
        .query_row("SELECT transcript FROM runs WHERE id = ?1", [run], |row| {
            row.get(0)
        })
        .optional()?
        .flatten();
    Ok(path.and_then(|path| priory_runtime::transcript::api_error(std::path::Path::new(&path))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use serde_json::json;

    #[test]
    fn a_subagent_s_error_ends_no_turn_and_the_main_agent_s_names_its_kind() {
        assert_eq!(
            failure(&json!({"error": "server_error", "agent_id": "a1"})),
            None
        );
        let main = failure(&json!({"error": "rate_limit", "agent_id": ""})).unwrap();
        assert_eq!((main.as_str(), kind(&main)), ("rate_limit", Kind::Limit));
        assert_eq!(failure(&json!({})).as_deref(), Some("unknown"));
        assert_eq!(kind("billing_error"), Kind::Person);
        assert_eq!(kind("max_output_tokens"), Kind::Passing);
    }

    proptest! {
        #[test]
        fn any_hook_input_gives_a_short_plain_error_or_none(
            error in proptest::option::of(".{0,80}"),
            agent in proptest::option::of("[a-z0-9]{0,4}"),
            extra in proptest::collection::vec((".{0,8}", ".{0,8}"), 0..4),
        ) {
            let mut input = json!({});
            for (key, value) in extra {
                input[format!("x{key}")] = json!(value);
            }
            if let Some(error) = &error {
                input["error"] = json!(error);
            }
            if let Some(agent) = &agent {
                input["agent_id"] = json!(agent);
            }
            match failure(&input) {
                None => prop_assert!(agent.is_some_and(|agent| !agent.is_empty())),
                Some(error) => {
                    prop_assert!(!error.is_empty() && error.len() <= 40);
                    prop_assert!(error.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'));
                }
            }
        }
    }
}
