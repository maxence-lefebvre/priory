//! The checks of `[accounts]`, the agent key `accounts` and each account's ceilings.

use super::problem;
use crate::factory::{Factory, Harness, Pick, Problem};
use std::collections::BTreeSet;

/// Where the note on Anthropic's terms for several accounts is.
pub const TERMS: &str = "https://maxence-lefebvre.github.io/priory/design/multiple-accounts.html#what-anthropics-terms-say";

/// Refuses an agent's `accounts` that would move a run off `main` when it needs it, a name no
/// runner file names, `pick = "room"` with no account to pick, a ceiling outside 1 to 100, and a
/// cloud environment that is not one account's own `env_` id.
pub(super) fn check_accounts(factory: &Factory, problems: &mut Vec<Problem>) {
    let named: BTreeSet<&str> = factory
        .runners
        .values()
        .flat_map(|runner| {
            runner
                .value
                .accounts
                .iter()
                .map(|account| account.name.as_str())
        })
        .chain(["main"])
        .collect();
    for agent in factory.agents.values() {
        let Some(allowed) = &agent.value.accounts else {
            continue;
        };
        let line = agent.lines.field("accounts");
        let stays = match agent.value.harness {
            Harness::Codex => Some("a codex agent cannot take `accounts`: it runs on another plan"),
            Harness::ClaudeCode if !allowed.main_only() && !agent.value.connectors.is_empty() => {
                Some(
                    "an agent with `connectors` takes only `accounts = [\"main\"]`: its connectors belong to the main account",
                )
            }
            _ => None,
        };
        if let Some(message) = stays {
            problems.push(problem(agent, line, message.to_owned()));
        }
        let crate::factory::Allowed::Named(names) = allowed else {
            continue;
        };
        if names.is_empty() {
            let message = "`accounts` is empty: name at least `main`, or leave it out".to_owned();
            problems.push(problem(agent, line, message));
        }
        for name in names.iter().filter(|_| !factory.runners.is_empty()) {
            if !named.contains(name.as_str()) {
                let message =
                    format!("`accounts` names `{name}`, which no runner file's `accounts` names");
                problems.push(problem(agent, line, message));
            } else if matches!(agent.value.harness, Harness::ClaudeCloud)
                && name != "main"
                && entries(factory, name).any(|entry| entry.cloud_environment.is_none())
            {
                let message = format!(
                    "`accounts` names `{name}`, whose runner file entry names no `cloud_environment`, so no cloud run may start on it"
                );
                problems.push(problem(agent, line, message));
            }
        }
    }
    let mut environments = std::collections::BTreeMap::new();
    for runner in factory.runners.values() {
        for account in &runner.value.accounts {
            let Some(id) = &account.cloud_environment else {
                continue;
            };
            let line = runner.lines.field("accounts");
            if !id.starts_with("env_") {
                let message = format!(
                    "`accounts` gives `{}` the cloud environment {id:?}: give its `env_` id",
                    account.name
                );
                problems.push(problem(runner, line, message));
            }
            let first = environments.entry(account.name.as_str()).or_insert(id);
            if *first != id {
                let message = format!(
                    "`accounts` gives `{}` the cloud environment {id}, and another runner file gives it {first}: one account has one environment",
                    account.name
                );
                problems.push(problem(runner, line, message));
            }
        }
    }
    for runner in factory.runners.values() {
        for account in &runner.value.accounts {
            let Some(ceiling) = account.ceiling else {
                continue;
            };
            for (window, percent) in [
                ("five_hour", ceiling.five_hour),
                ("seven_day", ceiling.seven_day),
            ] {
                if percent.is_some_and(|percent| !(1..=100).contains(&percent)) {
                    let message = format!(
                        "`accounts` gives `{}` a {window} ceiling of {}: give 1 to 100",
                        account.name,
                        percent.unwrap_or_default()
                    );
                    problems.push(problem(runner, runner.lines.field("accounts"), message));
                }
            }
        }
    }
    let Some(settings) = &factory.settings else {
        return;
    };
    if settings.value.accounts.pick == Pick::Room && named.len() == 1 {
        let message = "`[accounts] pick = \"room\"` has no account to pick: no runner file names one under `accounts`".to_owned();
        problems.push(problem(settings, settings.lines.field("accounts"), message));
    }
}

/// The notice `priory check` prints while `pick = "room"`.
pub(super) fn terms_warning(factory: &Factory) -> Option<Problem> {
    let settings = factory.settings.as_ref()?;
    (settings.value.accounts.pick == Pick::Room).then(|| {
        problem(
            settings,
            settings.lines.field("accounts"),
            format!(
                "`[accounts] pick = \"room\"` starts runs on another Claude account when the main one is full. Anthropic's terms do not say whether this use of several subscriptions is allowed: {TERMS}"
            ),
        )
    })
}

/// Each runner file's entry for the account `name`.
fn entries<'a>(
    factory: &'a Factory,
    name: &'a str,
) -> impl Iterator<Item = &'a crate::factory::Account> {
    factory
        .runners
        .values()
        .flat_map(|runner| &runner.value.accounts)
        .filter(move |entry| entry.name == name)
}
