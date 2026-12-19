use super::*;

#[test]
fn a_report_the_report_tool_writes_reads_back_in_order() {
    let report = bonjour(serde_json::Value::Null);
    let setup = asleep_on_a_report("report-tool", &report);

    assert_eq!(
        setup.replies()[0]["result"]["content"][0]["text"],
        "task 1's report is at revision 1"
    );
    let shown = shown(&setup);
    assert_eq!([&shown["task"], &shown["revision"]], [1, 1]);
    assert_eq!(shown["sections"], report["sections"]);
}

#[test]
fn a_pick_at_the_reports_revision_records_the_choice_and_wakes_the_task_with_one_line() {
    let setup = asleep_on_a_report("report-pick", &bonjour(serde_json::Value::Null));

    let picked = setup.priory(&["report", "pick", PICK, "Take", "--expected", "1"]);

    assert!(picked.status.success(), "{picked:?}");
    assert_eq!(
        String::from_utf8_lossy(&picked.stdout),
        format!("pick {PICK} is Take at revision 2\n")
    );
    let shown = shown(&setup);
    assert_eq!(shown["revision"], 2);
    assert_eq!(shown["sections"][0]["rows"][0]["pick"]["chosen"], "Take");
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 3);
    assert_eq!(
        setup.typed()[2].lines().next(),
        Some(format!("The person picked Take on {PICK} in your report: apply it, then write the report again with the pick's applied filled.").as_str())
    );
}

#[test]
fn an_agreed_pick_changes_until_the_workflow_applies_it_and_wakes_the_task_with_the_change() {
    let setup = asleep_on_a_report("report-change", &bonjour(serde_json::Value::Null));
    let first = setup.priory(&["report", "pick", PICK, "Take", "--expected", "1"]);
    assert!(first.status.success(), "{first:?}");
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 3);

    let changed = setup.priory(&["report", "pick", PICK, "Later", "--expected", "2"]);

    assert!(changed.status.success(), "{changed:?}");
    assert_eq!(
        String::from_utf8_lossy(&changed.stdout),
        format!("pick {PICK} is Later at revision 3\n")
    );
    assert_eq!(
        shown(&setup)["sections"][0]["rows"][0]["pick"]["chosen"],
        "Later"
    );
    // A nudge queued before the change can share its prompt, so the line need not come first.
    let line = format!(
        "The person changed their pick on {PICK} in your report from Take to Later: apply Later instead, then write the report again with the pick's applied filled."
    );
    let deadline = Instant::now() + Duration::from_secs(60);
    while !setup
        .typed()
        .iter()
        .any(|typed| typed.lines().any(|typed| typed == line))
    {
        assert!(Instant::now() < deadline, "{:?}", setup.typed());
        std::thread::sleep(Duration::from_millis(50));
    }
    let same = setup.priory(&["report", "pick", PICK, "Later", "--expected", "3"]);
    assert_eq!(
        String::from_utf8_lossy(&same.stderr),
        format!("priory report pick: pick {PICK} is already Later\n")
    );
}

