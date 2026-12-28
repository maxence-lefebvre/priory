//! A worktree's git entry: dropping it, taking it with the folder and moving both back.

use super::{
    Files, Found, Taken, files, found_at, in_hand, mountinfo, reclaim_folder, refused_by_git,
    task_of, unmounted, unsettled,
};
use crate::runtime::{as_one, move_aside, read_regular, soon};
use std::fs;
use std::io::ErrorKind;
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Moves what took a worktree's place `path` to the trash, or beside it on another filesystem.
/// Returns where.
pub(super) fn clear(home: &Path, path: &Path) -> Result<String, String> {
    let Err(error) = move_aside(home, path) else {
        return Ok("the trash folder".to_owned());
    };
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let beside = path.with_file_name(format!("{name}-{stamp}"));
    match fs::rename(path, &beside) {
        Ok(()) => Ok(beside.display().to_string()),
        Err(_) => Err(error),
    }
}

/// Whether the entry that the worktree `path` names is gone, as a `git worktree prune` leaves one
/// whose folder is elsewhere.
pub(super) fn lost_entry(path: &Path) -> bool {
    let entry = real(path).and_then(|at| linked(&path.join(".git"), &at));
    entry.is_some_and(|entry| fs::symlink_metadata(entry).is_err())
}

/// Moves `path` to the trash, or to `aside` on another filesystem, since a run's start deletes a
/// worktree without its entry. Returns `reason` and where it is.
pub(super) fn trashed(home: &Path, path: &Path, aside: &Path, reason: String) -> String {
    match move_aside(home, path) {
        Ok(_) => {
            format!("{reason}; its entry in the clone is gone, so it moved to the trash folder")
        }
        Err(error) => match fs::rename(path, aside) {
            Ok(()) => format!("{reason}; {error}; it stays in {}", aside.display()),
            Err(_) => format!("{reason}; {error}"),
        },
    }
}

/// Checks the moved folder, which no later change reaches by the old path, and drops its entry in
/// the clone.
/// `branch` says the branch goes too, which the sweep judged on `priory/<id>` only.
pub(super) fn drop_entry(
    home: &Path,
    taken: &mut Taken,
    tip: Option<&str>,
    branch: bool,
) -> Result<(), String> {
    let failed = |error| format!("cannot move {}: {error}", taken.aside.display());
    unmounted(&taken.aside, &mountinfo)?;
    let link = taken.aside.join(".git");
    let entry = entry_of(home, &taken.found, &link)
        .ok_or_else(|| format!("{} has no entry in its clone", taken.found.path.display()))?;
    // Held open, so no entry that git makes in its place gets its inode.
    let handle = fs::File::open(&entry)
        .and_then(|file| Ok((file.metadata()?, file)))
        .map_err(|error| format!("cannot open {}: {error}", entry.display()))?;
    let moved = Found {
        path: fs::canonicalize(&taken.aside).map_err(failed)?,
        entry: Some(entry.clone()),
        ..taken.found.clone()
    };
    taken.files = as_one(|| checked(home, &moved, tip, branch))?;
    if !whole(&entry) {
        return Err(format!("{} is not whole", entry.display()));
    }
    free(&taken.found.path)?;
    // Before the entry goes, so a daemon that stops in between leaves a folder the sweep can delete.
    let kept = kept_link(&taken.aside);
    fs::rename(&link, &kept).map_err(failed)?;
    match take_entry(taken, &entry, &handle.0) {
        Ok(gone) => {
            // A start's `git worktree prune` takes what stays of it.
            let _ = fs::remove_dir_all(gone);
            let _ = fs::remove_file(kept);
            Ok(())
        }
        Err(reason) => {
            fs::rename(&kept, &link)
                .map_err(|error| format!("cannot move {}: {error}", kept.display()))?;
            Err(reason)
        }
    }
}

/// Refuses a worktree's place that something took.
fn free(path: &Path) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!("cannot check {}: {error}", path.display())),
        Ok(_) => Err(format!("something took its place {}", path.display())),
    }
}

