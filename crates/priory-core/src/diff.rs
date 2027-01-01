//! A task's diff as its pull request shows it: from the merge base with the branch it goes into,
//! at the commits GitHub names, read from a mirror only Priory writes (`fetched`). The task's
//! clone, which an agent can write, gives only its branch's head, to say what is not pushed. Git
//! reads the mirror as a bare repository, honours no replace object or graft, fetches nothing
//! and runs no program the repository names (`runtime::diff_files`). Two reads run at once, and a
//! failure is kept for 30 s, so one bad repository cannot hold the server.

use priory_runtime::runtime;
use rusqlite::{Connection, OptionalExtension};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

mod fetched;
mod parse;
mod pulls;

/// The most files the file list returns.
pub const FILES: usize = 3_000;
/// The most lines, and bytes of their text, one read of a file's hunks returns.
pub const LINES: usize = 2_000;
pub const BYTES: usize = 256 * 1024;
/// A side of a file over this size is too large to show.
pub const BLOB: u64 = 8 << 20;
/// The most bytes git may print for a file list or for one file's patch.
const LISTED: usize = 32 << 20;
const PATCHED: usize = 16 << 20;
/// The reads kept in memory, newest last, at most this many and about this many bytes in all.
/// A pair of commits always has the same diff.
const KEPT: usize = 16;
const KEPT_BYTES: usize = 64 << 20;
/// How long a failed git read is answered from memory.
const FAILED_FOR: Duration = Duration::from_secs(30);
/// The diff reads that run git at once.
const READERS: usize = 2;
/// How long the task's detail waits for a reader before it says the diff is busy.
const DETAIL_WAIT: Duration = Duration::from_secs(2);
/// How long a read of files or hunks waits for one.
const READ_WAIT: Duration = Duration::from_secs(10);
/// How long git may read the clone's head of the branch.
const CLONE_WAIT: Duration = Duration::from_secs(1);

/// Where a task's diff is read from, before git runs.
#[derive(Debug, Clone)]
pub struct Located {
    wanted: fetched::Wanted,
    /// The task's clone, for its branch's head alone: none for a pull request no task holds.
    clone: Option<PathBuf>,
    branch: String,
    /// The head the intake last read from GitHub, which starts a fetch when it is new.
    hint: Option<String>,
}

/// A located diff with its commits read.
#[derive(Debug, Clone)]
struct At {
    git_dir: PathBuf,
    onto: String,
    base: String,
    head: String,
    pinned: fetched::Pinned,
    /// Why the last fetch failed, when it did: the commits are an earlier fetch's.
    error: Option<String>,
    /// The clone's head of the branch, when it has the branch.
    clone_head: Option<String>,
}

/// A pull request no task holds, as one read of GitHub names it.
#[derive(Debug, Clone)]
pub struct Pull<'a> {
    /// `owner/name`, which the caller checked and the factory names.
    pub repo: &'a str,
    pub number: u64,
    /// The branch it goes into.
    pub onto: &'a str,
    pub merged: bool,
    /// Its head's branch, if GitHub still has it.
    pub branch: Option<&'a str>,
    /// The head GitHub named, which starts a fetch when it is new.
    pub head: Option<&'a str>,
    /// The base commit GitHub names, pinned once the pull request is merged.
    pub base: Option<&'a str>,
    /// GitHub did not answer: the pin there is shows, and nothing is fetched.
    pub away: bool,
}

/// Where the diff of `pull` is. Its commits are pinned apart from every task's.
pub fn locate_pull_request(db: &Connection, home: &Path, pull: &Pull) -> rusqlite::Result<Located> {
    let keep = kept_tasks(db, pull.repo)?;
    let mut wanted = fetched::Wanted {
        mirror: mirror(home, pull.repo),
        url: format!("https://github.com/{}.git", pull.repo),
        pin: fetched::Pin::Pull(pull.number),
        names: fetched::Names::Pull {
            number: pull.number,
            onto: pull.onto.to_owned(),
            merged: false,
            base: pull.base.filter(|_| pull.merged).map(str::to_owned),
        },
        keep,
    };
    // A merged pull request stops fetching only once its pin holds the head and base GitHub names:
    // a push before the merge that no read fetched is fetched once more. While GitHub is away, a
    // fetch would pin the base branch's tip, which may hold the head already: none runs.
    let pinned = fetched::read(&wanted).pinned;
    if let fetched::Names::Pull { merged, .. } = &mut wanted.names {
        *merged = pull.away || fetched::settled(pull.merged, pinned.as_ref(), pull.head, pull.base);
    }
    Ok(Located {
        wanted,
        clone: None,
        branch: pull
            .branch
            .map_or_else(|| format!("pull/{}/head", pull.number), str::to_owned),
        hint: pull.head.map(str::to_owned),
    })
}

