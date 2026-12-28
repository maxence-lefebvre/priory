//! The worktree a stopped daemon's thread was making. The next daemon clears it only when all it
//! sees is that unfinished add, so the task's next start makes it again with its setup. Anything
//! else stays for the start to judge, as any worktree.

use super::{occupant, removes_at};
use crate::runtime::{check_repo, git, move_aside, run};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

/// What `clear_unmade` did with a worktree a stopped daemon's thread was making.
#[derive(Debug, PartialEq, Eq)]
pub enum Unmade {
    /// Its folder went to the trash, and its branch too when the thread made it and another ref
    /// holds its tip.
    Cleared,
    /// No folder of it is there, so nothing moved.
    Gone,
    /// Its folder stays as it is, for the reason given.
    Kept(String),
    /// A process still works in it: ask again later.
    Busy(String),
}

/// What git writes in the lock of a worktree it is still adding.
const ADDING: &str = "initializing";

/// Clears worktree `name` of `repo` under `home`, which a stopped daemon's thread was making, and its
/// branch when `new` said the thread made it. Only a real folder that git's entry in this clone
/// names goes, while that entry is still locked by its add or the folder holds nothing but the
/// checkout, and only when a ref other than its branch holds its HEAD, or the branch stays and
/// holds it. The branch goes only when another ref holds its tip. Whatever goes moves to the trash.
/// A git error is an error, never a missing branch.
pub fn clear_unmade(home: &Path, repo: &str, name: &str, new: bool) -> Result<Unmade, String> {
    check_repo(repo)?;
    let kept = |reason: &str| Ok(Unmade::Kept(reason.to_owned()));
    let clone = home.join("repos").join(repo);
    let path = home.join("worktrees").join(repo).join(name);
    let there = match real_folder(home, repo, name)? {
        Ok(there) => there,
        Err(reason) => return Ok(Unmade::Kept(reason)),
    };
    if !fs::symlink_metadata(&clone).is_ok_and(|meta| meta.is_dir()) {
        return if there {
            kept("its clone is not there")
        } else {
            Ok(Unmade::Gone)
        };
    }
    let entry = entry_of(&clone, &path)?;
    let branch = format!("refs/heads/priory/{name}");
    let tip = tip(&clone, &branch)?;
    // The branch goes with the folder only when the thread made it and no commit would go with it.
    let drops = match &tip {
        Some(tip) if new => {
            if !held_elsewhere(&clone, tip, &branch)? {
                return if there {
                    kept("its branch holds a commit that no other ref holds")
                } else {
                    Ok(Unmade::Gone)
                };
            }
            true
        }
        _ => false,
    };
    if there {
        let Some(entry) = &entry else {
            return kept("git's entry in the clone does not name it");
        };
        if !names(&path, entry) {
            return kept("its .git does not name git's entry in the clone");
        }
        if removes_at(&path) {
            return Ok(Unmade::Busy("the sweep removes it".to_owned()));
        }
        if let Some(reason) = occupant(&path)? {
            return Ok(Unmade::Busy(reason));
        }
        let adding =
            fs::read_to_string(entry.join("locked")).is_ok_and(|lock| lock.trim() == ADDING);
        // An add writes a HEAD of zeros first, and the commit to check out once it has it.
        let written = fs::read_to_string(entry.join("HEAD")).is_ok_and(|head| {
            !head.trim().is_empty() && head.trim().bytes().any(|byte| byte != b'0')
        });
        if written || !adding {
            let Ok(head) =
                run(git(&path).args(["rev-parse", "--verify", "--quiet", "HEAD^{commit}"]))
            else {
                return kept("git cannot read its HEAD");
            };
            let head = head.trim();
            let in_branch = !drops && tip.is_some() && contains(&clone, &branch, head)?;
            if !in_branch && !held_elsewhere(&clone, head, &branch)? {
                return kept("its HEAD is a commit that no other ref holds");
            }
        }
        if !adding {
            let changed = run(git(&path).args([
                "status",
                "--porcelain",
                "--untracked-files=all",
                "--ignored=matching",
            ]))?;
            if !changed.trim().is_empty() {
                return kept("it holds changes");
            }
        }
        if let Err(reason) = move_aside(home, &path) {
            return Ok(Unmade::Kept(reason));
        }
    }
    // Its folder is gone, so the entry holds nothing a prune would keep.
    if let Some(entry) = &entry {
        fs::remove_dir_all(entry).map_err(|error| format!("{}: {error}", entry.display()))?;
    }
    if drops && let Some(tip) = &tip {
        run(git(&clone).args(["update-ref", "-d", &branch, tip]))?;
    }
    Ok(if there { Unmade::Cleared } else { Unmade::Gone })
}

