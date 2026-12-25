//! The `[request]`, `[batch]`, `[asks]`, `[auto_answer]`, `[autopilot]`, `[runs]` and `[keep]` tables.

use super::{duration, time_zone};
use schemars::JsonSchema;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

/// What `priory add` and `POST /api/request` use when a request names no workflow or band.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RequestDefaults {
    /// The workflow a request starts when it names none.
    pub workflow: String,
    /// The band of a request that names none.
    pub band: Option<String>,
}

/// What `priory batch add` starts: the planning workflow, and the workflow each entry's task runs.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BatchDefaults {
    /// The workflow of a batch's planning task. It needs a human step after a model step: the go.
    pub workflow: String,
    /// The workflow of each entry's task; the `[request]` workflow when unset.
    pub entries: Option<String>,
    /// How many pull requests a batch may open in a day before its new entries wait to start; no
    /// window when unset.
    pub rollout: Option<std::num::NonZeroU32>,
}

/// What happens to the answer of an ask: where an agent's ask can run a command, and how an
/// outside ask's answer reaches the session that asked.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Asks {
    /// The folders, besides the task's worktree, where an answer can run an ask's command, by
    /// name. A relative folder is under the factory folder.
    #[serde(default)]
    pub targets: BTreeMap<String, PathBuf>,
    /// The command that delivers an answer to the session that asked, relative to the factory
    /// folder. It gets the ask's id, revision, session, `answered` or `dismissed`, and the answer
    /// as its arguments. Without it, the answer is only stored.
    pub deliver: Option<PathBuf>,
}

/// How the daemon checks the asks it answers under a task's `auto_answer` level.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AutoAnswer {
    /// One eligible ask in this many goes to a person anyway, with its confidence hidden until
    /// they answer, so the share they answer otherwise measures the level: 10 when unset.
    pub audit: Option<std::num::NonZeroU32>,
}

impl AutoAnswer {
    /// One eligible ask in this many goes to a person.
    pub fn audit(&self) -> u32 {
        self.audit.map_or(10, std::num::NonZeroU32::get)
    }
}

/// What `priory autopilot` may answer while a person has it on.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Autopilot {
    /// The workflows whose green plans autopilot approves for a task with `intervention = "plan"`,
    /// where a person decides again before any irreversible step.
    #[serde(default)]
    pub approve_plans: Vec<String>,
    /// The IANA zone `--until HH:MM` and the default end, 08:00, are read in, such as
    /// `Europe/Paris`; the machine's own when unset.
    #[serde(default, deserialize_with = "time_zone")]
    #[schemars(with = "String")]
    pub timezone: Option<jiff::tz::TimeZone>,
}

/// What happens when a run starts.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Runs {
    /// The command that opens a run where a person can watch it, relative to the factory folder.
    /// The daemon runs it once per new run of a step with `attach = true`, with the task id and
    /// run id as its arguments.
    pub attach: Option<PathBuf>,
}

/// `[keep]`: how many kept runs a runner holds, and for how long. A kept run is a run of a step with
/// `keep = true` that ended asleep while its agent process stays.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KeepRuns {
    /// The most kept runs at once; the longest idle stops first. 2 when unset.
    pub max: Option<u32>,
    /// How long a kept run may stay idle before its process stops, such as `8h`; 8 hours when
    /// unset.
    #[serde(default, deserialize_with = "duration")]
    #[schemars(with = "String", regex(pattern = r"^0*[1-9][0-9]*[smhd]$"))]
    pub idle: Option<Duration>,
}
