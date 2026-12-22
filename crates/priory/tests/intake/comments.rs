use super::*;

const ISSUE_COMMENTS: &str =
    "repos/owner/repo/issues/comments?sort=created&direction=desc&per_page=100";

/// A conversation comment as `issues/comments` lists it, on issue or pull request `number`.
fn issue_comment(id: u64, number: u64, page: &str, kind: &str) -> serde_json::Value {
    json!({
        "id": id,
        "body": "Also handle the empty case.",
        "html_url": format!("https://github.com/owner/repo/{page}/{number}#issuecomment-{id}"),
        "issue_url": format!("https://api.github.com/repos/owner/repo/issues/{number}"),
        "created_at": "2026-11-17T12:00:00Z",
        "user": { "login": "ana", "type": kind }
    })
}

#[test]
fn a_comment_on_an_issue_and_its_close_publish_once_for_the_issue_and_bots_none() {
    let setup = Setup::baseline("issue-comment-close");
    let mut closed = labeled(102, 42, "agent");
    closed["event"] = json!("closed");
    closed["label"] = json!(null);
    closed["created_at"] = json!("2026-11-17T12:30:00Z");
    let mut after_close = issue_comment(904, 42, "issues", "User");
    after_close["created_at"] = json!("2026-11-17T12:45:00Z");
    setup.answer(&[
        (EVENTS_PATH, json!([closed])),
        (
            ISSUE_COMMENTS,
            json!([
                issue_comment(903, 42, "issues", "Bot"),
                // Pull request comments come with the pull request's own query.
                issue_comment(902, 43, "pull", "User"),
                after_close,
                issue_comment(901, 42, "issues", "User"),
            ]),
        ),
    ]);

    succeeded(&setup.intake());
    succeeded(&setup.intake());

    let published = setup.published();
    // Oldest first with the close, so a comment after the close never arrives before it.
    assert_eq!(
        kinds(&published[1..]),
        [
            "github.issues.comment",
            "github.issues.closed",
            "github.issues.comment"
        ]
    );
    assert_eq!(published[3].message.data["github_id"], 904);
    assert_eq!(
        published[1].message.subject.as_deref(),
        Some("owner/repo#42")
    );
    assert_eq!(
        published[1].message.data,
        json!({
            "repo": "owner/repo",
            "issue": 42,
            "url": "https://github.com/owner/repo/issues/42#issuecomment-901",
            "actor": "ana",
            "body": "Also handle the empty case.",
            "time": "2026-11-17T12:00:00Z",
            "github_id": 901,
            "baseline": false,
            "triggers": []
        })
    );
    assert_eq!(
        published[2].message.data,
        json!({
            "repo": "owner/repo",
            "issue": 42,
            "title": "Fix the thing",
            "url": "https://github.com/owner/repo/issues/42",
            "actor": "sam",
            "time": "2026-11-17T12:30:00Z",
            "github_id": 102,
            "baseline": false,
            "triggers": []
        })
    );
}

#[test]
fn a_comment_and_a_thread_comment_on_a_watched_pull_request_publish_once_and_bots_none() {
    let setup = Setup::baseline("pr-comments");
    let mut open = pull(43, false, json!([]), json!([]));
    open["comments"] = json!({ "nodes": [
        {
            "databaseId": 701,
            "body": "Can you split this?",
            "url": "https://github.com/owner/repo/pull/43#issuecomment-701",
            "createdAt": "2026-11-17T12:00:00Z",
            "author": { "login": "ana", "__typename": "User" }
        },
        {
            "databaseId": 702,
            "body": "Coverage: 80%",
            "url": "https://github.com/owner/repo/pull/43#issuecomment-702",
            "createdAt": "2026-11-17T12:01:00Z",
            "author": { "login": "codecov", "__typename": "Bot" }
        }
    ] });
    setup.answer(&[
        (OPEN_PULLS, open_pulls(&[open])),
        (
            REVIEW_COMMENTS,
            json!([
                review_comment(803, None, "github-actions[bot]", "Bot"),
                review_comment(802, Some(801), "ana", "User"),
                // Pull request 44 is neither open nor named by an event.
                json!({ "pull_request_url": "https://api.github.com/repos/owner/repo/pulls/44" }),
            ]),
        ),
    ]);

    succeeded(&setup.intake());
    succeeded(&setup.intake());

    let published = setup.published();
    assert_eq!(
        kinds(&published[1..]),
        [
            "github.pull_request.comment",
            "github.pull_request_review_comment"
        ]
    );
    assert_eq!(
        published[1].message.data,
        json!({
            "repo": "owner/repo",
            "pull_request": 43,
            "url": "https://github.com/owner/repo/pull/43#issuecomment-701",
            "head_branch": "feature",
            "head_sha": "abc123",
            "base_branch": "main",
            "actor": "ana",
            "open": true,
            "pull_state": "open",
            "body": "Can you split this?",
            "time": "2026-11-17T12:00:00Z",
            "github_id": 701,
            "baseline": false,
            "triggers": []
        })
    );
    assert_eq!(
        published[2].message.data,
        json!({
            "repo": "owner/repo",
            "pull_request": 43,
            "url": "https://github.com/owner/repo/pull/43#discussion_r802",
            "head_branch": "feature",
            "head_sha": "abc123",
            "base_branch": "main",
            "actor": "ana",
            "open": true,
            "pull_state": "open",
            "body": "Rename this.\nIt reads better.",
            "path": "src/lib.rs",
            "line": 12,
            "thread": 801,
            "time": "2026-11-17T12:10:00Z",
            "github_id": 802,
            "baseline": false,
            "triggers": []
        })
    );
}