/// Whether the folder `name` of `repo` is there, reached from `worktrees/` through real folders
/// only, or why it stays: a symlink or a file on the way.
fn real_folder(home: &Path, repo: &str, name: &str) -> Result<Result<bool, String>, String> {
    let mut path = home.join("worktrees");
    for part in repo.split('/').chain([name]) {
        path.push(part);
        match fs::symlink_metadata(&path) {
            Ok(meta) if meta.is_dir() => {}
            Ok(_) => return Ok(Err(format!("{} is not a real folder", path.display()))),
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Ok(false)),
            Err(error) => return Err(format!("{}: {error}", path.display())),
        }
    }
    Ok(Ok(true))
}

/// The entry in `clone`'s `.git/worktrees` whose gitdir names the worktree at `path`.
fn entry_of(clone: &Path, path: &Path) -> Result<Option<PathBuf>, String> {
    let entries = clone.join(".git/worktrees");
    let listed = match fs::read_dir(&entries) {
        Ok(listed) => listed,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("{}: {error}", entries.display())),
    };
    let wanted = resolved(&path.join(".git"));
    for entry in listed {
        let entry = entry.map_err(|error| format!("{}: {error}", entries.display()))?;
        let Ok(gitdir) = fs::read_to_string(entry.path().join("gitdir")) else {
            continue;
        };
        if resolved(Path::new(gitdir.trim())) == wanted {
            return Ok(Some(entry.path()));
        }
    }
    Ok(None)
}

/// Whether the `.git` file of the worktree at `path` names `entry`.
fn names(path: &Path, entry: &Path) -> bool {
    let Ok(file) = fs::read_to_string(path.join(".git")) else {
        return false;
    };
    file.trim()
        .strip_prefix("gitdir: ")
        .is_some_and(|gitdir| resolved(Path::new(gitdir)) == resolved(entry))
}

/// `path` with its longest existing start resolved, so two spellings of one place compare equal.
fn resolved(path: &Path) -> PathBuf {
    let mut rest = Vec::new();
    let mut start = path;
    loop {
        if let Ok(real) = fs::canonicalize(start) {
            return rest.iter().rev().fold(real, |path, part| path.join(part));
        }
        match (start.parent(), start.file_name()) {
            (Some(parent), Some(part)) => {
                rest.push(part.to_owned());
                start = parent;
            }
            _ => return path.to_owned(),
        }
    }
}

/// The commit of `branch` in `clone`, or none when it is not there.
fn tip(clone: &Path, branch: &str) -> Result<Option<String>, String> {
    let tip = run(git(clone).args(["for-each-ref", "--format=%(objectname)", branch]))?;
    Ok(Some(tip.trim().to_owned()).filter(|tip| !tip.is_empty()))
}

/// Whether a ref of `clone` other than `branch` holds the commit `commit`.
fn held_elsewhere(clone: &Path, commit: &str, branch: &str) -> Result<bool, String> {
    let holding =
        run(git(clone).args(["for-each-ref", "--format=%(refname)", "--contains", commit]))?;
    Ok(holding.lines().any(|held| held != branch))
}

