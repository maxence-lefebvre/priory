use super::*;

/// Open pull request 43, a draft or not, as GitHub last updated it at `updated`.
fn drafted(draft: bool, updated: &str) -> serde_json::Value {
    let mut pull = pull(43, false, json!([]), json!([]));
    pull["isDraft"] = json!(draft);
    pull["updatedAt"] = json!(updated);
    pull
}

/// The `draft` of each draft news the intake published, oldest first.
fn drafts(setup: &Setup) -> Vec<serde_json::Value> {
    setup
        .published()
        .into_iter()
        .filter(|stored| stored.message.kind == "github.pull_request.draft_state")
        .map(|stored| stored.message.data["draft"].clone())
        .collect()
}

impl Setup {
    /// Answers the open pull requests with `pull`, logs each `gh` call to `gh.log`, polls once,
    /// and says how many calls that poll made.
    fn poll_drafts(&self, pull: serde_json::Value) -> usize {
        self.answer(&[(OPEN_PULLS, open_pulls(&[pull]))]);
        let gh = self.dir.join("bin/gh");
        let log = self.dir.join("gh.log");
        let script = fs::read_to_string(&gh).unwrap().replacen(
            "#!/bin/sh\n",
            &format!("#!/bin/sh\necho \"$*\" >> '{}'\n", log.display()),
            1,
        );
        fs::write(&gh, script).unwrap();
        let _ = fs::remove_file(&log);
        succeeded(&self.intake());
        fs::read_to_string(&log).unwrap_or_default().lines().count()
    }
}

#[test]
fn a_draft_publishes_on_its_first_poll_then_once_at_each_change_either_way() {
    let setup = Setup::baseline("pr-drafts");

    let calls = [
        setup.poll_drafts(drafted(false, "2999-01-01T00:00:00Z")),
        setup.poll_drafts(drafted(true, "2999-01-01T00:01:00Z")),
        setup.poll_drafts(drafted(true, "2999-01-01T00:02:00Z")),
        setup.poll_drafts(drafted(false, "2999-01-01T00:03:00Z")),
        setup.poll_drafts(drafted(false, "2999-01-01T00:03:00Z")),
        setup.poll_drafts(drafted(true, "2999-01-01T00:04:00Z")),
    ];

    assert_eq!(drafts(&setup), [json!(true), json!(false), json!(true)]);
    assert!(calls.iter().all(|&count| count == calls[0]), "{calls:?}");
    let message = setup
        .published()
        .into_iter()
        .find(|stored| stored.message.kind == "github.pull_request.draft_state")
        .unwrap()
        .message;
    assert_eq!(message.subject.as_deref(), Some("owner/repo#43"));
    assert_eq!(
        [&message.data["head_sha"], &message.data["base_branch"]],
        ["abc123", "main"]
    );
}

#[test]
fn a_pull_request_that_opens_as_a_draft_says_so_on_the_first_poll_of_its_repository() {
    let setup = Setup::new("pr-drafts-baseline", &[]);
    setup.answer(&[(
        OPEN_PULLS,
        open_pulls(&[drafted(true, "2999-01-01T00:00:00Z")]),
    )]);

    succeeded(&setup.intake());
    succeeded(&setup.intake());

    assert_eq!(drafts(&setup), [json!(true)]);
}