/// The base branch the last fetch of pull request `number` of `repo` pinned, read without
/// fetching: what a page shows while GitHub does not answer.
pub fn pinned_onto(home: &Path, repo: &str, number: u64) -> Option<String> {
    let wanted = fetched::Wanted {
        mirror: mirror(home, repo),
        url: String::new(),
        pin: fetched::Pin::Pull(number),
        names: fetched::Names::Pull {
            number,
            onto: String::new(),
            merged: false,
            base: None,
        },
        keep: Default::default(),
    };
    fetched::read(&wanted).pinned.map(|pinned| pinned.onto)
}

/// Where the diff of pull request `number` of `repo` is as its last fetch pinned it, read without
/// GitHub or a fetch: what a review of a pull request no task holds is placed and posted on.
pub fn locate_pinned(
    db: &Connection,
    home: &Path,
    repo: &str,
    number: u64,
) -> rusqlite::Result<Option<Located>> {
    let Some(onto) = pinned_onto(home, repo, number) else {
        return Ok(None);
    };
    let pull = Pull {
        repo,
        number,
        onto: &onto,
        merged: false,
        branch: None,
        head: None,
        base: None,
        away: true,
    };
    locate_pull_request(db, home, &pull).map(Some)
}

fn mirror(home: &Path, repo: &str) -> PathBuf {
    home.join("diffs").join(format!("{repo}.git"))
}

/// The tasks whose commits the mirror of `repo` keeps: those with a worktree or an open pull request.
fn kept_tasks(db: &Connection, repo: &str) -> rusqlite::Result<std::collections::BTreeSet<i64>> {
    let mut keep = db.prepare_cached(
        "SELECT id FROM tasks WHERE repo = ?1 AND (worktree IS NOT NULL
           OR id IN (SELECT task FROM pull_requests WHERE state = 'open'))",
    )?;
    keep.query_map([repo], |row| row.get(0))?.collect()
}

/// Why a task has no diff to show: `none` when there is nothing to read, `failed` when git
/// failed, and `busy` when the other reads hold every reader.
#[derive(Debug, Clone)]
pub struct Missing {
    state: &'static str,
    reason: String,
}

impl Missing {
    /// Nothing to read, as `reason` says: no git runs.
    pub fn none(reason: String) -> Missing {
        none(reason)
    }

    /// A failure outside git, such as GitHub's, as `reason` says.
    pub fn failed(reason: String) -> Missing {
        Missing {
            state: "failed",
            reason,
        }
    }
}

fn none(reason: String) -> Missing {
    Missing {
        state: "none",
        reason,
    }
}

/// `why` as the page shows it, logged with the rest of what git said.
fn failed(why: runtime::DiffFailed) -> Missing {
    eprintln!("priory: a diff read failed: {}", why.detail);
    Missing {
        state: "failed",
        reason: why.short.to_owned(),
    }
}

fn unparsed(why: String) -> Missing {
    eprintln!("priory: git printed a diff that does not parse: {why}");
    Missing {
        state: "failed",
        reason: "git printed a diff Priory cannot read".to_owned(),
    }
}

/// Where task `task`'s diff is, or why it has none; `None` when there is no such task.
pub fn locate(
    db: &Connection,
    home: &Path,
    task: i64,
) -> rusqlite::Result<Option<Result<Located, Missing>>> {
    located(db, home, task, None)
}

