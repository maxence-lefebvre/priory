//! Judging whether an ended task's worktree can go, off the daemon's thread.

use super::{OVERDUE, Record, fetch};
use crate::recipe::{self, Teardown};
use priory_factory::factory::Factory;
use priory_runtime::runtime::timed_out;
use priory_runtime::worktrees::{self, Found, Verdict};
use rusqlite::{Connection, OptionalExtension};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Instant;

/// A task folder under `PRIORY_HOME/worktrees` and why it stays, or `None` when it can go.
/// `retire` keeps the branch when the folder goes. `judged` is the reason the checks gave, which the
/// sweep records for the desk.
pub(super) struct Entry {
    pub(super) found: Found,
    pub(super) stays: Option<String>,
    pub(super) retire: bool,
    pub(super) judged: Option<String>,
    /// The task's state and the worktree's HEAD when the sweep judged it.
    pub(super) state: String,
    pub(super) tip: Option<String>,
    /// The walk of its files allows the removal.
    pub(super) walked: bool,
}

/// How `assess` learns why an ended task's worktree stays.
pub(super) enum Judge<'a> {
    /// It reads what the sweep's thread found.
    Answers(&'a Answers),
    /// It reads what the last sweep recorded, as the desk does.
    Recorded(&'a Record),
}

/// The worktree of an ended task, for the sweep's thread.
pub(super) struct Job {
    found: Found,
    /// The head commit of the task's merged pull request.
    merged: Option<String>,
    /// The head commits of the repository's merged pull requests, for a worktree on another branch.
    heads: Arc<HashSet<String>>,
    done: bool,
    /// No teardown is left to run, so the walk of its files is the last one before the removal.
    torn: bool,
    /// Its teardown did not run yet, so a worktree that certainly stays is not torn down.
    fresh: bool,
}

/// What the thread found of one worktree. `walked` is `None` when nothing called for the walk.
pub(super) struct Answer {
    verdict: Verdict,
    walked: Option<Result<(), String>>,
}

type Answers = BTreeMap<PathBuf, Answer>;

/// What the sweep's thread found: the repositories it did not fetch, and each worktree it judged.
pub(super) struct Judged {
    pub(super) unfetched: Vec<String>,
    pub(super) answers: Answers,
    /// The worktree that went whose branch's delete ran past its limit again.
    pub(super) cut: Option<Found>,
    /// The merged pull requests whose lines it counted after the fetch.
    pub(super) lines: Vec<crate::merge_lines::Counted>,
}

/// The task a worktree folder is named after.
pub(super) fn task_of(found: &Found) -> Option<i64> {
    worktrees::task_of(&found.name)
}

/// The patch scans one sweep runs, each a few seconds.
const SCANS: usize = 2;

/// When each clone was last fetched and each worktree last checked, so a sweep takes the oldest
/// first and none starves.
pub(super) static TRIED: Mutex<BTreeMap<PathBuf, Instant>> = Mutex::new(BTreeMap::new());

pub(super) fn tried() -> std::sync::MutexGuard<'static, BTreeMap<PathBuf, Instant>> {
    TRIED
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Why the folder stays whatever git says of it, or the ended state of its task.
pub(super) fn ended(db: &Connection, found: &Found) -> rusqlite::Result<Result<String, String>> {
    let task = match task_of(found) {
        Some(id) => db
            .query_row(
                "SELECT state, worktree FROM tasks WHERE id = ?1",
                [id],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?)),
            )
            .optional()?,
        None => None,
    };
    Ok(match task {
        None => Err(format!("no task {}", found.name)),
        Some((_, tree)) if tree.as_deref() != found.path.to_str() => Err(format!(
            "not recorded as the worktree of task {}",
            found.name
        )),
        Some((state, _))
            if matches!(
                state.as_str(),
                "queued" | "held" | "ready" | "running" | "asleep" | "blocked"
            ) =>
        {
            Err(format!("kept while task {} is {state}", found.name))
        }
        Some((state, _)) => Ok(state),
    })
}

