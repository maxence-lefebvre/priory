//! The reclaim: deleting build output and leftovers on its own thread when disk runs low.

use super::{build_of, idle, idle_build, walk};
use crate::trace::{self, Trace};
use priory_factory::factory::Factory;
use priory_runtime::worktrees::{self, Found, RECLAIM, reclaim_folder};
use rusqlite::Connection;
use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// A build folder of an idle task's worktree, and the disk it takes.
pub(super) struct Output {
    pub(super) task: i64,
    pub(super) found: Arc<Found>,
    pub(super) build: Vec<String>,
    pub(super) path: PathBuf,
    pub(super) bytes: u64,
}

/// Deletes the build output of idle tasks' worktrees while free disk is under the reclaim
/// threshold, one folder at a time, largest first and longest idle on a tie. Idle is done, dropped,
/// held or asleep, with no live run and no memory grant. One thread lists and sizes the folders and
/// another deletes, so the tick never walks one.
#[derive(Default)]
pub(crate) struct Reclaim {
    pub(super) walk: Option<JoinHandle<Vec<Output>>>,
    pub(super) pending: VecDeque<Output>,
    pub(super) delete: Option<Delete>,
    /// The paths the daemon logged a problem with, so it logs each once.
    reported: HashSet<PathBuf>,
    /// The build folders on another filesystem than `home`, which cannot move.
    elsewhere: HashSet<PathBuf>,
    /// A sweep came due and its retirement has not run yet.
    retires: bool,
}

/// How long the loop waits for one thread of a sweep or a delete.
pub(super) const OVERDUE: Duration = Duration::from_secs(10 * 60);

/// A thread that deletes `output`, moved to `home/reclaim`, or what a stopped daemon left there. It
/// returns each folder it could not delete, and why.
pub(super) struct Delete {
    output: Option<Output>,
    pub(super) thread: JoinHandle<Vec<(PathBuf, String)>>,
    pub(super) started: Instant,
    /// It ran past `OVERDUE`, so retirement no longer waits for it.
    overdue: bool,
}

impl Delete {
    pub(super) fn new(
        output: Option<Output>,
        thread: JoinHandle<Vec<(PathBuf, String)>>,
    ) -> Delete {
        Delete {
            output,
            thread,
            started: priory_runtime::clock::stopwatch(),
            overdue: false,
        }
    }
}

impl Reclaim {
    /// Whether no walk and no delete runs and no folder waits.
    fn settled(&self) -> bool {
        self.walk.is_none() && self.delete.is_none() && self.pending.is_empty()
    }

    /// Whether to retire now: once per due sweep, when all that sweep can reclaim is gone or its
    /// delete is overdue.
    pub(crate) fn retires(&mut self) -> bool {
        let overdue = self.delete.as_ref().is_some_and(|delete| delete.overdue);
        let now = self.retires && (overdue || self.settled());
        self.retires &= !now;
        now
    }

    fn report(&mut self, path: PathBuf, reason: &str) {
        if self.reported.insert(path) {
            eprintln!("priory daemon: reclaiming build output: {reason}");
        }
    }

