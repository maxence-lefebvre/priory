//! `[caps.usage.<window>]`: a ceiling on the Claude plan's usage, in percent of one of its
//! windows. See `docs/daemon/spend.md`.

use crate::filters::Window;
use jiff::Timestamp;
use jiff::civil::{Date, Time, Weekday};
use jiff::tz::TimeZone;
use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::de::{self, MapAccess, Visitor};
use serde::{Deserialize, Deserializer, de::Error as _};
use std::borrow::Cow;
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

    /// The window named `name`, if one is.
    pub fn named(name: &str) -> Option<PlanWindow> {
        [PlanWindow::FiveHour, PlanWindow::SevenDay]
            .into_iter()
            .find(|window| window.name() == name)
    }
}

impl fmt::Display for PlanWindow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// How old a reading may be before it is stale, when a cap sets no `max_age`.
pub const MAX_AGE: Duration = Duration::from_secs(600);

/// The weekday names of a `ceiling` table, Monday first.
pub const WEEKDAYS: [&str; 7] = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];

/// One usage cap: new runs wait while the window's reading is at today's ceiling or above, or
/// stale unless `stale = "start"`.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UsageCap {
    /// The percent of the window at which new runs wait, 1 to 100: one number, or a table of one
    /// per weekday keyed `mon` to `sun`, such as `{ tue = 20, fri = 80 }`. A day the table leaves
    /// out takes the nearest earlier day's percent. `priory budget set` overrides it for one budget
    /// day.
    pub ceiling: Ceiling,
    /// When a budget day starts, `HH:MM` in the runner's time zone; `00:00` when unset. It picks
    /// the weekday of a `ceiling` table and ends a `priory budget set`.
    #[serde(default, deserialize_with = "crate::factory::time_of_day")]
    #[schemars(with = "String", regex(pattern = r"^([01]?[0-9]|2[0-3]):[0-5][0-9]$"))]
    pub day_starts: Option<Time>,
    /// What a missing, unreadable, malformed or stale reading does: `wait` holds new runs, `start`
    /// holds nothing. `wait` when unset. With `start`, a stale reading at the ceiling or above
    /// still holds until its window's reset passes.
    #[serde(default)]
    pub stale: Stale,
    /// A JSON file to read instead of the Claude Code snapshot file,
    /// `~/.cache/over9k/usage/claude.json`, which it reads when unset. A field holds a number or a
    /// string of one. A time above 100000000000 is read as milliseconds. A field that holds anything else is an error
    /// that names the file and the field. When the source has no reading, the cap reports the
    /// source's error.
    pub source: Option<Source>,
    /// How old a reading may be before it is stale; 10m when unset, 1m at least.
    #[serde(default, deserialize_with = "max_age")]
    #[schemars(with = "String", regex(pattern = r"^0*[1-9][0-9]*[smhd]$"))]
    pub max_age: Option<Duration>,
    /// When the cap holds; always when unset. It takes the `days`, `hours` and `timezone` of a
    /// runner filter's `when`, in the runner's own time zone without `timezone`, such as
    /// `{ days = ["mon", "tue", "wed", "thu", "fri"], hours = "08:00-18:00" }`. Outside it, the
    /// cap holds nothing.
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

    /// The budget day `at` falls in, read in `zone`: its weekday, and when the next day starts.
    pub fn day(&self, at: Timestamp, zone: &TimeZone) -> (Weekday, Timestamp) {
        let starts = self.day_starts.unwrap_or(Time::midnight());
        let date = at.to_zoned(zone.clone()).date();
        let start = |date: Date| {
            date.to_datetime(starts)
                .to_zoned(zone.clone())
                .map_or(at, |zoned| zoned.timestamp())
        };
        let today = start(date);
        if at < today {
            return (date.weekday().previous(), today);
        }
        (date.weekday(), date.tomorrow().map_or(at, start))
    }
}

/// A cap's ceiling: one percent for every day, or one per weekday.
#[derive(Debug, Clone, PartialEq)]
pub enum Ceiling {
    Fixed(f64),
    /// By weekday, Monday first. A day with none takes the nearest earlier day's.
    Weekdays([Option<f64>; 7]),
}

impl Ceiling {
    /// The ceiling of a budget day that falls on `day`.
    pub fn on(&self, day: Weekday) -> f64 {
        match self {
            Ceiling::Fixed(percent) => *percent,
            Ceiling::Weekdays(days) => {
                let today = day.to_monday_zero_offset() as usize;
                (0..7)
                    .find_map(|back| days[(today + 7 - back) % 7])
                    .unwrap_or(100.0)
            }
        }
    }
}

