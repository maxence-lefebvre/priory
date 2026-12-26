//! The commits a task's diff shows, as GitHub names them, fetched into a mirror that only Priory
//! writes: `<home>/diffs/<owner>/<name>.git`, which no jailed run can reach. One fetch per
//! repository runs at a time, on its own thread, and a read waits for it at most its own wait. The
//! last fetch of each task is kept in `<mirror>/priory/<task>.json`, so a read while GitHub cannot
//! be reached shows it with its age.

use priory_runtime::runtime;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// How long a fetch stands before a read fetches again.
const FRESH_FOR: Duration = Duration::from_secs(30);
/// How long a fetch may take, once the mirror holds the repository's history.
const FETCH_TIME: Duration = Duration::from_secs(30);
/// How long a first fetch may take: 1.3 GB at 10 Mbit/s takes about 17 minutes, plus GitHub's
/// time to pack it.
const FIRST_FETCH_TIME: Duration = Duration::from_secs(30 * 60);
/// After fetches that ran past their limit, the longest wait before the next and its longest limit.
const MOST_WAIT: Duration = Duration::from_secs(10 * 60);
const MOST_LIMIT: Duration = Duration::from_secs(2 * 60 * 60);
/// Where the mirror keeps each task's commits.
const PINS: &str = "refs/priory/tasks/";

/// What GitHub names a task's diff by.
#[derive(Debug, Clone, PartialEq)]
pub enum Names {
    /// Pull request `number`, which goes into branch `onto`.
    Pull { number: u64, onto: String },
    /// The task's own branch, with no pull request, against the default branch.
    Branch { branch: String },
}

/// A task's diff to fetch from GitHub.
#[derive(Debug, Clone)]
pub struct Wanted {
    pub mirror: PathBuf,
    pub url: String,
    pub task: i64,
    pub names: Names,
    /// The repository's tasks whose commits the mirror keeps.
    pub keep: BTreeSet<i64>,
}

/// The commits the last fetch that succeeded pinned.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Pinned {
    /// When, in Unix seconds.
    pub at: i64,
    pub onto: String,
    /// The tip of `onto`.
    pub tip: String,
    pub head: String,
    /// `pull_request` or `branch`.
    pub source: String,
}

/// Why the last fetch pinned nothing: `none` when GitHub has nothing to show, else `failed`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Problem {
    pub state: String,
    pub reason: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Record {
    pub pinned: Option<Pinned>,
    pub problem: Option<Problem>,
}

/// When a task's last fetch started, and the head the intake named then.
struct Tried {
    at: Instant,
    hint: Option<String>,
}

/// A repository whose last fetch ran past its limit: when the next may start, after what wait, and
/// how long it may take.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Slow {
    again: Instant,
    wait: Duration,
    limit: Duration,
}

/// A fetch that runs: since when, and whether it is the repository's first.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Running {
    pub since: jiff::Timestamp,
    pub first: bool,
}

struct Fetches {
    running: BTreeMap<PathBuf, Running>,
    tried: BTreeMap<(PathBuf, i64), Tried>,
    slow: BTreeMap<PathBuf, Slow>,
}

static FETCHES: (Mutex<Fetches>, Condvar) = (
    Mutex::new(Fetches {
        running: BTreeMap::new(),
        tried: BTreeMap::new(),
        slow: BTreeMap::new(),
    }),
    Condvar::new(),
);

/// How long a fetch of `mirror` may take. A first one takes the repository's history: no fetch
/// succeeded while the mirror holds no task's commits.
fn limit(mirror: &Path, slow: Option<&Slow>) -> (Duration, bool) {
    let first = !runtime::holds_refs(mirror, PINS);
    let base = if first { FIRST_FETCH_TIME } else { FETCH_TIME };
    (slow.map_or(base, |slow| slow.limit.max(base)), first)
}

/// After a fetch that ran past `limit`: the next waits twice as long as the last wait, from 30 s,
/// and may take twice as long.
fn slowed(slow: Option<&Slow>, limit: Duration, now: Instant) -> Slow {
    let wait = slow.map_or(FRESH_FOR, |slow| (slow.wait * 2).min(MOST_WAIT));
    Slow {
        again: now + wait,
        wait,
        limit: (limit * 2).min(MOST_LIMIT),
    }
}

/// Whether a read fetches again: never fetched, fetched over `FRESH_FOR` ago, or the intake names
/// a new head, as after a push.
fn due(tried: Option<&Tried>, hint: Option<&str>, pinned: Option<&str>, now: Instant) -> bool {
    let Some(tried) = tried else {
        return true;
    };
    if now.saturating_duration_since(tried.at) >= FRESH_FOR {
        return true;
    }
    hint.is_some_and(|hint| Some(hint) != pinned && Some(hint) != tried.hint.as_deref())
}

