//! The sweep: removing the worktrees of ended tasks and retiring them, one step per tick.

use super::{
    Entry, Judge, Judged, MOVED, OVERDUE, Off, assess, busy, ended, jobs, judge, note, record,
    removing, task_of, tried,
};
use crate::recipe::{self, Teardown};
use priory_factory::factory::Factory;
use priory_runtime::runtime::timed_out;
use priory_runtime::worktrees::{self, Found};
use rusqlite::Connection;
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::time::Instant;

/// Retires one asleep task: the walk of its files.
pub(super) struct Retiring {
    task: i64,
    found: Found,
    /// No teardown was left to run when the walk started.
    torn: bool,
    pub(super) walk: Off<Result<(), String>>,
}

/// Removes a worktree moved aside.
struct Deleting {
    found: Found,
    /// The asleep task it retires.
    retires: Option<i64>,
    thread: Off<Removed>,
}

/// What became of a worktree moved aside.
struct Removed {
    /// Why it stays.
    stays: Option<String>,
    /// The delete of its branch ran past its limit.
    cut: bool,
}

/// Removes the worktree and branch of every ended task that nothing keeps, after fetching each clone
/// (see `fetch`), and after the repository's teardown succeeded in it. A teardown owed here starts
/// at the daemon's next tick. A thread fetches, judges, walks and counts the lines merged (see
/// `merge_lines`). The tick moves one worktree aside, and another thread checks it again and
/// deletes it.
#[derive(Default)]
pub(crate) struct Sweeping {
    /// The sweeps started, and the last one that ended or was late.
    started: u64,
    ended: u64,
    pub(super) judging: Option<Off<Judged>>,
    entries: Vec<Entry>,
    /// What may go, as indexes of `entries`.
    pub(super) next: VecDeque<usize>,
    open: bool,
    deleting: Option<Deleting>,
    /// The deletes the loop no longer waits for.
    overdue: Vec<Deleting>,
    /// The worktrees that went whose branch's delete ran past its limit.
    branches: VecDeque<Found>,
    /// The asleep tasks that may retire, longest asleep first.
    asleep: VecDeque<(i64, String)>,
    pub(super) retiring: Option<Retiring>,
    /// Each run that exited on a short disk, the sweep its repair waits for, and the cause.
    repairs: HashMap<i64, (u64, Instant, String)>,
}

impl Sweeping {
    /// Whether a sweep or a retirement is under way.
    pub(super) fn busy(&self) -> bool {
        self.open || self.deleting.is_some() || self.retiring.is_some() || !self.asleep.is_empty()
    }

    /// Whether the repair of `run` waits for a sweep. `short` says why the disk keeps the run from
    /// starting again, which asks for one.
    pub(crate) fn repairs(
        &mut self,
        run: i64,
        short: impl FnOnce() -> rusqlite::Result<Option<String>>,
    ) -> rusqlite::Result<bool> {
        if let Some((sweep, asked, _)) = self.repairs.get(&run) {
            // A sweep that hangs lets none start after it.
            return Ok(self.ended < *sweep && priory_runtime::clock::since(*asked) < OVERDUE);
        }
        let cause = short()?;
        let waits = cause.is_some();
        if let Some(cause) = cause {
            self.repairs.insert(
                run,
                (self.started + 1, priory_runtime::clock::instant(), cause),
            );
        }
        Ok(waits)
    }

    /// Whether `run` exited and waits for a sweep to repair it.
    pub(crate) fn repairing(&self, run: i64) -> bool {
        self.repairs.contains_key(&run)
    }

    /// Forgets the repairs of the runs that are not `live`.
    pub(crate) fn forget_repairs(&mut self, live: impl Fn(i64) -> bool) {
        self.repairs.retain(|run, _| live(*run));
    }

    /// Why `run` exited, when a sweep ran to repair it.
    pub(crate) fn repaired(&mut self, run: i64) -> Option<String> {
        self.repairs.remove(&run).map(|(_, _, cause)| cause)
    }

    /// Whether a repair waits for a sweep that did not start.
    pub(crate) fn asked(&self) -> bool {
        self.repairs
            .values()
            .any(|(sweep, _, _)| *sweep > self.started)
    }

