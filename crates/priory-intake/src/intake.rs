use crate::log::{self, Log};
use herdr_bus::{Bus, Message, Output, Timestamp, Uuid};
use priory_factory::factory::{Backend, Factory, FilterValue, Trigger};
use priory_runtime::http::Reply;
mod branch_checks;
mod check_errors;
mod cloudwatch;
mod curl;
pub mod debounce;
mod deployments;
mod description;
mod drafts;
mod figma;
mod gh;
mod honeycomb;
mod intercom;
mod issues;
mod linear;
mod linear_blockers;
mod linear_claims;
mod linear_webhook;
mod linear_zone;
mod mergeable;
mod permission;
pub mod pull_body;
mod pulls;
mod repeats;
mod reviews;
pub mod schedule;
mod sentry;
mod shortcut;
mod slack;
mod threads;
mod watches;
mod webhook;

pub use cloudwatch::CloudwatchWebhook;
pub use figma::FigmaWebhook;
pub use gh::{login as github_login, login_now as github_login_now, review_with};
pub use honeycomb::HoneycombWebhook;
pub use intercom::IntercomWebhook;
pub use linear::state as linear_state;
pub use linear_claims::{
    Linked as LinearLinked, Started as LinearStarted, claims as linear_claims,
};
pub use linear_webhook::LinearWebhook;
pub use linear_zone::set_by_a_person as linear_zone_set_by_a_person;
pub use pulls::description as pull_description;
pub use sentry::SentryWebhook;
pub use webhook::Github;

use serde_json::json;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Mutex;
use std::time::Duration;

pub const OUTPUT: &str = "factory.intake";
/// A runner claims a task's key. See `docs/adr/0003-*.md`.
pub const TASK_CLAIMED: &str = "priory.task.claimed";
/// A runner says what another runner may do with one of its tasks.
pub const TASK_HELD: &str = "priory.task.held";
/// The owner of a task that waits for room offers it to a runner whose want says it has some.
pub const TASK_OFFERED: &str = "priory.task.offered";
/// The runner an offer names refuses it, with why.
pub const TASK_DECLINED: &str = "priory.task.declined";
/// A person holds a key, so no task of it starts until the time it names. See `priory claim`.
pub const KEY_CLAIMED: &str = "priory.key.claimed";
/// A person lets go of a key they claimed.
pub const KEY_RELEASED: &str = "priory.key.released";
/// A runner releases a pick of a shared pool whose picker lost its lease before claiming it.
pub const POOL_RELEASED: &str = "priory.pool.released";
/// A runner served task requests itself, with no claim, so no other machine lists them as waiting.
pub const REQUEST_SETTLED: &str = "priory.request.settled";
/// A runner says what one priced record of its trace spent, so every machine counts it.
pub const STEP_COST: &str = "priory.step.cost";
/// A runner posts one of its runs as it starts and as it ends, so every machine lists it.
pub const RUN_POSTED: &str = "priory.run.posted";
/// A runner says a pull request one of its tasks owned merged, so every machine counts it.
pub const PR_MERGED: &str = "priory.pr.merged";
/// A runner renews its lease.
pub const RUNNER_ALIVE: &str = "priory.runner.alive";
/// A runner says it can start one more task now.
pub const RUNNER_WANTED: &str = "priory.runner.wanted";
/// A runner lists the waits, holds, subscriptions and task branches its intake would watch.
pub const WATCH_POSTED: &str = "priory.watch.posted";
/// The diocese's view daemon says the log is up, so a lease does not run across a gap in it.
pub const DIOCESE_ALIVE: &str = "priory.diocese.alive";
/// A person on one runner answers an ask of another.
pub const ASK_ANSWERED: &str = "priory.ask.answered";
/// A person on one runner dismisses an ask of another.
pub const ASK_DISMISSED: &str = "priory.ask.dismissed";
/// A runner posts one of its asks, so every runner lists it.
pub const ASK_POSTED: &str = "priory.ask.posted";
/// A runner posts the story of one of its tasks, so every machine can show its page.
pub const TASK_POSTED: &str = "priory.task.posted";
/// A runner posts a note one of its tasks sent with `notify`, so the diocese can notify for it.
pub const NOTIFY_POSTED: &str = "priory.notify.posted";
/// A person read a note on some machine, so its runner and every view-only machine mark it read.
pub const NOTIFY_READ: &str = "priory.notify.read";
/// A runner posts its queue's jam when it turns an alarm and when it ends, so the diocese shows it.
pub const JAM_POSTED: &str = "priory.jam.posted";
/// A runner applied or refused an answer, dismiss or comment another machine sent.
pub const ASK_APPLIED: &str = "priory.ask.applied";
/// A person on one runner comments on lines of the plan an ask of another shows.
pub const ASK_COMMENTED: &str = "priory.ask.commented";
/// A person on one runner removes a comment on the plan an ask of another shows.
pub const ASK_UNCOMMENTED: &str = "priory.ask.uncommented";
/// A machine whose page shows another runner's ask wants one of its pictures' bytes.
pub const PICTURE_WANTED: &str = "priory.ask.picture.wanted";
/// A runner sends one part of a picture's bytes that a machine wanted.
pub const PICTURE_SENT: &str = "priory.ask.picture.sent";
/// A machine whose page shows another runner's task wants its prompts, checks, scores and costs.
pub const DETAIL_WANTED: &str = "priory.task.detail.wanted";
/// A runner sends a task's prompts, checks, scores and costs to the machine that wanted them.
pub const DETAIL_SENT: &str = "priory.task.detail.sent";
/// A machine whose page shows another runner's live run wants its screen.
pub const SCREEN_WANTED: &str = "priory.run.screen.wanted";
/// A runner sends a live run's screen, its secrets hidden, to the machine that wanted it.
pub const SCREEN_SENT: &str = "priory.run.screen.sent";
/// A person on one runner resumes, revives, cancels, releases or says to a task of another.
pub const TASK_ACTED: &str = "priory.task.acted";
/// A runner applied or refused an action on one of its tasks that another machine sent.
pub const TASK_APPLIED: &str = "priory.task.applied";
/// A runner posts one of its tasks' reports, so every machine shows it.
pub const REPORT_POSTED: &str = "priory.report.posted";
/// A person on one machine picks an option on a report of another runner.
pub const REPORT_PICKED: &str = "priory.report.picked";
/// A person on one machine comments, replies, resolves or reopens on a report of another runner.
pub const REPORT_COMMENTED: &str = "priory.report.commented";
/// A runner applied or refused a pick or comment verb on one of its reports that another machine sent.
pub const REPORT_APPLIED: &str = "priory.report.applied";
/// A person drops the requests of a key that no runner claimed.
pub const TASK_DROPPED: &str = "priory.task.dropped";
/// An agent saves or forgets a memory: a candidate that other tasks' runs get once accepted.
pub const MEMORY_WRITTEN: &str = "priory.memory.written";
/// A person accepts a memory candidate, so every task's runs get it.
pub const MEMORY_ACCEPTED: &str = "priory.memory.accepted";
/// A person drops a memory candidate, so no run gets it.
pub const MEMORY_DROPPED: &str = "priory.memory.dropped";
/// A run appends an entry to its trigger's journal.
pub const JOURNAL_APPENDED: &str = "priory.journal.appended";
/// A run replaces a document of its trigger's journal.
pub const JOURNAL_PUT: &str = "priory.journal.put";
/// A person prunes a trigger's journal entries before a time. Nothing publishes it yet.
pub const JOURNAL_PRUNED: &str = "priory.journal.pruned";
/// An abbot's wake saw an alert its journal holds, and adds one to that entry's count.
pub const JOURNAL_COUNTED: &str = "priory.journal.counted";
/// A person turns autopilot on or off, for every runner.
pub const AUTOPILOT_SET: &str = "priory.autopilot.set";
/// A person retires or resumes an abbot, for every runner.
pub const ABBOT_SET: &str = "priory.abbot.set";
/// The runner that runs an abbot's wakes posts its state, spend, workers and wakes.
pub const ABBOT_STATUS: &str = "priory.abbot.status";
/// A person adds, edits or removes an operational step of a batch's runbook.
pub const RUNBOOK_STEP: &str = "priory.runbook.step";
/// A person adds or removes a gate between two steps of a batch's runbook.
pub const RUNBOOK_GATE: &str = "priory.runbook.gate";
/// A person marks an operational step of a batch's runbook done.
pub const RUNBOOK_DONE: &str = "priory.runbook.done";
/// A person writes or removes a note of a batch's runbook.
pub const RUNBOOK_NOTE: &str = "priory.runbook.note";
/// A person reorders the steps of a batch's runbook.
pub const RUNBOOK_ORDER: &str = "priory.runbook.order";
/// A person opens a runbook that belongs to no batch, or reopens one.
pub const RUNBOOK_OPENED: &str = "priory.runbook.opened";
/// A person closes a runbook that belongs to no batch.
pub const RUNBOOK_CLOSED: &str = "priory.runbook.closed";
/// A runbook's holder ran its count, and the numbers, pull requests or names changed.
pub const COUNT_TAKEN: &str = "priory.count.taken";
/// A runbook's holder ran its count, and nothing changed since the last one it took.
pub const COUNT_SAME: &str = "priory.count.same";
/// A runbook's holder ran its count, and the run failed or printed a count it refused.
pub const COUNT_FAILED: &str = "priory.count.failed";
const LABELED: &str = "github.issues.labeled";
const OPENED: &str = "github.issues.opened";
pub const ISSUE_CLOSED: &str = "github.issues.closed";
pub const ISSUE_COMMENTED: &str = "github.issues.comment";
const PR_OPENED: &str = "github.pull_request.opened";
const PR_LABELED: &str = "github.pull_request.labeled";
pub const PR_CLOSED: &str = "github.pull_request.closed";
pub const REVIEWED: &str = "github.pull_request_review.submitted";
pub const COMMENTED: &str = "github.pull_request.comment";
pub const THREAD_COMMENTED: &str = "github.pull_request_review_comment";
pub const CHECKED: &str = "github.check_run.completed";
pub const CHECK_RUNS: &str = "github.pull_request.check_runs";
/// An open pull request that conflicts with its base, once per head and base tip.
pub const CONFLICTED: &str = "github.pull_request.conflicted";
/// A pull request that conflicted reads mergeable again, or has another base.
pub const CONFLICT_ENDED: &str = "github.pull_request.conflict_ended";
/// An open pull request became a draft, or ready for review, since the intake last said.
pub const DRAFT_STATE: &str = "github.pull_request.draft_state";
/// The types an intake role made by an older version may refuse: the intake goes on without them.
const OPTIONAL: [&str; 3] = [CONFLICTED, CONFLICT_ENDED, DRAFT_STATE];
/// The check runs at the tip of a base branch that an open pull request with a red check merges into.
pub const BRANCH_CHECKS: &str = "github.branch.check_runs";
/// The check run conclusions that count as green, lowercase as a check event carries them.
pub const PASSING: [&str; 3] = ["success", "neutral", "skipped"];