/// What ran past its limit, and how long that limit was.
type Outcome = (Record, Option<Duration>);

/// `wanted`'s record, after the fetch it is due, waiting for that fetch at most `wait`, and the
/// fetch of its repository that still runs. `hint` is the head the intake last read from GitHub.
pub fn current(wanted: &Wanted, hint: Option<&str>, wait: Duration) -> (Record, Option<Running>) {
    awaited(wanted, hint, wait, fetch)
}

fn awaited(
    wanted: &Wanted,
    hint: Option<&str>,
    wait: Duration,
    run: fn(&Wanted, Duration) -> Outcome,
) -> (Record, Option<Running>) {
    let deadline = Instant::now() + wait;
    let (lock, done) = &FETCHES;
    let key = (wanted.mirror.clone(), wanted.task);
    let mut fetches = lock.lock().unwrap_or_else(PoisonError::into_inner);
    loop {
        let running = fetches.running.contains_key(&wanted.mirror);
        let pinned = read(wanted).pinned.map(|pinned| pinned.head);
        let now = Instant::now();
        let slow = fetches.slow.get(&wanted.mirror).copied();
        let waits = slow.is_some_and(|slow| slow.again > now);
        if !running && !waits && due(fetches.tried.get(&key), hint, pinned.as_deref(), now) {
            let tried = Tried {
                at: now,
                hint: hint.map(str::to_owned),
            };
            fetches.tried.insert(key.clone(), tried);
            let (limit, first) = limit(&wanted.mirror, slow.as_ref());
            let since = jiff::Timestamp::now();
            let started = Running { since, first };
            fetches.running.insert(wanted.mirror.clone(), started);
            let wanted = wanted.clone();
            std::thread::spawn(move || {
                let (mut record, timed_out) = run(&wanted, limit);
                let mut fetches = lock.lock().unwrap_or_else(PoisonError::into_inner);
                match timed_out {
                    Some(limit) => {
                        let last = fetches.slow.get(&wanted.mirror);
                        let next = slowed(last, limit, Instant::now());
                        if let Some(problem) = &mut record.problem {
                            let at = jiff::Timestamp::now() + next.wait;
                            problem.reason += &format!(": the next try starts at {at:.0}");
                        }
                        fetches.slow.insert(wanted.mirror.clone(), next);
                    }
                    None => drop(fetches.slow.remove(&wanted.mirror)),
                }
                write(&wanted, &record);
                fetches.running.remove(&wanted.mirror);
                done.notify_all();
            });
        } else if !running {
            break;
        }
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        fetches = done
            .wait_timeout(fetches, left)
            .unwrap_or_else(PoisonError::into_inner)
            .0;
    }
    let running = fetches.running.get(&wanted.mirror).copied();
    drop(fetches);
    (read(wanted), running)
}

fn record_path(wanted: &Wanted, task: i64) -> PathBuf {
    wanted.mirror.join("priory").join(format!("{task}.json"))
}

pub(super) fn read(wanted: &Wanted) -> Record {
    let text = fs::read(record_path(wanted, wanted.task)).unwrap_or_default();
    serde_json::from_slice(&text).unwrap_or_default()
}

fn write(wanted: &Wanted, record: &Record) {
    let path = record_path(wanted, wanted.task);
    let staged = path.with_extension("json.new");
    let written = fs::create_dir_all(wanted.mirror.join("priory"))
        .and_then(|()| fs::write(&staged, serde_json::to_vec(record).unwrap_or_default()))
        .and_then(|()| fs::rename(&staged, &path));
    if let Err(error) = written {
        eprintln!("priory: {}: {error}", path.display());
    }
}

/// Fetches `wanted`'s commits from GitHub within `limit`, under a lock on the repository, which
/// another Priory process on the same home takes too. A failure keeps the commits fetched before
/// it, and a fetch that ran past `limit` says so.
fn fetch(wanted: &Wanted, limit: Duration) -> Outcome {
    let _locked = lock_file(&wanted.mirror);
    // A fetch cut short leaves its pack, which the next would never finish.
    runtime::drop_partial_packs(&wanted.mirror);
    let deadline = Instant::now() + limit;
    let pinned = pin(wanted, deadline, limit);
    let timed_out = matches!(&pinned, Err(problem) if problem.reason.contains("ran past"));
    if let Err(why) = tidy(wanted, deadline) {
        eprintln!("priory: tidying {}: {why}", wanted.mirror.display());
    }
    (recorded(wanted, pinned), timed_out.then_some(limit))
}

