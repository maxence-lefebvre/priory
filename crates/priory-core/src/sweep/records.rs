//! What the last sweep recorded about the worktrees that stay, and the trash it measures.

use super::{Entry, Judge, assess};
use priory_runtime::worktrees::{self};
use rusqlite::Connection;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

/// What the sweep recorded of a folder that stays: why git keeps it, and its size in bytes.
#[derive(Default, serde::Serialize, serde::Deserialize)]
pub(super) struct Kept {
    pub(super) reason: Option<String>,
    bytes: Option<u64>,
}

/// Each folder that stays, by path.
pub(super) type Record = BTreeMap<String, Kept>;

/// Serializes the writers of `sizes.json`: the sweep and the walk that measures.
static RECORDING: Mutex<()> = Mutex::new(());

/// Whether a walk that measures the folders runs.
static MEASURING: AtomicBool = AtomicBool::new(false);

fn record_file(home: &Path) -> PathBuf {
    home.join("sweep").join("sizes.json")
}

pub(super) fn recorded(home: &Path) -> Record {
    std::fs::read(record_file(home))
        .ok()
        .and_then(|read| serde_json::from_slice(&read).ok())
        .unwrap_or_default()
}

fn write_record(home: &Path, record: &Record) {
    let file = record_file(home);
    let staging = file.with_extension("json.partial");
    let written = std::fs::create_dir_all(file.parent().expect("a file has a folder"))
        .and_then(|()| std::fs::write(&staging, serde_json::to_vec(record).expect("serializes")))
        .and_then(|()| std::fs::rename(&staging, &file));
    if let Err(written) = written {
        eprintln!("priory daemon: recording {}: {written}", file.display());
    }
}

/// Each folder or file in `home/trash`, which nothing empties, by its path as the desk prints it.
pub(super) fn trash(home: &Path) -> BTreeMap<String, PathBuf> {
    let entries = std::fs::read_dir(home.join("trash"));
    entries
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| (printed(&entry.path()), entry.path()))
        .collect()
}

/// `path` with its control bytes, and those that are not UTF-8, escaped.
pub(super) fn printed(path: &Path) -> String {
    let quoted = format!("{path:?}");
    quoted[1..quoted.len() - 1].to_owned()
}

/// Records each folder that stays or is in the trash and why git keeps it, with the size the last walk measured.
pub(super) fn record(home: &Path, entries: &[Entry]) {
    let _recording = RECORDING
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut before = recorded(home);
    let stay = entries.iter().filter(|entry| entry.stays.is_some());
    let record = stay
        .map(|entry| (entry.found.path.display().to_string(), entry.judged.clone()))
        .chain(trash(home).into_keys().map(|path| (path, None)))
        .map(|(path, reason)| {
            let bytes = before.remove(&path).and_then(|kept| kept.bytes);
            (path, Kept { reason, bytes })
        })
        .collect();
    write_record(home, &record);
}

/// Measures each folder the last sweep recorded, on a thread of its own, since walking every file
/// of every kept worktree takes seconds. It starts no second walk while one runs.
pub fn measure(home: &Path) {
    if MEASURING.swap(true, Ordering::SeqCst) {
        return;
    }
    let home = home.to_path_buf();
    priory_runtime::clock::spawn(move || {
        let mut trash = trash(&home);
        let sizes: Vec<(String, u64)> = recorded(&home)
            .into_keys()
            .map(|path| {
                let at = trash.remove(&path).unwrap_or_else(|| PathBuf::from(&path));
                (path, worktrees::size(&at))
            })
            .collect();
        {
            let _recording = RECORDING
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let mut record = recorded(&home);
            for (path, bytes) in sizes {
                if let Some(kept) = record.get_mut(&path) {
                    kept.bytes = Some(bytes);
                }
            }
            write_record(&home, &record);
        }
        MEASURING.store(false, Ordering::SeqCst);
    });
}

/// The kept worktrees of ended tasks that take the most disk, at most three, largest first, with
/// the size the last walk measured and why each stays, such as `task 1981 (13.9 GiB, untracked
/// files)`. None when the last sweep measured none.
pub(crate) fn most_held(home: &Path) -> Option<String> {
    let mut kept: Vec<(u64, String, String)> = recorded(home)
        .into_iter()
        .filter_map(|(path, kept)| Some((kept.bytes?, path, kept.reason?)))
        .collect();
    kept.sort_by_key(|(bytes, _, _)| std::cmp::Reverse(*bytes));
    let named: Vec<String> = kept
        .into_iter()
        .take(3)
        .map(|(bytes, path, reason)| {
            let name = Path::new(&path)
                .file_name()
                .map(|name| name.to_string_lossy());
            let task = name.as_deref().and_then(worktrees::task_of);
            let worktree = task.map_or_else(|| path.clone(), |task| format!("task {task}"));
            format!("{worktree} ({}, {reason})", human(bytes))
        })
        .collect();
    (!named.is_empty()).then(|| format!("most disk is held by {}", named.join("; ")))
}

/// `bytes` in the largest binary unit that keeps it at 1 or more, such as `7.4 GiB`.
fn human(bytes: u64) -> String {
    let mut size = bytes as f64;
    for unit in ["B", "KiB", "MiB", "GiB"] {
        if size < 1024.0 {
            return if unit == "B" {
                format!("{bytes} B")
            } else {
                format!("{size:.1} {unit}")
            };
        }
        size /= 1024.0;
    }
    format!("{size:.1} TiB")
}

