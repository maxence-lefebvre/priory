use super::*;

#[test]
fn an_issue_entering_a_view_publishes_the_event_and_one_task_request() {
    let setup = Setup::linear("linear-entered", &[("agent-ready", VIEW_TRIGGER)]);
    succeeded(&setup.intake());
    let mut issue = linear_issue(7);
    issue["description"] = json!("Steps to reproduce");
    setup.answer_linear(&Linear {
        view: vec![issue],
        ..Linear::default()
    });

    succeeded(&setup.intake());

    let published = setup.published();
    assert_eq!(
        kinds(&published),
        ["linear.issue.entered", "factory.task.requested"]
    );
    let (source, task) = (&published[0].message, &published[1].message);
    assert_eq!(source.subject.as_deref(), Some("ENG-7"));
    assert_eq!(
        timeless(source),
        json!({
            "view": "6b3c2f9a1d4e",
            "issue": "ENG-7",
            "linear_id": "issue-7",
            "title": "Fix the thing",
            "url": "https://linear.app/acme/issue/ENG-7/fix-the-thing",
            "team": "ENG",
            "project": null,
            "project_id": null,
            "state": "Todo",
            "labels": ["agent"],
            "issue_description": "Steps to reproduce",
            "order": null,
            "baseline": false,
            "triggers": ["agent-ready"]
        })
    );
    assert_eq!(
        task.data,
        json!({
            "workflow": "implement",
            "key": "linear:ENG-7",
            "subjects": ["linear:ENG-7"],
            "band": "today",
            "lane": null,
            "team": "ENG",
            "project": null,
            "order": null,
            "trigger": "agent-ready",
            "source": source.id.to_string()
        })
    );
}

#[test]
fn an_issue_leaving_a_view_publishes_issue_left() {
    let setup = Setup::linear("linear-left", &[("agent-ready", VIEW_TRIGGER)]);
    setup.answer_linear(&Linear {
        view: vec![linear_issue(7), linear_issue(8)],
        ..Linear::default()
    });
    succeeded(&setup.intake());
    setup.answer_linear(&Linear {
        view: vec![linear_issue(8)],
        ..Linear::default()
    });

    succeeded(&setup.intake());
    succeeded(&setup.intake());

    let published = setup.published();
    assert_eq!(
        kinds(&published),
        [
            "linear.issue.entered",
            "linear.issue.entered",
            "linear.issue.left"
        ]
    );
    let left = &published[2].message;
    assert_eq!(left.subject.as_deref(), Some("ENG-7"));
    assert_eq!(left.data["baseline"], false);
    assert_eq!(left.data["triggers"], json!([]));
}

#[test]
fn a_first_linear_poll_is_a_baseline_that_requests_no_task() {
    let setup = Setup::linear("linear-baseline", &[("agent-ready", VIEW_TRIGGER)]);
    setup.answer_linear(&Linear {
        view: vec![linear_issue(7)],
        ..Linear::default()
    });

    succeeded(&setup.intake());
    succeeded(&setup.intake());

    let published = setup.published();
    assert_eq!(kinds(&published), ["linear.issue.entered"]);
    assert_eq!(published[0].message.data["baseline"], true);
    assert_eq!(published[0].message.data["triggers"], json!([]));
}

#[test]
fn a_backfill_view_trigger_requests_a_task_for_the_first_poll() {
    let trigger = format!("{VIEW_TRIGGER}backfill = true\n");
    let setup = Setup::linear("linear-backfill", &[("agent-ready", &trigger)]);
    setup.answer_linear(&Linear {
        view: vec![linear_issue(7)],
        ..Linear::default()
    });

    succeeded(&setup.intake());

    assert_eq!(
        kinds(&setup.published()),
        ["linear.issue.entered", "factory.task.requested"]
    );
}

#[test]
fn a_linear_trigger_without_the_key_fails_and_publishes_nothing() {
    let setup = Setup::linear("linear-no-key", &[("agent-ready", VIEW_TRIGGER)]);

    let output = setup.intake_without_key();

    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        "priory intake: LINEAR_API_KEY is not set: the Linear triggers and waits need a Linear API key\n"
    );
    assert!(setup.output().is_empty());
    let banner = setup.desk()["intake"].clone();
    assert!(
        banner
            .as_str()
            .is_some_and(|banner| banner.starts_with(&format!(
                "the intake on {} fails to poll linear since ",
                host()
            )) && banner.ends_with(
                ": LINEAR_API_KEY is not set: the Linear triggers and waits need a Linear API key"
            )),
        "{banner}"
    );
}