/// Renames the checked `entry`, whose folder is `checked`, out of git's way, and returns where. What
/// a git changed since its check puts it back.
fn take_entry(taken: &Taken, entry: &Path, checked: &fs::Metadata) -> Result<PathBuf, String> {
    let failed = |error| format!("cannot move {}: {error}", entry.display());
    let name = taken
        .aside
        .file_name()
        .unwrap_or_default()
        .to_string_lossy();
    let gone = entry.with_file_name(format!("removed-{name}"));
    fs::rename(entry, &gone).map_err(failed)?;
    let same = fs::symlink_metadata(&gone)
        .is_ok_and(|meta| (meta.dev(), meta.ino()) == (checked.dev(), checked.ino()));
    let unlocked = fs::symlink_metadata(gone.join("locked")).is_err();
    let place = real(&taken.found.path);
    let names = named(&gone).and_then(|path| real(&path));
    let reason = match free(&taken.found.path) {
        Err(reason) => reason,
        Ok(()) if same && unlocked && place.is_some() && names == place => return Ok(gone),
        Ok(()) => format!("{} changed during the sweep", entry.display()),
    };
    // Not over the entry of a worktree git just added.
    if fs::symlink_metadata(entry).is_err() {
        fs::rename(&gone, entry).map_err(failed)?;
    }
    Err(reason)
}

/// Where the `.git` of the folder `aside` waits until the folder is gone.
fn kept_link(aside: &Path) -> PathBuf {
    aside.with_extension("link")
}

/// Whether `entry`, of a worktree in its clone, has all git needs of it.
fn whole(entry: &Path) -> bool {
    ["HEAD", "commondir", "gitdir", "index"]
        .iter()
        .all(|file| fs::symlink_metadata(entry.join(file)).is_ok())
}

/// `path` without its `.` and `..`, for one whose folders are gone.
fn normal(path: &Path) -> PathBuf {
    let mut normal = PathBuf::new();
    for part in path.components() {
        match part {
            Component::ParentDir => {
                normal.pop();
            }
            Component::CurDir => {}
            part => normal.push(part),
        }
    }
    normal
}

fn read_line(path: &Path) -> Option<String> {
    let read = String::from_utf8(read_regular(path, 1 << 16).ok()?).ok()?;
    Some(read.trim_end_matches(['\n', '\r']).to_owned())
}

/// The entry that `link`, the `.git` of a worktree that was at `at`, names.
fn linked(link: &Path, at: &Path) -> Option<PathBuf> {
    let read = read_line(link)?;
    Some(normal(&at.join(read.strip_prefix("gitdir: ")?)))
}

/// The worktree that `entry` in its clone names.
fn named(entry: &Path) -> Option<PathBuf> {
    let link = normal(&entry.join(read_line(&entry.join("gitdir"))?));
    Some(link.parent()?.to_path_buf())
}

/// Where a path whose folder may be gone really is.
pub(super) fn real(path: &Path) -> Option<PathBuf> {
    Some(
        fs::canonicalize(path.parent()?)
            .ok()?
            .join(path.file_name()?),
    )
}

/// The entry in the clone of the worktree `found`, whose `.git` moved to `link`. An agent can write
/// that file, so it counts only when the entry is the clone's and names the worktree.
pub(super) fn entry_of(home: &Path, found: &Found, link: &Path) -> Option<PathBuf> {
    let from = real(&found.path)?;
    let entry = real(&linked(link, &from)?)?;
    let registry = fs::canonicalize(found.clone_in(home).join(".git/worktrees")).ok()?;
    let folder = fs::symlink_metadata(&entry).is_ok_and(|meta| meta.is_dir());
    let ours = entry.parent() == Some(&registry) && real(&named(&entry)?)? == from;
    (folder && ours).then_some(entry)
}

/// The files of the worktree, when nothing but its walk would keep it.
pub(super) fn checked(
    home: &Path,
    found: &Found,
    tip: Option<&str>,
    branch: bool,
) -> Result<Files, String> {
    let files = files(found)?;
    if let Some(reason) = refused_by_git(found, &files)? {
        return Err(reason);
    }
    let head = soon(found.git().args(["rev-parse", "HEAD"]))?;
    if tip.is_some_and(|tip| tip != head.trim()) {
        return Err("its HEAD moved during the sweep".to_owned());
    }
    // A sweep that keeps the branch judged that HEAD on any branch; a retirement judged none.
    unsettled(home, found, &[], tip.is_some() && !branch)?.map_or(Ok(files), Err)
}

