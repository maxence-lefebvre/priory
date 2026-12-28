//! `runners/<name>.toml`: a runner's platform, share and price.

use super::{MemoryGate, on};
use schemars::JsonSchema;
use serde::Deserialize;
use serde::de::{Deserializer, Error as _};

/// `runners/<tailscale-hostname>.toml` or `.yaml`: a machine that runs agents. Capacity is
/// measured live, so the file holds the platform and the share its agents may take.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(title = "runner")]
pub struct Runner {
    pub platform: Platform,
    /// The share of the machine its agents may take together; 90% of each when unset.
    pub agents: Option<Share>,
    /// Whether the factory's `[upgrade]` applies to this machine.
    #[serde(default = "on")]
    pub upgrade: bool,
    /// The tasks it claims and starts: only those every filter whose window is open accepts.
    #[serde(default)]
    pub filters: Vec<crate::filters::Filter>,
    #[serde(default)]
    pub memory: MemoryGate,
    /// This machine's `[moves]`, in place of the factory's.
    pub moves: Option<super::Moves>,
}

/// The machine's operating system and CPU architecture.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Platform {
    pub os: Os,
    /// The CPU architecture, such as `x86_64` or `aarch64`.
    pub arch: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum Os {
    Linux,
    Macos,
    Windows,
}

/// Shares such as `60%`, above 0 and at most 100%.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Share {
    /// The fraction of the machine's CPUs the runner's agents may load together.
    #[serde(default, deserialize_with = "percent")]
    #[schemars(
        with = "String",
        regex(pattern = r"^(?=[^%]*[1-9])(0*100(\.0*)?|0*[0-9]{1,2}(\.[0-9]*)?|\.[0-9]+)%$")
    )]
    pub cpu: Option<f64>,
    /// The fraction of the machine's memory the runner's agents may take together.
    #[serde(default, deserialize_with = "percent")]
    #[schemars(
        with = "String",
        regex(pattern = r"^(?=[^%]*[1-9])(0*100(\.0*)?|0*[0-9]{1,2}(\.[0-9]*)?|\.[0-9]+)%$")
    )]
    pub memory: Option<f64>,
}

/// A share such as `60%`, as a fraction above 0 and at most 1.
fn percent<'de, D: serde::Deserializer<'de>>(input: D) -> Result<Option<f64>, D::Error> {
    let text = String::deserialize(input)?;
    text.strip_suffix('%')
        .and_then(|number| number.parse::<f64>().ok())
        .filter(|number| *number > 0.0 && *number <= 100.0)
        .map(|number| Some(number / 100.0))
        .ok_or_else(|| {
            serde::de::Error::custom(format!("{text:?} is not a share such as 60% or 90%"))
        })
}

/// Dollars per million tokens of each kind, for one model.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Price {
    #[serde(deserialize_with = "dollars")]
    pub input: f64,
    #[serde(deserialize_with = "dollars")]
    pub output: f64,
    #[serde(deserialize_with = "dollars")]
    pub cache_read: f64,
    #[serde(deserialize_with = "dollars")]
    pub cache_write: f64,
}

fn dollars<'de, D: Deserializer<'de>>(deserializer: D) -> Result<f64, D::Error> {
    let rate = f64::deserialize(deserializer)?;
    if rate.is_finite() && rate >= 0.0 {
        return Ok(rate);
    }
    Err(D::Error::custom(format!(
        "{rate} is not a price: give dollars per million tokens, zero or more"
    )))
}