#[test]
fn the_key_reaches_linear_on_standard_input_only() {
    let setup = Setup::linear("linear-key", &[("agent-ready", VIEW_TRIGGER)]);

    let output = setup.intake();

    succeeded(&output);
    let stdin = fs::read_to_string(setup.dir.join("curl-stdin")).unwrap();
    assert!(stdin.contains(&format!("header = \"Authorization: {KEY}\"")));
    let args = fs::read_to_string(setup.dir.join("curl-args")).unwrap();
    assert!(args.lines().all(|line| line.starts_with("--disable ")));
    assert!(!args.contains(KEY));
    assert!(!String::from_utf8_lossy(&output.stderr).contains(KEY));
}

#[test]
fn a_comment_on_a_tasks_issue_reaches_its_task_in_the_inbox() {
    let setup = Setup::linear("linear-comment", &[("agent-ready", VIEW_TRIGGER)]);
    succeeded(&setup.intake());
    setup.answer_linear(&Linear {
        view: vec![linear_issue(7)],
        ..Linear::default()
    });
    succeeded(&setup.intake());
    setup.answer_linear(&Linear {
        view: vec![linear_issue(7)],
        comments: vec![linear_comment("comment-1", 7, "2026-11-17T11:00:00.000Z")],
        ..Linear::default()
    });

    succeeded(&setup.intake());

    let comment = setup.published().pop().unwrap().message;
    assert_eq!(comment.kind, "linear.comment.created");
    assert_eq!(
        comment.data,
        json!({
            "issue": "ENG-7",
            "linear_id": "comment-1",
            "title": "Fix the thing",
            "url": "https://linear.app/acme/issue/ENG-7/fix-the-thing#comment-comment-1",
            "team": "ENG",
            "project": null,
            "project_id": null,
            "state": "Todo",
            "labels": ["agent"],
            "body": "Please also cover the empty case.",
            "actor": "sam",
            "time": "2026-11-17T11:00:00.000Z",
            "baseline": false,
            "triggers": []
        })
    );
    let routed: Vec<[String; 3]> = setup
        .inbox()
        .into_iter()
        .filter(|row| row[1] != "factory.intake.baseline")
        .map(|row| [row[1].clone(), row[3].clone(), row[4].clone()])
        .collect();
    assert_eq!(
        routed,
        [
            ["linear.issue.entered", "-", "ignored"],
            ["factory.task.requested", "1", "created"],
            ["linear.comment.created", "1", "kept"],
        ]
        .map(|row| row.map(str::to_owned))
    );
}

#[test]
fn a_state_change_that_matches_a_filter_requests_a_task_once() {
    let setup = Setup::linear("linear-state", &[("started", STATE_TRIGGER)]);
    setup.answer_linear(&Linear {
        issues: vec![linear_issue(1)],
        ..Linear::default()
    });
    succeeded(&setup.intake());
    let mut started = moved(7, "history-7", "In Progress", "2026-11-17T11:00:00.000Z");
    started["description"] = json!("x".repeat(25_000));
    setup.answer_linear(&Linear {
        issues: vec![
            started,
            moved(8, "history-8", "Done", "2026-11-17T11:30:00.000Z"),
        ],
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
            "factory.task.requested",
            "linear.issue.state_changed"
        ]
    );
    assert_eq!(published[0].message.data["baseline"], true);
    let (change, task) = (&published[1].message, &published[2].message);
    assert_eq!(
        change.data,
        json!({
            "issue": "ENG-7",
            "linear_id": "history-7",
            "title": "Fix the thing",
            "url": "https://linear.app/acme/issue/ENG-7/fix-the-thing",
            "team": "ENG",
            "project": null,
            "project_id": null,
            "state": "In Progress",
            "labels": ["agent"],
            "issue_description": format!("{}\n\n(Cut at 20,000 characters.)", "x".repeat(20_000)),
            "blockers": [],
            "from": "Todo",
            "to": "In Progress",
            "to_type": "started",
            "duplicate_of": null,
            "actor": "sam",
            "time": "2026-11-17T11:00:00.000Z",
            "baseline": false,
            "triggers": ["started"]
        })
    );
    assert_eq!(task.data["key"], "linear:ENG-7");
    assert_eq!(published[3].message.data["triggers"], json!([]));
}

