//! The `[caps]`, `[consult]`, `[mcp.<name>]`, `[sandboxes.<name>]` and `[decisions.*]` tables.

use super::duration;
use schemars::JsonSchema;
use serde::Deserialize;
use serde::de::{Deserializer, Error as _};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

/// `[sandboxes.<name>]`: a jail around a run's agent, which sees its worktree, its harness's own
/// home and what the sandbox names, each at the same path as outside.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Sandbox {
    pub kind: SandboxKind,
    /// Paths bound read-only, each absolute or under `~/`.
    #[serde(default)]
    pub read: Vec<String>,
    /// Paths bound read-write, each absolute or under `~/`.
    #[serde(default)]
    pub write: Vec<String>,
    /// The daemon's variables the run keeps, by name, beside the few every jailed run keeps.
    #[serde(default)]
    pub env: Vec<String>,
}

/// How a sandbox is built.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum SandboxKind {
    /// A bubblewrap jail: Linux only, with the `bwrap` program on `PATH`.
    Bwrap,
}

/// `[consult]`: the bounds of one consult, and `[consult.allow]`, who may consult whom.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Consult {
    /// How long from the `consult` call to its report, the wait for room included; 15m when unset.
    #[serde(default, deserialize_with = "duration")]
    #[schemars(with = "String", regex(pattern = r"^0*[1-9][0-9]*[smhd]$"))]
    pub deadline: Option<Duration>,
    /// What one consult may cost, in dollars; 0.50 when unset.
    #[serde(default, deserialize_with = "cap")]
    #[schemars(extend("exclusiveMinimum" = 0))]
    pub cap: Option<f64>,
    /// How many consults one task may make; 5 when unset.
    pub per_task: Option<std::num::NonZeroU32>,
    /// Each asking agent's investigators, by the asking agent's name. An agent with no line
    /// consults nobody.
    #[serde(default)]
    pub allow: BTreeMap<String, Vec<String>>,
}

impl Consult {
    pub fn deadline(&self) -> Duration {
        self.deadline.unwrap_or(Duration::from_secs(15 * 60))
    }

    pub fn cap(&self) -> f64 {
        self.cap.unwrap_or(0.5)
    }

    pub fn per_task(&self) -> u32 {
        self.per_task.map_or(5, std::num::NonZeroU32::get)
    }
}

/// `[mcp.<name>]`: a person's statement about one MCP server of their own harness config.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct McpServer {
    /// Where the service enforces that the server only reads, such as "The token has the
    /// org:read and event:read scopes only." Priory cannot check it.
    pub read_only: Option<String>,
}

/// `[decisions]`: the decision model of each decision point. A point with none keeps its own
/// behaviour.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Decisions {
    /// Sorts a person's feedback on a pull request before it wakes the task.
    pub triage: Option<Decision>,
    /// Drops a trigger's request as noise, or sets its band, before the request starts a task.
    pub intake: Option<Decision>,
    /// Says whether a person would pick an agent's recommendation, before the daemon answers an
    /// ask by its task's `auto_answer` level.
    pub asks: Option<Decision>,
}

/// A decision point a trigger can name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Point {
    /// `[decisions.intake]`: noise and band.
    Intake,
}

/// A decision model: a command that answers typed questions with probabilities, and how much of
/// its answer Priory trusts.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Decision {
    /// The command, run with `sh -c` in the factory's folder. It reads the question as JSON on
    /// stdin and prints the answer as JSON.
    #[schemars(length(min = 1))]
    pub run: String,
    /// The environment variable that holds the model's key, never the key itself. The command
    /// sees it, `PATH` and `HOME`, and no other variable.
    pub key_env: String,
    /// The file of a person's labeled cases, relative to the factory's folder, named `*.eval.toml`.
    pub evaluation: PathBuf,
    /// The least share of labeled cases it must sort as the person did; 0.9 when unset.
    #[schemars(range(min = 0.5, max = 1.0))]
    pub agreement: Option<f64>,
    /// The least probability of an answer that Priory acts on; 0.9 when unset.
    #[schemars(range(min = 0.5, max = 1.0))]
    pub threshold: Option<f64>,
    /// How long one call may run; 5s when unset, 30s at most.
    #[serde(default, deserialize_with = "duration")]
    #[schemars(with = "String", regex(pattern = r"^0*[1-9][0-9]*[smhd]$"))]
    pub timeout: Option<Duration>,
    /// The most calls the daemon makes in a day; 200 when unset.
    #[schemars(range(min = 1))]
    pub daily_calls: Option<u32>,
}

impl Decision {
    pub fn agreement(&self) -> f64 {
        self.agreement.unwrap_or(0.9)
    }

    pub fn threshold(&self) -> f64 {
        self.threshold.unwrap_or(0.9)
    }

    pub fn timeout(&self) -> Duration {
        self.timeout.unwrap_or(Duration::from_secs(5))
    }

    pub fn daily_calls(&self) -> u32 {
        self.daily_calls.unwrap_or(200)
    }
}

/// The factory's spend caps, in dollars, which the daemon enforces from `prices.toml` and the
/// steps' token counts.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Caps {
    /// What one task may spend.
    #[serde(default, deserialize_with = "cap")]
    #[schemars(extend("exclusiveMinimum" = 0))]
    pub task: Option<f64>,
    /// What the factory may spend in a local day.
    #[serde(default, deserialize_with = "cap")]
    #[schemars(extend("exclusiveMinimum" = 0))]
    pub day: Option<f64>,
    /// What the factory may spend in a week from Monday 00:00 local time.
    #[serde(default, deserialize_with = "cap")]
    #[schemars(extend("exclusiveMinimum" = 0))]
    pub week: Option<f64>,
    /// Each lane's caps, by its `<team>/<theme>` name. A lane's day or week cap holds new starts.
    #[serde(default)]
    pub lanes: BTreeMap<String, Limits>,
    /// Ceilings on the Claude plan's usage, by window, which hold new runs.
    #[serde(default)]
    pub usage: BTreeMap<crate::usage::PlanWindow, crate::usage::UsageCap>,
}

impl Caps {
    /// Whether any cap counts dollars, which `prices.toml` must price.
    pub fn counts_dollars(&self) -> bool {
        self.task.is_some() || self.day.is_some() || self.week.is_some() || !self.lanes.is_empty()
    }
}

/// Spend caps in dollars: per task, per local day and per week.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Limits {
    /// What one task may spend.
    #[serde(default, deserialize_with = "cap")]
    #[schemars(extend("exclusiveMinimum" = 0))]
    pub task: Option<f64>,
    /// What may be spent in a local day.
    #[serde(default, deserialize_with = "cap")]
    #[schemars(extend("exclusiveMinimum" = 0))]
    pub day: Option<f64>,
    /// What may be spent in a week from Monday 00:00 local time.
    #[serde(default, deserialize_with = "cap")]
    #[schemars(extend("exclusiveMinimum" = 0))]
    pub week: Option<f64>,
}

pub(crate) fn cap<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<f64>, D::Error> {
    let dollars = f64::deserialize(deserializer)?;
    if dollars.is_finite() && dollars > 0.0 {
        return Ok(Some(dollars));
    }
    Err(D::Error::custom(format!(
        "{dollars} is not a spend cap: give dollars above zero"
    )))
}

/// A `max_running` of at least one: a count of zero would never start a task again.
pub(crate) fn max_running<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<u32>, D::Error> {
    match u32::deserialize(deserializer)? {
        0 => Err(D::Error::custom(
            "`max_running` is 0: give at least 1, or hold the tasks instead",
        )),
        count => Ok(Some(count)),
    }
}
