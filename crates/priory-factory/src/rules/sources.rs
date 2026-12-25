//! The checks of webhook, Linear and Slack triggers.

use super::{owner_name, problem};
use crate::factory::{FilterValue, Loaded, Problem, Trigger};
use std::collections::BTreeMap;

/// A source whose events arrive only by webhook: the one event it takes, its filters and its key.
pub(super) struct Hooked {
    source: &'static str,
    vendor: &'static str,
    on: &'static str,
    filters: &'static [&'static str],
    key: &'static str,
    events: &'static str,
}

pub(super) const SENTRY: Hooked = Hooked {
    source: "sentry",
    vendor: "Sentry",
    on: "issue.created",
    filters: &["project", "level"],
    key: "issue.id",
    events: "events",
};

pub(super) const HONEYCOMB: Hooked = Hooked {
    source: "honeycomb",
    vendor: "Honeycomb",
    on: "trigger.fired",
    filters: &["environment", "trigger"],
    key: "trigger.id",
    events: "alerts",
};

pub(super) const FIGMA: Hooked = Hooked {
    source: "figma",
    vendor: "Figma",
    on: "file.comment_created",
    filters: &["file"],
    key: "file.key",
    events: "comments",
};

pub(super) const CLOUDWATCH: Hooked = Hooked {
    source: "cloudwatch",
    vendor: "CloudWatch",
    on: "alarm.state_changed",
    filters: &["name", "state", "previous_state"],
    key: "alarm.arn",
    events: "alarm state changes",
};

pub(super) const INTERCOM: Hooked = Hooked {
    source: "intercom",
    vendor: "Intercom",
    on: "conversation.created",
    filters: &[],
    key: "conversation.id",
    events: "conversations",
};

/// A trigger of a webhook-only source takes its one event, its filters and its key, and needs its
/// `[webhooks.<source>]` table.
pub(super) fn check_hooked(
    trigger: &Loaded<Trigger>,
    hooked: &Hooked,
    webhook: bool,
    problems: &mut Vec<Problem>,
) {
    let value = &trigger.value;
    let Hooked {
        source, vendor, on, ..
    } = hooked;
    let a = if source.starts_with(['a', 'e', 'i', 'o', 'u']) {
        "an"
    } else {
        "a"
    };
    let mut report = |field: &str, message: String| {
        let line = trigger.lines.field(field).or(trigger.lines.field("source"));
        problems.push(problem(trigger, line, message));
    };
    if value.backfill.is_some() {
        report(
            "backfill",
            "only a GitHub, Linear or Slack trigger has `backfill`".into(),
        );
    }
    if !webhook {
        report(
            "source",
            format!(
                "{a} `{source}` trigger needs `[webhooks.{source}]` in factory.toml: {vendor} {} arrive only by webhook",
                hooked.events
            ),
        );
    }
    if value.on != *on {
        report(
            "on",
            format!("{a} `{source}` trigger handles `{on}`, not `{}`", value.on),
        );
    }
    if value.filter.as_ref().is_some_and(|filter| {
        filter
            .keys()
            .any(|key| !hooked.filters.contains(&key.as_str()))
    }) {
        let message = match hooked.filters {
            [] => format!("{a} `{source}` trigger takes no `filter`"),
            filters => format!(
                "{a} `{source}` trigger filters on `{}`",
                filters.join("` or `")
            ),
        };
        report("filter", message);
    }
    if value.repo.as_deref().is_some_and(|repo| !owner_name(repo)) {
        report(
            "repo",
            format!("{a} {vendor} trigger's `repo` is `owner/name`"),
        );
    }
    if value.key.as_deref().is_some_and(|key| key != hooked.key) {
        report(
            "key",
            format!("{a} {vendor} trigger's `key` is `{}`", hooked.key),
        );
    }
}

/// The types of a Linear workflow state.
const STATES: [&str; 7] = [
    "triage",
    "backlog",
    "unstarted",
    "started",
    "completed",
    "canceled",
    "duplicate",
];

/// Whether `user` has the shape of an email or of a Linear id, a UUID.
fn linear_user(user: &str) -> bool {
    match user.split_once('@') {
        Some((name, host)) => {
            !name.is_empty() && !host.is_empty() && !user.contains(char::is_whitespace)
        }
        None => {
            let groups: Vec<usize> = user.split('-').map(str::len).collect();
            groups == [8, 4, 4, 4, 12] && user.chars().all(|c| c == '-' || c.is_ascii_hexdigit())
        }
    }
}

