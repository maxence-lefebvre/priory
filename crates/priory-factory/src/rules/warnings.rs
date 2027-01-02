//! The warnings `priory check` prints and does not refuse.

use super::{caps_warnings, fresh_before_idle_compact, problem, usage_warnings, variable_name};
use crate::factory::{
    Decider, Effect, Factory, Harness, Problem, ScoreKind, Session, Step, Terminal,
};
use std::collections::BTreeSet;

/// The warnings `priory check` prints and does not refuse: a judge whose model is also an agent's,
/// since a model tends to prefer its own work.
pub fn warnings(factory: &Factory, host: Option<&str>) -> Vec<crate::warning::Warning> {
    let mut warnings: Vec<crate::warning::Warning> = Vec::new();
    warnings.extend(early_warnings(factory).into_iter().map(Into::into));
    warnings.extend(crate::keep_busy::warnings(factory));
    warnings.extend(late_warnings(factory, host).into_iter().map(Into::into));
    warnings
}

/// The warnings with no code that print before the keep-busy ones.
fn early_warnings(factory: &Factory) -> Vec<Problem> {
    let mut warnings = Vec::new();
    for scorer in factory.scorers.values() {
        let Some(model) = scorer.value.model.as_deref() else {
            continue;
        };
        if scorer.value.kind != ScoreKind::Judge {
            continue;
        }
        let same: Vec<&str> = factory
            .agents
            .iter()
            .filter(|(_, agent)| agent.value.model.as_deref() == Some(model))
            .map(|(name, _)| name.as_str())
            .collect();
        if !same.is_empty() {
            warnings.push(problem(
                scorer,
                scorer.lines.field("model"),
                format!(
                    "the judge's model `{model}` is also the model of {}: a model tends to prefer its own work",
                    same.iter()
                        .map(|name| format!("agent `{name}`"))
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
            ));
        }
    }
    for agent in factory.agents.values() {
        if matches!(agent.value.session, Session::Shared)
            && fresh_before_idle_compact(&agent.value) == Some(false)
        {
            let message = "`idleCompactAt` compacts a session that `freshAfterIdle` drops later, unless a task resumes it in between: keep one of the two".to_owned();
            warnings.push(problem(agent, agent.lines.field("freshAfterIdle"), message));
        }
    }
    let main = crate::factory::main_folder();
    for runner in factory.runners.values() {
        for name in runner
            .value
            .main_folder_entries(&crate::factory::folder_path(&main))
        {
            let message = format!(
                "`accounts` gives `{name}` the main account's folder, {main}: it shows the main account's readings, and the main account needs no entry"
            );
            warnings.push(problem(runner, runner.lines.field("accounts"), message));
        }
    }
    if let Some(settings) = &factory.settings {
        for message in settings.value.private.warnings() {
            warnings.push(problem(settings, settings.lines.field("private"), message));
        }
    }
    warnings.extend(super::terms_warning(factory));
    warnings.extend(caps_warnings(factory));
    warnings.extend(usage_warnings(factory));
    warnings.extend(cloud_warnings(factory));
    warnings.extend(crate::secrets::warnings(factory));
    warnings
}

/// The warnings with no code that print after the keep-busy ones.
fn late_warnings(factory: &Factory, host: Option<&str>) -> Vec<Problem> {
    let mut warnings = keep_warnings(factory);
    warnings.extend(unrecommended_warnings(factory));
    if let Some(settings) = &factory.settings
        && factory.intake_elsewhere(host).is_none()
    {
        for (owner, variable) in &settings.value.intake.github_tokens {
            if variable_name(variable)
                && std::env::var_os(variable).is_none_or(|value| value.is_empty())
            {
                warnings.push(problem(
                    settings,
                    settings.lines.field("intake"),
                    format!("`[intake] github_tokens.{owner}` names `{variable}`, which is unset or empty here: the intake fails the polls of `{owner}`'s repositories without it"),
                ));
            }
        }
    }
    warnings
}

/// A kept run with `attach` opens a terminal no one can type into without `[serve] terminal = "type"`.
fn keep_warnings(factory: &Factory) -> Vec<Problem> {
    let typing = factory
        .serve()
        .is_some_and(|serve| serve.terminal == Terminal::Type);
    if typing {
        return Vec::new();
    }
    let mut warnings = Vec::new();
    for workflow in factory.workflows.values() {
        for (index, step) in workflow.value.steps.iter().enumerate() {
            if step.keep && step.attach {
                let message = format!(
                    "step `{}` has `keep = true` and `attach = true`, and `[serve] terminal` is not \"type\": no one can take the keyboard of its kept run, so people only watch it",
                    step.id
                );
                warnings.push(problem(workflow, workflow.lines.step(index), message));
            }
        }
    }
    warnings
}

/// A human step's ask with options and no recommendation cannot be answered on one tap or scored.
fn unrecommended_warnings(factory: &Factory) -> Vec<Problem> {
    let mut warnings = Vec::new();
    for workflow in factory.workflows.values() {
        for (index, step) in workflow.value.steps.iter().enumerate() {
            let silent = step.recommendation.is_none() && step.rationale.is_none();
            if step.decides == Decider::Human && !step.options.is_empty() && silent {
                let message = format!(
                    "human step `{}` has `options` and neither `recommendation` nor `rationale`: name the option its ask recommends, or say in `rationale` why it recommends none",
                    step.id
                );
                warnings.push(problem(workflow, workflow.lines.step(index), message));
            }
        }
    }
    warnings
}

/// A cloud step starts with a push of the task's branch, which publishes what local steps committed
/// with no person's look, and only a repository that opts in starts one.
fn cloud_warnings(factory: &Factory) -> Vec<Problem> {
    let mut warnings = Vec::new();
    let is_cloud = |step: &Step| step.agent.as_ref().is_some_and(|name| cloud(factory, name));
    for workflow in factory.workflows.values() {
        let steps = &workflow.value.steps;
        let mut any = false;
        for (index, step) in steps.iter().enumerate() {
            any |= is_cloud(step);
            let commits = (step.decides == Decider::Model || step.action.as_deref() == Some("run"))
                && !matches!(step.effect, Effect::None | Effect::Read)
                && !is_cloud(step);
            if !commits {
                continue;
            }
            let mut seen = BTreeSet::new();
            let mut ahead: Vec<&str> = step.next.values().map(String::as_str).collect();
            while let Some(id) = ahead.pop() {
                let Some(target) = steps.iter().find(|target| target.id == id) else {
                    continue;
                };
                if target.decides == Decider::Human || !seen.insert(id) {
                    continue;
                }
                if is_cloud(target) {
                    let message = format!(
                        "step `{}` may commit and leads to cloud step `{id}` with no human step between: the cloud step pushes its commits to GitHub before a person sees them",
                        step.id
                    );
                    let line = workflow.lines.step(index);
                    warnings.push(problem(workflow, line, message));
                }
                ahead.extend(target.next.values().map(String::as_str));
            }
        }
        let opted = factory
            .settings
            .as_ref()
            .is_some_and(|settings| settings.value.repos.values().any(|repo| repo.cloud));
        if any && !opted {
            warnings.push(problem(
                workflow,
                None,
                "has a cloud step, and no repository sets `cloud = true` in `[repos]`: its tasks block before their first session".into(),
            ));
        }
    }
    warnings
}

/// Whether agent `name` runs in the cloud.
pub(super) fn cloud(factory: &Factory, name: &str) -> bool {
    factory
        .agents
        .get(name)
        .is_some_and(|agent| matches!(agent.value.harness, Harness::ClaudeCloud))
}
