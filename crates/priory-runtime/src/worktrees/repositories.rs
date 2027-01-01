//! The walk that finds a repository a worktree would lose, and its cache.

use super::{Found, Mounts, downloaded, occupied, scratch, unmounted};
#[cfg(not(target_os = "linux"))]
use crate::room::{TOOL, tool};
#[cfg(not(target_os = "linux"))]
use crate::runtime::within;
#[cfg(target_os = "linux")]
use crate::runtime::{O_DIRECTORY, O_NOFOLLOW, O_PATH};
use crate::runtime::{git, soon, soon_raw};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
#[cfg(target_os = "linux")]
use std::os::{fd::AsRawFd, unix::fs::OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// How long a run's start walks the files of a folder without its gitdir.
pub(super) const WALK: Duration = Duration::from_secs(10);

pub(super) fn slow_walk(path: &Path) -> String {
    format!(
        "{}: its files take over {}s to check",
        path.display(),
        WALK.as_secs()
    )
}

fn holds_repository(folder: &Path) -> String {
    format!("{} holds a git repository", folder.display())
}

/// A repository that keeps a worktree, with why it is no downloaded copy when a walk checked it.
#[derive(Clone)]
pub(super) struct Kept {
    pub(super) folder: PathBuf,
    why: Option<String>,
}

impl Kept {
    fn plain(folder: &Path) -> Kept {
        Kept {
            folder: folder.to_path_buf(),
            why: None,
        }
    }

    /// The repository in `folder`, unless it is a downloaded copy.
    fn unless_copy(folder: &Path) -> Option<Kept> {
        let why = downloaded(folder).err()?;
        Some(Kept {
            folder: folder.to_path_buf(),
            why: Some(why),
        })
    }

    pub(super) fn refusal(&self) -> String {
        match &self.why {
            Some(why) => format!("{}: {why}", holds_repository(&self.folder)),
            None => holds_repository(&self.folder),
        }
    }
}

/// Refuses a folder that holds a repository (see `repository_in`), or one it cannot walk by `deadline`.
pub(super) fn no_repository(
    path: &Path,
    root: Option<&Path>,
    deadline: Option<Instant>,
    copies: bool,
) -> Result<(), String> {
    match repository_in(path, root, deadline, copies)? {
        Some(kept) => Err(kept.refusal()),
        None => Ok(()),
    }
}

/// What `folder` is when its mode keeps the user `own` gives, its owner, from reading it.
fn closed(folder: &Path, own: fn() -> u32) -> std::io::Result<Option<fs::Metadata>> {
    let meta = fs::symlink_metadata(folder)?;
    let closed = meta.is_dir() && meta.permissions().mode() & 0o500 != 0o500 && meta.uid() == own();
    Ok(closed.then_some(meta))
}

/// Lets its owner read the folder, which was `seen` under the real path `root`. The handle keeps a
/// symlink that takes the place of the folder or of one above it from leading the change elsewhere.
#[cfg(target_os = "linux")]
fn open_folder(root: &Path, folder: &Path, seen: &fs::Metadata) -> std::io::Result<()> {
    let handle = fs::OpenOptions::new()
        .read(true)
        .custom_flags(O_PATH | O_NOFOLLOW | O_DIRECTORY)
        .open(folder)?;
    let meta = handle.metadata()?;
    // `fchmod` refuses an O_PATH handle.
    let link = format!("/proc/self/fd/{}", handle.as_raw_fd());
    if (meta.dev(), meta.ino()) != (seen.dev(), seen.ino())
        || !fs::read_link(&link)?.starts_with(root)
    {
        return Err(std::io::Error::other("it changed during the check"));
    }
    let mode = meta.permissions().mode() | 0o700;
    fs::set_permissions(link, fs::Permissions::from_mode(mode))
}

/// Lets its owner read the folder, which was `seen`. macOS opens no folder that it cannot read, so
/// `chmod -h` keeps a symlink in its place from leading the change elsewhere, but not one above it.
#[cfg(not(target_os = "linux"))]
fn open_folder(_root: &Path, folder: &Path, seen: &fs::Metadata) -> std::io::Result<()> {
    let mode = format!("{:o}", seen.permissions().mode() & 0o7777 | 0o700);
    within(tool("chmod", &["-h", &mode]).arg(folder), TOOL)
        .map(drop)
        .map_err(std::io::Error::other)
}

/// Opens the folders of the worktree, since git passes over the files of one it cannot read. Opens one
/// only while no process runs in the worktree and no mount is there. Returns whether it opened one, and
/// the first that it could not read or open.
pub(super) fn open_all(
    worktree: &Path,
    mounts: Mounts,
    own: fn() -> u32,
) -> Result<(bool, Result<(), String>), String> {
    let unread = |folder: &Path, error| format!("cannot read {}: {error}", folder.display());
    let root = fs::canonicalize(worktree).map_err(|error| unread(worktree, error))?;
    let (mut opened, mut failed) = (false, None);
    let open = |folder: &Path| -> Result<bool, String> {
        let Some(seen) = closed(folder, own).map_err(|error| unread(folder, error))? else {
            return Ok(false);
        };
        if occupied(worktree)? {
            return Err("a process runs in it".to_owned());
        }
        unmounted(worktree, mounts)?;
        open_folder(&root, folder, &seen).map_err(|error| unread(folder, error))?;
        Ok(true)
    };
    let mut folders = vec![worktree.to_path_buf()];
    while let Some(folder) = folders.pop() {
        match open(&folder) {
            Ok(now) => opened |= now,
            Err(reason) => {
                failed.get_or_insert(reason);
                continue;
            }
        }
        for (entry, is_folder) in entries(&folder, &mut failed) {
            if is_folder {
                folders.push(entry.path());
            }
        }
    }
    Ok((opened, failed.map_or(Ok(()), Err)))
}

/// The entries of `folder` and whether each is a folder. `failed` takes why one cannot be read.
fn entries<'a>(
    folder: &'a Path,
    failed: &'a mut Option<String>,
) -> impl Iterator<Item = (fs::DirEntry, bool)> + 'a {
    let (listed, error) = match fs::read_dir(folder) {
        Ok(listed) => (Some(listed), None),
        Err(error) => (None, Some(Err(error))),
    };
    listed
        .into_iter()
        .flatten()
        .chain(error)
        .filter_map(move |entry| {
            entry
                .and_then(|entry| Ok((entry.file_type()?.is_dir(), entry)))
                .map(|(is_folder, entry)| (entry, is_folder))
                .map_err(|error| {
                    failed.get_or_insert_with(|| {
                        format!("cannot read {}: {error}", folder.display())
                    });
                })
                .ok()
        })
}