#[test]
fn a_pick_changed_to_an_option_that_requests_a_task_tells_the_agent_not_to_apply_the_first() {
    let requests = json!({ "Later": {
        "workflow": "implement", "key": "eng-2409", "text": "Fix the DWARF pause", "repo": "owner/repo"
    } });
    let setup = asleep_on_a_report("report-change-request", &bonjour(requests));
    let first = setup.priory(&["report", "pick", PICK, "Take", "--expected", "1"]);
    assert!(first.status.success(), "{first:?}");
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 3);

    let changed = setup.priory(&["report", "pick", PICK, "Later", "--expected", "2"]);

    assert!(changed.status.success(), "{changed:?}");
    setup.until("tasks", |rows| rows.len() == 2);
    let line = format!(
        "The person changed their pick on {PICK} in your report from Take to Later: do not apply Take. Priory requested Later's task and filled the pick's applied."
    );
    let deadline = Instant::now() + Duration::from_secs(60);
    while !setup
        .typed()
        .iter()
        .any(|typed| typed.lines().any(|typed| typed == line))
    {
        assert!(Instant::now() < deadline, "{:?}", setup.typed());
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn a_pick_at_a_stale_revision_is_refused_and_changes_nothing() {
    let setup = asleep_on_a_report("report-stale", &bonjour(serde_json::Value::Null));

    let stale = setup.priory(&["report", "pick", PICK, "Take", "--expected", "7"]);

    assert!(!stale.status.success());
    assert_eq!(
        String::from_utf8_lossy(&stale.stderr),
        "priory report pick: task 1's report is at revision 1, not 7\n"
    );
    let shown = shown(&setup);
    assert_eq!(shown["revision"], 1);
    assert_eq!(
        shown["sections"][0]["rows"][0]["pick"]["chosen"],
        serde_json::Value::Null
    );
    assert_eq!(setup.rows("tasks")[0][4], "asleep");
}

#[test]
fn three_picks_at_one_read_revision_are_all_recorded_and_wake_the_agent_once() {
    let setup = asleep_on_a_report("report-burst", &triage(&["a", "b", "c"]));

    for (row, option) in [("a", "In"), ("b", "Out"), ("c", "In")] {
        let pick = format!("pick-{row}");
        let picked = setup.priory(&["report", "pick", &pick, option, "--expected", "1"]);
        assert!(picked.status.success(), "{picked:?}");
    }

    let shown = shown(&setup);
    assert_eq!(shown["revision"], 4);
    let chosen: Vec<_> = shown["sections"][0]["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["pick"]["chosen"].clone())
        .collect();
    assert_eq!(chosen, ["In", "Out", "In"]);
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 3);
    let typed = setup.typed();
    assert_eq!(typed.len(), 3, "{typed:?}");
    let picked = typed[2]
        .lines()
        .filter(|line| line.starts_with("The person picked"))
        .count();
    assert_eq!(picked, 3, "{typed:?}");
}

#[test]
fn a_pick_after_the_agent_wrote_its_report_again_is_refused() {
    let report = triage(&["a"]);
    let mut setup = Setup::with_workflow("report-rewritten", STEPS);
    let write = json!({ "name": "report", "arguments": report });
    setup.calls(&[
        json!([write, write]),
        wait(json!({ "type": "time", "until": "2 hours" })),
    ]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "asleep")
    });

    let stale = setup.priory(&["report", "pick", "pick-a", "In", "--expected", "1"]);

    assert_eq!(
        String::from_utf8_lossy(&stale.stderr),
        "priory report pick: task 1's report is at revision 2, not 1\n"
    );
}

#[test]
fn a_pick_on_a_pick_chosen_since_the_read_is_refused() {
    let setup = asleep_on_a_report("report-picked-first", &triage(&["a"]));
    let first = setup.priory(&["report", "pick", "pick-a", "In", "--expected", "1"]);
    assert!(first.status.success(), "{first:?}");

    let second = setup.priory(&["report", "pick", "pick-a", "Out", "--expected", "1"]);

    assert_eq!(
        String::from_utf8_lossy(&second.stderr),
        "priory report pick: task 1's report is at revision 2, not 1\n"
    );
    assert_eq!(
        shown(&setup)["sections"][0]["rows"][0]["pick"]["chosen"],
        "In"
    );
}

#[test]
fn a_pick_option_that_requests_a_task_creates_it_and_fills_applied_with_what_it_requested() {
    let requests = json!({ "Take": {
        "workflow": "implement", "key": "eng-2409", "text": "Fix the DWARF pause", "repo": "owner/repo"
    } });
    let setup = asleep_on_a_report("report-request", &bonjour(requests));

    let picked = setup.priory(&["report", "pick", PICK, "Take", "--expected", "1"]);

    assert!(picked.status.success(), "{picked:?}");
    let tasks = setup.until("tasks", |rows| rows.len() == 2);
    assert_eq!(tasks[1][1], "cli:eng-2409");
    assert_eq!(tasks[0][4], "asleep");
    let pick = &shown(&setup)["sections"][0]["rows"][0]["pick"];
    assert_eq!(
        [&pick["chosen"], &pick["applied"]],
        [
            "Take",
            "requested task cli:eng-2409 in workflow implement on owner/repo, the cli trigger's intervention: Fix the DWARF pause"
        ]
    );
}