/// How much a check run of `conclusion`, none while it runs, says about the commit, so that it
/// supersedes runs of its check that say less. A cancelled run says least, since a newer run of its
/// workflow usually cancelled it. A skipped or neutral one says less than any other, so it hides no
/// failure, unlike in `gh pr checks`.
pub fn weight(conclusion: Option<&str>) -> u8 {
    match conclusion.map(str::to_ascii_lowercase).as_deref() {
        Some("cancelled") => 0,
        Some("neutral" | "skipped") => 1,
        _ => 2,
    }
}
/// The streams of a repo: the message type each is named after.
const STREAMS: [&str; 4] = [LABELED, OPENED, REVIEWED, CHECKED];
pub(crate) const TASK_REQUESTED: &str = "factory.task.requested";
pub const BASELINE: &str = "factory.intake.baseline";
/// One tick's poll outcome per source, which each runner records as its intake's health.
pub const POLLED: &str = "factory.intake.polled";
const EVERY: Duration = Duration::from_secs(60);
/// How often the intake asks `reload` between two polls.
const RELOAD_EVERY: Duration = Duration::from_secs(1);

/// The counter of the events the intake and the webhooks publish, by source, way and outcome.
pub const EVENTS: &str = "priory.intake.events";
/// The counter of the events a poll published for a source whose webhooks the factory takes.
pub const MISSED: &str = "priory.intake.poll.missed";
/// The counter of failed polls, by source and reason.
pub const FAILURES: &str = "priory.intake.poll.failures";

/// The GitHub types a webhook delivery publishes, which a poll publishes only when it was missed.
const HOOKED_GITHUB: [&str; 8] = [
    OPENED,
    LABELED,
    PR_OPENED,
    PR_LABELED,
    PR_CLOSED,
    REVIEWED,
    COMMENTED,
    THREAD_COMMENTED,
];

/// Counts one event of `source` that arrived `via` a poll or a webhook, by `outcome`: `published`,
/// `duplicate` or `refused`.
pub(crate) fn counted(source: &'static str, via: &'static str, outcome: &'static str) {
    priory_runtime::ticks::count(
        EVENTS,
        &[
            ("priory.source", source),
            ("priory.via", via),
            ("outcome", outcome),
        ],
    );
}

/// Counts one failed poll of `source` from its errors.
fn poll_failed(source: &'static str, errors: &[String]) {
    let reason = failure_reason(errors);
    priory_runtime::ticks::count(FAILURES, &[("priory.source", source), ("reason", reason)]);
}

/// Why a poll failed: `timeout` when one of its calls timed out, else `error`.
fn failure_reason(errors: &[String]) -> &'static str {
    if errors.iter().any(|error| error.contains("timed out after")) {
        "timeout"
    } else {
        "error"
    }
}

/// Publishes a source event a poll of `source` found, and counts it: `published` when the log
/// lacked it, and also `missed` when a webhook should have published it first; `duplicate` when a
/// webhook's report of it holds its id. An event a poll reads again, the log holding the poll's own,
/// counts nothing.
fn publish_polled(
    bus: &dyn Log,
    message: &Message,
    source: &'static str,
    missed: bool,
) -> Result<(), String> {
    if !priory_runtime::ticks::on() {
        return publish(bus, message);
    }
    match held(bus, message)? {
        None => {
            counted(source, "poll", "published");
            if missed {
                priory_runtime::ticks::count(MISSED, &[("priory.source", source)]);
            }
        }
        Some(stored) if stored.data.get("delivery").is_some() => {
            counted(source, "poll", "duplicate");
        }
        Some(_) => {}
    }
    Ok(())
}

/// Publishes `message`, and returns the message the log already held under its id, if any: none
/// when the log appended it.
fn held(bus: &dyn Log, message: &Message) -> Result<Option<Message>, String> {
    let newest = bus
        .messages(OUTPUT, None, 1)
        .map_err(|error| format!("read {OUTPUT}: {error}"))?
        .first()
        .map(|stored| stored.seq);
    let seq = bus
        .publish(OUTPUT, message)
        .map_err(|error| publish_error(&message.kind, &*error))?;
    if newest.is_none_or(|newest| seq > newest) {
        return Ok(None);
    }
    let stored = bus
        .message(seq)
        .map_err(|error| format!("read {OUTPUT}: {error}"))?;
    Ok(Some(stored.message))
}

/// Publishes a webhook delivery's `message` from `source` and counts it, `published` or
/// `duplicate`; returns the message the log already held under its id, if any.
fn publish_delivered(
    bus: &dyn Log,
    message: &Message,
    source: &'static str,
) -> Result<Option<Message>, String> {
    let stored = held(bus, message)?;
    counted(
        source,
        "webhook",
        if stored.is_none() {
            "published"
        } else {
            "duplicate"
        },
    );
    Ok(stored)
}
/// How far back a writer looks for the other writer's report of the same change.
const LOOKBACK_SECONDS: i64 = 7 * 24 * 60 * 60;
const LOOKBACK_MESSAGES: usize = 5000;

/// A repo and the source message type polled for it.
type Stream = (String, &'static str);

/// Where polling stopped, per stream: the highest issue event id for labeled events, the highest
/// issue number for opened issues. A stream without one is still in its baseline.
type Cursors = BTreeMap<Stream, u64>;

/// What a start reads back from the output: see `newest`.
type ReadBack = (BTreeMap<Stream, Message>, Cursors, HashMap<Uuid, Message>);

/// The `factory.intake` declaration, shared with `priory request`, which publishes on it too.
pub fn output() -> Output {
    Output::new(OUTPUT)
        .describe("Priory intake: source events and the tasks they request")
        .types([
            LABELED,
            OPENED,
            ISSUE_CLOSED,
            ISSUE_COMMENTED,
            PR_OPENED,
            PR_LABELED,
            PR_CLOSED,
            REVIEWED,
            COMMENTED,
            THREAD_COMMENTED,
            CHECKED,
            CHECK_RUNS,
            CONFLICTED,
            CONFLICT_ENDED,
            DRAFT_STATE,
            BRANCH_CHECKS,
            reviews::REQUESTED,
            reviews::REMOVED,
            crate::request::REQUESTED,
            schedule::FIRED,
            linear::ENTERED,
            linear::LEFT,
            linear::VIEW_CHANGED,
            linear::CREATED,
            linear::STATE_CHANGED,
            linear::BLOCKERS,
            linear::UPDATED,
            linear::COMMENTED,
            sentry::CREATED,
            figma::COMMENTED,
            cloudwatch::CHANGED,
            honeycomb::FIRED,
            intercom::CREATED,
            slack::POSTED,
            slack::REPLIED,
            TASK_REQUESTED,
            crate::pre::DROPPED,
            debounce::DEBOUNCED,
            BASELINE,
            POLLED,
            TASK_CLAIMED,
            TASK_HELD,
            TASK_OFFERED,
            TASK_DECLINED,
            POOL_RELEASED,
            REQUEST_SETTLED,
            STEP_COST,
            RUN_POSTED,
            PR_MERGED,
            RUNNER_ALIVE,
            RUNNER_WANTED,
            WATCH_POSTED,
            DIOCESE_ALIVE,
            ASK_ANSWERED,
            ASK_DISMISSED,
            ASK_POSTED,
            TASK_POSTED,
            NOTIFY_POSTED,
            JAM_POSTED,
            ASK_APPLIED,
            ASK_COMMENTED,
            ASK_UNCOMMENTED,
            PICTURE_WANTED,
            PICTURE_SENT,
            DETAIL_WANTED,
            DETAIL_SENT,
            SCREEN_WANTED,
            SCREEN_SENT,
            TASK_ACTED,
            TASK_APPLIED,
            REPORT_POSTED,
            REPORT_PICKED,
            REPORT_COMMENTED,
            REPORT_APPLIED,
            ABBOT_STATUS,
            TASK_DROPPED,
            MEMORY_WRITTEN,
            MEMORY_ACCEPTED,
            MEMORY_DROPPED,
            JOURNAL_APPENDED,
            JOURNAL_PUT,
            JOURNAL_PRUNED,
            JOURNAL_COUNTED,
            AUTOPILOT_SET,
            RUNBOOK_STEP,
            RUNBOOK_GATE,
            RUNBOOK_DONE,
            RUNBOOK_NOTE,
            RUNBOOK_ORDER,
            RUNBOOK_OPENED,
            RUNBOOK_CLOSED,
            COUNT_TAKEN,
            COUNT_SAME,
            COUNT_FAILED,
        ])
}

/// A resource an open wait names, `linear:<issue>`, `slack:<channel>:<thread ts>` or
/// `github:<owner/name>#<number>`, and the time of its agent's last prompt: the intake publishes
/// what happens to it from then on.
#[derive(Clone)]
pub struct Watch {
    pub resource: String,
    pub since: Timestamp,
    /// Which the intake reads first when a source limits its reads: 0 for an open wait or hold, 1
    /// for an active task, 2 for a task that ended, 3 for a pull request a task owned that closed in
    /// the last 7 days, whose reviews and comments the intake still reads.
    pub rank: u8,
    /// Whether a pull request step of a runbook names it: a failed read of a repository that only
    /// such watches name stays out of the source's health.
    pub runbook: bool,
}

/// A task's pull request merged recently: the intake reads the check runs at its merge commit on the
/// base branch, since a failing one there is how a merge turns out red.
pub struct Merge {
    pub repo: String,
    pub pull_request: u64,
    pub head_branch: String,
    pub base_branch: String,
    pub commit: String,
    /// When it merged, as the event carried it.
    pub time: String,
}

/// An unread report that a merge is red on its base branch, which the intake marks read once every
/// check that failed there passed on a commit that contains the merge.
pub struct Red {
    /// The report's inbox sequence number.
    pub report: i64,
    pub repo: String,
    pub base_branch: String,
    /// The merge commit.
    pub commit: String,
    pub checks: Vec<RedCheck>,
}

/// A check that failed on a merge commit.
pub struct RedCheck {
    pub name: String,
    /// The slug of the GitHub App that ran it.
    pub app: Option<String>,
    /// The latest failing check run's id.
    pub id: u64,
    /// Every failing check run's page, since two workflows can name a job alike.
    pub urls: Vec<String>,
    /// The other merge commits where every later run of that name and app succeeded, newest first.
    pub passed: Vec<Passed>,
}

/// A commit where every later run of a check's name and app succeeded, with those runs' pages.
pub struct Passed {
    pub sha: String,
    pub urls: Vec<String>,
}

/// What one poll found of each source it polled, `github`, `linear` or `slack`: none when the poll
/// succeeded, else its errors joined by `; `.
pub type Outcomes<'a> = [(&'a str, Option<String>)];

