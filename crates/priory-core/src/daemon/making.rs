//! The worktrees and detached checkouts that starts make on threads of their own, so a clone, a
//! fetch or a checkout of a large repository never holds the daemon's pass
//! (docs/daemon/runs.md#making-the-worktree).

use super::*;

/// A task's worktree as a thread made it, or why it could not.
type Made = Result<(std::path::PathBuf, String, runtime::Added), String>;

/// How a task's reason reads while a thread makes its worktree.
pub(crate) const MAKES: &str = "makes its worktree";

/// How a task's reason reads while a thread makes its run's detached checkout.
pub(crate) const CHECKS_OUT: &str = "makes its detached checkout";

/// What a thread makes for a task's start.
enum Job {
    /// The task's worktree in `repo`, for a task that stacks on another task's branch or not.
    Worktree {
        repo: String,
        stacked: bool,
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

/// What threads make, by task, and what they made that a start has not taken yet.
#[derive(Default)]
pub(super) struct Making {
    jobs: HashMap<i64, Job>,
    failed: HashMap<i64, String>,
    checkouts: HashMap<i64, Checkout>,
}

impl Making {
    /// Makes `task`'s worktree with `make` on a thread. Its `starts` row counts the start, as a
    /// live run of `agent`, until a later pass picks the worktree up.
    pub(super) fn begin(
        &mut self,
        db: &Connection,
        task: i64,
        agent: &str,
        (repo, stacked): (&str, bool),
        make: impl FnOnce() -> Made + Send + 'static,
    ) -> rusqlite::Result<()> {
        let repo = repo.to_owned();
        let job = move || Job::Worktree {
            repo,
            stacked,
            made: std::thread::spawn(make),
        };
        self.start(db, task, agent, job, MAKES)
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
        let (head, session) = (head.to_owned(), session.to_owned());
        let job = move || Job::Checkout {
            head,
            session,
            made: std::thread::spawn(make),
        };
        self.start(db, task, agent, job, CHECKS_OUT)
    }

    fn start(
        &mut self,
        db: &Connection,
        task: i64,
        agent: &str,
        job: impl FnOnce() -> Job,
        reason: &str,
    ) -> rusqlite::Result<()> {
        if let std::collections::hash_map::Entry::Vacant(vacant) = self.jobs.entry(task) {
            db.execute(
                "INSERT OR REPLACE INTO starts (task, agent) VALUES (?1, ?2)",
                rusqlite::params![task, agent],
            )?;
            vacant.insert(job());
        }
        set_reason(db, task, reason)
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

    /// Records each worktree a thread finished, as a start that made it inline records it, keeps
    /// each checkout for the task's start, and drops its `starts` row, so the task's next admission
    /// finds them. A cancel or a give while a thread worked leaves the worktree as a start that
    /// waits leaves it.
    pub(super) fn collect(
        &mut self,
        db: &mut Connection,
        trace: &crate::trace::Trace,
    ) -> Result<(), Error> {
        let finished: Vec<i64> = self
            .jobs
            .iter()
            .filter(|(_, job)| job.is_finished())
            .map(|(task, _)| *task)
            .collect();
        for task in finished {
            match self.jobs.remove(&task).expect("listed as finished") {
                Job::Worktree {
                    repo,
                    stacked,
                    made,
                } => match made.join().unwrap_or_else(|_| Err(PANICKED.to_owned())) {
                    Ok((worktree, _, added)) => {
                        found(db, trace, task, (&repo, stacked), &worktree, &added)?;
                    }
                    Err(reason) => {
                        self.failed.insert(task, reason);
                    }
                },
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
            db.execute("DELETE FROM starts WHERE task = ?1", [task])?;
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
}

const PANICKED: &str = "the thread that made it panicked";

/// Records a worktree a start found or made: a recovery, the commit a new branch starts from, and
/// the recipe it owes.
pub(super) fn found(
    db: &mut Connection,
    trace: &crate::trace::Trace,
    task: i64,
    (repo, stacked): (&str, bool),
    worktree: &Path,
    added: &runtime::Added,
) -> Result<(), Error> {
    let factory = trace.factory;
    if let runtime::Added::Kept(Some(recovery)) = added {
        let tx = db.transaction()?;
        crate::trace::worktree_recovered(&tx, trace, task, worktree, recovery)?;
        tx.commit()?;
    }
    let start = added.base();
    state::set_base(db, task, start, factory.trust_worktrees())?;
    if stacked && start.is_some() {
        db.execute(
            "UPDATE tasks SET parent_head = ?2 WHERE id = ?1",
            rusqlite::params![task, start],
        )?;
    }
    crate::recipe::owe_after(db, factory, task, repo, worktree, added)?;
    Ok(())
}

/// Forgets the starts a stopped daemon was making: no thread makes them now, so their tasks start
/// again.
pub(super) fn forget_all(db: &Connection) -> rusqlite::Result<()> {
    db.execute("DELETE FROM starts", [])?;
    Ok(())
}