/// Where the diff of task `task`'s pull request `subject`, such as `owner/repo#7`, is: that pull
/// request's branch, even once the task works on another branch of its stack.
pub fn locate_pull(
    db: &Connection,
    home: &Path,
    task: i64,
    subject: &str,
) -> rusqlite::Result<Option<Result<Located, Missing>>> {
    located(db, home, task, Some(subject))
}

/// The head the last fetch pinned for `located`, read without fetching, and the head the intake
/// had read when that fetch started. A record of another pull request is none.
pub fn pinned_head(located: &Located) -> Option<(String, Option<String>)> {
    fetched::read(&located.wanted)
        .pinned
        .map(|pinned| (pinned.head, pinned.known))
}

/// Starts a fetch of `located` when one is due, without waiting for it.
pub fn refetch(located: &Located) {
    fetched::current(&located.wanted, located.hint.as_deref(), Duration::ZERO);
}

fn located(
    db: &Connection,
    home: &Path,
    task: i64,
    subject: Option<&str>,
) -> rusqlite::Result<Option<Result<Located, Missing>>> {
    let found: Option<(Option<String>, Option<String>)> = db
        .query_row(
            "SELECT repo, branch FROM tasks WHERE id = ?1",
            [task],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((repo, mut branch)) = found else {
        return Ok(None);
    };
    if let Some(subject) = subject {
        branch = db
            .query_row(
                "SELECT branch FROM pull_requests WHERE task = ?1 AND resource = 'github:' || ?2
                 ORDER BY rowid DESC LIMIT 1",
                rusqlite::params![task, subject],
                |row| row.get::<_, String>(0),
            )
            .optional()?;
        if branch.is_none() {
            return Ok(Some(Err(none(format!(
                "task {task} has no branch of {subject}"
            )))));
        }
    }
    let (Some(repo), Some(branch)) = (repo, branch) else {
        return Ok(Some(Err(none("the task has no branch yet".to_owned()))));
    };
    if runtime::check_repo(&repo).is_err() {
        return Ok(Some(Err(none(format!(
            "{repo} is not a GitHub repository"
        )))));
    }
    // The pull request the review reads, which its description and the page read too: a task of a
    // stack owns several. Its base is the newest the intake read, as the detail shows it. A review's
    // own pull request `subject` stays its pull request once the task moves on.
    type Pull = (
        String,
        Option<String>,
        Option<String>,
        Option<String>,
        String,
    );
    let own = match subject {
        Some(subject) => Some(subject.to_owned()),
        None => crate::listing::own_pull_request(db, task)?,
    };
    let pull: Option<Pull> = match own {
        Some(subject) => Some(db.query_row(
            "SELECT ?2, pr.base,
               (SELECT json_extract(data, '$.base_branch') FROM inbox WHERE subject = ?2
                  AND type LIKE 'github.pull_request%'
                  AND json_extract(data, '$.base_branch') IS NOT NULL ORDER BY seq DESC LIMIT 1),
               (SELECT json_extract(data, '$.head_sha') FROM inbox WHERE subject = ?2
                  AND type LIKE 'github.pull_request%'
                  AND json_extract(data, '$.head_sha') IS NOT NULL ORDER BY seq DESC LIMIT 1),
               pr.state
             FROM (SELECT base, state FROM pull_requests WHERE task = ?1 AND resource = 'github:' || ?2
                   ORDER BY rowid DESC LIMIT 1) AS pr",
            rusqlite::params![task, subject],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ))
            },
        )?),
        None => None,
    };
    let (names, hint) = match pull {
        Some((subject, stored, moved, head, state)) => {
            let (of, number) = subject.rsplit_once('#').unwrap_or((&subject, ""));
            if of != repo {
                return Ok(Some(Err(none(format!(
                    "pull request {subject} is not of the task's repository {repo}"
                )))));
            }
            let onto = moved.or(stored);
            let (Ok(number), Some(onto)) = (number.parse(), onto) else {
                return Ok(Some(Err(none(format!(
                    "the pull request of branch {branch} names no number or base"
                )))));
            };
            let merged = state == "merged";
            (
                fetched::Names::Pull {
                    number,
                    onto,
                    merged,
                    base: None,
                },
                head,
            )
        }
        None => (
            fetched::Names::Branch {
                branch: branch.clone(),
            },
            None,
        ),
    };
    let keep = kept_tasks(db, &repo)?;
    Ok(Some(Ok(Located {
        wanted: fetched::Wanted {
            mirror: mirror(home, &repo),
            url: format!("https://github.com/{repo}.git"),
            pin: fetched::Pin::Task(task),
            names,
            keep,
        },
        clone: Some(home.join("repos").join(&repo).join(".git")),
        branch,
        hint,
    })))
}

