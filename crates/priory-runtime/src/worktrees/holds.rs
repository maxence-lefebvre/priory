//! Taking a worktree aside: the checks, the holds on it and putting it back.

use super::{
    Files, Found, Mounts, aside, clear, deletable, drop_entry, entry_of, files, known, lost_entry,
    mountinfo, occupied, open_all, remove_branch, task_of, trashed, unmounted, unsettled, used,
    walked,
};
use crate::room::TOOL;
use crate::runtime::{as_one, as_one_within, move_aside, soon, uid};
use std::fs;
use std::io::ErrorKind;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

/// Why a build folder did not move.
#[derive(Debug)]
pub struct Unmoved {
    pub reason: String,
    /// The worktree is on another filesystem, so no later try can work either.
    pub elsewhere: bool,
}

impl From<String> for Unmoved {
    fn from(reason: String) -> Unmoved {
        Unmoved {
            reason,
            elsewhere: false,
        }
    }
}

/// Moves the build folder `path` of `found` to `aside`, on the same disk, after the checks of
/// `build_output` pass again, since the sizing ran a while ago. A rename takes no longer for a large
/// folder, so the caller can delete `aside` off the tick.
pub fn set_aside(
    home: &Path,
    found: &Found,
    build: &[String],
    path: &Path,
    aside: &Path,
) -> Result<(), Unmoved> {
    if let Some(reason) = unsettled(home, found, build, true)? {
        return Err(reason.into());
    }
    deletable(found, path)?;
    if used(path) {
        return Err(format!("a process uses {}", path.display()).into());
    }
    // Moving a folder to another parent rewrites its `..`, which a read-only folder refuses.
    let failed = |error: std::io::Error| Unmoved {
        reason: format!("cannot move {}: {error}", path.display()),
        elsewhere: error.kind() == ErrorKind::CrossesDevices,
    };
    let before = fs::symlink_metadata(path).map_err(failed)?.permissions();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).map_err(failed)?;
    fs::rename(path, aside).map_err(|error| {
        let _ = fs::set_permissions(path, before);
        failed(error)
    })
}

/// Why the worktree must stay although its task is done with it: a mount under it, what git would
/// refuse to remove, a repository its branch does not hold, or what `unsettled` says. It walks every
/// ignored file, so call it off the tick.
/// `other_branch` lets a worktree on another branch or a detached HEAD go, as the sweep does.
pub fn removable(home: &Path, found: &Found, other_branch: bool) -> Result<(), String> {
    removable_under(home, found, other_branch, &mountinfo)
}

pub(super) fn removable_under(
    home: &Path,
    found: &Found,
    other_branch: bool,
    mounts: Mounts,
) -> Result<(), String> {
    if let Some(reason) = held_under(found, mounts, uid)? {
        return Err(reason);
    }
    as_one(|| unsettled(home, found, &[], other_branch))?.map_or(Ok(()), Err)
}

/// What certainly keeps the worktree: a lock, a submodule or a repository its branch does not hold.
/// It fails on what it cannot learn, such as a folder it cannot read, unless it finds one of them. It
/// walks every file, so call it off the tick.
pub fn held(found: &Found) -> Result<Option<String>, String> {
    held_under(found, &mountinfo, uid)
}

pub(super) fn held_under(
    found: &Found,
    mounts: Mounts,
    own: fn() -> u32,
) -> Result<Option<String>, String> {
    // So the walk enters no mount.
    unmounted(&found.path, mounts)?;
    if let Some(kept) = as_one(|| known(&found.path)) {
        return Ok(Some(kept.refusal()));
    }
    let listed = || {
        let files = files(found)?;
        Ok::<_, String>((refused_by_git(found, &files)?, files))
    };
    let (refused, mut files) = as_one(listed)?;
    if refused.is_some() {
        return Ok(refused);
    }
    let (opened, readable) = open_all(&found.path, mounts, own)?;
    if opened {
        let (refused, now) = as_one(listed)?;
        if refused.is_some() {
            return Ok(refused);
        }
        files = now;
    }
    let walk = walked(&found.path, &files);
    if let Ok(Some(kept)) = &walk {
        return Ok(Some(kept.refusal()));
    }
    // Why a folder did not open says more than why the walk could not read it.
    readable.and(walk.map(|_| None))
}

