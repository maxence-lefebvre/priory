//! Named secrets: what `factory.toml` declares, what each run starts with, and their check rules.

use crate::factory::{Factory, Problem, Step};
use crate::rules::{owner_name, problem, variable_name};
use schemars::JsonSchema;
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

/// `[secrets.<name>]`: a value a run can get, which a variable of the daemon's environment holds.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Secret {
    /// The variable of the daemon's environment that holds the value, never the value itself. Every
    /// run starts without it.
    pub env: String,
    /// The variable the run gets the value under, such as `GH_TOKEN`. It cannot be one of the
    /// daemon's own secret variables, such as `PRIORY_TOKEN`.
    #[serde(rename = "as")]
    pub to: String,
    /// The repositories, each `owner/name` in any case, whose tasks' runs get it. Unset, every
    /// repository's. `priory check` warns about an entry that no `[repos]` key, trigger or sweep
    /// names.
    pub repos: Option<Vec<String>>,
}

impl Secret {
    /// Whether a run of a task in `repo` gets it.
    pub fn serves(&self, repo: Option<&str>) -> bool {
        match (&self.repos, repo) {
            (None, _) => true,
            (Some(repos), Some(repo)) => repos.iter().any(|listed| same_repo(listed, repo)),
            (Some(_), None) => false,
        }
    }

    /// Whether a task's run could get both, so they must not share an `as`.
    fn overlaps(&self, other: &Secret) -> bool {
        match (&self.repos, &other.repos) {
            (Some(mine), Some(theirs)) => mine
                .iter()
                .any(|repo| theirs.iter().any(|other| same_repo(repo, other))),
            _ => true,
        }
    }
}

/// `[staged]`: the secrets a staged task's irreversible run gets in place of its agent's own, so
/// that run can hold a token that only reads.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Staged {
    /// The declared secrets every staged irreversible run gets, and only these. `priory check`
    /// refuses a name the factory does not declare, and two names under one `as`.
    pub secrets: Vec<String>,
}

/// Whether two `owner/name` repositories are the same one: GitHub ignores their case.
fn same_repo(one: &str, other: &str) -> bool {
    one.eq_ignore_ascii_case(other)
}

/// One `priory check` warning for each `repos` entry of a declared secret that names no repository
/// the factory names: a `[repos]` key, the sweeper's or a trigger's.
pub(crate) fn warnings(factory: &Factory) -> Vec<Problem> {
    let Some(settings) = &factory.settings else {
        return Vec::new();
    };
    let at = settings.lines.field("secrets");
    let mut warnings = Vec::new();
    for (name, secret) in factory.secrets() {
        for repo in secret.repos.iter().flatten() {
            if owner_name(repo) && !factory.named_repos().any(|named| same_repo(named, repo)) {
                warnings.push(problem(
                    settings,
                    at,
                    format!(
                        "secret `{name}` has `repos` entry `{repo}`, which no `[repos]` key, trigger or sweep names, so a run gets it only for a task that names that repository"
                    ),
                ));
            }
        }
    }
    warnings
}

/// What a run starts with: the variables it loses, and each secret it gets.
#[derive(Debug, Default)]
pub struct Scrub<'a> {
    /// The variables the run starts without, by name, sorted.
    pub unset: Vec<String>,
    /// Each secret the run gets, with its name.
    pub given: Vec<(&'a str, &'a Secret)>,
}

static NONE: BTreeMap<String, Secret> = BTreeMap::new();

impl Factory {
    /// The secrets `factory.toml` declares, by name.
    pub fn secrets(&self) -> &BTreeMap<String, Secret> {
        self.settings
            .as_ref()
            .map_or(&NONE, |settings| &settings.value.secrets)
    }

    /// The secrets `[staged]` names, or `None` when the factory has no `[staged]` table, so staged
    /// runs keep their agent's own credentials.
    pub fn staged_secrets(&self) -> Option<&[String]> {
        let settings = self.settings.as_ref()?;
        settings
            .value
            .staged
            .as_ref()
            .map(|staged| staged.secrets.as_slice())
    }

    /// What a run that names `named` starts with, for a task in `repo`. `None` names no secret and
    /// keeps the daemon's `as` variables; a name the factory does not declare is skipped.
    pub fn scrub(&self, named: Option<&[String]>, repo: Option<&str>) -> Scrub<'_> {
        let declared = self.secrets();
        let given: Vec<(&str, &Secret)> = named
            .unwrap_or_default()
            .iter()
            .filter_map(|name| declared.get_key_value(name))
            .filter(|(_, secret)| secret.serves(repo))
            .map(|(name, secret)| (name.as_str(), secret))
            .collect();
        let mut unset: BTreeSet<String> = self.own_secret_envs().into_iter().collect();
        if named.is_some() {
            unset.extend(declared.values().map(|secret| secret.to.clone()));
        }
        for (_, secret) in &given {
            unset.remove(&secret.to);
        }
        Scrub {
            unset: unset.into_iter().collect(),
            given,
        }
    }
}

