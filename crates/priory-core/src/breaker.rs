//! The circuit breaker (docs/daemon/waits.md#a-fix-that-fails-the-same-way): a loop that makes no
//! progress asks a person instead of waking the agent again, and leaves a `factory.loop.stopped`
//! record.

use crate::tools::Pick;
use crate::trace;
use priory_factory::factory::Factory;
use regex::Regex;
use rusqlite::{OptionalExtension, Transaction, params};
use serde_json::json;
use std::sync::LazyLock;

/// The options of every breaker's ask. An answer ends the streak, so each one buys one attempt.
pub(crate) const OPTIONS: [&str; 2] = ["try again", "stop"];

/// Why a loop that failed the same way twice recommends neither option. A wait recommends `try
/// again`, which only waits once more.
const REPEATED: Pick = Pick::Unsafe(
    "It failed the same way twice: another try spends a run on what failed, and stop ends the work",
);

/// What made the daemon stop a loop.
pub(crate) enum Loop<'a> {
    /// Two attempts failed with `signature`: at two commits, or in two gate runs.
    Repeated {
        reason: &'static str,
        signature: &'a [String],
        attempts: [&'a str; 2],
    },
    /// A gate waited `waited` seconds: for its pending checks (`ci-timeout`), or for its base
    /// branch to turn green (`red-base-timeout`).
    Waited { reason: &'a str, waited: u64 },
}

/// One ask a breaker puts on the desk for `task`, held by `run` when one is live.
pub(crate) struct Ask<'a> {
    pub task: i64,
    pub run: Option<i64>,
    /// The pull request the loop is about, which the ask links to.
    pub resource: Option<&'a str>,
    pub name: &'a str,
    pub question: &'a str,
    pub title: &'a str,
}

/// Stops the loop of `ask.task`: ends its gates, puts the ask on the desk, and records why.
pub(crate) fn stop(
    tx: &Transaction,
    factory: &Factory,
    ask: &Ask,
    stopped: Loop,
) -> rusqlite::Result<()> {
    let options = OPTIONS.map(str::to_owned);
    let pick = match stopped {
        Loop::Waited { .. } => Pick::Safe(OPTIONS[0]),
        Loop::Repeated { .. } => REPEATED,
    };
    let put = crate::tools::ask_person(
        tx,
        ask.task,
        ask.name,
        ask.question,
        &options,
        Some(ask.title),
        pick,
    )?;
    if let Some(id) = put {
        let link = ask.resource.and_then(crate::links::pull_request);
        crate::tools::store_links(tx, id, link.as_slice())?;
    }
    // The ask ends the streak: the fix after its answer starts a new one.
    tx.execute(
        "UPDATE red_heads SET counted = 0 WHERE task = ?1",
        [ask.task],
    )?;
    if let Some(run) = ask.run {
        tx.execute(
            "UPDATE asks SET run = ?2 WHERE name = ?1 AND answer IS NULL",
            params![ask.name, run],
        )?;
    }
    let fields = match stopped {
        Loop::Repeated {
            reason,
            signature,
            attempts,
        } => json!({
            "reason": reason,
            "ask": ask.name,
            "signature": signature,
            "attempts": attempts,
        }),
        Loop::Waited { reason, waited } => json!({
            "reason": reason,
            "ask": ask.name,
            "waited_s": waited,
        }),
    };
    trace::loop_stopped(tx, factory, ask.task, ask.run, fields)
}

/// What `priory gate` tells the agent after its run stopped a loop.
pub const STUCK: &str = "A person decides what comes next: end your turn now, and the answer comes as your next prompt.";