#[test]
fn a_move_to_duplicate_carries_its_state_type_and_the_issue_it_duplicates() {
    let setup = Setup::linear("linear-duplicate", &[("started", STATE_TRIGGER)]);
    setup.answer_linear(&Linear {
        issues: vec![linear_issue(1)],
        ..Linear::default()
    });
    succeeded(&setup.intake());
    let mut issue = moved(7, "history-7", "Duplicate", "2026-11-17T11:00:00.000Z");
    issue["history"]["nodes"][0]["toState"]["type"] = json!("canceled");
    issue["relations"] = json!({ "nodes": [
        { "type": "blocks", "relatedIssue": { "id": "issue-3", "identifier": "ENG-3" } },
        { "type": "duplicate", "relatedIssue": { "id": "issue-9", "identifier": "ENG-9" } }
    ] });
    setup.answer_linear(&Linear {
        issues: vec![issue],
        ..Linear::default()
    });

    succeeded(&setup.intake());

    let published = setup.published();
    let change = published
        .iter()
        .find(|published| published.message.kind == "linear.issue.state_changed")
        .unwrap();
    assert_eq!(
        [
            &change.message.data["to"],
            &change.message.data["to_type"],
            &change.message.data["duplicate_of"]
        ],
        [&json!("Duplicate"), &json!("canceled"), &json!("ENG-9")]
    );
}

pub(super) fn view_with(filter: serde_json::Value, issues: &[u64]) -> Linear {
    Linear {
        view: issues.iter().map(|number| linear_issue(*number)).collect(),
        filter,
        ..Linear::default()
    }
}

#[test]
fn a_view_whose_filter_changed_publishes_one_changed_event_and_no_entered_or_left() {
    let setup = Setup::linear("linear-refiltered", &[("agent-ready", VIEW_TRIGGER)]);
    let todo = json!({ "state": { "name": { "eq": "Todo" } } });
    setup.answer_linear(&view_with(todo.clone(), &[7]));
    succeeded(&setup.intake());
    let started = json!({ "state": { "name": { "eq": "In Progress" } } });
    setup.answer_linear(&view_with(started, &[8, 9]));

    succeeded(&setup.intake());

    let published = setup.published();
    assert_eq!(
        kinds(&published),
        ["linear.issue.entered", "linear.view.changed"]
    );
    let changed = &published[1].message;
    assert_eq!(changed.subject.as_deref(), Some("6b3c2f9a1d4e"));
    assert_eq!(
        timeless(changed),
        json!({
            "view": "6b3c2f9a1d4e",
            "entered": ["ENG-8", "ENG-9"],
            "left": ["ENG-7"],
            "pools": [],
            "baseline": false,
            "triggers": []
        })
    );
    setup.inbox();
    let desk = harness::priory()
        .arg("desk")
        .env("PRIORY_DB", setup.dir.join("priory.db"))
        .output()
        .unwrap();
    succeeded(&desk);
    let desk = String::from_utf8(desk.stdout).unwrap();
    let (desk, _) = desk.split_once("\nsince you looked").unwrap_or((&desk, ""));
    let reports = desk
        .matches(
            "linear: view 6b3c2f9a1d4e changed its filter: 2 issues entered and 1 left, with no task requested",
        )
        .count();
    assert_eq!(reports, 1, "{desk}");
}

#[test]
fn a_view_with_the_same_filter_still_publishes_entered_and_left() {
    let setup = Setup::linear("linear-same-filter", &[("agent-ready", VIEW_TRIGGER)]);
    let todo = json!({ "state": { "name": { "eq": "Todo" } } });
    setup.answer_linear(&view_with(todo.clone(), &[7]));
    succeeded(&setup.intake());
    setup.answer_linear(&view_with(todo, &[8]));

    succeeded(&setup.intake());

    assert_eq!(
        kinds(&setup.published()),
        [
            "linear.issue.entered",
            "linear.issue.entered",
            "factory.task.requested",
            "linear.issue.left"
        ]
    );
}