/// Moves a worktree back that a stopped daemon left at `aside` before its entry in the clone went,
/// when nothing took its place. Returns whether it did.
pub fn moved_back(home: &Path, aside: &Path) -> bool {
    back(home, aside).is_some()
}

pub(super) fn back(home: &Path, aside: &Path) -> Option<()> {
    let (link, kept) = (aside.join(".git"), kept_link(aside));
    let waits = fs::symlink_metadata(&link).is_err();
    // A relative link leads from a worktree's folder, which are all as deep.
    let at = fs::canonicalize(home).ok()?.join("worktrees/o/n/t");
    let entry = linked(if waits { &kept } else { &link }, &at)?;
    let from = named(&entry)?;
    let found = found_at(home, &from)?;
    // An agent can write both files, so they choose no place but the free one of this task.
    let task = task_of_aside(aside)?;
    let ours = task_of(&found.name) == Some(task)
        && entry_of(home, &found, if waits { &kept } else { &link }).as_ref()
            == Some(&real(&entry)?);
    if !ours || fs::symlink_metadata(&from).is_ok() {
        return None;
    }
    if waits {
        // Git began to delete an entry that is not whole, after every check passed.
        if !whole(&entry) {
            return None;
        }
        fs::rename(&kept, &link).ok()?;
    }
    fs::rename(aside, from).ok()
}

/// The task that `aside` in `home/reclaim` is named after.
fn task_of_aside(aside: &Path) -> Option<i64> {
    let name = aside.file_name()?.to_str()?;
    name.split_once('-')?.0.parse().ok()
}

/// Deletes the links in `home/reclaim` whose folder is gone.
pub fn drop_links(home: &Path) {
    let Ok(folder) = reclaim_folder(home) else {
        return;
    };
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        let aside = path.with_extension("");
        let ours = path
            .extension()
            .is_some_and(|extension| extension == "link")
            && aside
                .file_name()
                .is_some_and(|name| reclaim_name(&name.to_string_lossy()));
        if ours && fs::symlink_metadata(&aside).is_err() && !in_hand(&aside) {
            let _ = fs::remove_file(path);
        }
    }
}

