//! `[caps.usage.<window>]`: a ceiling on the Claude plan's usage, in percent of one of its
//! windows. See `docs/daemon/spend.md`.

use crate::filters::Window;
use jiff::Timestamp;
use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, de::Error as _};
use std::fmt;
use std::time::Duration;

/// A window of the Claude plan that fills up and resets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PlanWindow {
    FiveHour,
    SevenDay,
}

impl PlanWindow {
    /// Its name in `factory.toml` and in the plan's usage snapshot.
    pub fn name(self) -> &'static str {
        match self {
            PlanWindow::FiveHour => "five_hour",
            PlanWindow::SevenDay => "seven_day",
        }
    }
}

impl fmt::Display for PlanWindow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// How old a reading may be before it is stale, when a cap sets no `max_age`.
pub const MAX_AGE: Duration = Duration::from_secs(600);

/// One usage cap: new runs wait while the window's reading is at its ceiling or above, or stale.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UsageCap {
    /// The percent of the window at which new runs wait, 1 to 100.
    #[serde(deserialize_with = "ceiling")]
    #[schemars(range(min = 1, max = 100))]
    pub ceiling: f64,
    /// How old a reading may be before new runs wait for a new one; 10m when unset, 1m at least.
    #[serde(default, deserialize_with = "max_age")]
    #[schemars(with = "String", regex(pattern = r"^0*[1-9][0-9]*[smhd]$"))]
    pub max_age: Option<Duration>,
    /// When the cap holds; always when unset. Outside it, the cap holds nothing.
    pub when: Option<Window>,
}

impl UsageCap {
    pub fn max_age(&self) -> Duration {
        self.max_age.unwrap_or(MAX_AGE)
    }

    /// Whether the cap holds at `at`, as its `when` reads it.
    pub fn applies(&self, at: Timestamp) -> bool {
        self.when.as_ref().is_none_or(|when| when.open(at))
    }
}

fn ceiling<'de, D: Deserializer<'de>>(input: D) -> Result<f64, D::Error> {
    let percent = f64::deserialize(input)?;
    if (1.0..=100.0).contains(&percent) {
        return Ok(percent);
    }
    Err(D::Error::custom(format!(
        "{percent} is not a usage ceiling: give a percent from 1 to 100"
    )))
}

fn max_age<'de, D: Deserializer<'de>>(input: D) -> Result<Option<Duration>, D::Error> {
    let age = crate::factory::duration(input)?;
    if age.is_some_and(|age| age < Duration::from_secs(60)) {
        return Err(D::Error::custom(
            "`max_age` is below 1m: give a reading at least a minute",
        ));
    }
    Ok(age)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn caps(text: &str) -> Result<BTreeMap<PlanWindow, UsageCap>, String> {
        toml::from_str(text).map_err(|error| error.to_string())
    }

    #[test]
    fn usage_cap_reads_both_windows_and_defaults_max_age() {
        let caps =
            caps("[seven_day]\nceiling = 40\n\n[five_hour]\nceiling = 80.5\nmax_age = \"2m\"\n")
                .unwrap();
        assert_eq!(caps[&PlanWindow::SevenDay].ceiling, 40.0);
        assert_eq!(
            caps[&PlanWindow::SevenDay].max_age(),
            Duration::from_secs(600)
        );
        assert_eq!(
            caps[&PlanWindow::FiveHour].max_age(),
            Duration::from_secs(120)
        );
    }

    #[test]
    fn usage_cap_refuses_a_bad_window_ceiling_or_max_age() {
        assert!(
            caps("[monthly]\nceiling = 40\n")
                .unwrap_err()
                .contains("unknown variant")
        );
        assert!(
            caps("[seven_day]\nceiling = 0\n")
                .unwrap_err()
                .contains("0 is not a usage ceiling")
        );
        assert!(
            caps("[seven_day]\nceiling = 101\n")
                .unwrap_err()
                .contains("101 is not a usage ceiling")
        );
        assert!(
            caps("[seven_day]\nceiling = 40\nmax_age = \"30s\"\n")
                .unwrap_err()
                .contains("`max_age` is below 1m")
        );
        assert!(
            caps("[seven_day]\nceiling = 40\nby = \"08:00\"\n")
                .unwrap_err()
                .contains("unknown field `by`")
        );
    }

    #[test]
    fn usage_cap_holds_only_inside_its_when() {
        let caps = caps(
            "[seven_day]\nceiling = 40\nwhen = { days = [\"mon\", \"tue\", \"wed\", \"thu\", \"fri\"], hours = \"08:00-18:00\", timezone = \"UTC\" }\n",
        )
        .unwrap();
        let cap = &caps[&PlanWindow::SevenDay];
        // 2026-12-04 is a Friday.
        assert!(cap.applies("2026-12-04T09:00:00Z".parse().unwrap()));
        assert!(!cap.applies("2026-12-04T19:00:00Z".parse().unwrap()));
        assert!(!cap.applies("2026-12-05T09:00:00Z".parse().unwrap()));
    }
}