#[test]
fn a_view_whose_filter_changes_between_pages_fails_the_poll_and_publishes_nothing() {
    let setup = Setup::linear("linear-filter-pages", &[("agent-ready", VIEW_TRIGGER)]);
    setup.answer_linear(&view_with(json!({ "state": "Todo" }), &[7]));
    succeeded(&setup.intake());
    let page = |filter: &str, issue: u64, next: bool| {
        let answer = json!({ "data": { "customView": { "filterData": { "state": filter }, "issues": {
            "nodes": [linear_issue(issue)],
            "pageInfo": { "hasNextPage": next, "endCursor": "page-2" } } } } });
        let file = setup.dir.join(format!("linear-view-{issue}.json"));
        write(&file, &answer.to_string());
        file.display().to_string()
    };
    let script = format!(
        "#!/bin/sh\ncat >/dev/null\ncase \"$*\" in\n  *'query View'*'page-2'*) cat '{second}' ;;\n  \
         *'query View'*) cat '{first}' ;;\n  *'query Comments'*) cat '{comments}' ;;\n  \
         *) cat '{issues}' ;;\nesac\n",
        first = page("Todo", 7, true),
        second = page("In Progress", 8, false),
        comments = setup.dir.join("linear-comments.json").display(),
        issues = setup.dir.join("linear-issues.json").display(),
    );
    write(&setup.dir.join("bin/curl"), &script);

    let output = setup.intake();

    assert_eq!(output.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("Linear view 6b3c2f9a1d4e: its filter changed while the intake read it"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(kinds(&setup.published()), ["linear.issue.entered"]);
}

#[test]
fn a_view_with_a_legacy_marker_records_its_filter_at_the_first_poll() {
    let setup = Setup::linear("linear-legacy-filter", &[("agent-ready", VIEW_TRIGGER)]);
    legacy_view_marker(&setup, json!([]));
    setup.answer_linear(&view_with(json!({ "state": "Todo" }), &[]));
    succeeded(&setup.intake());
    setup.answer_linear(&view_with(json!({ "state": "In Progress" }), &[8]));

    succeeded(&setup.intake());

    assert_eq!(kinds(&setup.published()), ["linear.view.changed"]);
}

#[test]
fn an_issue_leaving_a_view_with_a_legacy_marker_carries_project_id() {
    let setup = Setup::linear("linear-legacy-left", &[("agent-ready", VIEW_TRIGGER)]);
    let mut member = json!({
        "issue": "ENG-7", "linear_id": "issue-7", "title": "Fix the thing",
        "url": "https://linear.app/acme/issue/ENG-7/fix-the-thing", "team": "ENG",
        "project": null, "state": "Todo", "labels": ["agent"]
    });
    legacy_view_marker(&setup, json!([member.clone()]));
    setup.answer_linear(&view_with(json!({ "state": "Todo" }), &[]));

    succeeded(&setup.intake());

    let bus = Bus::open(&setup.dir.join("bus.db")).unwrap();
    let left = bus
        .messages(&MessageQuery {
            output: Some("factory.intake".into()),
            limit: 10,
            ..MessageQuery::default()
        })
        .unwrap()
        .into_iter()
        .find(|stored| stored.message.kind == "linear.issue.left")
        .unwrap();
    member["project_id"] = json!(null);
    member["view"] = json!("6b3c2f9a1d4e");
    member["baseline"] = json!(false);
    member["triggers"] = json!([]);
    assert_eq!(timeless(&left.message), member);
}

fn created_in(number: u64, id: &str, name: &str) -> serde_json::Value {
    let mut issue = linear_issue(number);
    issue["createdAt"] = json!("2026-11-17T11:00:00.000Z");
    issue["updatedAt"] = json!("2026-11-17T11:00:00.000Z");
    issue["project"] = json!({ "id": id, "name": name });
    issue
}

#[test]
fn a_project_filter_keeps_only_that_projects_issues() {
    let by_name = "source = \"linear\"\non = \"issue.created\"\nfilter = { project = \"Mobile\" }\nworkflow = \"implement\"\n";
    let by_id = "source = \"linear\"\non = \"issue.created\"\nfilter = { project = \"project-mobile\" }\nworkflow = \"implement\"\n";
    let setup = Setup::linear(
        "linear-project-filter",
        &[("by-name", by_name), ("by-id", by_id)],
    );
    setup.answer_linear(&Linear {
        issues: vec![linear_issue(1)],
        ..Linear::default()
    });
    succeeded(&setup.intake());
    setup.answer_linear(&Linear {
        issues: vec![
            created_in(7, "project-mobile", "Mobile"),
            created_in(8, "project-web", "Web"),
        ],
        ..Linear::default()
    });

    succeeded(&setup.intake());

    let created: Vec<(String, serde_json::Value)> = setup
        .published()
        .into_iter()
        .filter(|stored| stored.message.kind == "linear.issue.created")
        .map(|stored| {
            let data = stored.message.data;
            (
                data["issue"].as_str().unwrap().to_owned(),
                data["triggers"].clone(),
            )
        })
        .collect();
    assert_eq!(
        created,
        [
            ("ENG-1".to_owned(), json!([])),
            ("ENG-7".to_owned(), json!(["by-id", "by-name"])),
            ("ENG-8".to_owned(), json!([])),
        ]
    );
}
