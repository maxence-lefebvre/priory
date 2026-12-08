//! The check runs at the tip of a base branch that an open pull request with a red check merges
//! into, so the daemon can tell a failure the pull request shares with its base from its own.

use super::gh::gh;
use super::pulls::{CommitRuns, Pull, Run, encoded, newest};
use super::{BRANCH_CHECKS, CHECKED, Observed, PASSING};
use serde_json::json;
use std::collections::BTreeSet;

/// The base branches of `open` pull requests whose head has a failing check in `checks`.
pub(super) fn red_bases<'a>(open: &'a [Pull], checks: &[Observed]) -> BTreeSet<&'a str> {
    open.iter()
        .filter(|pull| {
            checks.iter().any(|check| {
                check.kind == CHECKED
                    && check.number == pull.number
                    && check.data["head_sha"] == pull.head_ref_oid.as_str()
                    && check.data["failing"]
                        .as_u64()
                        .is_some_and(|failing| failing > 0)
            })
        })
        .map(|pull| pull.base_ref_name.as_str())
        .collect()
}

/// The newest run of each check name at the tip of `branch` in `repo`, as one event. Its name
/// holds the tip and what failed and still runs there, so a poll that finds no change publishes
/// nothing. None when the branch has no check run, or the read failed: the daemon then judges the
/// pull request's checks as if the base were green.
pub(super) fn branch_checks(
    repo: &str,
    branch: &str,
    baseline: bool,
) -> Result<Option<Observed>, String> {
    let path = format!(
        "repos/{repo}/commits/heads/{}/check-runs?per_page=100",
        encoded(branch)
    );
    let Ok(found) = gh::<CommitRuns>(&path, &[]) else {
        return Ok(None);
    };
    let runs = newest(
        found.check_runs.iter(),
        |run| (None, String::new(), run.name.as_str()),
        Run::rank,
    );
    let Some(tip) = runs.first().map(|run| run.head_sha.clone()) else {
        return Ok(None);
    };
    let (mut red, mut pending, mut passed) = (BTreeSet::new(), BTreeSet::new(), BTreeSet::new());
    for run in runs {
        let conclusion = run.conclusion.as_deref().unwrap_or_default().to_lowercase();
        let names = match (run.status.as_str(), conclusion.as_str()) {
            // A newer push cancels the tip's run, and that push's own run follows.
            ("completed", "cancelled") => &mut pending,
            ("completed", passing) if PASSING.contains(&passing) => &mut passed,
            ("completed", _) => &mut red,
            _ => &mut pending,
        };
        names.insert(run.name.clone());
    }
    let join = |names: &BTreeSet<String>| names.iter().cloned().collect::<Vec<_>>().join(",");
    let name = format!(
        "github:{repo}:branches/{branch}:check-runs:{tip}:red={}:pending={}",
        join(&red),
        join(&pending)
    );
    let data = json!({
        "repo": repo,
        "branch": branch,
        "head_sha": tip,
        "url": format!("https://github.com/{repo}/commit/{tip}"),
        "red": red,
        "pending": pending,
        "passed": passed,
        "time": super::now()?.to_string(),
    });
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