/// Each repository one GitHub poll fetched: none when its fetch succeeded, else its error. It
/// leaves out the errors that name no repository, such as a review poll's or the thread backlog.
pub type Repos = BTreeMap<String, Option<String>>;

/// What the state file holds of this machine's runner: its name, in a factory of several, and what
/// its intake would watch.
pub struct Local {
    pub runner: Option<String>,
    pub watches: Vec<Watch>,
}

/// Reads this machine's state file, given the factory's runner names, or `None` when the intake
/// runs without one.
pub type Watched = fn(&BTreeSet<String>) -> Result<Option<Local>, String>;

/// How many tasks with a key have ended: done, failed or dropped.
pub type Ended = fn(&str) -> Result<u64, String>;

/// Polls the sources until stopped, or once. On each poll it reads the waits, holds, subscriptions
/// and task branches that `watched` reads from this machine's state file and the other runners post
/// on the log, so that the intake polls the Slack threads, Linear issues and pull request
/// repositories they name.
/// `merged` reads the task pull requests merged since the time it is given, to read their merge
/// commits' check runs.
/// `red` reads the unread reports of red merges since the time it is given, and `recovered` marks one read.
/// `health` records each poll's outcomes and the repositories it fetched at the poll's time, and how long a source fails before it
/// reports: `[intake] alarm_after` for a poll, none for a source that cannot start.
/// `ended` lets the Slack shortcut queue a thread again once its task ended.
/// `report` records each `pre` script's failure, or none to mark the trigger's last one read.
/// `reload` runs each second between two polls, except with `once`: when it returns true, `run`
/// returns so its caller can start again on the edited factory.
#[allow(clippy::too_many_arguments)]
pub fn run(
    factory: &Factory,
    once: bool,
    watched: Watched,
    merged: fn(&str) -> Result<Vec<Merge>, String>,
    red: fn(&str) -> Result<Vec<Red>, String>,
    recovered: fn(i64) -> Result<(), String>,
    health: fn(&Outcomes, Option<&Repos>, Timestamp, Duration) -> Result<(), String>,
    ended: Ended,
    report: fn(&str, Option<&str>) -> Result<(), String>,
    reload: &mut dyn FnMut() -> bool,
) -> Result<(), String> {
    priory_runtime::runtime::bound_commands(factory.command_timeout());
    crate::pre::configure(crate::pre::Context {
        dir: factory.dir.clone(),
        bands: factory.bands().into_iter().map(str::to_owned).collect(),
        report: Box::new(move |trigger, failure| {
            if let Err(error) = report(trigger, failure) {
                eprintln!("{error}");
            }
        }),
        store: None,
        beside: Some(crate::pre::Beside::new(
            factory.pre_scripts(),
            factory.log().clone(),
        )),
    });
    let from = |source: &str| -> Vec<(&str, &Trigger)> {
        factory
            .triggers
            .iter()
            .filter(|(_, trigger)| trigger.value.source == source)
            .map(|(name, trigger)| (name.as_str(), &trigger.value))
            .collect()
    };
    let (triggers, schedules) = (from("github"), from("schedule"));
    let debounced: Vec<(&str, &Trigger)> = factory
        .triggers
        .iter()
        .filter(|(_, trigger)| trigger.value.debounce.is_some())
        .map(|(name, trigger)| (name.as_str(), &trigger.value))
        .collect();
    gh::configure(factory);
    // Any trigger's task can open a pull request whose checks and reviews its waits need.
    let repos: BTreeSet<&str> = factory
        .triggers
        .values()
        .filter_map(|trigger| trigger.value.repo.as_deref())
        .collect();
    let linear_triggers = [from("linear"), from("linear.view"), from("linear.project")].concat();
    let slack_triggers = from("slack");
    let review_triggers: Vec<(&str, &Trigger)> = triggers
        .iter()
        .copied()
        .filter(|(_, trigger)| trigger.reviewer.is_some())
        .collect();
    let opened = log::open(factory.log()).map_err(|error| error.to_string())?;
    let bus = opened.as_ref();
    bus.declare(&output()).map_err(|error| error.to_string())?;
    let runners: BTreeSet<String> = factory.runners.keys().cloned().collect();
    let mut postings = watches::Postings::start(bus, &runners, now()?)
        .map_err(|error| format!("read the runners' watches: {error}"))?;
    // A source the triggers need that cannot start, such as one without its key, ends the intake;
    // recording it first lets the desk say why while systemd restarts it.
    let started = |source: &str, error: String| {
        let outcomes = [(source, Some(error.clone()))];
        let recorded = now().and_then(|at| {
            announce(bus, factory, &outcomes, None, at);
            health(&outcomes, None, at, Duration::ZERO)
        });
        if let Err(unrecorded) = recorded {
            eprintln!("{unrecorded}");
        }
        error
    };
    let mut linear = (!linear_triggers.is_empty())
        .then(|| {
            linear::Linear::start(
                bus,
                linear_triggers.clone(),
                factory.linear_blocker_closes(),
            )
        })
        .transpose()
        .map_err(|error| started("linear", error))?;
    let mut reviews = (!review_triggers.is_empty())
        .then(|| reviews::Reviews::start(bus, review_triggers, factory.github_tokens()))
        .transpose()
        .map_err(|error| started("github", error))?;
    let mut slack = (!slack_triggers.is_empty())
        .then(|| slack::Slack::start(bus, slack_triggers.clone()))
        .transpose()
        .map_err(|error| started("slack", error))?;
    if let Some(settings) = factory.slack_shortcut().filter(|_| !once) {
        shortcut::start(&factory.dir, settings, ended).map_err(|error| started("slack", error))?;
    }
    // The loop reports a failing read of the waits; here it only costs those repos their cursors.
    let waiting = watch_list(bus, &mut postings, &runners, watched).unwrap_or_default();
    let resumed: BTreeSet<&str> = repos
        .iter()
        .copied()
        .chain(waiting.iter().filter_map(pull_request_repo))
        .collect();
    let (newest, mut cursors, stored) = newest(bus, &resumed).map_err(|error| error.to_string())?;
    let mut threads = threads::Threads::new(stored);
    resume_pre(bus, factory)?;
    for (stream, source) in newest {
        // A crash may have stopped between this source and its task requests.
        if source.data["baseline"] != true {
            dispatch(bus, &triggers, &source)?;
        }
        if let Some(cursor) = cursors.get_mut(&stream) {
            *cursor = (*cursor).max(position(&source.data, stream.1));
        }
    }
    // shortcut: grows by one id per source event for the life of the process; prune ids of closed
    // pull requests if a long-running intake ever needs it.
    let mut published = HashSet::new();
    // Merge commits that have no check runs past the grace period, so they are not read again.
    let mut unchecked = HashSet::new();
    // Runbook pull requests read by number, so each is asked for once while the intake runs.
    let mut asked = HashSet::new();
    let mut known = pulls::Known::default();
    let mut merging = mergeable::Merging::read(bus)?;
    let mut deployments = deployments::Deployments::read_back(bus)?;
    // Each schedule's last slot published or skipped, so each slot is decided once.
    let mut handled = HashMap::new();
    let mut first = true;
    let mut repeats = repeats::Repeats::default();
    loop {
        let tick = std::time::Instant::now();
        // This poll's errors, which `repeats` logs once and then once an hour.
        let mut logged = Vec::new();
        let watching = match watch_list(bus, &mut postings, &runners, watched) {
            Ok(watching) => watching,
            Err(error) if once => return Err(error),
            Err(error) => {
                logged.push(error);
                Vec::new()
            }
        };
        let names = |source: &str| {
            watching
                .iter()
                .any(|watch| watch.resource.starts_with(source))
        };
        // Each source's errors this poll; a wait starts a source the triggers left off, and a
        // missing key fails that poll only.
        let mut failed: BTreeMap<&'static str, Vec<String>> = BTreeMap::new();
        if linear.is_none() && names("linear:") {
            match linear::Linear::start(bus, Vec::new(), factory.linear_blocker_closes()) {
                Ok(started) => linear = Some(started),
                Err(error) => failed.entry("linear").or_default().push(error),
            }
        }
        if slack.is_none() && names("slack:") {
            match slack::Slack::start(bus, Vec::new()) {
                Ok(started) => slack = Some(started),
                Err(error) => failed.entry("slack").or_default().push(error),
            }
        }
        schedule::fire(bus, &schedules, now()?, first, &mut handled)?;
        first = false;
        let waited = watching.iter().filter_map(pull_request_repo);
        let polled: BTreeSet<&str> = repos.iter().copied().chain(waited).collect();
        let since = since(now()?);
        let (merges, merges_read) = match merged(&since) {
            Ok(merges) => (merges, true),
            Err(error) if once => return Err(error),
            Err(error) => {
                logged.push(error);
                (Vec::new(), false)
            }
        };
        let (found, repo_errors) = fetch(
            &polled,
            &cursors,
            &merges,
            &watching,
            &mut unchecked,
            &mut asked,
            &merging,
        );
        let mut fetched: Repos = polled
            .iter()
            .map(|repo| ((*repo).to_owned(), None))
            .collect();
        let mut errors = Vec::new();
        for (repo, error) in repo_errors {
            fetched.insert(repo.to_owned(), Some(error.clone()));
            // A mistyped repository in a runbook shows on its step, not as the source's alarm.
            if repos.contains(repo) || !runbook_only(&watching, repo) {
                errors.push(error);
            }
        }
        // A publish error ends the intake: its restart recovers the source it left behind.
        let hooked = factory.github_webhook().is_some().then_some(&repos);
        // Recorded once published, so news a failed poll lost is made again by the next one.
        let news: Vec<_> = found
            .iter()
            .flat_map(|polled| &polled.events)
            .filter(|event| OPTIONAL.contains(&event.kind))
            .map(|event| (id(&event.name), event.kind, event.data.clone()))
            .collect();
        let unread = publish_all(
            bus,
            &triggers,
            found,
            &mut cursors,
            &mut published,
            &mut threads,
            hooked,
        )?;
        for (id, kind, data) in news {
            if published.contains(&id) {
                merging.record(id, kind, &data);
            }
        }
        let deployed = deployments.poll(bus, &mut deployments::Gh, &watching, now()?)?;
        let github = failed.entry("github").or_default();
        github.extend(errors);
        github.extend(unread);
        github.extend(deployed);
        // A commit still read may turn another check red, which posts no second report.
        let settled = |red: &Red| {
            merges_read
                && polled.contains(red.repo.as_str())
                && !merges
                    .iter()
                    .any(|merge| merge.repo == red.repo && merge.commit == red.commit)
        };
        let cleared = red(&since).and_then(|reds| {
            for red in reds.iter().filter(|red| settled(red)) {
                match pulls::recovered(red, &mut known) {
                    Ok(true) => recovered(red.report)?,
                    Ok(false) => {}
                    Err(error) => failed.entry("github").or_default().push(error),
                }
            }
            Ok(())
        });
        if let Err(error) = cleared {
            if once {
                return Err(error);
            }
            logged.push(error);
        }
        if let Some(reviews) = &mut reviews {
            let errors = reviews.poll(bus, now()?)?;
            failed.entry("github").or_default().extend(errors);
        }
        if let Some(linear) = &mut linear {
            match linear.fetch(&watching) {
                Ok((polled, errors)) => {
                    linear.publish_all(bus, polled, factory.linear_webhook().is_some())?;
                    failed.entry("linear").or_default().extend(errors);
                }
                Err(error) => failed.entry("linear").or_default().push(error),
            }
        }
        if let Some(Err(error)) = slack.as_mut().map(|slack| slack.poll(bus, &watching)) {
            failed.entry("slack").or_default().push(error);
        }
        // A publish error ends the intake, and its restart fires the groups still due.
        debounce::fire(bus, &debounced, now()?)?;
        let sources = [
            ("github", true),
            ("linear", linear.is_some()),
            ("slack", slack.is_some()),
        ];
        let outcomes: Vec<(&str, Option<String>)> = sources
            .into_iter()
            .filter(|(source, on)| *on || failed.contains_key(source))
            .map(|(source, _)| {
                // A backlog shows in the health but fails no poll, so `--once` still succeeds.
                let backlog = (source == "github").then(|| threads.backlog()).flatten();
                let errors: Vec<String> = failed
                    .get(source)
                    .into_iter()
                    .flatten()
                    .cloned()
                    .chain(backlog)
                    .collect();
                (source, (!errors.is_empty()).then(|| errors.join("; ")))
            })
            .collect();
        for (source, errors) in &failed {
            if !errors.is_empty() {
                poll_failed(source, errors);
            }
        }
        if let Err(error) = crate::pre::errors() {
            crate::pre::finish();
            return Err(error);
        }
        let at = now()?;
        announce(bus, factory, &outcomes, Some(&fetched), at);
        let recorded = health(&outcomes, Some(&fetched), at, factory.intake_alarm_after());
        for error in recorded
            .err()
            .into_iter()
            .chain(failed.into_values().flatten())
        {
            if once {
                return Err(error);
            }
            logged.push(error);
        }
        if once {
            return crate::pre::settle();
        }
        for line in repeats.poll(&logged, std::time::Instant::now()) {
            repeats::log(&line);
        }
        priory_runtime::ticks::record(tick.elapsed());
        let next = std::time::Instant::now() + EVERY;
        while let Some(left) = next.checked_duration_since(std::time::Instant::now()) {
            if reload() {
                crate::pre::finish();
                return Ok(());
            }
            // A firing waits a second for its slot, not the rest of the poll's minute.
            schedule::fire(bus, &schedules, now()?, false, &mut handled)?;
            std::thread::sleep(left.min(RELOAD_EVERY));
        }
    }
}

