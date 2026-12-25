//! The `gh api` requests that write, merge or approve.

use super::{Git, Input, is_default, positional};
use crate::guard_input;

/// A `gh api` call that writes: a method other than GET, or a field or body, which makes it a POST.
pub(crate) struct Request {
    pub method: Option<String>,
    pub fields: Vec<String>,
    /// Its body, or a field, comes from a file or stdin.
    pub opaque: bool,
    /// The `--input` path as written, `-` for stdin.
    pub input: Option<String>,
    /// The endpoint argument as written.
    pub raw: String,
    /// The endpoint's path, with no host, query or leading slash.
    pub endpoint: String,
}

pub(crate) fn gh_request(words: &[String]) -> Option<Request> {
    if positional(words).first() != Some(&"api") {
        return None;
    }
    let mut method = None;
    let mut fields = Vec::new();
    let mut input = None;
    let mut endpoint = None;
    let mut api = false;
    let mut args = words[1..].iter();
    while let Some(arg) = args.next() {
        let (option, attached) = match arg.split_once('=') {
            Some((option, value)) if arg.starts_with("--") => (option, Some(value.to_owned())),
            _ => (arg.as_str(), None),
        };
        let mut value = || attached.clone().or_else(|| args.next().cloned());
        match option {
            "-X" | "--method" => method = value(),
            "-f" | "-F" | "--field" | "--raw-field" => fields.extend(value()),
            // `--input` with no value, as `xargs` may complete it, reads a body Priory cannot see.
            "--input" => input = Some(value().unwrap_or_default()),
            "-R" | "--repo" | "-H" | "--header" | "-q" | "--jq" | "-t" | "--template"
            | "--hostname" | "-p" | "--preview" | "--cache" => drop(value()),
            // A cluster such as `-iXPUT`: the first letter that takes a value takes the rest.
            _ if !arg.starts_with("--") && arg.len() > 2 && arg.starts_with('-') => {
                let letters = &arg[1..];
                if let Some(at) = letters.find(['X', 'f', 'F', 'H', 'q', 't', 'p']) {
                    let attached = &letters[at + 1..];
                    let value = match attached.is_empty() {
                        true => value(),
                        false => Some(attached.to_owned()),
                    };
                    match &letters[at..=at] {
                        "X" => method = value,
                        "f" | "F" => fields.extend(value),
                        _ => {}
                    }
                }
            }
            _ if arg.starts_with('-') => {}
            _ if !api => api = true,
            _ => endpoint = endpoint.or_else(|| Some(arg.clone())),
        }
    }
    let opaque = input.is_some() || fields.iter().any(|field| field.contains("=@"));
    let writes = match &method {
        Some(method) => !method.eq_ignore_ascii_case("GET"),
        None => opaque || !fields.is_empty(),
    };
    if !writes {
        return None;
    }
    let raw = endpoint.unwrap_or_default();
    let endpoint = raw.split_once("://").map_or(raw.as_str(), |(_, rest)| {
        rest.split_once('/').map_or("", |(_, path)| path)
    });
    let endpoint = endpoint.trim_start_matches('/');
    let endpoint = endpoint.strip_prefix("api/v3/").unwrap_or(endpoint);
    let endpoint = endpoint.split('?').next().unwrap_or_default();
    let endpoint = endpoint.trim_end_matches('/');
    let endpoint = if endpoint == "api/graphql" {
        "graphql"
    } else {
        endpoint
    }
    .to_owned();
    Some(Request {
        method,
        fields,
        opaque,
        input,
        raw,
        endpoint,
    })
}

