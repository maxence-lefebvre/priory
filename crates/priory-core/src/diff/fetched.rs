//! The commits a task's diff shows, as GitHub names them, fetched into a mirror that only Priory
//! writes: `<home>/diffs/<owner>/<name>.git`, which no jailed run can reach. One fetch per
//! repository runs at a time, on its own thread, and a read waits for it at most its own wait. The
//! last fetch of each task is kept in `<mirror>/priory/<task>.json`, and of each pull request no
//! task holds in `<mirror>/priory/pull-<number>.json`, so a read while GitHub cannot be reached
//! shows it with its age.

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
/// How long after a rebuild of a mirror another waits for a person.
const REBUILD_EVERY: i64 = 24 * 60 * 60;
/// Where the mirror keeps the commits it shows: each task's under `tasks/<id>/`, and each pull
/// request's that no task holds under `pulls/<number>/`.
const PINS: &str = "refs/priory/";
const TASKS: &str = "refs/priory/tasks/";
const PULLS: &str = "refs/priory/pulls/";

/// Whose commits a fetch pins: a task's, or a pull request's that no task holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Pin {
    Task(i64),
    Pull(u64),
}

impl Pin {
    /// The refs under which the mirror keeps its commits.
    fn refs(self) -> String {
        match self {
            Pin::Task(id) => format!("{TASKS}{id}/"),
            Pin::Pull(number) => format!("{PULLS}{number}/"),
        }
    }

    /// Its record's file name under `<mirror>/priory/`.
    fn record(self) -> String {
        match self {
            Pin::Task(id) => format!("{id}.json"),
            Pin::Pull(number) => format!("{}{number}.json", super::pulls::RECORD),
        }
    }
}

/// What GitHub names a task's diff by.
#[derive(Debug, Clone, PartialEq)]
pub enum Names {
    /// Pull request `number`, which goes into branch `onto`, and whether it is merged. `base` is
    /// the base commit GitHub names for a merged one, pinned in place of the branch's tip: a merge
    /// commit puts the head in that tip, which would leave no diff.
    Pull {
        number: u64,
        onto: String,
        merged: bool,
        base: Option<String>,
    },
    /// The task's own branch, with no pull request, against the default branch.
    Branch { branch: String },
}