pub(super) fn check_linear(trigger: &Loaded<Trigger>, problems: &mut Vec<Problem>) {
    let value = &trigger.value;
    let view = value.source == "linear.view";
    let (on, filters): (&[&str], &[&str]) = match value.source.as_str() {
        "linear.view" => (&["issue.entered", "issue.left"], &[]),
        "linear.project" => (&["issue.entered", "issue.left"], &["assignee", "state"]),
        _ => (
            &["issue.created", "issue.state_changed", "comment.created"],
            &["team", "project", "label", "state"],
        ),
    };
    let mut report = |field: &str, message: String| {
        let line = trigger.lines.field(field).or(trigger.lines.field("source"));
        problems.push(problem(trigger, line, message));
    };
    if view != value.view.is_some() {
        report(
            "view",
            "a `linear.view` trigger, and only it, names a `view`".into(),
        );
    }
    if !on.contains(&value.on.as_str()) {
        let on = on
            .iter()
            .map(|on| format!("`{on}`"))
            .collect::<Vec<_>>()
            .join(", ");
        report(
            "on",
            format!(
                "a `{}` trigger handles {on}, not `{}`",
                value.source, value.on
            ),
        );
    }
    let unknown = |filter: &BTreeMap<String, FilterValue>| {
        filter.keys().any(|key| !filters.contains(&key.as_str()))
    };
    if value.filter.as_ref().is_some_and(unknown) {
        let message = match value.source.as_str() {
            "linear.view" => "a `linear.view` trigger takes no `filter`: its view filters",
            "linear.project" => "a `linear.project` trigger filters on `assignee` or `state`",
            _ => "a `linear` trigger filters on `team`, `project`, `label` or `state`",
        };
        report("filter", message.to_string());
    }
    if value.source == "linear.project" {
        let named = |project: &str| {
            !project.is_empty()
                && project
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "-_".contains(c))
        };
        if !value.project.as_deref().is_some_and(named) {
            report(
                "project",
                "a `linear.project` trigger names a `project`: its UUID or its slug id".into(),
            );
        }
        let filter = |key: &str| value.filter.as_ref().and_then(|filter| filter.get(key));
        if filter("assignee")
            .and_then(FilterValue::one)
            .is_some_and(|assignee| !linear_user(assignee))
        {
            report(
                "filter",
                "filter `assignee` is a Linear user's id or email".into(),
            );
        }
        let states = match filter("state") {
            Some(FilterValue::One(state)) => std::slice::from_ref(state),
            Some(FilterValue::Any(states)) => states.as_slice(),
            None => &[],
        };
        if filter("state").is_some()
            && (states.is_empty() || states.iter().any(|state| !STATES.contains(&state.as_str())))
        {
            report(
                "filter",
                format!(
                    "filter `state` lists state types: `{}`",
                    STATES.join("`, `")
                ),
            );
        }
    }
    if value.repo.as_deref().is_some_and(|repo| !owner_name(repo)) {
        report("repo", "a Linear trigger's `repo` is `owner/name`".into());
    }
    if value
        .key
        .as_deref()
        .is_some_and(|key| key != "issue.identifier")
    {
        report(
            "key",
            "a Linear trigger's `key` is `issue.identifier`".into(),
        );
    }
}

pub(super) fn check_slack(trigger: &Loaded<Trigger>, problems: &mut Vec<Problem>) {
    let value = &trigger.value;
    let mut report = |field: &str, message: String| {
        let line = trigger.lines.field(field).or(trigger.lines.field("source"));
        problems.push(problem(trigger, line, message));
    };
    if value.on != "message.posted" {
        report(
            "on",
            format!(
                "a Slack trigger handles `message.posted`, not `{}`",
                value.on
            ),
        );
    }
    if value.channel.as_deref().is_none_or(str::is_empty) {
        report(
            "channel",
            "a Slack trigger needs `channel = \"<channel id>\"`".into(),
        );
    }
    if value
        .filter
        .as_ref()
        .is_some_and(|filter| filter.keys().any(|key| key != "text"))
    {
        report("filter", "a Slack trigger filters on `text` only".into());
    }
    if value.view.is_some() {
        report("source", "a Slack trigger names no `view`".into());
    }
    if value.repo.as_deref().is_some_and(|repo| !owner_name(repo)) {
        report("repo", "a Slack trigger's `repo` is `owner/name`".into());
    }
    if value.key.as_deref().is_some_and(|key| key != "message.ts") {
        report("key", "a Slack trigger's `key` is `message.ts`".into());
    }
}
