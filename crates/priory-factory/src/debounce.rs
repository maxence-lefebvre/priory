//! A trigger's `debounce` table: which events are one group, and when a group starts its tasks.

use crate::factory::duration;
use schemars::JsonSchema;
use serde::{Deserialize, Deserializer};
use std::time::Duration;

/// Folds a burst of matching events into a leading start, a trailing start, or both.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Debounce {
    /// Which events are one group: a dotted field path of the event's data, such as `name`, or a
    /// template of paths in braces, such as `{channel}:{thread}`. The task key when unset.
    #[serde(default, deserialize_with = "template")]
    #[schemars(with = "String", length(min = 1))]
    pub key: Option<Template>,
    /// How long a group waits with no new event before it closes; `10m` when unset.
    #[serde(default, deserialize_with = "duration")]
    #[schemars(with = "String", regex(pattern = r"^0*[1-9][0-9]*[smhd]$"))]
    pub quiet: Option<Duration>,
    /// Which edges of a group start a task: `leading`, `trailing` or `both`; `both` when unset.
    #[serde(default)]
    pub edges: Edges,
    /// The longest a group stays open from its first event, quiet or not; `1h` when unset.
    #[serde(default, deserialize_with = "duration")]
    #[schemars(with = "String", regex(pattern = r"^0*[1-9][0-9]*[smhd]$"))]
    pub max_wait: Option<Duration>,
}

impl Debounce {
    /// The longest `max_wait`: the intake reads back its groups this far.
    pub const MAX_WAIT_LIMIT: Duration = Duration::from_secs(7 * 86_400);

    pub fn quiet(&self) -> Duration {
        self.quiet.unwrap_or(Duration::from_secs(600))
    }

    pub fn max_wait(&self) -> Duration {
        self.max_wait.unwrap_or(Duration::from_secs(3600))
    }
}

/// Which edges of a group start a task.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Edges {
    /// The first event starts a task at once; the rest of the group starts none.
    Leading,
    /// The group starts one task when it closes, from its latest event.
    Trailing,
    /// The first event starts a task at once, and the group starts one more when it closes if
    /// another event arrived after the first.
    #[default]
    Both,
}

impl Edges {
    pub fn leading(self) -> bool {
        self != Edges::Trailing
    }

    pub fn trailing(self) -> bool {
        self != Edges::Leading
    }
}

/// A parsed `debounce.key`: literal text and field paths of the event's data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Template(Vec<Part>);

#[derive(Debug, Clone, PartialEq, Eq)]
enum Part {
    Text(String),
    Field(Vec<String>),
}

impl Template {
    /// Reads `text`: a field path such as `alarm.name`, or a template such as `{channel}:{thread}`.
    pub fn parse(text: &str) -> Result<Template, String> {
        if !text.contains(['{', '}']) {
            return Ok(Template(vec![Part::Field(path(text)?)]));
        }
        let mut parts = Vec::new();
        let mut rest = text;
        while let Some(open) = rest.find(['{', '}']) {
            let (before, from) = rest.split_at(open);
            let close = from
                .strip_prefix('{')
                .and_then(|from| from.find('}'))
                .ok_or_else(|| format!("{text:?} has a brace without its pair"))?;
            if !before.is_empty() {
                parts.push(Part::Text(before.to_owned()));
            }
            let field = path(&from[1..=close]).map_err(|error| format!("{text:?}: {error}"))?;
            parts.push(Part::Field(field));
            rest = &from[close + 2..];
        }
        if rest.contains(['{', '}']) {
            return Err(format!("{text:?} has a brace without its pair"));
        }
        if !rest.is_empty() {
            parts.push(Part::Text(rest.to_owned()));
        }
        Ok(Template(parts))
    }

    /// The group key for an event's `data`; none when a field it names is missing or null.
    pub fn render(&self, data: &serde_json::Value) -> Option<String> {
        let mut key = String::new();
        for part in &self.0 {
            match part {
                Part::Text(text) => key.push_str(text),
                Part::Field(path) => {
                    let value = path.iter().try_fold(data, |value, name| value.get(name))?;
                    match value {
                        serde_json::Value::Null => return None,
                        serde_json::Value::String(text) => key.push_str(text),
                        other => key.push_str(&other.to_string()),
                    }
                }
            }
        }
        Some(key)
    }
}

/// The names of a dotted field path, each one non-empty.
fn path(text: &str) -> Result<Vec<String>, String> {
    let names: Vec<String> = text.split('.').map(str::to_owned).collect();
    if names
        .iter()
        .any(|name| name.trim().is_empty() || name.contains(['{', '}']))
    {
        return Err(format!(
            "{text:?} is not a field path such as `name` or `alarm.name`"
        ));
    }
    Ok(names)
}

fn template<'de, D: Deserializer<'de>>(input: D) -> Result<Option<Template>, D::Error> {
    let text = String::deserialize(input)?;
    Template::parse(&text)
        .map(Some)
        .map_err(serde::de::Error::custom)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_path_or_a_template_renders_from_the_events_data() {
        let data =
            json!({ "channel": "C1", "thread": "17.5", "alarm": { "name": "Disk" }, "n": 3 });
        let cases = [
            ("alarm.name", Some("Disk")),
            ("{channel}:{thread}", Some("C1:17.5")),
            ("disk-{n}!", Some("disk-3!")),
            ("missing", None),
        ];
        for (text, key) in cases {
            let template = Template::parse(text).unwrap();
            assert_eq!(template.render(&data).as_deref(), key, "{text}");
        }
    }

    #[test]
    fn an_unpaired_brace_or_an_empty_path_is_refused() {
        for text in ["", "a..b", "{channel", "channel}", "{}", "{a}{b", "x{a}}"] {
            assert!(Template::parse(text).is_err(), "{text}");
        }
    }
}
