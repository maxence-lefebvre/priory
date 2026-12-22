//! Whether a commenter has write access to a repository, whatever `author_association` the token
//! reading the comment sees (docs/daemon/routing.md).

use serde::Deserialize;
use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

/// The `author_association` values that always mean write access.
pub(super) const TRUSTED: [&str; 3] = ["OWNER", "MEMBER", "COLLABORATOR"];

/// How long an answer holds, so a busy pull request costs one call per login. A 404, or a 403
/// that is no rate limit, holds as long: the next call would answer the same.
const KEPT: Duration = Duration::from_secs(60 * 60);

/// How long any other failure holds, as a rate limit or a GitHub outage: long enough that a poll
/// does not ask again, short enough that a teammate soon counts again.
const RETRY: Duration = Duration::from_secs(5 * 60);

/// An answer: when it was read, how long it holds, and whether the login has write access.
type Answer = (Instant, Duration, bool);

/// Each answer by lowercase repository and login.
static KNOWN: Mutex<BTreeMap<(String, String), Answer>> = Mutex::new(BTreeMap::new());

#[derive(Deserialize)]
struct Permission {
    /// `admin`, `write`, `read` or `none`: GitHub maps `maintain` to `write`, `triage` to `read`,
    /// and a custom role to the role it is based on.
    permission: String,
}

/// Whether `login`, whose comment on `repo` came with `association`, has write access to `repo`.
/// An association other than the trusted three asks GitHub for the login's permission. A failed
/// call says no and logs one line.
pub(super) fn write_access(repo: &str, login: &str, association: &str) -> bool {
    if TRUSTED.contains(&association) {
        return true;
    }
    if !is_login(login) {
        return false;
    }
    // A webhook and a poll may spell the repository in different cases; GitHub ignores case.
    let key = (repo.to_ascii_lowercase(), login.to_ascii_lowercase());
    let known = |known: &BTreeMap<_, Answer>| {
        let (read, kept, answer) = known.get(&key)?;
        (read.elapsed() < *kept).then_some(*answer)
    };
    if let Some(answer) = known(&KNOWN.lock().unwrap_or_else(PoisonError::into_inner)) {
        return answer;
    }
    let path = format!("repos/{repo}/collaborators/{login}/permission");
    let (kept, answer) = match lookup(&path) {
        Ok(found) => (KEPT, matches!(found.permission.as_str(), "admin" | "write")),
        Err(error) => {
            eprintln!("permission of {login} on {repo}: {error}");
            (held(&error), false)
        }
    };
    KNOWN
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(key, (Instant::now(), kept, answer));
    answer
}

/// How long a lookup that failed with `error` holds its no: an hour for a 404, or a 403 that is no
/// rate limit, since GitHub answers the same next time; a few minutes for anything else.
fn held(error: &str) -> Duration {
    let limited = error.to_ascii_lowercase().contains("rate limit");
    let refused = error.contains("HTTP 404") || error.contains("HTTP 403") && !limited;
    if refused { KEPT } else { RETRY }
}

/// Whether `login` is a GitHub user login, which a URL path takes as it is.
fn is_login(login: &str) -> bool {
    !login.is_empty()
        && login
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
}

/// One call with no retry: a GitHub outage must not hold each poll for seconds per login.
#[cfg(not(test))]
fn lookup(path: &str) -> Result<Permission, String> {
    super::gh::gh_within(path, &[], &[]).map_err(super::gh::Failed::text)
}

#[cfg(test)]
thread_local! {
    /// How many lookups this test thread made.
    static LOOKUPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How many lookups this test thread made.
#[cfg(test)]
pub(super) fn lookups() -> usize {
    LOOKUPS.get()
}

/// Unit tests reach no network: every lookup fails as a 404 would.
#[cfg(test)]
fn lookup(path: &str) -> Result<Permission, String> {
    LOOKUPS.set(LOOKUPS.get() + 1);
    Err(format!("gh api {path} failed: Not Found (HTTP 404)"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_trusted_association_needs_no_lookup_and_a_failed_lookup_says_no() {
        assert!(write_access("owner/repo", "ana", "MEMBER"));
        assert!(!write_access("owner/repo", "eve", "CONTRIBUTOR"));
        assert!(!write_access("owner/repo", "acme-bot[bot]", "NONE"));
        assert!(!write_access("owner/repo", "../x", "NONE"));
    }

    #[test]
    fn a_repository_and_a_login_in_another_case_share_one_answer() {
        let before = lookups();
        assert!(!write_access("Owner/Repo", "Kit", "NONE"));
        assert!(!write_access("owner/repo", "kit", "CONTRIBUTOR"));
        assert_eq!(lookups() - before, 1);
    }

    #[test]
    fn a_404_or_a_refusal_holds_an_hour_and_a_rate_limit_or_an_outage_a_few_minutes() {
        assert_eq!(held("gh api x failed: gh: Not Found (HTTP 404)"), KEPT);
        assert_eq!(
            held("gh api x failed: HTTP 403: Resource not accessible by integration"),
            KEPT
        );
        let limit = "gh api x failed: API rate limit exceeded for installation (HTTP 403)";
        assert_eq!(held(limit), RETRY);
        let secondary = "HTTP 403: You have exceeded a secondary rate limit";
        assert_eq!(held(secondary), RETRY);
        assert_eq!(held("gh api x failed: HTTP 429: Too Many Requests"), RETRY);
        assert_eq!(held("gh api x failed: HTTP 502: Bad Gateway"), RETRY);
        assert_eq!(held("gh api x timed out after 30s"), RETRY);
    }
}
