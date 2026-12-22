use priory_factory::factory::{Factory, GH_TOKEN_VARIABLES};
use priory_factory::review_tokens::token_owner;
use priory_runtime::runtime::{command_timeout, output_within};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use std::collections::BTreeMap;
use std::process::Command;
use std::time::Duration;

const PAGE: usize = 100;

static VIEWER: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// The variable that holds each repository owner's GitHub token, by lowercase owner:
/// `[intake] github_tokens`.
static TOKENS: std::sync::OnceLock<BTreeMap<String, String>> = std::sync::OnceLock::new();

/// The `[intake] github_tokens` entry of the review request trigger whose `repos` lists each
/// repository, by lowercase `owner/name`: the first trigger by name, when several list it.
static REVIEW_OWNERS: std::sync::OnceLock<BTreeMap<String, String>> = std::sync::OnceLock::new();

/// Sets the variable that holds each owner's GitHub token, the review owner of each listed
/// repository, and the login the runners post as, once per process. A set login is the viewer,
/// so `gh` is never asked: a GitHub App's would differ.
pub(super) fn configure(factory: &Factory) {
    let variables = factory.github_tokens().into_iter().flatten();
    let _ = TOKENS.set(
        variables
            .map(|(owner, variable)| (owner.to_ascii_lowercase(), variable.clone()))
            .collect(),
    );
    let mut owners = BTreeMap::new();
    for loaded in factory.triggers.values() {
        let trigger = &loaded.value;
        // As the intake picks its review request triggers: the GitHub ones that name a reviewer.
        if trigger.source != "github" || trigger.reviewer.is_none() {
            continue;
        }
        let Some(owner) = factory
            .github_tokens()
            .and_then(|tokens| token_owner(tokens, trigger))
        else {
            continue;
        };
        for repo in trigger.repos.iter().flatten() {
            owners
                .entry(repo.to_ascii_lowercase())
                .or_insert_with(|| owner.to_ascii_lowercase());
        }
    }
    let _ = REVIEW_OWNERS.set(owners);
    if let Some(login) = factory.github_login() {
        let _ = VIEWER.set(login.to_owned());
    }
}

/// The owner of the repository a call reads: from a `repos/<owner>/<name>` path, or the `owner=`
/// field of a GraphQL query. Each call reads one repository, so one owner.
fn owner_of<'a>(path: &'a str, fields: &[&'a str]) -> Option<&'a str> {
    match path.strip_prefix("repos/") {
        Some(rest) => rest.split(['/', '?']).next(),
        None => fields.iter().find_map(|field| field.strip_prefix("owner=")),
    }
}

/// The `owner/name` a call reads: from a `repos/<owner>/<name>` path, or the `owner=` and `name=`
/// fields of a GraphQL query.
fn repo_of(path: &str, fields: &[&str]) -> Option<String> {
    let (owner, name) = match path.strip_prefix("repos/") {
        Some(rest) => {
            let mut parts = rest.split('?').next()?.split('/');
            (parts.next()?, parts.next()?)
        }
        None => (
            fields
                .iter()
                .find_map(|field| field.strip_prefix("owner="))?,
            fields
                .iter()
                .find_map(|field| field.strip_prefix("name="))?,
        ),
    };
    Some(format!("{owner}/{name}").to_ascii_lowercase())
}

/// The token of the owner a call reads, when `[intake] github_tokens` names a variable for it,
/// else `fallback`'s, such as the owner whose search found the pull request, else that of the
/// review request trigger whose `repos` lists the repository. It is the variable's value, or the
/// file it names as `@<path>`, read at each call, so a rotated token takes effect without a
/// restart. An error names the variable or the path, never a value.
fn token(path: &str, fields: &[&str], fallback: Option<&str>) -> Result<Option<String>, String> {
    let tokens = TOKENS.get();
    let review_owner = repo_of(path, fields)
        .and_then(|repo| REVIEW_OWNERS.get()?.get(&repo))
        .map(String::as_str);
    let Some((owner, variable)) = [owner_of(path, fields), fallback, review_owner]
        .into_iter()
        .flatten()
        .map(str::to_ascii_lowercase)
        .find_map(|owner| {
            let variable = tokens?.get(&owner)?;
            Some((owner, variable))
        })
    else {
        return Ok(None);
    };
    let value = std::env::var(variable).unwrap_or_default();
    let token = match value.strip_prefix('@') {
        Some(file) => std::fs::read_to_string(file).map_err(|error| {
            format!(
                "`{variable}` names `@{file}`, which cannot be read: {}",
                error.kind()
            )
        })?,
        None => value,
    };
    match token.trim() {
        "" => Err(format!(
            "the GitHub token of `{owner}`: `{variable}` is unset or empty"
        )),
        token => Ok(Some(token.to_owned())),
    }
}

/// Leaves `command` no owner's token variable from `[intake] github_tokens`. With an owner's
/// `token`, it is the call's only token; without one, the intake's own `GH_TOKEN` stays.
fn scope(command: &mut Command, token: Option<String>) {
    for variable in TOKENS.get().into_iter().flat_map(BTreeMap::values) {
        if token.is_some() || variable != "GH_TOKEN" {
            command.env_remove(variable);
        }
    }
    if let Some(token) = token {
        for variable in GH_TOKEN_VARIABLES {
            command.env_remove(variable);
        }
        if std::env::var("GH_HOST").is_ok_and(|host| enterprise(&host)) {
            command.env("GH_ENTERPRISE_TOKEN", &token);
        }
        command.env("GH_TOKEN", token);
    }
}

/// Whether `gh` reads only `GH_ENTERPRISE_TOKEN` for `host`: any host but github.com and a
/// `*.ghe.com` tenancy.
fn enterprise(host: &str) -> bool {
    let host = host.trim().to_ascii_lowercase();
    !(host.is_empty()
        || host == "github.com"
        || host.ends_with(".github.com")
        || host == "github.localhost"
        || host.ends_with(".ghe.com"))
}

/// The login `gh` runs as, which a worker's `gh` posts as too. Kept once `gh` answers; a failed
/// ask is asked again by the next caller.
pub(super) fn viewer() -> Option<&'static str> {
    if let Some(login) = VIEWER.get() {
        return Some(login);
    }
    let login = gh::<Login>("user", &[]).ok()?.login;
    Some(VIEWER.get_or_init(|| login))
}