/// The earliest merge time the intake still reads: `LOOKBACK_SECONDS` before `now`.
fn since(now: Timestamp) -> String {
    let earliest = now.as_second() - LOOKBACK_SECONDS;
    Timestamp::from_second(earliest).map_or_else(
        |_| String::new(),
        |earliest| earliest.strftime("%Y-%m-%dT%H:%M:%SZ").to_string(),
    )
}

/// What the intake watches: this machine's runner's watches from its state file, which is fresher
/// than its posting, and every other runner's newest posting on the log. With no state file, as on
/// a machine that runs no daemon, every runner's posting.
fn watch_list(
    bus: &dyn Log,
    postings: &mut watches::Postings,
    runners: &BTreeSet<String>,
    watched: Watched,
) -> Result<Vec<Watch>, String> {
    postings
        .read(bus, runners)
        .map_err(|error| format!("read the runners' watches: {error}"))?;
    let now = now()?;
    Ok(match watched(runners)? {
        None => postings.watches(runners, None, now),
        Some(local) if runners.len() < 2 => local.watches,
        Some(local) => {
            let others = postings.watches(runners, local.runner.as_deref(), now);
            local.watches.into_iter().chain(others).collect()
        }
    })
}

/// Whether every watch that names `repo` is a runbook's pull request step.
fn runbook_only(watching: &[Watch], repo: &str) -> bool {
    watching
        .iter()
        .filter(|watch| pull_request_repo(watch) == Some(repo))
        .all(|watch| watch.runbook)
}

/// The repository of a pull request wait, `owner/name` from `github:owner/name#42`. A deploy
/// hold's watch polls its environment's deployments alone.
fn pull_request_repo(watch: &Watch) -> Option<&str> {
    let pull = watch.resource.strip_prefix("github:")?;
    if pull.contains("@deploy:") {
        return None;
    }
    pull.split(['#', '@']).next()
}

/// The days after its task ended that feedback on a merged or closed pull request still reaches it.
pub const CLOSED_FEEDBACK_DAYS: u32 = 7;

/// The time: this thread's when a test set one, else `PRIORY_NOW` when set, else the real one.
pub fn now() -> Result<Timestamp, String> {
    priory_runtime::clock::now()
}

/// The newest source event per stream, the baseline position of each stream that finished its
/// baseline, and the reviews that stand for their threads by id, read back newest first.
fn newest(bus: &dyn Log, repos: &BTreeSet<&str>) -> log::Result<ReadBack> {
    let wanted = repos.len() * STREAMS.len();
    let mut reviews = HashMap::new();
    let mut newest = BTreeMap::new();
    let mut baselines = Cursors::new();
    let mut before = None;
    // shortcut: reads back to each stream's baseline marker, once per start; a stored cursor would
    // make this constant once the output is large.
    while baselines.len() < wanted {
        let page = bus.messages(OUTPUT, before, 500)?;
        let Some(oldest) = page.last() else {
            break;
        };
        before = Some(oldest.seq);
        for stored in &page {
            let data = &stored.message.data;
            if threads::wraps(&stored.message.kind, data) {
                reviews.insert(stored.message.id, stored.message.clone());
            }
            // Polling owns its streams' positions; a delivery can arrive out of order, and a trial
            // copy is ahead of what the intake published.
            if data.get("delivery").is_some() || data.get("trial").is_some() {
                continue;
            }
            let Some(repo) = data["repo"].as_str().filter(|repo| repos.contains(repo)) else {
                continue;
            };
            match stored.message.kind.as_str() {
                BASELINE => {
                    let Some(kind) = kind(data["stream"].as_str().unwrap_or_default()) else {
                        continue;
                    };
                    let position = data["position"].as_u64().unwrap_or_default();
                    baselines
                        .entry((repo.to_string(), kind))
                        .or_insert(position);
                }
                other => {
                    if let Some(kind) = kind(other) {
                        newest
                            .entry((repo.to_string(), kind))
                            .or_insert_with(|| stored.message.clone());
                    }
                }
            }
        }
    }
    Ok((newest, baselines, reviews))
}

