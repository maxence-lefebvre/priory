//! `workflows/<name>.toml`: a workflow's steps, deciders and effects.

use super::{Agent, on, yes};
use schemars::JsonSchema;
use serde::de::{Deserializer, Error as _};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

/// `workflows/<name>.toml` or `.yaml`: the typed steps a task goes through. The file name is the
/// workflow's name.
#[derive(Debug, Deserialize, JsonSchema, Clone)]
#[serde(deny_unknown_fields)]
#[schemars(title = "workflow")]
pub struct Workflow {
    /// The id of the first step.
    pub start: String,
    /// The band of its tasks when neither their request nor their trigger sets one; the last band
    /// when unset.
    pub band: Option<String>,
    /// The band a sleeping task takes when an event, an answer or a `say` wakes it, if higher than
    /// its own, until it next sleeps or ends. A woken task keeps its band when unset.
    pub wake_band: Option<String>,
    /// The model step a done task goes back to when its open pull request gets feedback; by
    /// default, the step that opened the pull request.
    pub reopen: Option<String>,
    /// `allow`: the guards whose calls every step of the workflow may make with no approval,
    /// built-in or from `[guard]`; none when unset. It cannot name `gh-pr-merge`, `gh-pr-approve`,
    /// `priory-person`, `priory-outside`, `connector-sign-in` or `unreadable`.
    #[serde(default)]
    pub guard: GuardAllow,
    /// The most pull requests a task's stack may hold: `open-pr` refuses a longer one. No cap
    /// when unset.
    pub max_prs: Option<std::num::NonZeroUsize>,
    /// The workflow of the later checks its agents leave with the `check_later` tool. The tool is
    /// refused when unset. `priory check` refuses a name that is no workflow.
    pub check_later: Option<String>,
    /// A sandbox of `[sandboxes]` in `factory.toml` that every model step of the workflow, debate
    /// turns included, starts its agent in. Without it, agents run as the person's whole user.
    /// `priory check` refuses it on a machine without `bwrap`.
    pub sandbox: Option<String>,
    /// Whether the web view's Add control and the Slack shortcut offer it, and
    /// `POST /api/request` takes it; true when unset. The `[request] workflow` is always
    /// requestable, whatever this key says. `priory add`,
    /// `priory request`, the MCP `add` tool, batches and triggers start any workflow.
    #[serde(default = "on")]
    pub requestable: bool,
    /// Whether its tasks wait for an earlier active task that changes the same files. Its tasks
    /// can still hold later tasks. True when unset. `[queue] overlap = false` in `factory.toml`
    /// turns the check off for every workflow.
    #[serde(default = "on")]
    pub overlap: bool,
    /// The steps, in any order.
    pub steps: Vec<Step>,
}

/// A workflow's or a step's `guard` table.
#[derive(Debug, Default, Deserialize, JsonSchema, Clone)]
#[serde(deny_unknown_fields)]
pub struct GuardAllow {
    /// Guard names, built-in or from `[guard]` in `factory.toml`.
    #[serde(default)]
    pub allow: Vec<String>,
}

impl Workflow {
    pub fn step(&self, id: &str) -> Option<&Step> {
        self.steps.iter().find(|step| step.id == id)
    }

    /// Whether a path from the step `from` reaches the step `to`, `from` itself included.
    pub fn reaches(&self, from: &str, to: &str) -> bool {
        let steps = self
            .steps
            .iter()
            .map(|step| (step.id.as_str(), step))
            .collect();
        crate::rules::reachable(&steps, from, |_| false).contains(to)
    }
}

