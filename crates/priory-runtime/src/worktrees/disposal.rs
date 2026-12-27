//! Disposing of a worktree that was taken, and deleting its branch.

use super::{
    Found, Held, Mounts, Taken, discard, holds_repository, mountinfo, occupant, repository_left,
    task_of, unmounted,
};
#[cfg(test)]
use super::{detach, removable_under, take_under};
use crate::runtime::{as_one, git, is_ancestor, move_aside, soon, timed_out};
use std::fs;
use std::path::Path;

/// The branch of a removed worktree, whose delete ran past its limit. Until it drops, a start that
/// adds the worktree back waits.
pub struct Branch {
    found: Found,
    held: Held,
}

impl Branch {
    /// The branch of `found`, unless its worktree is back.
    pub fn of(home: &Path, found: &Found) -> Option<Branch> {
        fs::symlink_metadata(&found.path).is_err().then(|| Branch {
            held: Held::new(found.path.clone(), found.clone_in(home), found.path.clone()),
            found: found.clone(),
        })
    }

    /// Deletes it, and returns its worktree when that ran past its limit again.
    pub fn delete(self, home: &Path) -> Option<Found> {
        let cut = as_one(|| remove_branch(home, &self.found));
        self.held.release();
        cut.is_err_and(|error| timed_out(&error))
            .then_some(self.found)
    }
}

/// The worktree folder of `home` that goes at `path`.
pub(super) fn found_at(home: &Path, path: &Path) -> Option<Found> {
    let worktrees = fs::canonicalize(home.join("worktrees")).ok()?;
    let folder = fs::canonicalize(path.parent()?).ok()?;
    let repo = folder.strip_prefix(worktrees).ok()?;
    let name = path.file_name()?.to_str()?;
    task_of(name)?;
    (repo.components().count() == 2).then_some(())?;
    Some(Found {
        path: home.join("worktrees").join(repo).join(name),
        repo: repo.to_str()?.to_owned(),
        name: name.to_owned(),
        entry: None,
    })
}

/// Deletes a worktree moved aside once no mount and no repository is in it. One that has either
/// moves to `home/trash`. It walks every file, so call it off the tick.
pub fn dispose(home: &Path, taken: &Taken) -> Result<(), String> {
    dispose_under(home, taken, &mountinfo)
}

pub(super) fn dispose_under(home: &Path, taken: &Taken, mounts: Mounts) -> Result<(), String> {
    let aside = &taken.aside;
    let checked =
        unmounted(aside, mounts).and_then(|()| match repository_left(aside, &taken.files)? {
            Some(folder) => Err(holds_repository(&folder)),
            None => Ok(()),
        });
    let reason = match checked {
        Ok(()) => return discard(aside),
        Err(reason) => reason,
    };
    let end = match move_aside(home, aside) {
        Ok(_) => "it moved to the trash folder".to_owned(),
        Err(error) => error,
    };
    Err(format!("{}: {reason}; {end}", taken.found.path.display()))
}

/// Why removing the worktree would lose a file or a process's folder: everything else is on its
/// branch. Untracked files inside the `build` folders do not count, nor on Linux does a process,
/// which a build reclaim checks per folder. Without `other_branch`, a worktree off the task's
/// branch stays.
pub(super) fn unsettled(
    home: &Path,
    found: &Found,
    build: &[String],
    other_branch: bool,
) -> Result<Option<String>, String> {
    let clone = found.clone_in(home);
    let path = &found.path;
    let common =
        soon(
            found
                .git()
                .args(["rev-parse", "--path-format=absolute", "--git-common-dir"]),
        );
    let of = match common {
        Err(error) if timed_out(&error) => return Err(error),
        common => common
            .ok()
            .and_then(|common| fs::canonicalize(Path::new(common.trim()).parent()?).ok()),
    };
    if of != fs::canonicalize(&clone).ok() {
        return Ok(Some(format!("not a worktree of {}", clone.display())));
    }
    let branch = found.branch();
    if !other_branch && soon(found.git().args(["branch", "--show-current"]))?.trim() != branch {
        return Ok(Some(format!("not on branch {branch}")));
    }
    // Without it, the walk's status could hold `index.lock` while a run starts.
    let status = soon(found.git().args([
        "--no-optional-locks",
        "status",
        "--porcelain",
        "--untracked-files=all",
        "--ignore-submodules=none",
    ]))?;
    let built = |line: &&str| {
        let Some(file) = line.strip_prefix("?? ") else {
            return false;
        };
        build.iter().any(|folder| {
            let folder = folder.trim_end_matches('/');
            file.strip_prefix(folder)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
        })
    };
    let status: Vec<&str> = status.lines().filter(|line| !built(line)).collect();
    if status.iter().any(|line| !line.starts_with("??")) {
        return Ok(Some("uncommitted changes".to_owned()));
    }
    if !status.is_empty() {
        return Ok(Some("untracked files".to_owned()));
    }
    // A build reclaim checks each build folder for a process that uses it instead.
    if !build.is_empty() && cfg!(target_os = "linux") {
        return Ok(None);
    }
    occupant(path)
}

/// Deletes the branch of a worktree that went. Git refuses when it would lose a commit.
pub(super) fn remove_branch(home: &Path, found: &Found) -> Result<(), String> {
    let clone = found.clone_in(home);
    let branch = found.branch();
    // A task branch tracks nothing, so `-d` alone would judge the merge against the clone's HEAD.
    let merged = is_ancestor(&clone, &branch, "origin/HEAD")?;
    let delete = if merged { "-D" } else { "-d" };
    soon(git(&clone).args(["branch", delete, &branch])).map(drop)
}

#[cfg(test)]
pub(crate) fn retire(home: &Path, found: &Found) -> Result<(), String> {
    retire_under(home, found, &mountinfo)
}

#[cfg(test)]
pub(super) fn retire_under(home: &Path, found: &Found, mounts: Mounts) -> Result<(), String> {
    removable_under(home, found, false, mounts)?;
    let mut taken = take_under(home, found, mounts)?;
    detach(home, &mut taken, None, false)?;
    dispose_under(home, &taken, mounts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::worktrees::tests::{Home, detached, sh};
    use crate::worktrees::{in_hand, removes_in};

    #[test]
    fn a_branch_whose_delete_was_cut_goes_later_unless_its_worktree_is_back() {
        let (home, found) = Home::new("branch");
        let clone = home.0.join("repos/o/n");
        assert!(Branch::of(&home.0, &found).is_none());
        sh(&clone, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
        detached(&home.0, &found, None, false).unwrap();
        let branch = Branch::of(&home.0, &found).unwrap();
        assert!(removes_in(&clone));
        assert!(branch.delete(&home.0).is_none());
        assert!(!removes_in(&clone));
        assert_eq!(crate::runtime::head(&clone, "priory/1"), None);
    }

    #[test]
    fn a_moved_folder_is_in_hand_until_it_is_disposed_of() {
        let (home, found) = Home::new("in-hand");
        let taken = detached(&home.0, &found, None, true).unwrap();
        assert_eq!(taken.branch_stays, None);
        let aside = taken.aside.clone();
        assert!(in_hand(&aside));
        dispose(&home.0, &taken).unwrap();
        drop(taken);
        assert!(!in_hand(&aside) && !aside.exists());
    }
}