/// The first folder at or under `path` with a `.git` entry or a bare repository in it, except in a
/// cargo target's `tmp` (see `scratch`, with the worktree `root`). With `copies`, a downloaded copy
/// (see `downloaded`) does not count, and the walk goes on in its work tree. It looks past a folder
/// it cannot read, and fails when it finds none.
fn repository_in(
    path: &Path,
    root: Option<&Path>,
    deadline: Option<Instant>,
    copies: bool,
) -> Result<Option<Kept>, String> {
    let mut failed = None;
    let mut folders = vec![path.to_path_buf()];
    while let Some(folder) = folders.pop() {
        let scratch = scratch(root, &folder);
        for (entry, is_folder) in entries(&folder, &mut failed) {
            if deadline.is_some_and(|deadline| crate::clock::stopwatch() >= deadline) {
                return Err(slow_walk(path));
            }
            if entry.file_name() == ".git" {
                if !copies {
                    return Ok(Some(Kept::plain(&folder)));
                }
                if let Some(kept) = Kept::unless_copy(&folder) {
                    return Ok(Some(kept));
                }
                continue;
            }
            if entry.file_name() == "HEAD" && bare(&folder) {
                return Ok(Some(Kept::plain(&folder)));
            }
            if is_folder && Some(entry.path()) != scratch {
                folders.push(entry.path());
            }
        }
    }
    failed.map_or(Ok(None), Err)
}

/// Whether `folder` still is a repository.
pub(super) fn repository(folder: &Path) -> bool {
    fs::symlink_metadata(folder.join(".git")).is_ok() || bare(folder)
}

/// Whether `folder` is laid out as a bare repository.
pub(super) fn bare(folder: &Path) -> bool {
    ["HEAD", "objects", "refs"]
        .iter()
        .all(|name| fs::symlink_metadata(folder.join(name)).is_ok())
}

/// The files of a worktree as its index and its ignore rules list them, relative to it.
#[derive(Default)]
pub(super) struct Files {
    tracked: Vec<PathBuf>,
    ignored: Vec<PathBuf>,
    /// The index names a submodule.
    pub(super) submodule: bool,
}