fn recorded(wanted: &Wanted, pinned: Result<Pinned, Problem>) -> Record {
    match pinned {
        Ok(pinned) => Record {
            pinned: Some(pinned),
            problem: None,
        },
        Err(problem) if problem.state == "none" => Record {
            pinned: None,
            problem: Some(problem),
        },
        Err(problem) => Record {
            pinned: read(wanted).pinned,
            problem: Some(problem),
        },
    }
}

fn lock_file(mirror: &Path) -> Option<fs::File> {
    let path = mirror.with_extension("lock");
    fs::create_dir_all(path.parent()?).ok()?;
    let file = fs::File::create(&path).ok()?;
    file.lock().ok()?;
    Some(file)
}

fn failed(reason: String) -> Problem {
    Problem {
        state: "failed".to_owned(),
        reason,
    }
}

/// GitHub's tip of the base and head of `wanted`, pinned in the mirror.
fn pin(wanted: &Wanted, deadline: Instant, limit: Duration) -> Result<Pinned, Problem> {
    let unreached = |detail: String| {
        eprintln!("priory: a diff's fetch from GitHub failed: {detail}");
        match runtime::timed_out(&detail) {
            true => failed(format!(
                "fetching the diff from GitHub ran past {} s",
                limit.as_secs()
            )),
            false => failed("Priory could not fetch the diff from GitHub".to_owned()),
        }
    };
    let (refs, source) = match &wanted.names {
        Names::Pull { number, onto } => (
            [
                format!("refs/heads/{onto}"),
                format!("refs/pull/{number}/head"),
            ],
            "pull_request",
        ),
        Names::Branch { branch } => (
            ["HEAD".to_owned(), format!("refs/heads/{branch}")],
            "branch",
        ),
    };
    let named: Vec<&str> = refs.iter().map(String::as_str).collect();
    let (tips, default) =
        runtime::remote_tips(&wanted.mirror, &wanted.url, &named, deadline).map_err(unreached)?;
    let (tip, head) = (tips[0].clone(), tips[1].clone());
    let (onto, tip, head) = match (&wanted.names, tip, head) {
        (Names::Pull { onto, .. }, Some(tip), Some(head)) => (onto.clone(), tip, head),
        (Names::Pull { onto, .. }, None, _) => {
            return Err(failed(format!("GitHub has no branch {onto}")));
        }
        (Names::Pull { number, .. }, _, None) => {
            return Err(failed(format!("GitHub has no pull request #{number}")));
        }
        (Names::Branch { branch }, _, None) => {
            return Err(Problem {
                state: "none".to_owned(),
                reason: format!("branch {branch} is not on GitHub yet"),
            });
        }
        (Names::Branch { .. }, None, _) => {
            return Err(failed("GitHub names no default branch".to_owned()));
        }
        (Names::Branch { .. }, Some(tip), Some(head)) => {
            (default.unwrap_or_else(|| "HEAD".to_owned()), tip, head)
        }
    };
    let task = wanted.task;
    let (base_ref, head_ref) = (format!("{PINS}{task}/base"), format!("{PINS}{task}/head"));
    let pins = [(tip.as_str(), base_ref.as_str()), (&head, &head_ref)];
    runtime::pin_commits(&wanted.mirror, &wanted.url, &pins, deadline).map_err(unreached)?;
    Ok(Pinned {
        at: jiff::Timestamp::now().as_second(),
        onto,
        tip,
        head,
        source: source.to_owned(),
    })
}