pub(super) fn assess(db: &Connection, home: &Path, judge: Judge) -> rusqlite::Result<Vec<Entry>> {
    let mut entries = Vec::new();
    for found in worktrees::found(home) {
        let mut entry = Entry {
            found,
            stays: None,
            retire: false,
            judged: None,
            state: String::new(),
            tip: None,
            walked: false,
        };
        match ended(db, &entry.found)? {
            Err(stays) => entry.stays = Some(stays),
            Ok(state) => {
                entry.state = state;
                entry.judged = match judge {
                    Judge::Answers(answers) => match answers.get(&entry.found.path) {
                        None => Some("its checks wait for the next sweep".to_owned()),
                        Some(answer) => judged(answer, &mut entry)
                            .map(|reason| crate::leftovers::owned(db, reason))
                            .transpose()?,
                    },
                    Judge::Recorded(record) => record
                        .get(&entry.found.path.display().to_string())
                        .and_then(|kept| kept.reason.clone()),
                };
                entry.stays = match (&entry.judged, task_of(&entry.found)) {
                    (Some(reason), _) => Some(reason.clone()),
                    (None, Some(task)) => match recipe::teardown_of(db, task)? {
                        Some(Teardown::Runs) => Some("teardown runs".to_owned()),
                        Some(Teardown::Failed(reason)) => Some(reason),
                        Some(Teardown::Done) | None => None,
                    },
                    (None, None) => None,
                };
            }
        }
        entries.push(entry);
    }
    Ok(entries)
}

/// Why the thread's `answer` keeps the worktree of `entry`, which takes what else it says.
pub(super) fn judged(answer: &Answer, entry: &mut Entry) -> Option<String> {
    let tip = match &answer.verdict {
        Verdict::Keep(reason) => return Some(reason.clone()),
        Verdict::Remove { tip } => tip,
        // A task revived and dropped since the check keeps its worktree.
        Verdict::Retire { .. } if entry.state != "done" => {
            return Some("its checks wait for the next sweep".to_owned());
        }
        Verdict::Retire { tip } | Verdict::Detach { tip } => {
            entry.retire = true;
            tip
        }
    };
    entry.tip = Some(tip.clone());
    match &answer.walked {
        Some(Err(reason)) => return Some(reason.clone()),
        Some(Ok(())) => entry.walked = true,
        None => {}
    }
    None
}

/// The worktrees the sweep's thread judges. A squash merge leaves the head of the task's merged pull
/// request out of the default branch, so the inbox names it.
pub(super) fn jobs(
    db: &Connection,
    factory: &Factory,
    all: Vec<Found>,
) -> rusqlite::Result<Vec<Job>> {
    let mut jobs = Vec::new();
    let mut heads: HashMap<String, Arc<HashSet<String>>> = HashMap::new();
    for found in all {
        let (Ok(state), Some(task)) = (ended(db, &found)?, task_of(&found)) else {
            continue;
        };
        let merged = db
            .query_row(
                "SELECT json_extract(data, '$.head_sha') FROM inbox
                 WHERE type = 'github.pull_request.closed' AND json_extract(data, '$.merged') = 1
                 AND json_extract(data, '$.repo') = ?1 AND json_extract(data, '$.head_branch') = 'priory/' || ?2
                 ORDER BY seq DESC LIMIT 1",
                [&found.repo, &found.name],
                |row| row.get(0),
            )
            .optional()?
            .flatten();
        let heads = match heads.get(&found.repo) {
            Some(heads) => heads.clone(),
            None => {
                let merged = merged_heads(db, &found.repo)?;
                heads.entry(found.repo.clone()).or_insert(merged).clone()
            }
        };
        jobs.push(Job {
            merged,
            heads,
            done: state == "done",
            torn: recipe::torn(db, factory, task, &found.repo)?,
            fresh: recipe::teardown_of(db, task)?.is_none(),
            found,
        });
    }
    Ok(jobs)
}

