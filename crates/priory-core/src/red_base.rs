//! A done gate whose red checks its base branch fails too waits for the base to turn green,
//! instead of waking the agent for a fix it cannot make (docs/daemon/waits.md#a-red-base-branch).

use priory_factory::factory::Factory;
use priory_intake::intake::BRANCH_CHECKS;
use rusqlite::{OptionalExtension, Transaction, params};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// What the base branch says about a gate's red checks.
pub(crate) enum Base {
    /// The base fails these checks or has not passed them yet, so the gate waits for it.
    Red(BTreeSet<String>),
    /// The gate waited, and the base passed each check it waits on: at the tip `sha`, as the inbox
    /// entry `seq` says.
    Green { sha: String, seq: i64 },
    /// The pull request fails a check of its own, or nothing is known of the base.
    Unshared,
}

/// The newest snapshot of the checks at the tip of `branch` in `repo`.
struct Tip {
    seq: i64,
    sha: String,
    red: BTreeSet<String>,
    passed: BTreeSet<String>,
    /// The first error line of each red check that has one.
    errors: BTreeMap<String, String>,
}

fn tip(tx: &Transaction, repo: &str, branch: &str) -> rusqlite::Result<Option<Tip>> {
    let found: Option<(i64, String)> = tx
        .query_row(
            "SELECT seq, data FROM inbox WHERE type = ?1 AND json_extract(data, '$.repo') = ?2
               AND json_extract(data, '$.branch') = ?3 ORDER BY seq DESC LIMIT 1",
            params![BRANCH_CHECKS, repo, branch],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    Ok(found.map(|(seq, data)| {
        let data: Value = serde_json::from_str(&data).unwrap_or_default();
        Tip {
            seq,
            sha: data["head_sha"].as_str().unwrap_or_default().to_owned(),
            red: names(&data["red"]),
            passed: names(&data["passed"]),
            errors: serde_json::from_value(data["errors"].clone()).unwrap_or_default(),
        }
    }))
}

fn names(list: &Value) -> BTreeSet<String> {
    list.as_array()
        .into_iter()
        .flatten()
        .filter_map(|name| name.as_str().map(str::to_owned))
        .collect()
}

/// Judges the gate `wait`, whose pull request into `branch` of `repo` fails the checks `red`, each
/// with its error line when the intake read one, against the base's newest checks.
pub(crate) fn judge(
    tx: &Transaction,
    wait: i64,
    repo: &str,
    branch: &str,
    red: &BTreeMap<String, Option<String>>,
) -> rusqlite::Result<Base> {
    let parked: Option<String> = tx
        .query_row(
            "SELECT checks FROM parked_gates WHERE wait = ?1",
            [wait],
            |row| row.get(0),
        )
        .optional()?;
    let Some(tip) = tip(tx, repo, branch)? else {
        return Ok(Base::Unshared);
    };
    if red.is_empty() {
        return Ok(Base::Unshared);
    }
    // A check the base fails with another error line fails differently on the pull request, as
    // when the pull request fixes the base and breaks something else: the agent's to fix.
    let shared = |(name, line): (&String, &Option<String>)| {
        tip.red.contains(name)
            && match (line, tip.errors.get(name)) {
                (Some(line), Some(base)) => line == base,
                _ => true,
            }
    };
    let checks: BTreeSet<String> = red.keys().cloned().collect();
    let Some(parked) = parked else {
        return Ok(match red.iter().all(shared) {
            true => Base::Red(checks),
            false => Base::Unshared,
        });
    };
    let parked = names(&serde_json::from_str(&parked).unwrap_or_default());
    // A check that fails on the pull request only is the agent's to fix.
    if !red
        .iter()
        .all(|check| parked.contains(check.0) || shared(check))
    {
        return Ok(Base::Unshared);
    }
    // A check with no run yet at the tip, such as a job that `needs` another, is not green.
    Ok(match checks.is_subset(&tip.passed) {
        false => Base::Red(checks),
        true => Base::Green {
            sha: tip.sha,
            seq: tip.seq,
        },
    })
}

/// Keeps `task`'s gate `wait` open until `branch` of `repo` passes the checks `shared`, and says
/// so in the task's reason.
pub(crate) fn park(
    tx: &Transaction,
    wait: i64,
    task: i64,
    repo: &str,
    branch: &str,
    shared: &BTreeSet<String>,
) -> rusqlite::Result<()> {
    let checks = serde_json::to_string(shared).expect("names serialize");
    tx.execute(
        "INSERT INTO parked_gates (wait, repo, branch, checks) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT (wait) DO UPDATE SET checks = excluded.checks
           WHERE checks IS NOT excluded.checks",
        params![wait, repo, branch, checks],
    )?;
    let names: Vec<&str> = shared.iter().map(String::as_str).collect();
    let reason = format!(
        "waits for {branch} of {repo} to turn green: {} fail there too",
        names.join(", ")
    );
    crate::state::set_reason(tx, task, &reason)?;
    Ok(())
}

/// The line that wakes a gate whose base turned green at `sha`.
pub(crate) fn green_line(wait: i64, repo: &str, branch: &str, sha: &str) -> String {
    let short: String = sha.chars().take(7).collect();
    format!(
        "wait {wait} fired: {branch} of {repo} is green again at {short}. Merge origin/{branch} into \
         your branch (no rebase), push, and send your result again with the new commit"
    )
}

/// Judges again each open gate that waits on the base branch the snapshot `data` is about.
/// Returns the tmux sessions to kill.
pub(crate) fn moved(
    tx: &Transaction,
    data: &Value,
    factory: &Factory,
) -> rusqlite::Result<Vec<String>> {
    let gates = tx
        .prepare(
            "SELECT parked_gates.wait FROM parked_gates
             JOIN waits ON waits.id = parked_gates.wait JOIN tasks ON tasks.id = waits.task
             WHERE parked_gates.repo = ?1 AND parked_gates.branch = ?2
               AND waits.fired IS NULL AND waits.withdrawn IS NULL
               AND tasks.state NOT IN ('done', 'failed', 'dropped')
             ORDER BY parked_gates.wait",
        )?
        .query_map(
            params![data["repo"].as_str(), data["branch"].as_str()],
            |row| row.get::<_, i64>(0),
        )?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut kill = Vec::new();
    for wait in gates {
        kill.extend(crate::tools::judge(tx, wait, factory)?.1);
    }
    Ok(kill)
}

/// How long a gate waits for its base before the daemon asks a person, unless the factory sets
/// `red_base_timeout`.
pub(crate) const RED_BASE_TIMEOUT: std::time::Duration =
    std::time::Duration::from_secs(4 * 60 * 60);

/// The open gates of tasks still going that waited for their base since before `?1`, a modifier
/// such as `-60 seconds`. Ordered by the parked row, so the few parked gates lead the join.
pub(crate) const PARKED_TOO_LONG: &str = "SELECT waits.id, waits.task, waits.resource,
       parked_gates.repo, parked_gates.branch, parked_gates.checks
     FROM parked_gates JOIN waits ON waits.id = parked_gates.wait
     JOIN tasks ON tasks.id = waits.task
     WHERE waits.fired IS NULL AND waits.withdrawn IS NULL
       AND tasks.state NOT IN ('done', 'failed', 'dropped')
       AND parked_gates.since <= strftime('%Y-%m-%dT%H:%M:%SZ', 'now', ?1)
     ORDER BY parked_gates.wait";

/// Asks a person about each gate that waited `timeout` for its base, as when the pull request is
/// the base's fix, or a flaky check keeps the base red. The ask ends the gate, so it asks once.
pub(crate) fn timed_out(
    tx: &Transaction,
    factory: &Factory,
    timeout: std::time::Duration,
) -> rusqlite::Result<()> {
    type Parked = (i64, i64, String, String, String, String);
    let gates = tx
        .prepare(PARKED_TOO_LONG)?
        .query_map([format!("-{} seconds", timeout.as_secs())], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<Parked>>>()?;
    let after = crate::consult::span(timeout);
    for (wait, task, resource, repo, branch, checks) in gates {
        // The first ask ends every gate of the task, so a stack asks once.
        let open: bool = tx.query_row(
            "SELECT withdrawn IS NULL AND fired IS NULL FROM waits WHERE id = ?1",
            [wait],
            |row| row.get(0),
        )?;
        if !open {
            continue;
        }
        let checks: Vec<String> = names(&serde_json::from_str(&checks).unwrap_or_default())
            .into_iter()
            .collect();
        let question = format!(
            "{resource} has waited {after} for {branch} of {repo} to turn green: {} still fail \
             there. What should the worker do?",
            checks.join(", ")
        );
        let name = format!("red-base-timeout-{task}-{wait}");
        let title = format!("red-base-timeout: {branch} of {repo}");
        let ask = crate::breaker::Ask {
            task,
            run: None,
            resource: Some(&resource),
            name: &name,
            question: &question,
            title: &title,
        };
        let waited = crate::breaker::Loop::Waited {
            reason: "red-base-timeout",
            waited: timeout.as_secs(),
        };
        crate::breaker::stop(tx, factory, &ask, waited)?;
    }
    Ok(())
}