    /// With `due`, starts a walk when none runs, nothing waits and no retirement is pending. `under`
    /// says free disk is under the threshold. Each deletion is traced once it ends.
    pub(crate) fn tick(
        &mut self,
        db: &mut Connection,
        factory: &Factory,
        home: &Path,
        trace: &Trace,
        due: bool,
        mut under: impl FnMut() -> bool,
    ) -> rusqlite::Result<()> {
        // A walk per due tick would postpone a pending retirement for ever.
        let pending = self.retires;
        self.retires |= due;
        let due = due && !pending;
        if let Some(delete) = self.delete.take_if(|delete| delete.thread.is_finished()) {
            let stuck = delete.thread.join().unwrap_or_else(|_| {
                let reason = "a delete thread panicked".to_owned();
                vec![(home.join(RECLAIM), reason)]
            });
            if let (Some(output), true) = (delete.output, stuck.is_empty()) {
                let tx = db.transaction()?;
                trace::worktree_reclaimed(&tx, trace, output.task, &output.path, output.bytes)?;
                tx.commit()?;
            }
            for (path, reason) in stuck {
                self.report(path, &reason);
            }
        }
        if let Some(walk) = self.walk.take_if(|walk| walk.is_finished()) {
            self.pending = walk.join().unwrap_or_default().into();
        }
        if let Some(delete) = &mut self.delete
            && !delete.overdue
            && delete.started.elapsed() >= OVERDUE
        {
            delete.overdue = true;
            let path = match &delete.output {
                Some(output) => output.path.clone(),
                None => home.join(RECLAIM),
            };
            eprintln!(
                "priory daemon: reclaiming build output: deleting {} takes over 10 minutes; \
                 retirement no longer waits for it",
                path.display()
            );
        }
        if self.walk.is_some() || self.delete.is_some() {
            return Ok(());
        }
        let Some(output) = self.pending.pop_front() else {
            if !due {
                return Ok(());
            }
            if let Err(reason) = reclaim_folder(home) {
                self.report(home.join(RECLAIM), &reason);
                return Ok(());
            }
            let mut left = leftovers(home);
            left.retain(|path| !worktrees::moved_back(home, path));
            worktrees::drop_links(home);
            if !left.is_empty() {
                self.delete = Some(Delete::new(None, delete(home, left, None)));
            }
            if under() {
                let worktrees = idle_build(db, factory, home)?;
                self.walk = Some(walk(home, worktrees, self.elsewhere.clone()));
            }
            return Ok(());
        };
        if !under() {
            self.pending.clear();
            return Ok(());
        }
        if !idle(db)?.iter().any(|(task, _)| *task == output.task) {
            return Ok(());
        }
        // A reload may have changed the list since the walk.
        if build_of(factory, &output.found).as_ref() != Some(&output.build) {
            return Ok(());
        }
        // Only this thread starts runs, so none starts between these checks and the move.
        let name = format!(
            "{}-{}",
            output.task,
            priory_runtime::clock::wall().as_nanosecond()
        );
        let aside = match reclaim_folder(home) {
            Ok(folder) => folder.join(name),
            Err(reason) => {
                self.pending.clear();
                self.report(home.join(RECLAIM), &reason);
                return Ok(());
            }
        };
        let Output {
            found, build, path, ..
        } = &output;
        if let Err(error) = worktrees::set_aside(home, found, build, path, &aside) {
            eprintln!("priory daemon: task {}: {}", output.task, error.reason);
            if error.elsewhere {
                self.elsewhere.insert(output.path);
            }
            return Ok(());
        }
        let thread = delete(home, vec![aside], Some(output.path.clone()));
        self.delete = Some(Delete::new(Some(output), thread));
        Ok(())
    }
}

/// The folders a stopped daemon left under `home/reclaim`: real ones the daemon named, a task and
/// nanoseconds, which have 18 digits or more.
fn leftovers(home: &Path) -> Vec<PathBuf> {
    let Ok(folder) = reclaim_folder(home) else {
        return Vec::new();
    };
    std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter(|entry| {
            entry
                .file_name()
                .to_str()
                .is_some_and(worktrees::reclaim_name)
        })
        .map(|entry| entry.path())
        .filter(|path| !worktrees::in_hand(path))
        .collect()
}

/// Moves back the worktrees a stopped daemon left under `home/reclaim`, before a start can prune
/// their entries.
pub(crate) fn move_back(home: &Path) {
    for path in leftovers(home) {
        worktrees::moved_back(home, &path);
    }
}

/// Deletes each of `paths`, folders under `home/reclaim`, on a thread. One that must stay after all
/// goes back to `from`, when nothing took its place.
pub(super) fn delete(
    home: &Path,
    paths: Vec<PathBuf>,
    from: Option<PathBuf>,
) -> JoinHandle<Vec<(PathBuf, String)>> {
    let home = home.to_path_buf();
    priory_runtime::clock::spawn(move || {
        let mut stuck = Vec::new();
        for path in paths {
            let deleted = reclaim_folder(&home).and_then(|_| {
                worktrees::expendable(&path).map_err(|reason| {
                    let back = from.as_ref().is_some_and(|from| {
                        std::fs::symlink_metadata(from).is_err()
                            && std::fs::rename(&path, from).is_ok()
                    });
                    let end = if back {
                        "it moved back"
                    } else {
                        "it stays there"
                    };
                    format!("{reason}; {end}")
                })?;
                worktrees::discard(&path)
            });
            if let Err(reason) = deleted {
                stuck.push((path, reason));
            }
        }
        stuck
    })
}

/// The desk's line on the build output reclaimed in the 24 hours before `now`, if any.
pub fn reclaim_line(db: &Connection, now: jiff::Timestamp) -> rusqlite::Result<Option<String>> {
    let since = (now - jiff::SignedDuration::from_hours(24)).to_string();
    let (count, bytes, last): (i64, Option<f64>, Option<String>) = db.query_row(
        "SELECT count(*), sum(json_extract(event, '$.data.bytes')), max(time) FROM trace
         WHERE type = 'factory.worktree.reclaimed' AND time >= ?1",
        [since],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )?;
    let Some(last) = last else {
        return Ok(None);
    };
    let folders = if count == 1 { "folder" } else { "folders" };
    let last = last
        .get(..19)
        .map_or(last.clone(), |second| format!("{second}Z"));
    Ok(Some(format!(
        "reclaimed {:.1} GB of build output from {count} {folders} in the last 24 hours, last at {last}",
        bytes.unwrap_or(0.0) / (1u64 << 30) as f64
    )))
}