#[test]
fn a_pick_whose_request_names_a_repo_outside_owner_slash_name_is_refused_and_changes_nothing() {
    let requests = json!({ "Take": {
        "workflow": "implement", "key": "eng-2409", "text": "Fix it", "repo": "../../victim"
    } });
    let setup = asleep_on_a_report("report-bad-repo", &bonjour(requests));

    let picked = setup.priory(&["report", "pick", PICK, "Take", "--expected", "1"]);

    assert!(!picked.status.success(), "{picked:?}");
    assert!(
        String::from_utf8_lossy(&picked.stderr).contains("is not a GitHub owner/name"),
        "{picked:?}"
    );
    assert!(
        requested_tasks(&setup)
            .iter()
            .all(|key| key != "cli:eng-2409")
    );
    let pick = &shown(&setup)["sections"][0]["rows"][0]["pick"];
    assert_eq!(
        [&pick["chosen"], &pick["applied"]],
        [&json!(null), &json!(null)]
    );
}

/// A pick that requests a task labelled `abbot=bonjour`.
fn stamped() -> serde_json::Value {
    bonjour(json!({ "Take": {
        "workflow": "implement", "key": "eng-2409", "text": "Fix it", "repo": "owner/repo",
        "labels": ["abbot=bonjour"]
    } }))
}

