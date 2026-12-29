//! Why GitHub refused to read an environment, and the repository's environments, so the daemon can
//! name the fix and a wrong name's real ones.

use serde::Deserialize;
use serde_json::{Value, json};

/// The permission each call that reads deployments needs.
pub(super) const DEPLOYMENTS: &str = "Deployments: read";
/// The permission a compare of two commits needs.
pub(super) const CONTENTS: &str = "Contents: read";
/// The permission a read of the repository's environments needs.
pub(super) const ENVIRONMENTS: &str = "Actions: read";

/// Why GitHub refused a read of an environment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Cause {
    /// GitHub answered 403: the token lacks this permission.
    Permission(&'static str),
    /// GitHub answered 404: the repository is missing, or the token cannot see it.
    Repository,
    /// GitHub answered 401: the token expired or was revoked.
    Token,
    /// The list was empty and the environment answered 404.
    Environment,
}

impl Cause {
    pub(super) fn name(self) -> &'static str {
        match self {
            Cause::Permission(_) => "permission",
            Cause::Repository => "repository",
            Cause::Token => "token",
            Cause::Environment => "environment",
        }
    }

    /// The cause of a failed call that needs `permission`, or `None` for a short fault that the
    /// next poll tries again: a rate limit, a 429, a 5xx, a timeout.
    pub(super) fn of(error: &str, permission: &'static str) -> Option<Cause> {
        if error.to_ascii_lowercase().contains("rate limit") {
            return None;
        }
        [
            ("(HTTP 401)", Cause::Token),
            ("(HTTP 403)", Cause::Permission(permission)),
            ("(HTTP 404)", Cause::Repository),
        ]
        .into_iter()
        .find(|(code, _)| error.contains(code))
        .map(|(_, cause)| cause)
    }

    /// The event fields that say it: `cause`, and `permission` for a missing one.
    pub(super) fn fields(self, data: &mut Value) {
        data["cause"] = json!(self.name());
        if let Cause::Permission(permission) = self {
            data["permission"] = json!(permission);
        }
    }
}

/// A repository's environments, as one page of GitHub's list gives them.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
pub(crate) struct Environments {
    #[serde(rename = "total_count")]
    pub(super) total: u64,
    #[serde(deserialize_with = "names")]
    pub(super) environments: Vec<String>,
}

fn names<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Vec<String>, D::Error> {
    #[derive(Deserialize)]
    struct Named {
        name: String,
    }
    Ok(Vec::<Named>::deserialize(deserializer)?
        .into_iter()
        .map(|named| named.name)
        .collect())
}

impl Environments {
    /// The event fields that say them: `environments` and `environment_count`.
    pub(super) fn fields(&self, data: &mut Value) {
        data["environments"] = json!(self.environments);
        data["environment_count"] = json!(self.total);
    }

    /// What a `read` or `unreadable` event of the output said, if it said them.
    pub(super) fn said(data: &Value) -> Option<Environments> {
        let names = data["environments"].as_array()?;
        Some(Environments {
            total: data["environment_count"].as_u64()?,
            environments: names
                .iter()
                .filter_map(|name| name.as_str().map(str::to_owned))
                .collect(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn a_refusal_names_its_cause_and_a_short_fault_names_none() {
        let of = |error: &str| Cause::of(error, DEPLOYMENTS);
        assert_eq!(
            of("gh: Resource not accessible by integration (HTTP 403)"),
            Some(Cause::Permission(DEPLOYMENTS))
        );
        assert_eq!(of("gh: Not Found (HTTP 404)"), Some(Cause::Repository));
        assert_eq!(of("gh: Bad credentials (HTTP 401)"), Some(Cause::Token));
        assert_eq!(of("gh: API rate limit exceeded (HTTP 403)"), None);
        assert_eq!(of("gh: Too Many Requests (HTTP 429)"), None);
        assert_eq!(of("gh: Bad Gateway (HTTP 502)"), None);
        assert_eq!(of("gh api x timed out after 300s"), None);
    }

    proptest! {
        #[test]
        fn any_environments_page_parses_or_refuses_without_panicking(page in crate::intake::fuzz::json_value()) {
            let _ = serde_json::from_value::<Environments>(page.clone());
            let _ = Environments::said(&page);
        }
    }
}
