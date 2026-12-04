//! Who set an issue's zone label: only a person may make an item green. See
//! `docs/daemon/runs.md#keep-busy`.

use super::linear::{KEY, graphql};
use serde_json::{Value, json};

/// The history entries read: an issue with more, whose label was added before them, counts as
/// not set by a person.
const ENTRIES: usize = 50;

const QUERY: &str = "query ZoneSetter($id: String!) { viewer { id } issue(id: $id) { \
    creator { id } labels(first: 50) { nodes { id name } } \
    history(first: 50, orderBy: createdAt) { nodes { createdAt actor { id } addedLabelIds } } } }";

/// Whether a person other than the API key's own user set the label `label` on Linear issue
/// `issue`, such as ENG-7, last; none without a key.
pub fn set_by_a_person(issue: &str, label: &str) -> Option<Result<bool, String>> {
    let key = std::env::var(KEY).ok().filter(|key| !key.is_empty())?;
    Some(graphql(&key, QUERY, &json!({ "id": issue })).map(|data| by_a_person(&data, label)))
}

/// The setter is the actor of the newest history entry that added the label, else the issue's
/// creator when the history is complete. An unknown setter, such as an integration, is no person.
fn by_a_person(data: &Value, label: &str) -> bool {
    let issue = &data["issue"];
    let Some(id) = nodes(&issue["labels"])
        .find(|node| node["name"] == label)
        .and_then(|node| node["id"].as_str())
    else {
        return false;
    };
    let entries: Vec<&Value> = nodes(&issue["history"]).collect();
    let added = entries
        .iter()
        .filter(|entry| {
            entry["addedLabelIds"]
                .as_array()
                .is_some_and(|ids| ids.iter().any(|added| added == id))
        })
        .max_by_key(|entry| entry["createdAt"].as_str().unwrap_or_default());
    let setter = match added {
        Some(entry) => &entry["actor"]["id"],
        None if entries.len() < ENTRIES => &issue["creator"]["id"],
        None => return false,
    };
    let viewer = &data["viewer"]["id"];
    setter.is_string() && viewer.is_string() && setter != viewer
}

fn nodes(connection: &Value) -> impl Iterator<Item = &Value> {
    connection["nodes"].as_array().into_iter().flatten()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::intake::fuzz::json_value;
    use proptest::prelude::*;

    fn answer(creator: &str, history: Value) -> Value {
        json!({
            "viewer": { "id": "factory" },
            "issue": {
                "creator": { "id": creator },
                "labels": { "nodes": [{ "id": "l-green", "name": "zone:green" }] },
                "history": { "nodes": history },
            },
        })
    }

    #[test]
    fn the_last_actor_to_add_the_label_or_else_the_creator_set_it() {
        let added = |actor: Value, at: &str| json!({ "createdAt": at, "actor": actor, "addedLabelIds": ["l-green"] });
        for (name, data, person) in [
            ("a person created it", answer("person", json!([])), true),
            (
                "the factory created it",
                answer("factory", json!([])),
                false,
            ),
            (
                "a person added it after the factory",
                answer(
                    "factory",
                    json!([
                        added(json!({ "id": "factory" }), "2026-12-01T00:00:00Z"),
                        added(json!({ "id": "person" }), "2026-12-02T00:00:00Z"),
                    ]),
                ),
                true,
            ),
            (
                "the factory added it after a person",
                answer(
                    "person",
                    json!([
                        added(json!({ "id": "factory" }), "2026-12-02T00:00:00Z"),
                        added(json!({ "id": "person" }), "2026-12-01T00:00:00Z"),
                    ]),
                ),
                false,
            ),
            (
                "an integration added it",
                answer(
                    "person",
                    json!([added(Value::Null, "2026-12-01T00:00:00Z")]),
                ),
                false,
            ),
            (
                "a full history without the add",
                answer(
                    "person",
                    json!(vec![json!({ "addedLabelIds": [] }); ENTRIES]),
                ),
                false,
            ),
        ] {
            assert_eq!(by_a_person(&data, "zone:green"), person, "{name}");
        }
        assert!(!by_a_person(&answer("person", json!([])), "zone:yellow"));
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(256))]

        #[test]
        fn an_answer_of_any_shape_gives_a_setter_without_panicking(
            data in json_value(),
            history in json_value(),
            label in "\\PC{0,12}",
        ) {
            by_a_person(&data, &label);
            by_a_person(&answer("person", history), &label);
        }
    }
}
