use super::*;

#[test]
fn a_linear_wait_makes_an_intake_without_linear_triggers_poll_linear_for_its_issue() {
    let setup = asleep_on(
        "linear-intake",
        json!({ "type": "linear_comment", "issue": "ENG-7" }),
    );
    setup.answer_curl(&[
        ("query Issues", linear_page("issues", json!([]))),
        (
            "query Comments",
            linear_page(
                "comments",
                json!([
                    linear_comment("ENG-8", "elsewhere"),
                    linear_comment("ENG-7", "Covered.")
                ]),
            ),
        ),
    ]);

    setup.intake();

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    let typed = setup.typed();
    assert!(
        unmarked(&typed[1]).starts_with("linear.comment.created ENG-7 {")
            && typed[1].contains("Covered."),
        "{typed:?}"
    );
    assert!(!typed[1].contains("elsewhere"), "{typed:?}");
}

/// Linear issue `issue` as the issues stream reads it, with one history entry `change` made now.
fn linear_edited(issue: &str, change: serde_json::Value) -> serde_json::Value {
    let now = herdr_bus::Timestamp::now().to_string();
    let mut entry = json!({ "id": format!("history-{issue}"), "createdAt": now, "actor": { "displayName": "Ana" } });
    entry
        .as_object_mut()
        .unwrap()
        .extend(change.as_object().unwrap().clone());
    json!({
        "id": format!("issue-{issue}"), "identifier": issue, "title": "Export fails on an empty project",
        "description": format!("{}\n\nSteps follow.", "The export crashes. ".repeat(20)),
        "url": format!("https://linear.app/acme/issue/{issue}"),
        "createdAt": "2026-11-17T09:00:00.000Z", "updatedAt": now,
        "team": { "key": "ENG" }, "project": null, "state": { "name": "In Progress" },
        "labels": { "nodes": [] }, "creator": { "displayName": "sam" },
        "history": { "nodes": [entry] },
        "inverseRelations": { "nodes": [], "pageInfo": { "hasNextPage": false } },
        "relations": { "nodes": [] }
    })
}

