//! The checks of GitHub triggers, repositories and tokens.

use super::problem;
use crate::factory::{Factory, FilterValue, Loaded, Problem, Recipe, Trigger};
use std::collections::BTreeMap;

pub(crate) const REVIEW_REQUESTED: &str = "pull_request.review_requested";

/// The comments and reviews on a pull request a GitHub trigger can start a task from.
pub const FEEDBACK: [&str; 3] = [
    "pull_request.comment",
    "pull_request_review_comment",
    "pull_request_review.submitted",
];

/// A review request trigger polls one person's requests in every repository, so it names that
/// person and no repository, filter or key; `repos` only narrows which requests start tasks.
fn check_review_request(trigger: &Loaded<Trigger>, problems: &mut Vec<Problem>) {
    let value = &trigger.value;
    let mut report = |field: &str, message: &str| {
        let line = trigger.lines.field(field).or(trigger.lines.field("on"));
        problems.push(problem(trigger, line, message.into()));
    };
    let login = |login: &str| {
        !login.is_empty()
            && !login.starts_with('-')
            && login.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
    };
    if !value.reviewer.as_deref().is_some_and(login) {
        report(
            "reviewer",
            "a `pull_request.review_requested` trigger needs `reviewer = \"<GitHub login>\"`",
        );
    }
    let slug = |slug: &str| {
        !slug.is_empty()
            && !slug.starts_with('-')
            && slug
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    };
    if value.teams.as_deref() == Some(&[]) {
        report(
            "teams",
            "`teams` is empty: list an `org/team`, or leave `teams` out for the reviewer's own requests",
        );
    }
    for team in value.teams.iter().flatten() {
        if !team
            .split_once('/')
            .is_some_and(|(org, name)| login(org) && slug(name))
        {
            report(
                "teams",
                &format!("team `{team}` is not `org/team`, a GitHub organization and team slug"),
            );
        }
    }
    match value.repos.as_deref() {
        Some([]) => report(
            "repos",
            "`repos` is empty, so the trigger starts no task: list an `owner/name`, or leave `repos` out for every repository",
        ),
        Some(repos) => {
            for repo in repos.iter().filter(|repo| !owner_name(repo)) {
                report(
                    "repos",
                    &format!("`repos` names `{repo}`: a GitHub `owner/name`"),
                );
            }
        }
        None => {}
    }
    for (field, set) in [
        ("repo", value.repo.is_some()),
        ("filter", value.filter.is_some()),
        ("key", value.key.is_some()),
    ] {
        if set {
            let hint = if field == "repo" {
                "; list repositories in `repos` to start tasks only there"
            } else {
                ""
            };
            report(
                field,
                &format!(
                    "a `pull_request.review_requested` trigger takes no `{field}`: its tasks work in the pull request's repository, keyed by it and the reviewer{hint}"
                ),
            );
        }
    }
}

/// Why a repository's recipe `name` cannot run: no command, two, or one the guard holds
/// irreversible, since a recipe runs with no person's approval.
pub(super) fn recipe_problem(
    guards: &crate::guard::Guards,
    name: &str,
    recipe: &Recipe,
) -> Option<String> {
    match (&recipe.argv, &recipe.shell) {
        (Some(_), Some(_)) => {
            return Some(format!("{name} needs one of `argv` or `shell`, not both"));
        }
        (None, None) => return Some(format!("{name} needs one of `argv` or `shell`")),
        (Some(argv), None) if argv.first().is_none_or(String::is_empty) => {
            return Some(format!("{name} needs a program in `argv`"));
        }
        (None, Some(shell)) if shell.trim().is_empty() => {
            return Some(format!("{name} needs a command in `shell`"));
        }
        _ => {}
    }
    let command = recipe.command();
    let hit = guards
        .hits("Bash", Some(&command), &|_, _| None, &|_| None)
        .into_iter()
        .next()?;
    Some(format!(
        "{name} runs `{}`, which the guard `{}` holds irreversible: a recipe runs with no person's approval",
        hit.call, hit.guard
    ))
}