impl<'de> Deserialize<'de> for Ceiling {
    fn deserialize<D: Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
        struct Visit;
        impl<'de> Visitor<'de> for Visit {
            type Value = Ceiling;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("a percent, or a table of percents by weekday")
            }
            fn visit_i64<E: de::Error>(self, value: i64) -> Result<Ceiling, E> {
                percent(value as f64).map(Ceiling::Fixed)
            }
            fn visit_u64<E: de::Error>(self, value: u64) -> Result<Ceiling, E> {
                percent(value as f64).map(Ceiling::Fixed)
            }
            fn visit_f64<E: de::Error>(self, value: f64) -> Result<Ceiling, E> {
                percent(value).map(Ceiling::Fixed)
            }
            fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Ceiling, M::Error> {
                let mut days = [None; 7];
                while let Some((name, value)) = map.next_entry::<String, f64>()? {
                    let Some(index) = WEEKDAYS.iter().position(|day| *day == name) else {
                        return Err(M::Error::custom(format!(
                            "{name:?} is not a day: use mon, tue, wed, thu, fri, sat or sun"
                        )));
                    };
                    days[index] = Some(percent(value)?);
                }
                if days.iter().all(Option::is_none) {
                    return Err(M::Error::custom(
                        "`ceiling` is an empty table: give a percent for at least one day",
                    ));
                }
                Ok(Ceiling::Weekdays(days))
            }
        }
        input.deserialize_any(Visit)
    }
}

impl JsonSchema for Ceiling {
    fn schema_name() -> Cow<'static, str> {
        "Ceiling".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "oneOf": [
                { "maximum": 100, "minimum": 1, "type": "number" },
                {
                    "additionalProperties": { "maximum": 100, "minimum": 1, "type": "number" },
                    "minProperties": 1,
                    "propertyNames": { "enum": WEEKDAYS },
                    "type": "object"
                }
            ]
        })
    }
}

fn percent<E: de::Error>(percent: f64) -> Result<f64, E> {
    if (1.0..=100.0).contains(&percent) {
        return Ok(percent);
    }
    Err(E::custom(format!(
        "{percent} is not a usage ceiling: give a percent from 1 to 100"
    )))
}

/// What a cap does without a fresh reading.
#[derive(Debug, Clone, Copy, Default, PartialEq, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Stale {
    #[default]
    Wait,
    Start,
}

/// A JSON file that holds the reading, and the fields that hold its parts.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Source {
    /// The file, absolute or under `~/`.
    #[serde(deserialize_with = "file")]
    #[schemars(regex(pattern = r"^(/|~/)"))]
    pub file: String,
    /// The field of the used percent, such as `.seven_day.used_percentage`.
    #[schemars(with = "String", regex(pattern = r"^(\.[^.]+)+$"))]
    pub used: Field,
    /// The field of the reading's time in Unix seconds, such as `.at`.
    #[schemars(with = "String", regex(pattern = r"^(\.[^.]+)+$"))]
    pub at: Field,
    /// The field of the window's reset time in Unix seconds, if the file has one.
    #[schemars(with = "Option<String>", regex(pattern = r"^(\.[^.]+)+$"))]
    pub resets: Option<Field>,
}

fn file<'de, D: Deserializer<'de>>(input: D) -> Result<String, D::Error> {
    let file = String::deserialize(input)?;
    if file.starts_with('/') || file.starts_with("~/") {
        return Ok(file);
    }
    Err(D::Error::custom(format!(
        "{file:?} is not a usage file: give a path that is absolute or under ~/"
    )))
}

/// A field of a JSON document, written `.seven_day.used_percentage`.
#[derive(Debug, Clone, PartialEq)]
pub struct Field {
    shown: String,
    pointer: String,
}

impl Field {
    pub fn parse(text: &str) -> Result<Field, String> {
        let refused =
            || format!("{text:?} is not a field: give one such as .seven_day.used_percentage");
        let parts: Vec<&str> = text
            .strip_prefix('.')
            .ok_or_else(refused)?
            .split('.')
            .collect();
        if parts.iter().any(|part| part.is_empty()) {
            return Err(refused());
        }
        let pointer = parts
            .iter()
            .map(|part| format!("/{}", part.replace('~', "~0").replace('/', "~1")))
            .collect();
        Ok(Field {
            shown: text.to_owned(),
            pointer,
        })
    }

    /// Its value in `document`, if it has one.
    pub fn read<'v>(&self, document: &'v serde_json::Value) -> Option<&'v serde_json::Value> {
        document.pointer(&self.pointer)
    }
}

impl fmt::Display for Field {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.shown)
    }
}