/// The stream a message type belongs to: issue events, the issues list, reviews or checks.
fn kind(name: &str) -> Option<&'static str> {
    match name {
        PR_LABELED | PR_CLOSED | ISSUE_CLOSED => Some(LABELED),
        PR_OPENED => Some(OPENED),
        _ => STREAMS.into_iter().find(|kind| *kind == name),
    }
}

/// Where a source event stands in its stream: its issue or pull request number in the issues
/// list, its GitHub id otherwise.
fn position(data: &serde_json::Value, kind: &str) -> u64 {
    let number = data.get("issue").unwrap_or(&data["pull_request"]);
    let field = if kind == OPENED {
        number
    } else {
        &data["github_id"]
    };
    field.as_u64().unwrap_or_default()
}

/// What one poll of a stream found: its new events, oldest first, and the highest position seen.
struct Polled {
    stream: Stream,
    events: Vec<Observed>,
    top: Option<u64>,
}

/// Fetches every repo, and the error of each that fails: a failing `gh` publishes nothing for its
/// repo, and the others still publish.
fn fetch<'a>(
    repos: &BTreeSet<&'a str>,
    cursors: &Cursors,
    merges: &[Merge],
    watches: &[Watch],
    unchecked: &mut HashSet<String>,
    asked: &mut HashSet<String>,
    merging: &mergeable::Merging,
) -> (Vec<Polled>, Vec<(&'a str, String)>) {
    let mut polled = Vec::new();
    let mut failed = Vec::new();
    for repo in repos {
        let closed = closed_pulls(watches, repo);
        let unseen = unseen_pulls(watches, repo, asked);
        match issues::fetch_repo(repo, cursors, merges, &closed, &unseen, unchecked, merging) {
            Ok(found) => {
                polled.extend(found);
                asked.extend(
                    unseen
                        .iter()
                        .map(|number| format!("github:{repo}#{number}")),
                );
            }
            Err(error) => failed.push((*repo, error)),
        }
    }
    (polled, failed)
}

/// The open runbook pull requests of `repo` that this intake has not `asked` for by number yet.
fn unseen_pulls(watches: &[Watch], repo: &str, asked: &HashSet<String>) -> BTreeSet<u64> {
    watches
        .iter()
        .filter(|watch| watch.runbook && watch.rank == 1 && !asked.contains(&watch.resource))
        .filter_map(|watch| {
            let pull = watch.resource.strip_prefix("github:")?.strip_prefix(repo)?;
            pull.strip_prefix('#')?.parse().ok()
        })
        .collect()
}

/// The pull requests of `repo` whose task is active or done for under 8 days: the watches of
/// rank 3, whose reviews and comments the poll still reads.
fn closed_pulls(watches: &[Watch], repo: &str) -> BTreeSet<u64> {
    watches
        .iter()
        .filter(|watch| watch.rank == 3)
        .filter_map(|watch| {
            let pull = watch.resource.strip_prefix("github:")?.strip_prefix(repo)?;
            pull.strip_prefix('#')?.parse().ok()
        })
        .collect()
}

/// Publishes what a GitHub poll found. `hooked` holds the repositories a GitHub webhook reports, when
/// the factory takes one, so that an event it should have published first counts as missed.
fn publish_all(
    bus: &dyn Log,
    triggers: &[(&str, &Trigger)],
    polled: Vec<Polled>,
    cursors: &mut Cursors,
    published: &mut HashSet<Uuid>,
    threads: &mut threads::Threads,
    hooked: Option<&BTreeSet<&str>>,
) -> Result<Vec<String>, String> {
    let events = || polled.iter().flat_map(|polled| &polled.events);
    let viewer = viewer(events().map(|event| event.kind));
    let failed = threads.read(bus, events(), published, viewer)?;
    // Taken at the first event a webhook may also report, and held so none publishes meanwhile.
    let mut delivered: Option<(std::fs::File, Vec<Message>)> = None;
    for Polled {
        stream,
        events,
        top,
    } in polled
    {
        let unread = events.iter().any(|event| threads.unread(&id(&event.name)));
        // The newest position a poll copy on the output records for this stream.
        let mut stored = None;
        // Whether the poll skipped a copy of a change a webhook reported first.
        let mut skipped = false;
        for event in events {
            let source = match judge(&event, triggers, viewer, threads, published, unread)? {
                Judged::Unread | Judged::Published => continue,
                Judged::Stored(stored) => {
                    if published.insert(stored.id) {
                        if stored.data.get("delivery").is_some() {
                            counted("github", "poll", "duplicate");
                        }
                        // A crash may have stopped between the review and its task requests.
                        dispatch(bus, triggers, stored)?;
                    }
                    continue;
                }
                Judged::Repeat(id) => {
                    published.insert(id);
                    continue;
                }
                Judged::New(source) => {
                    published.insert(source.id);
                    source
                }
            };
            if CHANGES.contains(&source.kind.as_str()) {
                let (_, delivered) = match &mut delivered {
                    Some(delivered) => delivered,
                    None => delivered.insert((claim()?, recent(bus)?)),
                };
                // A crash may have stopped the webhook between its event and its task requests.
                if let Some(other) = delivered.iter().find(|other| same_change(other, &source)) {
                    counted("github", "poll", "duplicate");
                    dispatch(bus, triggers, other)?;
                    skipped = true;
                    continue;
                }
            }
            let missed = hooked.is_some_and(|repos| repos.contains(event.repo.as_str()))
                && HOOKED_GITHUB.contains(&source.kind.as_str())
                && !event.baseline;
            if let Err(error) = publish_polled(bus, &source, "github", missed) {
                if !skips(&source.kind, &error) {
                    return Err(error);
                }
                // Not published: once the role is fixed, a later poll publishes it.
                published.remove(&source.id);
                refused(&source.kind, &error);
                continue;
            }
            stored = Some(position(&source.data, stream.1));
            dispatch(bus, triggers, &source)?;
        }
        let cursor = cursors.get(&stream).copied();
        let top = top.max(cursor).unwrap_or_default();
        match cursor {
            // Its next poll is still a baseline, so the unread event starts no task then.
            None if unread => continue,
            None => publish(bus, &baseline(&stream, top))?,
            // A start resumes from the output, which holds no copy of a change a webhook reported.
            Some(cursor) if skipped && top > cursor && stored != Some(top) && !unread => {
                publish(bus, &moved(&stream, top))?;
            }
            Some(_) => {}
        }
        cursors.insert(stream, top);
    }
    Ok(failed)
}

/// What a poll makes of one event it read.
enum Judged<'a> {
    /// A review whose comments a later poll reads first.
    Unread,
    /// A review that stands for its thread, already on the output.
    Stored(&'a Message),
    /// Already published: reviews, checks and comments are read again on every poll.
    Published,
    /// An agent's review whose thread comments are all published, with its id.
    Repeat(Uuid),
    /// A source event to publish.
    New(Message),
}

/// Judges `event` as `publish_all` does, given the ids already `published` and whether its
/// stream holds an `unread` review.
fn judge<'t>(
    event: &Observed,
    triggers: &[(&str, &Trigger)],
    viewer: Option<&str>,
    threads: &'t threads::Threads,
    published: &HashSet<Uuid>,
    unread: bool,
) -> Result<Judged<'t>, String> {
    let id = id(&event.name);
    if threads.unread(&id) {
        return Ok(Judged::Unread);
    }
    if let Some(stored) = threads.stored(&id) {
        return Ok(Judged::Stored(stored));
    }
    // Before `message`, so a comment already published asks GitHub nothing. herdr-bus would drop
    // a repeat too.
    if published.contains(&id) {
        return Ok(Judged::Published);
    }
    let thread = threads.thread(&id);
    let source = event.message(triggers, viewer, thread)?;
    let said = |comment: &Uuid| published.contains(comment) || threads.said(comment);
    // `--once` forgets a drop, so an unfinished baseline publishes repeats to make progress.
    let kept = event.baseline && unread;
    if !kept && event.repeats(&source, thread, said) {
        return Ok(Judged::Repeat(source.id));
    }
    Ok(Judged::New(source))
}

/// The types whose webhook id cannot be the poll's, since the payload lacks GitHub's issue event
/// id or issue id, or Linear's history id: each writer compares the change itself with the other's reports.
const CHANGES: [&str; 5] = [
    LABELED,
    PR_LABELED,
    PR_CLOSED,
    PR_OPENED,
    linear::STATE_CHANGED,
];

/// An exclusive lock between the intake and webhook deliveries, held from a change match to the
/// publish it allows, and released when dropped.
fn claim() -> Result<std::fs::File, String> {
    let path = Bus::default_path()
        .map_err(|error| error.to_string())?
        .with_extension("changes.lock");
    let lock = std::fs::File::create(&path)
        .and_then(|file| file.lock().map(|()| file))
        .map_err(|error| format!("lock {}: {error}", path.display()))?;
    Ok(lock)
}

/// Whether the output already holds the other writer's report of `message`'s change.
fn reported(bus: &dyn Log, message: &Message) -> Result<bool, String> {
    if !CHANGES.contains(&message.kind.as_str()) {
        return Ok(false);
    }
    Ok(recent(bus)?.iter().any(|other| same_change(other, message)))
}

/// The source events of `CHANGES` types on the output, as `lately` finds them.
fn recent(bus: &dyn Log) -> Result<Vec<Message>, String> {
    lately(bus, |message| {
        CHANGES.contains(&message.kind.as_str()) && message.data.get("trial").is_none()
    })
}

