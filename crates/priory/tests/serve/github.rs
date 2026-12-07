use super::*;

/// A GitHub `issues` delivery: issue 42 of `owner/repo` labeled `label`.
fn issue_labeled(label: &str) -> String {
    json!({
        "action": "labeled",
        "issue": {
            "id": 9042,
            "number": 42,
            "title": "Fix the thing",
            "html_url": "https://github.com/owner/repo/issues/42",
            "user": { "login": "sam" },
            "created_at": "2026-11-17T09:00:00Z",
            "updated_at": "2026-11-17T10:00:00Z"
        },
        "label": { "id": 1, "name": label, "color": "ededed" },
        "repository": { "id": 1, "full_name": "owner/repo" },
        "sender": { "login": "sam" }
    })
    .to_string()
}

/// POSTs `body` to `/hooks/github` as GitHub would, with `signature` when given.
fn deliver(
    address: &str,
    event: &str,
    delivery: &str,
    signature: Option<&str>,
    body: &str,
) -> (u16, String) {
    let signature = signature.map_or(String::new(), |signature| {
        format!("X-Hub-Signature-256: {signature}\r\n")
    });
    raw(
        address,
        &format!(
            "POST /hooks/github HTTP/1.1\r\nHost: {address}\r\nUser-Agent: GitHub-Hookshot/044aadd\r\n\
             Content-Type: application/json\r\nX-GitHub-Event: {event}\r\nX-GitHub-Delivery: {delivery}\r\n\
             {signature}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        ),
    )
}

#[test]
fn a_signed_issues_labeled_delivery_creates_the_task_a_poll_would() {
    let mut setup = Setup::hooks("hook-labeled");
    let address = setup.start(&["serve", &setup.factory()]);
    let body = issue_labeled("agent");

    let (status, reply) = deliver(
        &address,
        "issues",
        "72d3162e-cc78-11e3-81ab-4c9367dc0958",
        Some(&sign(&setup.secret, body.as_bytes())),
        &body,
    );

    assert_eq!(status, 202, "{reply}");
    let published = setup.published();
    let kinds: Vec<_> = published.iter().map(|m| m.kind.as_str()).collect();
    assert_eq!(kinds, ["github.issues.labeled", "factory.task.requested"]);
    assert_eq!(published[0].subject.as_deref(), Some("owner/repo#42"));
    assert_eq!(
        published[0].data,
        json!({
            "repo": "owner/repo",
            "issue": 42,
            "title": "Fix the thing",
            "url": "https://github.com/owner/repo/issues/42",
            "label": "agent",
            "actor": "sam",
            "time": "2026-11-17T10:00:00Z",
            "github_id": null,
            "delivery": "72d3162e-cc78-11e3-81ab-4c9367dc0958",
            "baseline": false,
            "triggers": ["agent-label"]
        })
    );
    succeeded(&setup.priory(&["daemon", &setup.factory(), "--once"]));
    let tasks = &json_of(&setup, "tasks")["tasks"];
    assert_eq!(tasks.as_array().unwrap().len(), 1);
    assert_eq!(tasks[0]["key"], "github:owner/repo#42");
    assert_eq!(tasks[0]["workflow"], "implement");
    assert_eq!(tasks[0]["band"], "today");
}

#[test]
fn a_wrong_missing_or_other_body_signature_gets_401_and_publishes_nothing() {
    let mut setup = Setup::hooks("hook-unsigned");
    let address = setup.start(&["serve", &setup.factory()]);
    let body = issue_labeled("agent");
    let other = issue_labeled("bug");
    let signatures = [
        Some(sign("not-the-secret", body.as_bytes())),
        None,
        Some(sign(&setup.secret, other.as_bytes())),
        Some("sha256=zz".to_owned()),
        Some(sign(&setup.secret, body.as_bytes()).replace("sha256=", "sha1=")),
    ];

    for signature in &signatures {
        let (status, reply) = deliver(&address, "issues", "d-1", signature.as_deref(), &body);

        assert_eq!(status, 401, "{signature:?}");
        assert_eq!(
            reply,
            r#"{"error":"X-Hub-Signature-256 is missing or does not match the body"}"#
        );
    }
    assert!(setup.published().is_empty());
}

#[test]
fn a_body_over_1_mib_gets_413_before_it_is_read() {
    let mut setup = Setup::hooks("hook-oversize");
    let address = setup.start(&["serve", &setup.factory()]);
    let length = 1024 * 1024 + 1;

    // Only the head goes out: the reply must come without the body.
    let (status, reply) = raw(
        &address,
        &format!(
            "POST /hooks/github HTTP/1.1\r\nHost: {address}\r\nX-GitHub-Event: issues\r\n\
             X-GitHub-Delivery: d-1\r\nX-Hub-Signature-256: sha256=00\r\nContent-Length: {length}\r\n\r\n"
        ),
    );

    assert_eq!(status, 413);
    assert_eq!(reply, r#"{"error":"the body is over 1 MiB"}"#);
    let (status, _) = raw(
        &address,
        &format!(
            "POST /hooks/github HTTP/1.1\r\nHost: {address}\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n\r\n"
        ),
    );
    assert_eq!(status, 411);
    assert!(setup.published().is_empty());
}

#[test]
fn a_replayed_delivery_publishes_nothing_even_under_a_new_delivery_id() {
    let mut setup = Setup::hooks("hook-replay");
    let address = setup.start(&["serve", &setup.factory()]);
    let body = issue_labeled("agent");
    let signature = sign(&setup.secret, body.as_bytes());
    let (status, _) = deliver(&address, "issues", "d-1", Some(&signature), &body);
    assert_eq!(status, 202);
    let first = setup.published();

    for delivery in ["d-1", "d-forged"] {
        let (status, reply) = deliver(&address, "issues", delivery, Some(&signature), &body);

        assert_eq!(status, 202, "{reply}");
    }
    assert_eq!(setup.published(), first);
}

/// GitHub's issue event `id`: issue 42 labeled `agent` at the time `issue_labeled` reports.
fn polled_label(id: u64, number: u64, label: &str) -> Value {
    json!({
        "id": id,
        "event": "labeled",
        "created_at": "2026-11-17T10:00:00Z",
        "actor": { "login": "sam" },
        "label": { "name": label, "color": "ededed" },
        "issue": {
            "id": 9000 + number,
            "number": number,
            "title": "Fix the thing",
            "html_url": format!("https://github.com/owner/repo/issues/{number}"),
            "user": { "login": "sam" },
            "created_at": "2026-11-17T09:00:00Z"
        }
    })
}

#[test]
fn a_webhook_then_a_poll_of_the_same_label_create_one_task() {
    let mut setup = Setup::hooks("hook-then-poll");
    setup.poll(json!([polled_label(100, 41, "bug")]));
    let mut expected = setup.kinds();
    let address = setup.start(&["serve", &setup.factory()]);
    let body = issue_labeled("agent");
    let signature = sign(&setup.secret, body.as_bytes());
    assert_eq!(
        deliver(&address, "issues", "d-1", Some(&signature), &body).0,
        202
    );
    expected.extend([
        "github.issues.labeled".into(),
        "factory.task.requested".into(),
    ]);

    setup.poll(json!([
        polled_label(101, 42, "agent"),
        polled_label(100, 41, "bug")
    ]));

    // The skipped copy moves the stream, so the poll stores its position.
    expected.push("factory.intake.baseline".into());
    assert_eq!(setup.kinds(), expected);
    succeeded(&setup.priory(&["daemon", &setup.factory(), "--once"]));
    assert_eq!(
        json_of(&setup, "tasks")["tasks"].as_array().unwrap().len(),
        1
    );
}

#[test]
fn a_restart_past_the_lookback_publishes_no_change_a_webhook_reported() {
    let mut setup = Setup::hooks("hook-restart-lookback");
    setup.poll(json!([polled_label(100, 41, "bug")]));
    let address = setup.start(&["serve", &setup.factory()]);
    let body = issue_labeled("agent");
    let signature = sign(&setup.secret, body.as_bytes());
    assert_eq!(
        deliver(&address, "issues", "d-1", Some(&signature), &body).0,
        202
    );
    let events = json!([polled_label(101, 42, "agent"), polled_label(100, 41, "bug")]);
    setup.poll(events.clone());
    let before = setup.kinds();
    let bus = rusqlite::Connection::open(setup.dir.join("bus.db")).unwrap();
    // Older than the 7 days the duplicate check reads back.
    bus.execute("UPDATE messages SET published = '2026-01-01T00:00:00Z'", [])
        .unwrap();
    drop(bus);

    setup.poll(events);

    assert_eq!(setup.kinds(), before);
    let labeled = before
        .iter()
        .filter(|kind| *kind == "github.issues.labeled")
        .count();
    assert_eq!(labeled, 2, "#41 from the baseline and #42 from the webhook");
    let mut assigned = polled_label(102, 42, "agent");
    assigned["event"] = json!("assigned");

    setup.poll(json!([
        assigned,
        polled_label(101, 42, "agent"),
        polled_label(100, 41, "bug")
    ]));

    assert_eq!(setup.kinds(), before, "a dropped kind stores no position");
}

#[test]
fn a_poll_then_a_webhook_of_the_same_label_create_one_task() {
    let mut setup = Setup::hooks("poll-then-hook");
    setup.poll(json!([polled_label(100, 41, "bug")]));
    setup.poll(json!([
        polled_label(101, 42, "agent"),
        polled_label(100, 41, "bug")
    ]));
    let before = setup.published();
    let address = setup.start(&["serve", &setup.factory()]);
    let body = issue_labeled("agent");
    let signature = sign(&setup.secret, body.as_bytes());

    let (status, reply) = deliver(&address, "issues", "d-1", Some(&signature), &body);

    assert_eq!(status, 202);
    assert_eq!(reply, r#"{"outcome":"dropped"}"#);
    assert_eq!(setup.published(), before);
}

#[test]
fn unknown_events_check_runs_and_other_repositories_get_202_and_publish_nothing() {
    let mut setup = Setup::hooks("hook-dropped");
    let address = setup.start(&["serve", &setup.factory()]);
    let mut other_repo: Value = serde_json::from_str(&issue_labeled("agent")).unwrap();
    other_repo["repository"]["full_name"] = json!("someone/else");
    let mut unlabeled: Value = serde_json::from_str(&issue_labeled("agent")).unwrap();
    unlabeled["action"] = json!("unlabeled");
    let check_run = json!({
        "action": "completed",
        "check_run": { "id": 7, "name": "test", "conclusion": "success", "pull_requests": [] },
        "repository": { "full_name": "owner/repo" }
    });
    let ping = json!({ "zen": "Keep it logically awesome.", "hook_id": 1 });
    let deliveries = [
        ("ping", ping),
        ("check_run", check_run),
        ("issues", unlabeled),
        ("issues", other_repo),
    ];

    for (event, body) in deliveries {
        let body = body.to_string();
        let signature = sign(&setup.secret, body.as_bytes());
        let (status, reply) = deliver(&address, event, "d-1", Some(&signature), &body);

        assert_eq!(status, 202, "{event}: {reply}");
        assert_eq!(reply, r#"{"outcome":"dropped"}"#, "{event}");
    }
    assert!(setup.published().is_empty());
}

#[test]
fn issue_pull_request_and_review_deliveries_publish_their_poll_types() {
    let mut setup = Setup::hooks("hook-types");
    let address = setup.start(&["serve", &setup.factory()]);
    let repository = json!({ "full_name": "owner/repo" });
    let sender = json!({ "login": "ana" });
    let mut opened: Value = serde_json::from_str(&issue_labeled("agent")).unwrap();
    opened["action"] = json!("opened");
    let deliveries = [
        ("issues", opened),
        (
            "pull_request",
            json!({ "action": "opened", "pull_request": pull(), "repository": repository, "sender": sender }),
        ),
        (
            "pull_request",
            json!({ "action": "labeled", "label": { "name": "agent" }, "pull_request": pull(), "repository": repository, "sender": sender }),
        ),
        (
            "pull_request",
            json!({ "action": "closed", "pull_request": pull(), "repository": repository, "sender": sender }),
        ),
        (
            "pull_request_review",
            json!({
                "action": "submitted",
                "review": {
                    "id": 2561579718u64,
                    "state": "approved",
                    "body": "Looks good.",
                    "html_url": "https://github.com/owner/repo/pull/43#pullrequestreview-2561579718",
                    "user": { "login": "ana" },
                    "commit_id": "fff000",
                    "submitted_at": "2026-11-17T10:30:00Z"
                },
                "pull_request": pull(),
                "repository": repository,
                "sender": sender
            }),
        ),
    ];

    for (event, body) in deliveries {
        let body = body.to_string();
        let signature = sign(&setup.secret, body.as_bytes());
        let (status, reply) = deliver(&address, event, "d-2", Some(&signature), &body);
        assert_eq!(status, 202, "{event}: {reply}");
    }

    let published = setup.published();
    assert_eq!(
        setup.kinds(),
        [
            "github.issues.opened",
            "github.pull_request.opened",
            "github.pull_request.labeled",
            "github.pull_request.closed",
            "github.pull_request_review.submitted"
        ]
    );
    assert_eq!(published[3].data["merged"], true);
    assert_eq!(
        (
            &published[3].data["merge_commit"],
            &published[3].data["body"]
        ),
        (&json!("def456"), &json!("Reverts owner/repo#7"))
    );
    assert_eq!(published[3].time.to_string(), "2026-11-17T11:00:00Z");
    let review = &published[4];
    assert_eq!(review.subject.as_deref(), Some("owner/repo#43"));
    assert_eq!(
        review.data,
        json!({
            "repo": "owner/repo",
            "pull_request": 43,
            "url": "https://github.com/owner/repo/pull/43#pullrequestreview-2561579718",
            "head_branch": "priory/3",
            "head_sha": "abc123",
            "base_branch": "main",
            "state": "approved",
            "body": "Looks good.",
            "commit": "fff000",
            "actor": "ana",
            "author": "sam",
            "open": false,
            "pull_state": "merged",
            "time": "2026-11-17T10:30:00Z",
            "github_id": 2561579718u64,
            "delivery": "d-2",
            "baseline": false,
            "triggers": []
        })
    );
}

#[test]
fn a_comment_a_poll_published_publishes_nothing_more_from_its_webhook() {
    let mut setup = Setup::hooks("hook-comments");
    let address = setup.start(&["serve", &setup.factory()]);
    let comment = json!({
        "id": 701,
        "body": "Can you split this?",
        "html_url": "https://github.com/owner/repo/pull/43#issuecomment-701",
        "created_at": "2026-11-17T12:00:00Z",
        "user": { "login": "ana", "type": "User" }
    });
    let thread = json!({
        "id": 802,
        "body": "Rename this.",
        "html_url": "https://github.com/owner/repo/pull/43#discussion_r802",
        "created_at": "2026-11-17T12:10:00Z",
        "path": "src/lib.rs",
        "line": 12,
        "in_reply_to_id": 801,
        "pull_request_url": "https://api.github.com/repos/owner/repo/pulls/43",
        "user": { "login": "ana", "type": "User" }
    });
    let open = json!({ "data": { "repository": { "pullRequests": { "nodes": [{
        "number": 43,
        "headRefName": "priory/3",
        "headRefOid": "abc123",
        "baseRefName": "main",
        "merged": false,
        "state": "OPEN",
        "updatedAt": "2999-01-01T00:00:00Z",
        "reviews": { "nodes": [] },
        "comments": { "nodes": [{
            "databaseId": 701,
            "body": "Can you split this?",
            "url": "https://github.com/owner/repo/pull/43#issuecomment-701",
            "createdAt": "2026-11-17T12:00:00Z",
            "author": { "login": "ana", "__typename": "User" }
        }] },
        "commits": { "nodes": [] }
    }] } } } });
    setup.poll_answering(&[
        ("graphql -F", open),
        (
            "repos/owner/repo/pulls/comments?sort=created&direction=desc&per_page=100",
            json!([thread]),
        ),
    ]);
    let polled = setup.published();
    let repository = json!({ "full_name": "owner/repo" });
    let mut issue: Value = serde_json::from_str(&issue_labeled("agent")).unwrap();
    issue["issue"]["number"] = json!(43);
    issue["issue"]["pull_request"] =
        json!({ "url": "https://api.github.com/repos/owner/repo/pulls/43" });
    let deliveries = [
        (
            "issue_comment",
            json!({ "action": "created", "issue": issue["issue"], "comment": comment, "repository": repository }),
        ),
        (
            "pull_request_review_comment",
            json!({ "action": "created", "pull_request": pull(), "comment": thread, "repository": repository }),
        ),
    ];

    for (event, body) in deliveries {
        let body = body.to_string();
        let signature = sign(&setup.secret, body.as_bytes());
        let (status, reply) = deliver(&address, event, "d-9", Some(&signature), &body);
        assert_eq!(status, 202, "{event}: {reply}");
        assert_eq!(reply, r#"{"outcome":"published"}"#, "{event}");
    }

    let kinds: Vec<_> = polled.iter().map(|m| m.kind.as_str()).collect();
    assert!(kinds.contains(&"github.pull_request.comment"), "{kinds:?}");
    assert!(
        kinds.contains(&"github.pull_request_review_comment"),
        "{kinds:?}"
    );
    assert_eq!(setup.published(), polled);
}

#[test]
fn a_failed_gh_api_user_is_asked_again_on_the_next_delivery() {
    let mut setup = Setup::hooks("hook-viewer");
    let address = setup.start(&["serve", &setup.factory()]);
    let review = |id: u64| {
        json!({
            "action": "submitted",
            "review": {
                "id": id,
                "state": "commented",
                "body": "One thing.",
                "html_url": format!("https://github.com/owner/repo/pull/43#pullrequestreview-{id}"),
                "user": { "login": "ana" },
                "commit_id": "fff000",
                "submitted_at": "2026-11-17T10:30:00Z"
            },
            "pull_request": pull(),
            "repository": { "full_name": "owner/repo" },
            "sender": { "login": "ana" }
        })
        .to_string()
    };
    let send = |body: String| {
        let signature = sign(&setup.secret, body.as_bytes());
        let (status, reply) = deliver(
            &address,
            "pull_request_review",
            "d-3",
            Some(&signature),
            &body,
        );
        assert_eq!(status, 202, "{reply}");
    };

    send(review(1));
    fs::write(setup.dir.join("fake/gh-user"), "sam").unwrap();
    send(review(2));

    let owns: Vec<_> = setup
        .published()
        .iter()
        .map(|m| m.data["own"].clone())
        .collect();
    assert_eq!(owns, [Value::Null, json!(false)]);
}

/// A `pull_request_review` delivery by `sam`, the login `gh` runs as.
fn own_review(id: u64, body: &str) -> String {
    json!({
        "action": "submitted",
        "review": {
            "id": id,
            "state": "commented",
            "body": body,
            "html_url": format!("https://github.com/owner/repo/pull/43#pullrequestreview-{id}"),
            "user": { "login": "sam", "type": "User" },
            "author_association": "OWNER",
            "commit_id": "fff000",
            "submitted_at": "2026-11-17T10:30:00Z"
        },
        "pull_request": { "number": 43, "state": "open", "user": { "login": "sam" } },
        "repository": { "full_name": "owner/repo" },
        "sender": { "login": "sam" }
    })
    .to_string()
}

#[test]
fn a_delivered_empty_review_counts_as_its_thread_comments() {
    let mut setup = Setup::hooks("hook-wrapper");
    fs::write(
        setup.dir.join("factory/triggers/my-reviews.toml"),
        "source = \"github\"\nrepo = \"owner/repo\"\non = \"pull_request_review.submitted\"\nfilter = { author = \"sam\", commenter = \"sam\" }\nworkflow = \"implement\"\nkey = \"pull_request.number\"\n",
    )
    .unwrap();
    fs::write(setup.dir.join("fake/gh-user"), "sam").unwrap();
    let address = setup.start(&["serve", &setup.factory()]);
    let send = |event: &str, body: &str| {
        let signature = sign(&setup.secret, body.as_bytes());
        deliver(&address, event, "d-7", Some(&signature), body)
    };
    let reply = |id: u64, marked: bool| {
        let marker = if marked {
            "\n\n<!-- agent-comment -->"
        } else {
            ""
        };
        json!({
            "id": id,
            "body": format!("Fixed.{marker}"),
            "html_url": format!("https://github.com/owner/repo/pull/43#discussion_r{id}"),
            "created_at": "2026-11-17T10:30:00Z",
            "path": "src/lib.rs",
            "line": 12,
            "in_reply_to_id": 801,
            "user": { "login": "sam", "type": "User" }
        })
    };
    let answers = |comments: &Value| {
        let path = setup.dir.join("fake/review-comments");
        fs::write(path, comments.to_string()).unwrap();
    };
    let published = (202, r#"{"outcome":"published"}"#.to_owned());
    let dropped = (202, r#"{"outcome":"dropped"}"#.to_owned());

    answers(&json!([reply(811, true)]));
    let marked = send("pull_request_review", &own_review(501, ""));
    let redelivered = send("pull_request_review", &own_review(501, ""));
    answers(&json!([reply(821, false)]));
    let unmarked = send("pull_request_review", &own_review(502, ""));
    answers(&json!([reply(831, true), reply(832, false)]));
    let mixed = send("pull_request_review", &own_review(503, ""));
    answers(&json!([reply(841, true)]));
    let with_body = send("pull_request_review", &own_review(504, "One thing."));
    let comment = json!({
        "action": "created",
        "comment": reply(851, true),
        "pull_request": { "number": 43, "state": "open", "user": { "login": "sam" } },
        "repository": { "full_name": "owner/repo" }
    });
    send("pull_request_review_comment", &comment.to_string());
    answers(&json!([reply(851, true)]));
    let delivered = send("pull_request_review", &own_review(505, ""));
    answers(&json!([]));
    let young = own_review(507, "").replace("T10:30:00Z", "T11:59:30Z");
    let early = send("pull_request_review", &young);
    fs::write(setup.dir.join("fake/review-comments-fail"), "").unwrap();
    let unread = send("pull_request_review", &own_review(506, ""));

    assert_eq!(
        [&marked, &redelivered, &unmarked, &mixed, &with_body],
        [&published; 5]
    );
    assert_eq!(delivered, dropped);
    assert_eq!(unread.0, 500);
    assert_eq!(early.0, 500);
    let reviews: Vec<_> = setup
        .published()
        .into_iter()
        .filter(|message| message.kind == "github.pull_request_review.submitted")
        .map(|message| {
            let data = message.data;
            (
                data["github_id"].as_u64().unwrap(),
                data["agent"] == true,
                data["triggers"].clone(),
            )
        })
        .collect();
    let mine = || json!(["my-reviews"]);
    assert_eq!(
        reviews,
        [
            (501, true, json!([])),
            (502, false, mine()),
            (503, false, mine()),
            (504, false, mine()),
        ]
    );
    let requests = setup.kinds();
    let requests = requests
        .iter()
        .filter(|kind| *kind == "factory.task.requested");
    assert_eq!(requests.count(), 3);
}

#[test]
fn a_poll_requests_the_task_a_crash_left_out_of_a_webhook() {
    let setup = Setup::hooks("hook-crash");
    setup.poll(json!([polled_label(100, 41, "bug")]));
    // A delivery published its event, then the server died before the task request.
    let source = herdr_bus::Message::new(
        "github.issues.labeled",
        json!({
            "repo": "owner/repo",
            "issue": 42,
            "title": "Fix the thing",
            "url": "https://github.com/owner/repo/issues/42",
            "label": "agent",
            "actor": "sam",
            "time": "2026-11-17T10:00:00Z",
            "github_id": null,
            "delivery": "d-1",
            "baseline": false,
            "triggers": ["agent-label"]
        }),
    )
    .subject("owner/repo#42")
    .time("2026-11-17T10:00:00Z".parse().unwrap())
    .link("issue", "https://github.com/owner/repo/issues/42");
    setup.bus().publish("factory.intake", &source).unwrap();
    let mut expected = setup.kinds();

    setup.poll(json!([
        polled_label(101, 42, "agent"),
        polled_label(100, 41, "bug")
    ]));

    expected.extend([
        "factory.task.requested".into(),
        "factory.intake.baseline".into(),
    ]);
    assert_eq!(setup.kinds(), expected);
    let published = setup.published();
    let request = &published[published.len() - 2];
    assert_eq!(request.data["source"], source.id.to_string());
}

#[test]
fn malformed_or_stale_signed_deliveries_publish_nothing() {
    let mut setup = Setup::hooks("hook-malformed");
    let address = setup.start(&["serve", &setup.factory()]);
    let signed = |body: &str| sign(&setup.secret, body.as_bytes());

    let not_json = "{not json";
    let (status, _) = deliver(
        &address,
        "issues",
        "d-1",
        Some(&sign("wrong", not_json.as_bytes())),
        not_json,
    );
    assert_eq!(
        status, 401,
        "the signature is checked before the body is parsed"
    );

    let mut stale: Value = serde_json::from_str(&issue_labeled("agent")).unwrap();
    stale["issue"]["updated_at"] = json!("2026-11-09T10:00:00Z");
    let stale = stale.to_string();
    let (status, reply) = deliver(&address, "issues", "d-2", Some(&signed(&stale)), &stale);
    assert_eq!((status, reply.as_str()), (202, r#"{"outcome":"dropped"}"#));

    let mut no_id: Value = serde_json::from_str(&issue_labeled("agent")).unwrap();
    no_id["action"] = json!("opened");
    no_id["issue"].as_object_mut().unwrap().remove("id");
    let no_id = no_id.to_string();
    let (status, reply) = deliver(&address, "issues", "d-3", Some(&signed(&no_id)), &no_id);
    assert_eq!(
        (status, reply.as_str()),
        (400, r#"{"error":"the payload lacks the event's id"}"#)
    );

    let body = issue_labeled("agent");
    let (status, _) = raw(
        &address,
        &format!(
            "POST /hooks/github HTTP/1.1\r\nHost: {address}\r\nX-GitHub-Event: issues\r\nX-GitHub-Delivery: d-4\r\n\
             X-Hub-Signature-256: {}\r\nContent-Length: {}\r\nContent-Length: 1048577\r\n\r\n{body}",
            signed(&body),
            body.len()
        ),
    );
    assert_eq!(status, 400);
    assert!(setup.published().is_empty());
}
