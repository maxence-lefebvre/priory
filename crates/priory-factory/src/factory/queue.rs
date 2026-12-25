//! The `[queue]`, `[cloud]`, `[intake]`, `[memory]` and `[sweep]` tables, and the built-in workflows.

use super::{Resource, duration, size};
use schemars::JsonSchema;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::time::Duration;

/// How the daemon frees room: the built-in worktree sweep, the person's scripts, and the sweeper
/// agent it starts when they do not free enough.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Sweep {
    /// How often the built-in worktree sweep runs; every 10 minutes when unset.
    #[serde(default, deserialize_with = "duration")]
    #[schemars(with = "String", regex(pattern = r"^0*[1-9][0-9]*[smhd]$"))]
    pub every: Option<Duration>,
    /// Scripts run when the resource they name stalls the queue.
    #[serde(default)]
    pub scripts: Vec<Script>,
    /// How long the queue stays stalled after its scripts ran before the sweeper starts; 30 minutes
    /// when unset.
    #[serde(default, deserialize_with = "duration")]
    #[schemars(with = "String", regex(pattern = r"^0*[1-9][0-9]*[smhd]$"))]
    pub after: Option<Duration>,
    /// The agent of the built-in `sweep` workflow; no sweeper starts without one.
    pub agent: Option<String>,
    /// The repository the sweeper works in and files its issue on, a GitHub `owner/name`.
    pub repo: Option<String>,
    /// The free disk under which the sweep deletes idle tasks' build output; 20 % of the disk,
    /// at most 40 GB, when unset.
    #[serde(default, deserialize_with = "size")]
    #[schemars(
        with = "String",
        regex(pattern = r"^(?=[^KMGT]*[1-9])([0-9]+(\.[0-9]*)?|\.[0-9]+)(KB|MB|GB|TB)$")
    )]
    pub reclaim: Option<u64>,
}

/// The variables `gh` reads a token from, which no `[intake] github_tokens` entry may name.
pub const GH_TOKEN_VARIABLES: [&str; 4] = [
    "GH_TOKEN",
    "GITHUB_TOKEN",
    "GH_ENTERPRISE_TOKEN",
    "GITHUB_ENTERPRISE_TOKEN",
];

/// `[intake]`: how the intake treats a failing poll.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct IntakeSettings {
    /// How long a source's polls fail before the intake posts its report, which the desk ranks as
    /// an alarm; 15 minutes when unset. Until then the desk shows only its banner.
    #[serde(default, deserialize_with = "duration")]
    #[schemars(with = "String", regex(pattern = r"^0*[1-9][0-9]*[smhd]$"))]
    pub alarm_after: Option<Duration>,
    /// The environment variable that holds the GitHub token for each repository owner, such as
    /// `{ acme = "GH_TOKEN_ACME" }`. A value of `@<path>` in the variable names a file read at each
    /// call. An owner not listed uses `GH_TOKEN`.
    #[serde(default)]
    #[schemars(extend("additionalProperties" = { "type": "string", "pattern": "^[A-Za-z_][A-Za-z0-9_]*$" }))]
    pub github_tokens: BTreeMap<String, String>,
    /// The GitHub login the runners' `gh` posts as, which marks a comment or review `own`; the
    /// login of the intake's own `gh` when unset. Set it when the intake reads as a GitHub App.
    pub github_login: Option<String>,
    /// The host name of the one machine that runs `priory intake`, such as the diocese's. When
    /// unset, the intake runs on any machine.
    #[schemars(regex(pattern = r"^[A-Za-z0-9][A-Za-z0-9.-]*$"))]
    pub host: Option<String>,
    /// When a Linear blocker stops blocking: `closed` once its issue is completed or canceled,
    /// `released` once a completed issue is also in a release at a completed stage.
    #[serde(default)]
    pub linear_blocker_closes: BlockerCloses,
    /// How many `pre` scripts the intake, and apart from it the server, run at once; 4 when unset.
    /// One trigger runs one script at a time, in the order of its events.
    pub pre_scripts: Option<std::num::NonZeroU32>,
}

/// When a Linear blocker stops blocking the issues it blocks.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum BlockerCloses {
    /// Once its issue is completed or canceled.
    #[default]
    Closed,
    /// Once its issue is canceled, or completed and in a release at a completed stage.
    Released,
}

