//! The worktrees and detached checkouts that starts make on threads of their own, so a clone, a
//! fetch or a checkout of a large repository never holds the daemon's pass
//! (docs/daemon/runs.md#making-the-worktree).
//!
//! Git adds a worktree at its own folder, as a start inside the pass did. The task's `starts` row
//! says the folder is being made: the queue and the code steps leave the task alone while it is
//! there, and a later pass records the worktree and drops the row in one transaction. A row a
//! stopped daemon left is a hint, never proof: the next daemon clears its folder only when no run of
//! the task came after the row and git shows nothing in it but the unfinished add. It keeps the
//! folder otherwise, and blocks the task in the state file, so no start takes it as a worktree.

use super::*;

/// A task's worktree as a thread made it, or why it could not, and the bytes its files take when
/// the thread measured them.
type Made = (
    Result<(std::path::PathBuf, String, runtime::Added), String>,
    Option<u64>,
);

/// How a task's reason reads while a thread makes its worktree.
pub(crate) const MAKES: &str = "makes its worktree";

/// How a task's reason reads while a thread makes its run's detached checkout.
pub(crate) const CHECKS_OUT: &str = "makes its detached checkout";

/// How a task's reason reads while a thread clones `repo`, whose size no start knows yet: the next
/// start measures the disk with the clone.
pub(crate) fn cloning(repo: &str) -> String {
    format!("waits for room: {repo} is being cloned, so its size is not known yet")
}

/// How often, and how many times, the daemon tries again to clear a worktree a stopped daemon was
/// making: 30 tries 10 s apart, about 5 minutes, before the task blocks with why.
const RETRY: std::time::Duration = std::time::Duration::from_secs(10);
const TRIES: u32 = 30;

/// A row a stopped daemon left, whose worktree could not be cleared yet.
struct Stale {
    repo: String,
    folder: String,
    new: bool,
    tries: u32,
    next: std::time::Instant,
}

/// What a thread makes for a task's start.
enum Job {
    /// The task's worktree in `repo`, for a task that stacks on another task's branch or not. The
    /// thread `measures` the worktree's size when no other one of `repo` does or did.
    Worktree {
        repo: String,
        stacked: bool,
        measures: bool,
        made: std::thread::JoinHandle<Made>,
    },
    /// A detached checkout of `head` for the run whose session will be `session`.
    Checkout {
        head: String,
        session: String,
        made: std::thread::JoinHandle<Result<std::path::PathBuf, String>>,
    },
}

impl Job {
    fn is_finished(&self) -> bool {
        match self {
            Job::Worktree { made, .. } => made.is_finished(),
            Job::Checkout { made, .. } => made.is_finished(),
        }
    }
}

/// A detached checkout a thread made, or why it could not: its head, its run's session and folder.
type Checkout = (String, Result<(String, std::path::PathBuf), String>);

/// The worktree a start asks a thread to make: `folder` of `repo`, from the branch `from` of the
/// task it stacks on, else the default branch, which GitHub names when `vouch`.
pub(super) struct Plan<'a> {
    pub(super) repo: &'a str,
    pub(super) folder: &'a str,
    pub(super) from: Option<&'a str>,
    pub(super) vouch: bool,
    pub(super) keep: bool,
}

/// What threads make, by task, and what they made that a start has not taken yet.
#[derive(Default)]
pub(super) struct Making {
    jobs: HashMap<i64, Job>,
    failed: HashMap<i64, String>,
    checkouts: HashMap<i64, Checkout>,
    /// The bytes the files of the last worktree made of each repository take.
    sizes: HashMap<String, u64>,
    /// The rows a stopped daemon left whose worktree a later pass tries to clear again.
    stale: HashMap<i64, Stale>,
}

