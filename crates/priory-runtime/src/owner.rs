//! Scratch folders a process owns. A file beside each folder names its process as
//! `<pid> <start time>`, so a later process removes the folders whose owner is gone, even when a
//! killed test suite never ran its cleanup.

use std::fs;
use std::io::Write;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// How old a folder with no owner file must be to sweep: its process writes the file before it
/// makes the folder, so only a folder of an older release, or of a system without `/proc`, has none.
const UNOWNED: Duration = Duration::from_secs(24 * 60 * 60);

/// The file beside folder `dir` that names its owner. Beside it, not in it, so the folder holds only
/// what its process put there.
pub fn owner_file(dir: &Path) -> PathBuf {
    let mut file = dir.as_os_str().to_owned();
    file.push(".owner");
    PathBuf::from(file)
}

/// Names this process as the owner of folder `dir`. Without `/proc` it writes nothing, and the
/// folder falls back to the age rule.
pub fn own(dir: &Path) -> std::io::Result<()> {
    let Some(owner) = started(&std::process::id().to_string()) else {
        return Ok(());
    };
    let file = owner_file(dir);
    // A sweep that read a half-written file would find no owner and remove the folder.
    let mut staging = file.as_os_str().to_owned();
    staging.push(".partial");
    fs::write(&staging, owner)?;
    fs::rename(&staging, file)
}

/// Names process `pid` as one more owner of folder `dir`, so the sweep keeps the folder while any
/// of its owners runs.
pub fn also(dir: &Path, pid: u32) -> std::io::Result<()> {
    let Some(owner) = started(&pid.to_string()) else {
        return Ok(());
    };
    let mut file = fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open(owner_file(dir))?;
    write!(file, "\n{owner}")
}

/// Removes folder `dir` and its owner file.
pub fn remove(dir: &Path) {
    let _ = fs::remove_dir_all(dir);
    let _ = fs::remove_file(owner_file(dir));
}

/// Calls `remove` on each folder named `prefix<anything>` whose owner is gone. A folder this
/// process owns is never gone, so a caller sweeps before it makes its own, even in its own pid's slot.
pub fn sweep(prefix: &Path, mut remove: impl FnMut(PathBuf)) {
    let (Some(parent), Some(name)) = (prefix.parent(), prefix.file_name()) else {
        return;
    };
    let Ok(entries) = fs::read_dir(parent) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let ours = entry
            .file_name()
            .as_encoded_bytes()
            .starts_with(name.as_encoded_bytes());
        if ours && orphaned(&path) {
            remove(path);
        }
    }
}

/// Whether the processes that own folder `dir` are gone: none of its owners runs, or it has none
/// and the folder is older than `UNOWNED`.
fn orphaned(dir: &Path) -> bool {
    let Ok(metadata) = fs::symlink_metadata(dir) else {
        return false;
    };
    // Another user's folder, or not a folder: never this process's to remove.
    if !metadata.is_dir()
        || metadata.uid() != fs::metadata("/proc/self").map_or(u32::MAX, |m| m.uid())
    {
        return false;
    }
    match fs::read_to_string(owner_file(dir)) {
        Ok(owners) => owners.lines().all(|owner| {
            owner
                .split_once(' ')
                .is_none_or(|(pid, _)| started(pid).as_deref() != Some(owner))
        }),
        Err(_) => metadata
            .modified()
            .ok()
            .and_then(|modified| modified.elapsed().ok())
            .is_some_and(|age| age > UNOWNED),
    }
}

