//! The reclaim folder, where a worktree waits while it is set aside.

use super::{discard, mountinfo, unmounted};
use crate::runtime::{git, run};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Removes the checkout `path` of `clone`, whatever it holds but a mount. One whose folder is gone
/// loses its entry.
pub fn remove_checkout(clone: &Path, path: &Path) -> Result<(), String> {
    let gone = fs::symlink_metadata(path).is_err_and(|error| error.kind() == ErrorKind::NotFound);
    if !gone {
        unmounted(path, &mountinfo)?;
    }
    run(git(clone).args(["worktree", "remove", "--force"]).arg(path)).map(drop)
}

/// Deletes the folder `path` unless a mount is at or under it.
pub fn remove_unmounted(path: &Path) -> Result<(), String> {
    if !path.exists() {
        return Ok(());
    }
    unmounted(path, &mountinfo)?;
    fs::remove_dir_all(path).map_err(|error| format!("cannot delete {}: {error}", path.display()))
}

/// The folder of `home` a folder moves to before its delete on a thread.
pub const RECLAIM: &str = "reclaim";

/// `home/reclaim`, made when absent. Anything but a real folder there is refused, since a symlink
/// would lead the delete out of `home`.
pub fn reclaim_folder(home: &Path) -> Result<PathBuf, String> {
    let folder = home.join(RECLAIM);
    match fs::symlink_metadata(&folder) {
        Ok(meta) if meta.is_dir() => Ok(folder),
        Ok(_) => Err(format!("{} is not a folder", folder.display())),
        Err(_) => match fs::create_dir(&folder) {
            Ok(()) => Ok(folder),
            Err(error) => Err(format!("cannot make {}: {error}", folder.display())),
        },
    }
}

/// A path in `home/reclaim` for a folder of `task`, as the sweep names what it deletes there.
pub fn reclaim_path(home: &Path, task: i64) -> Result<PathBuf, String> {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    Ok(reclaim_folder(home)?.join(format!("{task}-{stamp:018}")))
}

/// The task a worktree folder is named after: `<task>`, or `<runner>-<task>` with runners.
pub fn task_of(name: &str) -> Option<i64> {
    name.rsplit('-').next()?.parse().ok()
}

/// Renames the folder `path` of `task` into `home/reclaim`, or beside it on another filesystem, and
/// returns where.
pub(super) fn aside(home: &Path, path: &Path, task: i64) -> Result<PathBuf, String> {
    let failed = |error| format!("cannot move {}: {error}", path.display());
    let aside = reclaim_path(home, task)?;
    match fs::rename(path, &aside) {
        Ok(()) => Ok(aside),
        Err(error) if error.kind() == ErrorKind::CrossesDevices => {
            let beside = path.with_file_name(aside.file_name().unwrap_or_default());
            fs::rename(path, &beside).map_err(failed)?;
            Ok(beside)
        }
        Err(error) => Err(failed(error)),
    }
}

/// Deletes the task folder `path`, a worktree without its gitdir that holds no repository: a rename,
/// into `home/reclaim` or beside it on another filesystem, then a thread. It stays when neither
/// works, and the caller moves it.
pub(super) fn discard_aside(home: &Path, path: &Path) {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let Some(aside) = task_of(&name).and_then(|task| aside(home, path, task).ok()) else {
        return;
    };
    // Its own link would keep the sweep from deleting what a stopped daemon leaves.
    let _ = fs::remove_file(aside.join(".git"));
    std::thread::spawn(move || {
        if unmounted(&aside, &mountinfo).is_ok() {
            let _ = discard(&aside);
        }
    });
}
