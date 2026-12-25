//! Whether a worktree can go: its verdict and the cached patch scans.

use super::{Found, unsettled, walks};
use crate::runtime::{PATCHES, SCAN, as_one, at_risk, git, is_ancestor, soon};
use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

/// Why a worktree stays when the sweep ran all its patch scans.
pub const SCAN_WAITS: &str = "its patch check waits for the next sweep";

/// What the sweep does with the worktree of an ended task, whose HEAD is `tip`.
#[derive(Debug, PartialEq)]
pub enum Verdict {
    /// The branch merged: the worktree and the branch go.
    Remove { tip: String },
    /// Every commit is on a remote: the worktree goes and the branch stays for a revive.
    Retire { tip: String },
    /// The worktree is on another branch or a detached HEAD that merged: only the worktree goes.
    Detach { tip: String },
    /// The worktree stays, for this reason.
    Keep(String),
}

/// What the sweep does with the worktree. `merged_head` is the head commit of the task's merged
/// pull request, which a squash merge leaves out of the default branch, and `merged_heads` those of
/// every merged pull request of the repository, for a worktree on another branch. `done` retires a
/// worktree whose commits are all pushed, or on its own branch patch-equivalent to pushed ones. A
/// check that cannot run keeps the worktree.
/// `scans` is how many patch scans this sweep may still run.
pub fn verdict(
    home: &Path,
    found: &Found,
    merged_head: Option<&str>,
    merged_heads: &HashSet<String>,
    done: bool,
    scans: &mut usize,
) -> Verdict {
    as_one(|| judged(home, found, merged_head, merged_heads, done, scans))
        .unwrap_or_else(|error| Verdict::Keep(format!("cannot check: {error}")))
}

fn judged(
    home: &Path,
    found: &Found,
    merged_head: Option<&str>,
    merged_heads: &HashSet<String>,
    done: bool,
    scans: &mut usize,
) -> Result<Verdict, String> {
    if let Some(reason) = unsettled(home, found, &[], true)? {
        return Ok(Verdict::Keep(reason));
    }
    let path = &found.path;
    let tip = soon(git(path).args(["rev-parse", "HEAD"]))?;
    let tip = tip.trim();
    let own = soon(git(path).args(["branch", "--show-current"]))?.trim() == found.branch();
    let merged = is_ancestor(path, tip, "origin/HEAD")?;
    if !own && (merged || merged_head == Some(tip) || merged_heads.contains(tip)) {
        return Ok(Verdict::Detach {
            tip: tip.to_owned(),
        });
    }
    if merged || merged_head == Some(tip) {
        return Ok(Verdict::Remove {
            tip: tip.to_owned(),
        });
    }
    // A patch-equivalent commit counts as pushed only for a done task, which loses its worktree.
    let mut pushed =
        soon(git(path).args(["rev-list", "-n1", tip, "--not", "--remotes"]))?.is_empty();
    // Off its branch, only a commit on a remote branch counts.
    if done && !pushed && own {
        match scanned(path, tip, scans)? {
            Some(at_risk) => pushed = at_risk == 0,
            None => {
                return Ok(Verdict::Keep(SCAN_WAITS.to_owned()));
            }
        }
    }
    Ok(match (pushed, done) {
        (true, true) => Verdict::Retire {
            tip: tip.to_owned(),
        },
        (true, false) => Verdict::Keep("not merged".to_owned()),
        (false, _) => Verdict::Keep("unpushed commits".to_owned()),
    })
}

/// A worktree's last patch scan.
struct Scan {
    /// HEAD and the remote-tracking refs it compared, hashed.
    of: u64,
    at_risk: usize,
}

static SCANS: Mutex<Option<HashMap<PathBuf, Scan>>> = Mutex::new(None);

fn scans() -> MutexGuard<'static, Option<HashMap<PathBuf, Scan>>> {
    SCANS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Forgets the scans and the walks of worktrees that are gone.
pub fn forget_scans(home: &Path, found: &[Found]) {
    let kept: HashSet<&Path> = found.iter().map(|found| found.path.as_path()).collect();
    let keeps = |path: &Path| !path.starts_with(home) || kept.contains(path);
    if let Some(scans) = scans().as_mut() {
        scans.retain(|path, _| keeps(path));
    }
    if let Some(walks) = walks().as_mut() {
        walks.retain(|path, _| keeps(path));
    }
}

