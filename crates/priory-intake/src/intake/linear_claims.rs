//! Who else works on an issue a task holds: a person who started it, the pull requests linked to
//! it, and whether it is closed. See `docs/daemon/runs.md#keep-busy` and
//! `docs/intake/linear.md#pre-start-check`.

use super::linear::{KEY, graphql_within};
use serde_json::{Value, json};

/// The history entries read: an issue with more, created in its state before them, has no known
/// mover.
const ENTRIES: usize = 50;

/// How long the read may take in all: it runs on the daemon's tick, before a step starts.
const SECONDS: u64 = 5;

const QUERY: &str = "query Claims($id: String!) { viewer { id } issue(id: $id) { \
    createdAt creator { id } state { name type } attachments(first: 50) { nodes { url metadata } } \
    history(first: 50, orderBy: createdAt) { nodes { createdAt actor { id } toState { type } } } } }";

/// What a Linear issue says about who else works on it.
#[derive(Debug, Default, PartialEq)]
pub struct Claims {
    /// The move that put the issue in its started state, when a user other than the API key's own
    /// moved it there, or created it there.
    pub started: Option<Started>,
    /// The GitHub pull requests linked to it that Linear says are open.
    pub pull_requests: Vec<Linked>,
    /// The GitHub pull requests linked to it that Linear says merged.
    pub merged: Vec<Linked>,
    /// Its state, when Linear sent one.
    pub state: Option<State>,
}

/// A Linear workflow state.
#[derive(Debug, PartialEq)]
pub struct State {
    /// Its name, such as Done.
    pub name: String,
    /// Its type, such as `completed` or `canceled`.
    pub kind: String,
}

impl State {
    /// Whether the state closes the issue: Linear's `completed` and `canceled` types.
    pub fn closes(&self) -> bool {
        ["completed", "canceled"].contains(&self.kind.as_str())
    }
}

/// An open GitHub pull request linked to an issue.
#[derive(Debug, PartialEq)]
pub struct Linked {
    /// The pull request, as `github:owner/name#number`.
    pub resource: String,
    /// Its head branch, when Linear keeps it.
    pub branch: Option<String>,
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
    Some(graphql_within(&key, QUERY, &json!({ "id": issue }), SECONDS).map(|data| read(&data)))
}

fn read(data: &Value) -> Claims {
    let issue = &data["issue"];
    let linked = |keep: fn(&Value) -> bool| {
        nodes(&issue["attachments"])
            .filter(|node| keep(&node["metadata"]))
            .filter_map(|node| {
                Some(Linked {
                    resource: pull_request(node["url"].as_str()?)?,
                    branch: node["metadata"]["branch"].as_str().map(str::to_owned),
                })
            })
            .collect()
    };
    let state = &issue["state"];
    Claims {
        started: started_by_a_person(data),
        pull_requests: linked(open),
        merged: linked(merged),
        state: state["name"]
            .as_str()
            .zip(state["type"].as_str())
            .map(|(name, kind)| State {
                name: name.to_owned(),
                kind: kind.to_owned(),
            }),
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

/// Whether the metadata Linear keeps of a linked pull request says it is open. Linear keeps a
/// closed or merged one on the issue, and an earlier task's closed pull request is no one's work
/// now. A link with no status, such as a plain URL, is unknown, and counts as not open.
fn open(metadata: &Value) -> bool {
    metadata["status"]
        .as_str()
        .is_some_and(|status| !["closed", "merged"].contains(&status))
        && !metadata["closedAt"].is_string()
        && !metadata["mergedAt"].is_string()
}

/// Whether the metadata Linear keeps of a linked pull request says it merged.
fn merged(metadata: &Value) -> bool {
    metadata["status"] == "merged" || metadata["mergedAt"].is_string()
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
        let open = json!({ "status": "open", "branch": "priory/7" });
        let claims = read(&answer(
            "unstarted",
            json!([]),
            json!([
                { "url": "https://github.com/acme/app/pull/12", "metadata": open },
                { "url": "https://github.com/acme/app/pull/13#issuecomment-1", "metadata": { "status": "open" } },
                { "url": "https://github.com/acme/app/issues/14", "metadata": open },
                { "url": "https://example.com/acme/app/pull/15", "metadata": open },
                { "url": null, "metadata": open },
            ]),
        ));
        assert_eq!(
            claims,
            Claims {
                started: None,
                merged: Vec::new(),
                state: Some(State {
                    name: "In Progress".into(),
                    kind: "unstarted".into(),
                }),
                pull_requests: vec![
                    Linked {
                        resource: "github:acme/app#12".into(),
                        branch: Some("priory/7".into()),
                    },
                    Linked {
                        resource: "github:acme/app#13".into(),
                        branch: None,
                    },
                ],
            }
        );
    }

    #[test]
    fn closed_merged_and_unknown_pull_requests_are_no_claim() {
        let link = |number: u32, metadata: Value| json!({ "url": format!("https://github.com/acme/app/pull/{number}"), "metadata": metadata });
        let claims = read(&answer(
            "unstarted",
            json!([]),
            json!([
                link(1, json!({ "status": "closed" })),
                link(2, json!({ "status": "merged" })),
                link(3, json!({ "closedAt": "2026-01-02T00:00:00Z" })),
                link(4, json!({ "mergedAt": "2026-01-02T00:00:00Z" })),
                link(5, json!({ "status": "open", "closedAt": null })),
                link(6, json!({ "status": "draft" })),
                link(7, json!(null)),
                link(8, json!({})),
                json!({ "url": "https://github.com/acme/app/pull/9" }),
            ]),
        ));
        let open: Vec<&str> = claims
            .pull_requests
            .iter()
            .map(|pull| pull.resource.as_str())
            .collect();
        assert_eq!(open, ["github:acme/app#5", "github:acme/app#6"]);
        let merged: Vec<&str> = claims
            .merged
            .iter()
            .map(|pull| pull.resource.as_str())
            .collect();
        assert_eq!(merged, ["github:acme/app#2", "github:acme/app#4"]);
    }

    #[test]
    fn only_a_completed_or_canceled_state_closes_the_issue() {
        for (kind, closes) in [
            ("completed", true),
            ("canceled", true),
            ("started", false),
            ("unstarted", false),
            ("backlog", false),
        ] {
            let state = read(&answer(kind, json!([]), json!([]))).state;
            assert_eq!(state.map(|state| state.closes()), Some(closes), "{kind}");
        }
        assert_eq!(read(&json!({ "issue": { "state": null } })).state, None);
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
