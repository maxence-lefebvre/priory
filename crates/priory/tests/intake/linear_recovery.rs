use super::*;

const COMMENT_TRIGGER: &str = r#"
source = "linear"
on = "comment.created"
workflow = "implement"
"#;

#[test]
fn a_restart_requests_no_task_for_a_baseline_comment_read_again() {
    let setup = Setup::linear("linear-restart-baseline", &[("commented", COMMENT_TRIGGER)]);
    setup.answer_linear(&Linear {
        comments: vec![linear_comment("comment-1", 7, "2026-11-17T11:00:00.000Z")],
        ..Linear::default()
    });
    succeeded(&setup.intake());

    succeeded(&setup.intake());

    assert_eq!(kinds(&setup.published()), ["linear.comment.created"]);
}

#[test]
fn a_restart_requests_the_task_a_crash_left_out_for_a_view() {
    let setup = Setup::linear("linear-crash", &[("agent-ready", VIEW_TRIGGER)]);
    succeeded(&setup.intake());
    setup.answer_linear(&Linear {
        view: vec![linear_issue(7)],
        ..Linear::default()
    });
    succeeded(&setup.intake());
    let entered = setup.published()[0].message.clone();
    let crashed = Setup::linear("linear-crash-replay", &[("agent-ready", VIEW_TRIGGER)]);
    succeeded(&crashed.intake());
    seed(&crashed, &entered);
    crashed.answer_linear(&Linear {
        view: vec![linear_issue(7)],
        ..Linear::default()
    });

    succeeded(&crashed.intake());

    assert_eq!(
        kinds(&crashed.published()),
        ["linear.issue.entered", "factory.task.requested"]
    );
}

#[test]
fn a_failing_linear_query_reports_the_error_without_the_key() {
    let setup = Setup::linear("linear-fails", &[("agent-ready", VIEW_TRIGGER)]);
    let curl = setup.dir.join("bin/curl");
    let script = format!(
        "#!/bin/sh\ncat > /dev/null\necho \"> Authorization: {KEY}\" >&2\necho 'curl: (22) 401' >&2\nexit 22\n"
    );
    write(&curl, &script);

    let output = setup.intake();

    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("curl: (22) 401"), "{stderr}");
    assert!(!stderr.contains(KEY), "{stderr}");
    assert!(setup.published().is_empty());
}

#[test]
fn an_issue_that_left_a_view_during_a_crash_publishes_issue_left_and_can_enter_again() {
    let setup = Setup::linear("linear-crash-left", &[("agent-ready", VIEW_TRIGGER)]);
    succeeded(&setup.intake());
    setup.answer_linear(&Linear {
        view: vec![linear_issue(7)],
        ..Linear::default()
    });
    succeeded(&setup.intake());
    let entered = setup.published()[0].message.clone();
    let crashed = Setup::linear("linear-crash-left-replay", &[("agent-ready", VIEW_TRIGGER)]);
    succeeded(&crashed.intake());
    seed(&crashed, &entered);
    succeeded(&crashed.intake());
    crashed.answer_linear(&Linear {
        view: vec![linear_issue(7)],
        ..Linear::default()
    });

    succeeded(&crashed.intake());

    assert_eq!(
        kinds(&crashed.published()),
        [
            "linear.issue.entered",
            "factory.task.requested",
            "linear.issue.left",
            "linear.issue.entered",
            "factory.task.requested"
        ]
    );
}

#[test]
fn a_trigger_added_after_a_crash_gets_no_task_for_an_event_already_published() {
    let setup = Setup::linear("linear-crash-trigger", &[("commented", COMMENT_TRIGGER)]);
    succeeded(&setup.intake());
    let comment = linear_comment("comment-1", 7, "2026-11-17T11:00:00.000Z");
    setup.answer_linear(&Linear {
        comments: vec![comment.clone()],
        ..Linear::default()
    });
    succeeded(&setup.intake());
    let published = setup.published()[0].message.clone();
    let crashed = Setup::linear(
        "linear-crash-trigger-replay",
        &[("commented", COMMENT_TRIGGER)],
    );
    succeeded(&crashed.intake());
    seed(&crashed, &published);
    write(
        &crashed.dir.join("factory/triggers/also.toml"),
        COMMENT_TRIGGER,
    );
    crashed.answer_linear(&Linear {
        comments: vec![comment],
        ..Linear::default()
    });

    succeeded(&crashed.intake());

    let requests: Vec<_> = crashed
        .published()
        .into_iter()
        .filter(|stored| stored.message.kind == "factory.task.requested")
        .map(|stored| stored.message.data["trigger"].clone())
        .collect();
    assert_eq!(requests, [json!("commented")]);
}