impl Making {
    /// Makes `task`'s worktree as `plan` says, on a thread. Its `starts` row counts the start, as a
    /// live run of `agent`, until a later pass picks the worktree up.
    pub(super) fn begin(
        &mut self,
        db: &Connection,
        home: &Path,
        task: i64,
        agent: &str,
        plan: Plan,
    ) -> rusqlite::Result<()> {
        if self.jobs.contains_key(&task) {
            return set_reason(db, task, MAKES);
        }
        let new = match runtime::branch_held(home, plan.repo, plan.folder) {
            Ok(held) => !held,
            Err(error) => {
                let reason = format!("cannot read the branch of its worktree: {error}");
                self.failed.insert(task, reason);
                return Ok(());
            }
        };
        db.execute(
            "INSERT OR REPLACE INTO starts (task, agent, new, repo, folder, runs)
             VALUES (?1, ?2, ?3, ?4, ?5, (SELECT COALESCE(MAX(id), 0) FROM runs WHERE task = ?1))",
            rusqlite::params![task, agent, new, plan.repo, plan.folder],
        )?;
        // One thread a repository reads the size of its files, since that reads every blob.
        let measure = !self.sizes.contains_key(plan.repo)
            && !self.jobs.values().any(|job| {
                matches!(job, Job::Worktree { repo, measures: true, .. } if repo == plan.repo)
            });
        let (home, repo, folder) = (
            home.to_owned(),
            plan.repo.to_owned(),
            plan.folder.to_owned(),
        );
        let from = plan.from.map(str::to_owned);
        let (vouch, keep) = (plan.vouch, plan.keep);
        let made = priory_runtime::clock::spawn(move || {
            let made = runtime::worktree(&home, &repo, &folder, from.as_deref(), vouch, keep);
            let bytes = match &made {
                Ok((path, _, _)) if measure => runtime::tracked_bytes(path),
                _ => None,
            };
            (made, bytes)
        });
        let job = Job::Worktree {
            repo: plan.repo.to_owned(),
            stacked: plan.from.is_some(),
            measures: measure,
            made,
        };
        self.jobs.insert(task, job);
        set_reason(db, task, MAKES)
    }

    /// Makes the detached checkout of `head` for `task`'s run of `agent`, whose session will be
    /// `session`, with `make` on a thread, as `begin` makes a worktree.
    pub(super) fn begin_checkout(
        &mut self,
        db: &Connection,
        task: i64,
        agent: &str,
        (head, session): (&str, &str),
        make: impl FnOnce() -> Result<std::path::PathBuf, String> + Send + 'static,
    ) -> rusqlite::Result<()> {
        if let std::collections::hash_map::Entry::Vacant(vacant) = self.jobs.entry(task) {
            db.execute(
                "INSERT OR REPLACE INTO starts (task, agent) VALUES (?1, ?2)",
                rusqlite::params![task, agent],
            )?;
            vacant.insert(Job::Checkout {
                head: head.to_owned(),
                session: session.to_owned(),
                made: priory_runtime::clock::spawn(make),
            });
        }
        set_reason(db, task, CHECKS_OUT)
    }

    /// Whether no thread makes anything, so the daemon can stop for an upgrade without making it
    /// again.
    pub(super) fn is_empty(&self) -> bool {
        self.jobs.is_empty() && self.stale.is_empty()
    }

    /// Why a new worktree of `repo` waits: a thread clones it, and the clone's size shows on the
    /// disk only once it is made.
    pub(super) fn waits(&self, home: &Path, repo: &str) -> Option<String> {
        let made = self
            .jobs
            .values()
            .any(|job| matches!(job, Job::Worktree { repo: making, .. } if making == repo));
        (made && !home.join("repos").join(repo).exists()).then(|| cloning(repo))
    }

    /// The bytes the worktrees being made will take, so the disk a start measures counts them
    /// before git writes them: the last worktree of the repository made, else twice the clone's
    /// packed objects, which a checkout of them takes about.
    pub(super) fn under_way(&self, home: &Path) -> u64 {
        self.jobs
            .values()
            .filter_map(|job| match job {
                Job::Worktree { repo, .. } => Some(
                    self.sizes
                        .get(repo)
                        .copied()
                        .unwrap_or_else(|| 2 * packed(&home.join("repos").join(repo))),
                ),
                Job::Checkout { .. } => None,
            })
            .sum()
    }

    /// Why the last making of `task`'s worktree failed, once.
    pub(super) fn failure(&mut self, task: i64) -> Option<String> {
        self.failed.remove(&task)
    }