#[test]
fn comments_on_a_pull_request_merged_before_the_poll_publish_with_its_state() {
    let setup = Setup::baseline("pr-merged-comments");
    let mut merged = pull(43, true, json!([]), json!([]));
    merged["comments"] = json!({ "nodes": [{
        "databaseId": 904,
        "body": "Thanks, one more thing.",
        "url": "https://github.com/owner/repo/pull/43#issuecomment-904",
        "createdAt": "2026-11-17T12:12:00Z",
        "author": { "login": "ana", "__typename": "User" },
        "authorAssociation": "MEMBER"
    }] });
    let member = |mut comment: serde_json::Value| {
        comment["author_association"] = json!("MEMBER");
        comment
    };
    let mut later = member(review_comment(803, Some(802), "ana", "User"));
    later["created_at"] = json!("2026-11-17T12:11:00Z");
    // The close was published by an earlier poll: no event of this one names pull request 43.
    setup.answer(&[
        (PULLS, pulls(&[merged])),
        (
            REVIEW_COMMENTS,
            json!([later, member(review_comment(802, None, "ana", "User"))]),
        ),
        (
            ISSUE_COMMENTS,
            json!([member(issue_comment(904, 43, "pull", "User"))]),
        ),
    ]);

    succeeded(&setup.intake_at("2026-11-18T12:00:00Z"));

    let published = setup.published();
    assert_eq!(
        kinds(&published[1..]),
        [
            "github.pull_request_review_comment",
            "github.pull_request_review_comment",
            "github.pull_request.comment"
        ]
    );
    for stored in &published[1..] {
        let data = &stored.message.data;
        assert_eq!(
            [&data["open"], &data["pull_state"]],
            [&json!(false), &json!("merged")]
        );
    }
}

#[test]
fn old_or_outsiders_comments_on_a_closed_pull_request_publish_nothing_and_query_nothing() {
    let setup = Setup::baseline("pr-merged-old-comments");
    let mut merged = pull(43, true, json!([]), json!([]));
    merged["comments"] = json!({ "nodes": [{
        "databaseId": 904,
        "body": "Thanks!",
        "url": "https://github.com/owner/repo/pull/43#issuecomment-904",
        "createdAt": "2026-11-17T12:00:00Z",
        "author": { "login": "ana", "__typename": "User" },
        "authorAssociation": "MEMBER"
    }] });
    let mut old = review_comment(802, None, "ana", "User");
    old["author_association"] = json!("MEMBER");
    let mut outsider = issue_comment(905, 43, "pull", "User");
    outsider["created_at"] = json!("2026-11-25T11:00:00Z");
    outsider["author_association"] = json!("NONE");
    setup.answer(&[
        (PULLS, pulls(&[merged])),
        (REVIEW_COMMENTS, json!([old])),
        (ISSUE_COMMENTS, json!([outsider])),
    ]);
    setup.count("graphql -f", 0, "");

    // 8 days after the member's comment, 1 day after the outsider's.
    succeeded(&setup.intake_at("2026-11-25T12:00:00Z"));

    assert_eq!(setup.calls("graphql -f"), 0);
    assert_eq!(kinds(&setup.published()[1..]), [] as [&str; 0]);
}