pub(super) fn files(found: &Found) -> Result<Files, String> {
    let path = |name: &[u8]| PathBuf::from(std::ffi::OsString::from_vec(name.to_vec()));
    let staged = soon_raw(found.git().args(["ls-files", "--stage", "-z"]))?;
    let staged: Vec<_> = staged
        .split(|byte| *byte == 0)
        .filter_map(|entry| {
            let tab = entry.iter().position(|byte| *byte == b'\t')?;
            Some((&entry[..tab], &entry[tab + 1..]))
        })
        .collect();
    let ignored = soon_raw(found.git().args([
        "--no-optional-locks",
        "ls-files",
        "--others",
        "--ignored",
        "--exclude-standard",
        "--directory",
        "-z",
    ]))?;
    Ok(Files {
        submodule: staged.iter().any(|(mode, _)| mode.starts_with(b"160000 ")),
        tracked: staged.iter().map(|(_, file)| path(file)).collect(),
        ignored: ignored
            .split(|byte| *byte == 0)
            .filter(|entry| !entry.is_empty())
            .map(path)
            .collect(),
    })
}

/// A repository the branch of the worktree does not hold: one in an ignored file, as
/// `repository_in` finds it, or a `.git` in a folder of tracked files. A tracked folder laid out as a
/// bare repository is on the branch. It walks every ignored file, so call it off the tick.
fn unsaved_repository(worktree: &Path, files: &Files) -> Result<Option<Kept>, String> {
    let folders: HashSet<&Path> = files
        .tracked
        .iter()
        .flat_map(|file| file.ancestors().skip(1))
        .filter(|folder| !folder.as_os_str().is_empty())
        .collect();
    for folder in folders {
        let folder = worktree.join(folder);
        if fs::symlink_metadata(folder.join(".git")).is_ok() {
            return Ok(Some(Kept::plain(&folder)));
        }
    }
    let mut failed = None;
    for entry in &files.ignored {
        let path = worktree.join(entry);
        let held = fs::symlink_metadata(&path)
            .map_err(|error| format!("cannot read {}: {error}", path.display()))
            .and_then(|meta| match meta.is_dir() {
                true => repository_in(&path, Some(worktree), None, true),
                false => Ok(None),
            });
        match held {
            Ok(None) => {}
            Ok(Some(kept)) => return Ok(Some(kept)),
            Err(reason) => {
                failed.get_or_insert(reason);
            }
        }
        let part = ["HEAD", "objects", "refs"]
            .iter()
            .any(|name| path.file_name().is_some_and(|file| file == *name));
        if let Some(parent) = path.parent().filter(|parent| part && bare(parent)) {
            return Ok(Some(Kept::plain(parent)));
        }
    }
    failed.map_or(Ok(None), Err)
}

/// As `unsaved_repository`, in every folder, so it also finds what appeared after `files` was read.
/// A downloaded copy counts when no ignored file holds it.
pub(super) fn repository_left(root: &Path, files: &Files) -> Result<Option<Kept>, String> {
    let ignored: HashSet<&Path> = files.ignored.iter().map(PathBuf::as_path).collect();
    let tracked: HashSet<&Path> = files
        .tracked
        .iter()
        .flat_map(|file| file.ancestors())
        .collect();
    let mut folders = vec![root.to_path_buf()];
    while let Some(folder) = folders.pop() {
        let unread = |error| format!("cannot read {}: {error}", folder.display());
        let at = folder.strip_prefix(root).unwrap_or(&folder);
        let on_branch = || {
            ["HEAD", "objects", "refs"].iter().all(|name| {
                let part = at.join(name);
                tracked.contains(part.as_path()) && !ignored.contains(part.as_path())
            })
        };
        // It opens none: git listed nothing of a closed one, so a file in it can be untracked.
        let scratch = at
            .ancestors()
            .any(|part| ignored.contains(part))
            .then(|| scratch(Some(root), &folder))
            .flatten();
        let in_ignored = at.ancestors().any(|part| ignored.contains(part));
        for entry in fs::read_dir(&folder).map_err(unread)? {
            let entry = entry.map_err(unread)?;
            let name = entry.file_name();
            if name == ".git" {
                if !in_ignored {
                    return Ok(Some(Kept::plain(&folder)));
                }
                if let Some(kept) = Kept::unless_copy(&folder) {
                    return Ok(Some(kept));
                }
                continue;
            }
            if name == "HEAD" && bare(&folder) && !on_branch() {
                return Ok(Some(Kept::plain(&folder)));
            }
            if entry.file_type().map_err(unread)?.is_dir() && Some(entry.path()) != scratch {
                folders.push(entry.path());
            }
        }
    }
    Ok(None)
}

