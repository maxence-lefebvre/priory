//! `[accounts]` of `factory.toml`, the agent key `accounts`, and an account's own ceilings.

use schemars::JsonSchema;
use serde::Deserialize;

/// `[accounts]`: which Claude account of a runner a run starts on.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Accounts {
    /// `main`: every run uses the daemon's own account, whatever the runner files name. `room`: a
    /// run that starts a new session takes the first account it may use that is signed in, has a
    /// fresh reading and has room under every usage cap: `main` first, then the runner file's
    /// order. `main` when unset. Anthropic's terms do not say whether this use of several
    /// subscriptions is allowed, so `priory check` prints a notice while it is `room`.
    #[serde(default)]
    pub pick: Pick,
}

/// How the daemon picks a run's account.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum Pick {
    #[default]
    Main,
    Room,
}

/// The agent key `accounts`: the runner accounts its runs may use, in the runner file's order.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(untagged, expecting = "expected \"any\" or a list of account names")]
pub enum Allowed {
    /// `"any"`: every account of the runner.
    Any(AnyAccount),
    /// Those accounts only, such as `["main", "second"]`.
    Named(Vec<String>),
}

/// The word `any`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum AnyAccount {
    Any,
}

impl Allowed {
    /// Whether it lets a run use the account `name`.
    pub fn allows(&self, name: &str) -> bool {
        match self {
            Allowed::Any(_) => true,
            Allowed::Named(names) => names.iter().any(|named| named == name),
        }
    }

    /// Whether it names the main account alone.
    pub fn main_only(&self) -> bool {
        matches!(self, Allowed::Named(names) if names.iter().all(|name| name == "main"))
    }
}

/// An account's own usage cap ceilings, in percent, in place of each cap's `ceiling`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AccountCeiling {
    /// The five-hour window's ceiling on this account, 1 to 100; the cap's own when unset.
    #[schemars(range(min = 1, max = 100))]
    pub five_hour: Option<u8>,
    /// The seven-day window's ceiling on this account, 1 to 100; the cap's own when unset.
    #[schemars(range(min = 1, max = 100))]
    pub seven_day: Option<u8>,
}

impl AccountCeiling {
    /// Its ceiling on `window`, if it sets one.
    pub fn on(&self, window: crate::usage::PlanWindow) -> Option<f64> {
        match window {
            crate::usage::PlanWindow::FiveHour => self.five_hour,
            crate::usage::PlanWindow::SevenDay => self.seven_day,
        }
        .map(f64::from)
    }
}
