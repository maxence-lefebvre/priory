//! What a `gh api --input` body asks GitHub for, read from its JSON.

use crate::guard::{MERGES, approves};
use serde::de::{Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};
use serde_json::Value;
use std::fmt;

/// Whether a pull request review body approves: any top-level `event` of `APPROVE`. `None` for a
/// body that is not a JSON object.
pub(crate) fn review_approves(text: &str) -> Option<bool> {
    let Entries(entries) = serde_json::from_str(text).ok()?;
    Some(entries.iter().any(|(key, value)| {
        key == "event"
            && value
                .as_str()
                .is_some_and(|event| event.eq_ignore_ascii_case("APPROVE"))
    }))
}

/// The guard of a GraphQL body: `gh-pr-merge`, `gh-pr-approve` or `gh-api-write`. `None` for a
/// body that is not a JSON object with a string `query`.
pub(crate) fn graphql(text: &str) -> Option<&'static str> {
    let Entries(entries) = serde_json::from_str(text).ok()?;
    let queries: Vec<&str> = entries
        .iter()
        .filter(|(key, _)| key == "query")
        .map(|(_, query)| query.as_str())
        .collect::<Option<_>>()?;
    if queries.is_empty() {
        return None;
    }
    if queries
        .iter()
        .any(|query| MERGES.iter().any(|name| query.contains(name)))
    {
        return Some("gh-pr-merge");
    }
    let Strings(strings) = serde_json::from_str(text).ok()?;
    let review = queries
        .iter()
        .any(|query| query.contains("PullRequestReview"));
    Some(match review && strings.iter().any(|text| approves(text)) {
        true => "gh-pr-approve",
        false => "gh-api-write",
    })
}

/// A JSON object's top-level entries in order, a repeated key included, which `Value` drops.
struct Entries(Vec<(String, Value)>);

impl<'de> Deserialize<'de> for Entries {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Object;
        impl<'de> Visitor<'de> for Object {
            type Value = Entries;
            fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
                formatter.write_str("a JSON object")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Entries, A::Error> {
                let mut entries = Vec::new();
                while let Some(entry) = map.next_entry()? {
                    entries.push(entry);
                }
                Ok(Entries(entries))
            }
        }
        deserializer.deserialize_map(Object)
    }
}

/// Every string of a JSON value, keys and repeated keys included.
struct Strings(Vec<String>);

