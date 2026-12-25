//! The checks of lanes and bands.

use super::problem;
use crate::factory::{Loaded, Problem};
use crate::lanes::{self, Lanes};

pub(super) fn not_a_lane(lane: &str) -> String {
    format!("lane `{lane}` is not `<team>/<theme>`")
}

pub(super) fn check_lanes(lanes: &Loaded<Lanes>, problems: &mut Vec<Problem>) {
    if let Some(fallback) = lanes
        .value
        .fallback
        .as_deref()
        .filter(|lane| !lanes::well_formed(lane))
    {
        problems.push(problem(
            lanes,
            lanes.lines.field("fallback"),
            not_a_lane(fallback),
        ));
    }
    for (index, rule) in lanes.value.rules.iter().enumerate() {
        let at = lanes.lines.step(index);
        if rule.is_bare() {
            problems.push(problem(
                lanes,
                at,
                "a rule needs `key`, `team`, `project` or `branch`".into(),
            ));
        }
        if !lanes::well_formed(&rule.lane) {
            problems.push(problem(lanes, at, not_a_lane(&rule.lane)));
        }
    }
    for name in lanes
        .value
        .lane
        .keys()
        .filter(|name| !lanes::well_formed(name))
    {
        problems.push(problem(
            lanes,
            lanes.lines.field("lane"),
            format!("`[lane]` `{name}` is not a lane such as `team/theme`"),
        ));
    }
    for (name, _) in lanes
        .value
        .lane
        .iter()
        .filter(|(_, lane)| lane.is_incomplete())
    {
        problems.push(problem(
            lanes,
            lanes.lines.field("lane"),
            format!(
                "`[lane]` `{name}` needs `max_running` beside `when`, and `when` beside `max_running_outside`"
            ),
        ));
    }
}

pub(super) fn check_band<T>(
    loaded: &Loaded<T>,
    key: &str,
    band: Option<&str>,
    bands: &[&str],
    problems: &mut Vec<Problem>,
) {
    if let Some(band) = band.filter(|band| !bands.contains(band)) {
        problems.push(problem(
            loaded,
            loaded.lines.field(key),
            format!("{key} `{band}` is not one of {}", bands.join(", ")),
        ));
    }
}
