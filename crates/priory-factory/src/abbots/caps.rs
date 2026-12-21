//! An abbot's `[caps]`: what one wake may spend, how many workers run at once, and what its wakes
//! and workers together may spend in a budget day and in any hour.

use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::de::{self, Visitor};
use serde::{Deserialize, Deserializer};
use std::borrow::Cow;
use std::fmt;

/// `[caps]` of an abbot file.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Caps {
    /// What one wake may spend, in dollars: each wake's `task` cap, with the usual `raise` or
    /// `stop` ask.
    #[serde(default, deserialize_with = "crate::factory::cap")]
    #[schemars(extend("exclusiveMinimum" = 0))]
    pub wake: Option<f64>,
    /// How many of its workers run at once; a new one waits past it.
    #[schemars(range(min = 1))]
    pub workers: Option<u32>,
    /// What its wakes and workers may spend in a budget day: a percent of the seven-day window,
    /// such as `"2%"`, or dollars, such as `3.0`.
    pub day: Option<Day>,
    /// What its wakes and workers may spend over the last 60 minutes before its breaker pauses it:
    /// a percent of the seven-day window an hour, such as `"0.5%/h"`, or dollars an hour.
    pub burn: Option<Burn>,
}

/// A cap as a percent of the seven-day window or as dollars.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Amount {
    Percent(f64),
    Dollars(f64),
}

impl Amount {
    /// The amount as `priory abbots` names it: `2%` or `$3.00`.
    pub fn shown(&self) -> String {
        match self {
            Amount::Percent(percent) => format!("{percent}%"),
            Amount::Dollars(dollars) => format!("${dollars:.2}"),
        }
    }
}

/// `day`: an `Amount`, its percent written `"2%"`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Day(pub Amount);

/// `burn`: an `Amount` an hour, its percent written `"0.5%/h"`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Burn(pub Amount);

/// Reads `text` as a percent of the week: `N%`, with `/h` after it when `hourly`.
pub fn parse_percent(text: &str, hourly: bool) -> Result<f64, String> {
    let form = if hourly { "\"0.5%/h\"" } else { "\"2%\"" };
    let refused = || {
        format!(
            "{text:?} is not a percent of the week: write it as {form}, or give dollars as a number"
        )
    };
    let text = text.trim();
    let text = match hourly {
        true => text.strip_suffix("/h").ok_or_else(refused)?,
        false => text,
    };
    let number = text.strip_suffix('%').ok_or_else(refused)?.trim();
    let percent: f64 = number.parse().map_err(|_| refused())?;
    if percent.is_finite() && percent > 0.0 && percent <= 100.0 {
        return Ok(percent);
    }
    Err(format!(
        "{text:?} is not a percent of the week: give one above 0 and at most 100"
    ))
}

struct Visit {
    hourly: bool,
}

impl Visitor<'_> for Visit {
    type Value = Amount;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self.hourly {
            true => f.write_str("a percent of the week an hour such as \"0.5%/h\", or dollars"),
            false => f.write_str("a percent of the week such as \"2%\", or dollars"),
        }
    }

    fn visit_i64<E: de::Error>(self, value: i64) -> Result<Amount, E> {
        self.visit_f64(value as f64)
    }

    fn visit_u64<E: de::Error>(self, value: u64) -> Result<Amount, E> {
        self.visit_f64(value as f64)
    }

    fn visit_f64<E: de::Error>(self, value: f64) -> Result<Amount, E> {
        if value.is_finite() && value > 0.0 {
            return Ok(Amount::Dollars(value));
        }
        Err(E::custom(format!(
            "{value} is not a spend cap: give dollars above zero"
        )))
    }

    fn visit_str<E: de::Error>(self, value: &str) -> Result<Amount, E> {
        parse_percent(value, self.hourly)
            .map(Amount::Percent)
            .map_err(E::custom)
    }
}

impl<'de> Deserialize<'de> for Day {
    fn deserialize<D: Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
        input.deserialize_any(Visit { hourly: false }).map(Day)
    }
}

impl<'de> Deserialize<'de> for Burn {
    fn deserialize<D: Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
        input.deserialize_any(Visit { hourly: true }).map(Burn)
    }
}

impl JsonSchema for Day {
    fn schema_name() -> Cow<'static, str> {
        "AbbotDay".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "oneOf": [
                { "exclusiveMinimum": 0, "type": "number" },
                { "pattern": r"^\s*[0-9]*\.?[0-9]+\s*%\s*$", "type": "string" }
            ]
        })
    }
}

impl JsonSchema for Burn {
    fn schema_name() -> Cow<'static, str> {
        "AbbotBurn".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "oneOf": [
                { "exclusiveMinimum": 0, "type": "number" },
                { "pattern": r"^\s*[0-9]*\.?[0-9]+\s*%/h\s*$", "type": "string" }
            ]
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn a_percent_reads_with_its_sign_and_an_hourly_one_with_its_suffix() {
        assert_eq!(parse_percent("2%", false), Ok(2.0));
        assert_eq!(parse_percent(" 0.5%/h", true), Ok(0.5));
        assert!(parse_percent("0.5%", true).is_err());
        assert!(parse_percent("2", false).is_err());
        assert!(parse_percent("0%", false).is_err());
        assert!(parse_percent("101%", false).is_err());
    }

    proptest! {
        #[test]
        fn any_text_parses_or_is_refused_without_a_panic(text in ".{0,24}", hourly: bool) {
            if let Ok(percent) = parse_percent(&text, hourly) {
                prop_assert!(percent > 0.0 && percent <= 100.0);
            }
        }

        #[test]
        fn a_percent_written_back_reads_the_same(percent in 0.01f64..100.0, hourly: bool) {
            let text = format!("{percent}%{}", if hourly { "/h" } else { "" });
            prop_assert_eq!(parse_percent(&text, hourly), Ok(percent));
        }
    }
}
