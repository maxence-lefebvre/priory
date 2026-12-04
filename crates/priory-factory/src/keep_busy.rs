//! `keep-busy.toml`: the pools a picker takes items from while the factory has headroom. See
//! `docs/reference/keep-busy.md`.

use crate::factory::{Factory, Loaded, Problem};
use schemars::JsonSchema;
use serde::Deserialize;
use std::collections::BTreeSet;
use std::num::NonZeroU32;

/// `keep-busy.toml`: the pools in the person's order, and how many picked tasks may wait to start.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(title = "keep-busy")]
pub struct KeepBusy {
    /// The most picked tasks that have not started yet; 1 when unset.
    #[serde(default = "one")]
    #[schemars(range(min = 1))]
    pub depth: NonZeroU32,
    /// The pools, in the order the picker walks them.
    #[serde(default)]
    pub pools: Vec<Pool>,
}

fn one() -> NonZeroU32 {
    NonZeroU32::MIN
}

/// `[[pools]]`: one named, ordered list of items that a trigger with `pool` fills.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Pool {
    /// The name a trigger's `pool` gives.
    pub name: String,
    /// The band of the tasks the picker requests from it; `later` when unset.
    pub band: Option<String>,
    /// The runner that fills and picks it, which a factory of several runners needs until runners
    /// claim pool items on the log.
    pub runner: Option<String>,
}

impl Pool {
    /// The band of its picked tasks.
    pub fn band(&self) -> &str {
        self.band.as_deref().unwrap_or("later")
    }
}

/// How far an agent may take an item without a person, as the person sorted it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Zone {
    Green,
    Yellow,
    Red,
}

impl Zone {
    pub fn as_str(self) -> &'static str {
        match self {
            Zone::Green => "green",
            Zone::Yellow => "yellow",
            Zone::Red => "red",
        }
    }

    /// The zone the labels `zone:green`, `zone:yellow` or `zone:red` give. An item with no zone,
    /// two zones or an unknown zone is red.
    pub fn of<'a>(labels: impl IntoIterator<Item = &'a str>) -> Zone {
        let mut zones = labels
            .into_iter()
            .filter_map(|label| label.strip_prefix("zone:"))
            .collect::<BTreeSet<_>>()
            .into_iter();
        match (zones.next(), zones.next()) {
            (Some("green"), None) => Zone::Green,
            (Some("yellow"), None) => Zone::Yellow,
            _ => Zone::Red,
        }
    }
}

/// What `priory check` refuses in `keep-busy.toml` and the triggers that name its pools.
pub fn check(factory: &Factory) -> Vec<Problem> {
    let mut problems = Vec::new();
    let names = pool_names(factory);
    for (name, trigger) in &factory.triggers {
        let Some(pool) = &trigger.value.pool else {
            continue;
        };
        if !names.contains(pool.as_str()) {
            problems.push(problem(
                trigger,
                trigger.lines.field("pool"),
                format!("`pool` names `{pool}`, which is no pool of keep-busy.toml"),
            ));
        }
        if trigger.value.key.is_none() {
            problems.push(problem(
                trigger,
                trigger.lines.field("pool"),
                format!("trigger `{name}` fills pool `{pool}` and needs a `key`"),
            ));
        }
    }
    let Some(keep_busy) = &factory.keep_busy else {
        return problems;
    };
    let bands = factory.bands();
    let mut seen = BTreeSet::new();
    for pool in &keep_busy.value.pools {
        if !seen.insert(pool.name.as_str()) {
            problems.push(problem(
                keep_busy,
                keep_busy.lines.field("pools"),
                format!("two pools are named `{}`", pool.name),
            ));
        }
        if !bands.contains(&pool.band()) {
            problems.push(problem(
                keep_busy,
                keep_busy.lines.field("pools"),
                format!(
                    "pool `{}` has band `{}`, which is not one of {}",
                    pool.name,
                    pool.band(),
                    bands.join(", ")
                ),
            ));
        }
        match &pool.runner {
            Some(runner) if !factory.runners.contains_key(runner) => problems.push(problem(
                keep_busy,
                keep_busy.lines.field("pools"),
                format!(
                    "pool `{}` names runner `{runner}`, which has no file in runners/",
                    pool.name
                ),
            )),
            None if factory.runners.len() > 1 => problems.push(problem(
                keep_busy,
                keep_busy.lines.field("pools"),
                format!(
                    "pool `{}` needs `runner` in a factory of {} runners: name the one runner that fills and picks it",
                    pool.name,
                    factory.runners.len()
                ),
            )),
            _ => {}
        }
    }
    problems
}

/// What `priory check` warns of: a pool no trigger fills, and a pool trigger whose tasks are staged.
pub fn warnings(factory: &Factory) -> Vec<Problem> {
    let mut warnings = Vec::new();
    for (name, trigger) in &factory.triggers {
        if let Some(pool) = &trigger.value.pool
            && trigger.value.staged == Some(true)
        {
            warnings.push(problem(
                trigger,
                trigger.lines.field("staged"),
                format!(
                    "trigger `{name}` fills pool `{pool}` with `staged = true`: its picked tasks stop before writing"
                ),
            ));
        }
    }
    let Some(keep_busy) = &factory.keep_busy else {
        return warnings;
    };
    for pool in &keep_busy.value.pools {
        let filled = factory
            .triggers
            .values()
            .any(|trigger| trigger.value.pool.as_deref() == Some(pool.name.as_str()));
        if !filled {
            warnings.push(problem(
                keep_busy,
                keep_busy.lines.field("pools"),
                format!(
                    "no trigger fills pool `{}`: give a trigger `pool = \"{}\"`",
                    pool.name, pool.name
                ),
            ));
        }
    }
    warnings
}

fn pool_names(factory: &Factory) -> BTreeSet<&str> {
    factory
        .keep_busy
        .iter()
        .flat_map(|keep_busy| &keep_busy.value.pools)
        .map(|pool| pool.name.as_str())
        .collect()
}

fn problem<T>(loaded: &Loaded<T>, line: Option<usize>, message: String) -> Problem {
    Problem {
        file: loaded.file.clone(),
        at: line.map(|line| line.to_string()),
        message,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn one_zone_label_gives_its_zone_and_anything_else_is_red() {
        for (labels, zone) in [
            (vec!["zone:yellow", "bug"], Zone::Yellow),
            (vec!["zone:green"], Zone::Green),
            (vec!["zone:red"], Zone::Red),
            (vec!["bug"], Zone::Red),
            (vec![], Zone::Red),
            (vec!["zone:yellow", "zone:green"], Zone::Red),
            (vec!["zone:yellow", "zone:yellow"], Zone::Yellow),
            (vec!["zone:blue"], Zone::Red),
            (vec!["zone:Yellow"], Zone::Red),
        ] {
            assert_eq!(Zone::of(labels.iter().copied()), zone, "{labels:?}");
        }
    }

    proptest! {
        #[test]
        fn any_labels_give_a_zone_that_is_yellow_only_from_one_yellow_label(
            labels in prop::collection::vec(prop_oneof![
                Just("zone:yellow".to_owned()),
                Just("zone:green".to_owned()),
                "zone:[a-z]{0,6}",
                ".{0,12}",
            ], 0..6),
        ) {
            let zone = Zone::of(labels.iter().map(String::as_str));
            let zones: BTreeSet<_> = labels.iter().filter_map(|label| label.strip_prefix("zone:")).collect();
            prop_assert_eq!(zone == Zone::Yellow, zones.len() == 1 && zones.contains("yellow"));
        }
    }
}