#[test]
fn a_pick_on_an_abbots_report_requests_a_task_with_that_abbots_label() {
    let setup = asleep_on_a_labelled_report(
        "report-own-abbot",
        &stamped(),
        json!({ "abbot": "bonjour" }),
    );

    let picked = setup.priory(&["report", "pick", PICK, "Take", "--expected", "1"]);

    assert!(picked.status.success(), "{picked:?}");
    setup.until("tasks", |rows| rows.len() == 2);
    let tasks: serde_json::Value =
        serde_json::from_slice(&setup.priory(&["tasks", "--json"]).stdout).unwrap();
    let made = tasks["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|task| task["key"] == "cli:eng-2409")
        .expect("the pick requested its task");
    assert_eq!(made["labels"]["abbot"], "bonjour");
}

#[test]
fn a_pick_that_sets_another_abbots_label_is_refused_and_requests_nothing() {
    let cases = [
        ("report-no-abbot", json!({}), "belongs to no abbot"),
        (
            "report-other-abbot",
            json!({ "abbot": "wren" }),
            "belongs to the abbot wren",
        ),
    ];
    for (name, labels, reason) in cases {
        let setup = asleep_on_a_labelled_report(name, &stamped(), labels);

        let picked = setup.priory(&["report", "pick", PICK, "Take", "--expected", "1"]);

        let said = String::from_utf8_lossy(&picked.stderr);
        assert!(!picked.status.success(), "{name}: {picked:?}");
        assert!(
            said.contains(&format!(
                "its request sets abbot=bonjour, but this report's task {reason}"
            )),
            "{name}: {said}"
        );
        assert!(
            requested_tasks(&setup)
                .iter()
                .all(|key| key != "cli:eng-2409")
        );
        let pick = &shown(&setup)["sections"][0]["rows"][0]["pick"];
        assert_eq!(
            [&pick["chosen"], &pick["applied"]],
            [&json!(null), &json!(null)]
        );
    }
}

/// A pick that requests a task, both under `PICK` and under a second pick id in another section.
fn twice_requested() -> serde_json::Value {
    let mut report = bonjour(json!({ "Take": {
        "workflow": "implement", "key": "eng-2409", "text": "Fix the DWARF pause", "repo": "owner/repo"
    } }));
    let mut again = report["sections"][0]["rows"][0].clone();
    again["id"] = json!("eng-2409-again");
    again["pick"]["id"] = json!(AGAIN);
    report["sections"][1]["rows"] = json!([again]);
    report
}

const AGAIN: &str = "2026-11-21_sentry_eng-2409";

#[test]
fn a_second_pick_that_repeats_an_earlier_request_creates_another_task() {
    let setup = asleep_on_a_report("report-repeat", &twice_requested());
    let first = setup.priory(&["report", "pick", PICK, "Take", "--expected", "1"]);
    assert!(first.status.success(), "{first:?}");
    setup.until("tasks", |rows| rows.len() == 2);
    assert!(setup.priory(&["cancel", "2"]).status.success());
    setup.until("tasks", |rows| rows[1][4] == "dropped");

    let again = setup.priory(&["report", "pick", AGAIN, "Take", "--expected", "2"]);

    assert!(again.status.success(), "{again:?}");
    let tasks = setup.until("tasks", |rows| rows.len() == 3);
    assert_eq!(tasks[2][1], "cli:eng-2409");
}

/// `priory args`, run again until a daemon listens on the socket.
fn until_listening(setup: &Setup, args: &[&str]) -> Exit {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let output = setup.priory(args);
        let said = String::from_utf8_lossy(&output.stderr);
        let refused =
            said.contains("no priory daemon listens") || said.contains("stopped listening on");
        if !refused || Instant::now() > deadline {
            return output;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The subjects of the task requests on the bus, oldest first.
fn requested_tasks(setup: &Setup) -> Vec<String> {
    let mut stored = setup
        .bus()
        .messages(&herdr_bus::MessageQuery {
            output: Some(OUTPUT.into()),
            limit: 100,
            ..herdr_bus::MessageQuery::default()
        })
        .unwrap();
    stored.reverse();
    stored
        .into_iter()
        .filter(|stored| stored.message.kind == "factory.task.requested")
        .filter_map(|stored| stored.message.subject)
        .collect()
}

#[test]
fn a_pick_whose_choice_fails_to_commit_requests_no_task_so_another_option_stays_true() {
    let requests = json!({ "Take": {
        "workflow": "implement", "key": "eng-2409", "text": "Fix the DWARF pause", "repo": "owner/repo"
    } });
    let mut setup = asleep_on_a_report("report-uncommitted", &bonjour(requests));
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.execute_batch(
        "CREATE TRIGGER lost BEFORE UPDATE ON reports BEGIN SELECT RAISE(ABORT, 'disk gone'); END",
    )
    .unwrap();

    let take = setup.priory(&["report", "pick", PICK, "Take", "--expected", "1"]);
    db.execute_batch("DROP TRIGGER lost").unwrap();
    setup.crash();
    setup.start();
    let later = until_listening(
        &setup,
        &["report", "pick", PICK, "Later", "--expected", "1"],
    );

    assert!(!take.status.success(), "{take:?}");
    assert!(later.status.success(), "{later:?}");
    assert_eq!(requested_tasks(&setup), ["github:owner/repo#42"]);
}

#[test]
fn a_chosen_pick_whose_request_the_bus_refused_publishes_it_when_the_daemon_starts_again() {
    let requests = json!({ "Take": {
        "workflow": "implement", "key": "eng-2409", "text": "Fix the DWARF pause", "repo": "owner/repo"
    } });
    let mut setup = asleep_on_a_report("report-unpublished", &bonjour(requests));
    let bus = rusqlite::Connection::open(setup.dir.join("bus.db")).unwrap();
    bus.execute_batch(
        "CREATE TRIGGER full BEFORE INSERT ON messages BEGIN SELECT RAISE(ABORT, 'bus full'); END",
    )
    .unwrap();

    let take = setup.priory(&["report", "pick", PICK, "Take", "--expected", "1"]);
    bus.execute_batch("DROP TRIGGER full").unwrap();
    setup.crash();
    setup.start();

    assert!(!take.status.success(), "{take:?}");
    let tasks = setup.until("tasks", |rows| rows.len() == 2);
    assert_eq!(tasks[1][1], "cli:eng-2409");
    let pick = &shown(&setup)["sections"][0]["rows"][0]["pick"];
    assert_eq!(
        [&pick["chosen"], &pick["applied"]],
        [
            "Take",
            "requested task cli:eng-2409 in workflow implement on owner/repo, the cli trigger's intervention: Fix the DWARF pause"
        ]
    );
}

#[test]
fn a_chosen_pick_whose_request_the_bus_refused_publishes_it_once_the_bus_takes_messages_again() {
    let requests = json!({ "Take": {
        "workflow": "implement", "key": "eng-2409", "text": "Fix the DWARF pause", "repo": "owner/repo"
    } });
    let setup = asleep_on_a_report("report-retried", &bonjour(requests));
    let bus = rusqlite::Connection::open(setup.dir.join("bus.db")).unwrap();
    bus.execute_batch(
        "CREATE TRIGGER full BEFORE INSERT ON messages BEGIN SELECT RAISE(ABORT, 'bus full'); END",
    )
    .unwrap();

    let take = setup.priory(&["report", "pick", PICK, "Take", "--expected", "1"]);
    bus.execute_batch("DROP TRIGGER full").unwrap();

    assert!(!take.status.success(), "{take:?}");
    let tasks = setup.until("tasks", |rows| rows.len() == 2);
    assert_eq!(tasks[1][1], "cli:eng-2409");
}

#[test]
fn a_dispatch_published_before_a_crash_is_published_again_under_the_same_ids() {
    let requests = json!({ "Take": {
        "workflow": "implement", "key": "eng-2409", "text": "Fix the DWARF pause", "repo": "owner/repo"
    } });
    let mut setup = asleep_on_a_report("report-republished", &bonjour(requests));
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.execute_batch(
        "CREATE TRIGGER kept BEFORE DELETE ON dispatches BEGIN SELECT RAISE(ABORT, 'disk gone'); END",
    )
    .unwrap();

    let take = setup.priory(&["report", "pick", PICK, "Take", "--expected", "1"]);
    db.execute_batch("DROP TRIGGER kept").unwrap();
    setup.crash();
    setup.start();

    assert!(!take.status.success(), "{take:?}");
    setup.until("tasks", |rows| rows.len() == 2);
    // A later pick replies only once the restarted daemon passed its start, where it republished.
    let later = until_listening(
        &setup,
        &["report", "pick", PICK, "Later", "--expected", "2"],
    );
    assert!(!later.status.success(), "{later:?}");
    assert_eq!(
        requested_tasks(&setup),
        ["github:owner/repo#42", "cli:eng-2409"]
    );
    assert_eq!(setup.rows("tasks").len(), 2);
}

#[test]
fn a_rewrite_that_drops_the_chosen_option_is_refused() {
    let setup = asleep_on_a_report("report-drop-chosen", &bonjour(serde_json::Value::Null));
    let picked = setup.priory(&["report", "pick", PICK, "Take", "--expected", "1"]);
    assert!(picked.status.success(), "{picked:?}");
    let mut rewrite = bonjour(serde_json::Value::Null);
    rewrite["sections"][0]["rows"][0]["pick"]["options"] = json!(["Later"]);
    rewrite["sections"][0]["rows"][0]["pick"]["recommended"] = json!("Later");
    let file = setup.dir.join("rewrite.json");
    fs::write(&file, rewrite.to_string()).unwrap();

    let put = setup.priory(&["report", "put", "1", file.to_str().unwrap()]);

    assert!(!put.status.success());
    assert_eq!(
        String::from_utf8_lossy(&put.stderr),
        format!(
            "priory report put: the report is refused: pick \"{PICK}\" was chosen as \"Take\", which its options drop\n"
        )
    );
    assert_eq!(shown(&setup)["revision"], 2);
}

#[test]
fn a_pick_on_a_task_at_a_step_no_agent_runs_is_refused_and_records_nothing() {
    let mut setup = Setup::with_workflow("report-human-step", STEPS);
    setup.calls(&[
        json!({ "name": "report", "arguments": bonjour(serde_json::Value::Null) }),
        json!({ "name": "result", "arguments": { "outcome": "unsure", "summary": "Unsure." } }),
    ]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first()
            .is_some_and(|row| row[3] == "approve" && row[4] == "asleep")
    });

    let picked = setup.priory(&["report", "pick", PICK, "Take", "--expected", "1"]);

    assert!(!picked.status.success());
    assert_eq!(
        String::from_utf8_lossy(&picked.stderr),
        format!(
            "priory report pick: pick {PICK}: task 1 is at step approve, which no agent runs\n"
        )
    );
    let shown = shown(&setup);
    assert_eq!(shown["revision"], 1);
    assert_eq!(
        shown["sections"][0]["rows"][0]["pick"]["chosen"],
        serde_json::Value::Null
    );
}

/// A report whose first pick requests a task labelled `first`, and whose second pick, under
/// `AGAIN`, requests one labelled `second`.
fn focus_picks(first: &[&str], second: &[&str]) -> serde_json::Value {
    let mut report = twice_requested();
    let take = |key: &str, labels: &[&str]| {
        json!({ "Take": {
            "workflow": "implement", "key": key, "text": "Fix it", "repo": "owner/repo",
            "labels": labels
        } })
    };
    report["sections"][0]["rows"][0]["pick"]["requests"] = take("focus-a", first);
    report["sections"][1]["rows"][0]["pick"]["requests"] = take("focus-b", second);
    report
}

/// Picks both options of `focus_picks`, then the keys `priory tasks` lists with `filter`.
fn picked_then_listed(name: &str, report: &serde_json::Value, filter: &[&str]) -> Vec<String> {
    let setup = asleep_on_a_report(name, report);
    let first = setup.priory(&["report", "pick", PICK, "Take", "--expected", "1"]);
    assert!(first.status.success(), "{first:?}");
    let second = setup.priory(&["report", "pick", AGAIN, "Take", "--expected", "2"]);
    assert!(second.status.success(), "{second:?}");
    setup.until("tasks", |rows| rows.len() == 3);

    let listed = setup.priory(&[&["tasks", "--json"], filter].concat());

    assert!(listed.status.success(), "{listed:?}");
    let listed: serde_json::Value = serde_json::from_slice(&listed.stdout).unwrap();
    listed["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|task| task["key"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn tasks_with_a_label_lists_the_picks_of_that_focus_date_only() {
    let report = focus_picks(&["focus=2026-12-04"], &["focus=2026-12-03"]);

    let listed = picked_then_listed("label-focus", &report, &["--label", "focus=2026-12-04"]);

    assert_eq!(listed, ["cli:focus-a"]);
}

#[test]
fn tasks_with_two_labels_lists_only_the_task_that_has_both() {
    let report = focus_picks(&["focus=2026-12-04"], &["focus=2026-12-04", "pool=errors"]);
    let filter = ["--label", "focus=2026-12-04", "--label", "pool=errors"];

    let listed = picked_then_listed("label-both", &report, &filter);

    assert_eq!(listed, ["cli:focus-b"]);
}

#[test]
fn tasks_with_a_label_without_a_value_exits_2_with_the_usage() {
    let setup = Setup::new("label-usage");

    let listed = setup.priory(&["tasks", "--label", "focus"]);

    assert_eq!(listed.status.code(), Some(2), "{listed:?}");
    assert!(
        String::from_utf8_lossy(&listed.stderr).contains("[--label KEY=VALUE]..."),
        "{listed:?}"
    );
}