/// What `at_risk` says of the worktree whose HEAD is `tip`, again only when HEAD or a remote ref
/// changed. `None` when `left`, the scans this sweep may still run, is 0.
fn scanned(path: &Path, tip: &str, left: &mut usize) -> Result<Option<usize>, String> {
    let refs = soon(git(path).args([
        "for-each-ref",
        "--format=%(objectname) %(refname)",
        "refs/remotes",
    ]))?;
    let mut hasher = DefaultHasher::new();
    (tip, refs).hash(&mut hasher);
    let of = hasher.finish();
    if let Some(scan) = scans().as_ref().and_then(|scans| scans.get(path))
        && scan.of == of
    {
        return Ok(Some(scan.at_risk));
    }
    if *left == 0 {
        return Ok(None);
    }
    *left -= 1;
    let at_risk = at_risk(path, None, SCAN, PATCHES)?;
    scans()
        .get_or_insert_default()
        .insert(path.to_owned(), Scan { of, at_risk });
    Ok(Some(at_risk))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::{git, run};
    use crate::worktrees::tests::{Home, detached, sh};
    use crate::worktrees::{Found, dispose, removable};
    use std::fs;
    use std::path::Path;

    #[test]
    fn a_patch_scan_runs_again_only_when_head_or_a_remote_ref_changed() {
        let (_home, found) = Home::new("scans");
        let tree = &found.path;
        let commit = |text: &str| {
            fs::write(tree.join("a"), text).unwrap();
            sh(tree, &["add", "a"]);
            sh(tree, &["commit", "-q", "-m", text]);
            run(git(tree).args(["rev-parse", "HEAD"]))
                .unwrap()
                .trim()
                .to_owned()
        };
        sh(tree, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
        let tip = commit("one");
        let mut left = 0;
        assert_eq!(scanned(tree, &tip, &mut left), Ok(None), "none left");
        left = 5;
        assert_eq!(scanned(tree, &tip, &mut left), Ok(Some(1)));
        assert_eq!(scanned(tree, &tip, &mut left), Ok(Some(1)));
        assert_eq!(left, 4, "the second answer is the first one's");

        let tip = commit("two");
        assert_eq!(scanned(tree, &tip, &mut left), Ok(Some(2)));
        assert_eq!(left, 3, "HEAD moved");
        sh(tree, &["update-ref", "refs/remotes/origin/x", "HEAD"]);
        assert_eq!(scanned(tree, &tip, &mut left), Ok(Some(0)));
        assert_eq!(left, 2, "a remote ref changed");
    }

    /// Gives task 1's worktree an `origin/HEAD` at its first commit, as a fetch would.
    fn on_origin(found: &Found) {
        let tree = &found.path;
        sh(tree, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
        let main = "refs/remotes/origin/main";
        sh(tree, &["symbolic-ref", "refs/remotes/origin/HEAD", main]);
    }

    fn head(tree: &Path) -> String {
        run(git(tree).args(["rev-parse", "HEAD"]))
            .unwrap()
            .trim()
            .to_owned()
    }

    fn judge(home: &Home, found: &Found, merged: &[&str], done: bool) -> Verdict {
        let merged = merged.iter().map(|head| head.to_string()).collect();
        verdict(&home.0, found, None, &merged, done, &mut 5)
    }

    #[test]
    fn a_worktree_on_another_branch_goes_once_its_head_is_pushed_or_merged() {
        let (home, found) = Home::new("other-branch");
        let tree = &found.path;
        on_origin(&found);
        sh(tree, &["checkout", "-q", "-b", "ana/fix"]);
        sh(tree, &["commit", "-q", "--allow-empty", "-m", "fix"]);
        let tip = head(tree);
        let unpushed = Verdict::Keep("unpushed commits".to_owned());
        assert_eq!(judge(&home, &found, &[], true), unpushed);

        sh(tree, &["update-ref", "refs/remotes/origin/ana/fix", "HEAD"]);

        let retire = Verdict::Retire { tip: tip.clone() };
        assert_eq!(judge(&home, &found, &[], true), retire);
        let kept = Verdict::Keep("not merged".to_owned());
        assert_eq!(judge(&home, &found, &[], false), kept, "a failed task");
        let detach = Verdict::Detach { tip: tip.clone() };
        assert_eq!(
            judge(&home, &found, &[&tip], false),
            detach,
            "its PR merged"
        );
        fs::write(tree.join("fixture/HEAD"), "changed\n").unwrap();
        let dirty = Verdict::Keep("uncommitted changes".to_owned());
        assert_eq!(judge(&home, &found, &[], true), dirty);
        assert_eq!(
            removable(&home.0, &found, false),
            Err("not on branch priory/1".to_owned()),
            "a retirement keeps it"
        );
    }

    #[test]
    fn a_detached_head_goes_once_on_a_remote_branch_and_keeps_the_tasks_branch() {
        let (home, found) = Home::new("detached-head");
        let tree = &found.path;
        on_origin(&found);
        sh(tree, &["checkout", "-q", "--detach"]);
        sh(tree, &["commit", "-q", "--allow-empty", "-m", "fix"]);
        let unpushed = Verdict::Keep("unpushed commits".to_owned());
        assert_eq!(judge(&home, &found, &[], true), unpushed);
        let tip = head(tree);
        sh(tree, &["update-ref", "refs/remotes/origin/ana/fix", "HEAD"]);
        let retire = Verdict::Retire { tip: tip.clone() };
        assert_eq!(judge(&home, &found, &[], true), retire);
        sh(tree, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
        let detach = Verdict::Detach { tip: tip.clone() };
        assert_eq!(judge(&home, &found, &[], false), detach, "in origin/HEAD");

        removable(&home.0, &found, true).unwrap();
        let taken = detached(&home.0, &found, Some(&tip), false).unwrap();
        dispose(&home.0, &taken).unwrap();

        assert!(!found.path.exists());
        let clone = home.0.join("repos/o/n");
        let branches = run(git(&clone).args(["branch", "--list", "priory/1"])).unwrap();
        assert!(branches.contains("priory/1"), "{branches}");
    }
}