    /// Starts a sweep, unless one or a retirement is under way.
    pub(crate) fn start(
        &mut self,
        db: &Connection,
        factory: &Factory,
        home: &Path,
    ) -> rusqlite::Result<bool> {
        if self.busy() {
            return Ok(false);
        }
        crate::evidence::sweep(db, home)?;
        crate::pictures::sweep(db)?;
        let now = priory_intake::intake::now().unwrap_or_else(|_| priory_runtime::clock::wall());
        crate::runners::pictures::sweep(db, now)?;
        let all = worktrees::found(home);
        worktrees::forget_scans(home, &all);
        let mut repos: Vec<_> = all.iter().map(|found| found.repo.clone()).collect();
        repos.dedup();
        let jobs = jobs(db, factory, all)?;
        // The thread reads the merges to count from the file: an in-memory state has none.
        let state = db.path().filter(|path| !path.is_empty()).map(PathBuf::from);
        // One per sweep: those behind it would wait for its git, in which their tasks can wake.
        let mut branch = None;
        while branch.is_none()
            && let Some(found) = self.branches.pop_front()
        {
            if ended(db, &found)?.is_ok() {
                branch = worktrees::Branch::of(home, &found);
            }
        }
        let home = home.to_path_buf();
        self.judging = Some(Off::new("the sweep's check of the worktrees".to_owned(), {
            move || {
                let cut = branch.and_then(|branch| branch.delete(&home));
                let judged = judge(&home, &repos, jobs);
                let lines = state.map_or_else(Vec::new, |state| {
                    crate::merge_lines::count(&home, &state, crate::merge_lines::BUDGET)
                });
                Judged {
                    cut,
                    lines,
                    ..judged
                }
            }
        }));
        self.started += 1;
        self.open = true;
        Ok(true)
    }

    /// Takes the sweep, or the retirement after it, one step on: at most one worktree goes. Returns
    /// whether the sweep just ended, or is late. `short` says the disk is short, which a retirement
    /// ends with.
    pub(crate) fn tick(
        &mut self,
        db: &Connection,
        factory: &Factory,
        home: &Path,
        short: impl FnOnce() -> bool,
    ) -> rusqlite::Result<bool> {
        let ended = |deleting: &mut Deleting| deleting.thread.thread.is_finished();
        for deleting in self.overdue.extract_if(.., ended).collect::<Vec<_>>() {
            self.removed(db, home, deleting)?;
        }
        if let Some(mut deleting) = self.deleting.take() {
            if ended(&mut deleting) {
                self.removed(db, home, deleting)?;
            } else if deleting.thread.turns_late() {
                self.overdue.push(deleting);
            } else {
                self.deleting = Some(deleting);
                return Ok(false);
            }
        }
        if let Some(mut judging) = self.judging.take() {
            if !judging.thread.is_finished() {
                let late = judging.turns_late();
                if late {
                    self.ended = self.started;
                }
                self.judging = Some(judging);
                return Ok(late);
            }
            if let Some(judged) = judging.join() {
                self.judged(db, factory, home, judged)?;
            }
            return Ok(false);
        }
        if let Some(entry) = self.next.pop_front() {
            self.remove(db, factory, home, entry)?;
            return Ok(false);
        }
        if self.open {
            self.open = false;
            record(home, &self.entries);
            self.ended = self.started;
            return Ok(true);
        }
        self.retire_next(db, factory, home, short)?;
        Ok(false)
    }