#[test]
fn an_edit_of_a_linear_tasks_issue_wakes_it_with_the_changed_fields() {
    let mut setup = Setup::new("linear-edited");
    setup.calls(&[wait(json!({ "type": "time", "until": "1 hour" }))]);
    let mut request = requested(42);
    request.data["key"] = json!("linear:ENG-7");
    setup.publish(&request.subject("linear:ENG-7"));
    setup.start();
    setup.until("runs", |rows| {
        rows.first().is_some_and(|row| row[7] == "asleep")
    });
    let edit = json!({
        "fromTitle": "Export fails", "toTitle": "Export fails on an empty project",
        "updatedDescription": true, "fromPriority": 3, "toPriority": 1
    });
    setup.answer_curl(&[
        (
            "query Issues",
            linear_page(
                "issues",
                json!([
                    linear_edited("ENG-8", edit.clone()),
                    linear_edited("ENG-7", edit)
                ]),
            ),
        ),
        ("query Comments", linear_page("comments", json!([]))),
    ]);

    setup.intake();

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    let typed = setup.typed();
    let edit = unmarked(&typed[1]).lines().next().unwrap();
    assert!(
        edit.starts_with("linear.issue.updated ENG-7 {")
            && edit.contains(r#""changed":["title","description","priority"]"#)
            && edit.contains(r#""title":"Export fails on an empty project""#)
            && edit.contains(r#""description":"The export crashes. "#)
            && !edit.contains("Steps follow."),
        "{typed:?}"
    );
    let updated: Vec<String> = setup
        .bus()
        .messages(&herdr_bus::MessageQuery {
            output: Some(OUTPUT.into()),
            limit: 100,
            ..herdr_bus::MessageQuery::default()
        })
        .unwrap()
        .into_iter()
        .filter(|stored| stored.message.kind == "linear.issue.updated")
        .inspect(|stored| conform::conforms(&serde_json::to_value(&stored.message).unwrap()))
        .map(|stored| stored.message.subject.unwrap_or_default())
        .collect();
    assert_eq!(
        updated,
        ["ENG-7"],
        "an issue no task watches publishes none"
    );
}

#[test]
fn a_linear_tasks_issue_moved_to_another_team_wakes_it_under_its_new_identifier() {
    let mut setup = Setup::new("linear-moved");
    setup.calls(&[wait(json!({ "type": "time", "until": "1 hour" }))]);
    let mut request = requested(42);
    request.data["key"] = json!("linear:ENG-7");
    setup.publish(&request.subject("linear:ENG-7"));
    setup.start();
    setup.until("runs", |rows| {
        rows.first().is_some_and(|row| row[7] == "asleep")
    });
    let mut moved = linear_edited(
        "OPS-3",
        json!({ "fromTeam": { "key": "ENG" }, "toTeam": { "key": "OPS" } }),
    );
    moved["team"] = json!({ "key": "OPS" });
    moved["previousIdentifiers"] = json!(["ENG-7"]);
    let mut elsewhere = linear_edited(
        "OPS-4",
        json!({ "fromTeam": { "key": "ENG" }, "toTeam": { "key": "OPS" } }),
    );
    elsewhere["previousIdentifiers"] = json!(["ENG-8"]);
    setup.answer_curl(&[
        (
            "query Issues",
            linear_page("issues", json!([elsewhere, moved])),
        ),
        ("query Comments", linear_page("comments", json!([]))),
    ]);

    setup.intake();

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    let typed = setup.typed();
    assert!(
        unmarked(&typed[1]).starts_with("linear.issue.updated OPS-3 {")
            && typed[1].contains(r#""changed":["identifier"]"#)
            && typed[1].contains(r#""previous_issue":"ENG-7""#),
        "{typed:?}"
    );
    let updated: Vec<String> = setup
        .bus()
        .messages(&herdr_bus::MessageQuery {
            output: Some(OUTPUT.into()),
            limit: 100,
            ..herdr_bus::MessageQuery::default()
        })
        .unwrap()
        .into_iter()
        .filter(|stored| stored.message.kind == "linear.issue.updated")
        .inspect(|stored| conform::conforms(&serde_json::to_value(&stored.message).unwrap()))
        .map(|stored| stored.message.subject.unwrap_or_default())
        .collect();
    assert_eq!(updated, ["OPS-3"], "a move no task watches publishes none");
    assert_eq!(setup.rows("tasks")[0][1], "linear:OPS-3");
}

#[test]
fn a_pull_request_wait_makes_an_intake_without_github_triggers_poll_its_repository() {
    let setup = asleep_on("review-intake", on_pull_7("review"));
    let log = fake_gh(&setup);

    setup.intake();

    let calls = fs::read_to_string(&log).unwrap_or_default();
    assert!(
        calls.contains("api repos/owner/repo/issues/events"),
        "{calls}"
    );
}

#[test]
fn a_merge_hold_makes_the_intake_poll_its_pull_requests_repository() {
    let setup = queued_without_room("hold-merge-intake");
    person(
        &setup,
        "hold",
        &["1", "--reason", "needs it", "--merge", "other/repo#7"],
    );
    let log = fake_gh(&setup);

    setup.intake();

    let calls = fs::read_to_string(&log).unwrap_or_default();
    assert!(
        calls.contains("api repos/other/repo/issues/events"),
        "{calls}"
    );
}

/// Installs a `gh` that answers `[]` and logs its arguments to the returned file.
fn fake_gh(setup: &Setup) -> std::path::PathBuf {
    let bin = setup.dir.join("bin");
    fs::create_dir_all(&bin).unwrap();
    let log = setup.dir.join("gh-args");
    fs::write(
        bin.join("gh"),
        format!("#!/bin/sh\necho \"$*\" >> '{}'\necho '[]'\n", log.display()),
    )
    .unwrap();
    fs::set_permissions(bin.join("gh"), fs::Permissions::from_mode(0o755)).unwrap();
    log
}

#[test]
fn a_restarted_intake_resumes_a_wait_only_repository_where_it_stopped() {
    let setup = asleep_on("review-resume", on_pull_7("review"));
    let bin = setup.dir.join("bin");
    fs::create_dir_all(&bin).unwrap();
    let events = setup.dir.join("events.json");
    fs::write(&events, "[]").unwrap();
    fs::write(
        bin.join("gh"),
        format!(
            "#!/bin/sh\ncase \"$*\" in\n  *issues/events*) cat '{}' ;;\n  *) echo '[]' ;;\nesac\n",
            events.display()
        ),
    )
    .unwrap();
    fs::set_permissions(bin.join("gh"), fs::Permissions::from_mode(0o755)).unwrap();
    setup.intake();
    let event = json!([{
        "id": 100, "event": "labeled", "created_at": "2026-11-19T10:00:00Z",
        "actor": { "login": "sam" }, "label": { "name": "bug" },
        "issue": { "id": 9041, "number": 41, "title": "Fix it", "html_url": "https://github.com/owner/repo/issues/41",
                   "user": { "login": "sam" }, "created_at": "2026-11-19T09:00:00Z" }
    }]);
    fs::write(&events, event.to_string()).unwrap();

    setup.intake();

    let labeled: Vec<_> = setup
        .bus()
        .messages(&herdr_bus::MessageQuery {
            output: Some(OUTPUT.into()),
            limit: 100,
            ..herdr_bus::MessageQuery::default()
        })
        .unwrap()
        .into_iter()
        .filter(|stored| stored.message.kind == "github.issues.labeled")
        .map(|stored| stored.message.data["baseline"].clone())
        .collect();
    assert_eq!(labeled, [json!(false)]);
}

#[test]
fn a_pull_request_wait_reaches_an_intake_without_a_state_file_and_its_review_wakes_the_task() {
    let setup = runner_asleep_on("watch-from-log", on_pull_7("review"));
    posted(&setup, "a", |resources| {
        resources.contains(&"github:owner/repo#7".to_owned())
    });
    let review = json!({
        "databaseId": 501,
        "state": "APPROVED",
        "body": "Ship it.",
        "submittedAt": after_wait_stored(&setup).to_string(),
        "url": "https://github.com/owner/repo/pull/7#pullrequestreview-501",
        "commit": { "oid": "fff000" },
        "author": { "login": "reviewer" }
    });
    let pull = json!({
        "number": 7, "headRefName": "feature", "headRefOid": "abc123", "baseRefName": "main",
        "merged": false, "state": "OPEN", "updatedAt": "2999-01-01T00:00:00Z",
        "reviews": { "nodes": [review] },
        "commits": { "nodes": [{ "commit": { "statusCheckRollup": { "contexts": {
            "totalCount": 0, "nodes": []
        } } } }] }
    });
    let open = json!({ "data": { "repository": { "pullRequests": { "nodes": [pull] } } } });
    let answer = setup.dir.join("open-pulls.json");
    fs::write(&answer, open.to_string()).unwrap();
    let bin = setup.dir.join("bin");
    fs::create_dir_all(&bin).unwrap();
    fs::write(
        bin.join("gh"),
        format!(
            "#!/bin/sh\ncase \"$*\" in\n  *'graphql -F'*) cat '{}' ;;\n  *) echo '[]' ;;\nesac\n",
            answer.display()
        ),
    )
    .unwrap();
    fs::set_permissions(bin.join("gh"), fs::Permissions::from_mode(0o755)).unwrap();

    setup.intake_from_log();

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    assert!(
        setup.typed().iter().any(|typed| unmarked(typed)
            .starts_with("wait 1 fired: reviewer reviewed github:owner/repo#7")),
        "{:?}",
        setup.typed()
    );
}

#[test]
fn an_intake_with_no_posting_on_the_log_reads_the_state_file() {
    let setup = asleep_on(
        "watch-state-file",
        json!({ "type": "slack_reply", "channel": "C0123", "thread_ts": THREAD }),
    );
    setup.answer_slack(&[]);
    let empty = setup.dir.join("empty-bus.db");

    setup.intake_with(&[("HERDR_BUS_DB", empty.to_str().unwrap())]);

    let args = fs::read_to_string(setup.dir.join("curl-args")).unwrap();
    assert!(args.contains("conversations.replies"), "{args}");
}

#[test]
fn a_runner_that_ends_its_task_stops_the_intake_watching_its_thread() {
    let setup = runner_asleep_on(
        "watch-ended",
        json!({ "type": "slack_reply", "channel": "C0123", "thread_ts": THREAD }),
    );
    let thread = format!("slack:C0123:{THREAD}");
    posted(&setup, "a", |resources| resources.contains(&thread));
    setup.answer_slack(&[]);
    setup.intake_from_log();
    let args = fs::read_to_string(setup.dir.join("curl-args")).unwrap();
    assert!(args.contains("conversations.replies"), "{args}");

    let cancelled = setup.priory(&["cancel", "1"]);
    assert!(cancelled.status.success(), "{cancelled:?}");
    posted(&setup, "a", |resources| !resources.contains(&thread));
    fs::remove_file(setup.dir.join("curl-args")).unwrap();
    setup.intake_from_log();

    let args = fs::read_to_string(setup.dir.join("curl-args")).unwrap_or_default();
    assert!(!args.contains("conversations.replies"), "{args}");
}

/// A completed GitHub Actions run `id` of the check `name`, of one matrix workflow, at `time`.
fn matrix_run(id: u64, name: &str, conclusion: &str, time: &str) -> serde_json::Value {
    json!({
        "__typename": "CheckRun", "databaseId": id, "name": name, "status": "COMPLETED",
        "conclusion": conclusion, "completedAt": time, "url": format!("https://example.com/{id}"),
        "checkSuite": { "databaseId": 9, "app": { "slug": "github-actions" },
          "workflowRun": { "event": "pull_request", "workflow": { "databaseId": 3 } } }
    })
}

#[test]
fn a_failure_beside_cancelled_matrix_siblings_wakes_a_checks_wait() {
    let setup = runner_asleep_on("checks-fail-fast", on_pull_7("checks"));
    posted(&setup, "a", |resources| {
        resources.contains(&"github:owner/repo#7".to_owned())
    });
    let time = after_wait_stored(&setup).to_string();
    let runs = [
        matrix_run(701, "test (1)", "FAILURE", &time),
        matrix_run(702, "test (2)", "CANCELLED", &time),
        matrix_run(703, "test (3)", "CANCELLED", &time),
    ];
    let pull = json!({
        "number": 7, "headRefName": "feature", "headRefOid": "abc123", "baseRefName": "main",
        "merged": false, "state": "OPEN", "updatedAt": "2999-01-01T00:00:00Z",
        "reviews": { "nodes": [] },
        "commits": { "nodes": [{ "commit": { "statusCheckRollup": { "contexts": {
            "totalCount": 3, "nodes": runs
        } } } }] }
    });
    let open = json!({ "data": { "repository": { "pullRequests": { "nodes": [pull] } } } });
    let answer = setup.dir.join("open-pulls.json");
    fs::write(&answer, open.to_string()).unwrap();
    let bin = setup.dir.join("bin");
    fs::create_dir_all(&bin).unwrap();
    fs::write(
        bin.join("gh"),
        format!(
            "#!/bin/sh\ncase \"$*\" in\n  *'graphql -F'*) cat '{}' ;;\n  *) echo '[]' ;;\nesac\n",
            answer.display()
        ),
    )
    .unwrap();
    fs::set_permissions(bin.join("gh"), fs::Permissions::from_mode(0o755)).unwrap();

    setup.intake_from_log();

    let woke = setup.typed_with("github.check_run.completed owner/repo#7");
    assert!(woke.contains(r#""name":"test (1)""#), "{woke}");
    let counts: Vec<_> = setup
        .bus()
        .messages(&herdr_bus::MessageQuery {
            output: Some(OUTPUT.into()),
            limit: 100,
            ..herdr_bus::MessageQuery::default()
        })
        .unwrap()
        .into_iter()
        .filter(|stored| stored.message.kind == "github.check_run.completed")
        .map(|stored| {
            (
                stored.message.data["pending"].as_u64(),
                stored.message.data["failing"].as_u64(),
            )
        })
        .collect();
    assert_eq!(counts, [(Some(0), Some(1)); 3]);
}
