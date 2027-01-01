//! Cloud runs: a step whose agent has `harness = "claude-cloud"` runs in a Claude cloud session.
//! The session reports by pushing its own branch with the run's trailer, which the daemon finds on
//! `origin`.

mod branches;

use crate::trace::Trace;
use branches::{Known, On};
use priory_factory::factory::{Agent, Factory, Harness, Step};
use priory_runtime::cloud::{NotStarted, NotTaken, Pushed, Start, Started};
use priory_runtime::{cloud, runtime};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::json;
use std::cell::Cell;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

type Error = Box<dyn std::error::Error>;

/// The harness name a cloud run records.
pub(crate) const HARNESS: &str = "claude-cloud";
/// How long a cloud step waits for its branch when it sets no `timeout`.
const DEADLINE: Duration = Duration::from_secs(2 * 60 * 60);
/// How often the daemon asks `origin` for a live cloud run's branch.
const POLL: Duration = Duration::from_secs(60);
/// How soon it asks again: for a push it saw once, and past the deadline after an error.
const SOON: Duration = Duration::from_secs(15);
/// How long a task waits after its first failing start; each further one in a row doubles it.
const BACKOFF: i64 = 60;
/// The longest such wait.
const BACKOFF_MAX: i64 = 30 * 60;

/// The run whose session a thread starts. One at a time: a repository has one folder for them.
static STARTING: Mutex<Option<(i64, Starting)>> = Mutex::new(None);

/// How a start ended, with what `left_on_origin` says when its run ended first.
type Starting = Receiver<(Result<Started, NotStarted>, Option<String>)>;

/// How many times in a row a task's checks before a cloud start may run out of time.
const SLOW_TRIES: u32 = 5;

/// Each task whose checks before a cloud start ran out of time: when the next try may start, and
/// how many timeouts in a row it had.
// shortcut: a restart forgets the count, as it does a put-off fetch's; move it to the state file if
// a daemon restarts more often than the waits pass.
static SLOW: Mutex<BTreeMap<i64, (Instant, u32)>> = Mutex::new(BTreeMap::new());

/// How many polls' threads run.
static POLLS: AtomicUsize = AtomicUsize::new(0);

/// Whether the rest of the log may withdraw a live run, so no thread may act on one.
static HELD: AtomicBool = AtomicBool::new(false);

/// Each message on its way to a cloud session: the outbox rows it carries, the session, and how the
/// send ended.
static SENDS: Mutex<Vec<(Vec<i64>, String, Sending)>> = Mutex::new(Vec::new());

/// How a send ended.
type Sending = Receiver<Result<(), String>>;

/// The task whose cloud branches a thread sweeps, the last cloud run it looked after, and what the
/// sweep did. One at a time.
static SWEEPING: Mutex<Option<(i64, i64, Sweeping)>> = Mutex::new(None);

/// What a sweep did.
type Sweeping = Receiver<Result<cloud::Swept, String>>;

/// Each task whose last sweep failed: how many sweeps in a row failed, and when the next may start.
/// A restart sweeps them at once.
static RETRIES: Mutex<BTreeMap<i64, (u32, Instant)>> = Mutex::new(BTreeMap::new());

/// The wait after a task's first failed sweep, doubled after each further one up to `RETRY_MOST`.
const RETRY: Duration = Duration::from_secs(60);
const RETRY_MOST: Duration = Duration::from_secs(3600);

/// What the daemon knows of each live cloud run past what the state holds.
static WATCHED: Mutex<BTreeMap<i64, Watch>> = Mutex::new(BTreeMap::new());

// shortcut: polls live in memory, so a restart polls every live cloud run at once; fine at a
// handful of runs, move to the state file if a factory runs many.
#[derive(Default)]
struct Watch {
    polled: Option<Instant>,
    polling: Option<Receiver<Looked>>,
    /// When its first poll past the deadline started.
    late: Option<Instant>,
    /// The last poll, past the deadline, found no push.
    absent: bool,
    /// The commit the last poll that found a push saw, taken once a second poll sees it too.
    seen: Option<String>,
    /// Why the last poll took no push.
    trouble: Option<String>,
    /// What the CLI said when it uploaded the clone.
    upload: Option<String>,
    /// The poll under way started after the session reported its result, so it sees the push the
    /// session made before.
    reported: bool,
    /// What the polls learned of the `claude/` tips, before the run had a recorded branch.
    known: Known,
}

/// What a poll found on `origin`.
enum Found {
    /// No push, or the commit the session started at.
    Nothing,
    /// A push that no earlier poll saw.
    Seen(String),
    /// A push that the poll took.
    Taken(Pushed),
}

/// What a poll found, and on which branch.
struct Looked {
    on: Option<On>,
    found: Result<Found, NotTaken>,
    /// The branches since the start with no commit of the run's trailer.
    unmarked: Vec<String>,
    /// What a search learned, which the next search reuses.
    known: Option<Known>,
}

impl Looked {
    fn failed(reason: String) -> Self {
        Looked {
            on: None,
            found: Err(NotTaken::Later(reason)),
            unmarked: Vec::new(),
            known: None,
        }
    }
}

/// Where a poll looks for a run's push.
enum Target {
    /// The branch it took a commit of before.
    Pushed(String),
    /// Any `claude/` branch with a commit of the run's token, or the name `legacy` gave.
    Unknown {
        token: String,
        legacy: String,
        known: Known,
    },
}

/// Whether `agent` starts its steps in a cloud session. A run says itself whether it is one.
pub(crate) fn is_cloud(agent: &Agent) -> bool {
    matches!(agent.harness, Harness::ClaudeCloud)
}

/// Whether run `run` is a cloud run, whatever its agent's harness is now.
pub(crate) fn is_cloud_run(tx: &Transaction, run: i64) -> rusqlite::Result<bool> {
    tx.query_row(
        "SELECT harness IS ?2 FROM runs WHERE id = ?1",
        params![run, HARNESS],
        |row| row.get(0),
    )
}

/// What cancelling `task` leaves in the cloud, if it has a live cloud run.
pub(crate) fn left(tx: &Transaction, task: i64) -> rusqlite::Result<Option<String>> {
    tx.query_row(
        "SELECT thread FROM runs WHERE task = ?1 AND ended IS NULL AND harness = ?2",
        params![task, HARNESS],
        |row| {
            Ok(match row.get::<_, Option<String>>(0)? {
                Some(cloud) => format!("its cloud session still runs: {}", link(&cloud)),
                None => MAY_START.to_owned(),
            })
        },
    )
    .optional()
}

/// What a cancel during a start says, until the start ends.
const MAY_START: &str = "its cloud session may still start: look for it at https://claude.ai/code";

fn link(cloud: &str) -> String {
    format!("https://claude.ai/code/{cloud}")
}

/// A cloud run whose start made no session: its step has a result and it has no session id.
const REFUSED: &str = "harness = 'claude-cloud' AND thread IS NULL AND ended IS NOT NULL
  AND EXISTS (SELECT 1 FROM results WHERE results.run = runs.id)";

/// Why `task` may start no further cloud session, once it started as many as a task may.
pub(crate) fn spent(
    db: &Connection,
    factory: &Factory,
    task: i64,
) -> rusqlite::Result<Option<String>> {
    let started: u32 = db.query_row(
        &format!(
            "SELECT count(DISTINCT coalesce(thread, id)) FROM runs WHERE task = ?1 AND harness = ?2
             AND NOT ({REFUSED}) AND ended_as IS NOT 'denied'"
        ),
        params![task, HARNESS],
        |row| row.get(0),
    )?;
    let max = factory.cloud_sessions();
    Ok((started >= max).then(|| {
        format!(
            "the task started {started} of at most {max} cloud sessions: raise `[cloud] sessions` in factory.toml, then resume the task"
        )
    }))
}

/// The cloud session a new run of `agent` at `step` of `task` reuses: the session of the task's last
/// run, while the task's pull request is open and that last run was a cloud run of the same step and
/// agent whose push or result ended its step. Feedback on the pull request so goes to the session
/// that wrote it, and the new run's grant binds that session again. Before a pull request, a step
/// run again, as a person's answer or a revive brings it, starts a new session.
pub(crate) fn reused(
    db: &Connection,
    task: i64,
    step: &str,
    agent: &str,
) -> rusqlite::Result<Option<String>> {
    if crate::tools::open_pull_request(db, task, None)?.is_err() {
        return Ok(None);
    }
    db.query_row(
        "SELECT runs.thread FROM runs
         WHERE runs.id = (SELECT max(id) FROM runs WHERE task = ?1)
           AND runs.harness = ?4 AND runs.thread IS NOT NULL AND runs.ended IS NOT NULL
           AND runs.step = ?2 AND runs.agent = ?3
           AND EXISTS (SELECT 1 FROM results WHERE results.run = runs.id
             AND results.outcome IS NOT 'failed')",
        params![task, step, agent, HARNESS],
        |row| row.get(0),
    )
    .optional()
}