    /// Records what the thread found, and lists what may go.
    fn judged(
        &mut self,
        db: &Connection,
        factory: &Factory,
        home: &Path,
        judged: Judged,
    ) -> rusqlite::Result<()> {
        self.branches.extend(judged.cut);
        crate::merge_lines::store(db, &judged.lines)?;
        self.entries = assess(db, home, Judge::Answers(&judged.answers))?;
        record(home, &self.entries);
        let mut next: Vec<usize> = Vec::new();
        for (at, entry) in self.entries.iter().enumerate() {
            let Some(task) = task_of(&entry.found) else {
                continue;
            };
            let kept = entry.judged.is_some() || entry.state.is_empty();
            if judged.unfetched.contains(&entry.found.repo) {
                continue;
            }
            // A teardown that failed stays failed until the factory's teardown changes.
            if matches!(recipe::teardown_of(db, task)?, Some(Teardown::Failed(_)))
                && !entry.state.is_empty()
            {
                recipe::teardown(db, factory, task, &entry.found.repo, &entry.found.path)?;
            } else if !kept && entry.stays.is_none() {
                next.push(at);
            }
        }
        let tried = tried();
        next.sort_by_key(|at| tried.get(&removing(&self.entries[*at].found.path)).copied());
        self.next = next.into();
        Ok(())
    }

    /// Moves aside the worktree of `entries[at]`, or owes its teardown.
    fn remove(
        &mut self,
        db: &Connection,
        factory: &Factory,
        home: &Path,
        at: usize,
    ) -> rusqlite::Result<()> {
        let entry = &self.entries[at];
        let Some(task) = task_of(&entry.found) else {
            return Ok(());
        };
        let path = entry.found.path.clone();
        let taken = match busy(db, task, &format!("'{}'", entry.state))? {
            Some(reason) => Err(reason),
            None => {
                let torn = recipe::teardown(db, factory, task, &entry.found.repo, &path)?;
                // The walk of one that was owed a teardown comes at the next sweep.
                if !matches!(torn, Teardown::Done) || !entry.walked {
                    return Ok(());
                }
                // Only this thread starts runs, so none starts between these checks and the move.
                worktrees::take(home, &entry.found)
            }
        };
        match taken {
            Ok(taken) => {
                let (found, tip) = (entry.found.clone(), entry.tip.clone());
                let branch = !entry.retire;
                self.delete(home, taken, found, tip, branch, None);
            }
            Err(error) => self.stayed(home, &path, error),
        }
        Ok(())
    }

    /// Records why a worktree that was to go stays.
    pub(super) fn stayed(&mut self, home: &Path, path: &Path, error: String) {
        tried().insert(removing(path), priory_runtime::clock::instant());
        eprintln!("priory daemon: removing {}: {error}", path.display());
        if !path.exists() {
            return;
        }
        let entry = self
            .entries
            .iter_mut()
            .find(|entry| entry.found.path == path);
        if let Some(entry) = entry {
            entry.stays = Some(error.clone());
            entry.judged = Some(error);
            // The end of the sweep records it otherwise.
            if !self.open {
                record(home, &self.entries);
            }
        }
    }

    /// Checks what a tick moved aside and deletes it, on a thread.
    pub(super) fn delete(
        &mut self,
        home: &Path,
        mut taken: worktrees::Taken,
        found: Found,
        tip: Option<String>,
        branch: bool,
        retires: Option<i64>,
    ) {
        let home = home.to_path_buf();
        let path = found.path.clone();
        let remove = move || {
            if let Err(stays) = worktrees::detach(&home, &mut taken, tip.as_deref(), branch) {
                if taken.displaced {
                    let what = format!("removing {}: {stays}", path.display());
                    note(&home, MOVED, what, false);
                }
                return Removed {
                    stays: Some(stays),
                    cut: false,
                };
            }
            if let Some(error) = &taken.branch_stays {
                eprintln!("priory daemon: removing {}: {error}", path.display());
            }
            if let Err(error) = worktrees::dispose(&home, &taken) {
                eprintln!("priory daemon: removing {error}");
            }
            Removed {
                stays: None,
                cut: taken.branch_stays.as_deref().is_some_and(timed_out),
            }
        };
        self.deleting = Some(Deleting {
            found,
            retires,
            thread: Off::new("deleting a removed worktree".to_owned(), remove),
        });
    }