/// A permit to run git for a diff, one of `READERS`.
struct Reader;

static READING: (Mutex<usize>, Condvar) = (Mutex::new(0), Condvar::new());

impl Drop for Reader {
    fn drop(&mut self) {
        let (running, freed) = &READING;
        *running.lock().unwrap_or_else(PoisonError::into_inner) -= 1;
        freed.notify_one();
    }
}

fn reader(wait: Duration) -> Result<Reader, Missing> {
    let (running, freed) = &READING;
    let deadline = priory_runtime::clock::stopwatch() + wait;
    let mut count = running.lock().unwrap_or_else(PoisonError::into_inner);
    while *count >= READERS {
        let left = deadline.saturating_duration_since(priory_runtime::clock::stopwatch());
        if left.is_zero() {
            return Err(Missing {
                state: "busy",
                reason: "other diffs are being read: read it again in a second".to_owned(),
            });
        }
        count = freed
            .wait_timeout(count, left)
            .unwrap_or_else(PoisonError::into_inner)
            .0;
    }
    *count += 1;
    Ok(Reader)
}

/// A repository, what was read of it, and two names.
type Key = (PathBuf, &'static str, String, String);

/// Reads kept in memory, newest last, each with about the bytes it holds.
struct Kept<T> {
    entries: VecDeque<(Key, T, usize)>,
    bytes: usize,
}

impl<T: Clone> Kept<T> {
    const fn new() -> Self {
        Kept {
            entries: VecDeque::new(),
            bytes: 0,
        }
    }

    fn get(&self, key: &Key) -> Option<T> {
        let found = self.entries.iter().find(|(kept, ..)| kept == key);
        found.map(|(_, value, _)| value.clone())
    }

    fn put(&mut self, key: Key, value: T, weight: usize) {
        if weight > KEPT_BYTES || self.entries.iter().any(|(kept, ..)| *kept == key) {
            return;
        }
        while self.entries.len() >= KEPT || self.bytes + weight > KEPT_BYTES {
            let Some((.., dropped)) = self.entries.pop_front() else {
                break;
            };
            self.bytes -= dropped;
        }
        self.bytes += weight;
        self.entries.push_back((key, value, weight));
    }
}

type Listed = Arc<Vec<parse::File>>;

static BASES: Mutex<Kept<Option<String>>> = Mutex::new(Kept::new());
static LISTS: Mutex<Kept<Listed>> = Mutex::new(Kept::new());
static FAILURES: Mutex<Kept<(Instant, Missing)>> = Mutex::new(Kept::new());

/// `read` of `key`, from memory when it ran before: a success while it is kept, a failure for
/// `FAILED_FOR`.
fn kept<T: Clone>(
    cache: &Mutex<Kept<T>>,
    key: Key,
    weight: impl Fn(&T) -> usize,
    read: impl FnOnce() -> Result<T, Missing>,
) -> Result<T, Missing> {
    let lock = |cache: &'static Mutex<_>| cache.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(found) = cache
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(&key)
    {
        return Ok(found);
    }
    let failure: Option<(Instant, Missing)> = lock(&FAILURES).get(&key);
    if let Some((at, why)) = failure
        && priory_runtime::clock::since(at) < FAILED_FOR
    {
        return Err(why);
    }
    match read() {
        Ok(value) => {
            let size = weight(&value);
            let mut cache = cache.lock().unwrap_or_else(PoisonError::into_inner);
            cache.put(key, value.clone(), size);
            Ok(value)
        }
        Err(why) => {
            if why.state == "failed" {
                let mut failures = lock(&FAILURES);
                failures.entries.retain(|(kept, ..)| *kept != key);
                failures.put(key, (priory_runtime::clock::instant(), why.clone()), 256);
            }
            Err(why)
        }
    }
}

/// `located`'s commits, as the last fetch from GitHub pinned them, and their merge base. A read
/// waits at most `wait` for a fetch that is due.
fn read_at(located: &Located, wait: Duration) -> Result<At, Missing> {
    let (record, running) = fetched::current(&located.wanted, located.hint.as_deref(), wait);
    let problem = record.problem.map(|problem| Missing {
        state: if problem.state == "none" {
            "none"
        } else {
            "failed"
        },
        reason: problem.reason,
    });
    let Some(pinned) = record.pinned else {
        let busy = |running: fetched::Running| Missing {
            state: "busy",
            reason: match running.first {
                true => format!(
                    "the first fetch of this repository from GitHub runs since {:.0}: read it again later",
                    running.since
                ),
                false => format!(
                    "fetching the diff from GitHub since {:.0}: read it again in a few seconds",
                    running.since
                ),
            },
        };
        return Err(match (running, problem) {
            (Some(running), _) => busy(running),
            (None, Some(problem)) => problem,
            (None, None) => Missing {
                state: "busy",
                reason: "fetching the diff from GitHub: read it again in a few seconds".to_owned(),
            },
        });
    };
    let git_dir = &located.wanted.mirror;
    let key = (
        git_dir.clone(),
        "base",
        pinned.tip.clone(),
        pinned.head.clone(),
    );
    let base = kept(
        &BASES,
        key,
        |_| 128,
        || runtime::merge_base(git_dir, &pinned.tip, &pinned.head).map_err(failed),
    )
    // A mirror git cannot read: the last fetch says why.
    .map_err(|missing| problem.clone().unwrap_or(missing))?;
    let Some(base) = base else {
        return Err(none(format!(
            "branch {} shares no commit with {}",
            located.branch, pinned.onto
        )));
    };
    if base == pinned.head {
        return Err(none(format!(
            "head {} is already in {}",
            short(&pinned.head),
            pinned.onto
        )));
    }
    let branch_ref = format!("refs/heads/{}", located.branch);
    // An agent can make the clone's refs block git, so this read is short and its failure kept.
    let clone_head = located.clone.as_ref().and_then(|clone| {
        let key = (clone.clone(), "refs", String::new(), branch_ref.clone());
        kept(
            &Mutex::new(Kept::new()),
            key,
            |_| 0,
            || runtime::ref_targets(clone, &[&branch_ref], CLONE_WAIT).map_err(failed),
        )
        .ok()
        .and_then(|found| found.into_iter().next().flatten())
    });
    Ok(At {
        git_dir: git_dir.clone(),
        onto: pinned.onto.clone(),
        base,
        head: pinned.head.clone(),
        error: problem.map(|problem| problem.reason),
        pinned,
        clone_head,
    })
}

/// The files `base` to `head` changes in `git_dir`.
fn listed(git_dir: &Path, base: &str, head: &str) -> Result<Listed, Missing> {
    let key = (
        git_dir.to_path_buf(),
        "files",
        base.to_owned(),
        head.to_owned(),
    );
    let weight = |files: &Listed| files.iter().map(parse::File::weight).sum();
    kept(&LISTS, key, weight, || {
        let output = runtime::diff_files(git_dir, base, head, LISTED)
            .map_err(failed)?
            .ok_or_else(|| {
                let why = format!("git printed over {} MB of file names", LISTED >> 20);
                Missing {
                    state: "failed",
                    reason: why,
                }
            })?;
        Ok(Arc::new(parse::files(&output).map_err(unparsed)?))
    })
}

fn missing(missing: Missing) -> Value {
    json!({ "state": missing.state, "reason": missing.reason })
}

fn short(sha: &str) -> &str {
    &sha[..sha.len().min(12)]
}

/// The head GitHub showed, whether the clone's head was compared with it, and a sentence when
/// they differ: a commit an agent made and did not push is not in the diff.
fn github(at: &At) -> Value {
    let mut differs = Vec::new();
    if let Some(clone) = &at.clone_head
        && *clone != at.head
    {
        let pushed = runtime::commit_of(&at.git_dir, clone).as_deref() == Some(clone.as_str());
        differs.push(match pushed {
            false => format!(
                "commit {} is in the clone and not on GitHub yet: this is the pushed head {}",
                short(clone),
                short(&at.head)
            ),
            true => format!(
                "the clone's branch is at {}, and GitHub's at {}",
                short(clone),
                short(&at.head)
            ),
        });
    }
    let compared = at.clone_head.is_some();
    json!({ "head": at.head, "compared": compared, "differs": differs })
}

/// Where the diff comes from, and when GitHub was read for it.
fn source(at: &At) -> (Value, Value) {
    let now = priory_runtime::clock::wall().as_second();
    let when = jiff::Timestamp::from_second(at.pinned.at).map(|at| at.to_string());
    let fetched = json!({
        "at": when.ok(),
        "age_s": (now - at.pinned.at).max(0),
        "error": at.error,
    });
    (json!(at.pinned.source), fetched)
}

/// The `diff` of a task's detail: its commits and its totals, without its files, which `files`
/// lists. `busy` when the other reads hold every reader for 2 s.
pub fn totals(located: Result<Located, Missing>) -> Value {
    let shown = located.and_then(|located| {
        let at = read_at(&located, DETAIL_WAIT)?;
        let _reader = reader(DETAIL_WAIT)?;
        let files = listed(&at.git_dir, &at.base, &at.head)?;
        Ok((at, files))
    });
    let (at, files) = match shown {
        Ok(shown) => shown,
        Err(why) => return missing(why),
    };
    let counted = files.iter().filter_map(|file| file.counts);
    let (added, deleted) =
        counted.fold((0, 0), |(a, d), (added, deleted)| (a + added, d + deleted));
    let (source, fetched) = source(&at);
    json!({
        "state": "ready",
        "source": source,
        "fetched": fetched,
        "onto": at.onto,
        "base": at.base,
        "head": at.head,
        "github": github(&at),
        "files": files.len(),
        "added": added,
        "deleted": deleted,
        "binary": files.iter().filter(|file| file.counts.is_none()).count(),
    })
}

/// `task`, task `id`'s detail, with its `diff`, which the endpoint and `priory task --json` both
/// show. Read after the detail's snapshot, since git reads no state.
pub fn attach(
    db: &Connection,
    home: &Path,
    id: i64,
    task: Option<Value>,
) -> rusqlite::Result<Option<Value>> {
    let Some(mut task) = task else {
        return Ok(None);
    };
    task["diff"] = match locate(db, home, id)? {
        Some(located) => totals(located),
        None => Value::Null,
    };
    Ok(Some(task))
}

/// A read the client asked for that cannot be answered: its status and why.
pub type Refused = (u16, String);

/// The pair of commits a read names, both or neither, each a full sha fetched from GitHub.
fn named_pair(
    at: &At,
    base: Option<&str>,
    head: Option<&str>,
) -> Result<(String, String), Refused> {
    match (base, head) {
        (None, None) => Ok((at.base.clone(), at.head.clone())),
        (Some(base), Some(head)) => {
            for (name, sha) in [("base", base), ("head", head)] {
                let full = (sha.len() == 40 || sha.len() == 64)
                    && sha
                        .bytes()
                        .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'));
                if !full {
                    return Err((400, format!("{name} is not a full commit sha")));
                }
                // The current pair was just read from the refs; another pair is checked.
                let current = sha == at.base || sha == at.head;
                if !current && runtime::commit_of(&at.git_dir, sha).as_deref() != Some(sha) {
                    return Err((404, format!("no commit {sha} was fetched from GitHub")));
                }
            }
            Ok((base.to_owned(), head.to_owned()))
        }
        _ => Err((400, "name both base and head, or neither".to_owned())),
    }
}

fn file_json(file: &parse::File) -> Value {
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    json!({
        "path": text(&file.path),
        "old_path": file.old_path.as_deref().map(text),
        "readable": file.name().is_some(),
        "status": file.status,
        "similarity": file.score,
        "old_mode": file.old_mode,
        "new_mode": file.new_mode,
        "old_blob": file.old_blob,
        "new_blob": file.new_blob,
        "added": file.counts.map(|(added, _)| added),
        "deleted": file.counts.map(|(_, deleted)| deleted),
        "binary": file.counts.is_none(),
    })
}

/// A located diff with its commits read, under a reader that `READ_WAIT` waits for.
fn read_now(located: Result<Located, Missing>) -> Result<(Reader, At), Missing> {
    let at = read_at(&located?, READ_WAIT)?;
    Ok((reader(READ_WAIT)?, at))
}

/// `GET /api/tasks/{id}/files`: the first `FILES` files of the diff at its current commits, or at
/// `base` and `head`.
pub fn files(
    located: Result<Located, Missing>,
    base: Option<&str>,
    head: Option<&str>,
) -> Result<Value, Refused> {
    let (_reader, at) = match read_now(located) {
        Ok(read) => read,
        Err(why) => return Ok(missing(why)),
    };
    let (base, head) = named_pair(&at, base, head)?;
    let files = match listed(&at.git_dir, &base, &head) {
        Ok(files) => files,
        Err(why) => return Ok(missing(why)),
    };
    let (source, fetched) = source(&at);
    Ok(json!({
        "state": "ready",
        "source": source,
        "fetched": fetched,
        "onto": at.onto,
        "base": base,
        "head": head,
        "github": github(&at),
        "total": files.len(),
        "cut": files.len() > FILES,
        "files": files.iter().take(FILES).map(file_json).collect::<Vec<_>>(),
    }))
}

/// What a read of one file's hunks asks for.
pub struct Asked<'a> {
    pub path: &'a str,
    pub base: &'a str,
    pub head: &'a str,
    /// The first line to return, counted over the file's hunks from 0.
    pub from: usize,
}