#[test]
fn a_graphql_error_is_reported_without_the_key() {
    let setup = Setup::linear("linear-graphql-error", &[("agent-ready", VIEW_TRIGGER)]);
    let answer = json!({ "errors": [{ "message": format!("Invalid token {KEY}") }] });
    write(
        &setup.dir.join("linear-customView.json"),
        &answer.to_string(),
    );

    let output = setup.intake();

    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("Invalid token"), "{stderr}");
    assert!(!stderr.contains(KEY), "{stderr}");
}

#[test]
fn a_restart_after_a_crash_at_the_same_instant_keeps_the_events_already_handled() {
    let at = "2026-11-17T11:00:00.000Z";
    let setup = Setup::linear("linear-crash-instant", &[("commented", COMMENT_TRIGGER)]);
    setup.answer_linear(&Linear {
        comments: vec![linear_comment("comment-a", 7, at)],
        ..Linear::default()
    });
    succeeded(&setup.intake());
    let both = Linear {
        comments: vec![
            linear_comment("comment-a", 7, at),
            linear_comment("comment-b", 7, at),
        ],
        ..Linear::default()
    };
    setup.answer_linear(&both);
    let crashed = Setup::linear(
        "linear-crash-instant-replay",
        &[("commented", COMMENT_TRIGGER)],
    );
    crashed.answer_linear(&Linear {
        comments: vec![linear_comment("comment-a", 7, at)],
        ..Linear::default()
    });
    succeeded(&crashed.intake());
    succeeded(&setup.intake());
    let b = setup.published()[1].message.clone();
    assert_eq!(b.data["linear_id"], "comment-b");
    seed(&crashed, &b);
    crashed.answer_linear(&both);

    succeeded(&crashed.intake());

    let requests: Vec<_> = crashed
        .published()
        .into_iter()
        .filter(|stored| stored.message.kind == "factory.task.requested")
        .map(|stored| stored.message.subject.unwrap_or_default())
        .collect();
    assert_eq!(requests, ["linear:ENG-7"]);
    assert_eq!(
        crashed
            .published()
            .iter()
            .filter(|stored| stored.message.data["linear_id"] == "comment-a")
            .count(),
        1
    );
}

/// `issue`, blocked by each of `blockers`, an identifier and its state type, and related to ENG-5.
fn blocked_by(
    mut issue: serde_json::Value,
    blockers: &[(&str, &str)],
    more: bool,
) -> serde_json::Value {
    let mut nodes: Vec<_> = blockers
        .iter()
        .map(|(identifier, state)| {
            json!({ "type": "blocks", "issue": { "identifier": identifier, "state": { "type": state } } })
        })
        .collect();
    nodes.push(json!({ "type": "related", "issue": { "identifier": "ENG-5", "state": { "type": "started" } } }));
    issue["inverseRelations"] = json!({ "nodes": nodes, "pageInfo": { "hasNextPage": more } });
    issue
}