/// A task's diff to fetch from GitHub.
#[derive(Debug, Clone)]
pub struct Wanted {
    pub mirror: PathBuf,
    pub url: String,
    pub pin: Pin,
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
    /// The pull request whose commits these are: none for a branch's, or in a record written
    /// before the number was kept.
    #[serde(default)]
    pub pull: Option<u64>,
    /// The head the intake had read when the fetch started, if any: a fetch is known to come
    /// after the intake read that head, and after no other.
    #[serde(default)]
    pub known: Option<String>,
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

/// When a task's last fetch started, and the head the intake and the base the task named then.
struct Tried {
    at: Instant,
    hint: Option<String>,
    onto: Option<String>,
}

/// A pin of a repository whose last fetch ran past its limit: when its next may start, after what
/// wait, and how long it may take. One huge pull request slows only its own reads.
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
    tried: BTreeMap<(PathBuf, Pin), Tried>,
    slow: BTreeMap<(PathBuf, Pin), Slow>,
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
/// succeeded while the mirror holds no task's or pull request's commits.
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

fn onto(names: &Names) -> Option<&str> {
    match names {
        Names::Pull { onto, .. } => Some(onto),
        Names::Branch { .. } => None,
    }
}

/// Whether a read fetches again: never a merged pull request's pinned pair, else when never
/// fetched, when its record is gone, as another task's tidy drops it, when fetched over
/// `FRESH_FOR` ago, or once for each new head the intake names and each new base.
fn due(
    tried: Option<&Tried>,
    names: &Names,
    hint: Option<&str>,
    record: &Record,
    now: Instant,
) -> bool {
    let pinned = record.pinned.as_ref();
    if matches!(names, Names::Pull { merged: true, .. }) && pinned.is_some() {
        return false;
    }
    let Some(tried) = tried else {
        return true;
    };
    if pinned.is_none() && record.problem.is_none() {
        return true;
    }
    if now.saturating_duration_since(tried.at) >= FRESH_FOR {
        return true;
    }
    let head = pinned.map(|pinned| pinned.head.as_str());
    let new_head =
        hint.is_some_and(|hint| Some(hint) != head && Some(hint) != tried.hint.as_deref());
    let base = pinned.map(|pinned| pinned.onto.as_str());
    let new_base = onto(names).is_some_and(|onto| {
        base.is_some_and(|base| base != onto) && Some(onto) != tried.onto.as_deref()
    });
    new_head || new_base
}

/// Whether a merged pull request's pin is final: it holds `head`, the head GitHub names, and `base`,
/// the base commit GitHub names. A pin of an older head, or of a base branch's tip, as a fetch that
/// ran after the merge pins, is fetched once more, whatever the merge.
pub fn settled(
    merged: bool,
    pinned: Option<&Pinned>,
    head: Option<&str>,
    base: Option<&str>,
) -> bool {
    merged
        && pinned.is_some_and(|pinned| {
            Some(pinned.head.as_str()) == head && Some(pinned.tip.as_str()) == base
        })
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
    let deadline = priory_runtime::clock::stopwatch() + wait;
    let (lock, done) = &FETCHES;
    let key = (wanted.mirror.clone(), wanted.pin);
    let mut fetches = lock.lock().unwrap_or_else(PoisonError::into_inner);
    loop {
        let running = fetches.running.contains_key(&wanted.mirror);
        let record = read(wanted);
        let now = priory_runtime::clock::instant();
        let slow = fetches.slow.get(&key).copied();
        let waits = slow.is_some_and(|slow| slow.again > now);
        let tried = fetches.tried.get(&key);
        if !running && !waits && due(tried, &wanted.names, hint, &record, now) {
            let tried = Tried {
                at: now,
                hint: hint.map(str::to_owned),
                onto: onto(&wanted.names).map(str::to_owned),
            };
            fetches.tried.insert(key.clone(), tried);
            let (limit, first) = limit(&wanted.mirror, slow.as_ref());
            let since = priory_runtime::clock::wall();
            let started = Running { since, first };
            fetches.running.insert(wanted.mirror.clone(), started);
            let wanted = wanted.clone();
            let known = hint.map(str::to_owned);
            priory_runtime::clock::spawn(move || {
                let (mut record, timed_out) = run(&wanted, limit);
                if let Some(pinned) = record.pinned.as_mut().filter(|_| record.problem.is_none()) {
                    pinned.known = known;
                }
                let mut fetches = lock.lock().unwrap_or_else(PoisonError::into_inner);
                match timed_out {
                    Some(limit) => {
                        let key = (wanted.mirror.clone(), wanted.pin);
                        let last = fetches.slow.get(&key);
                        let next = slowed(last, limit, priory_runtime::clock::instant());
                        if let Some(problem) = &mut record.problem {
                            let at = priory_runtime::clock::wall() + next.wait;
                            problem.reason += &format!(": the next try starts at {at:.0}");
                        }
                        fetches.slow.insert(key, next);
                    }
                    None => drop(fetches.slow.remove(&(wanted.mirror.clone(), wanted.pin))),
                }
                write(&wanted, &record);
                fetches.running.remove(&wanted.mirror);
                done.notify_all();
            });
        } else if !running {
            break;
        }
        let left = deadline.saturating_duration_since(priory_runtime::clock::stopwatch());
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

fn record_path(wanted: &Wanted) -> PathBuf {
    wanted.mirror.join("priory").join(wanted.pin.record())
}

/// `wanted`'s record. The mirror keeps one record per task, so a record of another pull request,
/// or of the task's branch, as a stack's tasks move on, is absent: its commits are not `wanted`'s.
/// A read of a pull request's record marks it read, which keeps its commits from the prune.
pub(super) fn read(wanted: &Wanted) -> Record {
    let path = record_path(wanted);
    if matches!(wanted.pin, Pin::Pull(_)) {
        super::pulls::touch(&path);
    }
    let text = fs::read(&path).unwrap_or_default();
    let record: Record = serde_json::from_slice(&text).unwrap_or_default();
    let pull = pull_of(&wanted.names);
    match &record.pinned {
        Some(pinned) if pinned.pull != pull => Record::default(),
        _ => record,
    }
}

pub(super) fn write(wanted: &Wanted, record: &Record) {
    let path = record_path(wanted);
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
/// it, and a fetch that ran past `limit` says so. A mirror git names as broken is deleted and
/// fetched again within a first fetch's limit, at most once in `REBUILD_EVERY`.
fn fetch(wanted: &Wanted, limit: Duration) -> Outcome {
    let mut deadline = priory_runtime::clock::stopwatch() + limit;
    let _locked = match lock_file(&wanted.mirror, deadline) {
        Ok(locked) => locked,
        Err(problem) => return (recorded(wanted, Err(problem)), None),
    };
    // A fetch cut short leaves its pack, which the next would never finish.
    runtime::drop_partial_packs(&wanted.mirror);
    runtime::drop_ref_locks(&wanted.mirror);
    let mut pinned = pin(wanted, deadline, limit);
    if matches!(&pinned, Err(unpinned) if unpinned.damaged) {
        match rebuild(&wanted.mirror) {
            Ok(()) => {
                deadline = priory_runtime::clock::stopwatch() + FIRST_FETCH_TIME;
                pinned = pin(wanted, deadline, FIRST_FETCH_TIME);
            }
            Err(reason) => pinned = Err(failed(reason).into()),
        }
    }
    let pinned = pinned.map_err(|unpinned| unpinned.problem);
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

/// Deletes the damaged `mirror`, unless one was deleted in the last `REBUILD_EVERY`. The time of
/// the last rebuild is kept beside the mirror, so a restart keeps it and a rebuild never deletes it.
fn rebuild(mirror: &Path) -> Result<(), String> {
    let stamp = mirror.with_extension("rebuilt");
    let now = priory_runtime::clock::wall().as_second();
    let last: Option<i64> = fs::read_to_string(&stamp)
        .ok()
        .and_then(|text| text.trim().parse().ok());
    if last.is_some_and(|last| now - last < REBUILD_EVERY) {
        return Err(
            "the mirror of this repository is damaged again within 24 h of its rebuild: \
             delete it to fetch it again"
                .to_owned(),
        );
    }
    eprintln!("priory: {} is damaged: fetching it again", mirror.display());
    let unmade = |error: std::io::Error| {
        eprintln!("priory: {}: {error}", mirror.display());
        "the mirror of this repository is damaged, and Priory could not delete it".to_owned()
    };
    fs::write(&stamp, now.to_string()).map_err(unmade)?;
    fs::remove_dir_all(mirror).map_err(unmade)
}

/// The lock on `mirror`, waiting for another process's fetch until `deadline`.
fn lock_file(mirror: &Path, deadline: Instant) -> Result<fs::File, Problem> {
    let path = mirror.with_extension("lock");
    let unlocked = |error: std::io::Error| {
        eprintln!("priory: {}: {error}", path.display());
        failed("Priory could not lock the mirror of this repository".to_owned())
    };
    let parent = path.parent().unwrap_or(mirror);
    fs::create_dir_all(parent).map_err(unlocked)?;
    let file = fs::File::create(&path).map_err(unlocked)?;
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(file),
            Err(fs::TryLockError::Error(error)) => return Err(unlocked(error)),
            Err(fs::TryLockError::WouldBlock) if priory_runtime::clock::stopwatch() >= deadline => {
                return Err(failed(
                    "another Priory process still fetches this repository".to_owned(),
                ));
            }
            Err(fs::TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(50)),
        }
    }
}

fn failed(reason: String) -> Problem {
    Problem {
        state: "failed".to_owned(),
        reason,
    }
}

/// Why a fetch pinned nothing, and whether the mirror, not GitHub or the network, failed it.
struct Unpinned {
    problem: Problem,
    damaged: bool,
}

impl From<Problem> for Unpinned {
    fn from(problem: Problem) -> Self {
        Unpinned {
            problem,
            damaged: false,
        }
    }
}

/// GitHub's tip of the base and head of `wanted`, pinned in the mirror.
fn pin(wanted: &Wanted, deadline: Instant, limit: Duration) -> Result<Pinned, Unpinned> {
    let unreached = |detail: String| {
        eprintln!("priory: a diff's fetch from GitHub failed: {detail}");
        let damaged = !runtime::timed_out(&detail)
            && !detail.contains("fsck error")
            && runtime::mirror_damaged(&wanted.mirror, &detail);
        let reason = if runtime::timed_out(&detail) {
            format!(
                "fetching the diff from GitHub ran past {} s",
                limit.as_secs()
            )
        } else if detail.contains("fsck error") {
            "GitHub sent an object that fails git's checks".to_owned()
        } else if damaged {
            "the mirror of this repository is damaged".to_owned()
        } else if detail.contains("No space left on device") {
            "the disk of Priory home is full".to_owned()
        } else if detail.contains("Permission denied") && !detail.contains("publickey") {
            "Priory may not write the mirror of this repository".to_owned()
        } else {
            "Priory could not fetch the diff from GitHub".to_owned()
        };
        Unpinned {
            problem: failed(reason),
            damaged,
        }
    };
    let (refs, source) = match &wanted.names {
        Names::Pull { number, onto, .. } => (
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
    let branch_tip = tips[0].clone();
    let based = match &wanted.names {
        Names::Pull { base, .. } => base.clone(),
        Names::Branch { .. } => None,
    };
    let (tip, head) = (
        based.clone().or_else(|| branch_tip.clone()),
        tips[1].clone(),
    );
    let (onto, mut tip, head) = match (&wanted.names, tip, head) {
        (Names::Pull { onto, .. }, Some(tip), Some(head)) => (onto.clone(), tip, head),
        (Names::Pull { onto, .. }, None, _) => {
            return Err(failed(format!("GitHub has no branch {onto}")).into());
        }
        (Names::Pull { number, .. }, _, None) => {
            return Err(failed(format!("GitHub has no pull request #{number}")).into());
        }
        (Names::Branch { branch }, _, None) => {
            return Err(Problem {
                state: "none".to_owned(),
                reason: format!("branch {branch} is not on GitHub yet"),
            }
            .into());
        }
        (Names::Branch { .. }, None, _) => {
            return Err(failed("GitHub names no default branch".to_owned()).into());
        }
        (Names::Branch { .. }, Some(tip), Some(head)) => {
            (default.unwrap_or_else(|| "HEAD".to_owned()), tip, head)
        }
    };
    let refs = wanted.pin.refs();
    let (base_ref, head_ref) = (format!("{refs}base"), format!("{refs}head"));
    let pins = [(tip.as_str(), base_ref.as_str()), (&head, &head_ref)];
    match runtime::pin_commits(&wanted.mirror, &wanted.url, &pins, deadline) {
        Ok(()) => {}
        // A base commit GitHub no longer has pins the branch's tip: never a settled pin, as it is
        // not GitHub's base.
        Err(detail) if based.is_some() && branch_tip.is_some() && !runtime::timed_out(&detail) => {
            eprintln!(
                "priory: a merged pull request's base did not fetch, so its branch's tip pins: {detail}"
            );
            tip = branch_tip.unwrap_or_default();
            let pins = [(tip.as_str(), base_ref.as_str()), (&head, &head_ref)];
            runtime::pin_commits(&wanted.mirror, &wanted.url, &pins, deadline)
                .map_err(unreached)?;
        }
        Err(detail) => return Err(unreached(detail)),
    }
    Ok(Pinned {
        at: priory_runtime::clock::wall().as_second(),
        onto,
        tip,
        head,
        source: source.to_owned(),
        pull: pull_of(&wanted.names),
        known: None,
    })
}

/// The pull request `names` reads, if any.
fn pull_of(names: &Names) -> Option<u64> {
    match names {
        Names::Pull { number, .. } => Some(*number),
        Names::Branch { .. } => None,
    }
}

/// Drops the commits and records of the repository's tasks and pull requests the mirror no longer
/// keeps: a task's while `keep` names it, and a pull request's while `pulls::kept` does.
fn tidy(wanted: &Wanted, deadline: Instant) -> Result<(), String> {
    let pulls = super::pulls::kept(
        &wanted.mirror.join("priory"),
        priory_runtime::clock::system(),
    );
    let kept = |pin: Pin| {
        pin == wanted.pin
            || match pin {
                Pin::Task(task) => wanted.keep.contains(&task),
                Pin::Pull(number) => pulls.contains(&number),
            }
    };
    if let Ok(records) = fs::read_dir(wanted.mirror.join("priory")) {
        for record in records.flatten() {
            let name = record.file_name();
            let pin = name.to_str().and_then(record_pin);
            if pin.is_some_and(|pin| !kept(pin)) {
                let _ = fs::remove_file(record.path());
            }
        }
    }
    // A ref of a kind this version does not know stays.
    let keep = |name: &str| ref_pin(name).is_none_or(kept);
    runtime::tidy_mirror(&wanted.mirror, PINS, keep, deadline)
}

/// Whose record a file under `<mirror>/priory/` is.
fn record_pin(name: &str) -> Option<Pin> {
    let stem = name.strip_suffix(".json")?;
    match stem.strip_prefix(super::pulls::RECORD) {
        Some(number) => number.parse().ok().map(Pin::Pull),
        None => stem.parse().ok().map(Pin::Task),
    }
}

/// Whose commits a ref of the mirror pins.
fn ref_pin(name: &str) -> Option<Pin> {
    let first = |rest: &str| rest.split('/').next().map(str::to_owned);
    if let Some(rest) = name.strip_prefix(TASKS) {
        return first(rest)?.parse().ok().map(Pin::Task);
    }
    first(name.strip_prefix(PULLS)?)?
        .parse()
        .ok()
        .map(Pin::Pull)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn pull(onto: &str, merged: bool) -> Names {
        Names::Pull {
            number: 7,
            onto: onto.to_owned(),
            merged,
            base: None,
        }
    }

    fn pinned(onto: &str, head: &str) -> Record {
        Record {
            pinned: Some(Pinned {
                at: 0,
                onto: onto.to_owned(),
                tip: "t".to_owned(),
                head: head.to_owned(),
                source: "pull_request".to_owned(),
                pull: Some(7),
                known: None,
            }),
            problem: None,
        }
    }

    fn tried(now: Instant, ago: u64, hint: Option<&str>, onto: &str) -> Tried {
        Tried {
            at: now - Duration::from_secs(ago),
            hint: hint.map(str::to_owned),
            onto: Some(onto.to_owned()),
        }
    }

    #[test]
    fn a_read_fetches_again_after_30_s_or_once_for_each_new_head_the_intake_names() {
        let now = priory_runtime::clock::stopwatch();
        let main = pull("main", false);
        let at_a = pinned("main", "a");
        let tried = |ago, hint| tried(now, ago, hint, "main");

        assert!(due(None, &main, None, &Record::default(), now));
        assert!(!due(Some(&tried(29, None)), &main, None, &at_a, now));
        assert!(due(Some(&tried(30, None)), &main, None, &at_a, now));
        // A push the intake read: fetched once, and not again for the same head.
        assert!(due(Some(&tried(1, None)), &main, Some("b"), &at_a, now));
        assert!(!due(
            Some(&tried(1, Some("b"))),
            &main,
            Some("b"),
            &at_a,
            now
        ));
        assert!(!due(Some(&tried(1, None)), &main, Some("a"), &at_a, now));
    }

    #[test]
    fn a_read_fetches_once_for_a_new_base_and_again_when_its_record_is_gone() {
        let now = priory_runtime::clock::stopwatch();
        let at_main = pinned("main", "a");
        let release = pull("release", false);

        assert!(due(
            Some(&tried(now, 1, None, "main")),
            &release,
            None,
            &at_main,
            now
        ));
        // A fetch for release failed and kept main's pair: not again until 30 s.
        assert!(!due(
            Some(&tried(now, 1, None, "release")),
            &release,
            None,
            &at_main,
            now
        ));
        let gone = Record::default();
        assert!(due(
            Some(&tried(now, 1, None, "release")),
            &release,
            None,
            &gone,
            now
        ));
    }

    #[test]
    fn a_merged_pull_requests_pinned_pair_is_never_fetched_again() {
        let now = priory_runtime::clock::stopwatch();
        let merged = pull("main", true);

        assert!(!due(None, &merged, Some("b"), &pinned("main", "a"), now));
        assert!(due(None, &merged, None, &Record::default(), now));
    }

    #[test]
    fn a_fetch_waits_for_another_processs_lock_until_its_deadline() {
        let dir = scratch("locked");
        let mirror = dir.join("owner/repo.git");
        fs::create_dir_all(dir.join("owner")).unwrap();
        let held = fs::File::create(mirror.with_extension("lock")).unwrap();
        held.lock().unwrap();

        let started = priory_runtime::clock::stopwatch();
        let waited = lock_file(&mirror, started + Duration::from_millis(200));

        let reason = "another Priory process still fetches this repository";
        assert_eq!(
            waited.err().map(|problem| problem.reason),
            Some(reason.to_owned())
        );
        drop(held);
        assert!(lock_file(&mirror, priory_runtime::clock::stopwatch()).is_ok());
        let _ = fs::remove_dir_all(&dir);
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
        let now = priory_runtime::clock::stopwatch();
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
        (offline(), None)
    }

    fn offline() -> Record {
        Record {
            pinned: None,
            problem: Some(failed("offline".to_owned())),
        }
    }

    fn wanted(dir: &Path, task: i64) -> Wanted {
        Wanted {
            mirror: dir.join("owner/repo.git"),
            url: String::new(),
            pin: Pin::Task(task),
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
                priory_runtime::clock::spawn(move || {
                    awaited(&wanted, None, Duration::from_secs(5), slow)
                })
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
        (offline(), None)
    }

    #[test]
    fn a_read_that_stops_waiting_names_the_first_fetch_that_runs_and_since_when() {
        let dir = scratch("running");
        let before = priory_runtime::clock::wall();

        let (record, running) = awaited(&wanted(&dir, 1), None, Duration::from_millis(20), stalled);

        assert_eq!(record, Record::default());
        let running = running.expect("the fetch still runs");
        assert!(running.first);
        assert!(running.since >= before, "{running:?}");
        std::thread::sleep(Duration::from_millis(400));
        let _ = fs::remove_dir_all(&dir);
    }

    static OPENS: AtomicUsize = AtomicUsize::new(0);

    fn counted(_: &Wanted, _: Duration) -> Outcome {
        OPENS.fetch_add(1, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(200));
        (offline(), None)
    }

    #[test]
    fn twenty_opens_of_one_pull_request_at_once_start_one_fetch() {
        let dir = scratch("opens");
        let mut one = wanted(&dir, 0);
        one.pin = Pin::Pull(12);
        one.names = pull("main", false);

        let opens: Vec<_> = (0..20)
            .map(|_| {
                let wanted = one.clone();
                priory_runtime::clock::spawn(move || {
                    awaited(&wanted, Some("h"), Duration::from_secs(5), counted)
                })
            })
            .collect();
        for open in opens {
            open.join().unwrap();
        }

        assert_eq!(OPENS.load(Ordering::SeqCst), 1);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_pull_requests_pins_and_record_are_apart_from_a_tasks() {
        assert_eq!(Pin::Pull(12).refs(), "refs/priory/pulls/12/");
        assert_eq!(Pin::Pull(12).record(), "pull-12.json");
        assert_eq!(Pin::Task(12).refs(), "refs/priory/tasks/12/");
        assert_eq!(record_pin("pull-12.json"), Some(Pin::Pull(12)));
        assert_eq!(record_pin("12.json"), Some(Pin::Task(12)));
        assert_eq!(record_pin("12.json.new"), None);
        assert_eq!(ref_pin("refs/priory/pulls/12/head"), Some(Pin::Pull(12)));
        assert_eq!(ref_pin("refs/priory/tasks/3/base"), Some(Pin::Task(3)));
        assert_eq!(ref_pin("refs/priory/other/3"), None);
    }

    /// A bare mirror under `dir` holding one commit, and that commit.
    fn mirror_with_a_commit(dir: &Path) -> (PathBuf, String) {
        let mirror = dir.join("owner/repo.git");
        fs::create_dir_all(&mirror).unwrap();
        git(&mirror, &["init", "--quiet", "--bare"]);
        git(&mirror, &["hash-object", "-w", "-t", "tree", "/dev/null"]);
        let commit = std::process::Command::new("git")
            .arg("-C")
            .arg(&mirror)
            .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
            .args([
                "commit-tree",
                "4b825dc642cb6eb9a060e54bf8d69288fbee4904",
                "-m",
                "p",
            ])
            .output()
            .unwrap();
        let commit = String::from_utf8(commit.stdout).unwrap().trim().to_owned();
        (mirror, commit)
    }

    /// The refs under `refs/priory/` of `mirror`, one a line.
    fn pinned_refs(mirror: &Path) -> String {
        let listed = std::process::Command::new("git")
            .arg("-C")
            .arg(mirror)
            .args(["for-each-ref", "--format=%(refname)", "refs/priory/"])
            .output()
            .unwrap();
        String::from_utf8(listed.stdout).unwrap()
    }

    #[test]
    fn the_tidy_drops_a_pull_request_nobody_read_for_a_day_and_keeps_the_rest() {
        let dir = scratch("tidy-pulls");
        let (mirror, commit) = mirror_with_a_commit(&dir);
        let records = mirror.join("priory");
        fs::create_dir_all(&records).unwrap();
        let now = priory_runtime::clock::system();
        for (number, ago) in [(1, 60), (2, 25 * 60 * 60)] {
            git(
                &mirror,
                &[
                    "update-ref",
                    &format!("refs/priory/pulls/{number}/head"),
                    &commit,
                ],
            );
            let record = records.join(format!("pull-{number}.json"));
            fs::write(&record, "{}").unwrap();
            let file = fs::File::options().write(true).open(&record).unwrap();
            file.set_modified(now - Duration::from_secs(ago)).unwrap();
        }
        git(
            &mirror,
            &["update-ref", "refs/priory/tasks/9/head", &commit],
        );
        let mut task = wanted(&dir, 9);
        task.keep = BTreeSet::from([9]);

        tidy(
            &task,
            priory_runtime::clock::stopwatch() + Duration::from_secs(30),
        )
        .unwrap();

        let refs = pinned_refs(&mirror);
        assert_eq!(refs, "refs/priory/pulls/1/head\nrefs/priory/tasks/9/head\n");
        assert!(records.join("pull-1.json").exists());
        assert!(!records.join("pull-2.json").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_pull_requests_fetch_keeps_the_pins_of_a_task_with_the_same_number() {
        let dir = scratch("tidy-same-number");
        let (mirror, commit) = mirror_with_a_commit(&dir);
        let records = mirror.join("priory");
        fs::create_dir_all(&records).unwrap();
        for name in ["refs/priory/tasks/12/head", "refs/priory/tasks/12/base"] {
            git(&mirror, &["update-ref", name, &commit]);
        }
        fs::write(records.join("12.json"), "{}").unwrap();
        let mut read = wanted(&dir, 0);
        read.pin = Pin::Pull(12);
        read.names = pull("main", false);
        read.keep = BTreeSet::from([12]);

        tidy(
            &read,
            priory_runtime::clock::stopwatch() + Duration::from_secs(30),
        )
        .unwrap();

        let refs = pinned_refs(&mirror);
        assert_eq!(
            refs,
            "refs/priory/tasks/12/base\nrefs/priory/tasks/12/head\n"
        );
        assert!(records.join("12.json").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_pull_request_merged_after_a_push_no_read_fetched_fetches_that_head_once() {
        // Opened at head a, pushed b, merged, opened again: b is fetched, and then never again.
        let at_a = pinned("main", "a");
        assert!(!settled(true, at_a.pinned.as_ref(), Some("b"), Some("t")));
        assert!(due(
            None,
            &pull("main", false),
            Some("b"),
            &at_a,
            priory_runtime::clock::stopwatch()
        ));
        let at_b = pinned("main", "b");
        assert!(settled(true, at_b.pinned.as_ref(), Some("b"), Some("t")));
        assert!(!due(
            None,
            &pull("main", true),
            Some("b"),
            &at_b,
            priory_runtime::clock::stopwatch()
        ));
        assert!(!settled(false, at_b.pinned.as_ref(), Some("b"), Some("t")));
    }

    #[test]
    fn a_pin_of_the_base_branchs_tip_after_the_merge_is_never_final() {
        // The merge landed after the open read and before the fetch, or a read while GitHub was
        // away fetched: the pin holds GitHub's head but main's tip, which holds that head too.
        let at_tip = pinned("main", "b");
        assert!(!settled(
            true,
            at_tip.pinned.as_ref(),
            Some("b"),
            Some("base")
        ));
        assert!(!settled(true, at_tip.pinned.as_ref(), Some("b"), None));
    }

    #[test]
    fn a_base_commit_github_no_longer_has_pins_the_branchs_tip_and_never_settles() {
        let dir = scratch("lost-base");
        let (github, commit) = mirror_with_a_commit(&dir.join("github"));
        for name in ["refs/heads/main", "refs/pull/7/head"] {
            git(&github, &["update-ref", name, &commit]);
        }
        let mirror = dir.join("mirror.git");
        fs::create_dir_all(&mirror).unwrap();
        git(&mirror, &["init", "--quiet", "--bare"]);
        let lost = "0123456789012345678901234567890123456789";
        let wanted = Wanted {
            mirror,
            url: github.to_str().unwrap().to_owned(),
            pin: Pin::Pull(7),
            names: Names::Pull {
                number: 7,
                onto: "main".to_owned(),
                merged: true,
                base: Some(lost.to_owned()),
            },
            keep: BTreeSet::new(),
        };

        let limit = Duration::from_secs(30);
        let Ok(pinned) = pin(&wanted, priory_runtime::clock::stopwatch() + limit, limit) else {
            panic!("the branch's tip pins");
        };

        assert_eq!(
            (pinned.tip.as_str(), pinned.head.as_str()),
            (commit.as_str(), commit.as_str())
        );
        assert!(!settled(true, Some(&pinned), Some(&commit), Some(lost)));
        let _ = fs::remove_dir_all(&dir);
    }

    static AFTER_SLOW: AtomicUsize = AtomicUsize::new(0);

    fn timed_out(_: &Wanted, limit: Duration) -> Outcome {
        (offline(), Some(limit))
    }

    fn after_slow(_: &Wanted, _: Duration) -> Outcome {
        AFTER_SLOW.fetch_add(1, Ordering::SeqCst);
        (offline(), None)
    }

    #[test]
    fn a_pull_request_whose_fetch_ran_out_of_time_does_not_hold_back_a_tasks_fetch() {
        let dir = scratch("slow-apart");
        let mut huge = wanted(&dir, 0);
        huge.pin = Pin::Pull(12);
        huge.names = pull("main", false);

        awaited(&huge, Some("h"), Duration::from_secs(5), timed_out);
        awaited(&wanted(&dir, 3), None, Duration::from_secs(5), after_slow);
        awaited(&huge, Some("h2"), Duration::from_secs(5), after_slow);

        // The task fetches at once; the pull request waits out its back-off.
        assert_eq!(AFTER_SLOW.load(Ordering::SeqCst), 1);
        let _ = fs::remove_dir_all(&dir);
    }
}
