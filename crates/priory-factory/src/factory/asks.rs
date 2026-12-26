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
    /// The workflow a request starts when it names none, by file name. It is always requestable.
    pub workflow: String,
    /// The band of a request that names none; none when unset, as `priory request` without
    /// `--band`.
    pub band: Option<String>,
}

/// What `priory batch add` starts: the planning workflow, and the workflow each entry's task runs.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BatchDefaults {
    /// The workflow of a batch's planning task, by file name. It needs a human step right after a
    /// model step: the go.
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
    /// The folders, besides the task's worktree, where an answer can run an agent's ask command, by
    /// name, relative to the factory folder or absolute, such as `{ ops = "../ops" }`; only
    /// `worktree` when unset.
    #[serde(default)]
    pub targets: BTreeMap<String, PathBuf>,
    /// The command that delivers an outside ask's answer or dismissal to the session that asked,
    /// relative to the factory folder. It gets the ask's id, revision, session, `answered` or
    /// `dismissed`, and the answer as its arguments, and who decided in `PRIORY_ANSWERED_BY`:
    /// `person`, `session:<name>` or `agent:<name>`. Without it, the answer is only stored.
    /// `priory check` refuses one that is not an executable file.
    pub deliver: Option<PathBuf>,
}

/// How the daemon checks the asks it answers under a task's `auto_answer` level.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AutoAnswer {
    /// One ask in this many that the daemon would answer by a task's `auto_answer` level goes to a
    /// person instead, with its confidence hidden until they answer, so the share they answer
    /// otherwise measures the level: 10 when unset.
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
    /// The workflows whose green plans autopilot approves for a task with `intervention = "plan"`;
    /// no plan when unset. `priory check` refuses a workflow where every green plan leads to a
    /// person, to a batch, or to an irreversible step before a person decides again, and any
    /// workflow in a factory with no `critic`.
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
    /// run id as its arguments. No run opens by itself when unset. `priory check` refuses one that
    /// is not an executable file.
    pub attach: Option<PathBuf>,
}

/// `[keep]`: how many kept runs a runner holds, and for how long. A kept run is a run of a step with
/// `keep = true` that ended asleep while its agent process stays.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KeepRuns {
    /// The most kept runs a runner holds at once; past it, the longest idle process stops. 2 when
    /// unset.
    pub max: Option<u32>,
    /// How long a kept run may stay idle before its process stops, such as `8h`; 8 hours when
    /// unset.
    #[serde(default, deserialize_with = "duration")]
    #[schemars(with = "String", regex(pattern = r"^0*[1-9][0-9]*[smhd]$"))]
    pub idle: Option<Duration>,
}
