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
    /// Its folder went to the trash, and its branch too when the thread made it and the branch
    /// still stands where git created it.
    Cleared,
    /// It stays as it is, for the reason given.
    Kept(String),
    /// A process still works in it: ask again later.
    Busy(String),
}

/// What git writes in the lock of a worktree it is still adding.
const ADDING: &str = "initializing";

/// Clears worktree `name` of `repo` under `home`, which a stopped daemon's thread was making, and its
/// branch when `new` said the thread made it. Only a real folder that git's entry in this clone
/// names goes, while that entry is still locked by its add or the folder holds nothing but the
/// checkout. Whatever goes moves to the trash. A git error is an error, never a missing branch.
pub fn clear_unmade(home: &Path, repo: &str, name: &str, new: bool) -> Result<Unmade, String> {
    check_repo(repo)?;
    let kept = |reason: String| Ok(Unmade::Kept(reason));
    let clone = home.join("repos").join(repo);
    if !fs::symlink_metadata(&clone).is_ok_and(|meta| meta.is_dir()) {
        return kept("its clone is not there".to_owned());
    }
    let path = home.join("worktrees").join(repo).join(name);
    let there = match real_folder(home, repo, name)? {
        Ok(there) => there,
        Err(reason) => return kept(reason),
    };
    let entry = entry_of(&clone, &path)?;
    if there {
        let Some(entry) = &entry else {
            return kept("git's entry in the clone does not name it".to_owned());
        };
        if !names(&path, entry) {
            return kept("its .git does not name git's entry in the clone".to_owned());
        }
        if removes_at(&path) {
            return Ok(Unmade::Busy("the sweep removes it".to_owned()));
        }
        if let Some(reason) = occupant(&path)? {
            return Ok(Unmade::Busy(reason));
        }
        let adding =
            fs::read_to_string(entry.join("locked")).is_ok_and(|lock| lock.trim() == ADDING);
        if !adding {
            let changed = run(git(&path).args([
                "status",
                "--porcelain",
                "--untracked-files=all",
                "--ignored=matching",
            ]))?;
            if !changed.trim().is_empty() {
                return kept("it holds changes".to_owned());
            }
        }
    }
    let branch = format!("refs/heads/priory/{name}");
    let created = if new { created(&clone, &branch)? } else { None };
    if there && let Err(reason) = move_aside(home, &path) {
        return kept(reason);
    }
    // Its folder is gone, so the entry holds nothing a prune would keep.
    if let Some(entry) = entry {
        fs::remove_dir_all(&entry).map_err(|error| format!("{}: {error}", entry.display()))?;
    }
    if let Some(tip) = created {
        run(git(&clone).args(["update-ref", "-d", &branch, &tip]))?;
    }
    Ok(Unmade::Cleared)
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

/// The commit of `branch` in `clone` when git's log of it shows only its creation, so it holds no
/// commit of its own: the start commit the thread's add gave it. None when it is gone or moved.
fn created(clone: &Path, branch: &str) -> Result<Option<String>, String> {
    let tip = run(git(clone).args(["for-each-ref", "--format=%(objectname)", branch]))?;
    let tip = tip.trim();
    if tip.is_empty() {
        return Ok(None);
    }
    let logged = run(git(clone).args(["reflog", "show", "--format=%H", branch]))?;
    let logged: Vec<&str> = logged.lines().collect();
    Ok((logged == [tip]).then(|| tip.to_owned()))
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

    #[test]
    fn a_new_branch_with_a_commit_of_its_own_stays() {
        let (home, path) = made("unmade-commit", "2");
        fs::write(path.join("w"), "x").unwrap();
        sh(&path, &["add", "."]);
        sh(&path, &["commit", "-q", "-m", "work"]);

        assert_eq!(clear_unmade(&home.0, "o/n", "2", true), Ok(Unmade::Cleared));

        assert!(branch(&home, "2"), "the commit stays on its branch");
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