    /// The session and folder of the detached checkout of `head` a thread made for `task`, or why
    /// it could not, once. A checkout of another head is dropped, and its folder with it.
    pub(super) fn checkout(
        &mut self,
        task: i64,
        head: &str,
    ) -> Option<Result<(String, std::path::PathBuf), String>> {
        let (made, checkout) = self.checkouts.remove(&task)?;
        (made == head).then_some(checkout)
    }

    /// Whether a thread makes, or made, the detached checkout of the run whose session is `session`.
    pub(super) fn keeps(&self, session: &str) -> bool {
        let made = self.checkouts.values().any(|(_, checkout)| {
            checkout
                .as_ref()
                .is_ok_and(|(made, _)| made.as_str() == session)
        });
        made || self.jobs.values().any(
            |job| matches!(job, Job::Checkout { session: making, .. } if making.as_str() == session),
        )
    }

    /// Records each worktree a thread finished, as a start that found it records it, and drops its
    /// `starts` row in the same transaction, so a stop between them leaves the row and the next
    /// daemon makes the worktree again. Keeps each checkout for the task's start. A cancel or a
    /// give while a thread worked leaves the worktree as a start that waits leaves it. A row a
    /// stopped daemon left is tried again first, when due.
    pub(super) fn collect(
        &mut self,
        db: &mut Connection,
        trace: &crate::trace::Trace,
        home: &Path,
    ) -> Result<(), Error> {
        let now = priory_runtime::clock::instant();
        let due: Vec<i64> = self
            .stale
            .iter()
            .filter(|(_, stale)| stale.next <= now)
            .map(|(task, _)| *task)
            .collect();
        for task in due {
            let stale = self.stale.remove(&task).expect("listed as due");
            self.clear(db, home, task, stale)?;
        }
        // A row left for a task that did not wait then, such as a held one, is judged once it waits.
        self.judge(
            db,
            home,
            "WHERE task IN (SELECT id FROM tasks WHERE state IN ('queued', 'ready'))",
        )?;
        let finished: Vec<i64> = self
            .jobs
            .iter()
            .filter(|(_, job)| job.is_finished())
            .map(|(task, _)| *task)
            .collect();
        for task in finished {
            let tx = db.transaction()?;
            match self.jobs.remove(&task).expect("listed as finished") {
                Job::Worktree {
                    repo,
                    stacked,
                    made,
                    ..
                } => {
                    let (made, bytes) = made
                        .join()
                        .unwrap_or_else(|_| (Err(PANICKED.to_owned()), None));
                    if let Some(bytes) = bytes {
                        self.sizes.insert(repo.clone(), bytes);
                    }
                    match made {
                        Ok((worktree, _, added)) => {
                            found(&tx, trace, task, (&repo, stacked), &worktree, &added)?;
                        }
                        Err(reason) => {
                            self.failed.insert(task, reason);
                        }
                    }
                }
                Job::Checkout {
                    head,
                    session,
                    made,
                } => {
                    let made = made.join().unwrap_or_else(|_| Err(PANICKED.to_owned()));
                    self.checkouts
                        .insert(task, (head, made.map(|path| (session, path))));
                }
            }
            tx.execute("DELETE FROM starts WHERE task = ?1", [task])?;
            tx.commit()?;
        }
        // What no start took goes once its task left the queue: a later start makes its own.
        let gone = {
            let mut queued =
                db.prepare("SELECT state IN ('queued', 'ready') FROM tasks WHERE id = ?1")?;
            let mut gone = Vec::new();
            for task in self.checkouts.keys().chain(self.failed.keys()) {
                let active: Option<bool> = queued.query_row([task], |row| row.get(0)).optional()?;
                if active != Some(true) {
                    gone.push(*task);
                }
            }
            gone
        };
        for task in gone {
            self.checkouts.remove(&task);
            self.failed.remove(&task);
        }
        Ok(())
    }

    /// Clears each worktree a stopped daemon's thread was making, as `clear` says, so the task's
    /// next start makes it again with its setup. A row whose task ran since it was written, as under
    /// a release before 264, only goes: its folder holds that run's work.
    pub(super) fn recover(&mut self, db: &Connection, home: &Path) -> rusqlite::Result<()> {
        self.judge(db, home, "")
    }