/// Drops the commits and records of the repository's tasks the mirror no longer keeps.
fn tidy(wanted: &Wanted, deadline: Instant) -> Result<(), String> {
    let kept = |task: i64| task == wanted.task || wanted.keep.contains(&task);
    let task_of = |name: &str| -> Option<i64> { name.split('/').next()?.parse().ok() };
    if let Ok(records) = fs::read_dir(wanted.mirror.join("priory")) {
        for record in records.flatten() {
            let name = record.file_name();
            let task = name.to_str().and_then(|name| name.strip_suffix(".json"));
            if task
                .and_then(|task| task.parse().ok())
                .is_some_and(|task| !kept(task))
            {
                let _ = fs::remove_file(record.path());
            }
        }
    }
    let keep = |name: &str| {
        let task = name.strip_prefix(PINS).and_then(task_of);
        task.is_some_and(kept)
    };
    runtime::tidy_mirror(&wanted.mirror, PINS, keep, deadline)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn a_read_fetches_again_after_30_s_or_once_for_each_new_head_the_intake_names() {
        let now = Instant::now();
        let tried = |ago: u64, hint: Option<&str>| Tried {
            at: now - Duration::from_secs(ago),
            hint: hint.map(str::to_owned),
        };

        assert!(due(None, None, None, now));
        assert!(!due(Some(&tried(29, None)), None, Some("a"), now));
        assert!(due(Some(&tried(30, None)), None, Some("a"), now));
        // A push the intake read: fetched once, and not again for the same head.
        assert!(due(Some(&tried(1, None)), Some("b"), Some("a"), now));
        assert!(!due(Some(&tried(1, Some("b"))), Some("b"), Some("a"), now));
        assert!(!due(Some(&tried(1, None)), Some("a"), Some("a"), now));
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("priory-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    fn git(dir: &Path, args: &[&str]) {
        let status = std::process::Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .status()
            .unwrap();
        assert!(status.success(), "git {args:?}");
    }

    #[test]
    fn a_fetch_is_a_first_one_until_one_pinned_a_tasks_commits() {
        let dir = scratch("first");
        let mirror = dir.join("repo.git");
        fs::create_dir_all(&mirror).unwrap();
        // `git init` wrote HEAD, as before the first fetch.
        git(&mirror, &["init", "--quiet", "--bare"]);
        let first = limit(&mirror, None);
        let tree = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";
        git(&mirror, &["hash-object", "-w", "-t", "tree", "/dev/null"]);
        let commit = std::process::Command::new("git")
            .arg("-C")
            .arg(&mirror)
            .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
            .args(["commit-tree", tree, "-m", "pinned"])
            .output()
            .unwrap();
        let commit = String::from_utf8(commit.stdout).unwrap();
        git(
            &mirror,
            &["update-ref", "refs/priory/tasks/1/head", commit.trim()],
        );

        assert_eq!(first, (FIRST_FETCH_TIME, true));
        assert_eq!(limit(&mirror, None), (FETCH_TIME, false));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn each_fetch_past_its_limit_waits_and_may_take_twice_as_long_up_to_a_cap() {
        let now = Instant::now();
        let mut slow = slowed(None, FETCH_TIME, now);
        assert_eq!((slow.wait, slow.limit), (FRESH_FOR, 2 * FETCH_TIME));
        assert_eq!(slow.again, now + FRESH_FOR);
        let mut waits = vec![slow.wait.as_secs()];
        for _ in 0..12 {
            slow = slowed(Some(&slow), slow.limit, now);
            waits.push(slow.wait.as_secs());
        }

        assert_eq!(waits[..6], [30, 60, 120, 240, 480, 600]);
        assert_eq!((slow.wait, slow.limit), (MOST_WAIT, MOST_LIMIT));
    }

    static RUNS: AtomicUsize = AtomicUsize::new(0);
    static AT_ONCE: AtomicUsize = AtomicUsize::new(0);
    static MOST: AtomicUsize = AtomicUsize::new(0);

    fn slow(_: &Wanted, _: Duration) -> Outcome {
        let running = AT_ONCE.fetch_add(1, Ordering::SeqCst) + 1;
        MOST.fetch_max(running, Ordering::SeqCst);
        RUNS.fetch_add(1, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(200));
        AT_ONCE.fetch_sub(1, Ordering::SeqCst);
        (Record::default(), None)
    }

    fn wanted(dir: &Path, task: i64) -> Wanted {
        Wanted {
            mirror: dir.join("owner/repo.git"),
            url: String::new(),
            task,
            names: Names::Branch {
                branch: format!("priory/{task}"),
            },
            keep: BTreeSet::new(),
        }
    }

    #[test]
    fn one_fetch_runs_per_repository_and_each_task_waits_for_it() {
        let dir = scratch("fetched");

        let reads: Vec<_> = (1..=4)
            .map(|task| {
                let wanted = wanted(&dir, task % 2);
                std::thread::spawn(move || awaited(&wanted, None, Duration::from_secs(5), slow))
            })
            .collect();
        for read in reads {
            read.join().unwrap();
        }

        // Tasks 0 and 1 of one repository: one fetch each, never two at once.
        assert_eq!(RUNS.load(Ordering::SeqCst), 2);
        assert_eq!(MOST.load(Ordering::SeqCst), 1);
        let _ = fs::remove_dir_all(&dir);
    }

    fn stalled(_: &Wanted, _: Duration) -> Outcome {
        std::thread::sleep(Duration::from_millis(300));
        (Record::default(), None)
    }

    #[test]
    fn a_read_that_stops_waiting_names_the_first_fetch_that_runs_and_since_when() {
        let dir = scratch("running");
        let before = jiff::Timestamp::now();

        let (record, running) = awaited(&wanted(&dir, 1), None, Duration::from_millis(20), stalled);

        assert_eq!(record, Record::default());
        let running = running.expect("the fetch still runs");
        assert!(running.first);
        assert!(running.since >= before, "{running:?}");
        std::thread::sleep(Duration::from_millis(400));
        let _ = fs::remove_dir_all(&dir);
    }
}