/// Every worktree under `home` that stays and everything in the trash: its path, its task when its
/// name is one, and why, with the size the last walk measured. It reads why git keeps a folder from the last sweep's record,
/// so it runs no git.
pub fn stays(db: &Connection, home: &Path) -> rusqlite::Result<Vec<(String, Option<i64>, String)>> {
    let record = recorded(home);
    let trash = trash(home).into_keys().map(|path| {
        (
            path,
            None,
            "in the trash until a person empties it".to_owned(),
        )
    });
    Ok(assess(db, home, Judge::Recorded(&record))?
        .into_iter()
        .filter_map(|entry| {
            let task = entry.found.name.parse().ok();
            Some((entry.found.path.display().to_string(), task, entry.stays?))
        })
        .chain(trash)
        .map(|(path, task, reason)| {
            let reason = match record.get(&path).and_then(|kept| kept.bytes) {
                Some(bytes) => format!("{reason}, {}", human(bytes)),
                None => reason,
            };
            (path, task, reason)
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sweep::tests::{Home, ignoring_target, rows, until};
    use std::time::Duration;

    #[test]
    fn a_sweep_records_why_each_worktree_that_was_to_go_stays() {
        let mut home = ignoring_target("busy");
        let trees = [1, 2, 3].map(|task| home.task(task, "done"));
        assert!(home.start_sweep());
        let judging = home.sweeping.judging.as_ref().unwrap();
        until(|| judging.thread.is_finished());
        home.sweep_tick();
        assert_eq!(home.sweeping.next.len(), 3, "each may go");
        home.db
            .execute_batch(
                "INSERT INTO grants (bytes, pid, started, task, command, created)
                 VALUES (1, 1, 1, 1, 'build', 'now');
                 UPDATE tasks SET state = 'asleep' WHERE id = 2;",
            )
            .unwrap();
        home.sweep_tick();
        home.sweep_tick();
        home.sweep_tick();
        while !home.sweep_tick() {
            std::thread::sleep(Duration::from_millis(5));
        }

        assert_eq!(trees.map(|tree| tree.exists()), [true, true, false]);
        let reason = recorded(&home.dir)[&home.dir.join("worktrees/o/r/1").display().to_string()]
            .reason
            .clone();
        let busy =
            |task| format!("task {task} has a live run or a memory grant, or left its state");
        assert_eq!(reason, Some(busy(1)));
        home.db
            .execute("UPDATE tasks SET state = 'done'", [])
            .unwrap();
        assert_eq!(rows(&home)["2"], busy(2));
    }

    #[test]
    fn the_desk_lists_what_is_in_the_trash_with_its_size() {
        let mut home = ignoring_target("trash");
        let trashed = home.dir.join("trash/1-5");
        std::fs::create_dir_all(&trashed).unwrap();
        std::fs::write(trashed.join("file"), "x").unwrap();
        let waits = "in the trash until a person empties it";
        assert_eq!(rows(&home)["1-5"], waits);
        home.sweep();
        until(|| {
            // Again, since a walk of another test makes it a no-op.
            measure(&home.dir);
            rows(&home)["1-5"].starts_with(&format!("{waits}, "))
        });
        std::fs::remove_dir_all(trashed).unwrap();
        assert!(rows(&home).is_empty());
    }

    // macOS refuses such a name.
    #[cfg(target_os = "linux")]
    #[test]
    fn the_desk_sizes_and_escapes_any_name_in_the_trash() {
        use std::os::unix::ffi::OsStrExt;
        let mut home = ignoring_target("trash-names");
        let trash = home.dir.join("trash");
        std::fs::create_dir_all(&trash).unwrap();
        for name in [b"a\xff".as_slice(), b"b\n\x1b[2J", b"c"] {
            let file = trash.join(std::ffi::OsStr::from_bytes(name));
            std::fs::write(file, [0; 4096]).unwrap();
        }
        home.sweep();
        let waits = "in the trash until a person empties it, ";
        until(|| {
            measure(&home.dir);
            rows(&home).values().all(|reason| reason.starts_with(waits))
        });
        let rows = rows(&home);
        assert!(
            rows.values().all(|reason| !reason.ends_with(", 0 B")),
            "{rows:?}"
        );
        let names: Vec<&str> = rows.keys().map(String::as_str).collect();
        assert_eq!(names, ["a\\xFF", "b\\n\\u{1b}[2J", "c"]);
    }

    #[test]
    fn an_open_sweep_records_a_late_refusal_at_its_end() {
        let mut home = ignoring_target("late-refusal");
        let tree = home.task(1, "done");
        assert!(home.start_sweep());
        let judging = home.sweeping.judging.as_ref().unwrap();
        until(|| judging.thread.is_finished());
        home.sweep_tick();
        let key = tree.display().to_string();
        let reason = |home: &Home| recorded(&home.dir).remove(&key)?.reason;

        let Home { sweeping, dir, .. } = &mut home;
        sweeping.next.clear();
        sweeping.stayed(dir, &tree, "late".to_owned());
        assert_eq!(reason(&home), None);

        assert!(home.sweep_tick());
        assert_eq!(reason(&home).as_deref(), Some("late"));
        home.sweeping.stayed(&home.dir, &tree, "later".to_owned());
        assert_eq!(reason(&home).as_deref(), Some("later"));
    }
}