/// A walk that found a repository.
pub(super) struct Walk {
    /// The worktree's HEAD, index and the folders down to the repository, hashed.
    of: u64,
    kept: Kept,
}

static WALKS: Mutex<Option<HashMap<PathBuf, Walk>>> = Mutex::new(None);

pub(super) fn walks() -> MutexGuard<'static, Option<HashMap<PathBuf, Walk>>> {
    WALKS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// What a kept answer depends on: HEAD, the index, and each folder from the worktree to `folder`.
fn mark(worktree: &Path, folder: &Path) -> Result<u64, String> {
    use std::os::unix::fs::MetadataExt;
    let head = soon(git(worktree).args(["rev-parse", "HEAD"]))?;
    let index =
        soon(git(worktree).args(["rev-parse", "--path-format=absolute", "--git-path", "index"]))?;
    let mut hasher = DefaultHasher::new();
    head.hash(&mut hasher);
    let folders = folder
        .ancestors()
        .take_while(|part| part.starts_with(worktree));
    for path in std::iter::once(Path::new(index.trim())).chain(folders) {
        let meta = fs::symlink_metadata(path)
            .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
        (meta.ino(), meta.mtime(), meta.mtime_nsec(), meta.size()).hash(&mut hasher);
    }
    Ok(hasher.finish())
}

/// The repository the last walk found, while what kept the worktree did not change. A clone that
/// became a downloaded copy, such as by a push, calls for the walk again.
pub(super) fn known(worktree: &Path) -> Option<Kept> {
    let known = walks()
        .as_ref()
        .and_then(|walks| walks.get(worktree))
        .map(|walk| (walk.of, walk.kept.clone()));
    let (of, kept) = known?;
    let folder = &kept.folder;
    if !repository(folder) || mark(worktree, folder) != Ok(of) {
        return None;
    }
    if fs::symlink_metadata(folder.join(".git")).is_err() {
        return Some(kept);
    }
    let why = downloaded(folder).err()?;
    Some(Kept {
        why: kept.why.as_ref().map(|_| why),
        ..kept
    })
}

