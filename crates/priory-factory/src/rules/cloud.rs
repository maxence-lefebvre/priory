//! The checks of agents and steps that run in the cloud.

use super::{cloud, problem};
use crate::factory::{Agent, Checkout, Effect, Factory, Harness, Loaded, Problem, Session, Step};

/// The outcomes a cloud step may route: the daemon stores the result, and has only these two.
pub const CLOUD_OUTCOMES: [&str; 2] = ["pushed", "failed"];

/// Refuses what a cloud session cannot take: it runs on Anthropic's machines, with no hook, MCP
/// server or local process.
pub(super) fn check_cloud(agent: &Loaded<Agent>, problems: &mut Vec<Problem>) {
    let value = &agent.value;
    if !matches!(value.harness, Harness::ClaudeCloud) {
        return;
    }
    let refused = [
        (
            "model",
            value.model.is_some(),
            "the cloud environment picks it",
        ),
        (
            "effort",
            value.effort.is_some(),
            "the cloud environment picks it",
        ),
        (
            "session",
            matches!(value.session, Session::Shared),
            "a cloud session serves one task",
        ),
        (
            "mcpServers",
            !value.mcp_servers.is_empty(),
            "a cloud session cannot reach this machine",
        ),
        (
            "connectors",
            !value.connectors.is_empty(),
            "Priory cannot check a cloud session's connectors",
        ),
        (
            "permissions",
            value.permissions.default_mode.is_some()
                || !value.permissions.allow.is_empty()
                || !value.permissions.deny.is_empty(),
            "the cloud environment sets its own",
        ),
        (
            "memory",
            value.memory.is_some(),
            "a cloud run takes no room on this machine",
        ),
        (
            "disk",
            value.disk.is_some(),
            "a cloud run takes no room on this machine",
        ),
        (
            "compactAt",
            value.compact_at.is_some(),
            "Priory cannot read a cloud session's context",
        ),
        (
            "contextGauge",
            value.context_gauge.is_some(),
            "Priory cannot read a cloud session's context",
        ),
        (
            "contextWindow",
            value.context_window.is_some(),
            "Priory cannot read a cloud session's context",
        ),
        (
            "secrets",
            value.secrets.is_some(),
            "Priory cannot set a cloud session's environment",
        ),
    ];
    for (field, _, why) in refused.iter().filter(|(_, set, _)| *set) {
        problems.push(problem(
            agent,
            agent.lines.field(field),
            format!("harness = \"claude-cloud\" cannot take `{field}`: {why}"),
        ));
    }
}

/// What a step whose agent runs in the cloud cannot have: the daemon stores its result from the
/// branch the session pushes, so nothing checks a proof, a guard or a plan field.
pub(super) fn cloud_step_problems(factory: &Factory, step: &Step, sandboxed: bool) -> Vec<String> {
    let cloud = |name: &String| cloud(factory, name);
    let mut problems = Vec::new();
    if let Some(debate) = &step.debate
        && debate.agents.iter().any(cloud)
    {
        problems.push(
            "a debate cannot name a claude-cloud agent: a cloud session has no turns Priory sees"
                .into(),
        );
    }
    let Some(agent) = step.agent.as_ref().filter(|name| cloud(name)) else {
        return problems;
    };
    let fields = [
        (!step.proof.is_empty(), "a `proof`"),
        (!step.guard.allow.is_empty(), "a `guard`"),
        (!step.plan_requires.is_empty(), "`plan_requires`"),
        (!step.gate.is_empty(), "a `gate`"),
        (step.budget.is_some(), "a `budget`"),
        (step.attach, "`attach`"),
        (step.keep, "`keep`"),
        (
            step.checkout == Checkout::Detached,
            "`checkout = \"detached\"`",
        ),
    ];
    for (_, field) in fields.iter().filter(|(set, _)| *set) {
        problems.push(format!(
            "agent `{agent}` runs in the cloud, so the step cannot have {field}: Priory never sees the session's work"
        ));
    }
    if matches!(step.effect, Effect::None | Effect::Read) {
        problems.push(format!(
            "agent `{agent}` runs in the cloud, so the step's `effect` cannot be `{}`: Priory pushes the task's branch before the session starts",
            step.effect.name()
        ));
    }
    if sandboxed {
        problems.push(format!(
            "agent `{agent}` runs in the cloud, so the workflow cannot have `sandbox`: Priory cannot jail a cloud session"
        ));
    }
    // Through the gateway, a cloud session calls `result` with any outcome of its step.
    let routed = |key: &&String| {
        factory.cloud_gateway().is_none() && !CLOUD_OUTCOMES.contains(&key.as_str())
    };
    for outcome in step.next.keys().filter(routed) {
        problems.push(format!(
            "agent `{agent}` runs in the cloud, so `next` cannot name outcome `{outcome}`: a cloud step ends `pushed` or `failed`"
        ));
    }
    problems
}
