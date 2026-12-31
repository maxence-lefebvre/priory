//! The check runs at the tip of a base branch that an open pull request with a red check merges
//! into, so the daemon can tell a failure the pull request shares with its base from its own.

use super::gh::gh;
use super::pulls::{CommitRuns, Pull, Run, encoded, newest};
use super::{BRANCH_CHECKS, CHECKED, Observed, PASSING};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};

/// The base branches of `open` pull requests whose head has a failing check in `checks`, and the
/// branches under each down to the trunk: a branch that no open pull request of `repo` heads. Each
/// maps to the base of the open pull request that heads it, so the daemon can follow a stack down.
pub(super) fn red_bases<'a>(
    repo: &str,
    open: &'a [Pull],
    checks: &[Observed],
) -> BTreeMap<&'a str, Option<&'a str>> {
    let mut bases = BTreeMap::new();
    let red = open.iter().filter(|pull| {
        checks.iter().any(|check| {
            check.kind == CHECKED
                && check.number == pull.number
                && check.data["head_sha"] == pull.head_ref_oid.as_str()
                && check.data["failing"]
                    .as_u64()
                    .is_some_and(|failing| failing > 0)
        })
    });
    for pull in red {
        let mut branch = pull.base_ref_name.as_str();
        // The map ends a cycle of bases too: each branch enters it once.
        while !bases.contains_key(branch) {
            let below = open
                .iter()
                .find(|other| other.head_ref_name == branch && other.heads_in(repo))
                .map(|other| other.base_ref_name.as_str());
            bases.insert(branch, below);
            let Some(below) = below else { break };
            branch = below;
        }
    }
    bases
}

/// How many pages of check runs the intake reads at a tip before it calls the read unknown.
const PAGES: usize = 10;

/// The newest run of each check name at the tip of `branch` in `repo`, as one event. Its name
/// holds the tip and what failed and still runs there, so a poll that finds no change publishes
/// nothing. `below` is the base of the open pull request that heads `branch`, if one does. None
/// when the branch has no check run, or the read failed or stopped short of the total GitHub
/// counts: the daemon then judges the pull request's checks as if the base were unknown, never
/// green.
pub(super) fn branch_checks(
    repo: &str,
    branch: &str,
    below: Option<&str>,
    baseline: bool,
) -> Result<Option<Observed>, String> {
    let path = format!(
        "repos/{repo}/commits/heads/{}/check-runs?per_page=100",
        encoded(branch)
    );
    let Some(found) = all_runs(&path) else {
        return Ok(None);
    };
    let runs = newest(
        found.iter(),
        |run| (None, String::new(), run.name.as_str()),
        Run::rank,
    );
    let Some(tip) = runs.first().map(|run| run.head_sha.clone()) else {
        return Ok(None);
    };
    let (mut red, mut pending, mut passed) = (BTreeSet::new(), BTreeSet::new(), BTreeSet::new());
    let mut errors = BTreeMap::new();
    for run in runs {
        let conclusion = run.conclusion.as_deref().unwrap_or_default().to_lowercase();
        match (run.status.as_str(), conclusion.as_str()) {
            ("completed", passing) if PASSING.contains(&passing) => {
                passed.insert(run.name.clone());
            }
            // A cancelled run counts as red: a newer push brings a new tip and a new snapshot.
            ("completed", _) => {
                if let Some(error) = super::check_errors::error(repo, run.id, run.title()) {
                    errors.insert(run.name.clone(), error);
                }
                red.insert(run.name.clone());
            }
            _ => {
                pending.insert(run.name.clone());
            }
        }
    }
    let join = |names: &BTreeSet<String>| names.iter().cloned().collect::<Vec<_>>().join(",");
    let mut name = format!(
        "github:{repo}:branches/{branch}:check-runs:{tip}:red={}:pending={}",
        join(&red),
        join(&pending)
    );
    let mut data = json!({
        "repo": repo,
        "branch": branch,
        "head_sha": tip,
        "url": format!("https://github.com/{repo}/commit/{tip}"),
        "red": red,
        "pending": pending,
        "passed": passed,
        "errors": errors,
        "time": super::now()?.to_string(),
    });
    if let Some(below) = below {
        name.push_str(&format!(":base={below}"));
        data["base_branch"] = json!(below);
    }
    Ok(Some(Observed {
        kind: BRANCH_CHECKS,
        name,
        repo: repo.to_owned(),
        number: 0,
        label: None,
        baseline,
        data,
    }))
}

/// Every check run that `path` lists, page by page. None when a read fails, or the pages end
/// short of the total GitHub counts.
fn all_runs(path: &str) -> Option<Vec<Run>> {
    let mut runs = Vec::new();
    for page in 1..=PAGES {
        let at = match page {
            1 => path.to_owned(),
            _ => format!("{path}&page={page}"),
        };
        let found = gh::<CommitRuns>(&at, &[]).ok()?;
        let total = found.total_count;
        let last = found.check_runs.len() < 100;
        runs.extend(found.check_runs);
        if runs.len() >= total {
            return Some(runs);
        }
        if last {
            return None;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Open pull request `number` from `head` into `base`, whose head lives in `from`.
    fn pull(number: u64, head: &str, base: &str, from: &str) -> Pull {
        serde_json::from_value(json!({
            "number": number, "headRefName": head, "headRefOid": format!("sha{number}"),
            "baseRefName": base, "headRepository": { "nameWithOwner": from }, "merged": false,
            "state": "OPEN", "updatedAt": "2026-12-30T16:00:00Z", "reviews": { "nodes": [] },
            "commits": { "nodes": [] },
        }))
        .expect("a pull request")
    }

    /// A red check at the head of pull request `number`.
    fn red(number: u64) -> Observed {
        Observed {
            kind: CHECKED,
            name: String::new(),
            repo: "owner/repo".into(),
            number,
            label: None,
            baseline: false,
            data: json!({ "head_sha": format!("sha{number}"), "failing": 1 }),
        }
    }

    #[test]
    fn a_red_pull_request_on_a_stack_reads_every_base_down_to_the_trunk() {
        let open = [
            pull(1, "lower", "dev", "owner/repo"),
            pull(2, "upper", "lower", "owner/repo"),
            pull(3, "top", "upper", "owner/repo"),
        ];
        let bases = red_bases("owner/repo", &open, &[red(3)]);
        assert_eq!(
            bases.into_iter().collect::<Vec<_>>(),
            [
                ("dev", None),
                ("lower", Some("dev")),
                ("upper", Some("lower"))
            ]
        );
    }

    #[test]
    fn a_cycle_of_bases_reads_each_branch_once() {
        let open = [
            pull(1, "a", "b", "owner/repo"),
            pull(2, "b", "a", "owner/repo"),
        ];
        let bases = red_bases("owner/repo", &open, &[red(1)]);
        assert_eq!(
            bases.into_iter().collect::<Vec<_>>(),
            [("a", Some("b")), ("b", Some("a"))]
        );
    }

    #[test]
    fn a_fork_s_branch_of_the_base_s_name_is_no_stack() {
        let open = [
            pull(1, "dev", "main", "someone/repo"),
            pull(2, "feature", "dev", "owner/repo"),
        ];
        let bases = red_bases("owner/repo", &open, &[red(2)]);
        assert_eq!(bases.into_iter().collect::<Vec<_>>(), [("dev", None)]);
    }
}