    /// Judges each row `filter` keeps that no thread makes and no retry waits on, as `recover` does.
    fn judge(&mut self, db: &Connection, home: &Path, filter: &str) -> rusqlite::Result<()> {
        type Row = (i64, Option<String>, Option<String>, bool, bool);
        let rows: Vec<Row> = {
            let mut statement = db.prepare(&format!(
                "SELECT task, repo, folder, new,
                   EXISTS (SELECT 1 FROM runs WHERE runs.task = starts.task AND runs.id > starts.runs)
                 FROM starts {filter}"
            ))?;
            statement
                .query_map([], |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                    ))
                })?
                .collect::<rusqlite::Result<_>>()?
        };
        for (task, repo, folder, new, ran) in rows {
            if self.jobs.contains_key(&task) || self.stale.contains_key(&task) {
                continue;
            }
            match (repo, folder) {
                (Some(repo), Some(folder)) if !ran => {
                    let next = priory_runtime::clock::instant();
                    let stale = Stale {
                        repo,
                        folder,
                        new,
                        tries: 0,
                        next,
                    };
                    self.clear(db, home, task, stale)?;
                }
                (Some(_), Some(folder)) => {
                    eprintln!(
                        "priory daemon: keeps worktree {folder} of task {task}: a run used it after a stopped daemon began making it"
                    );
                    db.execute("DELETE FROM starts WHERE task = ?1", [task])?;
                }
                _ => {
                    db.execute("DELETE FROM starts WHERE task = ?1", [task])?;
                }
            }
        }
        Ok(())
    }

    /// Clears the worktree of `stale` and drops its row. A folder that stays, since git shows more
    /// than an unfinished add in it or it cannot move, blocks the task in the state file, so no run
    /// starts on a half-made worktree without its setup, also after a restart. While a process still
    /// works in it, or git fails, the row stays and a later pass tries again, until the task blocks
    /// with why. A task that ended has its folder cleared too, so a revive makes it again. When its
    /// folder stays, its row stays too, so a revive judges it again. A task that does not wait for
    /// its start, such as a held one, keeps its row, which `collect` judges once the task waits.
    fn clear(
        &mut self,
        db: &Connection,
        home: &Path,
        task: i64,
        mut stale: Stale,
    ) -> rusqlite::Result<()> {
        use priory_runtime::worktrees::Unmade;
        let done = |db: &Connection| db.execute("DELETE FROM starts WHERE task = ?1", [task]);
        let state: Option<String> = db
            .query_row("SELECT state FROM tasks WHERE id = ?1", [task], |row| {
                row.get(0)
            })
            .optional()?;
        let Some(state) = state else {
            return done(db).map(drop);
        };
        let ended = matches!(state.as_str(), "done" | "failed" | "dropped");
        // A held or blocked task keeps its row, so no start finds the folder unjudged: a later
        // pass judges it once the task waits.
        if !ended && !matches!(state.as_str(), "queued" | "ready") {
            return Ok(());
        }
        let (repo, folder) = (stale.repo.as_str(), stale.folder.as_str());
        let path = home.join("worktrees").join(repo).join(folder);
        let reason = match priory_runtime::worktrees::clear_unmade(home, repo, folder, stale.new) {
            Ok(Unmade::Cleared) => {
                eprintln!(
                    "priory daemon: moved worktree {folder} of task {task}, which a stopped daemon was making, to the trash"
                );
                return done(db).map(drop);
            }
            Ok(Unmade::Gone) => return done(db).map(drop),
            // A revive brings the task to the queue, where `collect` judges its row again.
            Ok(Unmade::Kept(reason) | Unmade::Busy(reason)) | Err(reason) if ended => {
                eprintln!(
                    "priory daemon: keeps worktree {folder} of task {task}, which ended, until a revive judges it again: {reason}"
                );
                return Ok(());
            }
            Ok(Unmade::Kept(reason)) => {
                eprintln!(
                    "priory daemon: keeps worktree {folder} of task {task}, which a stopped daemon was making: {reason}"
                );
                return blocked(db, task, &half_made(&path, task, &reason));
            }
            Ok(Unmade::Busy(reason)) | Err(reason) => reason,
        };
        stale.tries += 1;
        if stale.tries >= TRIES {
            return blocked(db, task, &half_made(&path, task, &reason));
        }
        // Git that a stopped daemon started may still write the worktree.
        set_reason(
            db,
            task,
            &format!("makes its worktree again once the last daemon's git ends: {reason}"),
        )?;
        stale.next = priory_runtime::clock::instant() + RETRY;
        self.stale.insert(task, stale);
        Ok(())
    }
}

