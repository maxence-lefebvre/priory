//! Ending the processes an ended task's runs left in their systemd scopes. Each run's scope is
//! recorded at its first sample, and signalled only once its task has ended, off the tick.

use priory_runtime::{cgroup, runtime, slice, worktrees};
use rusqlite::{Connection, params};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, LazyLock, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// How long an ended run's agent gets to exit by itself before what is left counts as a leftover.
const GRACE: Duration = Duration::from_secs(5);
/// How long the leftovers get after `SIGTERM`, before `SIGKILL`.
const STOP_TIMEOUT: Duration = Duration::from_secs(5);
/// How long a signal that failed, or a `SIGKILL` that left a process, waits before the next try.
const RETRY: Duration = Duration::from_secs(30);
/// How many `systemctl kill` calls run at once, so a hung systemd ties up few threads.
const SENDS: usize = 2;

/// Whether the run `other` still owns its pane: it is live, or its task kept its process. A run
/// carried into the next step hands its pane, and so its scope, to a new row.
const IN_USE: &str = "(other.ended IS NULL OR other.id IN (SELECT run FROM kept_runs))";

/// What the leftovers' handling reads and does outside the state file.
pub(crate) trait Host: Send + Sync {
    /// The processes in the cgroup `scope`, None once it is gone.
    fn processes(&self, scope: &str) -> Option<Vec<u32>>;
    /// The inode of the cgroup folder `scope`.
    fn inode(&self, scope: &str) -> Option<u64>;
    /// Sends `signal` to every process of the unit `unit`. It may block.
    fn signal(&self, unit: &str, signal: &str) -> Result<(), String>;
    fn now(&self) -> Instant;
}

/// The machine's cgroups and systemd user manager.
struct System;

impl Host for System {
    fn processes(&self, scope: &str) -> Option<Vec<u32>> {
        cgroup::processes(scope)
    }
    fn inode(&self, scope: &str) -> Option<u64> {
        cgroup::inode(scope)
    }
    fn signal(&self, unit: &str, signal: &str) -> Result<(), String> {
        slice::signal(unit, signal)
    }
    fn now(&self) -> Instant {
        priory_runtime::clock::instant()
    }
}

/// This boot and this daemon's home, which a scope must have been recorded under to be signalled.
fn owner() -> String {
    let boot = std::fs::read_to_string("/proc/sys/kernel/random/boot_id").unwrap_or_default();
    let home = runtime::home();
    let home = std::fs::canonicalize(&home).unwrap_or(home);
    format!("{} {}", boot.trim(), home.display())
}

static LEFTOVERS: LazyLock<Mutex<Leftovers>> =
    LazyLock::new(|| Mutex::new(Leftovers::new(Arc::new(System), owner())));

fn leftovers() -> std::sync::MutexGuard<'static, Leftovers> {
    LEFTOVERS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Takes the cgroup path of live run `run`'s scope, which its pane's process is in.
pub(crate) fn scoped(run: i64, scope: &str) {
    leftovers().scoped(run, scope);
}

/// Records the scopes of the runs in `live`, and ends what ended tasks' runs left.
pub(crate) fn tend(db: &Connection, live: &BTreeSet<i64>) {
    // A busy state file must not fail the room check: the next tick tries again.
    if let Err(error) = leftovers().tend(db, live) {
        eprintln!("priory daemon: cannot end the processes ended runs left yet: {error}");
    }
}