/// `GET /api/tasks/{id}/diff`: one file's hunks between `base` and `head`, from line `from`, at
/// most `LINES` lines and `BYTES` bytes of text. The path must be one the pair's file list names.
pub fn hunks(located: Result<Located, Missing>, asked: &Asked) -> Result<Value, Refused> {
    let (_reader, at) = match read_now(located) {
        Ok(read) => read,
        Err(why) => return Ok(missing(why)),
    };
    let (base, head) = named_pair(&at, Some(asked.base), Some(asked.head))?;
    let files = listed(&at.git_dir, &base, &head).map_err(|why| (500, why.reason))?;
    let Some(file) = files.iter().find(|file| file.name() == Some(asked.path)) else {
        return Err((
            404,
            format!("{} is not a file this diff changes", asked.path),
        ));
    };
    let mut shown = file_json(file);
    shown["state"] = json!("ready");
    shown["base"] = json!(base);
    shown["head"] = json!(head);
    let sizes = [&file.old_blob, &file.new_blob]
        .into_iter()
        .filter(|blob| blob.bytes().any(|byte| byte != b'0'))
        .map(|blob| runtime::blob_size(&at.git_dir, blob).unwrap_or(0));
    let too_large = sizes.into_iter().any(|size| size > BLOB);
    let mut paths = vec![file.path.as_slice()];
    paths.extend(file.old_path.as_deref());
    // A file git counts as binary has no lines to show.
    let output = match (too_large, file.counts) {
        (true, _) => None,
        (false, None) => Some(Vec::new()),
        (false, Some(_)) => {
            // Per file: one file's failure leaves the others of the pair readable.
            let named = String::from_utf8_lossy(&file.path);
            let key = (
                at.git_dir.clone(),
                "patch",
                base.clone(),
                format!("{head}:{named}"),
            );
            let read = kept(
                &Mutex::new(Kept::new()),
                key,
                |_| 0,
                || runtime::diff_patch(&at.git_dir, &base, &head, &paths, PATCHED).map_err(failed),
            );
            read.map_err(|why| (500, why.reason))?
        }
    };
    shown["too_large"] = json!(output.is_none());
    let window = parse::Window {
        from: asked.from,
        lines: LINES,
        bytes: BYTES,
    };
    let page = match output {
        Some(output) => parse::page(&output, &file.sections(), window)
            .map_err(|why| (500, unparsed(why).reason))?,
        None => parse::Page::default(),
    };
    shown["binary"] = json!(file.counts.is_none() || page.binary);
    shown["hunks"] = page.hunks.iter().map(hunk_json).collect();
    shown["cut"] = json!(page.next.is_some());
    shown["next"] = json!(page.next);
    Ok(shown)
}