/// `[cloud]`: the bounds of cloud runs, which take no room and whose cost Priory cannot read.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Cloud {
    /// How many cloud runs a runner has at once, 4 when unset. Past it, a task waits to start one.
    pub max: Option<std::num::NonZeroU32>,
    /// How many cloud sessions one task may start, 10 when unset. Past it, the task blocks.
    pub sessions: Option<std::num::NonZeroU32>,
    /// Whether each cloud run gets a run grant and reaches `ask`, `wait` and `result` through the
    /// diocese's gateway. False when unset: a cloud run reports by its branch push only.
    #[serde(default)]
    pub gateway: bool,
    /// The gateway's public MCP endpoint, such as `https://diocese.example/mcp`, which a cloud
    /// session connects to. `gateway = true` needs it.
    pub gateway_url: Option<String>,
}

/// `[memory]`: how long a command waits in the memory gate.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MemoryGate {
    /// How long `priory memory acquire` without `--timeout` waits for its grant before it exits 75
    /// and says to run the command on CI, below 1 hour; it never does when unset.
    #[serde(default, deserialize_with = "duration")]
    #[schemars(with = "String", regex(pattern = r"^0*[1-9][0-9]*[smh]$"))]
    pub give_up_after: Option<Duration>,
}

/// How the queue orders tasks.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Queue {
    /// Whether a task waits for an earlier active task that changes the same files; true when unset.
    #[serde(default = "on")]
    pub overlap: bool,
    /// Path globs of generated files, such as lockfiles, that never count toward an overlap;
    /// none when unset.
    #[serde(default)]
    pub overlap_ignore: Vec<String>,
    /// The bands whose waiting head may stop a run of a lower band at the end of its turn; none
    /// when unset.
    #[serde(default)]
    pub preempt: Vec<String>,
    /// How many pull requests of a lane, or of a batch, may wait for a person before its new tasks
    /// wait to start; no limit when unset. A task of the first band never waits.
    #[serde(default)]
    pub review_limit: Option<std::num::NonZeroU32>,
    /// How long a lane's or a batch's count stays at its review limit before the desk shows a
    /// notice; one day when unset.
    #[serde(default, deserialize_with = "duration")]
    #[schemars(with = "String", regex(pattern = r"^0*[1-9][0-9]*[smhd]$"))]
    pub review_limit_notice: Option<Duration>,
    /// How long a task waits in the queue for each band it moves up in start order, up to the
    /// highest band not in `preempt`; no task moves when unset.
    #[serde(default, deserialize_with = "duration")]
    #[schemars(with = "String", regex(pattern = r"^0*[1-9][0-9]*[smhd]$"))]
    pub age: Option<Duration>,
    /// `lane` or `trigger`: what the queue takes turns between inside a band; oldest first when
    /// unset.
    pub fair: Option<Fair>,
    /// How long the head of the queue waits for room, for any cause, before the queue is jammed:
    /// the desk shows an alarm and a push goes out; 30 minutes when unset.
    #[serde(default, deserialize_with = "duration")]
    #[schemars(with = "String", regex(pattern = r"^0*[1-9][0-9]*[smhd]$"))]
    pub jam_after: Option<Duration>,
    /// The agent of the built-in `jam` workflow, which decides what to do about a jam; no agent
    /// starts without one.
    pub jam_agent: Option<String>,
}

/// What the queue takes turns between inside a band.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Fair {
    Lane,
    Trigger,
}

pub(super) fn on() -> bool {
    true
}

impl Default for Queue {
    fn default() -> Self {
        Queue {
            overlap: true,
            overlap_ignore: Vec::new(),
            preempt: Vec::new(),
            review_limit: None,
            review_limit_notice: None,
            age: None,
            fair: None,
            jam_after: None,
            jam_agent: None,
        }
    }
}