/// The messages on the output that `wanted` takes, newest first, back 7 days and at most
/// `LOOKBACK_MESSAGES` messages.
fn lately(bus: &dyn Log, wanted: impl Fn(&Message) -> bool) -> Result<Vec<Message>, String> {
    let since = Timestamp::now().as_second() - LOOKBACK_SECONDS;
    let mut found = Vec::new();
    let mut before = None;
    let mut read = 0;
    while read < LOOKBACK_MESSAGES {
        let page = bus
            .messages(OUTPUT, before, 500)
            .map_err(|error| format!("read {OUTPUT}: {error}"))?;
        let Some(oldest) = page.last() else {
            break;
        };
        before = Some(oldest.seq);
        read += page.len();
        let old = oldest.published.as_second() < since;
        found.extend(
            page.into_iter()
                .filter(|stored| stored.published.as_second() >= since)
                .map(|stored| stored.message)
                .filter(|message| wanted(message)),
        );
        if old {
            break;
        }
    }
    Ok(found)
}

/// The ids of every message on the output that `wanted` takes, with no time or count limit.
fn ever(bus: &dyn Log, wanted: impl Fn(&Message) -> bool) -> Result<HashSet<Uuid>, String> {
    let mut found = HashSet::new();
    let mut before = None;
    loop {
        let page = bus
            .messages(OUTPUT, before, 500)
            .map_err(|error| format!("read {OUTPUT}: {error}"))?;
        let Some(oldest) = page.last() else {
            return Ok(found);
        };
        before = Some(oldest.seq);
        found.extend(
            page.iter()
                .filter(|stored| wanted(&stored.message))
                .map(|stored| stored.message.id),
        );
    }
}

/// Whether one writer's `a` and the other's `b` report the same change: same type, issue or pull
/// request and label, and for a label within 60 seconds, for a close at the same second. A pull
/// request opens once.
fn same_change(a: &Message, b: &Message) -> bool {
    let webhook = |message: &Message| message.data.get("delivery").is_some();
    let apart = (a.time.as_second() - b.time.as_second()).abs();
    webhook(a) != webhook(b)
        && a.kind == b.kind
        && a.subject == b.subject
        && a.data["label"] == b.data["label"]
        && a.data["to"] == b.data["to"]
        && match a.kind.as_str() {
            PR_CLOSED => apart == 0,
            PR_OPENED => true,
            _ => apart <= 60,
        }
}

/// Marks the end of a stream's baseline, even when its first page held no event.
fn baseline((repo, kind): &Stream, position: u64) -> Message {
    let data = json!({ "repo": repo, "stream": kind, "position": position });
    Message::new(BASELINE, data)
        .id(id(&format!("{BASELINE}:{repo}:{kind}")))
        .subject(format!("{repo} {kind}"))
}

/// Marks where a stream stands after a poll skipped a webhook-reported change past its copies.
fn moved(stream: &Stream, position: u64) -> Message {
    let (repo, kind) = stream;
    baseline(stream, position).id(id(&format!("{BASELINE}:{repo}:{kind}:{position}")))
}

/// Publishes a webhook's `message` and its task requests, and whether the output lacked the
/// message: a redelivery or replay of the same body finds it there. Task request ids derive from
/// the message id, so dispatching the stored message again publishes none twice, completes a
/// dispatch that failed, and ignores triggers added since.
fn publish_new(
    bus: &dyn Log,
    triggers: &[(&str, &Trigger)],
    message: &Message,
    source: &'static str,
) -> Result<bool, String> {
    match publish_delivered(bus, message, source)? {
        None => {
            dispatch(bus, triggers, message)?;
            Ok(true)
        }
        Some(stored) => {
            dispatch(bus, triggers, &stored)?;
            Ok(false)
        }
    }
}

fn accepted(outcome: &str) -> Reply {
    Reply::json(202, json!({ "outcome": outcome }).to_string())
}

/// Queues the `pre` script of each recent source event a trigger has not decided, oldest first: a
/// stopped intake may have published the event and not the decision. A webhook's copy is the
/// server's to decide.
fn resume_pre(bus: &dyn Log, factory: &Factory) -> Result<(), String> {
    let scripted: Vec<(&str, &Trigger)> = factory
        .triggers
        .iter()
        .filter(|(_, trigger)| trigger.value.pre.is_some())
        .map(|(name, trigger)| (name.as_str(), &trigger.value))
        .collect();
    if scripted.is_empty() {
        return Ok(());
    }
    let decision = |message: &Message| {
        [TASK_REQUESTED, crate::pre::DROPPED, debounce::DEBOUNCED].contains(&message.kind.as_str())
    };
    let source = |message: &Message| {
        message.data["triggers"].is_array()
            && message.data["baseline"] != true
            && message.data.get("delivery").is_none()
            && message.data.get("trial").is_none()
    };
    let (decided, sources): (Vec<Message>, Vec<Message>) =
        lately(bus, |message| decision(message) || source(message))?
            .into_iter()
            .partition(decision);
    // A debounced event's decision is the record of the group it joined.
    crate::pre::decided(
        decided
            .iter()
            .filter_map(|message| match message.kind.as_str() {
                debounce::DEBOUNCED => debounce::decided(message),
                _ => Some(message.id),
            }),
    );
    for source in sources.iter().rev() {
        dispatch(bus, &scripted, source)?;
    }
    Ok(())
}

/// Publishes a task request for each trigger the source names, among those still defined, or what
/// its `pre` script decided instead.
fn dispatch(bus: &dyn Log, triggers: &[(&str, &Trigger)], source: &Message) -> Result<(), String> {
    let named = source.data["triggers"].as_array().into_iter().flatten();
    for name in named.filter_map(|name| name.as_str()) {
        if let Some((name, trigger)) = triggers.iter().find(|(other, _)| *other == name) {
            let request = request_for(name, trigger, source);
            start(bus, name, trigger, source, request)?;
        }
    }
    Ok(())
}

/// Publishes `request`, which trigger `name` built from `source`, or what its `pre` script decided
/// instead.
fn start(
    bus: &dyn Log,
    name: &str,
    trigger: &Trigger,
    source: &Message,
    request: Message,
) -> Result<(), String> {
    match crate::pre::apply(name, trigger, source, request)? {
        Some(decision) => decided(bus, name, Some(trigger), source, decision),
        None => Ok(()),
    }
}

/// Publishes `decision`, what trigger `name` and its `pre` script decided for `source`. A request
/// of a debounced trigger joins its group instead; a removed trigger's is published as it is.
pub fn decided(
    bus: &dyn Log,
    name: &str,
    trigger: Option<&Trigger>,
    source: &Message,
    decision: Message,
) -> Result<(), String> {
    match trigger.and_then(|trigger| trigger.debounce.as_ref()) {
        Some(debounce) if decision.kind == TASK_REQUESTED => {
            debounce::arrive(bus, name, debounce, source, decision)
        }
        _ => publish(bus, &decision),
    }
}

/// The task request trigger `name` builds from `source`, before its `pre` script.
pub fn request_for(name: &str, trigger: &Trigger, source: &Message) -> Message {
    let data = &source.data;
    let number = data.get("issue").unwrap_or(&data["pull_request"]);
    let repo = data["repo"].as_str().unwrap_or_default();
    let key = match (number.as_str(), data["channel"].as_str()) {
        (Some(issue), _) if source.kind == sentry::CREATED => format!("sentry:{issue}"),
        _ if source.kind == figma::COMMENTED => {
            format!("figma:{}", data["file"].as_str().unwrap_or_default())
        }
        _ if source.kind == cloudwatch::CHANGED => {
            format!("cloudwatch:{}", data["alarm"].as_str().unwrap_or_default())
        }
        _ if source.kind == honeycomb::FIRED => {
            format!("honeycomb:{}", data["trigger"].as_str().unwrap_or_default())
        }
        _ if source.kind == intercom::CREATED => format!(
            "intercom:{}",
            data["conversation"].as_str().unwrap_or_default()
        ),
        _ if source.kind == reviews::REQUESTED => {
            review_key(repo, number, data["reviewer"].as_str().unwrap_or_default())
        }
        _ if source.kind == schedule::FIRED => {
            return schedule::request(name, trigger, source);
        }
        (_, Some(channel)) => format!(
            "slack:{channel}:{}",
            data["ts"].as_str().unwrap_or_default()
        ),
        (Some(identifier), _) => format!("linear:{identifier}"),
        (None, None) => format!("github:{repo}#{number}"),
    };
    task_requested(name, trigger, source, key)
}

/// What `try_trigger` published.
#[derive(Debug, PartialEq)]
pub enum Tried {
    /// A staged task request with this key.
    Requested(String),
    /// The trigger's `pre` script dropped the request.
    Dropped,
    /// No new event matched the trigger.
    Nothing,
}