/// The hunks of each of `paths` between `base` and `head`, read with one git call, by path. A path
/// the diff does not change, or changes as a binary file, has no entry.
pub fn shown(
    located: Result<Located, Missing>,
    base: &str,
    head: &str,
    paths: &[&str],
) -> Result<std::collections::BTreeMap<String, Value>, Refused> {
    let (_reader, at) = read_now(located).map_err(|why| (503, why.reason))?;
    let (base, head) = named_pair(&at, Some(base), Some(head))?;
    let files = listed(&at.git_dir, &base, &head).map_err(|why| (500, why.reason))?;
    let wanted: Vec<&parse::File> = files
        .iter()
        .filter(|file| {
            file.counts.is_some() && file.name().is_some_and(|name| paths.contains(&name))
        })
        .collect();
    let mut shown = std::collections::BTreeMap::new();
    if wanted.is_empty() {
        return Ok(shown);
    }
    let mut specs = Vec::new();
    for file in &wanted {
        specs.push(file.path.as_slice());
        specs.extend(file.old_path.as_deref());
    }
    let output = runtime::diff_patch(&at.git_dir, &base, &head, &specs, LISTED)
        .map_err(|why| (500, failed(why).reason))?
        .ok_or_else(|| {
            (
                500,
                format!("git printed over {} MB of patches", LISTED >> 20),
            )
        })?;
    let window = parse::Window {
        from: 0,
        lines: usize::MAX,
        bytes: usize::MAX,
    };
    for file in wanted {
        let page = parse::page(&output, &file.sections(), window)
            .map_err(|why| (500, unparsed(why).reason))?;
        let name = file.name().unwrap_or_default().to_owned();
        shown.insert(name, page.hunks.iter().map(hunk_json).collect());
    }
    Ok(shown)
}