impl<'de> Deserialize<'de> for Field {
    fn deserialize<D: Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
        Field::parse(&String::deserialize(input)?).map_err(D::Error::custom)
    }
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
    use proptest::prelude::*;
    use std::collections::BTreeMap;

    fn caps(text: &str) -> Result<BTreeMap<PlanWindow, UsageCap>, String> {
        toml::from_str(text).map_err(|error| error.to_string())
    }

    fn at(time: &str) -> Timestamp {
        time.parse().unwrap()
    }

    #[test]
    fn usage_cap_reads_both_windows_and_defaults_max_age() {
        let caps =
            caps("[seven_day]\nceiling = 40\n\n[five_hour]\nceiling = 80.5\nmax_age = \"2m\"\n")
                .unwrap();
        assert_eq!(caps[&PlanWindow::SevenDay].ceiling, Ceiling::Fixed(40.0));
        assert_eq!(caps[&PlanWindow::SevenDay].stale, Stale::Wait);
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
        let refused = [
            ("[monthly]\nceiling = 40\n", "unknown variant"),
            ("[seven_day]\nceiling = 0\n", "0 is not a usage ceiling"),
            ("[seven_day]\nceiling = 101\n", "101 is not a usage ceiling"),
            ("[seven_day]\nmax_age = \"5m\"\n", "missing field `ceiling`"),
            (
                "[seven_day]\nceiling = 40\nmax_age = \"30s\"\n",
                "`max_age` is below 1m",
            ),
            (
                "[seven_day]\nceiling = 40\nby = \"08:00\"\n",
                "unknown field `by`",
            ),
            (
                "[seven_day]\nceiling = { tue = 20, fri = 120 }\n",
                "120 is not a usage ceiling",
            ),
            (
                "[seven_day]\nceiling = { tuesday = 20 }\n",
                "\"tuesday\" is not a day",
            ),
            ("[seven_day]\nceiling = {}\n", "`ceiling` is an empty table"),
            (
                "[seven_day]\nceiling = 40\nday_starts = \"6am\"\n",
                "is not a time of day",
            ),
            (
                "[seven_day]\nceiling = 40\nstale = \"open\"\n",
                "unknown variant `open`",
            ),
            (
                "[seven_day]\nceiling = 40\nsource = { file = \"usage.json\", used = \".used\", at = \".at\" }\n",
                "is not a usage file",
            ),
            (
                "[seven_day]\nceiling = 40\nsource = { file = \"~/u.json\", used = \"used\", at = \".at\" }\n",
                "is not a field",
            ),
        ];
        for (text, error) in refused {
            let refused = caps(text).unwrap_err();
            assert!(refused.contains(error), "{text}: {refused}");
        }
    }

    #[test]
    fn usage_cap_holds_only_inside_its_when() {
        let caps = caps(
            "[seven_day]\nceiling = 40\nwhen = { days = [\"mon\", \"tue\", \"wed\", \"thu\", \"fri\"], hours = \"08:00-18:00\", timezone = \"UTC\" }\n",
        )
        .unwrap();
        let cap = &caps[&PlanWindow::SevenDay];
        // 2026-12-04 is a Friday.
        assert!(cap.applies(at("2026-12-04T09:00:00Z")));
        assert!(!cap.applies(at("2026-12-04T19:00:00Z")));
        assert!(!cap.applies(at("2026-12-05T09:00:00Z")));
    }

    #[test]
    fn usage_cap_takes_the_ceiling_of_its_budget_day_from_day_starts() {
        let caps = caps(
            "[seven_day]\nceiling = { tue = 20, wed = 40, thu = 60, fri = 80, mon = 97 }\nday_starts = \"06:00\"\n",
        )
        .unwrap();
        let cap = &caps[&PlanWindow::SevenDay];
        let ceiling = |time: &str| {
            let (day, next) = cap.day(at(time), &TimeZone::UTC);
            (cap.ceiling.on(day), next.to_string())
        };
        // 2026-12-15 is a Tuesday.
        assert_eq!(
            ceiling("2026-12-15T05:59:00Z"),
            (97.0, "2026-12-15T06:00:00Z".into())
        );
        assert_eq!(
            ceiling("2026-12-15T06:00:00Z"),
            (20.0, "2026-12-16T06:00:00Z".into())
        );
        assert_eq!(
            ceiling("2026-12-17T08:24:00Z"),
            (60.0, "2026-12-18T06:00:00Z".into())
        );
        // Saturday and Sunday name no ceiling, so they keep Friday's.
        assert_eq!(ceiling("2026-12-19T12:00:00Z").0, 80.0);
        assert_eq!(ceiling("2026-12-21T05:00:00Z").0, 80.0);
        assert_eq!(ceiling("2026-12-21T06:00:00Z").0, 97.0);
    }

    #[test]
    fn usage_cap_reads_a_source_field_by_its_path() {
        let caps = caps(
            "[seven_day]\nceiling = 40\nstale = \"start\"\nsource = { file = \"~/u.json\", used = \".seven_day.used_percentage\", at = \".at\" }\n",
        )
        .unwrap();
        let cap = &caps[&PlanWindow::SevenDay];
        assert_eq!(cap.stale, Stale::Start);
        let source = cap.source.as_ref().unwrap();
        let document = serde_json::json!({"at": 1, "seven_day": {"used_percentage": 12.5}});
        assert_eq!(source.used.read(&document), Some(&serde_json::json!(12.5)));
        assert_eq!(source.at.read(&document), Some(&serde_json::json!(1)));
        assert_eq!(source.used.to_string(), ".seven_day.used_percentage");
    }

    proptest! {
        #[test]
        fn usage_field_parse_never_panics_and_reads_what_it_names(text in ".{0,40}") {
            if let Ok(field) = Field::parse(&text) {
                let mut document = serde_json::json!(7);
                for part in text[1..].split('.').rev() {
                    document = serde_json::json!({ part: document });
                }
                prop_assert_eq!(field.read(&document), Some(&serde_json::json!(7)));
            }
        }
    }
}
