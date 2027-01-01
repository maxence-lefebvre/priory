use super::workflows::duration;
use schemars::JsonSchema;
use serde::Deserialize;
use std::time::Duration;

/// `counts/<slug>.toml`: the script that counts the migration of the standalone runbook
/// `runbook:<slug>`. The runbook's holder runs it, and only this file can name it.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(title = "count")]
pub struct Count {
    /// The repository the script reads, as `owner/name`.
    pub repo: String,
    /// The script and its arguments. The first is an executable file inside the factory folder,
    /// which Priory execs with no shell.
    #[schemars(length(min = 1))]
    pub argv: Vec<String>,
    /// The unit's singular, such as `operation`, at most 32 bytes.
    pub unit: String,
    /// The unit's plural, such as `operations`, at most 32 bytes.
    pub units: String,
    /// The longest time between two counts, from `5m` to `24h`; 15 minutes when unset.
    #[serde(default, deserialize_with = "duration")]
    #[schemars(with = "String", regex(pattern = r"^0*[1-9][0-9]*[smhd]$"))]
    pub every: Option<Duration>,
    /// How long the script may run, at most `10m`; 120 seconds when unset.
    #[serde(default, deserialize_with = "duration")]
    #[schemars(with = "String", regex(pattern = r"^0*[1-9][0-9]*[smhd]$"))]
    pub timeout: Option<Duration>,
    /// Environment variables copied from the process that runs it, beside `PATH`, `LANG` and
    /// `HOME`.
    #[serde(default)]
    pub env: Vec<String>,
}

impl Count {
    /// The longest `timeout` a count may have.
    pub const MAX_TIMEOUT: Duration = Duration::from_secs(600);
    /// The shortest `every`.
    pub const MIN_EVERY: Duration = Duration::from_secs(300);
    /// The longest `every`.
    pub const MAX_EVERY: Duration = Duration::from_secs(86_400);
    /// The longest `unit` or `units`, in bytes.
    pub const LONGEST_UNIT: usize = 32;

    /// Its timeout, 120 seconds when unset.
    pub fn timeout(&self) -> Duration {
        self.timeout.unwrap_or(Duration::from_secs(120))
    }

    /// Its `every`, 15 minutes when unset.
    pub fn every(&self) -> Duration {
        self.every.unwrap_or(Duration::from_secs(900))
    }
}