/// One step: who decides its outcome, what it may change, and where each outcome leads.
#[derive(Debug, Deserialize, JsonSchema, Clone)]
#[serde(deny_unknown_fields)]
pub struct Step {
    /// The step's id, unique in the workflow; `done` and `stop` are reserved.
    pub id: String,
    /// Who decides the outcome: a built-in action, an agent's run or a person.
    pub decides: Decider,
    /// What the step may change.
    pub effect: Effect,
    /// `plan`, `build`, `review` or `land`: the step's stage, which `priory check --explain`,
    /// `priory draw` and a task's detail show. Unset, the first rule that matches: an irreversible step is `land`; a step that no
    /// other reversible or irreversible step can come before is `plan` when it is a human step or
    /// its effect is `read` or `none`; a reversible model or code step is `build`; every other
    /// step is `review`.
    pub stage: Option<crate::stage::Stage>,
    /// The agent that runs a model step, by folder name under `agents/`. A model step without
    /// `debate` needs it.
    pub agent: Option<String>,
    /// Model steps only, in place of `agent`: two agents who debate the step's prompt for a fixed
    /// number of rounds. `agents`, exactly two different agents in speaking order; `rounds`, the
    /// rounds after the openings, 1 to 5; `cap`, the most the debate may cost, such as `"$3.00"`,
    /// priced from `prices.toml`; `roles`, optional, each agent's role, such as
    /// `{ architect = "propose", skeptic = "attack" }`. No debate when unset.
    pub debate: Option<Debate>,
    /// What a model step tells its agent. A model step needs it.
    pub prompt: Option<String>,
    /// The answers a person picks from at a human step, which needs them; none when unset.
    #[serde(default)]
    pub options: Vec<String>,
    /// What a human step's ask says, the step's id when unset. It may name fields of the task's
    /// event, as `{pull_request}` does, and as `command` does.
    pub question: Option<String>,
    /// Human steps only: the option the step's ask recommends, one of `options` word for word. The
    /// ask states no confidence, so no automatic answer takes it. None when unset.
    pub recommendation: Option<String>,
    /// Human steps only: one line on why the step recommends its option, or on why it recommends
    /// none. `priory check` warns about a step with `options` and neither key.
    pub rationale: Option<String>,
    /// The built-in action a code step runs: `open-pr`, `open-issue`, `open-memories-pr`, `run` or
    /// `start-batch`. A code step needs it.
    pub action: Option<String>,
    /// The command a `run` action runs with `sh -c`. A `run` action needs it.
    pub run: Option<String>,
    /// `run` actions only: how the command's last line of stdout ends the step. `json`: the line
    /// is a JSON object of at most 8 KiB whose `outcome` string names an outcome of `next`, and the
    /// object is stored as the step's result. Any other line ends the step `failed`. Unset, the
    /// line is the outcome when `next` names it. Releases before the key refuse it.
    pub result: Option<RunResult>,
    /// `run` actions and steps with `record` only: the secrets of `factory.toml` that the step's
    /// `run` command or `record` command gets, by name, each under its `as` variable. Unset, they
    /// get none.
    pub secrets: Option<Vec<String>>,
    /// The irreversible steps a human step's answer approves; none when unset.
    #[serde(default)]
    pub approves: Vec<String>,
    /// Human steps that approve a plan only: the option that approves the plan as it stands. When a
    /// person already approved these exact plan documents in the ask the task's request names, the
    /// step passes with no ask and the task goes where this option leads. Every plan is asked when
    /// unset.
    pub approves_plan: Option<String>,
    /// Human steps only: a command an answer runs once, as an ask's `command`. `argv`, the program
    /// and its arguments; `target`, `worktree` or a name in `[asks.targets]`, `worktree` when
    /// unset; `runs`, the options that run it. Such as
    /// `{ argv = ["cargo", "test"], target = "repo", runs = ["run"] }`.
    pub command: Option<StepCommand>,
    /// Each outcome and the step it leads to, or `done` or `stop`, such as
    /// `{ passed = "done", failed = "stop" }`.
    pub next: BTreeMap<String, String>,
    /// Who decides an outcome's edge, where it differs from the step's decider, such as
    /// `{ passed = "asleep" }`; the step's `decides` when unset.
    #[serde(default)]
    pub by: BTreeMap<String, By>,
    /// Model steps only: the proof the daemon checks before it accepts an outcome, by outcome.
    /// `gate-passed`: the factory's `gate` passed at the head of the task's branch. Such as
    /// `{ passed = "gate-passed" }`. Without it, every outcome is the agent's word.
    #[serde(default)]
    pub proof: BTreeMap<String, Proof>,
    /// Model steps only: the scorers that grade an outcome before the daemon stores it, by outcome,
    /// each on `result` or `diff`. Its `fail` or `error` refuses the outcome. A gate never approves
    /// anything. Such as `{ passed = ["tests", "does-what-was-asked"] }`. Without it, no scorer
    /// grades an outcome.
    #[serde(default)]
    pub gate: BTreeMap<String, Vec<String>>,
    /// Model steps only: the plan result fields this step's `prompt` or its agent's instructions
    /// must ask for; none when unset. `priory check` refuses the step when neither mentions a named
    /// field.
    #[serde(default)]
    pub plan_requires: Vec<PlanField>,
    /// What the task waits for before it enters the step. `merged`: every pull request of the
    /// task's stack merged. Until then the task sleeps on the checks, and green checks alone do not
    /// move it on. The task enters the step at once when unset.
    pub after: Option<StepAfter>,
    /// Why an irreversible step may run without a person's approval.
    pub autonomous: Option<String>,
    /// Irreversible model steps only. `allow`: the guards whose calls the step's agent may make
    /// while the step is approved at the task's commit or `autonomous`; none when unset. An
    /// `autonomous` step cannot name `gh-pr-merge` or `gh-pr-approve`, and no step can name
    /// `priory-person`, `priory-outside`, `connector-sign-in` or `unreadable`.
    #[serde(default)]
    pub guard: GuardAllow,
    /// Irreversible model steps with a `guard.allow` only: the most guarded calls the step's own
    /// `guard.allow` names, also those the workflow's `guard.allow` lets through, grants one task,
    /// across every run and generation of the step. The guard denies
    /// the call past it. No cap when unset.
    pub max_per_run: Option<std::num::NonZeroUsize>,
    /// Irreversible model steps with a `guard.allow` only: the most guarded calls the step's own
    /// `guard.allow` names, also those the workflow's `guard.allow` lets through, grants since
    /// local midnight, across the tasks of the step's workflow that the same trigger requested. The
    /// guard denies the call past it. No cap when unset.
    pub max_per_day: Option<std::num::NonZeroUsize>,
    /// How long one turn of a model step, a `run` action's command, or the command a human step's
    /// answer runs, may run before Priory ends it. Unset: no limit for a model step,
    /// `command_timeout` for a command, `"2h"` for a cloud step. A cloud step that pushed no branch
    /// by then ends `failed`.
    #[serde(default, deserialize_with = "duration")]
    #[schemars(with = "String", regex(pattern = r"^0*[1-9][0-9]*[smhd]$"))]
    pub timeout: Option<Duration>,
    /// Model steps only: the dollars the task may spend at this step, such as `"1.00"`, an amount
    /// above zero. At each turn end, Priory prices the step's tokens with `prices.toml`, by the
    /// model the transcript names. A turn over it that sent a result moves the task and its
    /// `factory.step.ended` record carries `overrun`. Any other turn over it, or a turn whose cost
    /// is unknown, ends the run and fails the task. Inside a turn, the daemon reads the transcript
    /// at most once a minute and ends a run that passed the budget, unless it sent its result. No
    /// budget when unset.
    #[schemars(regex(pattern = r"^[0-9]+(\.[0-9]+)?$"))]
    pub budget: Option<String>,
    /// Model steps only: the factory's command that records evidence after the step's result,
    /// relative to the factory folder. It must be an executable file inside the folder. The daemon
    /// runs it in a checkout of the result's commit, and admits the files it writes as the result's
    /// items. Nothing records evidence when unset.
    pub record: Option<PathBuf>,
    /// Steps with `record` only: whether the `record` command also runs before the change, in a
    /// checkout of the merge-base of the result's commit and the repository's default branch. Each
    /// item it makes there is the before of the item of the same file name at the result's commit.
    /// The task's worktree is never used. False when unset.
    #[serde(default)]
    pub record_before: bool,
    /// Model steps only, debate steps included: whether each new run of the step runs the factory's
    /// `[runs] attach` command, which opens the run where a person can watch it. False when unset.
    #[serde(default)]
    pub attach: bool,
    /// Model steps only, not debates: whether the step's prompt carries `Brief: ` and the task's
    /// stored brief, the `brief` an earlier result gave. True when unset. `false` leaves it out,
    /// for a step that reads the brief elsewhere.
    #[serde(default = "yes")]
    pub brief: bool,
    /// Model steps only, no debate step and no agent with `session = "shared"`: whether a run of
    /// the step that ends asleep keeps its agent process, so the task's next wake types into the
    /// same process instead of resuming its session in a new one. False when unset.
    #[serde(default)]
    pub keep: bool,
    /// Model steps only, not debates or cloud agents: where the step's agent runs; `task` when
    /// unset. `detached`: each run gets its own clone of the head of the task's branch, detached,
    /// with no remote, under `PRIORY_HOME/checkouts/<session>`, removed when the run ends. Each run
    /// starts a new conversation and no run carries into or out of the step. Its first prompt
    /// carries the step's prompt, the task's brief and the diff against the task's base, and its
    /// tool guard denies the pushes and publishing calls it reads. Nothing it commits there reaches
    /// the task's branch. The checkout is no jail: without a workflow `sandbox`, its scripts can
    /// write elsewhere on the machine.
    #[serde(default)]
    pub checkout: Checkout,
    /// Model steps with an `agent` only, not a cloud agent or one with `session = "shared"`: the
    /// skills the step's runs get, by name, in place of the agent's `skills`, which it may only
    /// narrow. `[]` gives none; the agent's `skills` when unset. A run carries its process into the
    /// next step only when both steps have the same `skills`.
    pub skills: Option<Vec<String>>,
}