/// After `run` of `task` recorded the failed gate run `seq` with `exit` and `error`: when the
/// task's gate run before it failed the same way, and no stop came after that one, asks a person
/// and returns the line for the agent.
pub(crate) fn stuck(
    tx: &Transaction,
    factory: &Factory,
    task: i64,
    run: i64,
    seq: i64,
    exit: i32,
    error: &str,
) -> rusqlite::Result<Option<String>> {
    let before: Option<(i64, i64, Option<String>, String)> = tx
        .query_row(
            "SELECT seq, json_extract(event, '$.data.exit'), json_extract(event, '$.data.error'),
               json_extract(event, '$.data.commit')
             FROM trace WHERE type = 'factory.gate.ran'
               AND json_extract(event, '$.data.task') = ?1 AND seq < ?2
             ORDER BY seq DESC LIMIT 1",
            params![task.to_string(), seq],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .optional()?;
    let Some((at, before_exit, Some(before_error), before_commit)) = before else {
        return Ok(None);
    };
    if before_exit != i64::from(exit) || before_error != error {
        return Ok(None);
    }
    let stopped_since: bool = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM trace WHERE type = 'factory.loop.stopped'
           AND json_extract(event, '$.data.task') = ?1 AND seq > ?2)",
        params![task.to_string(), at],
        |row| row.get(0),
    )?;
    if stopped_since {
        return Ok(None);
    }
    let commit: String = tx.query_row(
        "SELECT json_extract(event, '$.data.commit') FROM trace WHERE seq = ?1",
        [seq],
        |row| row.get(0),
    )?;
    let signature = [format!("exit {exit}: {error}")];
    let name = format!("stuck-{task}-{seq}");
    let question = format!(
        "The gate failed twice in a row the same way, with {}. What should the worker do?",
        signature[0]
    );
    let title = format!("stuck: {}", signature[0]);
    let resource = crate::tools::pull_request(tx, task)?;
    let ask = Ask {
        task,
        run: Some(run),
        resource: resource.as_deref(),
        name: &name,
        question: &question,
        title: &title,
    };
    let stopped = Loop::Repeated {
        reason: "stuck",
        signature: &signature,
        attempts: [&before_commit, &commit],
    };
    stop(tx, factory, &ask, stopped)?;
    Ok(Some(format!(
        "the gate failed as its run before did, with {}. {STUCK}",
        signature[0]
    )))
}

/// An error marker as compilers, linters and test runners print it: `error:`, `error[E0425]:`,
/// `error TS2304:`, `npm ERR!`, a failed test's `FAILED` and a Rust panic's `panicked at`.
static MARKER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i:\berror(?:\[|:| [A-Za-z0-9_-]+:))|\bERR!|\bFAILED\b|\bpanicked at\b")
        .expect("the error marker compiles")
});

/// `line` trimmed and cut to `ERROR_LIMIT` characters when it holds an error marker. A passing
/// test's line, which ends in ` ok`, never counts, whatever its name says.
pub fn error_line(line: &str) -> Option<String> {
    let line = line.trim();
    if line.ends_with(" ok") || !MARKER.is_match(line) {
        return None;
    }
    Some(line.chars().take(ERROR_LIMIT).collect())
}

/// The longest error line a signature keeps, in characters.
pub const ERROR_LIMIT: usize = 200;

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn an_error_line_is_the_trimmed_line_that_names_an_error_cut_to_its_limit() {
        assert_eq!(
            error_line("  error[E0425]: cannot find value `x`  "),
            Some("error[E0425]: cannot find value `x`".to_owned())
        );
        assert_eq!(
            error_line("src/a.ts(3,1): error TS2304: Cannot find name 'x'."),
            Some("src/a.ts(3,1): error TS2304: Cannot find name 'x'.".to_owned())
        );
        assert_eq!(
            error_line("npm ERR! code 1"),
            Some("npm ERR! code 1".to_owned())
        );
        assert_eq!(error_line("test a ... ok"), None);
        assert_eq!(error_line("test errors::parse ... ok"), None);
        assert_eq!(error_line("2 errors found in the log"), None);
        assert_eq!(error_line("an_error_line was printed"), None);
        let long = format!("error: {}", "x".repeat(400));
        assert_eq!(error_line(&long).unwrap().chars().count(), ERROR_LIMIT);
    }

    fn first(log: &str) -> Option<String> {
        log.lines().find_map(error_line)
    }

    fn cargo_log(failing: &str) -> String {
        format!(
            "running 4 tests\n\
             test breaker::tests::an_error_line_is_trimmed ... ok\n\
             test check_errors::tests::error_lines_are_capped ... ok\n\
             test a::{failing} ... FAILED\n\
             test a::other ... ok\n\n\
             failures:\n\n\
             ---- a::{failing} stdout ----\n\
             thread 'a::{failing}' panicked at src/a.rs:3:5:\n\
             test result: FAILED. 3 passed; 1 failed\n"
        )
    }

    #[test]
    fn a_cargo_log_whose_passing_tests_name_errors_gives_its_failing_test_line() {
        assert_eq!(
            first(&cargo_log("parses")),
            Some("test a::parses ... FAILED".to_owned())
        );
    }

    #[test]
    fn two_runs_that_fail_different_tests_give_different_lines() {
        assert_ne!(first(&cargo_log("parses")), first(&cargo_log("prints")));
    }

    proptest! {
        #[test]
        fn an_error_line_of_any_text_is_trimmed_and_within_its_limit(text in any::<String>()) {
            if let Some(line) = error_line(&text) {
                prop_assert!(line.chars().count() <= ERROR_LIMIT);
                prop_assert_eq!(line.trim_start(), line.as_str());
            }
        }
    }
}