/// The head commits of the merged pull requests of `repo` the inbox saw.
fn merged_heads(db: &Connection, repo: &str) -> rusqlite::Result<Arc<HashSet<String>>> {
    let mut heads = db.prepare(
        "SELECT DISTINCT json_extract(data, '$.head_sha') FROM inbox
         WHERE type = 'github.pull_request.closed' AND json_extract(data, '$.merged') = 1
         AND json_extract(data, '$.repo') = ?1 AND json_extract(data, '$.head_sha') IS NOT NULL",
    )?;
    let heads = heads.query_map([repo], |row| row.get(0))?;
    Ok(Arc::new(heads.collect::<rusqlite::Result<_>>()?))
}

/// Fetches the clone of each of `repos`, then judges the worktree of each job, the one checked
/// longest ago first, and walks the files of one that may go. It takes as long as the disk and the
/// network do, so call it off the tick.
pub(super) fn judge(home: &Path, repos: &[String], mut jobs: Vec<Job>) -> Judged {
    let unfetched = fetch(home, repos, priory_runtime::clock::wall());
    {
        let tried = tried();
        jobs.sort_by_key(|job| tried.get(&job.found.path).copied());
    }
    let mut answers = Answers::new();
    let mut scans = SCANS;
    for job in jobs {
        let verdict = worktrees::verdict(
            home,
            &job.found,
            job.merged.as_deref(),
            &job.heads,
            job.done,
            &mut scans,
        );
        // A check that timed out says the disk hangs, so the sweep asks git nothing more.
        let mut hung = matches!(&verdict, Verdict::Keep(why) if timed_out(why));
        if verdict != Verdict::Keep(worktrees::SCAN_WAITS.to_owned()) {
            tried().insert(job.found.path.clone(), priory_runtime::clock::instant());
        }
        let goes = (job.torn || job.fresh)
            && !matches!(verdict, Verdict::Keep(_))
            && !unfetched.contains(&job.found.repo);
        // shortcut: one walk at a time, so a huge worktree delays the others; walk several at once when it shows.
        let walked = goes.then(|| match job.torn {
            true => worktrees::removable(home, &job.found, true),
            // The teardown may remove what the walk could not learn, such as a mount or a container's folder.
            false => match worktrees::held(&job.found) {
                Ok(held) => held.map_or(Ok(()), Err),
                Err(why) => {
                    hung |= timed_out(&why);
                    Ok(())
                }
            },
        });
        hung |= matches!(&walked, Some(Err(why)) if timed_out(why));
        // The walk that allows the removal comes after the teardown.
        let walked = walked.filter(|walked| job.torn || walked.is_err());
        answers.insert(job.found.path, Answer { verdict, walked });
        if hung {
            break;
        }
    }
    Judged {
        unfetched,
        answers,
        cut: None,
        lines: Vec::new(),
    }
}

/// A thread the loop waits for, tick by tick.
pub(super) struct Off<T> {
    pub(super) thread: JoinHandle<T>,
    started: Instant,
    late: bool,
    what: String,
}

