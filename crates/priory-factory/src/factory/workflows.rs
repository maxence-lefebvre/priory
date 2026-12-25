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
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(title = "workflow")]
pub struct Workflow {
    /// The id of the first step.
    pub start: String,
    /// The band of its tasks when neither their request nor their trigger sets one.
    pub band: Option<String>,
    /// The band a sleeping task takes when an event, an answer or a `say` wakes it, if higher than
    /// its own, until it next sleeps or ends.
    pub wake_band: Option<String>,
    /// The model step a done task goes back to when its open pull request gets feedback; by
    /// default, the step that opened the pull request.
    pub reopen: Option<String>,
    /// The guarded calls every step of the workflow may make with no approval.
    #[serde(default)]
    pub guard: GuardAllow,
    /// The most pull requests a task's stack may hold: `open-pr` refuses a longer one. No cap
    /// when unset.
    pub max_prs: Option<std::num::NonZeroUsize>,
    /// The workflow of the later checks its agents leave with the `check_later` tool. The tool is
    /// refused when unset.
    pub check_later: Option<String>,
    /// The sandbox of `factory.toml` that every model step of the workflow runs its agent in.
    /// None runs agents with the person's whole user, as before.
    pub sandbox: Option<String>,
    /// Whether the web view's Add control and the Slack shortcut offer it, and
    /// `POST /api/request` takes it. The `[request] workflow` is always requestable. `priory add`,
    /// `priory request`, the MCP `add` tool, batches and triggers start any workflow.
    #[serde(default = "on")]
    pub requestable: bool,
    /// Whether its tasks wait for an earlier active task that changes the same files. Its tasks
    /// can still hold later tasks. `[queue] overlap = false` turns the check off for every workflow.
    #[serde(default = "on")]
    pub overlap: bool,
    pub steps: Vec<Step>,
}

/// A workflow's or a step's `guard` table.
#[derive(Debug, Default, Deserialize, JsonSchema)]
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
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Step {
    /// The step's id, unique in the workflow; `done` and `stop` are reserved.
    pub id: String,
    pub decides: Decider,
    pub effect: Effect,
    /// The agent that runs a model step.
    pub agent: Option<String>,
    /// Two agents who debate the model step's question for a fixed number of rounds, in place of
    /// its `agent`.
    pub debate: Option<Debate>,
    /// What a model step tells its agent.
    pub prompt: Option<String>,
    /// The answers a person picks from at a human step.
    #[serde(default)]
    pub options: Vec<String>,
    /// What a human step's ask says, the step's id when unset. It may name fields of the task's
    /// event, as `{pull_request}`.
    pub question: Option<String>,
    /// The built-in action a code step runs: `open-pr`, `open-issue`, `open-memories-pr`, `run` or
    /// `start-batch`.
    pub action: Option<String>,
    /// The command a `run` action runs with `sh -c`.
    pub run: Option<String>,
    /// The secrets of `factory.toml` that the step's `run` command or `record` command gets, by
    /// name. Unset, they get none.
    pub secrets: Option<Vec<String>>,
    /// The irreversible steps a human step approves.
    #[serde(default)]
    pub approves: Vec<String>,
    /// The command a human step's answer runs, as an ask's `command`.
    pub command: Option<StepCommand>,
    /// Each outcome and the step it leads to, or `done` or `stop`.
    pub next: BTreeMap<String, String>,
    /// Who decides an outcome's edge, where it differs from the step's decider.
    #[serde(default)]
    pub by: BTreeMap<String, By>,
    /// What the daemon checks before it accepts an outcome, by outcome.
    #[serde(default)]
    pub proof: BTreeMap<String, Proof>,
    /// The scorers that grade an outcome before the daemon accepts it, by outcome. A failing one
    /// refuses the outcome; none can approve anything.
    #[serde(default)]
    pub gate: BTreeMap<String, Vec<String>>,
    /// The fields of a plan result that this model step's prompt or agent must ask for.
    #[serde(default)]
    pub plan_requires: Vec<PlanField>,
    /// What the task waits for before it enters the step: `merged`, every pull request it owns.
    pub after: Option<StepAfter>,
    /// Why an irreversible step may run without a person's approval.
    pub autonomous: Option<String>,
    /// The guarded calls an irreversible step may make while it is approved or autonomous.
    #[serde(default)]
    pub guard: GuardAllow,
    /// Irreversible model steps with a `guard.allow` only: the most guarded calls the step's own
    /// `guard.allow` grants one task, across every run and generation of the step. The guard denies
    /// the call past it. No cap when unset.
    pub max_per_run: Option<std::num::NonZeroUsize>,
    /// Irreversible model steps with a `guard.allow` only: the most guarded calls the step's own
    /// `guard.allow` grants the tasks of one trigger since local midnight. The guard denies the call
    /// past it. No cap when unset.
    pub max_per_day: Option<std::num::NonZeroUsize>,
    /// How long one turn of a model step, a `run` action's command, or the command a human step's
    /// answer runs, may run before Priory ends it.
    #[serde(default, deserialize_with = "duration")]
    #[schemars(with = "String", regex(pattern = r"^0*[1-9][0-9]*[smhd]$"))]
    pub timeout: Option<Duration>,
    /// Model steps only: the dollars the task may spend at this step, such as `"1.00"`, priced
    /// with `prices.toml` at each turn end.
    #[schemars(regex(pattern = r"^[0-9]+(\.[0-9]+)?$"))]
    pub budget: Option<String>,
    /// Model steps only: the factory's command that records evidence after the step's result, in a
    /// checkout of the result's commit, relative to the factory folder.
    pub record: Option<PathBuf>,
    /// Model steps only: whether each new run of the step runs the factory's `[runs] attach`
    /// command, which opens the run where a person can watch it.
    #[serde(default)]
    pub attach: bool,
    /// Model steps only, not debates: whether the step's prompt carries the task's stored brief,
    /// the `brief` an earlier result gave.
    #[serde(default = "yes")]
    pub brief: bool,
    /// Model steps only: whether a run of the step that ends asleep keeps its agent process, so
    /// the task's next wake reaches the same process instead of resuming its session in a new one.
    #[serde(default)]
    pub keep: bool,
    /// Model steps only: where the step's agent runs. `detached` gives each run its own clone at the
    /// head of the task's branch, which nothing pushes from, removed when the run ends.
    #[serde(default)]
    pub checkout: Checkout,
    /// Steps with an `agent` only: the skills this step's runs get, by name, in place of the
    /// agent's `skills`. `[]` gives none.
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
#[derive(Debug, Deserialize, serde::Serialize, JsonSchema)]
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
#[derive(Debug, Deserialize, PartialEq, Eq, JsonSchema)]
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
#[derive(Debug, Deserialize, JsonSchema)]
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
#[derive(Debug, Deserialize, Serialize, PartialEq, Eq, JsonSchema)]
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