/// Holds back `task`'s next try to start a cloud run, since git ran out of time on its worktree, as
/// `reason` says: a minute, twice as long after each next timeout. Says why a person must look once
/// it has `SLOW_TRIES` of them.
pub(crate) fn slow(task: i64, reason: &str) -> Result<(), String> {
    let mut slow = SLOW.lock().expect("no insert panics");
    let tries = slow.remove(&task).map_or(0, |(_, tries)| tries) + 1;
    if tries >= SLOW_TRIES {
        return Err(format!(
            "git was too slow to check the worktree before a cloud start, {tries} times in a row: {reason}. Check the disk and the worktree, then resume the task"
        ));
    }
    let wait = Duration::from_secs(BACKOFF.unsigned_abs()) * (1 << (tries - 1));
    slow.insert(task, (priory_runtime::clock::instant() + wait, tries));
    Ok(())
}

/// Forgets the timeouts of `task`: its checks ended in time.
pub(crate) fn checked(task: i64) {
    SLOW.lock().expect("no insert panics").remove(&task);
}

/// Why a task cannot start a cloud run now.
pub(crate) fn waits(
    db: &Connection,
    factory: &Factory,
    task: i64,
) -> rusqlite::Result<Option<String>> {
    let (failed, since): (u32, Option<i64>) = db.query_row(
        &format!(
            "SELECT count(*), unixepoch('now') - unixepoch(max(ended)) FROM runs
             WHERE task = ?1 AND {REFUSED} AND id > coalesce(
               (SELECT max(id) FROM runs WHERE task = ?1 AND thread IS NOT NULL AND harness = '{HARNESS}'), 0)"
        ),
        [task],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let wait = match failed {
        0 => 0,
        _ => (BACKOFF << (failed - 1).min(10)).min(BACKOFF_MAX),
    };
    if let Some(left) = since.map(|since| wait - since).filter(|left| *left > 0) {
        return Ok(Some(format!(
            "waits to start a cloud session again: {failed} starts in a row failed, so the next one is in {left}s"
        )));
    }
    let slow = SLOW.lock().expect("no insert panics").get(&task).copied();
    if let Some((again, tries)) = slow
        && again > priory_runtime::clock::instant()
    {
        return Ok(Some(format!(
            "waits to check its worktree again: git was too slow {tries} of {SLOW_TRIES} times"
        )));
    }
    let mut live: u32 = db.query_row(
        "SELECT count(*) FROM runs WHERE ended IS NULL AND harness = ?1",
        [HARNESS],
        |row| row.get(0),
    )?;
    // A start whose worktree a thread makes counts as its cloud run will.
    let mut starts = db.prepare(&format!(
        "SELECT agent FROM starts WHERE task != ?1 AND {}",
        crate::state::LIVE_START
    ))?;
    for agent in starts.query_map([task], |row| row.get::<_, String>(0))? {
        let agent = agent?;
        live += u32::from(
            factory
                .agents
                .get(&agent)
                .is_some_and(|a| is_cloud(&a.value)),
        );
    }
    let max = factory.cloud_max();
    if live >= max {
        return Ok(Some(format!(
            "waits for a cloud run to end: {live} of at most {max} run"
        )));
    }
    let starting = STARTING
        .lock()
        .expect("no start panics while it holds the lock");
    Ok(starting
        .is_some()
        .then(|| "waits for another cloud session to start".to_owned()))
}

/// The tmux session that runs `claude --cloud` for `task`, for the few seconds it takes.
pub(crate) fn tmux(task: i64) -> String {
    format!("priory-cloud-{task}")
}

/// The token of the run with harness session `session`, which its pushed commits carry.
fn token(session: &str) -> &str {
    &session[..session.len().min(8)]
}

/// The branch that prompts before `Priory-Run` told the session of `task`'s run with harness
/// session `session` to push to. A run started before still pushes there.
fn legacy(task: i64, session: &str) -> String {
    format!("{LEGACY}{task}-{}", token(session))
}

/// What the branches of `legacy` start with, before the task.
const LEGACY: &str = "claude/priory-";

/// The rules that replace the `result` tool's line. Without the gateway a cloud session cannot
/// reach Priory, so its push is its whole report. They name no branch: the session has its own.
fn rules(token: &str, gateway: bool) -> String {
    let (run, done) = (cloud::RUN, cloud::DONE);
    let push = format!(
        "When you are done, commit your work and push it to the `claude/` branch this session was given, and to no other branch. \
         Every commit you push carries the trailer `{run}: {token}`, which tells Priory the branch is this run's. \
         Whoever makes a commit adds it, a worker you start too, so pass this rule on. \
         Start the last commit message with one line that says what changed, and make that commit with \
         `git commit --trailer '{run}: {token}' --trailer '{done}: pushed'`: Priory ends this step on the first pushed commit that has \
         both trailers. You may push work in progress before, with `git commit --trailer '{run}: {token}'`. \
         Add new commits on top of a pushed one: never amend or force-push it. \
         Do not open a pull request: Priory opens it after a person reviews the branch."
    );
    match gateway {
        false => format!(
            "{push} Nobody answers questions during this session. If you need a decision, write it in the last \
             commit message under `Questions:` and push anyway."
        ),
        true => format!(
            "{push} Then call the `result` tool of the `priory` MCP server with the step's outcome, and end your turn. \
             To ask a person a decision, call its `ask` tool and end your turn; to wait for an event, call `wait` and end \
             your turn. Priory sends the answer or the event as your next message. Never write the server's \
             token in a file, a commit or a message: a push that holds it fails the step."
        ),
    }
}

/// How long a cloud run of `step` may take: its `timeout`, 2 hours when unset.
pub(crate) fn deadline(step: &Step) -> Duration {
    step.timeout.unwrap_or(DEADLINE)
}

/// How long a cloud run of `step` may stay live: its deadline, the grace as long again that a
/// poll after it may take, and one poll more.
pub(crate) fn lifetime(step: &Step) -> Duration {
    2 * deadline(step) + POLL
}

/// `text` without the first whole lines that are `part`: a person's later words may quote it.
pub(crate) fn without(text: &str, part: &str) -> String {
    let found = text.match_indices(part).find(|(at, _)| {
        let after = &text[at + part.len()..];
        (*at == 0 || text[..*at].ends_with('\n')) && (after.is_empty() || after.starts_with('\n'))
    });
    match found {
        Some((at, _)) if !part.is_empty() => {
            let after = &text[at + part.len()..];
            let after = after.strip_prefix('\n').unwrap_or(after);
            format!("{}{after}", &text[..at]).trim().to_owned()
        }
        _ => text.trim().to_owned(),
    }
}

/// `text` without each line that tells how to end `step`, which every queued prompt may carry.
fn unended(text: &str, step: &Step) -> String {
    let ending = crate::tools::ending(step);
    let kept: Vec<_> = text.lines().filter(|line| *line != ending).collect();
    kept.join("\n").trim().to_owned()
}

/// The step's entry prompt, without how to end a step with the `result` tool.
fn entry(tx: &Transaction, task: i64, step: &Step) -> rusqlite::Result<String> {
    let prompt = crate::tools::entry_prompt(tx, task, step)?;
    Ok(unended(&prompt, step))
}

/// Starts the cloud session of the recorded run `run` on a thread, with the agent's prompt, which
/// `start` holds, the step's, the task's event, what is queued for the task and the push rules.
/// `screen` says first, on that thread, why nothing may be pushed.
#[allow(clippy::too_many_arguments)]
pub(crate) fn dispatch(
    db: &mut Connection,
    step: &Step,
    run: i64,
    task: i64,
    session: &str,
    mut start: Start,
    gateway: bool,
    screen: impl FnOnce() -> Result<(), String> + Send + 'static,
) -> Result<(), Error> {
    let mut queued = Vec::new();
    while let Some(text) = crate::state::claim(db, run)? {
        queued.push(text);
    }
    let tx = db.transaction()?;
    tx.execute(
        "INSERT OR REPLACE INTO cloud_heads (run, head) VALUES (?1, ?2)",
        params![run, start.head],
    )?;
    let entry = entry(&tx, task, step)?;
    let source = crate::state::source(&tx, task)?;
    let own: Option<String> = match &start.session {
        Some(cloud) => tx
            .query_row(
                "SELECT branch FROM cloud_pushed_branches JOIN runs ON runs.id = cloud_pushed_branches.run
                 WHERE runs.thread = ?1 ORDER BY runs.id DESC LIMIT 1",
                [cloud],
                |row| row.get(0),
            )
            .optional()?,
        None => None,
    };
    let queued = queued.join("\n");
    crate::news::hold_back(&tx, task, run)?;
    tx.commit()?;
    let queued = unended(&crate::news::untold(&queued), step);
    // A cloud session cannot send the classes the rule asks for.
    let queued: Vec<_> = queued
        .lines()
        .filter(|line| *line != crate::triage::RULE)
        .collect();
    let queued = queued.join("\n");
    let queued = without(&without(&queued, &entry), source.trim());
    // A reused session knows the agent's prompt and the task's event already.
    let (agent, source, again) = match start.session {
        Some(_) => (
            "",
            "",
            format!(
                "Priory has {} at {} on origin. Fetch it and build on it: `git fetch origin {0}` then `git checkout --detach FETCH_HEAD`.{}",
                start.branch,
                start.head,
                own.map(|own| format!(
                    " Your branch `{own}` may hold commits that Priory did not take. If a push to it is refused, merge it first, `git fetch origin {own}` then `git merge FETCH_HEAD`, then make your last commit with both trailers and push again: never force-push."
                ))
                .unwrap_or_default()
            ),
        ),
        None => (start.prompt.trim(), source.trim(), String::new()),
    };
    start.prompt = [
        agent,
        &entry,
        source,
        &queued,
        &again,
        &rules(token(session), gateway),
    ]
    .into_iter()
    .filter(|part| !part.is_empty())
    .collect::<Vec<_>>()
    .join("\n\n");
    let (sender, receiver) = channel();
    *STARTING.lock().expect("no start panics") = Some((run, receiver));
    let patience = Cell::new(runtime::command_timeout());
    priory_runtime::clock::spawn(move || {
        let started = screen().map_err(NotStarted::Denied).and_then(|()| {
            cloud::start(&start, || {
                patient(&patience, || unheld(&HELD, || still_live(run)))
            })
        });
        let none = matches!(started, Err(NotStarted::Refused(_) | NotStarted::Denied(_)));
        let left = (none && !still_live(run).unwrap_or(true)).then(|| left_on_origin(&start));
        let _ = sender.send((started, left));
    });
    Ok(())
}

/// What `live` says. An error is asked again each second while `patience` lasts, which the checks of
/// one start share: a state file that is busy or being migrated must not fail the step.
fn patient(
    patience: &Cell<Duration>,
    live: impl Fn() -> Result<bool, String>,
) -> Result<bool, String> {
    loop {
        let began = priory_runtime::clock::stopwatch();
        let said = live();
        if said.is_ok() {
            return said;
        }
        // A read of a busy state file waits too.
        let left = patience.get().saturating_sub(began.elapsed());
        let pause = left.min(Duration::from_secs(1));
        std::thread::sleep(pause);
        patience.set(left - pause);
        if patience.get().is_zero() {
            return said;
        }
    }
}

/// Whether a start that made no session left the task's branch on `origin`, for a person to delete.
fn left_on_origin(start: &Start) -> String {
    let branch = &start.branch;
    match cloud::on_origin(&start.home, &start.repo, branch) {
        Ok(true) => format!(", and origin has its branch {branch}"),
        Ok(false) => String::new(),
        Err(error) => format!(", and Priory could not see whether origin has {branch}: {error}"),
    }
}

/// Stores what the start under way gave once it ended.
fn collect(db: &mut Connection, trace: &Trace, kit: crate::kit::Current<'_>) -> Result<(), Error> {
    let (run, (started, on_origin)) = {
        let mut starting = STARTING.lock().expect("no start panics");
        let Some((run, receiver)) = starting.as_ref() else {
            return Ok(());
        };
        let started = match receiver.try_recv() {
            Ok(started) => started,
            Err(TryRecvError::Empty) => return Ok(()),
            Err(TryRecvError::Disconnected) => {
                let stopped = NotStarted::Uncertain("its thread stopped".into());
                (Err(stopped), None)
            }
        };
        let run = *run;
        *starting = None;
        (run, started)
    };
    let live = db
        .query_row(
            "SELECT runs.task, runs.session, tasks.workflow, runs.step FROM runs
             JOIN tasks ON tasks.id = runs.task WHERE runs.id = ?1 AND runs.ended IS NULL",
            [run],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                ))
            },
        )
        .optional()?;
    let Some((task, session, workflow, step)) = live else {
        let none = matches!(started, Err(NotStarted::Refused(_) | NotStarted::Denied(_)));
        let left = match started {
            Ok(started) => format!("its cloud session still runs: {}", link(&started.id)),
            Err(NotStarted::Uncertain(reason)) => format!(
                "it may have started a cloud session: {reason}. Look for it at https://claude.ai/code"
            ),
            Err(NotStarted::Refused(_) | NotStarted::Denied(_)) => {
                // Its run ended after the thread looked: the look is off the tick, so there is none.
                let on_origin = on_origin.unwrap_or_else(|| {
                    ", and Priory did not look whether origin has its branch".to_owned()
                });
                format!("no cloud session started{on_origin}")
            }
        };
        db.execute(
            "UPDATE tasks SET reason = CASE WHEN instr(reason, ?3) THEN replace(reason, ?3, ?2)
               ELSE coalesce(reason || '; ', '') || ?2 END
             WHERE id = (SELECT task FROM runs WHERE id = ?1) AND state = 'dropped'",
            params![run, left, MAY_START],
        )?;
        // Logged once the reason is stored, so a reader of the log finds the task's reason final.
        if none {
            eprintln!("priory daemon: cloud run {run} ended before its session started");
        }
        eprintln!("priory daemon: cloud run {run} ended during its start: {left}");
        return Ok(());
    };
    match started {
        Ok(started) => {
            let tx = db.transaction()?;
            tx.execute(
                "UPDATE runs SET thread = ?2,
                 session_started = strftime('%Y-%m-%dT%H:%M:%fZ', 'now') WHERE id = ?1",
                params![run, started.id],
            )?;
            if let Some(step) = step_of(trace, &workflow, &step) {
                let seconds = lifetime(step).as_secs();
                crate::grant::make(&tx, trace, run, task, &started.id, seconds)?;
            }
            tx.commit()?;
            db.execute(
                "UPDATE outbox SET state = 'confirmed', confirmed = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
                 WHERE run = ?1 AND state = 'attempted'",
                [run],
            )?;
            if let Some(upload) = started.upload {
                eprintln!(
                    "priory daemon: cloud run {run} started from an uploaded copy of the task's branch: {upload}"
                );
                let mut watched = WATCHED.lock().expect("no poll panics");
                watched.entry(run).or_default().upload = Some(upload);
            }
        }
        Err(NotStarted::Uncertain(reason)) => {
            let reason = format!(
                "cloud run {run} may have started a cloud session: {reason}. Look for it at https://claude.ai/code before you resume the task"
            );
            crate::state::block(db, trace, task, "uncertain", &reason)?;
        }
        Err(NotStarted::Denied(reason)) => {
            give_back(db, run, task, step_of(trace, &workflow, &step))?;
            crate::state::block(db, trace, task, "denied", &reason)?;
        }
        Err(NotStarted::Refused(reason)) => {
            let step = step_of(trace, &workflow, &step);
            let summary = format!("the cloud session did not start: {reason}");
            fail(db, trace, kit, run, task, &session, step, &summary)?;
        }
    }
    Ok(())
}