#[test]
fn a_private_members_comment_on_a_merged_pull_request_reaches_its_task() {
    let setup = Setup::baseline("pr-merged-private-member");
    pr_trigger(
        &setup,
        "my-prs",
        "on = \"pull_request.comment\"\nclosed = true\nfilter = { author = \"sam\" }\n",
    );
    let mut merged = pull(43, true, json!([]), json!([]));
    merged["author"] = json!({ "login": "sam" });
    // A member whose membership is private shows as a contributor to an App's token.
    merged["comments"] = json!({ "nodes": [pull_comment(904, "wes", "User", "CONTRIBUTOR")] });
    let mut comment = issue_comment(904, 43, "pull", "User");
    comment["user"]["login"] = json!("wes");
    comment["author_association"] = json!("CONTRIBUTOR");
    setup.answer(&[
        ("user", json!({ "login": "sam" })),
        (PULLS, pulls(&[merged])),
        (ISSUE_COMMENTS, json!([comment])),
        (
            &format!("{PERMISSION}/wes/permission"),
            json!({ "permission": "write", "role_name": "write" }),
        ),
    ]);
    setup.count(&format!("{PERMISSION}/wes/permission"), 0, "");

    // 1 day after the comment.
    succeeded(&setup.intake_at("2026-11-18T12:00:00Z"));

    let published = setup.published();
    let comment = published
        .iter()
        .find(|stored| stored.message.data["github_id"] == 904)
        .expect("the comment on the merged pull request publishes");
    let data = &comment.message.data;
    assert_eq!(
        [&data["pull_state"], &data["write_access"]],
        [&json!("merged"), &json!(true)]
    );
    let task = ("my-prs".to_owned(), "github:owner/repo#43".to_owned());
    assert_eq!(requests(&setup), [task]);
    // The poll's filter and the comment share one lookup.
    assert_eq!(setup.calls(&format!("{PERMISSION}/wes/permission")), 1);
}

#[test]
fn a_review_with_no_comment_on_a_watched_closed_pull_request_publishes() {
    let setup = Setup::baseline("pr-closed-review");
    let mut closed = pull(43, false, json!([]), json!([]));
    closed["state"] = json!("CLOSED");
    closed["reviews"] = json!({ "nodes": [{
        "databaseId": 601,
        "state": "COMMENTED",
        "body": "",
        "submittedAt": "2026-11-17T12:20:00Z",
        "url": "https://github.com/owner/repo/pull/43#pullrequestreview-601",
        "author": { "login": "ana", "__typename": "User" },
        "authorAssociation": "MEMBER"
    }] });
    setup.answer(&[(PULLS, pulls(&[closed]))]);
    // A task that owned pull request 43 is done since its close, so its runner watches it last.
    let watch = Message::new(
        "priory.watch.posted",
        json!({
            "runner": "desktop",
            "watches": [{ "resource": "github:owner/repo#43", "since": "2026-11-17T10:00:00Z", "rank": 3 }]
        }),
    )
    .subject("desktop");
    Bus::open(&setup.dir.join("bus.db"))
        .unwrap()
        .publish("factory.intake", &watch)
        .unwrap();

    let mut poll = setup.command();
    poll.env_remove("PRIORY_DB")
        .env("PRIORY_NOW", "2026-11-18T12:00:00Z");
    succeeded(&poll.output().unwrap());

    let reviews: Vec<_> = setup
        .published()
        .into_iter()
        .filter(|stored| stored.message.kind == "github.pull_request_review.submitted")
        .map(|stored| stored.message.data)
        .collect();
    assert_eq!(reviews.len(), 1, "{reviews:?}");
    assert_eq!(
        [&reviews[0]["state"], &reviews[0]["pull_state"]],
        [&json!("commented"), &json!("closed")]
    );
}

/// A conversation comment as the pull request query lists it.
fn pull_comment(id: u64, login: &str, kind: &str, association: &str) -> serde_json::Value {
    json!({
        "databaseId": id,
        "body": "Why this name?",
        "url": format!("https://github.com/owner/repo/pull/43#issuecomment-{id}"),
        "createdAt": "2026-11-17T12:00:00Z",
        "author": { "login": login, "__typename": kind },
        "authorAssociation": association
    })
}

/// A comment by `sam`, the login `gh` runs as, that holds the agent comment marker.
fn agent_comment(id: u64) -> serde_json::Value {
    let mut comment = pull_comment(id, "sam", "User", "OWNER");
    comment["body"] = json!("Fixed in abc123.\n\n<!-- agent-comment -->");
    comment
}

