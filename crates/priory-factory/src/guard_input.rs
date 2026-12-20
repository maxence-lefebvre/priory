//! What a `gh api --input` body asks GitHub for, read from its JSON.

use crate::guard::{Input, MERGES, Request, SCOPE, approves, gh_request, read};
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

/// The guard of a GraphQL body: `gh-api-write` only for a mutation whose every root field is
/// `addPullRequestReview` and that approves nowhere, `gh-pr-approve` for an approving review,
/// `gh-pr-merge` for anything else. `None` for a body that is not a JSON object with a string
/// `query`.
pub(crate) fn graphql(text: &str) -> Option<&'static str> {
    let Entries(entries) = serde_json::from_str(text).ok()?;
    let queries: Vec<&str> = entries
        .iter()
        .filter(|(key, _)| key == "query")
        .map(|(_, query)| query.as_str())
        .collect::<Option<_>>()?;
    let [query] = queries[..] else {
        return (!queries.is_empty()).then_some("gh-pr-merge");
    };
    let Some(fields) = mutation_fields(query) else {
        return Some("gh-pr-merge");
    };
    if fields.iter().any(|field| MERGES.contains(&field.as_str())) {
        return Some("gh-pr-merge");
    }
    let Strings(strings) = serde_json::from_str(text).ok()?;
    let approving = strings.iter().any(|text| approves(text));
    let review = |field: &String| field == "addPullRequestReview";
    Some(match fields.iter().all(review) {
        true if approving => "gh-pr-approve",
        true => "gh-api-write",
        false
            if fields
                .iter()
                .any(|field| field == "submitPullRequestReview") =>
        {
            "gh-pr-approve"
        }
        false if fields.iter().any(review) && approving => "gh-pr-approve",
        false => "gh-pr-merge",
    })
}

/// Whether the `--input` body of `request`, read with `read`, lowers its guard to `gh-api-write`:
/// a POST to `pulls/{n}/reviews` whose body does not approve, or a GraphQL POST whose body only
/// adds a review that does not approve. No other call reads its body.
pub(crate) fn lowers(request: &Request, read: Input) -> bool {
    let Some(path) = request.input.as_deref() else {
        return false;
    };
    let post = request
        .method
        .as_deref()
        .is_none_or(|method| method.eq_ignore_ascii_case("POST"));
    let parts: Vec<&str> = request.endpoint.split('/').collect();
    let review = matches!(parts[..],
        ["repos", _, _, "pulls", number, "reviews"] | ["repositories", _, "pulls", number, "reviews"]
            if number.parse::<u64>().is_ok());
    let graphql_call = request.endpoint == "graphql";
    if !post || !(review || graphql_call) || path.is_empty() || path == "-" {
        return false;
    }
    // A field would add to the request a part the body does not show.
    if !request.fields.is_empty() {
        return false;
    }
    let Some(body) = read(path) else {
        return false;
    };
    match review {
        true => review_approves(&body) == Some(false),
        false => graphql(&body) == Some("gh-api-write"),
    }
}

/// The words of `command` when it is one plain `gh api` call with an `--input` file: its first
/// word is `gh`, with no wrapper, assignment, redirection, expansion, operator or second command,
/// so the hook can run exactly these words.
pub(crate) fn plain(command: &str) -> Option<Vec<String>> {
    if !plain_words(command) {
        return None;
    }
    let mut found = read(command);
    found.retain(|words| words[0] != SCOPE);
    let [words] = &found[..] else {
        return None;
    };
    let first = command.split_whitespace().next()?;
    let input = gh_request(words)?.input?;
    (first == "gh" && words[0] == "gh" && !input.is_empty() && input != "-").then(|| words.clone())
}

/// Whether `command` holds only words: no unquoted operator, comment, glob or line break, and no
/// expansion outside single quotes. The splitter drops some of these, such as `2>&1` or `;`.
fn plain_words(command: &str) -> bool {
    let mut chars = command.chars();
    let mut quote = None;
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some('\''), '\'') | (Some('"'), '"') => quote = None,
            (Some('\''), _) => {}
            (_, '$' | '`') => return false,
            (_, '\\') => {
                chars.next();
            }
            (Some(_), _) => {}
            (None, '\'' | '"') => quote = Some(c),
            (
                None,
                ';' | '&' | '|' | '(' | ')' | '<' | '>' | '#' | '*' | '?' | '[' | '\n' | '\r',
            ) => {
                return false;
            }
            (None, _) => {}
        }
    }
    quote.is_none()
}