impl<'de> Deserialize<'de> for Strings {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Any;
        impl<'de> Visitor<'de> for Any {
            type Value = Strings;
            fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
                formatter.write_str("JSON")
            }
            fn visit_str<E>(self, text: &str) -> Result<Strings, E> {
                Ok(Strings(vec![text.to_owned()]))
            }
            fn visit_bool<E>(self, _: bool) -> Result<Strings, E> {
                Ok(Strings(Vec::new()))
            }
            fn visit_i64<E>(self, _: i64) -> Result<Strings, E> {
                Ok(Strings(Vec::new()))
            }
            fn visit_u64<E>(self, _: u64) -> Result<Strings, E> {
                Ok(Strings(Vec::new()))
            }
            fn visit_f64<E>(self, _: f64) -> Result<Strings, E> {
                Ok(Strings(Vec::new()))
            }
            fn visit_unit<E>(self) -> Result<Strings, E> {
                Ok(Strings(Vec::new()))
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Strings, A::Error> {
                let mut strings = Vec::new();
                while let Some(Strings(more)) = seq.next_element()? {
                    strings.extend(more);
                }
                Ok(Strings(strings))
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Strings, A::Error> {
                let mut strings = Vec::new();
                while let Some((Strings(key), Strings(value))) = map.next_entry()? {
                    strings.extend(key);
                    strings.extend(value);
                }
                Ok(Strings(strings))
            }
        }
        deserializer.deserialize_any(Any)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::guard::Guards;
    use proptest::prelude::*;

    const PENDING: &str = r#"{"commit_id":"abc","body":"Two notes.","comments":[{"path":"src/a.rs","line":3,"body":"Rename this."}]}"#;
    const APPROVING: &str = r#"{"body":"Looks good.","event":"APPROVE","comments":[]}"#;
    const ADD_REVIEW: &str = r#"{"query":"mutation($id: ID!, $event: PullRequestReviewEvent) { addPullRequestReview(input: {pullRequestId: $id, event: $event}) { clientMutationId } }","variables":{"id":"PR_1"}}"#;

    /// The guard of `command` when the hook reads `body` for the path `review.json` and refuses
    /// every other path.
    fn guard(command: &str, body: &str) -> Option<String> {
        let git = |_: Option<&str>, _: &[&str]| None;
        let read = |path: &str| (path == "review.json").then(|| body.to_owned());
        Guards::default()
            .hits("Bash", Some(command), &git, &read)
            .into_iter()
            .map(|hit| hit.guard)
            .next()
    }

    const REVIEWS: &str = "gh api repos/o/r/pulls/12/reviews --input review.json";

    #[test]
    fn a_pending_review_from_a_readable_file_is_an_ordinary_write() {
        assert_eq!(guard(REVIEWS, PENDING).as_deref(), Some("gh-api-write"));
        assert_eq!(
            guard(
                "gh api --input=review.json -X POST /repos/o/r/pulls/12/reviews",
                PENDING
            )
            .as_deref(),
            Some("gh-api-write")
        );
        let comment = r#"{"event":"COMMENT","body":"ok"}"#;
        assert_eq!(guard(REVIEWS, comment).as_deref(), Some("gh-api-write"));
    }

    #[test]
    fn an_approving_body_keeps_the_approval_guard() {
        let repeated = r#"{"event":"APPROVE","body":"x","event":"COMMENT"}"#;
        let escaped = r#"{"event":"\u0041PPROVE"}"#;
        for body in [APPROVING, repeated, escaped, r#"{"event":"approve"}"#] {
            assert_eq!(
                guard(REVIEWS, body).as_deref(),
                Some("gh-pr-approve"),
                "{body}"
            );
        }
        let submit = "gh api repos/o/r/pulls/12/reviews/9/events --input review.json";
        assert_eq!(guard(submit, APPROVING).as_deref(), Some("gh-pr-approve"));
        let field = "gh api repos/o/r/pulls/12/reviews --input review.json -f event=APPROVE";
        assert_eq!(guard(field, PENDING).as_deref(), Some("gh-pr-approve"));
    }

    #[test]
    fn a_body_the_guard_cannot_read_or_trust_stays_an_approval() {
        let cases = [
            ("gh api repos/o/r/pulls/12/reviews --input -", PENDING),
            (
                "gh api repos/o/r/pulls/12/reviews --input other.json",
                PENDING,
            ),
            (REVIEWS, "{\"body\": "),
            (REVIEWS, "[1, 2]"),
            (
                "gh api repos/o/r/pulls/12/reviews --input \"$FILE\"",
                PENDING,
            ),
            (
                "gh api repos/o/r/pulls/12/reviews --input review.json -F body=@notes.md",
                PENDING,
            ),
            (
                "cat > review.json <<'EOF'\n{\"event\":\"APPROVE\"}\nEOF\ngh api repos/o/r/pulls/12/reviews --input review.json",
                PENDING,
            ),
            (
                "echo '{\"event\":\"APPROVE\"}' > review.json && gh api repos/o/r/pulls/12/reviews --input review.json",
                PENDING,
            ),
            (
                "jq -n '{event:\"APPROVE\"}' | gh api repos/o/r/pulls/12/reviews --input review.json",
                PENDING,
            ),
        ];
        for (command, body) in cases {
            let guards: Vec<String> = Guards::default()
                .hits("Bash", Some(command), &|_, _| None, &|path| {
                    (path == "review.json").then(|| body.to_owned())
                })
                .into_iter()
                .map(|hit| hit.guard)
                .collect();
            assert!(
                guards.iter().any(|g| g == "gh-pr-approve"),
                "{command}: {guards:?}"
            );
        }
    }

    #[test]
    fn a_graphql_body_is_named_by_its_mutation() {
        let graphql = "gh api graphql --input review.json";
        let approving = ADD_REVIEW.replace(r#""id":"PR_1""#, r#""id":"PR_1","event":"APPROVE""#);
        let merge = r#"{"query":"mutation { mergePullRequest(input: {pullRequestId: \"PR_1\"}) { clientMutationId } }"}"#;
        let repeated = r#"{"query":"mutation { addComment(input: {}) { clientMutationId } }","query":"mutation { mergePullRequest(input: {}) { clientMutationId } }"}"#;
        let cases = [
            (ADD_REVIEW, "gh-api-write"),
            (approving.as_str(), "gh-pr-approve"),
            (merge, "gh-pr-merge"),
            (repeated, "gh-pr-merge"),
            (r#"{"variables":{}}"#, "gh-pr-merge"),
            ("not json", "gh-pr-merge"),
        ];
        for (body, expected) in cases {
            assert_eq!(guard(graphql, body).as_deref(), Some(expected), "{body}");
        }
        assert_eq!(
            guard("gh api graphql --input -", ADD_REVIEW).as_deref(),
            Some("gh-pr-merge")
        );
    }

    proptest! {
        #[test]
        fn any_body_is_read_or_refused_without_a_panic(text in ".{0,200}", cut in 0usize..300) {
            let _ = review_approves(&text);
            let _ = graphql(&text);
            let cut = ADD_REVIEW.char_indices().map(|(at, _)| at).nth(cut).unwrap_or(ADD_REVIEW.len());
            let mutated = format!("{}{text}", &ADD_REVIEW[..cut]);
            let _ = review_approves(&mutated);
            let _ = graphql(&mutated);
        }
    }
}