#[test]
fn a_blocker_that_changes_publishes_the_open_blockers_of_the_issue_it_blocks() {
    let setup = Setup::linear("linear-blockers", &[("started", STATE_TRIGGER)]);
    setup.answer_linear(&Linear {
        issues: vec![linear_issue(1)],
        ..Linear::default()
    });
    succeeded(&setup.intake());
    let time = "2026-11-17T11:00:00.000Z";
    let mut blocker = moved(3, "history-3", "Done", time);
    blocker["relations"] = json!({ "nodes": [
        { "type": "blocks", "relatedIssue": { "id": "issue-7" } },
        { "type": "related", "relatedIssue": { "id": "issue-9" } },
        { "type": "blocks", "relatedIssue": { "id": "issue-8" } }
    ] });
    let mut blocked = vec![
        blocked_by(
            linear_issue(7),
            &[("ENG-3", "completed"), ("ENG-4", "started")],
            false,
        ),
        blocked_by(linear_issue(8), &[("ENG-3", "completed")], true),
    ];
    // Linear answers a filter by id in its own order.
    blocked.reverse();
    setup.answer_linear(&Linear {
        issues: vec![blocker],
        blocked,
        ..Linear::default()
    });

    succeeded(&setup.intake());
    succeeded(&setup.intake());

    let published = setup.published();
    assert_eq!(
        kinds(&published),
        [
            "linear.issue.created",
            "linear.issue.state_changed",
            "linear.issue.blockers",
            "linear.issue.blockers"
        ]
    );
    assert_eq!(published[1].message.data["blockers"], json!([]));
    // A blocker list past its first page could hide an open blocker, so it reads as unknown.
    assert_eq!(published[3].message.data["blockers"], json!(null));
    let queries = fs::read_to_string(setup.dir.join("curl-args")).unwrap();
    assert!(
        !queries.contains("query Released") && !queries.contains("releases("),
        "the default reads no release: {queries}"
    );
    let blockers = &published[2].message;
    assert_eq!(blockers.subject.as_deref(), Some("ENG-7"));
    assert_eq!(
        blockers.data,
        json!({
            "issue": "ENG-7",
            "linear_id": "issue-7",
            "title": "Fix the thing",
            "url": "https://linear.app/acme/issue/ENG-7/fix-the-thing",
            "team": "ENG",
            "project": null,
            "project_id": null,
            "state": "Todo",
            "labels": ["agent"],
            "blockers": ["ENG-4"],
            "blocker": "ENG-3",
            "time": time,
            "baseline": false,
            "triggers": []
        })
    );
}

/// ENG-7, blocked by ENG-3, which is completed and in releases at the stages `stages`.
fn blocked_by_released(stages: &[&str]) -> serde_json::Value {
    let releases: Vec<_> = stages
        .iter()
        .map(|stage| json!({ "stage": { "type": stage } }))
        .collect();
    let mut issue = blocked_by(linear_issue(7), &[("ENG-3", "completed")], false);
    issue["inverseRelations"]["nodes"][0]["issue"]["releases"] =
        json!({ "nodes": releases, "pageInfo": { "hasNextPage": false } });
    issue
}

#[test]
fn under_released_a_blockers_completed_release_publishes_the_issues_it_blocks() {
    let setup = Setup::linear("linear-released", &[("started", STATE_TRIGGER)]);
    write(
        &setup.dir.join("factory/factory.toml"),
        "name = \"demo\"\n\n[intake]\nlinear_blocker_closes = \"released\"\n",
    );
    setup.answer_linear(&Linear {
        issues: vec![linear_issue(1)],
        ..Linear::default()
    });
    succeeded(&setup.intake());
    let done = "2026-11-17T11:00:00.000Z";
    let mut blocker = moved(3, "history-3", "Done", done);
    blocker["relations"] =
        json!({ "nodes": [{ "type": "blocks", "relatedIssue": { "id": "issue-7" } }] });
    setup.answer_linear(&Linear {
        issues: vec![blocker.clone()],
        blocked: vec![blocked_by_released(&["started"])],
        ..Linear::default()
    });
    succeeded(&setup.intake());
    let shipped = "2026-11-17T12:00:00.000Z";
    blocker["releases"] = json!({ "nodes": [{ "id": "release-1", "completedAt": shipped }] });
    setup.answer_linear(&Linear {
        released: vec![blocker],
        blocked: vec![blocked_by_released(&["completed"])],
        ..Linear::default()
    });

    succeeded(&setup.intake());
    succeeded(&setup.intake());

    let published = setup.published();
    assert_eq!(
        kinds(&published),
        [
            "linear.issue.created",
            "linear.issue.state_changed",
            "linear.issue.blockers",
            "linear.issue.blockers"
        ],
        "a repeat poll publishes the release once"
    );
    assert_eq!(published[2].message.data["blockers"], json!(["ENG-3"]));
    let released = &published[3].message;
    assert_eq!(released.subject.as_deref(), Some("ENG-7"));
    assert_eq!(released.data["blockers"], json!([]));
    assert_eq!(released.data["blocker"], "ENG-3");
    assert_eq!(released.data["time"], shipped);
    let queries = fs::read_to_string(setup.dir.join("curl-args")).unwrap();
    assert!(queries.contains("query Released"), "{queries}");
}

