//! A pull request as GitHub holds it now, for the web view's review page: its description, which
//! the intake stores only when a pull request closes, and its state, base, head and author, which
//! a pull request no task holds is read from.

use priory_factory::factory::Factory;
use serde::Deserialize;
use std::time::Duration;

/// How long the page waits for GitHub: a hung GitHub must not hold the server's lane for diffs.
pub const WITHIN: Duration = Duration::from_secs(10);

/// What GitHub says of a pull request: its body, its head and when it last changed, and the rest
/// the review page of a pull request no task holds shows. Every text field is untrusted.
#[derive(Debug, Clone, Deserialize)]
pub struct PullBody {
    #[serde(default)]
    pub body: Option<String>,
    pub head: Head,
    pub updated_at: String,
    #[serde(default)]
    pub title: Option<String>,
    /// `open` or `closed`.
    #[serde(default)]
    pub state: Option<String>,
    #[serde(default)]
    pub merged: bool,
    #[serde(default)]
    pub user: Option<User>,
    #[serde(default)]
    pub base: Option<Base>,
    #[serde(default)]
    pub html_url: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Head {
    pub sha: String,
    /// The branch, absent once GitHub deleted it.
    #[serde(default, rename = "ref")]
    pub branch: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Base {
    #[serde(rename = "ref")]
    pub branch: String,
    /// The base commit GitHub names: for a merged pull request, the base it was compared with.
    #[serde(default)]
    pub sha: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct User {
    pub login: String,
}

/// Why a read of a pull request answered nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unread {
    /// GitHub answered 404: no such pull request, or a repository the login cannot read.
    Missing,
    /// GitHub answered 401 or 403: the login may not read it.
    Refused,
    /// No answer: GitHub or the network is away, or `gh` failed another way.
    Away,
}

/// Sets the GitHub tokens of `factory`, which a read below takes as the intake's own reads do.
pub fn configure(factory: &Factory) {
    super::gh::configure(factory);
}

/// Pull request `number` of `repo`, an `owner/name`, read once within [`WITHIN`], with no retry: a
/// page waits on it.
pub fn read(repo: &str, number: u64) -> Result<PullBody, String> {
    super::gh::gh_once(&format!("repos/{repo}/pulls/{number}"), WITHIN)
        .map_err(super::gh::Failed::text)
}

/// What decides which ends a review of a pull request may take on GitHub, beside its state and
/// author: whether an approval may merge it at once, and whether GitHub takes a review at all.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Gates {
    /// Auto-merge is on: an approval may be the last thing GitHub waits for.
    pub auto_merge: bool,
    pub merge_queue: bool,
    /// Its conversation is locked: only collaborators may review it.
    pub locked: bool,
    pub archived: bool,
    /// The reading login's permission on the repository, such as `WRITE`, when GitHub says.
    pub permission: Option<String>,
}

/// The gates of pull request `number` of `repo`, read in one GraphQL query of 1 point within
/// [`WITHIN`], with no retry: a page waits on it.
pub fn gates(repo: &str, number: u64) -> Result<Gates, String> {
    #[derive(Deserialize)]
    struct Answer {
        data: Option<Data>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Data {
        repository: Option<Repository>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Repository {
        #[serde(default)]
        is_archived: bool,
        viewer_permission: Option<String>,
        pull_request: Option<Pull>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Pull {
        auto_merge_request: Option<serde_json::Value>,
        #[serde(default)]
        is_in_merge_queue: bool,
        #[serde(default)]
        locked: bool,
    }
    const QUERY: &str = "query=query($owner: String!, $name: String!, $number: Int!) { repository(owner: $owner, name: $name) { isArchived viewerPermission pullRequest(number: $number) { autoMergeRequest { enabledAt } isInMergeQueue locked } } }";
    let Some((owner, name)) = repo.split_once('/') else {
        return Err(format!("{repo} is not an owner/name"));
    };
    let (owner, name, numbered) = (
        format!("owner={owner}"),
        format!("name={name}"),
        format!("number={number}"),
    );
    let fields = ["-f", QUERY, "-f", &owner, "-f", &name, "-F", &numbered];
    let answer: Answer =
        super::gh::gh_once_with("graphql", &fields, WITHIN).map_err(super::gh::Failed::text)?;
    let repository = answer.data.and_then(|data| data.repository);
    let Some(repository) = repository else {
        return Err(format!("GitHub's GraphQL names no repository {repo}"));
    };
    let Some(pull) = repository.pull_request else {
        return Err(format!(
            "GitHub's GraphQL names no pull request {repo}#{number}"
        ));
    };
    Ok(Gates {
        auto_merge: pull
            .auto_merge_request
            .is_some_and(|request| !request.is_null()),
        merge_queue: pull.is_in_merge_queue,
        locked: pull.locked,
        archived: repository.is_archived,
        permission: repository.viewer_permission,
    })
}

/// What `gh`'s failure `error` says of the read. A rate limit, primary or secondary, answers 403 or
/// 429 and passes: the login keeps its access.
pub fn unread(error: &str) -> Unread {
    if error.to_ascii_lowercase().contains("rate limit") || error.contains("HTTP 429") {
        Unread::Away
    } else if error.contains("HTTP 404") || error.contains("Not Found") {
        Unread::Missing
    } else if error.contains("HTTP 403") || error.contains("HTTP 401") {
        Unread::Refused
    } else {
        Unread::Away
    }
}

/// Whether the login reads repository `repo`, asked once within [`WITHIN`] after a pull request's
/// read answered 404: `false` when GitHub answers 404 for it too.
pub fn repo_readable(repo: &str) -> Result<bool, String> {
    #[derive(Deserialize)]
    struct Named {}
    match super::gh::gh_once::<Named>(&format!("repos/{repo}"), WITHIN) {
        Ok(_) => Ok(true),
        Err(failed) => {
            let text = failed.text();
            match unread(&text) {
                Unread::Missing => Ok(false),
                _ => Err(text),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failure_names_a_missing_a_refused_or_an_away_read() {
        let missing = "gh api repos/a/b/pulls/9 failed: gh: Not Found (HTTP 404)";
        assert_eq!(unread(missing), Unread::Missing);
        let refused = "gh api repos/a/b/pulls/9 failed: gh: Resource not accessible (HTTP 403)";
        assert_eq!(unread(refused), Unread::Refused);
        assert_eq!(unread("gh: HTTP 502"), Unread::Away);
        let limited = "gh: API rate limit exceeded for user ID 1. (HTTP 403)";
        assert_eq!(unread(limited), Unread::Away);
        let secondary = "gh: You have exceeded a secondary rate limit. (HTTP 403)";
        assert_eq!(unread(secondary), Unread::Away);
        assert_eq!(unread("gh: Too Many Requests (HTTP 429)"), Unread::Away);
        assert_eq!(unread("gh api repos/a/b/pulls/9: timed out"), Unread::Away);
    }

    #[test]
    fn a_read_without_the_new_fields_still_parses() {
        let read: PullBody = serde_json::from_str(
            r#"{"body": null, "head": {"sha": "abc"}, "updated_at": "2026-11-17T10:05:00Z"}"#,
        )
        .unwrap();
        assert_eq!(
            (read.head.branch, read.merged, read.title),
            (None, false, None)
        );
    }
}