/// Blocks `task` with `reason` and drops its row in one transaction.
fn blocked(db: &Connection, task: i64, reason: &str) -> rusqlite::Result<()> {
    let tx = db.unchecked_transaction()?;
    tx.execute(
        "UPDATE tasks SET state = 'blocked', reason = ?2 WHERE id = ?1",
        rusqlite::params![task, reason],
    )?;
    tx.execute("DELETE FROM starts WHERE task = ?1", [task])?;
    tx.commit()
}

/// Why task `task` blocks on the folder `path` a stopped daemon was making, which stays for
/// `reason`: a run on it would start with no setup.
fn half_made(path: &Path, task: i64, reason: &str) -> String {
    format!(
        "the worktree {} that a stopped daemon was making stays, since {reason}. Its setup never ran: \
         keep what you need from it, delete it, then run `priory resume {task}` to make it again",
        path.display()
    )
}

const PANICKED: &str = "the thread that made it panicked";

/// The bytes of the packed objects of `clone`, 0 when it has none.
fn packed(clone: &Path) -> u64 {
    let packs = std::fs::read_dir(clone.join(".git/objects/pack"))
        .into_iter()
        .flatten();
    packs
        .flatten()
        .filter(|pack| {
            pack.path()
                .extension()
                .is_some_and(|extension| extension == "pack")
        })
        .filter_map(|pack| pack.metadata().ok())
        .map(|metadata| metadata.len())
        .sum()
}

/// Records a worktree a start found or made: a recovery, the commit a new branch starts from, and
/// the recipe it owes.
pub(super) fn found(
    tx: &rusqlite::Transaction,
    trace: &crate::trace::Trace,
    task: i64,
    (repo, stacked): (&str, bool),
    worktree: &Path,
    added: &runtime::Added,
) -> Result<(), Error> {
    let factory = trace.factory;
    if let runtime::Added::Kept(Some(recovery)) = added {
        crate::trace::worktree_recovered(tx, trace, task, worktree, recovery)?;
    }
    let start = added.base();
    state::set_base(tx, task, start, factory.trust_worktrees())?;
    if stacked && start.is_some() {
        tx.execute(
            "UPDATE tasks SET parent_head = ?2 WHERE id = ?1",
            rusqlite::params![task, start],
        )?;
    }
    crate::recipe::owe_after(tx, factory, task, repo, worktree, added)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A thread that makes nothing until `done` drops.
    fn making(done: std::sync::mpsc::Receiver<()>) -> std::thread::JoinHandle<Made> {
        priory_runtime::clock::spawn(move || {
            let _ = done.recv();
            (Err("held".to_owned()), None)
        })
    }

    #[test]
    fn a_worktree_being_made_counts_on_the_disk_at_its_repositorys_last_size() {
        let home = std::env::temp_dir().join(format!("priory-making-{}", std::process::id()));
        let (hold, done) = std::sync::mpsc::channel();
        let mut threads = Making::default();
        threads.jobs.insert(
            1,
            Job::Worktree {
                repo: "o/n".to_owned(),
                stacked: false,
                measures: true,
                made: making(done),
            },
        );
        assert_eq!(threads.under_way(&home), 0, "no clone, no size yet");
        assert_eq!(threads.waits(&home, "o/n"), Some(cloning("o/n")));
        assert_eq!(threads.waits(&home, "o/other"), None);

        threads.sizes.insert("o/n".to_owned(), 5_000);
        let pack = home.join("repos/o/n/.git/objects/pack");
        std::fs::create_dir_all(&pack).unwrap();
        std::fs::write(pack.join("p.pack"), [0; 300]).unwrap();

        assert_eq!(threads.under_way(&home), 5_000);
        threads.sizes.clear();
        assert_eq!(threads.under_way(&home), 600, "twice the packed objects");
        assert_eq!(threads.waits(&home, "o/n"), None, "the clone is made");
        drop(hold);
        let _ = std::fs::remove_dir_all(&home);
    }
}