/// The longest command `pin` makes: Linux refuses one argument of 128 KiB or more with E2BIG.
const COMMAND_LIMIT: usize = 128 * 1024 - 1;

/// The command that runs `command`, a plain `gh api` call whose `body` lowers its guard (see
/// `lowers`), with `body` on stdin in place of its `--input` file, so `gh` sends the bytes the
/// guard read. `None` for any other call.
pub fn pin(command: &str, body: &str) -> Option<String> {
    let words = plain(command)?;
    let before = gh_request(&words)?;
    if body.contains('\0') || !lowers(&before, &|_| Some(body.to_owned())) {
        return None;
    }
    // `gh` and the guard both take the last `--input`.
    let at = words
        .iter()
        .rposition(|word| word == "--input" || word.starts_with("--input="))?;
    let mut pinned = words.clone();
    match pinned[at] == "--input" {
        true => *pinned.get_mut(at + 1)? = "-".to_owned(),
        false => pinned[at] = "--input=-".to_owned(),
    }
    let after = gh_request(&pinned)?;
    let same = after.input.as_deref() == Some("-")
        && after.method == before.method
        && after.fields == before.fields
        && after.endpoint == before.endpoint;
    let quote = |text: &str| format!("'{}'", text.replace('\'', r"'\''"));
    let words: Vec<String> = pinned.iter().map(|word| quote(word)).collect();
    let pinned = format!(
        "builtin printf '%s' {} | command {}",
        quote(body),
        words.join(" ")
    );
    (same && pinned.len() <= COMMAND_LIMIT).then_some(pinned)
}

/// A GraphQL token, with values and punctuation the scan does not need folded together.
#[derive(Debug, PartialEq)]
enum Token {
    Name(String),
    Punct(char),
    Spread,
    Value,
}

/// The tokens of a GraphQL document, or `None` for text the scan cannot split.
fn tokens(text: &str) -> Option<Vec<Token>> {
    let chars: Vec<char> = text.chars().collect();
    let mut tokens = Vec::new();
    let mut at = 0;
    while let Some(&c) = chars.get(at) {
        match c {
            ' ' | '\t' | '\n' | '\r' | ',' | '\u{feff}' => at += 1,
            '#' => {
                while chars.get(at).is_some_and(|&c| c != '\n' && c != '\r') {
                    at += 1;
                }
            }
            '"' if chars[at..].starts_with(&['"', '"', '"']) => {
                at += 3;
                loop {
                    match chars.get(at)? {
                        '\\' if chars[at + 1..].starts_with(&['"', '"', '"']) => at += 4,
                        '"' if chars[at..].starts_with(&['"', '"', '"']) => break at += 3,
                        _ => at += 1,
                    }
                }
                tokens.push(Token::Value);
            }
            '"' => {
                at += 1;
                loop {
                    match chars.get(at)? {
                        '\\' => at += 2,
                        '"' => break at += 1,
                        '\n' | '\r' => return None,
                        _ => at += 1,
                    }
                }
                tokens.push(Token::Value);
            }
            '.' if chars[at..].starts_with(&['.', '.', '.']) => {
                at += 3;
                tokens.push(Token::Spread);
            }
            '-' | '0'..='9' => {
                while chars
                    .get(at)
                    .is_some_and(|c| c.is_ascii_alphanumeric() || ['-', '+', '.'].contains(c))
                {
                    at += 1;
                }
                tokens.push(Token::Value);
            }
            _ if c == '_' || c.is_ascii_alphabetic() => {
                let from = at;
                while chars
                    .get(at)
                    .is_some_and(|&c| c == '_' || c.is_ascii_alphanumeric())
                {
                    at += 1;
                }
                tokens.push(Token::Name(chars[from..at].iter().collect()));
            }
            '!' | '$' | '&' | '(' | ')' | ':' | '=' | '@' | '[' | ']' | '{' | '|' | '}' => {
                at += 1;
                tokens.push(Token::Punct(c));
            }
            _ => return None,
        }
    }
    Some(tokens)
}