#[test]
fn a_comment_trigger_requests_a_task_for_a_comment_on_its_author_s_pull_request() {
    let setup = Setup::baseline("pr-comment-trigger");
    pr_trigger(
        &setup,
        "my-prs",
        "on = \"pull_request.comment\"\nfilter = { author = \"sam\" }\n",
    );
    pr_trigger(
        &setup,
        "my-threads",
        "on = \"pull_request_review_comment\"\nfilter = { author = \"sam\" }\n",
    );
    let mut mine = pull(43, false, json!([]), json!([]));
    mine["author"] = json!({ "login": "sam" });
    mine["comments"] = json!({ "nodes": [
        pull_comment(701, "ana", "User", "MEMBER"),
        // Someone without write access starts nothing.
        pull_comment(703, "mallory", "User", "NONE"),
        // The login `gh` runs as, which agents post as too, starts nothing with the marker.
        agent_comment(705),
        // Without it, the comment is the person's.
        pull_comment(706, "sam", "User", "OWNER"),
    ] });
    let mut theirs = pull(44, false, json!([]), json!([]));
    theirs["author"] = json!({ "login": "dev" });
    let mut other = pull_comment(702, "ana", "User", "MEMBER");
    other["url"] = json!("https://github.com/owner/repo/pull/44#issuecomment-702");
    theirs["comments"] = json!({ "nodes": [other] });
    // A comment on a merged pull request starts nothing.
    let mut merged = pull(45, true, json!([]), json!([]));
    merged["author"] = json!({ "login": "sam" });
    let mut late = pull_comment(704, "ana", "User", "MEMBER");
    late["url"] = json!("https://github.com/owner/repo/pull/45#issuecomment-704");
    merged["comments"] = json!({ "nodes": [late] });
    setup.answer(&[
        ("user", json!({ "login": "sam" })),
        (OPEN_PULLS, open_pulls(&[mine, theirs, merged])),
        (
            REVIEW_COMMENTS,
            json!([review_comment(802, None, "ana", "User")]),
        ),
    ]);

    succeeded(&setup.intake());

    assert_eq!(
        requests(&setup),
        [
            ("my-prs".to_owned(), "github:owner/repo#43".to_owned()),
            ("my-prs".to_owned(), "github:owner/repo#43".to_owned()),
            ("my-threads".to_owned(), "github:owner/repo#43".to_owned()),
        ]
    );
    let comment = setup
        .published()
        .into_iter()
        .find(|stored| stored.message.data["github_id"] == 701)
        .unwrap();
    assert_eq!(comment.message.data["author"], "sam");
    let own = setup
        .published()
        .into_iter()
        .find(|stored| stored.message.data["github_id"] == 705)
        .unwrap();
    assert_eq!(own.message.data["own"], true);
    assert_eq!(own.message.data["agent"], true);
    assert_eq!(own.message.data["triggers"], json!([]));
    let person = setup
        .published()
        .into_iter()
        .find(|stored| stored.message.data["github_id"] == 706)
        .unwrap();
    assert_eq!(person.message.data["own"], true);
    assert_eq!(person.message.data["agent"], false);
    let ana = setup
        .published()
        .into_iter()
        .find(|stored| stored.message.data["github_id"] == 701)
        .unwrap();
    assert_eq!(ana.message.data["agent"], false);
}

#[test]
fn github_login_marks_an_agent_comment_own_when_gh_reads_as_another_login() {
    let setup = Setup::baseline("github-login");
    write(
        &setup.dir.join("factory/factory.toml"),
        "name = \"demo\"\n\n[intake]\ngithub_login = \"sam\"\n",
    );
    pr_trigger(
        &setup,
        "my-prs",
        "on = \"pull_request.comment\"\nfilter = { author = \"sam\" }\n",
    );
    let mut mine = pull(43, false, json!([]), json!([]));
    mine["author"] = json!({ "login": "sam" });
    mine["comments"] = json!({ "nodes": [agent_comment(705)] });
    // A GitHub App installation token reads as its bot, not as the login the runners post as.
    setup.answer(&[
        ("user", json!({ "login": "priory-intake[bot]" })),
        (OPEN_PULLS, open_pulls(&[mine])),
    ]);

    succeeded(&setup.intake());

    let own = setup
        .published()
        .into_iter()
        .find(|stored| stored.message.data["github_id"] == 705)
        .unwrap();
    assert_eq!(own.message.data["own"], true);
    assert_eq!(own.message.data["agent"], true);
    assert_eq!(own.message.data["triggers"], json!([]));
    assert!(requests(&setup).is_empty());
}

