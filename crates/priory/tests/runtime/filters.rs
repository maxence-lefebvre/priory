use super::*;

#[test]
fn a_negative_filter_keeps_a_labelled_task_off_the_desktop_in_work_hours_and_the_server_runs_it() {
    let mut desktop = placed(
        "filter-off",
        "desktop",
        OSS_OFF_BY_DAY,
        "platform = { os = \"linux\" }\n",
        None,
    );
    let mut server = placed(
        "filter-off",
        "server",
        OSS_OFF_BY_DAY,
        "platform = { os = \"linux\" }\n",
        Some(&desktop),
    );
    desktop.publish(&oss(1));
    let exe = Path::new(env!("CARGO_BIN_EXE_priory"));

    desktop.start_with(exe, &[("PRIORY_NOW", WORK_HOURS)]);
    desktop.until("inbox", |rows| {
        rows.iter()
            .any(|row| row[1] == "factory.task.requested" && row[4] == "unaccepted")
    });
    server.start_with(exe, &[("PRIORY_NOW", WORK_HOURS)]);
    let tasks = server.until_own_tasks(|rows| with(rows, 4, "running") == 1);
    assert_eq!(tasks[0][1], "github:owner/repo#1");

    let listed = desktop.until("tasks", |rows| {
        rows.iter()
            .any(|row| row[1] == "github:owner/repo#1" && row[13] == "server")
    });
    assert!(
        listed.iter().all(|row| row[0] == "-"),
        "the desktop has no task of its own: {listed:?}"
    );
    assert_eq!(claimants(&desktop, "github:owner/repo#1"), ["server"]);
    desktop.crash();
    server.crash();
}

#[test]
fn a_task_no_runner_accepts_says_until_when_and_the_desktop_claims_it_once_its_window_lifts() {
    let mut desktop = placed("filter-lift", "desktop", OSS_OFF_BY_DAY, NO_OSS, None);
    let mut server = placed(
        "filter-lift",
        "server",
        OSS_OFF_BY_DAY,
        NO_OSS,
        Some(&desktop),
    );
    desktop.publish(&oss(1));
    let exe = Path::new(env!("CARGO_BIN_EXE_priory"));

    server.start_with(exe, &[("PRIORY_NOW", WORK_HOURS)]);
    server.until("inbox", |rows| {
        rows.iter()
            .any(|row| row[1] == "factory.task.requested" && row[4] == "unaccepted")
    });
    desktop.start_with(exe, &[("PRIORY_NOW", WORK_HOURS)]);
    let listed = desktop.until("tasks", |rows| {
        rows.iter().any(|row| row[1] == "github:owner/repo#1")
    });
    assert_eq!(listed.len(), 1, "{listed:?}");
    let tasks: serde_json::Value =
        serde_json::from_slice(&desktop.priory(&["tasks", "--json"]).stdout).unwrap();
    let row = &tasks["tasks"][0];
    assert_eq!(
        [&row["key"], &row["runner"], &row["reason"], &row["labels"]],
        [
            &json!("github:owner/repo#1"),
            &json!(null),
            &json!("no runner accepts it until 18:00"),
            &json!({ "project": "oss" })
        ],
        "{tasks}"
    );
    let desk: serde_json::Value =
        serde_json::from_slice(&desktop.priory(&["desk", "--json"]).stdout).unwrap();
    let item = desk["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["key"] == "github:owner/repo#1")
        .unwrap_or_else(|| panic!("no desk item: {desk}"));
    assert_eq!(
        [&item["kind"], &item["what"]],
        [
            &json!("queue"),
            &json!("-: no runner accepts it until 18:00")
        ],
        "{desk}"
    );
    assert!(claimants(&desktop, "github:owner/repo#1").is_empty());

    desktop.crash();
    desktop.start_with(exe, &[("PRIORY_NOW", EVENING)]);
    let tasks = desktop.until_own_tasks(|rows| with(rows, 4, "running") == 1);
    assert_eq!(tasks[0][1], "github:owner/repo#1");
    assert_eq!(claimants(&desktop, "github:owner/repo#1"), ["desktop"]);
    let listed = server.until("tasks", |rows| {
        rows.iter()
            .any(|row| row[1] == "github:owner/repo#1" && row[13] == "desktop")
    });
    assert_eq!(listed.len(), 1, "{listed:?}");
    desktop.crash();
    server.crash();
}

#[test]
fn a_single_runners_filter_holds_its_task_with_the_reason_until_the_window_lifts() {
    let mut setup = Setup::new("filter-single");
    for (path, content) in [
        ("factory/runners/desktop.toml", OSS_OFF_BY_DAY),
        ("proc/sys/kernel/hostname", "desktop\n"),
    ] {
        let file = setup.dir.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, content).unwrap();
    }
    setup.publish(&oss(1));
    let exe = Path::new(env!("CARGO_BIN_EXE_priory"));

    setup.start_with(exe, &[("PRIORY_NOW", WORK_HOURS)]);
    let tasks = setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[7] != "-")
    });
    assert_eq!(
        [tasks[0][4].as_str(), tasks[0][7].as_str()],
        [
            "queued",
            "runner desktop's filter !project=oss holds it until 18:00"
        ]
    );
    setup.crash();

    setup.start_with(exe, &[("PRIORY_NOW", EVENING)]);
    setup.until("tasks", |rows| with(rows, 4, "running") == 1);
    setup.crash();
}