/// The root fields of a document that holds exactly one operation, a `mutation`, with no
/// fragment, directive or spread at its root. `None` for any other document.
fn mutation_fields(text: &str) -> Option<Vec<String>> {
    let tokens = tokens(text)?;
    let mut at = 0;
    if tokens.first()? != &Token::Name("mutation".to_owned()) {
        return None;
    }
    at += 1;
    if let Some(Token::Name(_)) = tokens.get(at) {
        at += 1;
    }
    if tokens.get(at) == Some(&Token::Punct('(')) {
        at = close(&tokens, at, '(', ')')?;
    }
    if tokens.get(at) != Some(&Token::Punct('{')) {
        return None;
    }
    at += 1;
    let mut fields = Vec::new();
    loop {
        match tokens.get(at)? {
            Token::Punct('}') => break,
            Token::Name(name) => {
                let mut field = name.clone();
                at += 1;
                if tokens.get(at) == Some(&Token::Punct(':')) {
                    let Some(Token::Name(name)) = tokens.get(at + 1) else {
                        return None;
                    };
                    field.clone_from(name);
                    at += 2;
                }
                if tokens.get(at) == Some(&Token::Punct('(')) {
                    at = close(&tokens, at, '(', ')')?;
                }
                if tokens.get(at) == Some(&Token::Punct('{')) {
                    at = close(&tokens, at, '{', '}')?;
                }
                fields.push(field);
            }
            _ => return None,
        }
    }
    // The operation ends the document: a second one, or a fragment, could be the one that runs.
    (at + 1 == tokens.len() && !fields.is_empty()).then_some(fields)
}