/// The key of `TRIED` for the removal of `worktree`.
pub(super) fn removing(worktree: &Path) -> PathBuf {
    worktree.join("removal")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sweep::tests::{Home, git, ignoring_target, take};
    use priory_runtime::runtime::remove_sealed;
    use priory_runtime::worktrees;
    use std::collections::HashSet;
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};

    #[test]
    fn reclaim_moves_the_folder_on_the_tick_and_traces_it_after_the_delete() {
        let mut home = Home::new("moves");
        let tree = home.task(1, "asleep");
        home.walk();
        home.tick(false, true);
        assert!(!tree.join("target").exists(), "a later run finds none");
        assert_eq!(home.traced(), 0);

        home.deleted();
        assert_eq!(leftovers(&home.dir).len(), 0);
        home.tick(false, true);
        assert_eq!(home.traced(), 1);
        assert!(tree.join("a.txt").exists());
    }

    #[test]
    fn reclaim_moves_one_build_folder_per_tick_and_none_while_a_delete_runs() {
        let mut home = Home::new("one-per-tick");
        let text = "name = \"demo\"\n[repos.\"o/r\"]\nbuild = [\"target\", \"link\"]\n";
        std::fs::write(home.dir.join("factory.toml"), text).unwrap();
        home.factory = priory_factory::factory::load(&home.dir).0;
        let tree = home.task(1, "asleep");
        std::fs::create_dir_all(tree.join("link")).unwrap();
        std::fs::write(tree.join("link/out.o"), "built").unwrap();
        let left = || {
            let folders = ["target", "link"].into_iter();
            folders.filter(|folder| tree.join(folder).exists()).count()
        };
        home.walk();
        home.tick(false, true);
        assert_eq!(left(), 1, "the first tick moves one folder");

        // The first delete runs until `go`, whatever its folder's size.
        let first = home.reclaim.delete.take().expect("a delete runs");
        let (go, wait) = std::sync::mpsc::channel::<()>();
        let thread = priory_runtime::clock::spawn(move || {
            wait.recv().unwrap();
            first.thread.join().unwrap()
        });
        home.reclaim.delete = Some(Delete::new(first.output, thread));
        for _ in 0..3 {
            home.tick(false, true);
        }
        assert_eq!(
            (left(), home.traced()),
            (1, 0),
            "no move while a delete runs"
        );

        go.send(()).unwrap();
        home.deleted();
        home.tick(false, true);
        assert_eq!(
            (left(), home.traced()),
            (0, 1),
            "one record and the next folder"
        );
        home.deleted();
        home.tick(false, true);
        assert_eq!(home.traced(), 2);
        assert!(tree.join("a.txt").exists());
    }

    #[test]
    fn reclaim_clears_what_a_stopped_daemon_left_even_with_room() {
        let mut home = Home::new("left");
        std::fs::create_dir_all(home.dir.join("reclaim/7-111111111111111111/debug")).unwrap();
        home.tick(true, false);
        home.deleted();
        home.tick(false, false);
        assert_eq!(leftovers(&home.dir).len(), 0);
        assert_eq!(home.traced(), 0);
    }

    #[test]
    fn reclaim_stops_once_free_disk_is_back() {
        let mut home = Home::new("stops");
        let trees = [home.task(1, "asleep"), home.task(2, "asleep")];
        home.walk();
        home.tick(false, true);
        home.deleted();
        home.tick(false, false);
        home.tick(false, true);
        assert!(home.reclaim.delete.is_none());
        let left = trees.iter().filter(|tree| tree.join("target").exists());
        assert_eq!(left.count(), 1);
        assert_eq!(home.traced(), 1);
    }

    const CARGO: &str = "Signature: 8a477f597d28d172789f06886806bc55\n\
        # This file is a cache directory tag created by cargo.\n";

    #[test]
    fn reclaim_neither_empties_nor_fills_a_folder_a_symlink_leads_to() {
        let mut home = Home::new("symlink");
        let tree = home.task(1, "asleep");
        let outside = home.dir.join("outside");
        std::fs::create_dir_all(outside.join("7-111111111111111111")).unwrap();
        std::os::unix::fs::symlink(&outside, home.dir.join("reclaim")).unwrap();
        home.tick(true, true);
        assert!(home.reclaim.settled());

        // Also when the symlink takes the folder's place after the walk.
        std::fs::remove_file(home.dir.join("reclaim")).unwrap();
        home.walk();
        std::fs::remove_dir(home.dir.join("reclaim")).unwrap();
        std::os::unix::fs::symlink(&outside, home.dir.join("reclaim")).unwrap();
        home.keeps(&tree);
        assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 1);
    }

    #[test]
    fn reclaim_deletes_only_folders_it_named() {
        let mut home = Home::new("foreign");
        let reclaim = home.dir.join("reclaim");
        let file = format!("8-{}", "1".repeat(18));
        let kept = [
            "-111111111111111111",
            "7-",
            "7-11111111111111111",
            "7-111111111111111111-2",
            "7-x",
            "notes",
        ];
        for name in kept {
            std::fs::create_dir_all(reclaim.join(name)).unwrap();
        }
        for digits in [18, 19] {
            let named = format!("7-{}", "1".repeat(digits));
            std::fs::create_dir_all(reclaim.join(named)).unwrap();
        }
        std::fs::write(reclaim.join(&file), "a file").unwrap();
        home.tick(true, false);
        home.deleted();
        let mut left: Vec<_> = std::fs::read_dir(&reclaim)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        left.sort();
        let mut kept: Vec<_> = kept.map(std::ffi::OsString::from).into();
        kept.push(file.into());
        kept.sort();
        assert_eq!(left, kept);
    }

    #[test]
    fn a_stuck_leftover_is_reported_once_and_later_output_is_traced() {
        let mut home = Home::new("stuck");
        home.task(1, "asleep");
        let stuck = home.dir.join("reclaim/7-111111111111111111");
        std::fs::create_dir_all(stuck.join("nested/.git")).unwrap();
        for _ in 0..2 {
            home.tick(true, false);
            home.deleted();
            home.tick(false, false);
        }
        assert_eq!(home.reclaim.reported, HashSet::from([stuck.clone()]));

        home.walk();
        home.deleted();
        home.tick(false, true);
        home.deleted();
        home.tick(false, true);
        assert_eq!(home.traced(), 1);
        assert!(stuck.join("nested/.git").exists());
    }

    #[test]
    fn an_undeletable_leftover_is_reported_and_not_traced() {
        let mut home = Home::new("undeletable");
        home.task(1, "asleep");
        let reclaim = home.dir.join("reclaim");
        let stuck = reclaim.join("7-111111111111111111");
        std::fs::create_dir_all(&stuck).unwrap();
        std::fs::set_permissions(&reclaim, std::fs::Permissions::from_mode(0o555)).unwrap();
        home.tick(true, false);
        home.deleted();
        home.tick(false, false);
        std::fs::set_permissions(&reclaim, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(home.reclaim.reported.contains(&stuck));
        assert_eq!(home.traced(), 0);
        assert!(stuck.exists());
    }

    #[test]
    fn reclaim_keeps_a_folder_that_holds_a_repository() {
        let mut home = Home::new("nested");
        let tree = home.task(1, "asleep");
        std::fs::create_dir_all(tree.join("target/nested/.git")).unwrap();
        home.walk();
        home.keeps(&tree);

        std::fs::remove_dir(tree.join("target/nested/.git")).unwrap();
        home.walk();
        std::fs::create_dir(tree.join("target/nested/.git")).unwrap();
        home.tick(false, true);
        home.deleted();
        home.tick(false, true);
        assert!(tree.join("target/debug/lib.rlib").exists(), "it moved back");
        assert_eq!(home.traced(), 0);
    }

    #[test]
    fn reclaim_keeps_a_folder_that_holds_a_bare_repository() {
        let mut home = Home::new("bare");
        let tree = home.task(1, "asleep");
        git(&tree, &["init", "-q", "--bare", "target/debug/cache/o.git"]);
        home.walk();
        home.keeps(&tree);

        std::fs::rename(tree.join("target/debug/cache"), tree.join("target/tmp")).unwrap();
        std::fs::write(tree.join("target/CACHEDIR.TAG"), CARGO).unwrap();
        take(&mut home);
        assert!(!tree.join("target").exists());
        assert_eq!(home.traced(), 1);
    }

    #[test]
    fn reclaim_keeps_a_build_folder_that_is_a_bare_repository() {
        let mut home = Home::new("bare-root");
        let tree = home.task(1, "asleep");
        git(&tree, &["init", "-q", "--bare", "target"]);
        home.walk();
        home.keeps(&tree);
    }

    #[test]
    fn reclaim_takes_a_cargo_target_with_a_repository_in_its_tmp() {
        let mut home = Home::new("cargo");
        let tree = home.task(1, "asleep");
        std::fs::create_dir_all(tree.join("target/tmp/a/.git")).unwrap();
        home.walk();
        home.keeps(&tree);

        std::fs::write(tree.join("target/CACHEDIR.TAG"), CARGO).unwrap();
        take(&mut home);
        assert!(!tree.join("target").exists());
        assert_eq!(home.traced(), 1);
    }

    #[test]
    fn reclaim_keeps_a_folder_inside_a_submodule() {
        for checked_out in [true, false] {
            let mut home = Home::new("submodule");
            let text = "name = \"demo\"\n[repos.\"o/r\"]\nbuild = [\"sub/target\"]\n";
            std::fs::write(home.dir.join("factory.toml"), text).unwrap();
            home.factory = priory_factory::factory::load(&home.dir).0;
            let tree = home.task(1, "asleep");
            std::fs::remove_dir_all(tree.join("target")).unwrap();
            let sub = tree.join("sub");
            std::fs::create_dir_all(sub.join("target")).unwrap();
            git(&sub, &["init", "-q"]);
            std::fs::write(sub.join("target/kept"), "tracked").unwrap();
            git(&sub, &["add", "."]);
            git(&sub, &["commit", "-q", "-m", "sub"]);
            git(&tree, &["-c", "advice.addEmbeddedRepo=false", "add", "sub"]);
            git(&tree, &["commit", "-q", "-m", "sub"]);
            if !checked_out {
                std::fs::remove_dir_all(sub.join(".git")).unwrap();
            }
            home.walk();
            home.tick(false, true);
            assert!(home.reclaim.settled());
            assert!(sub.join("target/kept").exists());
        }
    }

    #[test]
    fn reclaim_tries_a_worktree_on_another_filesystem_once_and_leaves_its_mode() {
        use std::os::unix::fs::MetadataExt;
        let mut home = Home::new("elsewhere");
        let shm = PathBuf::from(format!("/dev/shm/priory-elsewhere-{}", std::process::id()));
        std::fs::create_dir_all(&shm).unwrap();
        let device = |path: &Path| std::fs::metadata(path).unwrap().dev();
        assert_ne!(device(&shm), device(&home.dir));
        std::os::unix::fs::symlink(&shm, home.dir.join("worktrees")).unwrap();
        let target = home.task(1, "asleep").join("target");
        std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o555)).unwrap();

        home.walk();
        home.tick(false, true);
        assert!(home.reclaim.delete.is_none());
        assert_eq!(home.reclaim.elsewhere, HashSet::from([target.clone()]));
        let mode = std::fs::metadata(&target).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o555);

        home.walk();
        let walked = home.reclaim.walk.take().unwrap().join().unwrap();
        assert!(walked.is_empty());
        remove_sealed(&shm);
    }

    #[test]
    fn a_worktree_a_stopped_daemon_moved_goes_back_and_one_in_hand_waits() {
        let mut home = ignoring_target("moved");
        let tree = home.task(1, "done");
        let found = worktrees::found(&home.dir).remove(0);
        let taken = worktrees::take(&home.dir, &found).unwrap();
        assert!(leftovers(&home.dir).is_empty(), "a thread has it");
        move_back(&home.dir);
        assert!(!tree.exists());

        drop(taken);
        home.tick(true, false);
        assert!(tree.join("a.txt").exists());

        drop(worktrees::take(&home.dir, &found).unwrap());
        move_back(&home.dir);
        assert!(tree.join("a.txt").exists());
    }

    #[test]
    fn old_evidence_moves_aside_for_the_reclaims_thread() {
        let mut home = Home::new("old-evidence");
        home.task(1, "done");
        let folder = home.dir.join("evidence/1");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("a.png"), "x").unwrap();
        home.db
            .execute_batch(
                "PRAGMA foreign_keys = OFF;
                 UPDATE tasks SET changed = '2020-01-01T00:00:00Z';
                 INSERT INTO evidence (task, run, kind, media, caption, commit_sha, bytes, sha256)
                 VALUES (1, 1, 'image', 'image/png', 'a', 'c', 1, 'd');",
            )
            .unwrap();

        crate::evidence::sweep(&home.db, &home.dir).unwrap();

        assert!(!folder.exists());
        assert_eq!(leftovers(&home.dir).len(), 1);
        let left: i64 = home
            .db
            .query_row("SELECT count(*) FROM evidence", [], |row| row.get(0))
            .unwrap();
        assert_eq!(left, 0);
        home.tick(true, false);
        home.deleted();
        assert!(leftovers(&home.dir).is_empty());
    }
}
