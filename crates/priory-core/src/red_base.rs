//! A done gate whose red checks its base branch fails too waits for the base to turn green,
//! instead of waking the agent for a fix it cannot make (docs/daemon/waits.md#a-red-base-branch).

use priory_factory::factory::Factory;
use priory_intake::intake::BRANCH_CHECKS;
use rusqlite::{OptionalExtension, Transaction, params};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// What the base branch says about a gate's red checks.
pub(crate) enum Base {
    /// The base, or a branch under it, fails these checks or has not passed them yet, so the gate
    /// waits for `branch`.
    Red {
        branch: String,
        checks: BTreeSet<String>,
    },
    /// The gate waited, and `branch` passed each check it waits on: at the tip `sha`, as the inbox
    /// entry `seq` says.
    Green {
        branch: String,
        sha: String,
        seq: i64,
    },
    /// The pull request fails a check of its own, or nothing is known of the base.
    Unshared,
}

/// Which trunk checks stand for which pull request checks, as `[repos] base_checks` maps them.
type Stands = BTreeMap<String, Vec<String>>;

/// The newest snapshot of the checks at the tip of `branch` in `repo`.
struct Tip {
    seq: i64,
    branch: String,
    sha: String,
    red: BTreeSet<String>,
    pending: BTreeSet<String>,
    passed: BTreeSet<String>,
    /// The first error line of each red check that has one.
    errors: BTreeMap<String, String>,
    /// The base of the open pull request that heads `branch`, when one does.
    below: Option<String>,
}

impl Tip {
    /// The checks of this tip that stand for the pull request check `name`: itself, and each trunk
    /// check `stands` maps to it.
    fn standing<'a>(&self, name: &'a str, stands: &'a Stands) -> impl Iterator<Item = &'a str> {
        std::iter::once(name).chain(
            stands
                .iter()
                .filter(move |(_, pulls)| pulls.iter().any(|pull| pull == name))
                .map(|(check, _)| check.as_str()),
        )
    }

    /// Whether the pull request check `name`, failing with `line`, fails here too. A check that
    /// fails here with another error line fails differently on the pull request, as when the pull
    /// request fixes the base and breaks something else. A mapped check ignores error lines.
    fn fails(&self, name: &str, line: Option<&String>, stands: &Stands) -> bool {
        let same = match (line, self.errors.get(name)) {
            (Some(line), Some(here)) => line == here,
            _ => true,
        };
        (self.red.contains(name) && same)
            || self
                .standing(name, stands)
                .skip(1)
                .any(|check| self.red.contains(check))
    }

    /// Whether the pull request check `name` passed here: None when no check that stands for it
    /// ran at this tip.
    fn passed(&self, name: &str, stands: &Stands) -> Option<bool> {
        let ran: Vec<&str> = self
            .standing(name, stands)
            .filter(|check| {
                self.red.contains(*check)
                    || self.pending.contains(*check)
                    || self.passed.contains(*check)
            })
            .collect();
        (!ran.is_empty()).then(|| ran.iter().all(|check| self.passed.contains(*check)))
    }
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
            branch: branch.to_owned(),
            sha: data["head_sha"].as_str().unwrap_or_default().to_owned(),
            red: names(&data["red"]),
            pending: names(&data["pending"]),
            passed: names(&data["passed"]),
            errors: serde_json::from_value(data["errors"].clone()).unwrap_or_default(),
            below: data["base_branch"].as_str().map(str::to_owned),
        }
    }))
}

/// The newest snapshots of `branch` and of each branch under it, base first, down to the trunk or
/// the first branch with no snapshot.
fn chain(tx: &Transaction, repo: &str, branch: &str) -> rusqlite::Result<Vec<Tip>> {
    let mut tips: Vec<Tip> = Vec::new();
    let mut next = Some(branch.to_owned());
    while let Some(branch) = next.take() {
        if tips.iter().any(|tip| tip.branch == branch) {
            break;
        }
        let Some(tip) = tip(tx, repo, &branch)? else {
            break;
        };
        next = tip.below.clone();
        tips.push(tip);
    }
    Ok(tips)
}

fn names(list: &Value) -> BTreeSet<String> {
    list.as_array()
        .into_iter()
        .flatten()
        .filter_map(|name| name.as_str().map(str::to_owned))
        .collect()
}

/// Judges the gate `wait`, whose pull request into `branch` of `repo` fails the checks `red`, each
/// with its error line when the intake read one, against the newest checks of the base and of
/// each branch under it.
pub(crate) fn judge(
    tx: &Transaction,
    factory: &Factory,
    wait: i64,
    repo: &str,
    branch: &str,
    red: &BTreeMap<String, Option<String>>,
) -> rusqlite::Result<Base> {
    let parked: Option<(String, String)> = tx
        .query_row(
            "SELECT branch, checks FROM parked_gates WHERE wait = ?1",
            [wait],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let tips = chain(tx, repo, branch)?;
    if tips.is_empty() || red.is_empty() {
        return Ok(Base::Unshared);
    }
    let none = Stands::new();
    let stands = factory
        .settings
        .as_ref()
        .and_then(|settings| settings.value.repos.get(repo))
        .map_or(&none, |settings| &settings.base_checks);
    let explains = |tip: &Tip, (name, line): (&String, &Option<String>)| {
        tip.fails(name, line.as_ref(), stands)
    };
    let shared = |check| tips.iter().any(|tip| explains(tip, check));
    let checks: BTreeSet<String> = red.keys().cloned().collect();
    // The lowest branch that fails a check is the one whose repair the gate waits for.
    let lowest = tips
        .iter()
        .rposition(|tip| red.iter().any(|check| explains(tip, check)));
    let red_at = |branch: &str| Base::Red {
        branch: branch.to_owned(),
        checks: checks.clone(),
    };
    let Some((at, parked)) = parked else {
        return Ok(match red.iter().all(shared) {
            true => red_at(&tips[lowest.unwrap_or_default()].branch),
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
    let place = tips.iter().position(|tip| tip.branch == at);
    if let (Some(lowest), Some(place)) = (lowest, place)
        && lowest > place
    {
        return Ok(red_at(&tips[lowest].branch));
    }
    // A gate that waits on a branch the chain no longer reaches still reads that branch.
    let read;
    let waited = match place {
        Some(place) => &tips[place],
        None => {
            read = tip(tx, repo, &at)?;
            match &read {
                Some(tip) => tip,
                None => return Ok(red_at(&at)),
            }
        }
    };
    let passed: Vec<Option<bool>> = checks
        .iter()
        .map(|check| waited.passed(check, stands))
        .collect();
    // At the base, a check with no run yet, such as a job that `needs` another, is not green. Under
    // it, a check the branch never runs holds nothing.
    let green = match waited.branch == branch {
        true => passed.iter().all(|passed| *passed == Some(true)),
        false => !passed.contains(&Some(false)) && passed.contains(&Some(true)),
    };
    Ok(match green {
        false => red_at(&at),
        true => Base::Green {
            branch: at,
            sha: waited.sha.clone(),
            seq: waited.seq,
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
         ON CONFLICT (wait) DO UPDATE SET checks = excluded.checks, branch = excluded.branch
           WHERE checks IS NOT excluded.checks OR branch IS NOT excluded.branch",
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