#[derive(Deserialize)]
pub(super) struct Login {
    pub(super) login: String,
}

/// Newest-first pages until one reaches `cursor`: the items after `cursor`, oldest first, and the
/// highest position seen. Without a cursor, only the first page: older history is not published.
pub(super) fn pages<T: DeserializeOwned>(
    path: &str,
    cursor: Option<u64>,
    order: impl Fn(&T) -> u64,
) -> Result<(Vec<T>, Option<u64>), String> {
    let mut items: Vec<T> = Vec::new();
    for page in 1.. {
        let batch: Vec<T> = gh(&format!("{path}per_page={PAGE}&page={page}"), &[])?;
        let last = batch.len() < PAGE
            || cursor.is_none_or(|cursor| batch.iter().any(|item| order(item) <= cursor));
        items.extend(batch);
        if last {
            break;
        }
    }
    let top = items.iter().map(&order).max();
    items.retain(|item| cursor.is_none_or(|cursor| order(item) > cursor));
    items.sort_by_key(&order);
    Ok((items, top))
}

/// The waits before each retry of a call GitHub failed with a 5xx or its GraphQL timeout: a busy
/// repository's query can time out once and answer the next time.
pub(super) const BACKOFF: [Duration; 2] = [Duration::from_secs(1), Duration::from_secs(3)];

pub(super) fn gh<T: DeserializeOwned>(path: &str, fields: &[&str]) -> Result<T, String> {
    gh_as(None, path, fields)
}

/// As `gh`, with `fallback`'s token when the repository the call reads has none, or the call reads
/// no repository, as a search does.
pub(super) fn gh_as<T: DeserializeOwned>(
    fallback: Option<&str>,
    path: &str,
    fields: &[&str],
) -> Result<T, String> {
    retried(fallback, path, fields, &BACKOFF).map_err(Failed::text)
}

/// What `gh` answers, tried again after each of `waits` while it fails with a transient error.
pub(super) fn gh_within<T: DeserializeOwned>(
    path: &str,
    fields: &[&str],
    waits: &[Duration],
) -> Result<T, Failed> {
    retried(None, path, fields, waits)
}

fn retried<T: DeserializeOwned>(
    fallback: Option<&str>,
    path: &str,
    fields: &[&str],
    waits: &[Duration],
) -> Result<T, Failed> {
    let mut waits = waits.iter();
    loop {
        match call(fallback, path, fields) {
            Err(Failed::Transient(error)) => match waits.next() {
                Some(wait) => std::thread::sleep(*wait),
                None => return Err(Failed::Transient(error)),
            },
            answer => return answer,
        }
    }
}

