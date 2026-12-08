//! A done gate whose red checks its base branch fails too waits for the base to turn green,
//! instead of waking the agent for a fix it cannot make (docs/daemon/waits.md#a-red-base-branch).

use priory_factory::factory::Factory;
use priory_intake::intake::BRANCH_CHECKS;
use rusqlite::{OptionalExtension, Transaction, params};
use serde_json::Value;
use std::collections::BTreeSet;

/// What the base branch says about a gate's red checks.
pub(crate) enum Base {
    /// The base fails or reruns each of these checks, so the gate waits for it.
    Red(BTreeSet<String>),
    /// The gate waited, and the base no longer fails any check it waited on: at the tip `sha`, as
    /// the inbox entry `seq` says.
    Green { sha: String, seq: i64 },
    /// The pull request fails a check of its own, or nothing is known of the base.
    Unshared,
}

/// The newest snapshot of the checks at the tip of `branch` in `repo`.
struct Tip {
    seq: i64,
    sha: String,
    red: BTreeSet<String>,
    pending: BTreeSet<String>,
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
            pending: names(&data["pending"]),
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

/// Judges the gate `wait`, whose pull request into `branch` of `repo` fails the checks `red`,
/// against the base's newest checks.
pub(crate) fn judge(
    tx: &Transaction,
    wait: i64,
    repo: &str,
    branch: &str,
    red: &BTreeSet<String>,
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
    let Some(parked) = parked else {
        return Ok(match red.is_subset(&tip.red) {
            true => Base::Red(red.clone()),
            false => Base::Unshared,
        });
    };
    let parked = names(&serde_json::from_str(&parked).unwrap_or_default());
    // A check that fails on the pull request only is the agent's to fix.
    if !red
        .iter()
        .all(|name| parked.contains(name) || tip.red.contains(name))
    {
        return Ok(Base::Unshared);
    }
    let failing = |name: &String| tip.red.contains(name) || tip.pending.contains(name);
    Ok(match red.iter().any(failing) {
        true => Base::Red(red.clone()),
        false => Base::Green {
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
    tx.execute(
        "UPDATE tasks SET reason = ?2 WHERE id = ?1 AND reason IS NOT ?2",
        params![task, reason],
    )?;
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