/// Where a model step's agent runs.
#[derive(Debug, Default, Deserialize, Serialize, Clone, Copy, PartialEq, Eq, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum Checkout {
    /// The task's worktree, on the task's branch.
    #[default]
    Task,
    /// A clone of its own, detached at the head of the task's branch, with no remote.
    Detached,
}

impl Step {
    /// The skills list a run of this step by `agent` follows: the step's, else the agent's.
    pub fn named_skills<'a>(&'a self, agent: &'a Agent) -> Option<&'a [String]> {
        self.skills.as_deref().or(agent.skills.as_deref())
    }

    /// The step's `budget` in dollars, or `None` when it has none or it is not an amount above
    /// zero, which `priory check` refuses.
    pub fn budget(&self) -> Option<f64> {
        let budget = self.budget.as_deref()?.trim();
        let digits = budget
            .bytes()
            .all(|byte| byte.is_ascii_digit() || byte == b'.');
        budget
            .parse::<f64>()
            .ok()
            .filter(|dollars| digits && dollars.is_finite() && *dollars > 0.0)
    }
}

/// The fields of a task's source event that a human step's `question` and command `argv` may name,
/// as `{pull_request}`.
pub const EVENT_FIELDS: [&str; 4] = ["repo", "pull_request", "head_sha", "base_branch"];