/// Polls trigger `name`'s repository once, as the intake would, and publishes a trial copy of the
/// oldest new event the trigger matches, then its task request, staged. It moves no stream's
/// position, so the intake still publishes that event, for every trigger, itself.
pub fn try_trigger(factory: &Factory, name: &str) -> Result<Tried, String> {
    let trigger = factory
        .triggers
        .get(name)
        .map(|trigger| &trigger.value)
        .ok_or_else(|| format!("no trigger {name}"))?;
    let repo = match (trigger.source.as_str(), &trigger.reviewer, &trigger.repo) {
        ("github", None, Some(repo)) => repo.as_str(),
        (source, reviewer, _) => {
            let kind = if reviewer.is_some() {
                "review request"
            } else {
                source
            };
            return Err(format!(
                "trigger {name} is a {kind} trigger, and priory trigger try polls only GitHub issue and pull request triggers"
            ));
        }
    };
    priory_runtime::runtime::bound_commands(factory.command_timeout());
    crate::pre::configure(crate::pre::Context {
        dir: factory.dir.clone(),
        bands: factory.bands().into_iter().map(str::to_owned).collect(),
        report: Box::new(|trigger, failure| {
            if let Some(failure) = failure {
                eprintln!("the pre script of trigger {trigger} failed: {failure}");
            }
        }),
        store: None,
        beside: None,
    });
    gh::configure(factory);
    let opened = log::open(factory.log()).map_err(|error| error.to_string())?;
    let bus = opened.as_ref();
    bus.declare(&output()).map_err(|error| error.to_string())?;
    let (newest, mut cursors, stored) =
        newest(bus, &BTreeSet::from([repo])).map_err(|error| error.to_string())?;
    for (stream, source) in newest {
        if let Some(cursor) = cursors.get_mut(&stream) {
            *cursor = (*cursor).max(position(&source.data, stream.1));
        }
    }
    let polled = issues::fetch_repo(
        repo,
        &cursors,
        &[],
        &BTreeSet::new(),
        &BTreeSet::new(),
        &mut HashSet::new(),
        &mergeable::Merging::default(),
    )?;
    let events = || polled.iter().flat_map(|polled| &polled.events);
    let viewer = viewer(events().map(|event| event.kind));
    // The intake rereads comments and reviews on every poll, however old, and the log's id
    // dedup skips what it published: a trial copy has its own id, so it reads the whole output.
    let published = ever(bus, |message| message.data["repo"] == repo)?;
    let mut threads = threads::Threads::new(stored);
    for error in threads.read(bus, events(), &published, viewer)? {
        eprintln!("{error}");
    }
    let triggers = [(name, trigger)];
    let mut matched = Vec::new();
    for polled in &polled {
        let unread = polled
            .events
            .iter()
            .any(|event| threads.unread(&id(&event.name)));
        for event in &polled.events {
            let judged = judge(event, &triggers, viewer, &threads, &published, unread)?;
            let Judged::New(source) = judged else {
                continue;
            };
            if source.data["triggers"] != json!([]) && !reported(bus, &source)? {
                matched.push((source, &event.name));
            }
        }
    }
    let Some((mut source, event)) = matched.into_iter().min_by_key(|(source, _)| source.time)
    else {
        return Ok(Tried::Nothing);
    };
    source.id = id(&format!("try:{event}"));
    source.data["trial"] = json!(true);
    let request = request_for(name, trigger, &source);
    publish(bus, &source)?;
    let Some(mut decided) = crate::pre::apply(name, trigger, &source, request)? else {
        return Ok(Tried::Dropped);
    };
    if decided.kind != TASK_REQUESTED {
        publish(bus, &decided)?;
        return Ok(Tried::Dropped);
    }
    decided.data["staged"] = json!(true);
    publish(bus, &decided)?;
    Ok(Tried::Requested(
        decided.data["key"].as_str().unwrap_or_default().to_owned(),
    ))
}

/// Marks a GitHub comment or review `own` when `viewer`, the login a worker's `gh` posts as, wrote
/// it, and `agent` when it is also marked `AGENT_COMMENT`: the person shares that login, so their
/// unmarked comment is theirs. A review that stands for its `thread` is marked when every comment
/// there is. Unmarked while `gh` cannot say who it is. A person's review that Priory copied to
/// GitHub, `own` and marked `REVIEW_MARK`, is `copy` and `agent` too, so it comes back as nothing new.
fn mark_own(message: &mut Message, viewer: Option<&str>, thread: &[serde_json::Value]) {
    if !FEEDBACK.contains(&message.kind.as_str()) {
        return;
    }
    if let Some(viewer) = viewer {
        let own = message.data["actor"] == viewer;
        let holds = |mark: &str| {
            let marked = |said: &serde_json::Value| {
                said["body"]
                    .as_str()
                    .is_some_and(|body| body.contains(mark))
            };
            marked(&message.data) || (!thread.is_empty() && thread.iter().all(marked))
        };
        let copy = own && holds(priory_runtime::runtime::REVIEW_MARK);
        let agent = copy || (own && holds(priory_runtime::runtime::AGENT_COMMENT));
        message.data["own"] = json!(own);
        message.data["agent"] = json!(agent);
        if copy {
            message.data["copy"] = json!(true);
        }
    }
}

/// The types `mark_own` marks.
pub const FEEDBACK: [&str; 4] = [COMMENTED, THREAD_COMMENTED, REVIEWED, ISSUE_COMMENTED];