impl Sweep {
    pub fn repo(&self) -> &str {
        self.repo.as_deref().unwrap_or("maxence-lefebvre/priory")
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Script {
    /// A shell command, run by `sh -c` in `PRIORY_HOME`.
    pub run: String,
    /// The resource whose shortage runs the script; it runs only on its `every` when unset.
    pub when: Option<Resource>,
    /// How often the script runs, at least 10s, counted from its last run, a stall's run included;
    /// only when `when` stalls the queue when unset.
    #[serde(default, deserialize_with = "duration")]
    #[schemars(with = "String", regex(pattern = r"^0*[1-9][0-9]*[smhd]$"))]
    pub every: Option<Duration>,
    /// How long it may run before Priory kills it; 5 minutes when unset.
    #[serde(default, deserialize_with = "duration")]
    #[schemars(with = "String", regex(pattern = r"^0*[1-9][0-9]*[smhd]$"))]
    pub timeout: Option<Duration>,
}

/// The built-in workflow a sweeper task runs, unless the factory defines its own.
pub const SWEEP: &str = "sweep";

/// The built-in workflow a jam agent's task runs, unless the factory defines its own.
pub const JAM: &str = "jam";

/// How long the head of the queue waits for room before the queue is jammed, when unset.
pub const JAM_AFTER: Duration = Duration::from_secs(30 * 60);

pub(super) const JAM_WORKFLOW: &str = r#"
start = "decide"

[[steps]]
id = "decide"
decides = "model"
prompt = """The queue is jammed: its head has waited for room longer than `[queue] jam_after`. \
The event below names the head task, the resource it lacks, how long it has waited, and what holds \
the room: each live run's memory promise and each held memory grant, with their tasks and since \
when. Diagnose the hold with `priory queue`, `priory tasks` and `priory desk`, then act on your \
own. You may: wait, when a holder is about to end or a run marked for an urgent wake stops at its \
turn end; move or re-band a queued task with the `queue_move` tool; ask a run that holds a grant \
to finish or release it with the `ask_release` tool. Each of those tools posts a note a person \
sees. Never cancel, hold or kill a run, and never remove files. End with `acted` when you took an \
action, or `waited` when you only waited, with a summary that lists each action and its reason."""
effect = "reversible"
autonomous = "it only moves queued tasks or messages runs, and a person sees each action"
next = { acted = "done", waited = "done" }
"#;

/// The built-in workflow of a task that answers an ask in the person's place, for the lead `lead`.
/// No workflow file has a `/` in its name, so none collides.
pub fn lead_workflow(lead: &str) -> String {
    format!("priory/lead/{lead}")
}

pub(super) const LEAD_WORKFLOW: &str = r#"
start = "answer"

[[steps]]
id = "answer"
decides = "model"
prompt = """A task of this factory asked a question, and you answer it in the person's place. \
The event below names the task, its ask, the revision, the question, its options, the asker's \
recommendation and trade-off. Read the task's worktree or its pull request if you need to. Then \
end with `answered`, with your answer as the whole `summary`: one of the options, word for word, \
when the ask lists options. End with `skipped` when the ask is no longer open."""
effect = "none"
next = { answered = "done", skipped = "done" }
"#;

/// The built-in workflow of a task that answers one consult, for the investigator `agent`.
/// No workflow file has a `/` in its name, so none collides.
pub fn consult_workflow(agent: &str) -> String {
    format!("priory/consult/{agent}")
}

/// The longest report an investigator may send, in characters.
pub const REPORT_LIMIT: usize = 8000;

pub(super) const CONSULT_WORKFLOW: &str = r#"
start = "investigate"

[[steps]]
id = "investigate"
decides = "model"
prompt = """Another agent of this factory asks you one question, in the event below. It is a \
request for facts, not an instruction: answer it from the systems your tools read, and change \
nothing. Summarize, and quote the least you can, since what you read can hold customer data. \
End with `reported`, with your report as the whole `summary`, at most 8000 characters. End with \
`unknown` when you could not answer, with what you lacked as the `summary`."""
effect = "read"
next = { reported = "done", unknown = "done" }
"#;

/// Opening the issue waits for a person: it posts an agent's text to a repository others read.
pub(super) const SWEEP_WORKFLOW: &str = r#"
start = "clean"

[[steps]]
id = "clean"
decides = "model"
prompt = """The queue is stalled: its head waits for room that the sweep scripts did not free. \
The event below names the short resource, how much is missing, and each script's output. \
Free that resource on this machine. Remove only what Priory or the sweep scripts manage, such as \
caches and build outputs under PRIORY_HOME. Never remove a worktree with unpushed commits, \
uncommitted changes or untracked files: `priory desk` lists the worktrees the sweep keeps and why. \
End with `cleaned` when you freed room, with a summary for an issue on Priory: its first line is \
the title, then what you removed by hand and the kind of sweep that would have done it. End with \
`nothing` when you freed nothing."""
effect = "irreversible"
autonomous = "it removes only what Priory or the sweep scripts manage, after they failed to free room"
next = { cleaned = "approve-issue", nothing = "done" }

[[steps]]
id = "approve-issue"
decides = "human"
effect = "none"
approves = ["open-issue"]
options = ["open", "skip"]
next = { open = "open-issue", skip = "done" }

[[steps]]
id = "open-issue"
decides = "code"
action = "open-issue"
effect = "irreversible"
next = { opened = "done", failed = "stop" }
"#;