#[test]
fn an_earlier_request_no_filter_accepted_joins_the_task_a_later_request_of_its_key_started() {
    let mut desktop = placed("filter-join", "desktop", OSS_OFF_BY_DAY, NO_OSS, None);
    desktop.publish(&oss(1));
    desktop.publish(&requested(1));
    let exe = Path::new(env!("CARGO_BIN_EXE_priory"));

    desktop.start_with(exe, &[("PRIORY_NOW", WORK_HOURS)]);
    desktop.until_own_tasks(|rows| with(rows, 4, "running") == 1);
    let inbox = desktop.until("inbox", |rows| {
        rows.iter()
            .filter(|row| row[1] == "factory.task.requested")
            .all(|row| row[4] != "unaccepted")
    });
    let tasks = desktop.rows("tasks");
    assert_eq!(
        tasks.len(),
        1,
        "no row is left without a runner: {tasks:?}\n{inbox:?}"
    );
    desktop.crash();
}

#[test]
fn a_view_only_machine_lists_each_task_no_runner_accepts_with_the_runners_reason() {
    let mut desktop = placed("filter-view", "desktop", OSS_OFF_BY_DAY, NO_OSS, None);
    let mut laptop = placed(
        "filter-view",
        "laptop",
        OSS_OFF_BY_DAY,
        NO_OSS,
        Some(&desktop),
    );
    with_serve(&laptop);
    desktop.publish(&oss(1));
    desktop.publish(&oss(2));
    let exe = Path::new(env!("CARGO_BIN_EXE_priory"));
    desktop.start_with(exe, &[("PRIORY_NOW", WORK_HOURS)]);
    let address = laptop.start_viewing(WORK_HOURS);
    let keys = ["github:owner/repo#1", "github:owner/repo#2"];

    until_outcome(&laptop, "factory.task.requested", keys[1], "unaccepted");
    let reason = json!("no runner accepts it until 18:00");
    let expected = keys.map(|key| [json!(key), reason.clone(), json!(null)]);
    assert_eq!(listed_tasks(&laptop), expected);
    let (_, desk) = runner_http(&address, "GET", "/api/desk", "");
    let items: Vec<_> = desk["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|item| item["kind"] == "queue")
        .map(|item| (&item["id"], &item["what"]))
        .collect();
    let unaccepted = desk["items"].as_array().unwrap().iter();
    assert!(
        unaccepted
            .filter(|item| item["kind"] == "queue")
            .all(|item| item["priority"] == "info"),
        "{desk}"
    );
    let what = json!("-: no runner accepts it until 18:00");
    assert_eq!(
        items,
        [(&json!(keys[0]), &what), (&json!(keys[1]), &what)],
        "{desk}"
    );

    desktop.crash();
    desktop.start_with(exe, &[("PRIORY_NOW", EVENING)]);
    laptop.until("tasks", |rows| with(rows, 13, "desktop") == 2);
    assert_eq!(listed_tasks(&laptop).len(), 2);
    assert_eq!(claimants(&laptop, keys[0]), ["desktop"]);
    desktop.crash();
    laptop.crash();
}

#[test]
fn a_takeover_leaves_a_lapsed_task_the_taker_refuses_until_its_window_lifts() {
    let mut server = placed(
        "filter-takeover",
        "server",
        OSS_OFF_BY_DAY,
        "platform = { os = \"linux\" }\n",
        None,
    );
    let mut desktop = placed(
        "filter-takeover",
        "desktop",
        OSS_OFF_BY_DAY,
        "platform = { os = \"linux\" }\n",
        Some(&server),
    );
    let key = "github:owner/repo#1";
    server.publish(&oss(1));
    server.memory(0);
    let exe = Path::new(env!("CARGO_BIN_EXE_priory"));
    server.start_with(exe, &[("PRIORY_NOW", WORK_HOURS)]);
    logged(
        &server,
        "priory.task.held",
        json!({ "key": key, "runner": "server", "hold": "waiting" }),
    );
    server.crash();

    desktop.start_with(exe, &[("PRIORY_NOW", "2026-11-24T12:00:00Z")]);
    until_alive(&desktop, "desktop");
    assert_eq!(claimants(&desktop, key), ["server"]);
    desktop.crash();

    desktop.start_with(exe, &[("PRIORY_NOW", EVENING)]);
    desktop.until_own_tasks(|rows| with(rows, 4, "running") == 1);
    assert_eq!(claimants(&desktop, key), ["server", "desktop"]);
    desktop.crash();
}

#[test]
fn a_person_cancels_a_request_no_runner_accepts_and_no_machine_lists_or_claims_it_again() {
    let mut desktop = placed("filter-cancel", "desktop", OSS_OFF_BY_DAY, NO_OSS, None);
    let mut server = placed(
        "filter-cancel",
        "server",
        OSS_OFF_BY_DAY,
        NO_OSS,
        Some(&desktop),
    );
    let mut laptop = placed(
        "filter-cancel",
        "laptop",
        OSS_OFF_BY_DAY,
        NO_OSS,
        Some(&desktop),
    );
    with_serve(&laptop);
    let key = "github:owner/repo#1";
    desktop.publish(&oss(1));
    let exe = Path::new(env!("CARGO_BIN_EXE_priory"));
    desktop.start_with(exe, &[("PRIORY_NOW", WORK_HOURS)]);
    server.start_with(exe, &[("PRIORY_NOW", WORK_HOURS)]);
    laptop.start_viewing(WORK_HOURS);
    let factory = laptop.dir.join("factory").to_str().unwrap().to_owned();
    for setup in [&desktop, &server, &laptop] {
        until_outcome(setup, "factory.task.requested", key, "unaccepted");
    }

    let unknown = laptop.priory(&["cancel", &factory, "serveer:github:owner/repo#1"]);
    assert_eq!(
        String::from_utf8_lossy(&unknown.stderr),
        "priory cancel: no runner is named serveer, and no request of serveer:github:owner/repo#1 waits for a runner\n"
    );
    let cancelled = laptop.priory(&["cancel", &factory, key]);
    assert!(cancelled.status.success(), "{cancelled:?}");

    for setup in [&desktop, &server, &laptop] {
        until_outcome(setup, "factory.task.requested", key, "dropped");
        assert!(listed_tasks(setup).is_empty());
    }
    desktop.crash();
    desktop.publish(&oss(2));
    desktop.start_with(exe, &[("PRIORY_NOW", EVENING)]);
    let tasks = desktop.until_own_tasks(|rows| with(rows, 4, "running") == 1);
    assert_eq!(tasks.len(), 1, "{tasks:?}");
    assert_eq!(tasks[0][1], "github:owner/repo#2");
    desktop.crash();
    server.crash();
    laptop.crash();
}

/// The close of `owner/repo#1`, half an hour after a request of 09:00.
fn issue_closed() -> Message {
    Message::new(
        "github.issues.closed",
        json!({ "repo": "owner/repo", "issue": 1, "merged": false }),
    )
    .subject("owner/repo#1")
    .time("2026-11-24T09:30:00Z".parse().unwrap())
}

#[test]
fn a_claim_after_a_close_or_drop_still_wins_so_a_later_request_starts_no_second_task() {
    let mut desktop = placed("filter-old-claim", "desktop", OSS_OFF_BY_DAY, NO_OSS, None);
    let mut laptop = placed(
        "filter-old-claim",
        "laptop",
        OSS_OFF_BY_DAY,
        NO_OSS,
        Some(&desktop),
    );
    with_serve(&laptop);
    let keys = ["github:owner/repo#1", "github:owner/repo#2"];
    let requests =
        [oss(1), oss(2)].map(|message| message.time("2026-11-24T09:00:00Z".parse().unwrap()));
    for request in &requests {
        desktop.publish(request);
    }
    desktop.publish(&issue_closed());
    desktop.publish(
        &Message::new(
            "priory.task.dropped",
            json!({ "key": keys[1], "by": "cli" }),
        )
        .subject(keys[1]),
    );
    // A server on an older build ignores both, claims the requests and starts their tasks.
    for (key, request) in keys.iter().zip(&requests) {
        for (kind, data) in [
            (
                "priory.task.claimed",
                json!({ "key": key, "runner": "server", "request": request.id.to_string() }),
            ),
            (
                "priory.task.held",
                json!({ "key": key, "runner": "server", "hold": "kept", "generation": 1 }),
            ),
        ] {
            desktop.publish(&Message::new(kind, data).subject(*key));
        }
    }
    let exe = Path::new(env!("CARGO_BIN_EXE_priory"));
    desktop.start_with(exe, &[("PRIORY_NOW", WORK_HOURS)]);
    laptop.start_viewing(WORK_HOURS);
    for setup in [&desktop, &laptop] {
        for key in keys {
            until_outcome(setup, "factory.task.requested", key, "dropped");
            until_outcome(setup, "priory.task.claimed", key, "claimed");
        }
        setup.until("tasks", |rows| with(rows, 13, "server") == 2);
    }

    desktop.crash();
    desktop.publish(&oss(1));
    desktop.publish(&oss(2));
    desktop.start_with(exe, &[("PRIORY_NOW", EVENING)]);
    for key in keys {
        until_outcome(&desktop, "factory.task.requested", key, "elsewhere");
        assert_eq!(claimants(&desktop, key), ["server"]);
    }
    desktop.crash();
    laptop.crash();
}

#[test]
fn a_close_drops_a_request_read_with_it_whose_claim_is_not_on_the_log_yet() {
    let mut desktop = placed("filter-in-flight", "desktop", OSS_OFF_BY_DAY, NO_OSS, None);
    let key = "github:owner/repo#1";
    desktop.publish(&oss(1).time("2026-11-24T09:00:00Z".parse().unwrap()));
    desktop.publish(&issue_closed());
    desktop.publish(&oss(2));

    let exe = Path::new(env!("CARGO_BIN_EXE_priory"));
    desktop.start_with(exe, &[("PRIORY_NOW", EVENING)]);
    let tasks = desktop.until_own_tasks(|rows| with(rows, 4, "running") == 1);
    assert_eq!(tasks.len(), 1, "{tasks:?}");
    assert_eq!(tasks[0][1], "github:owner/repo#2");
    until_outcome(&desktop, "factory.task.requested", key, "dropped");
    assert!(claimants(&desktop, key).is_empty());
    desktop.crash();
}

#[test]
fn a_claim_on_the_log_before_a_close_wins() {
    let mut desktop = placed("filter-claimed", "desktop", OSS_OFF_BY_DAY, NO_OSS, None);
    let key = "github:owner/repo#1";
    let request = oss(1).time("2026-11-24T09:00:00Z".parse().unwrap());
    desktop.publish(&request);
    desktop.publish(
        &Message::new(
            "priory.task.claimed",
            json!({ "key": key, "runner": "desktop", "request": request.id.to_string() }),
        )
        .subject(key),
    );
    desktop.publish(&issue_closed());

    let exe = Path::new(env!("CARGO_BIN_EXE_priory"));
    desktop.start_with(exe, &[("PRIORY_NOW", EVENING)]);
    until_outcome(&desktop, "priory.task.claimed", key, "claimed");
    assert_eq!(desktop.until_own_tasks(|rows| rows.len() == 1)[0][1], key);
    desktop.crash();
}

#[test]
fn a_close_or_withdrawal_of_its_key_drops_a_request_no_runner_accepts() {
    let mut desktop = placed("filter-close", "desktop", OSS_OFF_BY_DAY, NO_OSS, None);
    let at = |text: &str| text.parse::<jiff::Timestamp>().unwrap();
    let keyed = |key: &str, source: &str| {
        let mut message = oss(1);
        message.data["key"] = json!(key);
        message.data["source"] = json!(source);
        message.subject(key).time(at("2026-11-24T09:00:00Z"))
    };
    let closed = |kind: &str, field: &str, number: u64, time: &str| {
        Message::new(
            kind,
            json!({ "repo": "owner/repo", field: number, "merged": false }),
        )
        .subject(format!("owner/repo#{number}"))
        .time(at(time))
    };
    let linear = |kind: &str, issue: &str, view: &str| {
        Message::new(kind, json!({ "issue": issue, "view": view }))
            .subject(issue)
            .time(at("2026-11-24T09:30:00Z"))
    };
    let entered = linear("linear.issue.entered", "ENG-7", "todo");
    let also = linear("linear.issue.entered", "ENG-8", "todo");
    let review = "github:owner/repo:pulls/4:review:reviewer";
    for message in [
        entered.clone(),
        also.clone(),
        keyed("github:owner/repo#1", "source"),
        keyed("github:owner/repo#2", "source"),
        keyed("github:owner/repo#3", "source"),
        keyed("github:owner/repo#10", "source"),
        keyed(review, "source"),
        keyed("linear:ENG-7", &entered.id.to_string()),
        keyed("linear:ENG-8", &also.id.to_string()),
        closed("github.issues.closed", "issue", 1, "2026-11-24T09:30:00Z"),
        closed(
            "github.pull_request.closed",
            "pull_request",
            2,
            "2026-11-24T09:30:00Z",
        ),
        closed("github.issues.closed", "issue", 3, "2026-11-24T08:00:00Z"),
        Message::new(
            "github.pull_request.review_request_removed",
            json!({ "repo": "owner/repo", "pull_request": 4, "reviewer": "reviewer", "reviewed": false }),
        )
        .subject("owner/repo#4")
        .time(at("2026-11-24T09:30:00Z")),
        linear("linear.issue.left", "ENG-7", "todo"),
        linear("linear.issue.left", "ENG-8", "another"),
    ] {
        desktop.publish(&message);
    }
    let exe = Path::new(env!("CARGO_BIN_EXE_priory"));

    desktop.start_with(exe, &[("PRIORY_NOW", WORK_HOURS)]);
    until_alive(&desktop, "desktop");
    let keys: Vec<_> = listed_tasks(&desktop)
        .into_iter()
        .map(|[key, _, _]| key)
        .collect();
    assert_eq!(
        keys,
        [
            "github:owner/repo#3",
            "github:owner/repo#10",
            "linear:ENG-8"
        ],
        "{:?}",
        desktop.rows("inbox")
    );
    desktop.crash();

    desktop.start_with(exe, &[("PRIORY_NOW", EVENING)]);
    desktop.until("tasks", |rows| with(rows, 13, "desktop") == 3);
    assert!(claimants(&desktop, "github:owner/repo#1").is_empty());
    desktop.crash();
}
