//! Whether a commenter has write access to a repository, whatever `author_association` the token
//! reading the comment sees (docs/daemon/routing.md).

use serde::Deserialize;
use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

/// The `author_association` values that always mean write access.
pub(super) const TRUSTED: [&str; 3] = ["OWNER", "MEMBER", "COLLABORATOR"];

/// How long an answer holds, so a busy pull request costs one call per login.
const KEPT: Duration = Duration::from_secs(60 * 60);

/// Each answer by repository and login, with when it was read.
static KNOWN: Mutex<BTreeMap<(String, String), (Instant, bool)>> = Mutex::new(BTreeMap::new());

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
    let key = (repo.to_owned(), login.to_owned());
    let known = |known: &BTreeMap<_, (Instant, bool)>| {
        let (read, answer) = known.get(&key)?;
        (read.elapsed() < KEPT).then_some(*answer)
    };
    if let Some(answer) = known(&KNOWN.lock().unwrap_or_else(PoisonError::into_inner)) {
        return answer;
    }
    let path = format!("repos/{repo}/collaborators/{login}/permission");
    let answer = match lookup(&path) {
        Ok(found) => matches!(found.permission.as_str(), "admin" | "write"),
        Err(error) => {
            eprintln!("permission of {login} on {repo}: {error}");
            // A 4xx answers the same on the next poll: keep it, so it logs once an hour.
            if !error.contains("(HTTP 4") {
                return false;
            }
            false
        }
    };
    KNOWN
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(key, (Instant::now(), answer));
    answer
}

/// Whether `login` is a GitHub user login, which a URL path takes as it is.
fn is_login(login: &str) -> bool {
    !login.is_empty()
        && login
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
}

#[cfg(not(test))]
fn lookup(path: &str) -> Result<Permission, String> {
    super::gh::gh(path, &[])
}

/// Unit tests reach no network: every lookup fails as a 404 would.
#[cfg(test)]
fn lookup(path: &str) -> Result<Permission, String> {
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
}