/// `[intake] github_tokens`: each key a GitHub owner, each value an environment variable name.
pub(super) fn check_github_tokens(factory: &Factory, problems: &mut Vec<Problem>) {
    let Some(settings) = &factory.settings else {
        return;
    };
    for (owner, variable) in &settings.value.intake.github_tokens {
        let message = if !owner_name(&format!("{owner}/x")) {
            format!("`[intake] github_tokens` names `{owner}`: a GitHub owner, such as `acme`")
        } else if !variable_name(variable) {
            format!(
                "`[intake] github_tokens.{owner}` is `{variable}`: an environment variable name, such as `GH_TOKEN_ACME`"
            )
        } else if crate::factory::GH_TOKEN_VARIABLES.contains(&variable.as_str()) {
            format!(
                "`[intake] github_tokens.{owner}` is `{variable}`, which `gh` reads for every call: name a variable of its own, such as `GH_TOKEN_ACME`"
            )
        } else {
            continue;
        };
        problems.push(problem(settings, settings.lines.field("intake"), message));
    }
    let owners: Vec<&String> = settings.value.intake.github_tokens.keys().collect();
    for (index, owner) in owners.iter().enumerate() {
        if let Some(first) = owners[..index]
            .iter()
            .find(|other| other.eq_ignore_ascii_case(owner))
        {
            problems.push(problem(
                settings,
                settings.lines.field("intake"),
                format!(
                    "`[intake] github_tokens` names `{first}` and `{owner}`, which differ only in case: GitHub owners match without case, so keep one"
                ),
            ));
        }
    }
    if let Some(host) = &settings.value.intake.host
        && !host_name(host)
    {
        problems.push(problem(
            settings,
            settings.lines.field("intake"),
            format!("`[intake] host` is `{host}`: a host name, such as `diocese`"),
        ));
    }
    if let Some(login) = &settings.value.intake.github_login
        && !owner_name(&format!("{login}/x"))
    {
        problems.push(problem(
            settings,
            settings.lines.field("intake"),
            format!("`[intake] github_login` is `{login}`: a GitHub login, such as `octocat`"),
        ));
    }
}

/// Whether `name` is a host name: a letter or digit, then letters, digits, `.` or `-`.
fn host_name(name: &str) -> bool {
    name.chars()
        .next()
        .is_some_and(|first| first.is_ascii_alphanumeric())
        && name
            .chars()
            .all(|char| char.is_ascii_alphanumeric() || char == '.' || char == '-')
}

/// Whether `name` is an environment variable name: a letter or `_`, then letters, digits or `_`.
pub(crate) fn variable_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
        && chars.all(|next| next.is_ascii_alphanumeric() || next == '_')
}

pub(crate) fn owner_name(repo: &str) -> bool {
    priory_runtime::runtime::check_repo(repo).is_ok()
}

pub(super) fn check_repo(trigger: &Loaded<Trigger>, source: &str, problems: &mut Vec<Problem>) {
    if !trigger.value.repo.as_deref().is_some_and(owner_name) {
        problems.push(problem(
            trigger,
            trigger
                .lines
                .field("repo")
                .or(trigger.lines.field("source")),
            format!("a {source} trigger needs `repo = \"owner/name\"`"),
        ));
    }
}

pub(super) fn check_github(trigger: &Loaded<Trigger>, problems: &mut Vec<Problem>) {
    let value = &trigger.value;
    if value.on == REVIEW_REQUESTED {
        return check_review_request(trigger, problems);
    }
    check_repo(trigger, "GitHub", problems);
    const ON: [&str; 4] = [
        "issues.labeled",
        "issues.opened",
        "pull_request.labeled",
        "pull_request.opened",
    ];
    let feedback = FEEDBACK.contains(&value.on.as_str());
    if !ON.contains(&value.on.as_str()) && !feedback {
        problems.push(problem(
            trigger,
            trigger.lines.field("on").or(trigger.lines.field("source")),
            format!(
                "a GitHub trigger handles `issues.labeled`, `issues.opened`, `pull_request.labeled`, `pull_request.opened`, `{}` or `{REVIEW_REQUESTED}`, not `{}`",
                FEEDBACK.join("`, `"),
                value.on
            ),
        ));
    }
    let label_only = |filter: &BTreeMap<String, FilterValue>| {
        value.on.ends_with(".labeled") && filter.keys().all(|key| key == "label")
    };
    let by_people = |filter: &BTreeMap<String, FilterValue>| {
        filter.contains_key("author")
            && filter
                .keys()
                .all(|key| ["author", "commenter"].contains(&key.as_str()))
    };
    if feedback && !value.filter.as_ref().is_some_and(by_people) {
        problems.push(problem(
            trigger,
            trigger.lines.field("filter").or(trigger.lines.field("on")),
            format!(
                "a `{}` trigger needs `filter = {{ author = \"<GitHub login>\" }}`, and takes `commenter` too",
                value.on
            ),
        ));
    }
    if !feedback && !value.filter.as_ref().is_none_or(label_only) {
        problems.push(problem(
            trigger,
            trigger.lines.field("filter"),
            "`filter` works only with `on = \"*.labeled\"`, on `label`".into(),
        ));
    }
    let number = if value.on.starts_with("pull_request") {
        "pull_request.number"
    } else {
        "issue.number"
    };
    if value.key.as_deref().is_some_and(|key| key != number) {
        problems.push(problem(
            trigger,
            trigger.lines.field("key"),
            format!("a GitHub trigger's `key` is `{number}`"),
        ));
    }
}