/// What `git worktree remove` refuses and `unsettled` does not: a lock or a submodule.
pub(super) fn refused_by_git(found: &Found, files: &Files) -> Result<Option<String>, String> {
    let gitdir = soon(found.git().args(["rev-parse", "--absolute-git-dir"]))?;
    let gitdir = Path::new(gitdir.trim());
    if fs::symlink_metadata(gitdir.join("locked")).is_ok() {
        return Ok(Some("its worktree is locked".to_owned()));
    }
    let modules = fs::read_dir(gitdir.join("modules")).is_ok_and(|mut dir| dir.next().is_some());
    Ok((files.submodule || modules).then(|| "it holds a submodule".to_owned()))
}

/// A worktree moved aside, for `detach` and then `dispose`.
pub struct Taken {
    pub(super) aside: PathBuf,
    pub(super) found: Found,
    /// The mode of its folder.
    before: fs::Permissions,
    pub(super) files: Files,
    held: Held,
    /// Why its branch, which was to go too, stays.
    pub branch_stays: Option<String>,
    /// `detach` left files elsewhere than it found them.
    pub displaced: bool,
}

/// What this process still checks or deletes: each folder moved aside, or branch.
static HELD: Mutex<Vec<Hold>> = Mutex::new(Vec::new());

struct Hold {
    path: PathBuf,
    /// The clone and the worktree's place in it, while a `git worktree prune` there or a new
    /// worktree for it would break the removal.
    needs: Option<(PathBuf, PathBuf)>,
}

fn all_held() -> MutexGuard<'static, Vec<Hold>> {
    HELD.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Keeps its place in `HELD` until it drops, even when the delete panics.
pub(super) struct Held(PathBuf);

impl Held {
    pub(super) fn new(path: PathBuf, clone: PathBuf, worktree: PathBuf) -> Held {
        all_held().push(Hold {
            path: path.clone(),
            needs: Some((clone, worktree)),
        });
        Held(path)
    }

    /// Lets the starts of its clone go on.
    pub(super) fn release(&self) {
        for hold in all_held().iter_mut().filter(|hold| hold.path == self.0) {
            hold.needs = None;
        }
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        all_held().retain(|hold| hold.path != self.0);
    }
}

/// Whether this process still checks or deletes the folder `aside`.
pub fn in_hand(aside: &Path) -> bool {
    all_held().iter().any(|hold| hold.path == aside)
}

/// Whether a removal in `clone` still needs its worktree's entry or its branch.
pub(crate) fn removes_in(clone: &Path) -> bool {
    let held = all_held();
    let mut needs = held.iter().filter_map(|hold| hold.needs.as_ref());
    needs.any(|(held, _)| held == clone)
}

/// Whether the worktree whose place is `path` is away for a removal that may move it back.
pub(crate) fn removes_at(path: &Path) -> bool {
    let held = all_held();
    let mut needs = held.iter().filter_map(|hold| hold.needs.as_ref());
    needs.any(|(_, held)| held == path)
}

/// Moves the worktree that `removable` allowed aside. It runs no git, so it fits a tick: `detach`
/// does the rest.
pub fn take(home: &Path, found: &Found) -> Result<Taken, String> {
    // On macOS, the mount and the process check each run a command.
    as_one_within(TOOL, || take_under(home, found, &mountinfo))
}

pub(super) fn take_under(home: &Path, found: &Found, mounts: Mounts) -> Result<Taken, String> {
    let path = &found.path;
    let task = task_of(&found.name).ok_or_else(|| format!("no task {}", found.name))?;
    unmounted(path, mounts)?;
    // The move would break what a process does there by its path.
    if occupied(path)? {
        return Err("a process runs in it".to_owned());
    }
    let failed = |error| format!("cannot move {}: {error}", path.display());
    // Moving a folder to another parent rewrites its `..`, which a read-only folder refuses.
    let before = fs::symlink_metadata(path).map_err(failed)?.permissions();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).map_err(failed)?;
    let aside = match aside(home, path, task) {
        Ok(aside) => aside,
        Err(reason) => {
            let _ = fs::set_permissions(path, before);
            return Err(reason);
        }
    };
    Ok(Taken {
        held: Held::new(aside.clone(), found.clone_in(home), found.path.clone()),
        aside,
        found: found.clone(),
        before,
        files: Files::default(),
        branch_stays: None,
        displaced: false,
    })
}