    /// Takes the answer of a thread that removed a worktree.
    fn removed(
        &mut self,
        db: &Connection,
        home: &Path,
        deleting: Deleting,
    ) -> rusqlite::Result<()> {
        let Deleting {
            found,
            retires,
            thread,
        } = deleting;
        let Some(Removed { stays, cut }) = thread.join() else {
            return Ok(());
        };
        if cut {
            self.branches.push_back(found);
            return Ok(());
        }
        match (stays, retires) {
            (Some(stays), Some(task)) => unretired(db, task, &found, &stays),
            (Some(stays), None) => {
                self.stayed(home, &found.path, stays);
                Ok(())
            }
            (None, _) => Ok(()),
        }
    }

    /// Retires asleep tasks, longest asleep first, while the disk is short: removes each clean
    /// worktree and keeps its branch and sessions. A task that cannot retire gets the reason once.
    pub(crate) fn retire(&mut self, db: &Connection) -> rusqlite::Result<()> {
        if self.retiring.is_some() {
            return Ok(());
        }
        let mut asleep = db
            .prepare(
                "SELECT id, worktree FROM tasks
                 WHERE state = 'asleep' AND worktree IS NOT NULL ORDER BY changed, id",
            )?
            .query_map([], |row| Ok((row.get(0)?, row.get::<_, String>(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        // Those that failed go last, or they would starve those behind them.
        let tried = tried();
        asleep.sort_by_key(|(_, worktree)| tried.get(&removing(Path::new(worktree))).copied());
        self.asleep = asleep.into();
        Ok(())
    }

    fn retire_next(
        &mut self,
        db: &Connection,
        factory: &Factory,
        home: &Path,
        short: impl FnOnce() -> bool,
    ) -> rusqlite::Result<()> {
        if let Some(mut retiring) = self.retiring.take() {
            if retiring.walk.thread.is_finished() {
                return self.retired(db, factory, home, retiring);
            }
            retiring.walk.turns_late();
            self.retiring = Some(retiring);
            return Ok(());
        }
        if self.asleep.is_empty() {
            return Ok(());
        }
        if !short() {
            self.asleep.clear();
            return Ok(());
        }
        let mut found = worktrees::found(home);
        while let Some((task, worktree)) = self.asleep.pop_front() {
            let at = found.iter().position(|found| {
                found.path.to_str() == Some(&worktree) && found.name == task.to_string()
            });
            let Some(at) = at else {
                continue;
            };
            let found = found.swap_remove(at);
            let (walked, home) = (found.clone(), home.to_path_buf());
            self.retiring = Some(Retiring {
                task,
                torn: recipe::torn(db, factory, task, &found.repo)?,
                walk: Off::new(format!("the walk of {worktree}"), move || {
                    worktrees::removable(&home, &walked, false)
                }),
                found,
            });
            return Ok(());
        }
        Ok(())
    }

    /// Retires the task whose walk ended, when nothing keeps its worktree.
    fn retired(
        &mut self,
        db: &Connection,
        factory: &Factory,
        home: &Path,
        retiring: Retiring,
    ) -> rusqlite::Result<()> {
        let Retiring {
            task,
            found,
            torn,
            walk,
        } = retiring;
        let walked = walk
            .join()
            .unwrap_or_else(|| Err("its check panicked".to_owned()));
        // Checked before the mark too, which clears the reason.
        let mut stays = match walked {
            Err(reason) => Some(reason),
            Ok(()) => busy(db, task, "'asleep'")?,
        };
        if stays.is_none() {
            // One teardown at a time: the next task's waits until this one retired and the disk
            // is measured again.
            match recipe::teardown(db, factory, task, &found.repo, &found.path)? {
                // A teardown that ended after the walk started asks for another walk.
                Teardown::Done if torn => {}
                Teardown::Done | Teardown::Runs => {
                    self.asleep.clear();
                    return Ok(());
                }
                Teardown::Failed(reason) => stays = Some(reason),
            }
        }
        if stays.is_none() {
            // Marked first, so a crash before the removal leaves a mark on a worktree, not the reverse.
            db.execute(
                "UPDATE tasks SET retired = strftime('%Y-%m-%dT%H:%M:%SZ', 'now'), reason = NULL
                 WHERE id = ?1",
                [task],
            )?;
            match worktrees::take(home, &found) {
                Ok(taken) => {
                    self.delete(home, taken, found, None, false, Some(task));
                    return Ok(());
                }
                Err(reason) => stays = Some(reason),
            }
        }
        let stays = stays.expect("a task that did not retire has a reason");
        unretired(db, task, &found, &stays)
    }
}

/// Says why `task` keeps its worktree, after a retirement was to take it.
fn unretired(db: &Connection, task: i64, found: &Found, stays: &str) -> rusqlite::Result<()> {
    tried().insert(removing(&found.path), priory_runtime::clock::instant());
    if found.path.exists() {
        db.execute("UPDATE tasks SET retired = NULL WHERE id = ?1", [task])?;
    }
    let reason = format!("cannot retire: {stays}");
    // A task that woke during the walk keeps its own reason.
    let reported = db.execute(
        "UPDATE tasks SET reason = ?2 WHERE id = ?1 AND state = 'asleep' AND reason IS NOT ?2",
        rusqlite::params![task, reason],
    )?;
    if reported > 0 {
        eprintln!("priory daemon: task {task} {reason}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sweep::tests::{Home, git, ignoring_target, until};
    use crate::sweep::{Delete, OVERDUE};
    use priory_runtime::runtime;
    use priory_runtime::worktrees;
    use std::path::PathBuf;
    use std::process::Command;
    use std::time::Duration;

    /// Ticks with every tick due until a retirement runs, and returns whether it ran.
    fn retires_while_always_due(home: &mut Home) -> bool {
        (0..20).any(|_| {
            let retires = home.tick(true, true);
            // What is in flight ends before the next tick, as when ticks are slower than it.
            if let Some(walk) = &home.reclaim.walk {
                until(|| walk.is_finished());
            }
            if let Some(delete) = &home.reclaim.delete {
                until(|| delete.thread.is_finished());
            }
            retires
        })
    }

    #[test]
    fn a_retirement_runs_though_every_tick_is_due() {
        let mut home = Home::new("always-due");
        assert!(retires_while_always_due(&mut home), "nothing to take");

        let tree = home.task(1, "asleep");
        assert!(retires_while_always_due(&mut home), "a folder to take");
        assert!(!tree.join("target").exists(), "the reclaim goes first");
        assert_eq!(home.traced(), 1);
        assert!(!home.tick(false, true), "once per due sweep");

        home.walk();
    }

    #[test]
    fn a_retirement_runs_though_a_stuck_leftover_is_retried_at_every_sweep() {
        let mut home = Home::new("due-stuck");
        let stuck = home.dir.join("reclaim/7-111111111111111111");
        std::fs::create_dir_all(stuck.join("nested/.git")).unwrap();
        assert!(retires_while_always_due(&mut home));
    }

    #[test]
    fn a_retirement_waits_10_minutes_for_a_delete_that_hangs() {
        let mut home = Home::new("hangs");
        let trees = [home.task(1, "asleep"), home.task(2, "asleep")];
        home.walk();
        let (release, hung) = std::sync::mpsc::channel::<()>();
        let output = home.reclaim.walk.take().unwrap().join().unwrap();
        home.reclaim.pending = output.into();
        let first = home.reclaim.pending.pop_front();
        home.reclaim.delete = Some(Delete::new(
            first,
            priory_runtime::clock::spawn(move || {
                let _ = hung.recv();
                Vec::new()
            }),
        ));
        assert!(!home.tick(true, true));

        home.reclaim.delete.as_mut().unwrap().started =
            priory_runtime::clock::stopwatch() - OVERDUE;
        assert!(home.tick(true, true));
        assert!(!home.tick(false, true), "once per due sweep");
        assert!(home.tick(true, true), "the next sweep waits no longer");
        assert!(trees.iter().all(|tree| tree.join("target").exists()));

        release.send(()).unwrap();
        home.deleted();
        home.tick(false, true);
        assert_eq!(home.traced(), 1);
        home.deleted();
        home.tick(false, true);
        assert_eq!(home.traced(), 2);
        assert_eq!(
            trees
                .iter()
                .filter(|tree| tree.join("target").exists())
                .count(),
            1,
            "the next folder goes once the delete ends"
        );
    }

    #[test]
    fn a_retirement_keeps_the_worktree_of_a_task_in_use() {
        let mut home = Home::new("in-use");
        let exclude = home.dir.join("repos/o/r/.git/info/exclude");
        std::fs::write(exclude, "target\n").unwrap();
        let tree = home.task(1, "asleep");
        home.db
            .execute(
                "INSERT INTO grants (bytes, pid, started, task, command, created)
                 VALUES (1, 1, 1, 1, 'build', 'now')",
                [],
            )
            .unwrap();
        home.retire();
        assert!(tree.exists());
        let reason: String = home
            .db
            .query_row("SELECT reason FROM tasks", [], |row| row.get(0))
            .unwrap();
        assert!(reason.contains("memory grant"), "{reason}");

        home.db.execute("DELETE FROM grants", []).unwrap();
        home.retire();
        assert!(!tree.exists());
    }

    #[test]
    fn no_tick_of_a_sweep_takes_2_seconds_and_each_removes_one_worktree_at_most() {
        let mut home = ignoring_target("ticks");
        let trees: Vec<PathBuf> = (1..=25).map(|task| home.task(task, "done")).collect();
        for folder in 0..200 {
            let folder = trees[0].join(format!("target/debug/{folder}"));
            std::fs::create_dir_all(&folder).unwrap();
            for file in 0..50 {
                std::fs::write(folder.join(file.to_string()), "").unwrap();
            }
        }
        let left = |trees: &[PathBuf]| trees.iter().filter(|tree| tree.exists()).count();
        let mut hung: Option<(PathBuf, Vec<u8>)> = None;
        let mut longest = Duration::ZERO;
        // The second sweep's thread meets the hung git, and the third one none.
        for sweep in 1..=3 {
            if sweep == 3 {
                let (index, read) = hung.as_ref().expect("a check hung");
                std::fs::remove_file(index).unwrap();
                std::fs::write(index, read).unwrap();
            }
            assert!(home.start_sweep());
            let deadline = priory_runtime::clock::stopwatch() + Duration::from_secs(120);
            loop {
                let before = left(&trees);
                let tick = priory_runtime::clock::stopwatch();
                let ended = home.sweep_tick();
                longest = longest.max(tick.elapsed());
                assert!(before <= left(&trees) + 1, "one worktree per tick");
                if ended {
                    break;
                }
                if hung.is_none() && left(&trees) == 20 {
                    let next = home.sweeping.next[0];
                    let name = &home.sweeping.entries[next].found.name;
                    // Git blocks on a fifo in place of the index, in the check of the moved folder.
                    let index = home
                        .dir
                        .join(format!("repos/o/r/.git/worktrees/{name}/index"));
                    let read = std::fs::read(&index).unwrap();
                    std::fs::remove_file(&index).unwrap();
                    runtime::run(Command::new("mkfifo").arg(&index)).unwrap();
                    hung = Some((index, read));
                }
                assert!(
                    priory_runtime::clock::stopwatch() < deadline,
                    "the sweep does not end"
                );
                std::thread::sleep(Duration::from_millis(5));
            }
            if sweep < 3 {
                assert_eq!(left(&trees), 1, "the hung check keeps its own worktree");
            }
        }

        assert!(longest < Duration::from_secs(2), "{longest:?}");
        assert_eq!(left(&trees), 0);
    }

    #[test]
    fn a_retirement_that_hangs_leaves_the_next_task_its_turn() {
        let mut home = ignoring_target("hung-retirement");
        let trees = [home.task(1, "asleep"), home.task(2, "asleep")];
        let index = home.dir.join("repos/o/r/.git/worktrees/1/index");
        std::fs::remove_file(&index).unwrap();
        runtime::run(Command::new("mkfifo").arg(&index)).unwrap();

        home.retire();

        assert!(trees[0].exists() && !trees[1].exists());
    }

    #[test]
    fn a_task_whose_worktree_changed_as_it_moved_is_not_retired() {
        let mut home = ignoring_target("moved-changed");
        let tree = home.task(1, "asleep");
        home.sweeping.retire(&home.db).unwrap();
        home.sweep_tick();
        let walk = &home.sweeping.retiring.as_ref().unwrap().walk;
        until(|| walk.thread.is_finished());
        std::fs::write(tree.join("late"), "x").unwrap();
        home.sweep_tick();
        assert!(home.sweeping.deleting.is_some(), "the tick runs no git");
        while home.sweeping.busy() {
            home.sweep_tick();
            std::thread::sleep(Duration::from_millis(5));
        }

        assert!(tree.join("late").exists());
        let (reason, retired): (String, Option<String>) = home
            .db
            .query_row("SELECT reason, retired FROM tasks", [], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .unwrap();
        assert_eq!(
            (reason.as_str(), retired),
            ("cannot retire: untracked files", None)
        );
    }

    #[test]
    fn a_sweep_deletes_the_branch_the_last_one_had_no_time_for() {
        let mut home = ignoring_target("cut-branch");
        let tree = home.task(1, "done");
        home.task(2, "done");
        let mut all = worktrees::found(&home.dir);
        let (other, found) = (all.remove(1), all.remove(0));
        let clone = home.dir.join("repos/o/r");
        git(
            &clone,
            &["worktree", "remove", "--force", tree.to_str().unwrap()],
        );
        home.db
            .execute("UPDATE tasks SET state = 'ready' WHERE id = 2", [])
            .unwrap();
        home.sweeping.branches = [other, found.clone()].into();
        let branch = |task| runtime::head(&clone, &format!("priory/{task}"));

        home.sweep();

        assert!(home.sweeping.branches.is_empty());
        assert_eq!(branch(1), None);
        assert!(branch(2).is_some(), "its task woke");

        // A delete that hangs is tried at the sweep after it.
        let config = clone.join(".git/config");
        let read = std::fs::read(&config).unwrap();
        std::fs::remove_file(&config).unwrap();
        runtime::run(Command::new("mkfifo").arg(&config)).unwrap();
        home.sweeping.branches = [found].into();
        assert!(home.start_sweep());
        let deadline = priory_runtime::clock::stopwatch() + Duration::from_secs(150);
        while !home.sweep_tick() {
            assert!(
                priory_runtime::clock::stopwatch() < deadline,
                "the sweep does not end"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        std::fs::remove_file(&config).unwrap();
        std::fs::write(&config, read).unwrap();
        assert_eq!(home.sweeping.branches.len(), 1);
    }

    #[test]
    fn a_repair_goes_with_its_run() {
        let mut sweeping = Sweeping::default();
        let short = || Ok(Some("disk full".to_owned()));
        assert!(sweeping.repairs(1, short).unwrap());
        assert!(sweeping.repairs(2, short).unwrap());
        sweeping.forget_repairs(|run| run == 2);
        assert_eq!(sweeping.repaired(1), None);
        assert!(sweeping.repaired(2).is_some());
    }

    #[test]
    fn a_repair_waits_for_a_sweep_that_starts_after_it_was_asked() {
        let mut home = ignoring_target("repair");
        home.task(1, "done");
        let short = || Ok(Some("disk full".to_owned()));
        assert!(!home.sweeping.repairs(1, || Ok(None)).unwrap());
        assert!(!home.sweeping.asked());
        assert!(home.start_sweep());

        assert!(home.sweeping.repairs(1, short).unwrap());
        while !home.sweep_tick() {}
        assert!(home.sweeping.asked(), "that sweep started before");
        assert!(home.sweeping.repairs(1, short).unwrap());
        home.sweep();

        assert!(!home.sweeping.asked());
        assert!(!home.sweeping.repairs(1, short).unwrap());

        // A sweep that hangs starts no other, so the repair waits 10 minutes at most.
        assert!(home.sweeping.repairs(2, short).unwrap());
        home.sweeping.repairs.get_mut(&2).unwrap().1 = priory_runtime::clock::stopwatch() - OVERDUE;
        assert!(!home.sweeping.repairs(2, short).unwrap());
        assert_eq!(home.sweeping.repaired(1).as_deref(), Some("disk full"));
    }
}