pub(super) enum Failed {
    /// A 5xx, GitHub's GraphQL timeout or a truncated answer: worth another try.
    Transient(String),
    /// Any other failure, a call past `command_timeout` among them: retrying it could hold the
    /// poll for minutes.
    Other(String),
}

impl Failed {
    pub(super) fn text(self) -> String {
        match self {
            Failed::Transient(error) | Failed::Other(error) => error,
        }
    }
}

fn call<T: DeserializeOwned>(
    fallback: Option<&str>,
    path: &str,
    fields: &[&str],
) -> Result<T, Failed> {
    let mut command = Command::new("gh");
    command.args(["api", path]).args(fields);
    let token = token(path, fields, fallback)
        .map_err(|error| Failed::Other(format!("gh api {path}: {error}")))?;
    scope(&mut command, token);
    let output = output_within(&mut command)
        .map_err(|error| Failed::Other(format!("gh api {path}: {error}")))?
        .ok_or_else(|| {
            let timeout = command_timeout().as_secs();
            Failed::Other(format!("gh api {path} timed out after {timeout}s"))
        })?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let error = format!("gh api {path} failed: {}", stderr.trim());
        return Err(if transient(&stderr) {
            Failed::Transient(error)
        } else {
            Failed::Other(error)
        });
    }
    serde_json::from_slice(&output.stdout).map_err(|error| {
        let text = format!("gh api {path}: {error}");
        match error.is_eof() {
            true => Failed::Transient(text),
            false => Failed::Other(text),
        }
    })
}

/// Whether `gh`'s `stderr` says GitHub failed on its side: an HTTP 5xx, the GraphQL error it
/// returns when a query runs out of time, or an answer cut short.
fn transient(stderr: &str) -> bool {
    let server = stderr.match_indices("HTTP 5").any(|(at, _)| {
        let code = &stderr.as_bytes()[at + 6..];
        code.len() >= 2
            && code[..2].iter().all(u8::is_ascii_digit)
            && code.get(2).is_none_or(|next| !next.is_ascii_digit())
    });
    server
        || [
            "Something went wrong while executing your query",
            "unexpected end of JSON input",
            "unexpected EOF",
        ]
        .iter()
        .any(|text| stderr.contains(text))
}

#[cfg(test)]
mod tests {
    use super::{owner_of, repo_of, transient};
    use proptest::prelude::*;

    #[test]
    fn a_5xx_a_graphql_timeout_and_a_cut_answer_are_transient_and_a_4xx_is_not() {
        assert!(transient("unexpected end of JSON input"));
        assert!(transient(
            "Post \"https://api.github.com/graphql\": unexpected EOF"
        ));
        assert!(transient("gh: HTTP 504"));
        assert!(transient(
            "HTTP 502: Bad Gateway (https://api.github.com/graphql)"
        ));
        assert!(transient(
            "GraphQL: Something went wrong while executing your query. This may be the result of a timeout, or it could be a GitHub bug."
        ));
        assert!(!transient("HTTP 401: Bad credentials"));
        assert!(!transient("HTTP 404: Not Found"));
        assert!(!transient("HTTP 5"));
        assert!(!transient("HTTP 5000"));
    }

    #[test]
    fn a_call_names_its_owner_and_repository_by_path_or_by_graphql_fields() {
        let graphql = [
            "-f",
            "owner=acme",
            "-f",
            "name=app",
            "-f",
            "query=q(owner: $owner)",
        ];
        assert_eq!(
            owner_of("repos/acme/app/issues/events?per_page=100", &[]),
            Some("acme")
        );
        assert_eq!(owner_of("repos/acme?x=1", &[]), Some("acme"));
        assert_eq!(owner_of("graphql", &graphql), Some("acme"));
        assert_eq!(owner_of("graphql", &["-f", "query=q"]), None);
        assert_eq!(owner_of("user", &[]), None);
        assert_eq!(owner_of("search/issues?q=is%3Apr", &[]), None);
        assert_eq!(
            repo_of("repos/Acme/App/issues/events?per_page=100", &[]).as_deref(),
            Some("acme/app")
        );
        assert_eq!(repo_of("graphql", &graphql).as_deref(), Some("acme/app"));
        assert_eq!(repo_of("repos/acme?x=1", &[]), None);
        assert_eq!(repo_of("search/issues?q=is%3Apr", &[]), None);
    }

    proptest! {
        #[test]
        fn any_stderr_is_classified_without_panicking(stderr in ".*") {
            transient(&stderr);
        }
    }
}