#[test]
fn a_bot_review_starts_a_task_only_when_the_commenter_filter_names_the_bot() {
    let setup = Setup::baseline("pr-bot-review");
    pr_trigger(
        &setup,
        "my-reviews",
        "on = \"pull_request_review.submitted\"\nfilter = { author = \"sam\" }\n",
    );
    pr_trigger(
        &setup,
        "bot-reviews",
        "on = \"pull_request_review.submitted\"\nfilter = { author = \"sam\", commenter = \"acme-bot\" }\n",
    );
    let review = |id: u64, login: &str, kind: &str| {
        json!({
            "databaseId": id,
            "state": "COMMENTED",
            "body": "Looks risky.",
            "submittedAt": "2026-11-17T12:00:00Z",
            "url": format!("https://github.com/owner/repo/pull/43#pullrequestreview-{id}"),
            "commit": { "oid": "abc123" },
            "author": { "login": login, "__typename": kind },
            "authorAssociation": "MEMBER"
        })
    };
    let mut mine = pull(
        43,
        false,
        json!([review(501, "acme-bot", "Bot"), review(502, "ana", "User")]),
        json!([]),
    );
    mine["author"] = json!({ "login": "sam" });
    setup.answer(&[(OPEN_PULLS, open_pulls(&[mine]))]);

    succeeded(&setup.intake());

    assert_eq!(
        requests(&setup),
        [
            ("bot-reviews".to_owned(), "github:owner/repo#43".to_owned()),
            ("my-reviews".to_owned(), "github:owner/repo#43".to_owned()),
        ]
    );
    let bot = setup
        .published()
        .into_iter()
        .find(|stored| stored.message.data["github_id"] == 501)
        .unwrap();
    assert_eq!(bot.message.data["bot"], true);
    assert_eq!(bot.message.data["triggers"], json!(["bot-reviews"]));
}

const PERMISSION: &str = "repos/owner/repo/collaborators";

#[test]
fn a_commenter_outside_the_three_associations_starts_a_task_only_with_write_permission() {
    let setup = Setup::baseline("pr-comment-permission");
    pr_trigger(
        &setup,
        "my-prs",
        "on = \"pull_request.comment\"\nfilter = { author = \"sam\" }\n",
    );
    let mut mine = pull(43, false, json!([]), json!([]));
    mine["author"] = json!({ "login": "sam" });
    mine["comments"] = json!({ "nodes": [
        // A member whose membership is private shows as a contributor to an App's token.
        pull_comment(711, "wes", "User", "CONTRIBUTOR"),
        pull_comment(712, "rae", "User", "CONTRIBUTOR"),
        pull_comment(713, "wes", "User", "NONE"),
        pull_comment(714, "fay", "User", "NONE"),
    ] });
    setup.answer(&[
        ("user", json!({ "login": "sam" })),
        (OPEN_PULLS, open_pulls(&[mine])),
        (
            &format!("{PERMISSION}/wes/permission"),
            json!({ "permission": "write", "role_name": "maintain" }),
        ),
        (
            &format!("{PERMISSION}/rae/permission"),
            json!({ "permission": "read", "role_name": "triage" }),
        ),
    ]);
    setup.count(&format!("{PERMISSION}/wes/permission"), 0, "");
    setup.count(
        &format!("{PERMISSION}/fay/permission"),
        1,
        "gh: Not Found (HTTP 404)",
    );

    let output = setup.intake();
    succeeded(&output);

    let task = ("my-prs".to_owned(), "github:owner/repo#43".to_owned());
    assert_eq!(requests(&setup), [task.clone(), task]);
    let write_access = |id: u64| {
        let mut published = setup
            .published()
            .into_iter()
            .map(|stored| stored.message.data);
        let comment = published.find(|data| data["github_id"] == id).unwrap();
        (comment["write_access"].clone(), comment["triggers"].clone())
    };
    assert_eq!(write_access(711), (json!(true), json!(["my-prs"])));
    assert_eq!(write_access(712), (json!(false), json!([])));
    assert_eq!(write_access(713), (json!(true), json!(["my-prs"])));
    assert_eq!(write_access(714), (json!(false), json!([])));
    // One lookup answers both of wes's comments.
    assert_eq!(setup.calls(&format!("{PERMISSION}/wes/permission")), 1);
    assert_eq!(setup.calls(&format!("{PERMISSION}/fay/permission")), 1);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("permission of fay on owner/repo: gh api repos/owner/repo/collaborators/fay/permission failed: gh: Not Found (HTTP 404)"),
        "{stderr}"
    );
}