/// Whether the daemon gave `name` in `home/reclaim`: a task and nanoseconds, which have 18 digits or
/// more.
pub fn reclaim_name(name: &str) -> bool {
    let digits =
        |part: &str, least| part.len() >= least && part.bytes().all(|byte| byte.is_ascii_digit());
    name.split_once('-')
        .is_some_and(|(task, nanoseconds)| digits(task, 1) && digits(nanoseconds, 18))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::worktrees::tests::{Home, detached, sh};
    use crate::worktrees::{
        Found, RECLAIM, aside, detach, discard, removable, remove_checkout, retire, take,
    };
    use std::fs;

    #[test]
    fn an_entry_that_changed_after_its_check_goes_back() {
        let (home, found) = Home::new("changed-entry");
        let clone = home.0.join("repos/o/n");
        let entry = clone.join(".git/worktrees/1");
        let taken = take(&home.0, &found).unwrap();
        let handle = fs::File::open(&entry).unwrap();
        let checked = handle.metadata().unwrap();

        // A worktree that git put back and a person deleted, so the place is free again.
        let path = found.path.to_str().unwrap();
        sh(&clone, &["worktree", "add", "-q", "-f", path, "priory/1"]);
        let refused = take_entry(&taken, &entry, &checked).unwrap_err();
        assert!(refused.starts_with("something took its place"), "{refused}");
        fs::remove_dir_all(&found.path).unwrap();
        let refused = take_entry(&taken, &entry, &checked).unwrap_err();
        assert!(refused.ends_with("changed during the sweep"), "{refused}");

        let checked = fs::metadata(&entry).unwrap();
        fs::write(entry.join("locked"), "").unwrap();
        take_entry(&taken, &entry, &checked).unwrap_err();
        fs::remove_file(entry.join("locked")).unwrap();
        let gitdir = fs::read(entry.join("gitdir")).unwrap();
        fs::write(entry.join("gitdir"), "/elsewhere/.git\n").unwrap();
        take_entry(&taken, &entry, &checked).unwrap_err();
        fs::write(entry.join("gitdir"), gitdir).unwrap();

        let gone = take_entry(&taken, &entry, &checked).unwrap();
        assert!(gone.join("HEAD").exists() && !entry.exists());
        // As a daemon that stops here leaves it.
        sh(&clone, &["worktree", "prune"]);
        assert!(!gone.exists());
    }

    #[test]
    fn a_worktree_a_stopped_daemon_moved_goes_back_while_its_entry_is_there() {
        let (home, found) = Home::new("stopped");
        let moved = aside(&home.0, &found.path, 1).unwrap();
        fs::create_dir_all(&found.path).unwrap();
        assert!(!moved_back(&home.0, &moved), "its place is taken");
        fs::remove_dir(&found.path).unwrap();
        assert!(moved_back(&home.0, &moved));
        removable(&home.0, &found, false).unwrap();

        // Nor does one of another task, or one outside the clone's entries.
        let moved = aside(&home.0, &found.path, 2).unwrap();
        assert!(!moved_back(&home.0, &moved), "the folder is task 2's");
        fs::rename(&moved, &found.path).unwrap();
        let moved = aside(&home.0, &found.path, 1).unwrap();
        let registry = home.0.join("repos/o/n/.git/worktrees/1");
        let link = fs::read(moved.join(".git")).unwrap();
        let forged = home.0.join("forged");
        fs::create_dir_all(&forged).unwrap();
        fs::copy(registry.join("gitdir"), forged.join("gitdir")).unwrap();
        fs::write(
            moved.join(".git"),
            format!("gitdir: {}\n", forged.display()),
        )
        .unwrap();
        assert!(!moved_back(&home.0, &moved), "the entry is not the clone's");
        fs::write(moved.join(".git"), link).unwrap();
        assert!(moved_back(&home.0, &moved));

        // An entry that names another place moves nothing there.
        let moved = aside(&home.0, &found.path, 1).unwrap();
        let outside = home.0.join("outside");
        let entry = home.0.join("repos/o/n/.git/worktrees/1/gitdir");
        fs::write(entry, format!("{}/.git\n", outside.display())).unwrap();
        assert!(!moved_back(&home.0, &moved));
        assert!(!outside.exists() && moved.exists());
    }

    #[test]
    fn a_link_to_another_entry_of_the_clone_moves_the_worktree_back() {
        let (home, found) = Home::new("other-entry");
        let clone = home.0.join("repos/o/n");
        let other = home.0.join("worktrees/o/n/2");
        let other = other.to_str().unwrap();
        sh(&clone, &["worktree", "add", "-q", "-b", "priory/2", other]);
        let entry = clone.join(".git/worktrees/2");
        fs::write(
            found.path.join(".git"),
            format!("gitdir: {}\n", entry.display()),
        )
        .unwrap();
        let refused = detached(&home.0, &found, None, true).err().unwrap();
        assert!(refused.contains("has no entry"), "{refused}");
        assert!(entry.exists() && found.path.join(".git").exists());
    }

    #[test]
    fn a_worktree_with_relative_links_goes_or_moves_back_whole() {
        let (home, found) = Home::new("relative");
        // As `worktree.useRelativePaths` writes them, which git before 2.48 does not.
        let entry = home.0.join("repos/o/n/.git/worktrees/1");
        let link = "gitdir: ../../../../repos/o/n/.git/worktrees/1\n";
        fs::write(found.path.join(".git"), link).unwrap();
        let gitdir = "../../../../../../worktrees/o/n/1/.git\n";
        fs::write(entry.join("gitdir"), gitdir).unwrap();
        removable(&home.0, &found, false).unwrap();

        fs::write(found.path.join("new"), "x").unwrap();
        let refused = detached(&home.0, &found, None, true).err().unwrap();
        assert_eq!(refused, "untracked files");
        fs::remove_file(found.path.join("new")).unwrap();
        removable(&home.0, &found, false).unwrap();

        let moved = aside(&home.0, &found.path, 1).unwrap();
        assert!(moved_back(&home.0, &moved));
        removable(&home.0, &found, false).unwrap();

        retire(&home.0, &found).unwrap();
        assert!(!found.path.exists() && !entry.exists());
    }

    #[test]
    fn a_worktree_whose_entry_a_prune_dropped_as_it_moved_goes_to_the_trash_whole() {
        for relative in [false, true] {
            let (home, found) = Home::new("pruned");
            let clone = home.0.join("repos/o/n");
            fs::write(found.path.join("new"), "x").unwrap();
            if relative {
                let link = "gitdir: ../../../../repos/o/n/.git/worktrees/1\n";
                fs::write(found.path.join(".git"), link).unwrap();
            }
            let mut taken = take(&home.0, &found).unwrap();
            sh(&clone, &["worktree", "prune"]);

            let refused = detach(&home.0, &mut taken, None, true).unwrap_err();

            assert!(refused.contains("moved to the trash folder"), "{refused}");
            assert!(!found.path.exists());
            let trash = fs::read_dir(home.0.join("trash")).unwrap().next().unwrap();
            assert!(trash.unwrap().path().join("new").exists());
            drop(taken);
            crate::runtime::worktree(&home.0, "o/n", "1", None, false, false).unwrap();
        }
    }

    #[test]
    fn a_pruned_worktree_the_trash_cannot_take_stays_out_of_a_starts_way() {
        let (home, found) = Home::new("no-trash");
        fs::write(found.path.join("new"), "x").unwrap();
        // A rename into another filesystem fails as this does.
        fs::write(home.0.join("trash"), "").unwrap();
        let mut taken = take(&home.0, &found).unwrap();
        let clone = home.0.join("repos/o/n");
        sh(&clone, &["worktree", "prune"]);

        detach(&home.0, &mut taken, None, true).unwrap_err();

        assert!(!found.path.exists() && taken.aside.join("new").exists());
    }

    #[test]
    fn a_daemon_stopped_around_the_entrys_delete_loses_nothing_it_did_not_delete() {
        let (home, found) = Home::new("stopped-late");
        let stop = || {
            let taken = take(&home.0, &found).unwrap();
            fs::rename(taken.aside.join(".git"), kept_link(&taken.aside)).unwrap();
            taken.aside.clone()
        };
        let aside = stop();
        drop_links(&home.0);
        assert!(moved_back(&home.0, &aside), "git had not begun");
        assert!(!kept_link(&aside).exists());
        removable(&home.0, &found, false).unwrap();

        let aside = stop();
        fs::remove_file(home.0.join("repos/o/n/.git/worktrees/1/HEAD")).unwrap();
        assert!(!moved_back(&home.0, &aside), "git had begun");
        drop_links(&home.0);
        assert!(kept_link(&aside).exists(), "its folder is there");
        discard(&aside).unwrap();
        let foreign = home.0.join(RECLAIM).join("notes.link");
        fs::write(&foreign, "").unwrap();
        drop_links(&home.0);
        assert!(!kept_link(&aside).exists() && foreign.exists());
    }

    #[test]
    fn a_start_waits_to_add_a_worktree_back_while_the_sweep_drops_its_entry() {
        let (home, found) = Home::new("start-waits");
        let mut taken = take(&home.0, &found).unwrap();
        let waits = "waits to fetch o/n: the sweep removes a worktree of it";
        let start = || crate::runtime::worktree(&home.0, "o/n", "1", None, false, false);
        let fetch_waits = || crate::runtime::fetch_waits(&home.0, "o/n", "1");
        assert_eq!(start().unwrap_err(), waits);
        assert_eq!(fetch_waits().as_deref(), Some(waits));
        assert!(home.0.join("repos/o/n/.git/worktrees/1").exists());

        detach(&home.0, &mut taken, None, false).unwrap();

        assert_eq!(
            fetch_waits(),
            None,
            "the delete of its files holds no start"
        );
        start().unwrap();
        assert!(found.path.join("fixture/HEAD").exists());
    }

    #[test]
    fn a_home_behind_a_symlink_loses_the_worktree_and_its_entry() {
        let (home, _) = Home::new("linked");
        let link = home.0.with_extension("link");
        let _ = fs::remove_file(&link);
        std::os::unix::fs::symlink(&home.0, &link).unwrap();
        let found = Found {
            path: link.join("worktrees/o/n/1"),
            repo: "o/n".to_owned(),
            name: "1".to_owned(),
            entry: None,
        };

        retire(&link, &found).unwrap();

        fs::remove_file(&link).unwrap();
        assert!(!home.0.join("worktrees/o/n/1").exists());
        assert!(!home.0.join("repos/o/n/.git/worktrees/1").exists());
    }

    #[test]
    fn a_checkout_whose_folder_is_gone_loses_its_entry() {
        let (home, found) = Home::new("gone-checkout");
        let clone = home.0.join("repos/o/n");
        fs::remove_dir_all(&found.path).unwrap();

        remove_checkout(&clone, &found.path).unwrap();

        assert!(!clone.join(".git/worktrees/1").exists());
    }

    /// Gives the clone of `home` an origin, so a start on a new branch fetches it.
    fn with_origin(home: &Home) {
        let clone = home.0.join("repos/o/n");
        let origin = home.0.join("origin.git");
        sh(
            &home.0,
            &[
                "clone",
                "-q",
                "--bare",
                clone.to_str().unwrap(),
                origin.to_str().unwrap(),
            ],
        );
        sh(
            &clone,
            &["remote", "add", "origin", origin.to_str().unwrap()],
        );
        sh(&clone, &["fetch", "-q", "origin"]);
        sh(&clone, &["remote", "set-head", "origin", "--auto"]);
    }

    #[test]
    fn a_kept_worktree_starts_while_a_fetch_holds_its_clone() {
        let (home, _found) = Home::new("kept-while-fetching");
        let lock = crate::runtime::fetching(&home.0.join("repos/o/n"));
        let fetch = lock.lock().unwrap();
        let dir = home.0.clone();
        let (sent, started) = std::sync::mpsc::channel();
        let start = std::thread::spawn(move || {
            let kept = crate::runtime::worktree(&dir, "o/n", "1", None, false, false);
            sent.send(kept.map(|(_, _, added)| added)).unwrap();
        });

        let kept = started.recv_timeout(std::time::Duration::from_secs(10));
        drop(fetch);
        start.join().unwrap();

        assert!(
            matches!(kept, Ok(Ok(crate::runtime::Added::Kept(None)))),
            "{kept:?}"
        );
    }

    #[test]
    fn a_worktree_folder_on_another_filesystem_is_made_and_kept() {
        let (home, _found) = Home::new("other-filesystem");
        with_origin(&home);
        let other = PathBuf::from(format!("/dev/shm/priory-worktrees-{}", std::process::id()));
        fs::create_dir_all(&other).unwrap();
        fs::remove_dir_all(home.0.join("worktrees")).unwrap();
        std::os::unix::fs::symlink(&other, home.0.join("worktrees")).unwrap();

        let made = crate::runtime::worktree(&home.0, "o/n", "3", None, false, false);
        let kept = crate::runtime::worktree(&home.0, "o/n", "3", None, false, false);
        let _ = fs::remove_dir_all(&other);

        assert!(
            matches!(made, Ok((_, _, crate::runtime::Added::New(_)))),
            "{made:?}"
        );
        assert!(
            matches!(kept, Ok((_, _, crate::runtime::Added::Kept(None)))),
            "{kept:?}"
        );
    }

    #[test]
    fn an_unmade_worktree_goes_with_its_new_branch_and_one_added_back_keeps_its_branch() {
        let (home, found) = Home::new("unmade");
        with_origin(&home);
        let clone = home.0.join("repos/o/n");
        crate::runtime::worktree(&home.0, "o/n", "2", None, false, false).unwrap();

        crate::runtime::clear_unmade(&home.0, "o/n", "2", true).unwrap();
        crate::runtime::clear_unmade(&home.0, "o/n", "1", false).unwrap();

        assert!(!home.0.join("worktrees/o/n/2").exists());
        assert!(!crate::runtime::branch_held(&home.0, "o/n", "2"));
        assert!(!clone.join(".git/worktrees/2").exists());
        assert!(!found.path.exists());
        assert!(crate::runtime::branch_held(&home.0, "o/n", "1"));
        let again = crate::runtime::worktree(&home.0, "o/n", "2", None, false, false);
        assert!(
            matches!(again, Ok((_, _, crate::runtime::Added::New(_)))),
            "{again:?}"
        );
    }
}
