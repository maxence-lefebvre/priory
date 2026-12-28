use priory_factory::factory::{Factory, GH_TOKEN_VARIABLES};
use priory_factory::review_tokens::token_owner;
use priory_runtime::runtime::{command_timeout, fed_within, loop_timeout};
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

/// The lowercase owner whose token reads a repository whose owner has none on github.com: GitHub
/// lets any installation token read a public one.
static LENDER: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();

/// Whether the intake's own `gh` has a token, asked once, at the first call that would borrow.
static OWN: std::sync::OnceLock<bool> = std::sync::OnceLock::new();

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
    let tokens = TOKENS.get().cloned().unwrap_or_default();
    let host = std::env::var("GH_HOST").ok();
    let _ = LENDER.set(lender(&tokens, host.as_deref()));
    if let Some(login) = factory.github_login() {
        let _ = VIEWER.set(login.to_owned());
    }
}

/// The first owner of `tokens` by name, unless `host` is not github.com.
fn lender(tokens: &BTreeMap<String, String>, host: Option<&str>) -> Option<String> {
    let host = host.unwrap_or_default().trim().to_ascii_lowercase();
    if !(host.is_empty() || host == "github.com") {
        return None;
    }
    tokens.keys().next().cloned()
}

/// Whether the intake's own `gh` has a token: one in its environment, or a stored login.
fn own_credential() -> bool {
    let set = |variable| std::env::var(variable).is_ok_and(|value| !value.trim().is_empty());
    if set("GH_TOKEN") || set("GITHUB_TOKEN") {
        return true;
    }
    Command::new("gh")
        .args(["auth", "token"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

/// Whether a `gh api` call only reads: a GraphQL query with no mutation, or a request whose method
/// is GET, given or implied by sending no field.
fn read_only(path: &str, fields: &[&str]) -> bool {
    let (mut method, mut sent) = (None, false);
    let mut args = fields.iter();
    while let Some(arg) = args.next() {
        match *arg {
            "-X" | "--method" => method = args.next().copied(),
            "-f" | "-F" | "--raw-field" | "--field" | "--input" => {
                if args.next().is_some_and(|value| value.contains("mutation")) {
                    return false;
                }
                sent = true;
            }
            _ => {}
        }
    }
    match method {
        Some(method) => method.eq_ignore_ascii_case("GET"),
        None => path == "graphql" || !sent,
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
/// review request trigger whose `repos` lists the repository, else, for a read of a repository, the
/// lender's. It is the variable's value, or the
/// file it names as `@<path>`, read at each call, so a rotated token takes effect without a
/// restart. An error names the variable or the path, never a value.
fn token(path: &str, fields: &[&str], fallback: Option<&str>) -> Result<Option<String>, String> {
    let tokens = TOKENS.get();
    let review_owner = repo_of(path, fields)
        .and_then(|repo| REVIEW_OWNERS.get()?.get(&repo))
        .map(String::as_str);
    let listed = |owner: &str| {
        let owner = owner.to_ascii_lowercase();
        let variable = tokens?.get(&owner)?;
        Some((owner, variable))
    };
    let lent = || {
        let lender = LENDER.get()?.as_deref()?;
        let borrows = repo_of(path, fields).is_some() && read_only(path, fields);
        (borrows && !*OWN.get_or_init(own_credential)).then_some(lender)
    };
    let found = [owner_of(path, fields), fallback, review_owner]
        .into_iter()
        .flatten()
        .find_map(listed)
        .or_else(|| lent().and_then(listed));
    let Some((owner, variable)) = found else {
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

/// What `gh` answers to one call, with no retry, killed past `timeout`: a page waits on it.
pub(super) fn gh_once<T: DeserializeOwned>(path: &str, timeout: Duration) -> Result<T, Failed> {
    call(None, path, &[], timeout)
}

/// As [`gh_once`], with `fields`, such as a GraphQL query and its variables.
pub(super) fn gh_once_with<T: DeserializeOwned>(
    path: &str,
    fields: &[&str],
    timeout: Duration,
) -> Result<T, Failed> {
    call(None, path, fields, timeout)
}

fn retried<T: DeserializeOwned>(
    fallback: Option<&str>,
    path: &str,
    fields: &[&str],
    waits: &[Duration],
) -> Result<T, Failed> {
    let mut waits = waits.iter();
    loop {
        match call(fallback, path, fields, command_timeout()) {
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
    timeout: Duration,
) -> Result<T, Failed> {
    let output = run(fallback, path, fields, timeout)?;
    if !output.status.success() {
        return Err(failed(path, &output.stderr));
    }
    body(path, &output.stdout)
}

/// `gh api path fields...`, with the token of the repository it reads.
fn run(
    fallback: Option<&str>,
    path: &str,
    fields: &[&str],
    timeout: Duration,
) -> Result<std::process::Output, Failed> {
    let mut command = Command::new("gh");
    command.args(["api", path]).args(fields);
    let token = token(path, fields, fallback)
        .map_err(|error| Failed::Other(format!("gh api {path}: {error}")))?;
    scope(&mut command, token);
    fed_within(&mut command, None, timeout)
        .map_err(|error| Failed::Other(format!("gh api {path}: {error}")))?
        .ok_or_else(|| {
            let timeout = timeout.as_secs();
            Failed::Other(format!("gh api {path} timed out after {timeout}s"))
        })
}

fn failed(path: &str, stderr: &[u8]) -> Failed {
    let stderr = String::from_utf8_lossy(stderr);
    let error = format!("gh api {path} failed: {}", stderr.trim());
    if transient(&stderr) {
        Failed::Transient(error)
    } else {
        Failed::Other(error)
    }
}

fn body<T: DeserializeOwned>(path: &str, stdout: &[u8]) -> Result<T, Failed> {
    serde_json::from_slice(stdout).map_err(|error| {
        let text = format!("gh api {path}: {error}");
        match error.is_eof() {
            true => Failed::Transient(text),
            false => Failed::Other(text),
        }
    })
}

/// What a conditional request answered: a new body with its `ETag`, or GitHub's 304, which costs
/// nothing of the rate limit.
pub(super) enum Conditional<T> {
    Fresh { etag: Option<String>, body: T },
    NotModified,
}

/// As `gh`, sending `etag` as `If-None-Match` and reading the answer's `ETag`, tried again as `gh`
/// is.
pub(super) fn conditional<T: DeserializeOwned>(
    path: &str,
    fields: &[&str],
    etag: Option<&str>,
) -> Result<Conditional<T>, String> {
    let header = etag.map(|etag| format!("If-None-Match: {etag}"));
    let mut all: Vec<&str> = fields.to_vec();
    all.push("-i");
    if let Some(header) = &header {
        all.extend(["-H", header]);
    }
    let mut waits = BACKOFF.iter();
    loop {
        let answer = run(None, path, &all, command_timeout()).and_then(|output| {
            if output.status.success() {
                let (etag, rest) = headed(&output.stdout);
                return body(path, rest).map(|body| Conditional::Fresh { etag, body });
            }
            // gh exits 1 on a 304, which says the page is unchanged.
            if String::from_utf8_lossy(&output.stderr).contains("HTTP 304") {
                return Ok(Conditional::NotModified);
            }
            Err(failed(path, &output.stderr))
        });
        match answer {
            Err(Failed::Transient(error)) => match waits.next() {
                Some(wait) => std::thread::sleep(*wait),
                None => return Err(error),
            },
            answer => return answer.map_err(Failed::text),
        }
    }
}

/// The `ETag` of `gh api -i`'s output, and its body. Output with no status line is all body.
fn headed(stdout: &[u8]) -> (Option<String>, &[u8]) {
    if !stdout.starts_with(b"HTTP/") {
        return (None, stdout);
    }
    let (head, rest) = match stdout.windows(4).position(|window| window == b"\r\n\r\n") {
        Some(at) => (&stdout[..at], &stdout[at + 4..]),
        None => match stdout.windows(2).position(|window| window == b"\n\n") {
            Some(at) => (&stdout[..at], &stdout[at + 2..]),
            None => (stdout, &[][..]),
        },
    };
    let etag = String::from_utf8_lossy(head).lines().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        name.trim()
            .eq_ignore_ascii_case("etag")
            .then(|| value.trim().to_owned())
    });
    (etag, rest)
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
    use super::{headed, lender, owner_of, read_only, repo_of, transient};
    use proptest::prelude::*;
    use std::collections::BTreeMap;

    #[test]
    fn the_first_owner_by_name_lends_its_token_on_github_com_only() {
        let tokens: BTreeMap<String, String> =
            [("zeta", "GH_TOKEN_ZETA"), ("acme", "GH_TOKEN_ACME")]
                .into_iter()
                .map(|(owner, variable)| (owner.to_owned(), variable.to_owned()))
                .collect();
        assert_eq!(lender(&tokens, None).as_deref(), Some("acme"));
        assert_eq!(
            lender(&tokens, Some(" GitHub.com ")).as_deref(),
            Some("acme")
        );
        assert_eq!(lender(&tokens, Some("github.example.com")), None);
        assert_eq!(lender(&tokens, Some("acme.ghe.com")), None);
        assert_eq!(lender(&BTreeMap::new(), None), None);
    }

    #[test]
    fn only_a_get_or_a_graphql_query_reads() {
        assert!(read_only(
            "repos/acme/app/issues/events?per_page=100&page=1",
            &[]
        ));
        assert!(read_only(
            "repos/acme/app/issues/1",
            &["-i", "-H", "If-None-Match: x"]
        ));
        assert!(read_only(
            "repos/acme/app/deployments",
            &["-X", "GET", "-f", "environment=prod"]
        ));
        assert!(read_only(
            "graphql",
            &["-f", "owner=acme", "-f", "query=query { viewer { login } }"]
        ));
        assert!(!read_only(
            "repos/acme/app/issues/1/comments",
            &["-f", "body=hi"]
        ));
        assert!(!read_only("repos/acme/app/issues/1", &["-X", "PATCH"]));
        assert!(!read_only(
            "repos/acme/app/issues/1/labels",
            &["--method", "DELETE"]
        ));
        assert!(!read_only(
            "graphql",
            &["-f", "query=mutation { addComment }"]
        ));
    }

    #[test]
    fn a_headed_answer_gives_its_etag_and_body_and_a_bare_one_is_all_body() {
        let (etag, body) = headed(b"HTTP/2.0 200 OK\r\nEtag: W/\"abc\"\r\nX-Other: 1\r\n\r\n[1]");
        assert_eq!(etag.as_deref(), Some("W/\"abc\""));
        assert_eq!(body, b"[1]");
        let (etag, body) = headed(b"HTTP/2.0 200 OK\nETag: \"x\"\n\n[]");
        assert_eq!(etag.as_deref(), Some("\"x\""));
        assert_eq!(body, b"[]");
        assert_eq!(headed(b"[2]"), (None, &b"[2]"[..]));
    }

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
        fn any_headed_output_is_split_without_panicking(stdout in proptest::collection::vec(any::<u8>(), 0..200)) {
            let mut headed_out = b"HTTP/".to_vec();
            headed_out.extend(&stdout);
            let _ = headed(&headed_out);
            let _ = headed(&stdout);
        }

        #[test]
        fn any_stderr_is_classified_without_panicking(stderr in ".*") {
            transient(&stderr);
        }
    }
}

/// The login `gh` runs as, which the runners post as, or `None` while `gh` cannot say. Kept for
/// the process's life, as the intake keeps it.
pub fn login() -> Option<&'static str> {
    viewer()
}

/// The login `gh` runs as now, asked again on each call, since a person can switch it.
pub fn login_now() -> Option<String> {
    let deadline = std::time::Instant::now() + loop_timeout();
    gh_until::<Login>("user", deadline)
        .ok()
        .map(|user| user.login)
}

#[derive(Deserialize)]
struct Review {
    id: u64,
    #[serde(default)]
    body: String,
    html_url: String,
    user: Option<Login>,
}

/// The review of pull request `number` of `repo` that `login` wrote with `mark` in its body: its id
/// and URL, read from every page. A page that fails, or a read past `deadline`, makes the answer
/// unknown, never `None`.
pub fn review_with(
    repo: &str,
    number: u64,
    mark: &str,
    login: &str,
    deadline: std::time::Instant,
) -> Result<Option<(u64, String)>, String> {
    for page in 1.. {
        if std::time::Instant::now() >= deadline {
            return Err(format!(
                "reading page {page} of the reviews ran past its time"
            ));
        }
        let path = format!("repos/{repo}/pulls/{number}/reviews?per_page={PAGE}&page={page}");
        let batch: Vec<Review> = gh_until(&path, deadline)?;
        let found = batch.iter().find(|review| {
            review.body.contains(mark)
                && review.user.as_ref().is_some_and(|user| user.login == login)
        });
        if let Some(review) = found {
            return Ok(Some((review.id, review.html_url.clone())));
        }
        if batch.len() < PAGE {
            break;
        }
    }
    Ok(None)
}

/// `gh api path`, given what is left before `deadline`, and at most `loop_timeout`: one hung page
/// never outlasts the read's limit. It is not tried again.
fn gh_until<T: DeserializeOwned>(path: &str, deadline: std::time::Instant) -> Result<T, String> {
    let left = deadline
        .saturating_duration_since(std::time::Instant::now())
        .min(loop_timeout());
    let mut command = Command::new("gh");
    command.args(["api", path]);
    let token = token(path, &[], None).map_err(|error| format!("gh api {path}: {error}"))?;
    scope(&mut command, token);
    let output = fed_within(&mut command, None, left)
        .map_err(|error| format!("gh api {path}: {error}"))?
        .ok_or_else(|| {
            format!(
                "gh api {path} timed out after {}s",
                left.as_secs_f64().ceil()
            )
        })?;
    if !output.status.success() {
        return Err(failed(path, &output.stderr).text());
    }
    body(path, &output.stdout).map_err(Failed::text)
}