/// The login `gh` runs as, asked only when one of `kinds` is feedback.
fn viewer(mut kinds: impl Iterator<Item = &'static str>) -> Option<&'static str> {
    let feedback = kinds.any(|kind| FEEDBACK.contains(&kind));
    feedback.then(gh::viewer).flatten()
}

/// Publishes one tick's poll outcomes on a Postgres log, which each runner records as its intake's
/// health. A herdr-bus log never leaves this machine, whose state `health` already writes.
fn announce(
    bus: &dyn Log,
    factory: &Factory,
    outcomes: &Outcomes,
    repos: Option<&Repos>,
    at: Timestamp,
) {
    if factory.log().backend != Backend::Postgres {
        return;
    }
    let sources: serde_json::Map<String, serde_json::Value> = outcomes
        .iter()
        .map(|(source, error)| ((*source).to_owned(), json!(error)))
        .collect();
    let second = at.strftime("%Y-%m-%dT%H:%M:%SZ");
    let host = priory_runtime::room::hostname().unwrap_or_else(|| "?".to_owned());
    let mut data = json!({ "host": host, "sources": sources });
    if let Some(repos) = repos {
        data["repos"] = json!(repos);
    }
    let message = Message::new(POLLED, data)
        .id(id(&format!("{POLLED}:{host}:{second}")))
        .subject("intake")
        .time(at);
    // An intake role made before this type refuses it, and the intake still polls.
    if let Err(error) = publish(bus, &message) {
        eprintln!("priory intake: {error}");
    }
}

fn publish(bus: &dyn Log, message: &Message) -> Result<(), String> {
    bus.publish(OUTPUT, message)
        .map(drop)
        .map_err(|error| publish_error(&message.kind, &*error))
}

/// What a failed publish of a type the log's role refuses says.
const REFUSED: &str = "the log's Postgres role may not publish it";

/// What a failed publish of a `kind` message says: on a Postgres role made by an older version,
/// which may not publish that type yet, the SQL to rerun.
pub fn publish_error(kind: &str, error: &(dyn std::error::Error + 'static)) -> String {
    if error.to_string().contains("row-level security") {
        return format!(
            "publish {kind} on {OUTPUT}: {REFUSED}, as a role made by an older version: rerun the \
             SQL `priory log intake-role ROLE` prints, as an admin of the log's database ({error})"
        );
    }
    format!("publish on {OUTPUT}: {error}")
}

/// The optional types a role refused, each named once per process.
static REFUSED_TYPES: Mutex<BTreeSet<&'static str>> = Mutex::new(BTreeSet::new());

/// Says once per type that the log's role refused `kind`, with `error`, and that the intake goes on.
fn refused(kind: &str, error: &str) {
    let Some(kind) = OPTIONAL.into_iter().find(|optional| *optional == kind) else {
        return;
    };
    let mut said = REFUSED_TYPES
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if said.insert(kind) {
        eprintln!("priory intake: {error}; it goes on without {kind} events");
    }
}

/// Whether the intake goes on past the failed publish of a `kind` message that `error` says: an
/// optional type that a role made by an older version refuses.
pub fn skips(kind: &str, error: &str) -> bool {
    OPTIONAL.contains(&kind) && error.contains(REFUSED)
}

/// One GitHub event the intake publishes, oldest first within its stream.
struct Observed {
    kind: &'static str,
    /// The name of its UUIDv5.
    name: String,
    repo: String,
    number: u64,
    label: Option<String>,
    /// From the first poll of its stream, which requests tasks only for `backfill` triggers.
    baseline: bool,
    /// Every field but `baseline` and `triggers`.
    data: serde_json::Value,
}

impl Observed {
    /// `thread` holds the comments a review stands for, as `Observed::read_thread` reads them.
    fn message(
        &self,
        triggers: &[(&str, &Trigger)],
        viewer: Option<&str>,
        thread: &[serde_json::Value],
    ) -> Result<Message, String> {
        let raw = self.data["time"].as_str().unwrap_or_default();
        let time: Timestamp = raw
            .parse()
            .map_err(|error| format!("GitHub time `{raw}`: {error}"))?;
        let mut data = self.data.clone();
        data["baseline"] = json!(self.baseline);
        let write_access = self.write_access();
        if let Some(write_access) = write_access {
            data["write_access"] = json!(write_access);
        }
        let url = self.data["url"].as_str().unwrap_or_default().to_string();
        let (link, subject) = match self.kind {
            BRANCH_CHECKS => (
                "commit",
                format!(
                    "{}@{}",
                    self.repo,
                    self.data["branch"].as_str().unwrap_or("?")
                ),
            ),
            kind if kind.starts_with("github.issues.") => {
                ("issue", format!("{}#{}", self.repo, self.number))
            }
            _ => ("pull_request", format!("{}#{}", self.repo, self.number)),
        };
        let mut message = Message::new(self.kind, data)
            .id(id(&self.name))
            .subject(subject)
            .time(time)
            .link(link, &url);
        mark_own(&mut message, viewer, thread);
        // An agent's comment must not start a task, or its task could restart itself.
        let agent = message.data["agent"] == true;
        let outsider = write_access == Some(false);
        message.data["triggers"] = json!(self.matching(triggers, agent, outsider));
        Ok(message)
    }

    /// Whether the author of a comment or review has write access to the repository, when GitHub
    /// gave its `association`. A bot keeps the association's answer, with no lookup.
    fn write_access(&self) -> Option<bool> {
        let association = self.data["association"].as_str()?;
        if self.data["bot"] == true {
            return Some(permission::TRUSTED.contains(&association));
        }
        let actor = self.data["actor"].as_str().unwrap_or_default();
        Some(permission::write_access(&self.repo, actor, association))
    }

    fn matching<'a>(
        &self,
        triggers: &[(&'a str, &Trigger)],
        agent: bool,
        outsider: bool,
    ) -> Vec<&'a str> {
        let field = |name: &str| self.data[name].as_str();
        let matches = |trigger: &Trigger| {
            let filter = |key: &str| {
                let value = trigger.filter.as_ref().and_then(|filter| filter.get(key));
                value.and_then(FilterValue::one)
            };
            // A bot's review starts a task only for a trigger that names the bot.
            let commenter = match filter("commenter") {
                Some(commenter) => field("actor") == Some(commenter),
                None => self.data["bot"] != true,
            };
            trigger.repo.as_deref() == Some(self.repo.as_str())
                && format!("github.{}", trigger.on) == self.kind
                && filter("label").is_none_or(|label| self.label.as_deref() == Some(label))
                && filter("author").is_none_or(|author| field("author") == Some(author))
                && commenter
                && !outsider
                && !agent
                && (self.data["open"] != false || trigger.closed == Some(true))
                && (!self.baseline || trigger.backfill == Some(true))
        };
        triggers
            .iter()
            .filter(|(_, trigger)| matches(trigger))
            .map(|(name, _)| *name)
            .collect()
    }
}

pub(crate) fn task_requested(
    name: &str,
    trigger: &Trigger,
    source: &Message,
    key: String,
) -> Message {
    let mut data = json!({
        "workflow": trigger.workflow,
        "key": key,
        "band": trigger.band,
        "lane": trigger.lane,
        "trigger": name,
        "source": source.id.to_string(),
    });
    for field in ["team", "project", "order"] {
        if let Some(value) = source.data.get(field) {
            data[field] = value.clone();
        }
    }
    // A review request names no repository in its trigger: its task works in the pull request's.
    if source.kind == reviews::REQUESTED {
        data["repo"] = source.data["repo"].clone();
    }
    if let Some(hold) = &trigger.hold {
        data["hold"] = json!(hold);
    }
    if let Some(labels) = trigger.labels.as_ref().filter(|labels| !labels.is_empty()) {
        data["labels"] = json!(labels);
    }
    if let Some(subject) = crate::subjects::of_key(&key) {
        data["subjects"] = json!([subject]);
    }
    Message::new(TASK_REQUESTED, data)
        .id(request_id(name, source.id))
        .subject(key)
        .time(source.time)
}

/// The key of the task that reviews pull request `number` of `repo` for `reviewer`.
pub fn review_key(repo: &str, number: impl std::fmt::Display, reviewer: &str) -> String {
    format!("github:{repo}:pulls/{number}:review:{reviewer}")
}

/// The id of trigger `trigger`'s task request for source event `source`. A `pre` script's drop
/// of that request takes the same id.
pub fn request_id(trigger: &str, source: Uuid) -> Uuid {
    id(&format!("{TASK_REQUESTED}:{trigger}:{source}"))
}

/// UUIDv5 in Priory's namespace, so a retried publish keeps its id.
pub(crate) fn id(name: &str) -> Uuid {
    let namespace = Uuid::new_v5(
        &Uuid::NAMESPACE_URL,
        b"https://github.com/maxence-lefebvre/priory/intake",
    );
    Uuid::new_v5(&namespace, name.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_runbook_pull_request_is_read_by_number_once_while_its_runbook_has_it_open() {
        let watch = |resource: &str, rank, runbook| Watch {
            resource: resource.to_owned(),
            since: Timestamp::UNIX_EPOCH,
            rank,
            runbook,
        };
        let watches = [
            watch("github:o/n#1", 1, true),
            watch("github:o/n#2", 3, true),
            watch("github:o/n#3", 1, false),
            watch("github:o/nx#4", 1, true),
        ];
        let mut asked = HashSet::new();

        assert_eq!(unseen_pulls(&watches, "o/n", &asked), BTreeSet::from([1]));
        asked.insert("github:o/n#1".to_owned());
        assert_eq!(unseen_pulls(&watches, "o/n", &asked), BTreeSet::new());
        assert!(runbook_only(&watches[..2], "o/n") && !runbook_only(&watches, "o/n"));
    }

    #[test]
    fn a_published_comment_is_judged_with_no_permission_lookup() {
        let comment = Observed {
            kind: COMMENTED,
            name: "github:owner/repo:issues/comments:9101".to_owned(),
            repo: "owner/repo".to_owned(),
            number: 43,
            label: None,
            baseline: false,
            data: json!({
                "time": "2026-12-03T07:55:38Z",
                "actor": "published-judge",
                "association": "CONTRIBUTOR",
                "github_id": 9101,
            }),
        };
        let threads = threads::Threads::new(HashMap::new());
        let before = permission::lookups();
        let published = HashSet::from([id(&comment.name)]);
        let judged = judge(&comment, &[], None, &threads, &published, false).unwrap();
        assert!(matches!(judged, Judged::Published));
        assert_eq!(permission::lookups(), before);
        let judged = judge(&comment, &[], None, &threads, &HashSet::new(), false).unwrap();
        assert!(matches!(judged, Judged::New(_)));
        assert_eq!(permission::lookups(), before + 1);
    }

    #[test]
    fn only_an_intake_on_a_postgres_log_publishes_its_polls() {
        let dir = std::env::temp_dir().join(format!("priory-announce-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let bus = Bus::open(&dir.join("bus.db")).unwrap();
        bus.declare(&output()).unwrap();
        let at: Timestamp = "2026-12-03T07:55:38Z".parse().unwrap();
        let outcomes = [("github", None), ("slack", Some("not_authed".to_owned()))];
        let polled = |toml: &str| {
            std::fs::write(dir.join("factory.toml"), toml).unwrap();
            announce(
                &bus,
                &priory_factory::factory::load(&dir).0,
                &outcomes,
                None,
                at,
            );
            Log::messages(&bus, OUTPUT, None, 10).unwrap()
        };

        assert!(polled("name = \"demo\"\n").is_empty());
        let published = polled("name = \"demo\"\n[log]\nbackend = \"postgres\"\n");

        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(published.len(), 1);
        assert_eq!(published[0].message.kind, POLLED);
        assert_eq!(published[0].message.time, at);
        assert_eq!(
            published[0].message.data,
            json!({
                "host": priory_runtime::room::hostname().unwrap_or_else(|| "?".to_owned()),
                "sources": { "github": null, "slack": "not_authed" },
            })
        );
    }

    #[test]
    fn a_poll_with_a_timed_out_call_fails_by_timeout_and_any_other_by_error() {
        let errors = |texts: &[&str]| {
            texts
                .iter()
                .map(|text| (*text).to_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            failure_reason(&errors(&[
                "gh api repos/a/b/issues failed: HTTP 404",
                "gh api graphql: timed out after 300s",
            ])),
            "timeout"
        );
        assert_eq!(failure_reason(&errors(&["HTTP 502"])), "error");
    }

    #[test]
    fn a_linear_poll_misses_what_the_webhook_reports_and_nothing_else() {
        let event = |kind: &str, data: serde_json::Value| Message::new(kind, data);
        let reports = linear_webhook::reports;
        assert!(reports(&event(
            linear::CREATED,
            json!({ "baseline": false })
        )));
        assert!(reports(&event(
            linear::STATE_CHANGED,
            json!({ "baseline": false })
        )));
        assert!(!reports(&event(
            linear::CREATED,
            json!({ "baseline": true })
        )));
        assert!(!reports(&event(
            linear::COMMENTED,
            json!({ "triggers": [] })
        )));
        assert!(reports(&event(
            linear::COMMENTED,
            json!({ "triggers": ["t"] })
        )));
        assert!(!reports(&event("linear.issue.entered", json!({}))));
    }
}

#[cfg(test)]
pub(crate) mod fuzz {
    use proptest::prelude::*;
    use serde_json::{Value, json};

    fn key() -> impl Strategy<Value = String> {
        prop_oneof![
            "[a-z_]{1,8}",
            proptest::sample::select(vec![
                "inverseRelations",
                "pageInfo",
                "hasNextPage",
                "nodes",
                "type",
                "issue",
                "state",
                "identifier",
                "created_at",
                "updated_at",
                "closed_at",
                "submitted_at",
                "private_metadata",
                "html_url",
                "id",
                "number",
                "title",
                "user",
                "login",
                "body",
                "labels",
                "name",
                "head",
                "base",
                "ref",
                "sha",
                "merged",
                "repository",
            ])
            .prop_map(str::to_owned),
        ]
    }

    /// Any JSON value, leaning on the keys, strings and numbers the mappers read.
    pub(crate) fn json_value() -> impl Strategy<Value = Value> {
        let leaf = prop_oneof![
            Just(Value::Null),
            any::<bool>().prop_map(Value::from),
            any::<u64>().prop_map(Value::from),
            any::<i64>().prop_map(Value::from),
            any::<f64>().prop_map(|number| json!(number)),
            Just(json!("2026-01-01T00:00:00Z")),
            Just(json!("open")),
            Just(json!("https://github.com/o/r/pull/1")),
            "\\PC{0,40}".prop_map(Value::from),
            proptest::collection::vec(any::<char>(), 0..400)
                .prop_map(|chars| Value::from(chars.into_iter().collect::<String>())),
        ];
        leaf.prop_recursive(6, 64, 6, |inner| {
            prop_oneof![
                proptest::collection::vec(inner.clone(), 0..5).prop_map(Value::Array),
                proptest::collection::vec((key(), inner), 0..5)
                    .prop_map(|pairs| Value::Object(pairs.into_iter().collect())),
            ]
        })
    }
}