/// One row of `priory check --explain`'s credentials table.
pub struct Credentials<'a> {
    pub agent: &'a str,
    /// The secrets it names, or `None` when it keeps the person's own credentials.
    pub secrets: Option<&'a [String]>,
    /// Each variable it gets, with the repositories whose tasks give it, or `None` for every one.
    pub gets: Vec<(&'a str, Option<&'a [String]>)>,
}

/// Each agent's secrets and the variables they give its runs, when the factory declares any.
pub fn credentials(factory: &Factory) -> Vec<Credentials<'_>> {
    let declared = factory.secrets();
    if declared.is_empty() {
        return Vec::new();
    }
    factory
        .agents
        .iter()
        .map(|(name, agent)| {
            let secrets = agent.value.secrets.as_deref();
            let gets = secrets
                .unwrap_or_default()
                .iter()
                .filter_map(|name| declared.get(name))
                .map(|secret| (secret.to.as_str(), secret.repos.as_deref()))
                .collect();
            Credentials {
                agent: name,
                secrets,
                gets,
            }
        })
        .collect()
}

/// What is wrong with the declared secrets and with each name an agent or a step gives.
pub(crate) fn problems(factory: &Factory) -> Vec<Problem> {
    let mut problems = Vec::new();
    let declared = factory.secrets();
    if let Some(settings) = &factory.settings {
        let at = settings.lines.field("secrets");
        let mut daemon = factory.daemon_secret_envs();
        daemon.extend(factory.shared_secret_envs());
        for (name, secret) in declared {
            for message in declared_problems(name, secret, &daemon) {
                problems.push(problem(settings, at, message));
            }
        }
    }
    if let (Some(settings), Some(named)) = (&factory.settings, factory.staged_secrets()) {
        let at = settings.lines.field("staged");
        for message in named_problems("`[staged]`", named, declared) {
            problems.push(problem(settings, at, message));
        }
    }
    if let (Some(settings), Some(named)) = (
        &factory.settings,
        factory
            .preview()
            .and_then(|preview| preview.secrets.as_deref()),
    ) {
        let at = settings.lines.field("preview");
        for message in named_problems("`[preview]`", named, declared) {
            problems.push(problem(settings, at, message));
        }
    }
    for (name, agent) in &factory.agents {
        let Some(named) = &agent.value.secrets else {
            continue;
        };
        let at = agent.lines.field("secrets");
        for message in named_problems(&format!("agent `{name}`"), named, declared) {
            problems.push(problem(agent, at, message));
        }
    }
    for (name, workflow) in &factory.workflows {
        for (index, step) in workflow.value.steps.iter().enumerate() {
            let Some(named) = &step.secrets else {
                continue;
            };
            let at = workflow.lines.step(index);
            let who = format!("step `{}` of workflow `{name}`", step.id);
            for message in named_problems(&who, named, declared) {
                problems.push(problem(workflow, at, message));
            }
            if !takes_secrets(step) {
                problems.push(problem(
                    workflow,
                    at,
                    format!("{who} names `secrets`, which only a `run` action or a `record` command gets"),
                ));
            }
        }
    }
    problems
}

fn takes_secrets(step: &Step) -> bool {
    step.action.as_deref() == Some("run") || step.record.is_some()
}

fn declared_problems(name: &str, secret: &Secret, daemon: &[String]) -> Vec<String> {
    let mut problems = Vec::new();
    for (field, variable) in [("env", &secret.env), ("as", &secret.to)] {
        if !variable_name(variable) {
            problems.push(format!(
                "secret `{name}` has `{field}` `{variable}`, which is not a variable name"
            ));
        }
    }
    if daemon.contains(&secret.to) {
        problems.push(format!(
            "secret `{name}` has `as` `{}`, which holds a secret of the daemon",
            secret.to
        ));
    }
    for repo in secret.repos.iter().flatten() {
        if !owner_name(repo) {
            problems.push(format!(
                "secret `{name}` has `repos` entry `{repo}`, which is not `owner/name`"
            ));
        }
    }
    problems
}

fn named_problems(who: &str, named: &[String], declared: &BTreeMap<String, Secret>) -> Vec<String> {
    let mut problems = Vec::new();
    let mut known: Vec<(&str, &Secret)> = Vec::new();
    for name in named {
        let Some(secret) = declared.get(name) else {
            problems.push(format!(
                "{who} names secret `{name}`, which `factory.toml` does not declare"
            ));
            continue;
        };
        if let Some((other, _)) = known
            .iter()
            .find(|(_, other)| other.to == secret.to && other.overlaps(secret))
        {
            problems.push(format!(
                "{who} gets `{}` from both secret `{other}` and secret `{name}`",
                secret.to
            ));
        }
        known.push((name, secret));
    }
    problems
}