/// Process `pid` as `<pid> <start time>`, which a later process with the same pid does not match,
/// or `None` once it is gone.
pub fn started(pid: &str) -> Option<String> {
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // The command name may hold spaces and parentheses, so the fields start after the last `)`.
    let (_, fields) = stat.rsplit_once(')')?;
    let start = fields.split_whitespace().nth(19)?;
    Some(format!("{pid} {start}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(prefix: &Path, name: &str, owner: Option<&str>) -> PathBuf {
        let dir = PathBuf::from(format!("{}{name}", prefix.display()));
        fs::create_dir(&dir).unwrap();
        if let Some(owner) = owner {
            fs::write(owner_file(&dir), owner).unwrap();
        }
        dir
    }

    #[test]
    fn the_sweep_removes_a_gone_owners_folder_and_spares_a_live_or_young_one() {
        if !Path::new("/proc/self/stat").exists() {
            eprintln!("skipped: this host has no /proc to tell a gone process from a running one");
            return;
        }
        let prefix = std::env::temp_dir().join(format!("priory-owner-{}-", std::process::id()));
        let mut gone = std::process::Command::new("sleep")
            .arg("600")
            .spawn()
            .unwrap();
        let dead = started(&gone.id().to_string()).unwrap();
        gone.kill().unwrap();
        gone.wait().unwrap();
        let live = started(&std::process::id().to_string()).unwrap();
        let left = folder(&prefix, "left", Some(&dead));
        let kept = folder(&prefix, "kept", Some(&live));
        let young = folder(&prefix, "young", None);
        // A dead earlier process with this one's pid left the slot this one is about to take.
        let slot = folder(&prefix, &std::process::id().to_string(), Some(&dead));

        let mut removed = Vec::new();
        sweep(&prefix, |dir| {
            remove(&dir);
            removed.push(dir);
        });

        let (kept_exists, young_exists) = (kept.exists(), young.exists());
        remove(&kept);
        remove(&young);
        removed.sort();
        assert_eq!(removed, [slot.clone(), left.clone()]);
        assert!(
            !slot.exists(),
            "the sweep kept a dead process's folder in this one's slot"
        );
        assert!(!left.exists() && !owner_file(&left).exists());
        assert!(kept_exists, "the sweep removed a running process's folder");
        assert!(
            young_exists,
            "the sweep removed a young folder with no owner"
        );
    }

    #[test]
    fn a_sweep_racing_an_owner_that_names_itself_keeps_the_folder() {
        if !Path::new("/proc/self/stat").exists() {
            eprintln!("skipped: this host has no /proc to tell a gone process from a running one");
            return;
        }
        let prefix = std::env::temp_dir().join(format!("priory-racing-{}-", std::process::id()));
        let dir = folder(&prefix, "live", None);
        own(&dir).unwrap();
        let stop = std::sync::atomic::AtomicBool::new(false);

        let removed = std::thread::scope(|scope| {
            scope.spawn(|| {
                while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                    own(&dir).unwrap();
                }
            });
            let deadline = std::time::Instant::now() + Duration::from_secs(2);
            let mut removed = Vec::new();
            while removed.is_empty() && std::time::Instant::now() < deadline {
                sweep(&prefix, |dir| removed.push(dir));
            }
            stop.store(true, std::sync::atomic::Ordering::Relaxed);
            removed
        });

        remove(&dir);
        assert!(
            removed.is_empty(),
            "the sweep took a folder whose owner runs"
        );
    }

    #[test]
    fn the_sweep_spares_a_folder_while_its_second_owner_runs() {
        if !Path::new("/proc/self/stat").exists() {
            eprintln!("skipped: this host has no /proc to tell a gone process from a running one");
            return;
        }
        let prefix = std::env::temp_dir().join(format!("priory-owners-{}-", std::process::id()));
        let mut replay = std::process::Command::new("sleep")
            .arg("600")
            .spawn()
            .unwrap();
        let dead = started(&replay.id().to_string()).unwrap();
        replay.kill().unwrap();
        replay.wait().unwrap();
        let dir = folder(&prefix, "scratch", Some(&dead));
        let mut daemon = std::process::Command::new("sleep")
            .arg("600")
            .spawn()
            .unwrap();
        also(&dir, daemon.id()).unwrap();
        let swept = || {
            let mut removed = Vec::new();
            sweep(&prefix, |dir| {
                remove(&dir);
                removed.push(dir);
            });
            removed
        };

        let while_running = swept();
        daemon.kill().unwrap();
        daemon.wait().unwrap();
        let once_gone = swept();

        assert!(
            while_running.is_empty(),
            "the sweep removed a folder whose daemon runs"
        );
        assert_eq!(once_gone, std::slice::from_ref(&dir));
        assert!(!dir.exists() && !owner_file(&dir).exists());
    }
}