/// What `unsaved_repository` says, kept for `known`.
pub(super) fn walked(worktree: &Path, files: &Files) -> Result<Option<Kept>, String> {
    let found = unsaved_repository(worktree, files)?;
    let mut walk = None;
    if let Some(kept) = &found {
        // One that went since the walk would otherwise keep the worktree for good.
        walk = mark(worktree, &kept.folder)
            .ok()
            .filter(|_| repository(&kept.folder))
            .map(|of| Walk {
                of,
                kept: kept.clone(),
            });
    }
    let mut walks = walks();
    let walks = walks.get_or_insert_default();
    match walk {
        Some(walk) => walks.insert(worktree.to_owned(), walk),
        None => walks.remove(worktree),
    };
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::runtime::uid;
    use crate::worktrees::tests::{Home, detached, kept_by, sh};
    use crate::worktrees::{
        build_output, clear_orphan, dispose, expendable, held_under, mountinfo, removable, retire,
    };
    use std::collections::HashSet;
    use std::fs;
    use std::os::unix::ffi::OsStringExt;
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};
    use std::time::Duration;

    #[test]
    fn a_removal_keeps_a_worktree_whose_ignored_files_hold_a_repository() {
        let (home, found) = Home::new("repository");
        let bare = &["-q", "--bare", "target/o.git"][..];
        for (made, why) in [(bare, ""), (&["-q", "target/n"], ": it has no remote")] {
            sh(&found.path, &[&["init"], made].concat());
            let folder = found.path.join(made[made.len() - 1]);
            let refused = retire(&home.0, &found).unwrap_err();
            assert_eq!(
                refused,
                format!("{} holds a git repository{why}", folder.display())
            );
            fs::remove_dir_all(folder).unwrap();
        }
        let split = found.path.join("split");
        for folder in ["objects", "refs"] {
            fs::create_dir_all(split.join(folder)).unwrap();
            fs::write(split.join(folder).join("a"), "x\n").unwrap();
        }
        sh(&found.path, &["add", "."]);
        sh(&found.path, &["commit", "-q", "-m", "split"]);
        fs::write(split.join("HEAD"), "x\n").unwrap();
        let refused = retire(&home.0, &found).unwrap_err();
        assert!(
            refused.ends_with("split holds a git repository"),
            "{refused}"
        );
        fs::remove_file(split.join("HEAD")).unwrap();

        sh(&found.path, &["init", "-q", "fixture"]);
        let refused = retire(&home.0, &found).unwrap_err();
        assert!(
            refused.ends_with("fixture holds a git repository"),
            "{refused}"
        );
        fs::remove_dir_all(found.path.join("fixture/.git")).unwrap();

        retire(&home.0, &found).unwrap();
        assert!(!found.path.exists(), "the tracked fixture does not count");
    }

    #[test]
    fn a_worktree_that_changed_after_its_walk_stays() {
        kept_by("late-file", "untracked files", |found| {
            fs::write(found.path.join("new"), "x").unwrap();
        });
        kept_by("late-edit", "uncommitted changes", |found| {
            fs::write(found.path.join("fixture/HEAD"), "y").unwrap();
        });
        kept_by("late-commit", "its HEAD moved during the sweep", |found| {
            sh(
                &found.path,
                &["commit", "-q", "--allow-empty", "-m", "late"],
            );
        });
        kept_by("late-branch", "not on branch priory/1", |found| {
            sh(&found.path, &["switch", "-q", "-c", "other"]);
        });
        kept_by("late-lock", "its worktree is locked", |found| {
            sh(&found.path, &["worktree", "lock", "."]);
        });
        let mut process = None;
        kept_by("late-process", "a process runs in it", |found| {
            let mut sleep = std::process::Command::new("sleep");
            process = Some(sleep.arg("60").current_dir(&found.path).spawn().unwrap());
            let cwd = PathBuf::from(format!("/proc/{}/cwd", process.as_ref().unwrap().id()));
            let entered = fs::canonicalize(&found.path).unwrap();
            while fs::read_link(&cwd).ok().as_ref() != Some(&entered) {
                std::thread::sleep(Duration::from_millis(5));
            }
        });
        let mut process = process.unwrap();
        process.kill().unwrap();
        process.wait().unwrap();
    }

    #[test]
    fn a_worktree_with_a_submodule_stays() {
        let (home, found) = Home::new("submodule");
        let sub = found.path.join("sub");
        fs::create_dir_all(&sub).unwrap();
        sh(&sub, &["init", "-q"]);
        sh(&sub, &["commit", "-q", "--allow-empty", "-m", "sub"]);
        sh(
            &found.path,
            &["-c", "advice.addEmbeddedRepo=false", "add", "sub"],
        );
        sh(&found.path, &["commit", "-q", "-m", "sub"]);

        let refused = removable(&home.0, &found, false).unwrap_err();

        assert_eq!(refused, "it holds a submodule");
        assert!(detached(&home.0, &found, None, false).is_err());
    }

    #[test]
    fn a_kept_answer_is_walked_again_only_when_the_worktree_changed() {
        let (home, found) = Home::new("walks");
        let tree = &found.path;
        sh(tree, &["init", "-q", "target/a/n"]);
        let refused = format!(
            "{} holds a git repository: it has no remote",
            tree.join("target/a/n").display()
        );
        let walk = || removable(&home.0, &found, false).unwrap_err();
        assert_eq!(walk(), refused);
        let kept = || known(tree).is_some();
        assert!(kept());

        sh(tree, &["commit", "-q", "--allow-empty", "-m", "b"]);
        assert!(!kept(), "HEAD moved");
        assert_eq!(walk(), refused);
        assert!(kept());
        fs::write(tree.join("new"), "x").unwrap();
        sh(tree, &["add", "new"]);
        assert!(!kept(), "the index changed");
        sh(tree, &["reset", "-q", "--hard"]);
        assert_eq!(walk(), refused);
        assert!(kept());

        fs::create_dir_all(tree.join("target/a/b")).unwrap();
        assert!(!kept(), "a folder on the way changed");
        fs::remove_dir_all(tree.join("target/a/n")).unwrap();
        removable(&home.0, &found, false).unwrap();
    }

    fn sealed(folder: PathBuf) -> PathBuf {
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("file"), "x").unwrap();
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o000)).unwrap();
        folder
    }

    #[test]
    fn a_removal_reads_the_folders_the_daemon_owns_and_cannot_read() {
        let (home, found) = Home::new("unreadable");
        let hidden = sealed(found.path.join("hidden"));
        assert_eq!(
            removable(&home.0, &found, false),
            Err("untracked files".to_owned())
        );
        assert!(hidden.join("file").exists(), "it stays in place");
        fs::remove_dir_all(&hidden).unwrap();

        let target = found.path.join("target/sealed");
        sh(&found.path, &["init", "-q", "target/sealed/n"]);
        sealed(target.clone());
        let n = target.join("n");
        let refused = format!("{} holds a git repository: it has no remote", n.display());
        assert_eq!(removable(&home.0, &found, false), Err(refused));
        fs::remove_dir_all(target.join("n")).unwrap();

        sealed(target);
        retire(&home.0, &found).unwrap();
        assert!(!found.path.exists());
    }

    #[test]
    fn a_folder_of_another_user_keeps_the_worktree_and_its_mode() {
        let (_home, found) = Home::new("not-owned");
        let target = sealed(found.path.join("target"));
        if fs::read_dir(&target).is_ok() {
            return; // Root reads it whatever its mode.
        }

        let (opened, readable) = open_all(&found.path, &mountinfo, || u32::MAX).unwrap();
        let refused = readable.unwrap_err();
        assert!(!opened);

        let unread = format!("cannot read {}: ", target.display());
        assert!(refused.starts_with(&unread), "{refused}");
        let mode = fs::metadata(&target).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0);
    }

    fn mode(folder: &Path) -> u32 {
        fs::symlink_metadata(folder).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn a_folder_closed_after_the_checks_moves_to_the_trash_unopened() {
        let (home, found) = Home::new("late-closed");
        removable(&home.0, &found, false).unwrap();
        sealed(found.path.join("hidden"));
        let taken = detached(&home.0, &found, None, false).unwrap();

        let refused = dispose(&home.0, &taken).unwrap_err();

        assert!(refused.contains("cannot read "), "{refused}");
        let kept = fs::read_dir(home.0.join("trash")).unwrap().next().unwrap();
        let hidden = kept.unwrap().path().join("hidden");
        assert_eq!(mode(&hidden), 0);
        fs::set_permissions(&hidden, fs::Permissions::from_mode(0o700)).unwrap();
        assert!(hidden.join("file").exists());
    }

    #[test]
    fn a_repository_git_ignores_in_a_folder_it_could_not_list_keeps_the_worktree() {
        let (home, found) = Home::new("listed-again");
        let hidden = found.path.join("hidden");
        sh(&found.path, &["init", "-q", "hidden/target/n"]);
        fs::set_permissions(&hidden, fs::Permissions::from_mode(0o000)).unwrap();

        let refused = removable(&home.0, &found, false).unwrap_err();

        let n = hidden.join("target/n");
        let held = format!("{} holds a git repository: it has no remote", n.display());
        assert_eq!(refused, held);
    }

    #[test]
    fn a_folder_stays_closed_while_a_process_or_a_mount_is_in_the_worktree() {
        let (_home, found) = Home::new("closed-in-use");
        let target = sealed(found.path.join("target"));
        let mut sleep = std::process::Command::new("sleep")
            .arg("60")
            .current_dir(&found.path)
            .spawn()
            .unwrap();
        let (opened, readable) = open_all(&found.path, &mountinfo, uid).unwrap();
        sleep.kill().unwrap();
        sleep.wait().unwrap();
        assert_eq!(readable, Err("a process runs in it".to_owned()));
        assert!(!opened && mode(&target) == 0);

        // The first check sees none, and the second one a mount.
        let point = fs::canonicalize(&found.path).unwrap().join("fixture");
        let checks = std::cell::Cell::new(0);
        let mounts = || {
            checks.set(checks.get() + 1);
            let at = if checks.get() > 1 {
                &point
            } else {
                Path::new("/elsewhere")
            };
            Ok(format!("23 22 0:5 / {} rw - tmpfs tmpfs rw\n", at.display()).into_bytes())
        };
        let refused = held_under(&found, &mounts, uid).unwrap_err();
        assert_eq!(refused, format!("{} is a mount", point.display()));
        assert_eq!(mode(&target), 0);
    }

    #[test]
    fn only_what_certainly_keeps_a_worktree_holds_it() {
        let (home, found) = Home::new("holds");
        // Before the folder it cannot read and after it, whatever order the walk takes.
        let hidden = sealed(found.path.join("target/m"));
        if fs::read_dir(&hidden).is_ok() {
            return; // Root reads it whatever its mode.
        }
        let held = || held_under(&found, &mountinfo, || u32::MAX);
        let refused = held().unwrap_err();
        assert!(refused.starts_with("cannot read "), "{refused}");
        for name in ["target/a", "target/z"] {
            sh(&found.path, &["init", "-q", name]);
            let at = found.path.join(name);
            let reason = format!("{} holds a git repository: it has no remote", at.display());
            assert_eq!(held(), Ok(Some(reason)));
            fs::remove_dir_all(at).unwrap();
        }
        let clone = home.0.join("repos/o/n");
        sh(&clone, &["worktree", "lock", found.path.to_str().unwrap()]);
        assert_eq!(held(), Ok(Some("its worktree is locked".to_owned())));
        sh(
            &clone,
            &["worktree", "unlock", found.path.to_str().unwrap()],
        );
        fs::create_dir_all(clone.join(".git/worktrees/1/modules/m")).unwrap();
        assert_eq!(held(), Ok(Some("it holds a submodule".to_owned())));
    }

    #[test]
    fn opening_a_folder_changes_nothing_a_swapped_symlink_leads_to() {
        let (home, found) = Home::new("swapped");
        let root = fs::canonicalize(&found.path).unwrap();
        let outside = sealed(home.0.join("outside/hidden"));
        let seen = fs::symlink_metadata(&outside).unwrap();
        let link = root.join("link");
        std::os::unix::fs::symlink(&outside, &link).unwrap();
        let _ = open_folder(&root, &link, &seen);
        assert_eq!(mode(&outside), 0);

        let folder = sealed(root.join("target"));
        // Another folder took the place of the one that was seen.
        #[cfg(target_os = "linux")]
        {
            assert!(open_folder(&root, &folder, &seen).is_err());
            assert_eq!(mode(&folder), 0);
            std::os::unix::fs::symlink(home.0.join("outside"), root.join("above")).unwrap();
            assert!(open_folder(&root, &root.join("above/hidden"), &seen).is_err());
            assert_eq!(mode(&outside), 0);
        }

        let seen = fs::symlink_metadata(&folder).unwrap();
        open_folder(&root, &folder, &seen).unwrap();
        assert_eq!(mode(&folder), 0o700);
    }

    #[test]
    fn neither_the_reclaim_nor_a_run_start_opens_a_folder() {
        let (home, found) = Home::new("unopened");
        let sealed = sealed(found.path.join("target/sealed"));
        if fs::read_dir(&sealed).is_ok() {
            return; // Root reads it whatever its mode.
        }
        let build = ["target".to_owned()];
        assert!(
            build_output(&home.0, &found, &build, &HashSet::new())
                .unwrap()
                .is_empty()
        );
        expendable(&found.path.join("target")).unwrap_err();
        assert_eq!(mode(&sealed), 0);

        clear_orphan(&home.0, &found.path, &mountinfo).unwrap();

        let kept = fs::read_dir(home.0.join("trash")).unwrap().next().unwrap();
        assert_eq!(mode(&kept.unwrap().path().join("target/sealed")), 0);
    }

    // macOS refuses such a name.
    #[cfg(target_os = "linux")]
    #[test]
    fn an_ignored_name_that_is_not_utf8_does_not_keep_its_worktree() {
        let (home, found) = Home::new("bytes");
        let exclude = home.0.join("repos/o/n/.git/info/exclude");
        fs::write(exclude, "*.ign\n").unwrap();
        let name = std::ffi::OsString::from_vec(b"a\xff.ign".to_vec());
        fs::write(found.path.join(name), "x").unwrap();

        retire(&home.0, &found).unwrap();

        assert!(!found.path.exists());
    }

    #[test]
    fn a_run_start_gives_up_on_a_walk_past_its_deadline() {
        let (_home, found) = Home::new("slow-walk");
        fs::create_dir_all(found.path.join("target/deep")).unwrap();
        let now = Some(crate::clock::stopwatch());

        let refused = no_repository(&found.path.join("target"), None, now, false).unwrap_err();

        assert!(
            refused.ends_with("its files take over 10s to check"),
            "{refused}"
        );
    }
}