#[test]
fn under_released_a_completed_release_never_skips_an_earlier_issue_update() {
    let setup = Setup::linear("linear-released-race", &[("started", STATE_TRIGGER)]);
    write(
        &setup.dir.join("factory/factory.toml"),
        "name = \"demo\"\n\n[intake]\nlinear_blocker_closes = \"released\"\n",
    );
    setup.answer_linear(&Linear {
        issues: vec![linear_issue(1)],
        ..Linear::default()
    });
    succeeded(&setup.intake());
    let mut blocker = moved(3, "history-3", "Done", "2026-11-17T11:00:00.000Z");
    blocker["relations"] =
        json!({ "nodes": [{ "type": "blocks", "relatedIssue": { "id": "issue-7" } }] });
    blocker["releases"] =
        json!({ "nodes": [{ "id": "release-1", "completedAt": "2026-11-17T12:00:00.000Z" }] });
    // The release completed after an issue update that this poll's Issues query did not read.
    setup.answer_linear(&Linear {
        released: vec![blocker.clone()],
        blocked: vec![blocked_by_released(&["completed"])],
        ..Linear::default()
    });
    succeeded(&setup.intake());
    setup.answer_linear(&Linear {
        issues: vec![moved(
            9,
            "history-9",
            "In Progress",
            "2026-11-17T11:30:00.000Z",
        )],
        released: vec![blocker],
        blocked: vec![blocked_by_released(&["completed"])],
        ..Linear::default()
    });

    succeeded(&setup.intake());

    let published = setup.published();
    assert_eq!(
        kinds(&published),
        [
            "linear.issue.created",
            "linear.issue.blockers",
            "linear.issue.state_changed",
            "factory.task.requested"
        ],
        "the update is read, and the release read twice publishes once"
    );
    assert_eq!(published[2].message.subject.as_deref(), Some("ENG-9"));
}

#[test]
fn a_trigger_with_a_hold_files_its_tasks_held() {
    let trigger =
        format!("{VIEW_TRIGGER}hold = {{ reason = \"triage first\", blockers = true }}\n");
    let setup = Setup::linear("linear-hold", &[("agent-ready", &trigger)]);
    succeeded(&setup.intake());
    setup.answer_linear(&Linear {
        view: vec![linear_issue(7)],
        ..Linear::default()
    });

    succeeded(&setup.intake());

    let task = &setup.published()[1].message;
    assert_eq!(
        task.data["hold"],
        json!({ "reason": "triage first", "blockers": true })
    );
}

fn in_project(number: u64, project: &str) -> serde_json::Value {
    let mut issue = linear_issue(number);
    issue["project"] = json!({ "name": project });
    issue
}

#[test]
fn a_linear_task_request_carries_its_issues_team_and_project() {
    let setup = Setup::linear("linear-project", &[("agent-ready", VIEW_TRIGGER)]);
    succeeded(&setup.intake());
    setup.answer_linear(&Linear {
        view: vec![in_project(7, "Desktop")],
        ..Linear::default()
    });

    succeeded(&setup.intake());

    let published = setup.published();
    let (source, task) = (&published[0].message, &published[1].message);
    assert_eq!(source.data["project"], "Desktop");
    assert_eq!(task.data["team"], "ENG");
    assert_eq!(task.data["project"], "Desktop");
    let queries = fs::read_to_string(setup.dir.join("curl-args")).unwrap();
    assert!(queries.contains("project { id name }"), "{queries}");
}

#[test]
fn a_linear_task_lands_in_the_lane_its_team_and_project_derive() {
    let setup = Setup::linear("linear-lane", &[("agent-ready", VIEW_TRIGGER)]);
    write(
        &setup.dir.join("factory/lanes.toml"),
        "[[rules]]\nteam = \"ENG\"\nproject = \"Desktop\"\nlane = \"ENG/desktop\"\n",
    );
    succeeded(&setup.intake());
    setup.answer_linear(&Linear {
        view: vec![in_project(7, "Desktop"), linear_issue(8)],
        ..Linear::default()
    });
    succeeded(&setup.intake());
    setup.inbox();

    let tasks = harness::priory()
        .arg("tasks")
        .env("PRIORY_DB", setup.dir.join("priory.db"))
        .output()
        .unwrap();

    succeeded(&tasks);
    let lanes: Vec<[String; 2]> = String::from_utf8(tasks.stdout)
        .unwrap()
        .lines()
        .skip(1)
        .map(|line| {
            let cells: Vec<&str> = line.split('\t').collect();
            [cells[1].to_owned(), cells[6].to_owned()]
        })
        .collect();
    assert_eq!(
        lanes,
        [
            ["linear:ENG-7", "ENG/desktop"],
            ["linear:ENG-8", "ENG/misc"],
        ]
        .map(|row| row.map(str::to_owned))
    );
}