/// Drops the entry of a worktree moved aside, once every check but the walk passes on the moved
/// folder. Otherwise it moves back. `tip` is the HEAD that was judged. With `branch`, its branch goes
/// too, unless git refuses to lose a commit. Git can hang, so call it off the tick.
pub fn detach(
    home: &Path,
    taken: &mut Taken,
    tip: Option<&str>,
    branch: bool,
) -> Result<(), String> {
    if let Err(reason) = drop_entry(home, taken, tip, branch) {
        return Err(put_back(home, taken, reason));
    }
    if branch {
        taken.branch_stays = as_one(|| remove_branch(home, &taken.found)).err();
    }
    taken.held.release();
    Ok(())
}

/// Moves the worktree back that stays for `reason`. Returns `reason` and what else moved.
fn put_back(home: &Path, taken: &mut Taken, reason: String) -> String {
    let (path, aside) = (taken.found.path.clone(), taken.aside.clone());
    let stays = |error| format!("it stays in {}: {error}", aside.display());
    // The entry is now that worktree's, so the moved one has none.
    if entry_of(home, &taken.found, &path.join(".git")).is_some() {
        taken.displaced = true;
        let end = match move_aside(home, &aside) {
            Ok(_) => "the removed one moved to the trash folder".to_owned(),
            Err(error) => stays(error),
        };
        return format!("{reason}; another worktree took its place, so {end}");
    }
    let mut reason = reason;
    let mut moved = fs::rename(&aside, &path);
    if moved.is_err() && fs::symlink_metadata(&path).is_ok() {
        match clear(home, &path) {
            Ok(to) => {
                taken.displaced = true;
                reason = format!("{reason}; what took its place moved to {to}");
                moved = fs::rename(&aside, &path);
            }
            Err(error) => reason = format!("{reason}; {error}"),
        }
    }
    if let Err(error) = moved {
        taken.displaced = true;
        return format!("{reason}; {}", stays(error.to_string()));
    }
    let _ = fs::set_permissions(&path, taken.before.clone());
    if !lost_entry(&path) {
        return reason;
    }
    taken.displaced = true;
    trashed(home, &path, &aside, reason)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::{git, run};
    use crate::worktrees::tests::{Home, detached, in_trash, sh};
    use crate::worktrees::{RECLAIM, dispose, dispose_under, drop_entry, retire_under};
    use std::fs;
    use std::io::ErrorKind;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn a_removal_with_a_mount_under_the_worktree_touches_nothing() {
        let (home, found) = Home::new("mount");
        let mount = found.path.join("target/mnt");
        fs::create_dir_all(&mount).unwrap();
        fs::write(mount.join("keep"), "x\n").unwrap();
        fs::set_permissions(&mount, fs::Permissions::from_mode(0o555)).unwrap();
        let point = fs::canonicalize(&mount).unwrap();
        let table = format!("23 22 0:5 / {} rw - tmpfs tmpfs rw\n", point.display());

        let read = || Ok(table.clone().into_bytes());
        let refused = retire_under(&home.0, &found, &read).unwrap_err();

        assert_eq!(refused, format!("{} is a mount", point.display()));
        let failed = || Err(ErrorKind::PermissionDenied.into());
        let refused = retire_under(&home.0, &found, &failed).unwrap_err();
        assert!(refused.contains("for mounts"), "{refused}");
        assert!(mount.join("keep").exists());
        let mode = fs::metadata(&mount).unwrap().permissions().mode();
        assert_eq!(
            mode & 0o777,
            0o555,
            "nothing is made writable through a mount"
        );
        assert!(home.0.join("repos/o/n/.git/worktrees/1").exists());

        let beside = || Ok(b"23 22 0:5 / /elsewhere rw - tmpfs tmpfs rw\n".to_vec());
        retire_under(&home.0, &found, &beside).unwrap();
        assert!(!found.path.exists());
    }

    #[test]
    fn a_mount_that_appears_after_the_checks_still_stops_the_removal() {
        let (home, found) = Home::new("late-mount");
        removable(&home.0, &found, false).unwrap();
        let point = fs::canonicalize(&found.path).unwrap().join("target");
        fs::create_dir_all(&point).unwrap();
        let table = format!("23 22 0:5 / {} rw - tmpfs tmpfs rw\n", point.display());
        let read = || Ok(table.clone().into_bytes());

        let refused = take_under(&home.0, &found, &read).err().unwrap();

        assert_eq!(refused, format!("{} is a mount", point.display()));
        assert!(found.path.exists());

        // And one that appears once the worktree moved.
        let taken = detached(&home.0, &found, None, false).unwrap();
        let point = fs::canonicalize(&taken.aside).unwrap().join("target");
        let table = format!("23 22 0:5 / {} rw - tmpfs tmpfs rw\n", point.display());
        let read = || Ok(table.clone().into_bytes());
        let refused = dispose_under(&home.0, &taken, &read).unwrap_err();
        assert!(refused.contains("target is a mount"), "{refused}");
        let kept = fs::read_dir(home.0.join("trash")).unwrap();
        let kept: Vec<_> = kept.flatten().map(|entry| entry.path()).collect();
        assert!(kept.len() == 1 && kept[0].join("fixture/HEAD").exists());
    }

    #[test]
    fn a_repository_made_after_the_checks_moves_to_the_trash_whole() {
        let (home, found) = Home::new("late-repository");
        removable(&home.0, &found, false).unwrap();
        let taken = detached(&home.0, &found, None, false).unwrap();
        assert!(!found.path.exists());
        assert!(!home.0.join("repos/o/n/.git/worktrees/1").exists());
        sh(&taken.aside, &["init", "-q", "target/n"]);

        let refused = dispose(&home.0, &taken).unwrap_err();

        assert!(
            refused.ends_with(
                "holds a git repository: it has no remote; it moved to the trash folder"
            ),
            "{refused}"
        );
        assert!(!taken.aside.exists());
        let trash = fs::read_dir(home.0.join("trash")).unwrap().next().unwrap();
        assert!(trash.unwrap().path().join("target/n/.git/HEAD").exists());
    }

    #[test]
    fn a_change_between_the_last_check_and_the_move_puts_the_worktree_back() {
        let (home, found) = Home::new("window");
        removable(&home.0, &found, false).unwrap();
        let mut taken = take(&home.0, &found).unwrap();
        let aside = taken.aside.clone();
        fs::write(aside.join("new"), "x").unwrap();
        let refused = drop_entry(&home.0, &mut taken, None, false).unwrap_err();
        assert_eq!(refused, "untracked files");
        assert!(home.0.join("repos/o/n/.git/worktrees/1").exists());

        // A repository in an ignored folder that the first check did not list.
        fs::remove_file(aside.join("new")).unwrap();
        sh(&aside, &["init", "-q", "target/n"]);
        drop_entry(&home.0, &mut taken, None, false).unwrap();
        let refused = dispose(&home.0, &taken).unwrap_err();
        assert!(
            refused.contains("target/n holds a git repository"),
            "{refused}"
        );
    }

    #[test]
    fn a_late_bare_repository_around_a_tracked_head_moves_to_the_trash() {
        let (home, found) = Home::new("late-bare");
        fs::create_dir_all(found.path.join("half")).unwrap();
        fs::write(found.path.join("half/HEAD"), "x\n").unwrap();
        sh(&found.path, &["add", "."]);
        sh(&found.path, &["commit", "-q", "-m", "half"]);
        let taken = detached(&home.0, &found, None, false).unwrap();
        for folder in ["objects", "refs"] {
            fs::create_dir_all(taken.aside.join("half").join(folder)).unwrap();
        }

        let refused = dispose(&home.0, &taken).unwrap_err();

        assert!(refused.contains("half holds a git repository"), "{refused}");
    }

    #[test]
    fn a_folder_that_took_its_place_moves_to_the_trash_and_the_worktree_goes_back() {
        let (home, found) = Home::new("taken-place");
        let mut taken = take(&home.0, &found).unwrap();
        fs::create_dir_all(found.path.join("theirs")).unwrap();
        fs::write(found.path.join("theirs/file"), "x").unwrap();
        fs::write(taken.aside.join("ours"), "x").unwrap();
        // The task's start waits, although the folder is there.
        let waits = "waits to fetch o/n: the sweep removes a worktree of it";
        let start = || crate::runtime::worktree(&home.0, "o/n", "1", None, false, false);
        assert_eq!(start().unwrap_err(), waits);
        let fetch_waits = || crate::runtime::fetch_waits(&home.0, "o/n", "1");
        assert_eq!(fetch_waits().as_deref(), Some(waits));

        let refused = detach(&home.0, &mut taken, None, true).unwrap_err();

        assert_eq!(
            refused,
            "untracked files; what took its place moved to the trash folder"
        );
        assert!(taken.displaced);
        assert!(found.path.join("ours").exists() && !found.path.join("theirs").exists());
        assert!(in_trash(&home.0, "theirs/file"));
        drop(taken);
        start().unwrap();
    }

    #[test]
    fn a_folder_the_trash_cannot_take_moves_beside_the_worktree() {
        let (home, found) = Home::new("taken-beside");
        fs::write(home.0.join("trash"), "").unwrap();
        let mut taken = take(&home.0, &found).unwrap();
        fs::create_dir_all(&found.path).unwrap();
        fs::write(found.path.join("theirs"), "x").unwrap();

        let refused = detach(&home.0, &mut taken, None, true).unwrap_err();

        assert!(refused.starts_with("something took its place"), "{refused}");
        assert!(found.path.join("fixture/HEAD").exists());
        let beside = fs::read_dir(found.path.parent().unwrap()).unwrap();
        assert!(beside.flatten().any(|at| at.path().join("theirs").exists()));
    }

    #[test]
    fn a_worktree_put_back_while_the_folder_is_away_survives_with_its_nested_repository() {
        for prune in [false, true] {
            let (home, found) = Home::new("put-back");
            let clone = home.0.join("repos/o/n");
            let mut taken = take(&home.0, &found).unwrap();
            let path = found.path.to_str().unwrap();
            if prune {
                sh(&clone, &["worktree", "prune"]);
                sh(&clone, &["worktree", "add", "-q", path, "priory/1"]);
            } else {
                sh(&clone, &["worktree", "add", "-q", "-f", path, "priory/1"]);
            }
            let nested = found.path.join("target/n");
            fs::create_dir_all(&nested).unwrap();
            sh(&nested, &["init", "-q"]);
            sh(&nested, &["commit", "-q", "--allow-empty", "-m", "nested"]);

            let refused = detach(&home.0, &mut taken, None, true).unwrap_err();

            assert!(refused.contains("another worktree took its"), "{refused}");
            assert!(taken.displaced);
            run(git(&nested).args(["rev-parse", "HEAD"])).unwrap();
            run(git(&found.path).args(["status", "--porcelain"])).unwrap();
            assert!(in_trash(&home.0, "fixture/HEAD") && !taken.aside.exists());
        }
    }

    #[test]
    fn a_process_in_the_worktree_stops_the_move_itself() {
        let (home, found) = Home::new("enters");
        let mut sleep = std::process::Command::new("sleep")
            .arg("60")
            .current_dir(&found.path)
            .spawn()
            .unwrap();
        let refused = take(&home.0, &found).err();
        sleep.kill().unwrap();
        sleep.wait().unwrap();
        assert_eq!(refused.as_deref(), Some("a process runs in it"));
        assert!(found.path.exists() && !home.0.join(RECLAIM).exists());
    }
}