/// Each `{name}` in `text` whose name is lowercase letters and underscores, without its braces.
pub fn placeholders(text: &str) -> Vec<&str> {
    let mut found = Vec::new();
    let mut rest = text;
    while let Some(open) = rest.find('{') {
        rest = &rest[open + 1..];
        let Some(close) = rest.find('}') else {
            break;
        };
        let name = &rest[..close];
        if !name.is_empty() && name.bytes().all(|b| b.is_ascii_lowercase() || b == b'_') {
            found.push(name);
            rest = &rest[close + 1..];
        }
    }
    found
}

/// The command a human step's answer runs once: `argv` exec'd in `target`, on the options in
/// `runs`.
#[derive(Debug, Deserialize, serde::Serialize, JsonSchema, Clone)]
#[serde(deny_unknown_fields)]
pub struct StepCommand {
    /// The program and its arguments, never parsed by a shell.
    pub argv: Vec<String>,
    /// `worktree`, the task's worktree, or a name in `[asks.targets]`; `worktree` when unset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    /// The options whose answer runs it.
    pub runs: Vec<String>,
}

/// A duration such as `90s`, `15m` or `2h`.
pub(crate) fn duration<'de, D: serde::Deserializer<'de>>(
    input: D,
) -> Result<Option<Duration>, D::Error> {
    let text = String::deserialize(input)?;
    [("s", 1), ("m", 60), ("h", 3600), ("d", 86400)]
        .into_iter()
        .find_map(|(unit, scale)| {
            text.strip_suffix(unit)?
                .parse::<u64>()
                .ok()?
                .checked_mul(scale)
        })
        // The daemon compares turns in SQLite's signed seconds.
        .filter(|seconds| (1..=i64::MAX as u64).contains(seconds))
        .map(|seconds| Some(Duration::from_secs(seconds)))
        .ok_or_else(|| {
            serde::de::Error::custom(format!("{text:?} is not a duration such as 90s, 15m or 2h"))
        })
}

/// A size such as `512MB`, `6GB` or `1.5TB`, in bytes. Units are binary, as in `/proc/meminfo`.
pub(super) fn size<'de, D: serde::Deserializer<'de>>(input: D) -> Result<Option<u64>, D::Error> {
    let text = String::deserialize(input)?;
    [("KB", 10), ("MB", 20), ("GB", 30), ("TB", 40)]
        .into_iter()
        .find_map(|(unit, shift)| {
            let number = text.strip_suffix(unit)?.parse::<f64>().ok()?;
            let bytes = number * (1u64 << shift) as f64;
            (bytes >= 1.0 && bytes < u64::MAX as f64).then_some(bytes as u64)
        })
        .map(Some)
        .ok_or_else(|| {
            serde::de::Error::custom(format!("{text:?} is not a size such as 512MB or 6GB"))
        })
}

/// Who decides a step's outcome: a `code` action, a `model` run or a `human`.
#[derive(Debug, Deserialize, PartialEq, Eq, JsonSchema, Clone)]
#[serde(rename_all = "kebab-case")]
pub enum Decider {
    Code,
    Model,
    Human,
}

