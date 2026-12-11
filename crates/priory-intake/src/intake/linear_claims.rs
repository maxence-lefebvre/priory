//! Who else works on an issue a keep-busy task holds: a person who started it, and the pull
//! requests linked to it. See `docs/daemon/runs.md#keep-busy`.

use super::linear::{KEY, graphql};
use serde_json::{Value, json};

/// The history entries read: an issue with more, created in its state before them, has no known
/// mover.
const ENTRIES: usize = 50;

const QUERY: &str = "query Claims($id: String!) { viewer { id } issue(id: $id) { \
    createdAt creator { id } state { name type } attachments(first: 50) { nodes { url } } \
    history(first: 50, orderBy: createdAt) { nodes { createdAt actor { id } toState { type } } } } }";

/// What a Linear issue says about who else works on it.
#[derive(Debug, Default, PartialEq)]
pub struct Claims {
    /// The move that put the issue in its started state, when a user other than the API key's own
    /// moved it there, or created it there.
    pub started: Option<Started>,
    /// The GitHub pull requests linked to it, as `github:owner/name#number`.
    pub pull_requests: Vec<String>,
}

/// A move of an issue to a started state.
#[derive(Debug, PartialEq)]
pub struct Started {
    /// The state's name.
    pub state: String,
    /// When it moved, as Linear's RFC 3339 time; none when Linear sent none.
    pub at: Option<String>,
}

/// What Linear issue `issue`, such as ENG-7, says about who else works on it; none without a key.
pub fn claims(issue: &str) -> Option<Result<Claims, String>> {
    let key = std::env::var(KEY).ok().filter(|key| !key.is_empty())?;
    Some(graphql(&key, QUERY, &json!({ "id": issue })).map(|data| read(&data)))
}

fn read(data: &Value) -> Claims {
    let issue = &data["issue"];
    let pull_requests = nodes(&issue["attachments"])
        .filter_map(|node| pull_request(node["url"].as_str()?))
        .collect();
    Claims {
        started: started_by_a_person(data),
        pull_requests,
    }
}

/// The move that put the issue in its started state, when a user other than the viewer made it:
/// the newest entry that moved it, or its creation when no entry of a complete history did. A move
/// with no user actor, such as an integration's, is no user's.
fn started_by_a_person(data: &Value) -> Option<Started> {
    let issue = &data["issue"];
    if issue["state"]["type"] != "started" {
        return None;
    }
    let entries: Vec<&Value> = nodes(&issue["history"]).collect();
    let moved = entries
        .iter()
        .filter(|entry| entry["toState"].is_object())
        .max_by_key(|entry| entry["createdAt"].as_str().unwrap_or_default());
    let (mover, at) = match moved {
        Some(entry) if entry["toState"]["type"] == "started" => {
            (&entry["actor"]["id"], &entry["createdAt"])
        }
        Some(_) => return None,
        None if entries.len() < ENTRIES => (&issue["creator"]["id"], &issue["createdAt"]),
        None => return None,
    };
    let viewer = &data["viewer"]["id"];
    (mover.is_string() && viewer.is_string() && mover != viewer).then(|| Started {
        state: issue["state"]["name"]
            .as_str()
            .unwrap_or("a started state")
            .to_owned(),
        at: at.as_str().map(str::to_owned),
    })
}

/// `github:owner/name#number` for a GitHub pull request URL.
fn pull_request(url: &str) -> Option<String> {
    let path = url
        .strip_prefix("https://github.com/")?
        .split(['?', '#'])
        .next()?;
    let mut parts = path.split('/');
    let (owner, name, kind, number) = (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
    let number: u64 = number.parse().ok()?;
    (kind == "pull" && !owner.is_empty() && !name.is_empty())
        .then(|| format!("github:{owner}/{name}#{number}"))
}

fn nodes(connection: &Value) -> impl Iterator<Item = &Value> {
    connection["nodes"].as_array().into_iter().flatten()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::intake::fuzz::json_value;
    use proptest::prelude::*;

    fn answer(state: &str, history: Value, attachments: Value) -> Value {
        json!({
            "viewer": { "id": "u-factory" },
            "issue": {
                "creator": { "id": "u-person" },
                "state": { "name": "In Progress", "type": state },
                "history": { "nodes": history },
                "attachments": { "nodes": attachments },
            }
        })
    }

    fn moved(actor: Value, at: &str, to: &str) -> Value {
        json!({ "createdAt": at, "actor": actor, "toState": { "type": to } })
    }

    #[test]
    fn a_person_who_moved_the_issue_to_a_started_state_claims_it() {
        let person = json!({ "id": "u-person" });
        let factory = json!({ "id": "u-factory" });
        for (state, history, started) in [
            (
                "started",
                json!([moved(person.clone(), "2026-01-02", "started")]),
                true,
            ),
            (
                "started",
                json!([moved(factory.clone(), "2026-01-02", "started")]),
                false,
            ),
            (
                "started",
                json!([moved(Value::Null, "2026-01-02", "started")]),
                false,
            ),
            (
                "unstarted",
                json!([moved(person.clone(), "2026-01-02", "started")]),
                false,
            ),
            ("started", json!([]), true),
            (
                "started",
                json!([
                    moved(person.clone(), "2026-01-01", "started"),
                    moved(factory.clone(), "2026-01-02", "started")
                ]),
                false,
            ),
            (
                "started",
                json!([
                    moved(factory, "2026-01-01", "started"),
                    json!({ "createdAt": "2026-01-03", "actor": person, "toState": null })
                ]),
                false,
            ),
        ] {
            let claims = read(&answer(state, history.clone(), json!([])));
            assert_eq!(claims.started.is_some(), started, "{state} {history}");
        }
    }

    #[test]
    fn only_github_pull_request_attachments_count() {
        let claims = read(&answer(
            "unstarted",
            json!([]),
            json!([
                { "url": "https://github.com/acme/app/pull/12" },
                { "url": "https://github.com/acme/app/pull/13#issuecomment-1" },
                { "url": "https://github.com/acme/app/issues/14" },
                { "url": "https://example.com/acme/app/pull/15" },
                { "url": null },
            ]),
        ));
        assert_eq!(
            claims,
            Claims {
                started: None,
                pull_requests: vec!["github:acme/app#12".into(), "github:acme/app#13".into()],
            }
        );
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(256))]

        #[test]
        fn any_answer_is_read_without_panicking(data in json_value(), url in "\\PC{0,60}") {
            read(&data);
            pull_request(&url);
        }
    }
}