/// `gh api` that writes. A merge or an approving review is named as such, and so is one whose body
/// Priory cannot read.
pub(super) fn gh_api(words: &[String], git: Git, read: Input) -> Option<&'static str> {
    let request = gh_request(words)?;
    let lowered = guard_input::lowers(&request, read);
    let Request {
        method,
        fields,
        opaque,
        endpoint,
        ..
    } = request;
    let mut parts: Vec<&str> = endpoint.split('/').collect();
    // `repositories/<id>/...` names the same repository as `repos/<owner>/<repo>/...`.
    if parts.first() == Some(&"repositories") && parts.len() > 1 {
        parts.splice(0..1, ["repos", ""]);
    }
    let pull = |tail: &str| {
        matches!(parts.as_slice(), ["repos", _, _, "pulls", number, first, ..]
            if number.parse::<u64>().is_ok() && *first == tail)
    };
    if pull("merge") || matches!(parts.as_slice(), ["repos", _, _, "merges"]) {
        return Some("gh-pr-merge");
    }
    if let ["repos", _, _, "git", "refs", "heads", branch @ ..] = parts.as_slice() {
        let deletes = method
            .as_deref()
            .is_some_and(|m| m.eq_ignore_ascii_case("DELETE"));
        if deletes || fields.iter().any(|field| field == "force=true") {
            return Some("git-push-force");
        }
        if is_default(git, None, &branch.join("/")) {
            return Some("git-push-default");
        }
    }
    let approving = fields.iter().any(|field| field == "event=APPROVE");
    if pull("reviews") && ((opaque && !lowered) || approving) {
        return Some("gh-pr-approve");
    }
    if endpoint == "graphql" {
        // Only the query names the operation; the other fields are its variables.
        let query = fields
            .iter()
            .find_map(|field| field.strip_prefix("query="))
            .unwrap_or_default();
        if (opaque && !lowered) || MERGES.iter().any(|name| query.contains(name)) {
            return Some("gh-pr-merge");
        }
        let approve = approves(query) || fields.iter().any(|field| field.ends_with("=APPROVE"));
        if query.contains("PullRequestReview") && approve {
            return Some("gh-pr-approve");
        }
    }
    Some("gh-api-write")
}

/// The GraphQL mutations that merge a pull request or a branch, or queue one to merge.
pub(crate) const MERGES: [&str; 4] = [
    "mergePullRequest",
    "enablePullRequestAutoMerge",
    "enqueuePullRequest",
    "mergeBranch",
];

/// Whether `text` holds the word `APPROVE`, not `APPROVED`.
pub(crate) fn approves(text: &str) -> bool {
    text.match_indices("APPROVE").any(|(at, word)| {
        !text[at + word.len()..].starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
    })
}

#[cfg(test)]
mod tests {

    use crate::guard::tests::hit;
    use crate::guard::{CommandGuard, Guards};

    #[test]
    fn gh_api_writes_only_with_a_method_or_a_body() {
        assert_eq!(hit("gh api repos/o/r/pulls/12"), None);
        assert_eq!(hit("gh api -X GET repos/o/r/pulls -f state=open"), None);
        assert_eq!(
            hit("gh api -X PUT repos/o/r/pulls/12/merge").as_deref(),
            Some("gh-pr-merge")
        );
        assert_eq!(
            hit("gh api repos/o/r/issues/1/comments -f body=hi").as_deref(),
            Some("gh-api-write")
        );
    }

    #[test]
    fn gh_api_names_a_merge_or_an_approval_by_its_endpoint_and_operation() {
        let cases = [
            (
                "gh api -X PUT /repos/o/r/pulls/12/merge?x=1",
                Some("gh-pr-merge"),
            ),
            ("gh api repos/o/r/pulls/12/merge", None),
            (
                "gh api repos/o/r/pulls/12/reviews -f event=APPROVE",
                Some("gh-pr-approve"),
            ),
            (
                "gh api repos/o/r/pulls/12/reviews/9/events -F event=APPROVE",
                Some("gh-pr-approve"),
            ),
            (
                "gh api repos/o/r/pulls/12/reviews --input review.json",
                Some("gh-pr-approve"),
            ),
            (
                "gh api repos/o/r/pulls/12/reviews -f event=COMMENT -f body=ok",
                Some("gh-api-write"),
            ),
            (
                "gh api /graphql -f query='mutation { submitPullRequestReview(input: {event: APPROVE}) { clientMutationId } }'",
                Some("gh-pr-approve"),
            ),
            (
                "gh api graphql -f query='mutation { enablePullRequestAutoMerge(input: {}) { clientMutationId } }'",
                Some("gh-pr-merge"),
            ),
            ("gh api graphql --input merge.json", Some("gh-pr-merge")),
            ("gh api --input merge.json graphql", Some("gh-pr-merge")),
            (
                "gh api --input review.json repos/o/r/pulls/12/reviews",
                Some("gh-pr-approve"),
            ),
            (
                "gh api graphql -F query=@approve.graphql",
                Some("gh-pr-merge"),
            ),
            (
                "gh api graphql -f query='mutation($e: PullRequestReviewEvent!) { submitPullRequestReview(input: {event: $e}) { clientMutationId } }' -f e=APPROVE",
                Some("gh-pr-approve"),
            ),
            (
                "gh api graphql -f query='mutation($b: String!) { addComment(input: {body: $b}) { clientMutationId } }' -f b='Use mergePullRequest, PullRequestReview APPROVE'",
                Some("gh-api-write"),
            ),
            (
                "gh api graphql -f query='{ search(query: \"review:approved\") { issueCount } }' -f states=APPROVED",
                Some("gh-api-write"),
            ),
            (
                "gh api repos/o/r/issues/1/comments -f body='Use mergePullRequest with event APPROVE'",
                Some("gh-api-write"),
            ),
        ];
        for (command, guard) in cases {
            assert_eq!(hit(command).as_deref(), guard, "{command}");
        }
    }