impl<T: Send + 'static> Off<T> {
    pub(super) fn new(what: String, work: impl FnOnce() -> T + Send + 'static) -> Off<T> {
        Off {
            thread: priory_runtime::clock::spawn(work),
            started: priory_runtime::clock::stopwatch(),
            late: false,
            what,
        }
    }

    /// Whether it just ran past `OVERDUE`, which is logged.
    pub(super) fn turns_late(&mut self) -> bool {
        let turns = !self.late && self.started.elapsed() >= OVERDUE;
        if turns {
            self.late = true;
            eprintln!("priory daemon: {} takes over 10 minutes", self.what);
        }
        turns
    }

    /// Its answer, `None` when it panicked.
    pub(super) fn join(self) -> Option<T> {
        let answer = self.thread.join().ok();
        if answer.is_none() {
            eprintln!("priory daemon: {} panicked", self.what);
        }
        answer
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recipe;
    use crate::sweep::tests::{Home, git, ignoring_target, rows, until};
    use priory_runtime::runtime::{self, timed_out};
    use priory_runtime::worktrees;
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::time::Duration;

    fn unpushed(home: &Home, task: i64) -> PathBuf {
        let tree = home.task(task, "done");
        std::fs::write(tree.join("a.txt"), format!("{task}\n")).unwrap();
        git(&tree, &["commit", "-q", "-am", "b"]);
        tree
    }

    fn reasons(home: &Home) -> Vec<String> {
        swept(home)
            .into_iter()
            .map(|entry| entry.stays.unwrap_or_default())
            .collect()
    }

    /// What one sweep's thread says of each worktree, the one it would have checked first first.
    fn swept(home: &Home) -> Vec<Entry> {
        let mut jobs = jobs(&home.db, &home.factory, worktrees::found(&home.dir)).unwrap();
        let order: Vec<PathBuf> = {
            let tried = tried();
            jobs.sort_by_key(|job| tried.get(&job.found.path).copied());
            jobs.iter().map(|job| job.found.path.clone()).collect()
        };
        let judged = judge(&home.dir, &[], jobs);
        let mut entries = assess(&home.db, &home.dir, Judge::Answers(&judged.answers)).unwrap();
        entries.sort_by_key(|entry| order.iter().position(|path| *path == entry.found.path));
        entries
    }

    #[test]
    fn a_task_revived_and_dropped_during_the_check_keeps_its_pushed_worktree() {
        let mut home = ignoring_target("revived");
        let tree = unpushed(&home, 1);
        git(&tree, &["update-ref", "refs/remotes/origin/x", "HEAD"]);
        assert!(home.start_sweep());
        home.db
            .execute("UPDATE tasks SET state = 'dropped'", [])
            .unwrap();
        while !home.sweep_tick() {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(tree.exists());
        home.db
            .execute("UPDATE tasks SET state = 'done'", [])
            .unwrap();
        home.sweep();
        assert!(!tree.exists());
    }

    #[test]
    fn a_worktree_whose_task_woke_after_the_walk_stays() {
        let mut home = ignoring_target("woke");
        let tree = home.task(1, "asleep");
        home.sweeping.retire(&home.db).unwrap();
        home.sweep_tick();
        let walk = &home.sweeping.retiring.as_ref().unwrap().walk;
        until(|| walk.thread.is_finished());
        home.db
            .execute("UPDATE tasks SET state = 'ready', reason = 'woke'", [])
            .unwrap();
        home.sweep_tick();
        assert!(tree.exists());
        let (reason, retired): (String, Option<String>) = home
            .db
            .query_row("SELECT reason, retired FROM tasks", [], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .unwrap();
        assert_eq!((reason.as_str(), retired), ("woke", None));

        // As one that an ended task's sweep judged.
        home.db
            .execute("UPDATE tasks SET state = 'done'", [])
            .unwrap();
        assert!(home.start_sweep());
        let judging = home.sweeping.judging.as_ref().unwrap();
        until(|| judging.thread.is_finished());
        home.sweep_tick();
        home.db
            .execute(
                "INSERT INTO runs (task, step, tmux, session) VALUES (1, 'code', 't', 's')",
                [],
            )
            .unwrap();
        while !home.sweep_tick() {}
        assert!(tree.exists());
    }

    fn tearing_down(name: &str) -> Home {
        let mut home = ignoring_target(name);
        std::fs::write(
            home.dir.join("factory.toml"),
            "name = \"demo\"\n[repos.\"o/r\"]\nteardown = { shell = \"true\" }\n",
        )
        .unwrap();
        home.factory = priory_factory::factory::load(&home.dir).0;
        home
    }

    /// A folder in `target` whose path is too long to read, as another user's is closed.
    #[cfg(target_os = "linux")]
    fn unreadable(tree: &Path) {
        let name = "n".repeat(200);
        let half = |at: PathBuf| (0..11).fold(at, |at, _| at.join(&name));
        std::fs::create_dir_all(half(tree.join("target/a"))).unwrap();
        std::fs::create_dir_all(half(tree.join("target/b"))).unwrap();
        std::fs::rename(tree.join("target/b"), half(tree.join("target/a")).join("b")).unwrap();
    }

    // macOS takes paths of 1024 bytes only.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_folder_the_walk_cannot_read_holds_no_first_teardown_back() {
        let mut home = tearing_down("unread-torn");
        let tree = home.task(1, "done");
        unreadable(&tree);
        git(&tree, &["init", "-q", "target/n"]);
        home.sweep();
        let held = format!(
            "{} holds a git repository: it has no remote",
            tree.join("target/n").display()
        );
        assert_eq!(rows(&home)["1"], held);

        std::fs::remove_dir_all(tree.join("target/n")).unwrap();
        home.sweep();
        assert_eq!(rows(&home)["1"], "teardown runs");

        home.db
            .execute("UPDATE recipes SET ended = 'now', status = 'exit 0'", [])
            .unwrap();
        home.sweep();
        assert!(
            rows(&home)["1"].starts_with("cannot read "),
            "{:?}",
            rows(&home)
        );
        assert!(tree.join("target/a").exists());
    }

    #[test]
    fn a_worktree_that_holds_a_repository_is_not_torn_down() {
        let mut home = tearing_down("untorn");
        let tree = home.task(1, "done");
        git(&tree, &["init", "-q", "target/n"]);
        home.sweep();
        let held = format!(
            "{} holds a git repository: it has no remote",
            tree.join("target/n").display()
        );
        assert_eq!(rows(&home)["1"], held);
        assert!(recipe::teardown_of(&home.db, 1).unwrap().is_none());

        std::fs::remove_dir_all(tree.join("target/n")).unwrap();
        home.sweep();
        assert_eq!(rows(&home)["1"], "teardown runs");
        assert!(tree.exists());
    }

    #[test]
    fn a_sweep_scans_two_worktrees_and_the_next_one_the_rest() {
        let home = ignoring_target("scans");
        for task in 1..=3 {
            unpushed(&home, task);
        }
        let waits = "its patch check waits for the next sweep";
        assert_eq!(
            reasons(&home),
            ["unpushed commits", "unpushed commits", waits]
        );
        assert_eq!(
            reasons(&home),
            ["unpushed commits"; 3],
            "all cached or scanned"
        );

        // A new remote ref asks for every scan again, and the one scanned longest ago goes first.
        git(
            &home.dir.join("repos/o/r"),
            &["update-ref", "refs/remotes/origin/x", "HEAD"],
        );
        let order = swept(&home);
        let last = order[2].found.name.clone();
        assert_eq!(order[2].stays.as_deref(), Some(waits));
        let order = swept(&home);
        assert_eq!(order[0].found.name, last, "not starved");
        assert_eq!(order[0].stays.as_deref(), Some("unpushed commits"));
    }

    #[test]
    fn a_check_that_hangs_keeps_its_worktree_and_the_next_sweep_takes_it_last() {
        let home = ignoring_target("hung-check");
        let first = home.task(1, "done");
        home.task(2, "done");
        // Git blocks on a fifo in place of the index.
        let index = home.dir.join("repos/o/r/.git/worktrees/1/index");
        std::fs::remove_file(&index).unwrap();
        runtime::run(Command::new("mkfifo").arg(&index)).unwrap();
        let started = priory_runtime::clock::stopwatch();

        let kept = reasons(&home);

        assert!(kept[0].starts_with("cannot check: "), "{kept:?}");
        assert!(timed_out(&kept[0]), "{kept:?}");
        assert_eq!(kept[1], "its checks wait for the next sweep");
        assert!(started.elapsed() < Duration::from_secs(45));
        assert!(first.exists());
        let next = swept(&home);
        assert_eq!(next[0].found.name, "2");
        assert_eq!(next[0].stays, None);
    }
}
