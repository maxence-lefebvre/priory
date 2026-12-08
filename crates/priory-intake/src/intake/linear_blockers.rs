//! Which issues still block a Linear issue, and the releases that close them. See
//! `docs/intake/linear.md#blockers`.

use priory_factory::factory::BlockerCloses;
use serde_json::{Value, json};

/// The issues that block an issue, kept small: Linear multiplies a query's cost by page sizes.
const BLOCKING: &str = "inverseRelations(first: 20) { nodes { type issue { identifier state { type } } } \
    pageInfo { hasNextPage } }";
/// `BLOCKING` with each blocker's first release at a completed stage, which is all the rule needs.
const BLOCKING_RELEASED: &str = "inverseRelations(first: 20) { nodes { type issue { identifier \
    state { type } releases(first: 1, filter: { stage: { type: { eq: completed } } }) \
    { nodes { stage { type } } pageInfo { hasNextPage } } } } pageInfo { hasNextPage } }";

/// The issues with a release that reached a completed stage since `$since`, with the issues each
/// one blocks and those releases.
pub(super) const RELEASED: &str = "query Released($filter: IssueFilter, $first: Int!, $after: String) { \
    issues(filter: $filter, first: $first, after: $after, includeArchived: true) { nodes { \
    id identifier relations(first: 20) { nodes { type relatedIssue { id } } } \
    releases(first: 5, filter: { stage: { type: { eq: completed } } }) { nodes { id completedAt } } } \
    pageInfo { hasNextPage endCursor } } }";

/// The query fragment that reads an issue's blockers under `closes`.
pub(super) fn blocking(closes: BlockerCloses) -> &'static str {
    match closes {
        BlockerCloses::Closed => BLOCKING,
        BlockerCloses::Released => BLOCKING_RELEASED,
    }
}

/// The variables of `RELEASED`: the issues of a release that completed at or after `since`.
pub(super) fn released(since: &str) -> Value {
    json!({
        "first": 50,
        "filter": { "releases": { "some": { "completedAt": { "gte": since } } } },
    })
}

/// Sets the `blockers` of an event about `issue`, and its `unreleased` under `released`.
pub(super) fn set_blockers(data: &mut Value, issue: &Value, closes: BlockerCloses) {
    data["blockers"] = blockers(issue, closes);
    if let Some(unreleased) = unreleased(issue, closes) {
        data["unreleased"] = unreleased;
    }
}

/// The identifiers of the issues that still block `issue` under `closes`. Null when Linear has
/// more relations, or more releases of a completed blocker, than one page holds, since one of
/// those could change the answer.
pub(super) fn blockers(issue: &Value, closes: BlockerCloses) -> Value {
    let relations = &issue["inverseRelations"];
    if relations["pageInfo"]["hasNextPage"] != false {
        return Value::Null;
    }
    let mut open = Vec::new();
    for relation in relations["nodes"].as_array().into_iter().flatten() {
        if relation["type"] != "blocks" {
            continue;
        }
        let blocker = &relation["issue"];
        let closed = match blocker["state"]["type"].as_str() {
            Some("canceled") => true,
            Some("completed") => match closes {
                BlockerCloses::Closed => true,
                BlockerCloses::Released => match shipped(blocker) {
                    Some(shipped) => shipped,
                    None => return Value::Null,
                },
            },
            _ => false,
        };
        if !closed {
            open.push(&blocker["identifier"]);
        }
    }
    json!(open)
}

/// The identifiers of the completed blockers of `issue` that no completed release holds yet,
/// which stay open under `released` only; none under `closed` or when the blockers are unknown.
pub(super) fn unreleased(issue: &Value, closes: BlockerCloses) -> Option<Value> {
    if closes == BlockerCloses::Closed || blockers(issue, closes).is_null() {
        return None;
    }
    let relations = issue["inverseRelations"]["nodes"].as_array().into_iter();
    let waiting = relations
        .flatten()
        .filter(|relation| relation["type"] == "blocks")
        .map(|relation| &relation["issue"])
        .filter(|blocker| {
            blocker["state"]["type"] == "completed" && shipped(blocker) == Some(false)
        })
        .map(|blocker| &blocker["identifier"]);
    Some(json!(waiting.collect::<Vec<_>>()))
}