    #[test]
    fn a_merge_or_an_approving_review_keeps_its_guard_however_it_is_made() {
        let guards = Guards {
            commands: vec![
                CommandGuard {
                    name: "github-write".into(),
                    run: vec!["gh".into(), "pr".into()],
                    flags: Vec::new(),
                },
                CommandGuard {
                    name: "github-api".into(),
                    run: vec!["gh".into(), "api".into()],
                    flags: Vec::new(),
                },
            ],
            tools: vec!["mcp__github__*".into()],
            ..Guards::default()
        };
        let git = |_: Option<&str>, _: &[&str]| None;
        let guard = |tool: &str, command: Option<&str>| {
            guards
                .hits(tool, command, &git, &|_| None)
                .pop()
                .map(|hit| hit.guard)
        };
        let bash = |command: &str| guard("Bash", Some(command));

        assert_eq!(bash("gh pr merge 12").as_deref(), Some("gh-pr-merge"));
        assert_eq!(
            bash("gh pr review 12 --approve").as_deref(),
            Some("gh-pr-approve")
        );
        assert_eq!(bash("gh pr comment 12").as_deref(), Some("github-write"));
        assert_eq!(
            bash("gh api -X PUT repos/o/r/pulls/12/merge").as_deref(),
            Some("gh-pr-merge")
        );
        assert_eq!(
            bash("gh api repos/o/r/pulls/12/reviews -f event=APPROVE").as_deref(),
            Some("gh-pr-approve")
        );
        assert_eq!(
            bash("gh api graphql -f query='mutation { mergePullRequest(input: {}) { clientMutationId } }'")
                .as_deref(),
            Some("gh-pr-merge")
        );
        assert_eq!(
            bash("gh api repos/o/r/issues/1/comments -f body=hi").as_deref(),
            Some("github-api")
        );
        assert_eq!(
            guard("mcp__github__merge_pull_request", None).as_deref(),
            Some("gh-pr-merge")
        );
        assert_eq!(
            guard("mcp__github__add_issue_comment", None).as_deref(),
            Some("mcp__github__*")
        );
        assert_eq!(
            Guards::default()
                .hits("mcp__github__merge_pull_request", None, &git, &|_| None)
                .pop()
                .map(|hit| hit.guard)
                .as_deref(),
            Some("gh-pr-merge")
        );
    }

    #[test]
    fn a_gh_flag_before_the_subcommand_or_an_api_cluster_keeps_the_merge_guard() {
        for command in [
            "gh pr --body view merge 12",
            "gh api -iXPUT repos/o/r/pulls/1/merge",
        ] {
            assert_eq!(hit(command).as_deref(), Some("gh-pr-merge"), "{command}");
        }
    }

    #[test]
    fn gh_api_merges_by_url_merge_endpoint_or_ref_update_keep_their_guard() {
        for (command, guard) in [
            (
                "gh api -X PUT https://api.github.com/repos/o/r/pulls/12/merge",
                "gh-pr-merge",
            ),
            (
                "gh api -X PUT https://ghe.example.com/api/v3/repos/o/r/pulls/12/merge",
                "gh-pr-merge",
            ),
            (
                "gh api repos/o/r/merges -f base=main -f head=priory/7",
                "gh-pr-merge",
            ),
            (
                "gh api https://api.github.com/graphql -f query='mutation{mergePullRequest(input:{}){clientMutationId}}'",
                "gh-pr-merge",
            ),
            (
                "gh api -X PATCH repos/o/r/git/refs/heads/main -f sha=abc",
                "git-push-default",
            ),
            (
                "gh api -X DELETE repos/o/r/git/refs/heads/priory/1",
                "git-push-force",
            ),
            (
                "gh api -X PATCH repos/o/r/git/refs/heads/priory/1 -f sha=abc -F force=true",
                "git-push-force",
            ),
        ] {
            assert_eq!(hit(command).as_deref(), Some(guard), "{command}");
        }
        assert_eq!(
            hit("gh api -X PATCH repos/o/r/git/refs/heads/priory/1 -f sha=abc").as_deref(),
            Some("gh-api-write")
        );
    }
}