fn step_of<'f>(trace: &Trace<'f>, workflow: &str, step: &str) -> Option<&'f Step> {
    let workflow = trace.factory.workflows.get(workflow)?;
    workflow.value.step(step)
}

/// Ends run `run` as `failed`, with what it claimed queued again for the task's next step.
#[allow(clippy::too_many_arguments)]
fn fail(
    db: &mut Connection,
    trace: &Trace,
    kit: crate::kit::Current<'_>,
    run: i64,
    task: i64,
    session: &str,
    step: Option<&Step>,
    summary: &str,
) -> Result<(), Error> {
    give_back(db, run, task, step)?;
    end(
        db,
        trace,
        kit,
        task,
        session,
        arguments("failed", summary, None),
    )
}

/// Queues again what run `run` claimed, without the step's own prompt. The task's event goes back
/// to unread, so the next start adds it.
fn give_back(
    db: &mut Connection,
    run: i64,
    task: i64,
    step: Option<&Step>,
) -> rusqlite::Result<()> {
    let tx = db.transaction()?;
    let entry = match step {
        Some(step) => entry(&tx, task, step)?,
        None => String::new(),
    };
    let source = crate::state::source(&tx, task)?;
    tx.execute(
        "UPDATE inbox SET outbox = NULL WHERE id = (SELECT source FROM tasks WHERE id = ?1)
         AND outbox IN (SELECT id FROM outbox WHERE run = ?2)",
        params![task, run],
    )?;
    let claimed: Vec<(i64, String)> = tx
        .prepare(
            "SELECT id, text FROM outbox WHERE run = ?1
             AND state IN ('attempted', 'uncertain', 'confirmed') ORDER BY id",
        )?
        .query_map([run], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (id, text) in claimed {
        // The daemon's own notices name the ended run's token: the next run gets new ones.
        let notice = [NUDGE, TRAILER_ASK]
            .iter()
            .any(|start| text.starts_with(start));
        let text = match step {
            _ if notice => String::new(),
            Some(step) => unended(&text, step),
            None => text,
        };
        let text = without(&without(&text, &entry), source.trim());
        if text.is_empty() {
            tx.execute("UPDATE inbox SET outbox = NULL WHERE outbox = ?1", [id])?;
            tx.execute(
                "UPDATE subscription_deliveries SET outbox = NULL WHERE outbox = ?1",
                [id],
            )?;
            tx.execute("DELETE FROM outbox WHERE id = ?1", [id])?;
        } else {
            tx.execute(
                "UPDATE outbox SET state = 'queued', run = NULL, attempted = NULL, confirmed = NULL,
                 text = ?2
                 WHERE id = ?1",
                params![id, text],
            )?;
        }
    }
    tx.commit()
}

/// A live cloud run, as the tick reads it.
struct Live {
    id: i64,
    task: i64,
    session: String,
    cloud: Option<String>,
    worktree: String,
    branch: String,
    head: String,
    workflow: String,
    step: String,
    age: i64,
    /// Whether it has a grant at the gateway.
    granted: bool,
    /// The subject of the commit its session pushed without saying it is done, which `head` is.
    wip: Option<String>,
    /// Whether it started before the done trailer, so its first push ends it.
    first: bool,
    /// The branch its session pushed to, once a poll took a commit of it.
    pushed: Option<String>,
}

/// Ends each live cloud run whose branch is on `origin` as `pushed`, and each past its step's
/// `timeout` as `failed`. A run with no cloud session id and no start under way may or may not have
/// started one, so its task blocks for a person.
pub(crate) fn tick(
    db: &mut Connection,
    trace: &Trace,
    kit: crate::kit::Current<'_>,
) -> Result<(), Error> {
    collect(db, trace, kit)?;
    sent(db)?;
    crate::grant::apply(db, trace, kit)?;
    crate::grant::wake(db, &crate::secrets::daemon_env(trace.factory))?;
    sweep(db)?;
    let starting = STARTING
        .lock()
        .expect("no start panics")
        .as_ref()
        .map(|(run, _)| *run);
    let live: Vec<Live> = db
        .prepare(
            "SELECT runs.id, runs.task, runs.session, runs.thread, coalesce(tasks.worktree, ''),
             coalesce(tasks.branch, ''), coalesce((SELECT head FROM cloud_heads WHERE run = runs.id), ''), tasks.workflow, runs.step,
             unixepoch('now') - unixepoch(runs.started),
             EXISTS (SELECT 1 FROM run_grants WHERE run = runs.id),
             (SELECT subject FROM cloud_wips WHERE run = runs.id),
             EXISTS (SELECT 1 FROM cloud_firsts WHERE run = runs.id),
             (SELECT branch FROM cloud_pushed_branches WHERE run = runs.id)
             FROM runs JOIN tasks ON tasks.id = runs.task
             WHERE runs.ended IS NULL AND runs.harness = 'claude-cloud' ORDER BY runs.id",
        )?
        .query_map([], |row| {
            Ok(Live {
                id: row.get(0)?,
                task: row.get(1)?,
                session: row.get(2)?,
                cloud: row.get(3)?,
                worktree: row.get(4)?,
                branch: row.get(5)?,
                head: row.get(6)?,
                workflow: row.get(7)?,
                step: row.get(8)?,
                age: row.get(9)?,
                granted: row.get(10)?,
                wip: row.get(11)?,
                first: row.get(12)?,
                pushed: row.get(13)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    WATCHED
        .lock()
        .expect("no poll panics")
        .retain(|id, _| live.iter().any(|run| run.id == *id));
    for run in &live {
        if starting == Some(run.id) {
            continue;
        }
        let Some(cloud) = &run.cloud else {
            runtime::kill(&tmux(run.task));
            let reason = format!(
                "cloud run {} may or may not have started a cloud session: the daemon stopped while it \
                 started one. Look for it at https://claude.ai/code before you resume the task",
                run.id
            );
            crate::state::block(db, trace, run.task, "uncertain", &reason)?;
            continue;
        };
        let mut watch = WATCHED
            .lock()
            .expect("no poll panics")
            .remove(&run.id)
            .unwrap_or_default();
        if follow(db, trace, kit, run, cloud, &mut watch)? {
            WATCHED
                .lock()
                .expect("no poll panics")
                .insert(run.id, watch);
        }
    }
    crate::grant::revoke_ended(db)
}

/// Takes the poll of `run` that ended, starts the next one when it is due, and ends the run on a
/// push or its deadline. Says whether the run goes on.
fn follow(
    db: &mut Connection,
    trace: &Trace,
    kit: crate::kit::Current<'_>,
    run: &Live,
    cloud: &str,
    watch: &mut Watch,
) -> Result<bool, Error> {
    let token = token(&run.session);
    // A run with a commit taken and no branch recorded started before Priory recorded one.
    let pushes = run
        .pushed
        .clone()
        .unwrap_or_else(|| legacy(run.task, &run.session));
    let step = step_of(trace, &run.workflow, &run.step);
    let timeout = step.map_or(DEADLINE, deadline);
    let reported = crate::grant::reported(db, run.id)?;
    if let Some(polling) = &watch.polling {
        let looked = match polling.try_recv() {
            Ok(looked) => looked,
            Err(TryRecvError::Empty) => return Ok(true),
            Err(TryRecvError::Disconnected) => Looked::failed("its thread stopped".into()),
        };
        if let Some(known) = looked.known {
            watch.known = known;
        }
        // While two branches tie, the daemon cannot tell which one the session pushed.
        let recorded = looked
            .on
            .as_ref()
            .filter(|on| !on.tied)
            .map(|on| on.name.clone());
        let on = looked.on.map_or_else(|| pushes.clone(), |on| on.name);
        watch.polling = None;
        watch.absent = false;
        watch.trouble = None;
        match looked.found {
            Ok(Found::Nothing) => {
                watch.seen = None;
                if let Some(mut reported) = reported.clone().filter(|_| watch.reported) {
                    if run.wip.is_some() {
                        reported["commit"] = json!(run.head);
                    }
                    // Only `pushed` says there is work to take. Another outcome ends as it says,
                    // once a session that left commits without the trailer was asked to mark them.
                    let unmarked = &looked.unmarked;
                    let claims = reported["outcome"] == "pushed";
                    if run.wip.is_some() || (!claims && unmarked.is_empty()) {
                        end(db, trace, kit, run.task, &run.session, reported)?;
                        return Ok(false);
                    }
                    let wait = TRAILER_WAIT.min(timeout);
                    match trailer_asked(db, run.id)? {
                        None => ask_trailer(db, run, cloud, &reported, unmarked, wait, trace)?,
                        Some(since) if since >= wait.as_secs() && !claims => {
                            let evidence = reported["evidence"].as_str().unwrap_or_default();
                            let note = format!(
                                "Priory took no push of this run: no `claude/` branch has a commit since {} that carries `{}: {token}`{}.",
                                run.head,
                                cloud::RUN,
                                untrailed(unmarked)
                            );
                            reported["evidence"] = json!(format!("{evidence}\n\n{note}").trim());
                            end(db, trace, kit, run.task, &run.session, reported)?;
                            return Ok(false);
                        }
                        Some(since) if since >= wait.as_secs() => {
                            let summary = unclaimed(run, cloud, &reported, unmarked, wait);
                            fail(
                                db,
                                trace,
                                kit,
                                run.id,
                                run.task,
                                &run.session,
                                step,
                                &summary,
                            )?;
                            return Ok(false);
                        }
                        Some(_) => {}
                    }
                } else {
                    watch.absent = watch.late.is_some();
                }
            }
            // A push may be a first part of the work, or be replaced: the next poll confirms it.
            Ok(Found::Seen(commit)) => watch.seen = Some(commit),
            // Work in progress: the worktree took it, and the step goes on from it.
            // Only a poll begun after a reported result may end the step on an unmarked commit.
            Ok(Found::Taken(pushed)) if !pushed.done && !watch.reported && !run.first => {
                let tx = db.transaction()?;
                record(&tx, run.id, recorded.as_deref())?;
                tx.execute(
                    "UPDATE cloud_heads SET head = ?2 WHERE run = ?1",
                    params![run.id, pushed.commit],
                )?;
                tx.execute(
                    "INSERT OR REPLACE INTO cloud_wips (run, subject) VALUES (?1, ?2)",
                    params![run.id, pushed.subject],
                )?;
                tx.commit()?;
                watch.seen = None;
                return Ok(true);
            }
            Ok(Found::Taken(pushed)) => {
                let tx = db.transaction()?;
                record(&tx, run.id, recorded.as_deref())?;
                tx.commit()?;
                let mut arguments = reported
                    .unwrap_or_else(|| arguments("pushed", &pushed.subject, Some(&pushed.body)));
                arguments["commit"] = json!(pushed.commit);
                end(db, trace, kit, run.task, &run.session, arguments)?;
                return Ok(false);
            }
            Err(NotTaken::Never(reason)) => {
                let summary = match recorded.is_some() || run.pushed.is_some() {
                    true => format!(
                        "cloud session {} pushed {on}, and Priory did not take it: {reason}",
                        link(cloud)
                    ),
                    false => format!(
                        "cloud session {} pushed a branch Priory did not take: {reason}",
                        link(cloud)
                    ),
                };
                fail(
                    db,
                    trace,
                    kit,
                    run.id,
                    run.task,
                    &run.session,
                    step,
                    &summary,
                )?;
                return Ok(false);
            }
            Err(NotTaken::Later(reason)) => {
                eprintln!("priory daemon: cloud run {}: {reason}", run.id);
                watch.trouble = Some(reason);
            }
        }
    }
    let late = run.age >= 0 && run.age as u64 >= timeout.as_secs();
    // The grace counts from the first late poll, so a runner that slept past the deadline has it whole.
    let graced = watch
        .late
        .is_some_and(|since| priory_runtime::clock::since(since) < timeout);
    if late && (watch.absent || (watch.trouble.is_some() && watch.late.is_some() && !graced)) {
        let seconds = timeout.as_secs();
        let mut summary = match (&watch.trouble, &run.wip) {
            (None, None) => format!(
                "cloud session {cloud} pushed no commit with `{}: {token}` within {seconds}s.",
                cloud::RUN
            ),
            (None, Some(subject)) => format!(
                "cloud session {cloud} pushed {} (\"{subject}\") to {pushes}, and no commit with `{}: pushed` within {seconds}s.",
                run.head,
                cloud::DONE
            ),
            (Some(trouble), _) => format!(
                "Priory took no push of cloud session {cloud} within {seconds}s: {trouble}."
            ),
        };
        if let Some(upload) = &watch.upload {
            summary.push_str(&format!(
                " It started from an upload, so the Claude GitHub App may not be on the repository: {upload}."
            ));
        }
        let why = if run.granted {
            "Open the session to see why"
        } else {
            "A cloud run cannot ask, so open the session to see why"
        };
        summary.push_str(&format!(" {why}: {}", link(cloud)));
        fail(
            db,
            trace,
            kit,
            run.id,
            run.task,
            &run.session,
            step,
            &summary,
        )?;
        return Ok(false);
    }
    if !late && watch.seen.is_none() {
        nudge(db, run, timeout, &crate::secrets::daemon_env(trace.factory))?;
    }
    // A reported result waits only for the push the session made before it.
    let confirms = (watch.seen.is_some() || reported.is_some()) && watch.trouble.is_none();
    let every = if late || confirms { SOON } else { POLL };
    let first_late = late && watch.late.is_none();
    if first_late
        || watch
            .polled
            .is_none_or(|polled| priory_runtime::clock::since(polled) >= every)
    {
        if late {
            watch
                .late
                .get_or_insert_with(priory_runtime::clock::instant);
        }
        watch.polled = Some(priory_runtime::clock::instant());
        watch.reported = reported.is_some();
        let (sender, receiver) = channel();
        watch.polling = Some(receiver);
        let worktree = Path::new(&run.worktree).to_path_buf();
        let (branch, head) = (run.branch.clone(), run.head.clone());
        // The daemon checked the key as it started. A run without a grant still screens for it.
        let key = crate::diocese::cloud_key().ok().flatten();
        let hash = key.map(|key| crate::diocese::hash(&key));
        let (seen, id) = (watch.seen.clone(), run.id);
        let target = match &run.pushed {
            Some(pushed) => Target::Pushed(pushed.clone()),
            None => Target::Unknown {
                token: token.to_owned(),
                legacy: pushes,
                known: watch.known.clone(),
            },
        };
        let poll = Poll::begin();
        priory_runtime::clock::spawn(move || {
            let _poll = poll;
            let looked = look(&worktree, &target, &branch, &head, seen, hash, || {
                unheld(&HELD, || still_live(id))
            });
            let _ = sender.send(looked);
        });
    }
    Ok(true)
}

/// Holds the threads under way back, or lets them go on.
pub(crate) fn hold(held: bool) {
    HELD.store(held, Ordering::SeqCst);
}

/// What `live` says, unless `held`. Read in this order, so `live` sees all that the catch-up stored.
fn unheld(held: &AtomicBool, live: impl FnOnce() -> Result<bool, String>) -> Result<bool, String> {
    match held.load(Ordering::SeqCst) {
        true => Err("the daemon still reads the log's backlog".to_owned()),
        false => live(),
    }
}

/// Whether run `run` has not ended, as another thread reads it.
fn still_live(run: i64) -> Result<bool, String> {
    crate::state::read_only()?
        .query_row(
            "SELECT ended IS NULL FROM runs WHERE id = ?1",
            [run],
            |row| row.get(0),
        )
        .map_err(|error| error.to_string())
}

/// Whether a poll works on a worktree, or a start, a send or a branch sweep is under way, whose run
/// may have ended. An upgrade must not cut one short.
pub(crate) fn polling() -> bool {
    POLLS.load(Ordering::SeqCst) > 0
        || STARTING.lock().expect("no start panics").is_some()
        || !SENDS.lock().expect("no send panics").is_empty()
        || SWEEPING.lock().expect("no sweep panics").is_some()
}

/// Counts a poll's thread until it exits, which may be after its run ended.
struct Poll;

impl Poll {
    fn begin() -> Self {
        POLLS.fetch_add(1, Ordering::SeqCst);
        Poll
    }
}

impl Drop for Poll {
    fn drop(&mut self) {
        POLLS.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Polls `target`, and takes the commit a poll before found there as `seen`, while `live` says so.
/// A push whose commits hold the cloud key whose hash is `hash` is never taken. Says the branch it
/// found.
fn look(
    worktree: &Path,
    target: &Target,
    branch: &str,
    head: &str,
    seen: Option<String>,
    hash: Option<String>,
    live: impl Fn() -> Result<bool, String>,
) -> Looked {
    let (on, commit, unmarked, known) = match target {
        Target::Pushed(pushed) => match cloud::poll(worktree, pushed) {
            Ok(Some(commit)) => {
                let on = On {
                    name: pushed.clone(),
                    tied: false,
                };
                (on, commit, Vec::new(), None)
            }
            Ok(None) => {
                return Looked {
                    found: Ok(Found::Nothing),
                    ..Looked::failed(String::new())
                };
            }
            Err(error) => return Looked::failed(error),
        },
        Target::Unknown {
            token,
            legacy,
            known,
        } => {
            let searched = branches::search(
                worktree,
                head,
                token,
                legacy,
                hash.as_deref(),
                known.clone(),
            );
            let (unmarked, known) = (searched.unmarked, Some(searched.known));
            match searched.found {
                Ok(Some((on, commit))) => (on, commit, unmarked, known),
                Ok(None) => {
                    return Looked {
                        on: None,
                        found: Ok(Found::Nothing),
                        unmarked,
                        known,
                    };
                }
                Err(not) => {
                    return Looked {
                        on: None,
                        found: Err(not),
                        unmarked,
                        known,
                    };
                }
            }
        }
    };
    let found = take(worktree, branch, head, &commit, seen, hash, live);
    Looked {
        on: Some(on),
        found,
        unmarked,
        known,
    }
}

/// Takes `commit` into the worktree's `branch`, as `look` says.
fn take(
    worktree: &Path,
    branch: &str,
    head: &str,
    commit: &str,
    seen: Option<String>,
    hash: Option<String>,
    live: impl Fn() -> Result<bool, String>,
) -> Result<Found, NotTaken> {
    let commit = commit.to_owned();
    if commit == head {
        return Ok(Found::Nothing);
    }
    if seen.as_ref() != Some(&commit) {
        return Ok(Found::Seen(commit));
    }
    if let Some(hash) = hash
        && branches::holds_key(worktree, head, &commit, &hash).map_err(NotTaken::Later)?
    {
        return Err(NotTaken::Never(
            "its commits hold the cloud key, so Priory took none of them. Make a new key"
                .to_owned(),
        ));
    }
    let taken = cloud::adopt(worktree, branch, head, &commit, live)?;
    Ok(taken.map_or(Found::Nothing, Found::Taken))
}

/// Records `branch`, when there is one, as the one run `run`'s session pushes to, so its next
/// polls read it alone.
fn record(tx: &Transaction, run: i64, branch: Option<&str>) -> rusqlite::Result<()> {
    if let Some(branch) = branch {
        tx.execute(
            "INSERT OR REPLACE INTO cloud_pushed_branches (run, branch) VALUES (?1, ?2)",
            params![run, branch],
        )?;
    }
    Ok(())
}

/// How long a session that reported pushed work Priory cannot find has to add the trailer.
const TRAILER_WAIT: Duration = Duration::from_secs(10 * 60);

/// How many seconds ago run `run`'s session was asked to add the trailer, if it was.
fn trailer_asked(db: &Connection, run: i64) -> rusqlite::Result<Option<u64>> {
    db.query_row(
        "SELECT max(0, unixepoch('now') - unixepoch(asked)) FROM cloud_trailer_asks WHERE run = ?1",
        [run],
        |row| row.get::<_, i64>(0),
    )
    .optional()
    .map(|since| since.map(i64::unsigned_abs))
}

/// What a run whose session reported pushed work, with no branch Priory found, says of those
/// branches since its start that lack the trailer.
fn untrailed(unmarked: &[String]) -> String {
    match unmarked {
        [] => String::new(),
        names => {
            let mut shown: Vec<_> = names
                .iter()
                .take(3)
                .map(|name| format!("`{name}`"))
                .collect();
            if names.len() > 3 {
                shown.push(format!("{} more", names.len() - 3));
            }
            format!(
                ", and {} {} commits without it",
                shown.join(", "),
                if names.len() == 1 { "has" } else { "have" }
            )
        }
    }
}

/// How a nudge to a silent session starts.
const NUDGE: &str = "Priory has seen no push to ";

/// How an ask to add the trailer starts.
const TRAILER_ASK: &str = "You reported `";

/// Asks run `run`'s session once to add its trailer to the work it reported, and stores the ask
/// before it goes, so a restart sends no second.
fn ask_trailer(
    db: &mut Connection,
    run: &Live,
    cloud: &str,
    reported: &serde_json::Value,
    unmarked: &[String],
    wait: Duration,
    trace: &Trace,
) -> rusqlite::Result<()> {
    let (marker, done, token) = (cloud::RUN, cloud::DONE, token(&run.session));
    let text = format!(
        "{TRAILER_ASK}{}`, but Priory finds no `claude/` branch with a commit since {} that carries `{marker}: {token}`{}. \
         Whoever commits must add that trailer, a worker you started too. Add it on top of your work now: \
         `git commit --allow-empty -m 'Mark the run' --trailer '{marker}: {token}' --trailer '{done}: pushed'`, \
         push it to this session's branch, and end your turn. Without it, {} in about {} minutes.",
        reported["outcome"].as_str().unwrap_or("?"),
        run.head,
        untrailed(unmarked),
        match reported["outcome"] == "pushed" {
            true => "the step ends failed",
            false => "the step ends as you reported, and Priory takes none of those commits",
        },
        wait.as_secs().div_ceil(60)
    );
    let tx = db.transaction()?;
    tx.execute(
        "INSERT OR IGNORE INTO cloud_trailer_asks (run, asked)
         VALUES (?1, strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))",
        [run.id],
    )?;
    tx.execute(
        "INSERT INTO outbox (task, run, text, state, attempted)
         VALUES (?1, ?2, ?3, 'attempted', strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))",
        params![run.task, run.id, text],
    )?;
    tx.commit()?;
    send(
        db,
        run.id,
        cloud.to_owned(),
        text,
        &crate::secrets::daemon_env(trace.factory),
    )
}

/// The summary of a run whose session reported pushed work that Priory never found.
fn unclaimed(
    run: &Live,
    cloud: &str,
    reported: &serde_json::Value,
    unmarked: &[String],
    wait: Duration,
) -> String {
    format!(
        "cloud session {} reported `{}`, but Priory found no `claude/` branch with a commit since {} that carries `{}: {}`{}, {}s after it asked the session to add it. Open the session to see why: {}",
        cloud,
        reported["outcome"].as_str().unwrap_or("?"),
        run.head,
        cloud::RUN,
        token(&run.session),
        untrailed(unmarked),
        wait.as_secs(),
        link(cloud)
    )
}

/// The `result` arguments of `outcome` with `summary`, and `evidence` when it says anything.
fn arguments(outcome: &str, summary: &str, evidence: Option<&str>) -> serde_json::Value {
    let mut arguments = json!({ "outcome": outcome, "summary": summary });
    if let Some(evidence) = evidence.filter(|evidence| !evidence.is_empty()) {
        arguments["evidence"] = json!(evidence);
    }
    arguments
}

/// Stores the result `arguments` the session's harness session `session` would have sent, then ends
/// its turn as a `Stop` does, so the task moves by `next` like a local run's. A step with no such
/// outcome blocks the task with the summary.
fn end(
    db: &mut Connection,
    trace: &Trace,
    kit: crate::kit::Current<'_>,
    task: i64,
    session: &str,
    arguments: serde_json::Value,
) -> Result<(), Error> {
    let outcome = arguments["outcome"].as_str().unwrap_or_default().to_owned();
    let summary = arguments["summary"].as_str().unwrap_or_default().to_owned();
    let outcome = outcome.as_str();
    let skipped = match arguments.get("commit") {
        Some(_) => {
            let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Deferred)?;
            crate::tools::graders(&tx, session, outcome, trace.factory, kit)?
        }
        _ => Vec::new(),
    };
    let call = crate::tools::Call {
        tool: "result".into(),
        session: session.into(),
        arguments,
    };
    let (stored, _) = crate::tools::call(db, &call, trace, kit, &|worktree, branch| {
        runtime::head(worktree, branch)
    })?;
    if let Err(refused) = stored {
        let reason = format!("{summary} ({refused})");
        crate::state::block(db, trace, task, outcome, &reason)?;
        return Ok(());
    }
    let tx = db.transaction()?;
    tx.execute(
        "UPDATE runs SET idle = 1, turn = NULL WHERE session = ?1 AND ended IS NULL",
        [session],
    )?;
    crate::tools::stop(&tx, session, trace)?;
    if !skipped.is_empty() {
        let line = format!(
            "A cloud session cannot fix what a gate refuses, so no pre-review or gate read this push: {}.",
            skipped.join(", ")
        );
        tx.execute(
            "UPDATE asks SET text = ltrim(coalesce(text, '') || char(10, 10) || ?2, char(10))
             WHERE id = (SELECT max(id) FROM asks WHERE task = ?1 AND kind = 'step'
               AND answer IS NULL AND withdrawn IS NULL)",
            params![task, line],
        )?;
    }
    tell(&tx, task)?;
    tx.commit()?;
    Ok(())
}

/// Shows what came during the run on the ask it led to, since no session read it.
fn tell(tx: &Transaction, task: i64) -> rusqlite::Result<()> {
    crate::news::expire(tx, task)?;
    let kept: Vec<(String, bool, Option<i64>)> = tx
        .prepare(
            "SELECT text, state = 'held', pair FROM outbox
             WHERE task = ?1 AND state IN ('queued', 'held') AND compact = 0 ORDER BY id",
        )?
        .query_map([task], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (text, held, pair) in kept {
        if held && crate::news::shown(tx, task, pair, &text)? {
            continue;
        }
        let said: Vec<_> = text
            .lines()
            .filter(|line| !line.starts_with("End this step by calling the result tool"))
            .collect();
        crate::tools::tell_ask(tx, task, &said.join("\n"))?;
    }
    Ok(())
}

/// Sends `text` to cloud session `session` of run `run` off the tick, as the run's `attempted`
/// outbox rows. A later tick marks them `confirmed` once the CLI took it, else `uncertain`, since
/// Priory cannot tell whether the session read it. A daemon that stops meanwhile leaves them
/// `attempted`, which its next start marks `uncertain`.
pub(crate) fn send(
    db: &Connection,
    run: i64,
    session: String,
    text: String,
    env: &priory_runtime::script::Env,
) -> rusqlite::Result<()> {
    let mut sends = SENDS.lock().expect("no send panics");
    let rows: Vec<i64> = db
        .prepare("SELECT id FROM outbox WHERE run = ?1 AND state = 'attempted'")?
        .query_map([run], |row| row.get(0))?
        .filter(|row| {
            !row.as_ref()
                .is_ok_and(|id| sends.iter().any(|(rows, ..)| rows.contains(id)))
        })
        .collect::<rusqlite::Result<_>>()?;
    let (sender, receiver) = channel();
    let (to, env) = (session.clone(), env.clone());
    priory_runtime::clock::spawn(move || {
        let _ = sender.send(cloud::wake(&to, &text, &env));
    });
    sends.push((rows, session, receiver));
    Ok(())
}

/// Stores how each send that ended went.
fn sent(db: &Connection) -> rusqlite::Result<()> {
    let mut ended = Vec::new();
    SENDS
        .lock()
        .expect("no send panics")
        .retain(|(rows, session, receiver)| match receiver.try_recv() {
            Err(TryRecvError::Empty) => true,
            Ok(said) => {
                ended.push((rows.clone(), session.clone(), said));
                false
            }
            Err(TryRecvError::Disconnected) => {
                let stopped = Err("its thread stopped".to_owned());
                ended.push((rows.clone(), session.clone(), stopped));
                false
            }
        });
    for (rows, session, said) in ended {
        let state = match &said {
            Ok(()) => "confirmed",
            Err(error) => {
                eprintln!("priory daemon: send to cloud session {session}: {error}");
                "uncertain"
            }
        };
        for row in rows {
            db.execute(
                "UPDATE outbox SET state = ?2, confirmed = CASE ?2 WHEN 'confirmed'
                   THEN strftime('%Y-%m-%dT%H:%M:%fZ', 'now') END
                 WHERE id = ?1 AND state = 'attempted'",
                params![row, state],
            )?;
        }
    }
    Ok(())
}

/// Sends run `run`'s session one nudge, once it has been silent for half its step's `timeout`: no
/// push seen, no call through the gateway and no message sent to it. A run that waits on an ask or
/// a `wait` is not silent. The nudge is stored before it goes, so a restart never sends a second.
/// It starts with `env`.
fn nudge(
    db: &mut Connection,
    run: &Live,
    timeout: Duration,
    env: &priory_runtime::script::Env,
) -> rusqlite::Result<()> {
    let half = (timeout / 2).as_secs();
    let due: bool = db.query_row(
        "SELECT unixepoch('now') - max(unixepoch(runs.started),
           coalesce((SELECT max(unixepoch(confirmed)) FROM outbox WHERE run = runs.id), 0),
           coalesce(unixepoch(cloud_nudges.active), 0)) >= ?2
         AND cloud_nudges.nudged IS NULL
         AND NOT EXISTS (SELECT 1 FROM asks WHERE asks.run = runs.id AND answer IS NULL
           AND withdrawn IS NULL)
         AND NOT EXISTS (SELECT 1 FROM waits WHERE waits.run = runs.id AND fired IS NULL
           AND withdrawn IS NULL)
         AND (SELECT reported FROM run_grants WHERE run = runs.id) IS NULL
         FROM runs LEFT JOIN cloud_nudges ON cloud_nudges.run = runs.id WHERE runs.id = ?1",
        params![run.id, half.cast_signed()],
        |row| row.get(0),
    )?;
    let Some(cloud) = run.cloud.clone().filter(|_| due) else {
        return Ok(());
    };
    let pushes = match &run.pushed {
        Some(pushed) => format!("`{pushed}`"),
        None => "this session's branch".to_owned(),
    };
    let left = timeout
        .as_secs()
        .saturating_sub(run.age.max(0).unsigned_abs())
        .div_ceil(60);
    let text = format!(
        "{NUDGE}{pushes} and no call from this session for {} minutes. \
         If your work is done, commit it with the trailer `{}: {}` and push it to {pushes} now. \
         Without a push, the step ends failed in about {left} minutes.",
        half.div_ceil(60),
        cloud::RUN,
        token(&run.session)
    );
    let tx = db.transaction()?;
    tx.execute(
        "INSERT INTO cloud_nudges (run, nudged) VALUES (?1, strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
         ON CONFLICT (run) DO UPDATE SET nudged = excluded.nudged",
        [run.id],
    )?;
    tx.execute(
        "INSERT INTO outbox (task, run, text, state, attempted)
         VALUES (?1, ?2, ?3, 'attempted', strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))",
        params![run.task, run.id, text],
    )?;
    tx.commit()?;
    send(db, run.id, cloud, text, env)
}

/// Sweeps the cloud branches of one task whose last cloud run ended and whose pull request is
/// open, once per such run, off the tick: each branch its runs pushed to, and each
/// `claude/priory-<task>-*` branch, that the task's branch on `origin` holds goes, and the others
/// are kept and named on the task.
/// The tasks whose `open-pr` ran, with the last cloud run of `?1` that ended since their last sweep.
pub(crate) const SWEEPS_DUE: &str = "WITH last AS (SELECT task, max(id) AS run FROM runs
               WHERE harness = ?1 AND thread IS NOT NULL GROUP BY task)
             SELECT tasks.id, last.run, tasks.worktree, tasks.branch FROM last
             JOIN tasks ON tasks.id = last.task
             WHERE tasks.worktree IS NOT NULL AND tasks.branch IS NOT NULL
               AND EXISTS (SELECT 1 FROM actions WHERE actions.task = tasks.id
                 AND actions.pull_request IS NOT NULL)
               AND NOT EXISTS (SELECT 1 FROM runs AS live WHERE live.task = tasks.id
                 AND live.ended IS NULL AND live.harness = ?1)
               AND last.run > coalesce((SELECT run FROM cloud_sweeps WHERE task = tasks.id), 0)
               AND (NOT EXISTS (SELECT 1 FROM results WHERE results.run = last.run
                   AND results.commit_sha IS NOT NULL)
                 OR EXISTS (SELECT 1 FROM actions WHERE actions.task = tasks.id
                   AND actions.pull_request IS NOT NULL AND actions.result >= last.run))";

fn sweep(db: &mut Connection) -> Result<(), Error> {
    let done = {
        let mut sweeping = SWEEPING.lock().expect("no sweep panics");
        match sweeping
            .as_ref()
            .map(|(_, _, receiver)| receiver.try_recv())
        {
            None => None,
            Some(Err(TryRecvError::Empty)) => return Ok(()),
            Some(Ok(swept)) => sweeping.take().map(|(task, run, _)| (task, run, swept)),
            Some(Err(TryRecvError::Disconnected)) => sweeping
                .take()
                .map(|(task, run, _)| (task, run, Err("its thread stopped".to_owned()))),
        }
    };
    if let Some((task, run, swept)) = done {
        let tx = db.transaction()?;
        match swept {
            Ok(swept) => {
                RETRIES.lock().expect("no retry panics").remove(&task);
                tx.execute(
                    "INSERT INTO cloud_sweeps (task, run) VALUES (?1, ?2)
                     ON CONFLICT (task) DO UPDATE SET run = excluded.run",
                    params![task, run],
                )?;
                tx.execute("DELETE FROM cloud_branches WHERE task = ?1", [task])?;
                for (branch, why) in &swept.kept {
                    tx.execute(
                        "INSERT INTO cloud_branches (task, branch, why) VALUES (?1, ?2, ?3)",
                        params![task, branch, why],
                    )?;
                }
                for branch in &swept.deleted {
                    eprintln!("priory daemon: task {task}: deleted {branch} on origin");
                }
            }
            Err(error) => {
                let mut retries = RETRIES.lock().expect("no retry panics");
                let failed = retries.get(&task).map_or(1, |(failed, _)| failed + 1);
                let wait = RETRY
                    .saturating_mul(1 << (failed - 1).min(6))
                    .min(RETRY_MOST);
                retries.insert(task, (failed, priory_runtime::clock::instant() + wait));
                eprintln!(
                    "priory daemon: task {task}: sweep of its cloud branches: {error}; retry in {}s",
                    wait.as_secs()
                )
            }
        }
        tx.commit()?;
    }
    // A task whose `open-pr` ran, once per cloud run that ended since its last sweep. A run that
    // pushed waits until an `open-pr` after its result published the push, so a feedback push
    // that waits on its approval keeps its branch until the pull request holds it.
    let due: Vec<(i64, i64, String, String)> = db
        .prepare(SWEEPS_DUE)?
        .query_map([HARNESS], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let waiting = |task: &i64| {
        RETRIES
            .lock()
            .expect("no retry panics")
            .get(task)
            .is_some_and(|(_, next)| priory_runtime::clock::instant() < *next)
    };
    for (task, run, worktree, base) in due.into_iter().filter(|due| !waiting(&due.0)) {
        // A merged or closed pull request's branch may be gone from origin, so its sweep would
        // keep everything: it is skipped until the task's next cloud run.
        if crate::tools::open_pull_request(db, task, None)?.is_err() {
            db.execute(
                "INSERT INTO cloud_sweeps (task, run) VALUES (?1, ?2)
                 ON CONFLICT (task) DO UPDATE SET run = excluded.run",
                params![task, run],
            )?;
            continue;
        }
        // Only the branches a run of the task is known to push: the one recorded for it, and the
        // name its prompt gave before Priory recorded one.
        let mut names: Vec<String> = Vec::new();
        let runs: Vec<(String, Option<String>)> = db
            .prepare(
                "SELECT session, (SELECT branch FROM cloud_pushed_branches WHERE run = runs.id)
                 FROM runs WHERE task = ?1 AND harness = ?2 AND thread IS NOT NULL",
            )?
            .query_map(params![task, HARNESS], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        for (session, recorded) in runs {
            names.extend(recorded);
            names.push(legacy(task, &session));
        }
        names.sort_unstable();
        names.dedup();
        let (sender, receiver) = channel();
        priory_runtime::clock::spawn(move || {
            let _ = sender.send(cloud::sweep(Path::new(&worktree), &names, &base));
        });
        *SWEEPING.lock().expect("no sweep panics") = Some((task, run, receiver));
        break;
    }
    Ok(())
}

/// The most a cloud environment's setup script may hold, as its dialog's file picker takes it.
const SETUP_LIMIT: usize = 64 * 1024;

/// `priory cloud setup-script`: a bash script for a cloud environment's setup script. It writes the
/// instructions and skills a run of `agent` gets, the kit's first, under the session user's
/// `~/.claude`, then runs each repository's `cloud_setup` script, copied from Priory's clone.
pub fn setup_script(
    db: &Connection,
    factory: &Factory,
    home: &Path,
    agent: Option<&str>,
) -> Result<String, String> {
    let agent = match agent {
        Some(name) => Some(
            &factory
                .agents
                .get(name)
                .ok_or_else(|| format!("agent {name} does not exist"))?
                .value,
        ),
        None => None,
    };
    let fetchers =
        crate::kit::Fetchers::new(db, factory, home).map_err(|error| error.to_string())?;
    let current = fetchers.current();
    let sources = crate::kit::sources(
        factory,
        current,
        &[],
        agent.and_then(|agent| agent.skills.as_deref()),
    );
    let mut setups = Vec::new();
    let repos = factory
        .settings
        .as_ref()
        .map(|settings| &settings.value.repos);
    for (repo, settings) in repos.into_iter().flatten() {
        if let Some(path) = &settings.cloud_setup {
            setups.push((
                format!("{repo}:{path}"),
                runtime::repo_file(home, repo, path)?,
            ));
        }
    }
    let script = script(
        &factory.name,
        sources.commit,
        &sources.user_files(),
        factory.cloud_gateway(),
        &setups,
    );
    if script.len() > SETUP_LIMIT {
        return Err(format!(
            "the setup script is {} bytes, over the cloud environment's limit of {SETUP_LIMIT}: name the agent whose skills it needs with --agent, or give that agent fewer skills",
            script.len()
        ));
    }
    Ok(script)
}

/// The script that writes `files` under `~/.claude`, then the server of the gateway at `gateway`
/// and its permission, then runs each of `setups`, named by where it came from.
fn script(
    factory: &str,
    commit: Option<&str>,
    files: &[(std::path::PathBuf, &[u8])],
    gateway: Option<&str>,
    setups: &[(String, Vec<u8>)],
) -> String {
    let kit = commit.map_or_else(String::new, |commit| format!(", kit commit {commit}"));
    let mut script = format!(
        "#!/bin/bash\n# Written by `priory cloud setup-script` for the factory {factory}{kit}.\n\
         # Paste it into a cloud environment's setup script. It holds no secret.\nset -euo pipefail\n"
    );
    for (path, bytes) in files {
        let target = format!("\"$HOME/.claude/{}\"", path.display());
        script.push_str(&format!(
            "mkdir -p \"$(dirname {target})\"\n{}",
            write(&format!("> {target}"), bytes)
        ));
    }
    if let Some(url) = gateway {
        script.push_str(&gateway_server(url));
    }
    for (from, bytes) in setups {
        script.push_str(&format!("# {from}\n{}", write("| bash", bytes)));
    }
    script
}

/// Commands that merge the user-scope MCP server `priory`, at the gateway's `url`, into
/// `~/.claude.json`, and `mcp__priory` into the `permissions.allow` of `~/.claude/settings.json`.
/// They keep every other entry, and a second run changes nothing. The setup script sees no
/// variable, so the headers hold the names that Claude Code fills in inside the session.
fn gateway_server(url: &str) -> String {
    let server = serde_json::json!({
        "type": "http",
        "url": url,
        "headers": {
            "Authorization": format!("Bearer ${{{}}}", crate::diocese::CLOUD_KEY),
            "X-Priory-Session": "${CLAUDE_CODE_REMOTE_SESSION_ID}",
        },
    });
    // A JSON object of strings is a Python literal too.
    format!(
        r#"# The diocese gateway's MCP server and its permission.
command -v python3 >/dev/null || {{ echo "priory: the gateway's server needs python3 in the cloud environment" >&2; exit 1; }}
python3 - <<'PRIORY_GATEWAY'
import json, os
def merge(path, change):
    try:
        with open(path) as file:
            data = json.load(file)
    except FileNotFoundError:
        data = {{}}
    change(data)
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w") as file:
        json.dump(data, file, indent=2)
        file.write("\n")
def server(data):
    data.setdefault("mcpServers", {{}})["priory"] = {server}
def allow(data):
    rules = data.setdefault("permissions", {{}}).setdefault("allow", [])
    if "mcp__priory" not in rules:
        rules.append("mcp__priory")
home = os.path.expanduser("~")
merge(os.path.join(home, ".claude.json"), server)
merge(os.path.join(home, ".claude", "settings.json"), allow)
PRIORY_GATEWAY
"#
    )
}

/// A command that feeds `bytes` to `into`: a quoted heredoc for text, base64 for anything else.
fn write(into: &str, bytes: &[u8]) -> String {
    let Ok(text) = std::str::from_utf8(bytes) else {
        let encoded = <base64ct::Base64 as base64ct::Encoding>::encode_string(bytes);
        return format!("base64 -d <<'PRIORY_BASE64' {into}\n{encoded}\nPRIORY_BASE64\n");
    };
    let mut end = "PRIORY_END".to_owned();
    while text.lines().any(|line| line == end) {
        end.push('_');
    }
    let newline = if text.ends_with('\n') || text.is_empty() {
        ""
    } else {
        "\n"
    };
    // shortcut: a file whose last line has no newline gains one; fine for Markdown and shell.
    format!("cat <<'{end}' {into}\n{text}{newline}{end}\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn a_poll_counts_until_its_thread_exits_by_a_panic_too() {
        let poll = Poll::begin();
        assert!(polling());
        let thread = priory_runtime::clock::spawn(move || {
            let _poll = poll;
            panic!("the poll fails");
        });
        assert!(thread.join().is_err());
        assert!(!polling());

        // A cancelled run's start outlives its run.
        let (_sender, receiver) = channel();
        *STARTING.lock().unwrap() = Some((1, receiver));
        let counted = polling();
        *STARTING.lock().unwrap() = None;
        assert!(counted);
    }

    #[test]
    fn a_start_reads_again_whether_its_run_is_live_after_an_error() {
        let reads = Cell::new(0);
        let said = patient(&Cell::new(Duration::from_secs(30)), || {
            reads.set(reads.get() + 1);
            match reads.get() {
                1 => Err("database is locked".to_owned()),
                _ => Ok(false),
            }
        });

        assert_eq!((said, reads.get()), (Ok(false), 2));
    }

    #[test]
    fn a_start_waits_while_the_daemon_is_held_then_reads_what_the_catch_up_stored() {
        let held = AtomicBool::new(true);
        let ended = AtomicBool::new(false);
        let patience = Cell::new(Duration::from_secs(30));
        let check = || {
            patient(&patience, || {
                unheld(&held, || Ok(!ended.load(Ordering::SeqCst)))
            })
        };

        let said = std::thread::scope(|scope| {
            scope.spawn(|| {
                std::thread::sleep(Duration::from_millis(500));
                ended.store(true, Ordering::SeqCst);
                held.store(false, Ordering::SeqCst);
            });
            check()
        });

        assert_eq!(said, Ok(false));
    }

    #[test]
    fn a_start_held_past_its_wait_is_not_live() {
        let patience = Cell::new(Duration::from_millis(50));
        let said = patient(&patience, || unheld(&AtomicBool::new(true), || Ok(true)));

        assert_eq!(
            said,
            Err("the daemon still reads the log's backlog".to_owned())
        );
    }

    #[test]
    fn the_checks_of_a_start_share_one_wait_for_a_lasting_error() {
        let patience = Cell::new(Duration::from_millis(1500));
        let reads = Cell::new(0);
        let check = || {
            patient(&patience, || {
                reads.set(reads.get() + 1);
                if reads.get() > 9 {
                    return Ok(true);
                }
                std::thread::sleep(Duration::from_millis(100));
                Err("database is locked".to_owned())
            })
        };

        let began = priory_runtime::clock::stopwatch();
        assert_eq!(check(), Err("database is locked".to_owned()));
        assert!(began.elapsed() >= Duration::from_millis(1500));
        let first = reads.replace(0);
        assert_eq!(check(), Err("database is locked".to_owned()));

        // What was left of the wait is spent, so the second check reads once.
        assert!((1..=2).contains(&first), "{first}");
        assert_eq!(reads.get(), 1);
    }

    #[test]
    fn slow_checks_wait_twice_as_long_each_time_then_need_a_person() {
        let wait = || {
            let (again, tries) = SLOW.lock().unwrap()[&9];
            let left = again.saturating_duration_since(priory_runtime::clock::stopwatch());
            (tries, left.as_secs_f64().round())
        };
        for (tries, seconds) in [(1, 60.0), (2, 120.0), (3, 240.0), (4, 480.0)] {
            assert_eq!(slow(9, "timed out after 30s"), Ok(()));
            assert_eq!(wait(), (tries, seconds));
        }
        let reason = slow(9, "timed out after 30s").unwrap_err();
        assert!(
            reason.contains("5 times in a row: timed out after 30s"),
            "{reason}"
        );
        // A resume has all its tries again.
        assert_eq!(slow(9, "timed out after 30s"), Ok(()));
        assert_eq!(wait(), (1, 60.0));
        checked(9);
        assert!(!SLOW.lock().unwrap().contains_key(&9));
    }

    #[test]
    fn the_push_rules_name_no_branch_and_give_the_runs_trailer() {
        for gateway in [false, true] {
            let rules = rules(token("0a1b2c3d-run"), gateway);
            assert!(!rules.contains("git push origin HEAD:"), "{rules}");
            assert!(!rules.contains("claude/priory-"), "{rules}");
            assert!(
                rules.contains(
                    "`git commit --trailer 'Priory-Run: 0a1b2c3d' --trailer 'Priory-Result: pushed'`"
                ),
                "{rules}"
            );
        }
    }

    #[test]
    fn a_step_prompt_leaves_the_queue_once_and_a_persons_quote_of_it_stays() {
        let queued = "Fix it.\nA person says: Fix it. Then the docs.\nFix it.";
        assert_eq!(
            without(queued, "Fix it."),
            "A person says: Fix it. Then the docs.\nFix it."
        );
        assert_eq!(without("Fix it. Now.", "Fix it."), "Fix it. Now.");
        assert_eq!(without("Intro\nFix it.", "Fix it."), "Intro");
        assert_eq!(without("Fix it.", ""), "Fix it.");
    }

    #[test]
    fn the_setup_script_writes_files_through_heredocs_that_their_text_cannot_end() {
        let files = [
            (PathBuf::from("CLAUDE.md"), &b"Be brief.\nPRIORY_END\n"[..]),
            (PathBuf::from("skills/a/icon.bin"), &[0xff, 0x00][..]),
        ];
        let setups = [(
            "owner/repo:scripts/cloud-setup.sh".to_owned(),
            b"apt-get install -y jq".to_vec(),
        )];
        let script = script("demo", Some("abc"), &files, None, &setups);
        let ran = std::process::Command::new("bash")
            .arg("-c")
            .arg(script.replace("| bash", "> \"$HOME/setup.sh\""))
            .env(
                "HOME",
                std::env::temp_dir().join(format!("cloud-setup-{}", std::process::id())),
            )
            .output()
            .unwrap();
        assert!(ran.status.success(), "{ran:?}");
        let home = std::env::temp_dir().join(format!("cloud-setup-{}", std::process::id()));
        assert_eq!(
            std::fs::read(home.join(".claude/CLAUDE.md")).unwrap(),
            b"Be brief.\nPRIORY_END\n"
        );
        assert_eq!(
            std::fs::read(home.join(".claude/skills/a/icon.bin")).unwrap(),
            [0xff, 0x00]
        );
        assert_eq!(
            std::fs::read(home.join("setup.sh")).unwrap(),
            b"apt-get install -y jq\n"
        );
        std::fs::remove_dir_all(home).unwrap();
    }
}