/// Whether one of `blocker`'s releases is at a completed stage; none when the page Linear gave
/// holds none and is not complete.
fn shipped(blocker: &Value) -> Option<bool> {
    let releases = &blocker["releases"];
    let mut nodes = releases["nodes"].as_array().into_iter().flatten();
    if nodes.any(|release| release["stage"]["type"] == "completed") {
        return Some(true);
    }
    (releases["pageInfo"]["hasNextPage"] == false).then_some(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::intake::fuzz::json_value;
    use proptest::prelude::*;

    /// An issue blocked by ENG-3 in state `state`, in releases at the stages `stages`, and related
    /// to ENG-5.
    fn blocked_by(state: &str, stages: &[&str], more_releases: bool) -> Value {
        let releases: Vec<Value> = stages
            .iter()
            .map(|stage| json!({ "stage": { "type": stage } }))
            .collect();
        json!({ "inverseRelations": { "pageInfo": { "hasNextPage": false }, "nodes": [
            { "type": "blocks", "issue": { "identifier": "ENG-3", "state": { "type": state },
              "releases": { "nodes": releases, "pageInfo": { "hasNextPage": more_releases } } } },
            { "type": "related", "issue": { "identifier": "ENG-5", "state": { "type": "started" } } }
        ] } })
    }

    #[test]
    fn a_completed_blocker_in_a_completed_release_is_closed() {
        let issue = blocked_by("completed", &["started", "completed"], false);
        assert_eq!(blockers(&issue, BlockerCloses::Released), json!([]));
    }

    #[test]
    fn a_completed_blocker_whose_release_is_not_completed_stays_open() {
        let issue = blocked_by("completed", &["started"], false);
        assert_eq!(blockers(&issue, BlockerCloses::Released), json!(["ENG-3"]));
    }

    #[test]
    fn a_completed_blocker_in_no_release_stays_open() {
        let issue = blocked_by("completed", &[], false);
        assert_eq!(blockers(&issue, BlockerCloses::Released), json!(["ENG-3"]));
    }

    #[test]
    fn a_canceled_blocker_is_closed_in_no_release() {
        let issue = blocked_by("canceled", &[], false);
        assert_eq!(blockers(&issue, BlockerCloses::Released), json!([]));
    }

    #[test]
    fn a_started_blocker_stays_open_in_a_completed_release() {
        let issue = blocked_by("started", &["completed"], false);
        assert_eq!(blockers(&issue, BlockerCloses::Released), json!(["ENG-3"]));
    }

    #[test]
    fn an_incomplete_release_page_without_a_completed_release_is_unknown() {
        let issue = blocked_by("completed", &["started"], true);
        assert_eq!(blockers(&issue, BlockerCloses::Released), json!(null));
        let shipped = blocked_by("completed", &["completed"], true);
        assert_eq!(blockers(&shipped, BlockerCloses::Released), json!([]));
    }

    #[test]
    fn an_incomplete_relation_page_is_unknown() {
        let mut issue = blocked_by("started", &[], false);
        issue["inverseRelations"]["pageInfo"]["hasNextPage"] = json!(true);
        assert_eq!(blockers(&issue, BlockerCloses::Closed), json!(null));
        assert_eq!(blockers(&issue, BlockerCloses::Released), json!(null));
    }

    #[test]
    fn unreleased_names_the_completed_blockers_that_wait_for_a_release() {
        for (state, stages, waits) in [
            ("completed", &[][..], json!(["ENG-3"])),
            ("completed", &["started"][..], json!(["ENG-3"])),
            ("completed", &["completed"][..], json!([])),
            ("canceled", &[][..], json!([])),
            ("started", &[][..], json!([])),
        ] {
            let issue = blocked_by(state, stages, false);
            assert_eq!(
                unreleased(&issue, BlockerCloses::Released),
                Some(waits),
                "{state} {stages:?}"
            );
        }
    }

    #[test]
    fn unreleased_is_absent_under_closed_and_when_the_blockers_are_unknown() {
        let issue = blocked_by("completed", &[], false);
        assert_eq!(unreleased(&issue, BlockerCloses::Closed), None);
        let unknown = blocked_by("completed", &["started"], true);
        assert_eq!(unreleased(&unknown, BlockerCloses::Released), None);
    }

    #[test]
    fn closed_counts_a_blocker_closed_once_completed_or_canceled() {
        for (state, stages, more, open) in [
            ("completed", &["started"][..], false, json!([])),
            ("completed", &[][..], true, json!([])),
            ("canceled", &[][..], false, json!([])),
            ("started", &["completed"][..], false, json!(["ENG-3"])),
            ("unstarted", &[][..], false, json!(["ENG-3"])),
        ] {
            let issue = blocked_by(state, stages, more);
            assert_eq!(blockers(&issue, BlockerCloses::Closed), open, "{state}");
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(256))]

        #[test]
        fn relations_of_any_shape_give_blockers_without_panicking(
            nodes in json_value(),
            has_next in json_value(),
        ) {
            let issue = json!({ "inverseRelations": { "pageInfo": { "hasNextPage": has_next }, "nodes": nodes } });
            let complete = json!({ "inverseRelations": { "pageInfo": { "hasNextPage": false }, "nodes": issue["inverseRelations"]["nodes"] } });
            for closes in [BlockerCloses::Closed, BlockerCloses::Released] {
                unreleased(&issue, closes);
                unreleased(&complete, closes);
                blockers(&issue, closes);
                blockers(&complete, closes);
                blockers(&nodes, closes);
            }
        }

        #[test]
        fn releases_of_any_shape_give_blockers_without_panicking(releases in json_value()) {
            let issue = json!({ "inverseRelations": { "pageInfo": { "hasNextPage": false }, "nodes": [
                { "type": "blocks", "issue": { "identifier": "ENG-3", "state": { "type": "completed" }, "releases": releases } }
            ] } });
            blockers(&issue, BlockerCloses::Released);
        }
    }
}
