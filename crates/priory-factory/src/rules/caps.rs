//! The checks and warnings of spend and usage caps.

use super::problem;
use crate::factory::{Caps, Decider, Factory, Harness, Problem};
use std::collections::BTreeSet;

/// Claude Code's model aliases: a transcript names the full model, which no price key can predict.
const CLAUDE_ALIASES: &[&str] = &[
    "default",
    "sonnet",
    "opus",
    "haiku",
    "opusplan",
    "sonnet[1m]",
];

const CAPS_PRICED: &str = "needs prices.toml, which turns the steps' tokens into dollars";

/// A spend cap counts dollars, so a factory with a cap and no `prices.toml` would never reach it.
pub(super) fn check_caps(factory: &Factory, problems: &mut Vec<Problem>) {
    if !factory.prices.is_empty() {
        return;
    }
    if let Some(settings) = &factory.settings
        && settings
            .value
            .caps
            .as_ref()
            .is_some_and(Caps::counts_dollars)
    {
        let message = format!("`[caps]` {CAPS_PRICED}");
        problems.push(problem(settings, settings.lines.field("caps"), message));
    }
    for trigger in factory.triggers.values() {
        if trigger.value.caps.is_some() {
            let message = format!("`caps` {CAPS_PRICED}");
            problems.push(problem(trigger, trigger.lines.field("caps"), message));
        }
    }
}

/// The agents of model steps whose spend no cap can count: one whose model `prices.toml` does not
/// price. A Claude Code alias is let through, since Claude's transcript names the full model; Codex
/// names the model it was given. Only for a factory with a cap and a price table.
pub(super) fn caps_warnings(factory: &Factory) -> Vec<Problem> {
    let capped = factory.settings.as_ref().is_some_and(|settings| {
        settings
            .value
            .caps
            .as_ref()
            .is_some_and(Caps::counts_dollars)
    }) || factory
        .triggers
        .values()
        .any(|trigger| trigger.value.caps.is_some());
    if !capped || factory.prices.is_empty() {
        return Vec::new();
    }
    let named: BTreeSet<&str> = factory
        .workflows
        .values()
        .flat_map(|workflow| &workflow.value.steps)
        .filter(|step| step.decides == Decider::Model)
        .filter_map(|step| step.agent.as_deref())
        .collect();
    let mut warnings = Vec::new();
    for name in named {
        let Some(agent) = factory.agents.get(name) else {
            continue;
        };
        let alias = |model: &str| {
            matches!(agent.value.harness, Harness::ClaudeCode) && CLAUDE_ALIASES.contains(&model)
        };
        let Some(model) = agent
            .value
            .model
            .as_deref()
            .filter(|model| !alias(model))
            .filter(|model| !factory.prices.contains_key(*model))
        else {
            continue;
        };
        warnings.push(problem(
            agent,
            agent.lines.field("model"),
            format!(
                "the spend caps count nothing for agent `{name}`: prices.toml has no price for its model `{model}`"
            ),
        ));
    }
    warnings
}

/// A usage cap reads the Claude plan, so it holds nothing in a factory with no Claude agent.
pub(super) fn usage_warnings(factory: &Factory) -> Vec<Problem> {
    let Some(settings) = &factory.settings else {
        return Vec::new();
    };
    let capped = settings
        .value
        .caps
        .as_ref()
        .is_some_and(|caps| !caps.usage.is_empty());
    let claude = factory.agents.values().any(|agent| {
        matches!(
            agent.value.harness,
            Harness::ClaudeCode | Harness::ClaudeCloud
        )
    });
    if !capped || claude {
        return Vec::new();
    }
    vec![problem(
        settings,
        settings.lines.field("caps"),
        "`[caps.usage]` holds no run: the factory has no Claude Code agent, whose plan it reads"
            .to_owned(),
    )]
}