/// Whether `branch` of `clone` holds the commit `commit`.
fn contains(clone: &Path, branch: &str, commit: &str) -> Result<bool, String> {
    let holding = run(git(clone).args([
        "for-each-ref",
        "--format=%(refname)",
        "--contains",
        commit,
        branch,
    ]))?;
    Ok(!holding.trim().is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::worktrees::tests::{Home, in_trash, sh, with_origin};

    /// A home whose clone has an origin and whose files are all tracked, with task `name`'s new
    /// worktree made as a start's thread makes it.
    fn made(label: &str, name: &str) -> (Home, PathBuf) {
        let (home, _found) = Home::new(label);
        with_origin(&home);
        let clone = home.0.join("repos/o/n");
        sh(&clone, &["rm", "-rq", "fixture"]);
        sh(&clone, &["commit", "-q", "-m", "b"]);
        let (path, ..) =
            crate::runtime::worktree(&home.0, "o/n", name, None, false, false).unwrap();
        (home, path)
    }

    fn branch(home: &Home, name: &str) -> bool {
        crate::runtime::branch_held(&home.0, "o/n", name).unwrap()
    }

    #[test]
    fn an_unmade_worktree_goes_to_the_trash_with_its_new_branch() {
        let (home, path) = made("unmade", "2");

        let cleared = clear_unmade(&home.0, "o/n", "2", true);

        assert_eq!(cleared, Ok(Unmade::Cleared));
        assert!(!path.exists() && in_trash(&home.0, ".gitignore"));
        assert!(!branch(&home, "2"));
        assert!(!home.0.join("repos/o/n/.git/worktrees/2").exists());
        let again = crate::runtime::worktree(&home.0, "o/n", "2", None, false, false);
        assert!(
            matches!(again, Ok((_, _, crate::runtime::Added::New(_)))),
            "{again:?}"
        );
    }

    #[test]
    fn an_unmade_worktree_added_back_on_its_branch_keeps_the_branch() {
        let (home, _path) = made("unmade-back", "2");

        assert_eq!(
            clear_unmade(&home.0, "o/n", "2", false),
            Ok(Unmade::Cleared)
        );

        assert!(branch(&home, "2"));
    }

    /// Commits `file` in the worktree at `path`, and returns the commit.
    fn commit(path: &Path, file: &str) -> String {
        fs::write(path.join(file), "x").unwrap();
        sh(path, &["add", "."]);
        sh(path, &["commit", "-q", "-m", file]);
        run(git(path).args(["rev-parse", "HEAD"]))
            .unwrap()
            .trim()
            .to_owned()
    }

    /// Whether `commit` is in the clone of `home`.
    fn kept_commit(home: &Home, commit: &str) -> bool {
        let clone = home.0.join("repos/o/n");
        run(git(&clone).args(["cat-file", "-e", commit])).is_ok()
    }

    const OWN_COMMIT: &str = "its branch holds a commit that no other ref holds";
    const HEAD_COMMIT: &str = "its HEAD is a commit that no other ref holds";

    #[test]
    fn a_new_branch_with_a_commit_of_its_own_keeps_the_folder_and_the_branch() {
        let (home, path) = made("unmade-commit", "2");
        commit(&path, "w");

        let kept = clear_unmade(&home.0, "o/n", "2", true);

        assert_eq!(kept, Ok(Unmade::Kept(OWN_COMMIT.to_owned())));
        assert!(path.join("w").exists() && branch(&home, "2"));
    }

    #[test]
    fn a_commit_on_a_detached_head_keeps_the_folder() {
        let (home, path) = made("unmade-detached", "2");
        sh(&path, &["checkout", "-q", "--detach"]);
        let made = commit(&path, "w");

        let kept = clear_unmade(&home.0, "o/n", "2", true);

        assert_eq!(kept, Ok(Unmade::Kept(HEAD_COMMIT.to_owned())));
        assert!(path.exists() && kept_commit(&home, &made));
    }

    #[test]
    fn a_branch_deleted_and_made_again_on_a_commit_keeps_the_folder() {
        let (home, path) = made("unmade-again", "2");
        sh(&path, &["checkout", "-q", "--detach"]);
        commit(&path, "w");
        sh(&path, &["branch", "-D", "priory/2"]);
        sh(&path, &["switch", "-q", "-c", "priory/2"]);

        let kept = clear_unmade(&home.0, "o/n", "2", true);

        assert_eq!(kept, Ok(Unmade::Kept(OWN_COMMIT.to_owned())));
        assert!(path.join("w").exists() && branch(&home, "2"));
    }

    #[test]
    fn a_branch_whose_log_was_removed_or_expired_keeps_its_commit() {
        for expire in [false, true] {
            let (home, path) = made(&format!("unmade-log-{expire}"), "2");
            let clone = home.0.join("repos/o/n");
            commit(&path, "w");
            if expire {
                sh(&clone, &["reflog", "expire", "--expire=now", "--all"]);
            } else {
                fs::remove_file(clone.join(".git/logs/refs/heads/priory/2")).unwrap();
            }

            let kept = clear_unmade(&home.0, "o/n", "2", true);

            assert_eq!(kept, Ok(Unmade::Kept(OWN_COMMIT.to_owned())), "{expire}");
            assert!(path.join("w").exists() && branch(&home, "2"));
        }
    }

    #[test]
    fn an_add_under_way_whose_head_holds_a_commit_of_its_own_stays() {
        let (home, path) = made("unmade-locked-commit", "2");
        sh(&path, &["checkout", "-q", "--detach"]);
        let made = commit(&path, "w");
        let entry = home.0.join("repos/o/n/.git/worktrees/2");
        fs::write(entry.join("locked"), "initializing\n").unwrap();

        let kept = clear_unmade(&home.0, "o/n", "2", true);

        assert_eq!(kept, Ok(Unmade::Kept(HEAD_COMMIT.to_owned())));
        assert!(path.join("w").exists() && kept_commit(&home, &made));
    }

    #[test]
    fn an_add_under_way_that_wrote_no_head_yet_goes() {
        let (home, path) = made("unmade-no-head", "2");
        let entry = home.0.join("repos/o/n/.git/worktrees/2");
        fs::write(entry.join("locked"), "initializing\n").unwrap();
        fs::write(entry.join("HEAD"), format!("{}\n", "0".repeat(40))).unwrap();

        assert_eq!(clear_unmade(&home.0, "o/n", "2", true), Ok(Unmade::Cleared));

        assert!(!path.exists() && !branch(&home, "2"));
    }

    #[test]
    fn a_head_git_cannot_read_keeps_the_folder() {
        let (home, path) = made("unmade-bad-head", "2");
        let entry = home.0.join("repos/o/n/.git/worktrees/2");
        fs::write(entry.join("HEAD"), "junk\n").unwrap();

        let kept = clear_unmade(&home.0, "o/n", "2", true);

        assert_eq!(
            kept,
            Ok(Unmade::Kept("git cannot read its HEAD".to_owned()))
        );
        assert!(path.join(".gitignore").exists());
    }

    #[test]
    fn a_worktree_with_a_change_stays() {
        let (home, path) = made("unmade-change", "2");
        fs::write(path.join("work.txt"), "uncommitted").unwrap();

        let kept = clear_unmade(&home.0, "o/n", "2", true);

        assert_eq!(kept, Ok(Unmade::Kept("it holds changes".to_owned())));
        assert!(path.join("work.txt").exists() && branch(&home, "2"));
    }

    #[test]
    fn an_add_killed_midway_goes_with_the_files_it_wrote() {
        let (home, path) = made("unmade-killed", "2");
        let entry = home.0.join("repos/o/n/.git/worktrees/2");
        fs::write(entry.join("locked"), "initializing\n").unwrap();
        fs::remove_file(path.join(".gitignore")).unwrap();

        assert_eq!(clear_unmade(&home.0, "o/n", "2", true), Ok(Unmade::Cleared));

        assert!(!path.exists() && !entry.exists() && !branch(&home, "2"));
    }

    #[test]
    fn an_add_whose_git_still_runs_waits() {
        let (home, path) = made("unmade-busy", "2");
        let mut git = std::process::Command::new("sleep")
            .arg("60")
            .current_dir(&path)
            .spawn()
            .unwrap();

        let busy = clear_unmade(&home.0, "o/n", "2", true);
        git.kill().unwrap();
        git.wait().unwrap();

        assert!(
            matches!(&busy, Ok(Unmade::Busy(reason)) if reason.starts_with(crate::worktrees::OCCUPIED)),
            "{busy:?}"
        );
        assert!(path.join(".gitignore").exists() && branch(&home, "2"));
    }

    #[test]
    fn a_worktree_behind_a_symlink_and_a_persons_own_folder_stay() {
        let (home, path) = made("unmade-link", "2");
        fs::write(path.join("work"), "x").unwrap();
        let link = home.0.join("worktrees/o/n/3");
        std::os::unix::fs::symlink(&path, &link).unwrap();
        let own = home.0.join("worktrees/o/n/4");
        fs::create_dir_all(&own).unwrap();
        fs::write(own.join("mine"), "x").unwrap();

        let linked = clear_unmade(&home.0, "o/n", "3", true);
        let owned = clear_unmade(&home.0, "o/n", "4", true);

        assert!(matches!(linked, Ok(Unmade::Kept(_))), "{linked:?}");
        assert_eq!(
            owned,
            Ok(Unmade::Kept(
                "git's entry in the clone does not name it".to_owned()
            ))
        );
        assert!(path.join("work").exists() && own.join("mine").exists());
    }

    #[test]
    fn an_old_worktree_of_a_clone_made_again_stays() {
        let (home, path) = made("unmade-reclone", "2");
        let clone = home.0.join("repos/o/n");
        fs::remove_dir_all(&clone).unwrap();
        sh(
            &home.0,
            &["clone", "-q", "origin.git", clone.to_str().unwrap()],
        );

        let kept = clear_unmade(&home.0, "o/n", "2", true);

        assert_eq!(
            kept,
            Ok(Unmade::Kept(
                "git's entry in the clone does not name it".to_owned()
            ))
        );
        assert!(path.join(".gitignore").exists());
    }

    #[test]
    fn an_orphan_holding_a_repository_stays() {
        let (home, found) = Home::new("unmade-orphan");
        fs::remove_dir_all(home.0.join("repos/o/n/.git/worktrees/1")).unwrap();

        let kept = clear_unmade(&home.0, "o/n", "1", false);

        assert!(matches!(kept, Ok(Unmade::Kept(_))), "{kept:?}");
        assert!(found.path.join("fixture/HEAD").exists());
    }

    #[test]
    fn a_branch_git_cannot_read_is_an_error() {
        let (home, _path) = made("unmade-unread", "2");
        fs::write(home.0.join("repos/o/n/.git/HEAD"), "junk\n").unwrap();

        assert!(crate::runtime::branch_held(&home.0, "o/n", "2").is_err());
        assert!(clear_unmade(&home.0, "o/n", "2", true).is_err());
    }
}