impl Decider {
    pub fn name(&self) -> &'static str {
        match self {
            Decider::Code => "code",
            Decider::Model => "model",
            Decider::Human => "human",
        }
    }
}

/// Who decides that a task follows an edge: `code`, a `model`, a `human`, or nobody while it is
/// `asleep` on a wait.
#[derive(Debug, Deserialize, Serialize, Clone, Copy, PartialEq, Eq, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum By {
    Code,
    Model,
    Human,
    Asleep,
}

/// How a `run` action's last line of stdout ends its step.
#[derive(Debug, Deserialize, Serialize, Clone, Copy, PartialEq, Eq, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum RunResult {
    /// A JSON object whose `outcome` picks the edge.
    Json,
}

/// What a step waits for before the task enters it.
#[derive(Debug, Deserialize, Serialize, Clone, Copy, PartialEq, Eq, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum StepAfter {
    /// Every pull request of the task's stack merged.
    Merged,
}

/// A field a plan result carries beside its summary.
#[derive(Debug, Deserialize, Serialize, Clone, Copy, PartialEq, Eq, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum PlanField {
    /// What the change must achieve.
    Goal,
    /// How the change is tested: the method, not the checks.
    Testing,
    /// The commands or checks that prove the change.
    Verification,
}

impl PlanField {
    pub fn name(self) -> &'static str {
        match self {
            PlanField::Goal => "goal",
            PlanField::Testing => "testing",
            PlanField::Verification => "verification",
        }
    }
}

/// A check the daemon makes before it accepts a model step's outcome.
#[derive(Debug, Deserialize, Serialize, Clone, Copy, PartialEq, Eq, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum Proof {
    /// The factory's gate passed at the task's head, run by `priory gate`.
    GatePassed,
}

impl Proof {
    pub fn name(self) -> &'static str {
        match self {
            Proof::GatePassed => "gate-passed",
        }
    }
}

/// A debate step's `debate` table: two agents, in speaking order, the rounds after their
/// openings, and the most the debate may cost.
#[derive(Debug, Deserialize, JsonSchema, Clone)]
#[serde(deny_unknown_fields)]
pub struct Debate {
    /// Exactly two different agents, in speaking order.
    pub agents: Vec<String>,
    /// How many rounds follow the opening, 1 to 5.
    pub rounds: u32,
    /// The most the debate may cost, such as `$3.00`, priced from `prices.toml`.
    #[serde(deserialize_with = "usd")]
    #[schemars(with = "String", regex(pattern = r"^\$[0-9]+(\.[0-9]{1,2})?$"))]
    pub cap: f64,
    /// Each agent's role, such as `propose` or `attack`, added as one line to its prompts.
    #[serde(default)]
    pub roles: BTreeMap<String, String>,
}

impl Debate {
    /// The most turns the debate can take: two openings, then two per round.
    pub fn turns(&self) -> u32 {
        2 + 2 * self.rounds
    }
}

/// A dollar amount such as `$3.00`, above zero.
fn usd<'de, D: Deserializer<'de>>(deserializer: D) -> Result<f64, D::Error> {
    let text = String::deserialize(deserializer)?;
    text.strip_prefix('$')
        .filter(|digits| {
            let (whole, cents) = digits.split_once('.').unwrap_or((digits, "00"));
            !whole.is_empty()
                && (1..=2).contains(&cents.len())
                && whole
                    .bytes()
                    .chain(cents.bytes())
                    .all(|b| b.is_ascii_digit())
        })
        .and_then(|digits| digits.parse::<f64>().ok())
        .filter(|dollars| *dollars > 0.0)
        .ok_or_else(|| {
            D::Error::custom(format!(
                "{text:?} is not a cap such as \"$3.00\", above zero"
            ))
        })
}

impl Step {
    /// Who decides the edge of `outcome`: its `by`, else the step's decider.
    pub fn by(&self, outcome: &str) -> By {
        self.by.get(outcome).copied().unwrap_or(match self.decides {
            Decider::Code => By::Code,
            Decider::Model => By::Model,
            Decider::Human => By::Human,
        })
    }
}

/// What a step may change: `none`, `read`, `reversible` or `irreversible`.
#[derive(Debug, Deserialize, Serialize, PartialEq, Eq, JsonSchema, Clone)]
#[serde(rename_all = "kebab-case")]
pub enum Effect {
    None,
    Read,
    Reversible,
    Irreversible,
}

impl Effect {
    pub fn name(&self) -> &'static str {
        match self {
            Effect::None => "none",
            Effect::Read => "read",
            Effect::Reversible => "reversible",
            Effect::Irreversible => "irreversible",
        }
    }
}