/// The index after the `close` that matches the `open` at `at`.
fn close(tokens: &[Token], at: usize, open: char, close: char) -> Option<usize> {
    let mut depth = 0usize;
    for (index, token) in tokens.iter().enumerate().skip(at) {
        match token {
            Token::Punct(c) if *c == open => depth += 1,
            Token::Punct(c) if *c == close => {
                depth -= 1;
                if depth == 0 {
                    return Some(index + 1);
                }
            }
            _ => {}
        }
    }
    None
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
            // A body that does not lower the guard leaves the one an unread body gets.
            (approving.as_str(), "gh-pr-merge"),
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

    #[test]
    fn a_graphql_mutation_the_guard_does_not_know_keeps_the_merge_guard() {
        let graphql = "gh api graphql --input review.json";
        let body = |query: &str| serde_json::json!({ "query": query }).to_string();
        let mutation = |field: &str| body(&format!("mutation {{ {field}(input: {{}}) {{ x }} }}"));
        let cases = [
            ("enqueuePullRequest", "gh-pr-merge"),
            ("mergeBranch", "gh-pr-merge"),
            ("updatePullRequestBranch", "gh-pr-merge"),
            ("addPullRequestReviewThread", "gh-pr-merge"),
            ("addComment", "gh-pr-merge"),
            ("dequeuePullRequest", "gh-pr-merge"),
            ("submitPullRequestReview", "gh-pr-merge"),
            ("addPullRequestReview", "gh-api-write"),
        ];
        for (field, expected) in cases {
            assert_eq!(
                guard(graphql, &mutation(field)).as_deref(),
                Some(expected),
                "{field}"
            );
        }
        let refused = [
            // An alias hides the field's name only from a text search.
            "mutation { review: mergePullRequest(input: {}) { x } }",
            "mutation { addPullRequestReview(input: {}) { x } mergeBranch(input: {}) { x } }",
            "mutation A { addPullRequestReview(input: {}) { x } } mutation B { mergeBranch(input: {}) { x } }",
            "mutation { ...F } fragment F on Mutation { mergePullRequest(input: {}) { x } }",
            "mutation { addPullRequestReview(input: {}) @skip(if: false) { x } }",
            "query { viewer { login } }",
            "{ viewer { login } }",
            "mutation { addPullRequestReview(input: {}) { x }",
            "mutation { }",
        ];
        for query in refused {
            assert_eq!(
                guard(graphql, &body(query)).as_deref(),
                Some("gh-pr-merge"),
                "{query}"
            );
        }
        let pending = [
            "# mergePullRequest\nmutation { addPullRequestReview(input: {body: \"mergePullRequest\"}) { x } }",
            "mutation R($id: ID!) { r: addPullRequestReview(input: {pullRequestId: $id, body: \"\"\"a } b\"\"\"}) { pullRequestReview { id } } }",
        ];
        for query in pending {
            assert_eq!(
                guard(graphql, &body(query)).as_deref(),
                Some("gh-api-write"),
                "{query}"
            );
        }
    }

    #[test]
    fn a_body_read_through_a_moved_directory_or_an_odd_endpoint_keeps_its_guard() {
        let pending = r#"{"body":"x"}"#;
        let merge = r#"{"query":"mutation { mergePullRequest(input: {}) { x } }"}"#;
        let cases = [
            (
                "sudo -D /x gh api repos/o/r/pulls/1/reviews --input review.json",
                pending,
                "gh-pr-approve",
            ),
            (
                "sudo -D/x gh api repos/o/r/pulls/1/reviews --input review.json",
                pending,
                "gh-pr-approve",
            ),
            (
                "sudo --chdir=/x gh api repos/o/r/pulls/1/reviews --input review.json",
                pending,
                "gh-pr-approve",
            ),
            (
                "sudo --chdir /x gh api repos/o/r/pulls/1/reviews --input review.json",
                pending,
                "gh-pr-approve",
            ),
            (
                "nsenter --wd=/x gh api repos/o/r/pulls/1/reviews --input review.json",
                pending,
                "gh-pr-approve",
            ),
            (
                "nsenter -t 1 -w/x gh api repos/o/r/pulls/1/reviews --input review.json",
                pending,
                "gh-pr-approve",
            ),
            (
                "xargs gh api repos/o/r/pulls/1/reviews --input",
                pending,
                "gh-pr-approve",
            ),
            ("gh api graphql/ --input review.json", merge, "gh-pr-merge"),
            (
                "gh api graphql/ -f query='mutation { mergePullRequest(input: {}) { x } }'",
                "",
                "gh-pr-merge",
            ),
            (
                "gh api repositories/9/pulls/1/reviews --input review.json",
                r#"{"event":"APPROVE"}"#,
                "gh-pr-approve",
            ),
            (
                "gh api -X PUT repositories/9/pulls/1/merge",
                "",
                "gh-pr-merge",
            ),
            (
                "gh api -X PUT repositories/9/merges -f base=main",
                "",
                "gh-pr-merge",
            ),
            ("gh api -X PUT repos/o/r/pulls/1/merge/", "", "gh-pr-merge"),
            ("sudo -u", "", ""),
            ("nsenter -t", "", ""),
            (
                "gh api repositories/9/pulls/1/reviews --input review.json",
                pending,
                "gh-api-write",
            ),
        ];
        for (command, body, expected) in cases {
            let expected = (!expected.is_empty()).then_some(expected);
            assert_eq!(guard(command, body).as_deref(), expected, "{command}");
        }
    }

    #[test]
    fn only_a_plain_gh_call_is_pinned_to_the_body_it_read() {
        let pinned = pin(REVIEWS, "{\"body\":\"it's\"}").unwrap();
        assert_eq!(
            pinned,
            r#"builtin printf '%s' '{"body":"it'\''s"}' | command 'gh' 'api' 'repos/o/r/pulls/12/reviews' '--input' '-'"#
        );
        assert_eq!(
            pin(
                "gh api --input=review.json -X POST /repos/o/r/pulls/12/reviews",
                "{}"
            )
            .unwrap(),
            "builtin printf '%s' '{}' | command 'gh' 'api' '--input=-' '-X' 'POST' '/repos/o/r/pulls/12/reviews'"
        );
        for command in [
            "GH_HOST=x gh api repos/o/r/pulls/12/reviews --input review.json",
            "sudo gh api repos/o/r/pulls/12/reviews --input review.json",
            "bash -c 'gh api repos/o/r/pulls/12/reviews --input review.json'",
            "/usr/bin/gh api repos/o/r/pulls/12/reviews --input review.json",
            "gh api repos/o/r/pulls/12/reviews --input review.json > out.json",
            "cd x && gh api repos/o/r/pulls/12/reviews --input review.json",
            "gh api repos/o/r/pulls/12/reviews --input -",
            "gh api repos/o/r/pulls/12/reviews --input review.json 2>&1",
            "gh api repos/o/r/pulls/12/reviews --input review.json )",
            "gh api repos/o/r/pulls/12/reviews --input review.json ;",
            "gh api repos/o/r/pulls/12/reviews --input review.json # note",
            "gh api repos/o/r/pulls/12/reviews --input 'review.json",
        ] {
            assert_eq!(pin(command, "{}"), None, "{command}");
            assert_ne!(
                guard(command, PENDING).as_deref(),
                Some("gh-api-write"),
                "{command}"
            );
        }
        assert_eq!(
            pin("gh api repos/o/r/pulls/12/reviews -f body=x", "{}"),
            None
        );
        assert_eq!(pin(REVIEWS, "{\u{0}}"), None);
        assert!(
            pin(
                "gh api repos/o/r/pulls/12/reviews --input 'review;.json'",
                "{}"
            )
            .is_some()
        );
        assert!(
            pin(
                "gh api repos/{owner}/{repo}/pulls/12/reviews --input review.json",
                "{}"
            )
            .is_some()
        );
        let large = format!(r#"{{"body":"{}"}}"#, "'".repeat(40 * 1024));
        assert_eq!(pin(REVIEWS, &large), None);
    }

    #[test]
    fn only_a_pending_review_body_is_pinned() {
        assert_eq!(pin(REVIEWS, APPROVING), None);
        assert!(pin("gh api graphql --input review.json", ADD_REVIEW).is_some());
        let merge = r#"{"query":"mutation { mergePullRequest(input: {}) { x } }"}"#;
        for (command, body) in [
            ("gh api graphql --input review.json", merge),
            ("gh api repos/o/r/issues --input review.json", PENDING),
            (
                "gh api repos/o/r/pulls/12/comments --input review.json",
                PENDING,
            ),
            (
                "gh api -X PUT repos/o/r/pulls/12/reviews/5 --input review.json",
                PENDING,
            ),
            (
                "gh api repos/o/r/pulls/12/reviews/5/events --input review.json",
                PENDING,
            ),
        ] {
            assert_eq!(pin(command, body), None, "{command}");
        }
    }

    #[test]
    fn a_body_that_does_not_lower_the_guard_leaves_the_guard_an_unread_body_gets() {
        let cases = [
            (
                "gh api -X PUT repos/o/r/pulls/12/reviews/5 --input review.json",
                PENDING,
                "gh-pr-approve",
            ),
            (
                "gh api repos/o/r/pulls/12/reviews/5/events --input review.json",
                PENDING,
                "gh-pr-approve",
            ),
            (
                "gh api repos/o/r/pulls/12/reviews --input review.json 2>&1",
                PENDING,
                "gh-pr-approve",
            ),
            (
                "gh api repos/o/r/issues --input review.json",
                PENDING,
                "gh-api-write",
            ),
        ];
        for (command, body, expected) in cases {
            assert_eq!(guard(command, body).as_deref(), Some(expected), "{command}");
        }
    }

    proptest! {
        #[test]
        fn any_body_is_read_or_refused_without_a_panic(text in ".{0,200}", cut in 0usize..300) {
            let _ = review_approves(&text);
            let _ = graphql(&text);
            let _ = mutation_fields(&text);
            let _ = pin(&format!("gh api graphql --input {text}"), &text);
            let query = "mutation { addPullRequestReview(input: {body: \"a\"}) { x } }";
            let cut = query.char_indices().map(|(at, _)| at).nth(cut).unwrap_or(query.len());
            let _ = mutation_fields(&format!("{}{text}", &query[..cut]));
            let cut = ADD_REVIEW.char_indices().map(|(at, _)| at).nth(cut).unwrap_or(ADD_REVIEW.len());
            let mutated = format!("{}{text}", &ADD_REVIEW[..cut]);
            let _ = review_approves(&mutated);
            let _ = graphql(&mutated);
        }
    }
}