/// `reason`, with the run and task whose scope holds the process it names, such as `a process runs
/// in it: node 505656 (run 7 of task 1981)`, or `(not a run's)`. Any other reason stays as it is.
pub(crate) fn owned(db: &Connection, reason: String) -> rusqlite::Result<String> {
    use worktrees::OCCUPIED;
    let Some((process, unit)) = worktrees::occupant_of(&reason) else {
        return Ok(reason);
    };
    let Some(unit) = unit else {
        return Ok(format!("{OCCUPIED}: {process} (not a run's)"));
    };
    let owner = leftovers().owner.clone();
    let scopes: Vec<(i64, i64, String)> = db
        .prepare(
            "SELECT runs.id, runs.task, run_scopes.scope FROM run_scopes
             JOIN runs ON runs.id = run_scopes.run WHERE run_scopes.owner = ?1
             ORDER BY runs.id DESC",
        )?
        .query_map([owner], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let run = scopes
        .into_iter()
        .find(|(_, _, scope)| scope.rsplit('/').next() == Some(unit));
    Ok(match run {
        Some((run, task, _)) => format!("{OCCUPIED}: {process} (run {run} of task {task})"),
        None => format!("{OCCUPIED}: {process} (in {unit}, of no run Priory recorded)"),
    })
}

/// Where the ending of one ended run's leftovers stands.
struct Ending {
    /// When this daemon first saw the run ended with processes left.
    seen: Instant,
    /// When a `SIGTERM` was delivered, and when the last `SIGKILL` was.
    termed: Option<Instant>,
    killed: Option<Instant>,
    /// When the last signal failed, so the next waits `RETRY`.
    failed: Option<Instant>,
    /// The signal being sent, on its thread.
    sending: Option<(&'static str, JoinHandle<Result<(), String>>)>,
}

pub(crate) struct Leftovers {
    host: Arc<dyn Host>,
    owner: String,
    /// Each live run's scope, and whether `run_scopes` holds it yet.
    scopes: BTreeMap<i64, (String, bool)>,
    endings: BTreeMap<i64, Ending>,
}

impl Leftovers {
    pub(crate) fn new(host: Arc<dyn Host>, owner: String) -> Leftovers {
        Leftovers {
            host,
            owner,
            scopes: BTreeMap::new(),
            endings: BTreeMap::new(),
        }
    }

    pub(crate) fn scoped(&mut self, run: i64, scope: &str) {
        let seen = self.scopes.get(&run).is_some_and(|(kept, _)| kept == scope);
        if !seen {
            self.scopes.insert(run, (scope.to_owned(), false));
        }
    }

    /// Records the new scopes of the runs in `live`. Then, for each ended run of an ended task
    /// whose scope still holds processes, sends `SIGTERM` once `GRACE` passed, and `SIGKILL`
    /// `STOP_TIMEOUT` after a delivered `SIGTERM`. It signals only a scope recorded under this
    /// boot and home, with the same cgroup folder, and none while the task holds a memory grant
    /// or a live or kept run shares the pane or the scope. The signals go on threads, at most
    /// `SENDS` at once and one per scope, so a hung systemd never holds the tick.
    pub(crate) fn tend(&mut self, db: &Connection, live: &BTreeSet<i64>) -> rusqlite::Result<()> {
        for (run, (scope, recorded)) in &mut self.scopes {
            if *recorded {
                continue;
            }
            let Some(inode) = self.host.inode(scope) else {
                continue;
            };
            db.execute(
                "INSERT OR REPLACE INTO run_scopes (run, scope, owner, inode)
                 VALUES (?1, ?2, ?3, ?4)",
                params![run, &*scope, &self.owner, inode as i64],
            )?;
            *recorded = true;
        }
        self.scopes.retain(|run, _| live.contains(run));
        let ended: Vec<(i64, String, i64, i64, bool)> = db
            .prepare(&format!(
                "SELECT run_scopes.run, run_scopes.scope, run_scopes.inode, runs.task,
                   tasks.state IN ('done', 'failed', 'dropped')
                   AND NOT EXISTS (SELECT 1 FROM grants WHERE grants.task = runs.task)
                   AND NOT EXISTS (SELECT 1 FROM runs AS other
                     WHERE other.tmux = runs.tmux AND other.session = runs.session AND {IN_USE})
                   AND NOT EXISTS (SELECT 1 FROM run_scopes AS same
                     JOIN runs AS other ON other.id = same.run
                     WHERE same.scope = run_scopes.scope AND {IN_USE})
                 FROM run_scopes JOIN runs ON runs.id = run_scopes.run
                 JOIN tasks ON tasks.id = runs.task
                 WHERE runs.ended IS NOT NULL AND run_scopes.owner = ?1"
            ))?
            .query_map([&self.owner], |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ))
            })?
            .collect::<rusqlite::Result<_>>()?;
        let mut kept = BTreeSet::new();
        for (run, scope, inode, task, may) in ended {
            let left = self.host.processes(&scope).unwrap_or_default();
            let same = self.host.inode(&scope) == Some(inode as u64);
            if left.is_empty() || !same {
                db.execute("DELETE FROM run_scopes WHERE run = ?1", [run])?;
                continue;
            }
            kept.insert(run);
            if may {
                self.end(run, task, &scope, &left);
            }
        }
        // A signal still on its way keeps its entry, so it counts against `SENDS` until it ends.
        self.endings
            .retain(|run, ending| kept.contains(run) || ending.sending.is_some());
        for ending in self.endings.values_mut() {
            let finished = ending
                .sending
                .as_ref()
                .is_some_and(|(_, sent)| sent.is_finished());
            if finished {
                let (signal, sent) = ending.sending.take().expect("a signal is on its way");
                let now = self.host.now();
                match sent
                    .join()
                    .unwrap_or_else(|_| Err("its thread panicked".to_owned()))
                {
                    Ok(()) if signal == "TERM" => ending.termed = Some(now),
                    Ok(()) => ending.killed = Some(now),
                    Err(error) => {
                        eprintln!("priory daemon: cannot send SIG{signal}: {error}");
                        ending.failed = Some(now);
                    }
                }
            }
        }
        Ok(())
    }

    /// Starts the next signal for run `run`'s leftovers `left` in `scope`, when one is due.
    fn end(&mut self, run: i64, task: i64, scope: &str, left: &[u32]) {
        let now = self.host.now();
        let sending = self
            .endings
            .values()
            .filter(|e| e.sending.is_some())
            .count();
        let ending = self.endings.entry(run).or_insert(Ending {
            seen: now,
            termed: None,
            killed: None,
            failed: None,
            sending: None,
        });
        let since = |at: Option<Instant>, wait: Duration| at.is_none_or(|at| now - at >= wait);
        let signal = match ending.termed {
            _ if ending.sending.is_some() || sending >= SENDS => return,
            _ if now - ending.seen < GRACE || !since(ending.failed, RETRY) => return,
            None => "TERM",
            Some(termed) if now - termed >= STOP_TIMEOUT && since(ending.killed, RETRY) => "KILL",
            Some(_) => return,
        };
        let unit = scope.rsplit('/').next().unwrap_or(scope).to_owned();
        if signal == "TERM" && ending.failed.is_none() {
            eprintln!(
                "priory daemon: run {run} of task {task} ended and left {} in {unit}: ending them",
                worktrees::named(left)
            );
        }
        let host = Arc::clone(&self.host);
        let sent = priory_runtime::clock::spawn(move || host.signal(&unit, signal));
        ending.sending = Some((signal, sent));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Condvar;

    const SCOPE: &str = "/user.slice/priory-agents.slice/run-r1.scope";

    /// A fake host: scopes with their inode and processes, a clock the test moves, and a signal
    /// that ends the scope's processes, unless `ignored` and it is a TERM, fails while `failing`,
    /// and blocks while `held`.
    #[derive(Default)]
    struct Fake {
        state: Mutex<State>,
        released: Condvar,
    }

    #[derive(Default)]
    struct State {
        scopes: BTreeMap<String, (u64, Vec<u32>)>,
        elapsed: Duration,
        sent: Vec<(String, String)>,
        failing: bool,
        held: bool,
        blocked: usize,
        ignored: bool,
    }

    impl Fake {
        fn state(&self) -> std::sync::MutexGuard<'_, State> {
            self.state.lock().unwrap()
        }
        fn sent(&self) -> Vec<String> {
            let state = self.state();
            state
                .sent
                .iter()
                .map(|(unit, signal)| format!("{signal} {unit}"))
                .collect()
        }
        fn release(&self) {
            self.state().held = false;
            self.released.notify_all();
        }
    }

    static START: LazyLock<Instant> = LazyLock::new(priory_runtime::clock::stopwatch);

    impl Host for Fake {
        fn processes(&self, scope: &str) -> Option<Vec<u32>> {
            self.state().scopes.get(scope).map(|(_, pids)| pids.clone())
        }
        fn inode(&self, scope: &str) -> Option<u64> {
            self.state().scopes.get(scope).map(|(inode, _)| *inode)
        }
        fn signal(&self, unit: &str, signal: &str) -> Result<(), String> {
            let mut state = self.state();
            state.blocked += 1;
            while state.held {
                state = self.released.wait(state).unwrap();
            }
            state.blocked -= 1;
            if state.failing {
                return Err("timed out after 30s".to_owned());
            }
            state.sent.push((unit.to_owned(), signal.to_owned()));
            let ignored = state.ignored && signal == "TERM";
            if !ignored {
                let own = |scope: &&String| scope.rsplit('/').next() == Some(unit);
                let scopes = state.scopes.iter_mut().filter(|(scope, _)| own(scope));
                scopes.for_each(|(_, (_, pids))| pids.clear());
            }
            Ok(())
        }
        fn now(&self) -> Instant {
            *START + self.state().elapsed
        }
    }

    struct Bench {
        db: Connection,
        fake: Arc<Fake>,
        leftovers: Leftovers,
    }

    impl Bench {
        fn new() -> Bench {
            let fake = Arc::new(Fake::default());
            Bench {
                db: crate::state::memory(),
                leftovers: Leftovers::new(fake.clone(), "boot home".to_owned()),
                fake,
            }
        }

        /// Task `task` in `state`, with live run `run` on tmux session `tmux` in scope `scope`,
        /// which holds process 900 + run unless another run's process is there already.
        fn run(&mut self, task: i64, state: &str, run: i64, tmux: &str, scope: &str) {
            self.db
                .execute(
                    "INSERT OR IGNORE INTO tasks (id, key, workflow, step, state, trigger, source)
                     VALUES (?1, ?1, 'build', 'implement', ?2, 't', 'e')",
                    params![task, state],
                )
                .unwrap();
            self.db
                .execute(
                    "INSERT INTO runs (id, task, step, tmux, session) VALUES (?1, ?2, 'implement', ?3, 's')",
                    params![run, task, tmux],
                )
                .unwrap();
            let inode = 100 + run as u64;
            let mut fake = self.fake.state();
            fake.scopes
                .entry(scope.to_owned())
                .or_insert((inode, vec![900 + run as u32]));
            drop(fake);
            self.leftovers.scoped(run, scope);
            self.tend(&[run]);
        }

        fn ended(&mut self, run: i64) {
            self.db
                .execute(
                    "UPDATE runs SET ended = 'now', ended_as = 'done' WHERE id = ?1",
                    [run],
                )
                .unwrap();
        }

        fn tend(&mut self, live: &[i64]) {
            let live = live.iter().copied().collect();
            self.leftovers.tend(&self.db, &live).unwrap();
        }

        /// Moves the clock by `seconds`, tends, and waits for the signals on their way.
        fn after(&mut self, seconds: u64, live: &[i64]) {
            self.fake.state().elapsed += Duration::from_secs(seconds);
            self.tend(live);
            while self.leftovers.endings.values().any(|e| e.sending.is_some()) {
                std::thread::sleep(Duration::from_millis(5));
                self.tend(live);
            }
        }
    }

    /// Task 1 done, its run 1 ended with process 901 left in `SCOPE`.
    fn done() -> Bench {
        let mut bench = Bench::new();
        bench.run(1, "running", 1, "t1", SCOPE);
        bench.ended(1);
        bench
            .db
            .execute("UPDATE tasks SET state = 'done' WHERE id = 1", [])
            .unwrap();
        bench.tend(&[]);
        bench
    }

    #[test]
    fn an_ended_tasks_leftovers_get_term_after_the_grace_and_kill_when_they_ignore_it() {
        let mut bench = done();
        bench.fake.state().ignored = true;
        bench.after(4, &[]);
        assert!(
            bench.fake.sent().is_empty(),
            "the agent may still be closing"
        );
        bench.after(1, &[]);
        assert_eq!(bench.fake.sent(), ["TERM run-r1.scope"]);
        bench.after(4, &[]);
        assert_eq!(bench.fake.sent(), ["TERM run-r1.scope"]);
        bench.after(1, &[]);
        assert_eq!(
            bench.fake.sent(),
            ["TERM run-r1.scope", "KILL run-r1.scope"]
        );
        bench.after(1, &[]);
        let gone: i64 = bench
            .db
            .query_row("SELECT count(*) FROM run_scopes", [], |row| row.get(0))
            .unwrap();
        assert_eq!(gone, 0, "a scope with no process left is forgotten");
    }

    #[test]
    fn a_sleeping_ready_or_held_task_keeps_what_its_run_left() {
        for state in ["asleep", "ready", "held", "queued"] {
            let mut bench = Bench::new();
            bench.run(1, "running", 1, "t1", SCOPE);
            bench.ended(1);
            bench
                .db
                .execute("UPDATE tasks SET state = ?1 WHERE id = 1", [state])
                .unwrap();
            bench.tend(&[]);
            bench.after(60, &[]);
            assert!(bench.fake.sent().is_empty(), "{state}");
        }
    }

    #[test]
    fn a_run_kept_for_its_task_keeps_its_scope() {
        let mut bench = done();
        bench
            .db
            .execute("INSERT INTO kept_runs (task, run) VALUES (1, 1)", [])
            .unwrap();
        bench.after(60, &[]);
        assert!(bench.fake.sent().is_empty());
    }

    #[test]
    fn a_pane_another_tasks_live_run_carries_on_keeps_its_scope() {
        let mut bench = done();
        // A live run of task 2 on the same tmux and harness sessions, not sampled yet.
        bench
            .db
            .execute(
                "INSERT OR IGNORE INTO tasks (id, key, workflow, step, state, trigger, source)
             VALUES (2, 2, 'build', 'implement', 'running', 't', 'e')",
                [],
            )
            .unwrap();
        bench.db.execute("INSERT INTO runs (id, task, step, tmux, session) VALUES (2, 2, 'implement', 't1', 's')", []).unwrap();
        bench.after(60, &[2]);
        assert!(bench.fake.sent().is_empty());
    }

    #[test]
    fn a_scope_a_live_run_was_sampled_in_is_never_signalled() {
        let mut bench = done();
        bench.run(2, "running", 2, "t2", SCOPE);
        bench.after(60, &[2]);
        assert!(bench.fake.sent().is_empty());
    }

    #[test]
    fn a_held_grant_keeps_the_scope_until_it_ends() {
        let mut bench = done();
        bench.db.execute(
            "INSERT INTO grants (bytes, pid, started, task, command) VALUES (1, 1, 1, 1, 'make')",
            [],
        ).unwrap();
        bench.after(60, &[]);
        assert!(bench.fake.sent().is_empty());
        bench.db.execute("DELETE FROM grants", []).unwrap();
        bench.after(1, &[]);
        assert_eq!(bench.fake.sent(), ["TERM run-r1.scope"]);
    }

    #[test]
    fn a_scope_of_another_home_or_boot_or_cgroup_is_never_signalled() {
        let mut bench = done();
        bench
            .db
            .execute("UPDATE run_scopes SET owner = 'boot other-home'", [])
            .unwrap();
        bench.after(60, &[]);
        assert!(bench.fake.sent().is_empty(), "a copied state file");
        bench
            .db
            .execute("UPDATE run_scopes SET owner = 'boot home', inode = 7", [])
            .unwrap();
        bench.after(60, &[]);
        assert!(bench.fake.sent().is_empty(), "a new scope of the same name");
    }

    #[test]
    fn a_term_that_failed_is_tried_again_and_never_followed_by_kill() {
        let mut bench = done();
        bench.fake.state().failing = true;
        bench.after(5, &[]);
        bench.after(29, &[]);
        assert!(bench.fake.sent().is_empty());
        bench.fake.state().failing = false;
        bench.after(1, &[]);
        assert_eq!(bench.fake.sent(), ["TERM run-r1.scope"]);
    }

    #[test]
    fn a_hung_systemctl_holds_no_tick_and_at_most_two_signals_wait_on_it() {
        let mut bench = Bench::new();
        for run in 1..=3 {
            let scope = format!("/user.slice/priory-agents.slice/run-r{run}.scope");
            bench.run(run, "running", run, &format!("t{run}"), &scope);
            bench.ended(run);
        }
        bench
            .db
            .execute("UPDATE tasks SET state = 'done'", [])
            .unwrap();
        bench.fake.state().held = true;
        bench.tend(&[]);
        bench.fake.state().elapsed += GRACE;
        for _ in 0..3 {
            bench.tend(&[]);
        }
        let deadline = priory_runtime::clock::stopwatch() + Duration::from_secs(20);
        while bench.fake.state().blocked < 2 {
            assert!(
                priory_runtime::clock::stopwatch() < deadline,
                "the signals never started"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        bench.tend(&[]);
        assert_eq!(bench.fake.state().blocked, 2);
        bench.fake.release();
        bench.after(0, &[]);
        bench.after(0, &[]);
        assert_eq!(bench.fake.sent().len(), 3);
    }
}