fn hunk_json(hunk: &parse::Hunk) -> Value {
    let lines: Vec<Value> = hunk
        .lines
        .iter()
        .map(|line| {
            json!({
                "kind": line.kind.name(),
                "old": line.old,
                "new": line.new,
                "text": line.text,
                "clipped": line.clipped,
                "no_newline": line.no_newline,
            })
        })
        .collect();
    json!({
        "old_start": hunk.old_start,
        "old_lines": hunk.old_lines,
        "new_start": hunk.new_start,
        "new_lines": hunk.new_lines,
        "header": hunk.header,
        "lines": lines,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn while_github_is_away_a_pinned_pull_request_fetches_nothing() {
        let home = std::env::temp_dir().join(format!("priory-away-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE tasks (id INTEGER, repo TEXT, worktree TEXT);
             CREATE TABLE pull_requests (task INTEGER, state TEXT);",
        )
        .unwrap();
        let away = Pull {
            repo: "owner/repo",
            number: 12,
            onto: "main",
            merged: false,
            branch: None,
            head: None,
            base: None,
            away: true,
        };
        let pinned = fetched::Pinned {
            at: 0,
            onto: "main".to_owned(),
            tip: "t".to_owned(),
            head: "h".to_owned(),
            source: "pull_request".to_owned(),
            pull: Some(12),
            known: None,
        };
        let record = fetched::Record {
            pinned: Some(pinned),
            problem: None,
        };
        fetched::write(
            &locate_pull_request(&db, &home, &away).unwrap().wanted,
            &record,
        );

        let frozen = |pull: &Pull| match locate_pull_request(&db, &home, pull).unwrap().wanted.names
        {
            fetched::Names::Pull { merged, .. } => merged,
            fetched::Names::Branch { .. } => unreachable!("a pull request's names"),
        };

        assert!(frozen(&away), "the pin shows and no fetch is due");
        assert!(
            !frozen(&Pull {
                away: false,
                ..away
            }),
            "GitHub answers: a fetch may run"
        );
        let _ = std::fs::remove_dir_all(&home);
    }
}
