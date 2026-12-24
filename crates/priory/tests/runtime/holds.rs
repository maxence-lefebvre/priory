use super::*;

#[test]
fn a_held_task_never_starts_until_a_person_releases_it() {
    let setup = queued_without_room("hold-person");

    let reply = person(
        &setup,
        "hold",
        &["1", "--reason", "waits for the design review"],
    );
    setup.memory(60);
    std::thread::sleep(Duration::from_millis(2100));

    let reason = "held: waits for the design review, until a person releases it";
    assert_eq!(reply, format!("task 1 {reason}\n"));
    assert_eq!(held_as(&setup, "1"), ["held", reason]);
    assert!(setup.rows("runs").is_empty());
    let desk = setup.rows("desk");
    let held: Vec<_> = desk.iter().map(|row| &row[1..]).collect();
    assert_eq!(
        held,
        [["held", "1", "1", "none/misc", reason, "1", "-", "-", "-"]]
    );

    assert_eq!(person(&setup, "release", &["1"]), "task 1 is queued\n");
    setup.until("tasks", |rows| rows[0][4] == "running");
}

#[test]
fn a_stalled_queue_keeps_the_state_revision_still() {
    let setup = queued_without_room("stall-revision");
    setup.until_stall(|stall| stall.is_some());
    let read = settled(&setup);

    std::thread::sleep(Duration::from_millis(3100));

    assert_eq!(revision(&setup), read);
}

#[test]
fn hold_release_and_cancel_on_a_stale_revision_are_refused_and_change_nothing() {
    let setup = queued_without_room("act-expected");
    let steps = [
        (&["hold", "1", "--reason", "later"][..], "queued", "held"),
        (&["release", "1"][..], "held", "queued"),
        (&["cancel", "1"][..], "queued", "dropped"),
    ];
    for (args, before, after) in steps {
        let current = settled(&setup);
        let stale = current - 1;

        let refused = setup.priory(&[args, &["--expected", &stale.to_string()]].concat());

        assert!(!refused.status.success(), "{args:?}");
        assert_eq!(
            String::from_utf8_lossy(&refused.stderr),
            format!(
                "priory {}: the state is at revision {current}, not {stale}\n",
                args[0]
            )
        );
        assert_eq!(held_as(&setup, "1")[0], before, "{args:?}");
        person(
            &setup,
            args[0],
            &[&args[1..], &["--expected", &current.to_string()]].concat(),
        );
        assert_eq!(held_as(&setup, "1")[0], after, "{args:?}");
    }
}

#[test]
fn a_hold_reason_that_reads_as_a_flag_stays_the_reason() {
    let setup = queued_without_room("hold-reason-flag");

    let reply = person(&setup, "hold", &["1", "--reason", "--expected"]);

    assert!(reply.starts_with("task 1 held: --expected"), "{reply}");
}

#[test]
fn a_silent_client_on_the_daemons_socket_does_not_stop_a_persons_command() {
    let setup = queued_without_room("socket-silent");
    listening(&setup);
    let _silent = std::os::unix::net::UnixStream::connect(setup.socket()).unwrap();

    let reply = person(&setup, "hold", &["1", "--reason", "later"]);

    assert!(reply.starts_with("task 1 held"), "{reply}");
}

#[test]
fn a_client_that_trickles_a_line_on_the_daemons_socket_does_not_stop_a_persons_command() {
    let setup = queued_without_room("socket-trickle");
    listening(&setup);
    let mut trickle = std::os::unix::net::UnixStream::connect(setup.socket()).unwrap();
    std::thread::spawn(move || {
        while std::io::Write::write_all(&mut trickle, b"x").is_ok() {
            std::thread::sleep(Duration::from_millis(500));
        }
    });

    let reply = person(&setup, "hold", &["1", "--reason", "later"]);

    assert!(reply.starts_with("task 1 held"), "{reply}");
}

#[test]
fn a_time_hold_releases_the_task_once_its_time_passes() {
    let setup = queued_without_room("hold-time");
    let past = person(
        &setup,
        "hold",
        &["1", "--reason", "late", "--until", "2000-01-01T00:00:00Z"],
    );
    assert_eq!(
        past,
        "task 1 held: late, until 2000-01-01T00:00:00.000Z; released at once: 2000-01-01T00:00:00.000Z passed\n"
    );
    assert_eq!(held_as(&setup, "1")[0], "queued");

    let reply = person(
        &setup,
        "hold",
        &["1", "--reason", "after lunch", "--until", "2 seconds"],
    );

    assert!(
        reply.starts_with("task 1 held: after lunch, until 20"),
        "{reply}"
    );
    assert_eq!(held_as(&setup, "1")[0], "held");
    setup.memory(60);
    setup.until("tasks", |rows| rows[0][4] == "running");
}

#[test]
fn a_task_hold_releases_the_task_when_the_other_task_ends() {
    let mut setup = Setup::new("hold-task");
    setup.memory(12);
    setup.hold("hold-stop");
    setup.calls(&[result("passed")]);
    setup.publish(&requested(42));
    setup.publish(&requested(43));
    setup.start();
    setup.until("tasks", |rows| rows.len() == 2 && rows[0][4] == "running");

    let reply = person(
        &setup,
        "hold",
        &["2", "--reason", "same files", "--after", "1"],
    );
    setup.release("hold-stop");

    assert_eq!(reply, "task 2 held: same files, until task 1 ends\n");
    setup.until("tasks", |rows| {
        with(rows, 4, "done") == 1 && with(rows, 4, "running") == 1
    });
}

#[test]
fn a_hold_on_two_tasks_releases_only_after_both_end() {
    let setup = queued_without_room("hold-all-tasks");
    setup.publish(&requested(43));
    setup.publish(&requested(44));
    setup.until("tasks", |rows| rows.len() == 3);

    let reply = person(
        &setup,
        "hold",
        &[
            "3",
            "--reason",
            "same files",
            "--after",
            "1",
            "--after",
            "2",
        ],
    );
    let desk = setup.rows("desk");
    person(&setup, "cancel", &["1"]);
    std::thread::sleep(Duration::from_millis(1100));
    assert_eq!(held_as(&setup, "3")[0], "held");
    person(&setup, "cancel", &["2"]);

    assert_eq!(with(&desk, 1, "planned"), 1, "{desk:?}");

    assert_eq!(
        reply,
        "task 3 held: same files, until task 1 ends and until task 2 ends\n"
    );
    setup.until("tasks", |rows| rows[2][4] == "queued");
}

#[test]
fn a_hold_on_a_merge_and_a_linear_issue_releases_once_both_are_met_in_either_order() {
    let setup = queued_without_room("hold-merge-issue");
    setup.publish(&requested(43));
    setup.until("tasks", |rows| rows.len() == 2);
    let reply = person(
        &setup,
        "hold",
        &["1", "--reason", "a", "--merge", "7", "--after", "ENG-7"],
    );
    person(
        &setup,
        "hold",
        &["2", "--reason", "b", "--after", "eng-8", "--merge", "7"],
    );

    setup.publish(&moved_to_done("ENG-8"));
    std::thread::sleep(Duration::from_millis(1100));
    assert_eq!(held_as(&setup, "2")[0], "held");
    setup.publish(&closed_7(true, 400));
    setup.until("tasks", |rows| rows[1][4] == "queued");
    assert_eq!(held_as(&setup, "1")[0], "held");
    setup.publish(&moved_to_done("ENG-7"));

    assert_eq!(
        reply,
        "task 1 held: a, until ENG-7 is Done or Canceled and until github:owner/repo#7 merges, and asks if it closes unmerged\n"
    );
    setup.until("tasks", |rows| rows[0][4] == "queued");
}

#[test]
fn a_met_issue_condition_is_met_no_more_once_its_issue_reopens() {
    let setup = queued_without_room("hold-issue-met-reopened");
    person(
        &setup,
        "hold",
        &["1", "--reason", "a", "--merge", "7", "--after", "ENG-7"],
    );
    setup.publish(&moved_to_done("ENG-7"));
    setup.publish(&linear_event(
        "linear.issue.state_changed",
        "ENG-7",
        json!({ "linear_id": "ENG-7-reopened", "from": "Done", "to": "In Progress" }),
    ));
    setup.until("inbox", |rows| rows.len() == 3);

    setup.publish(&closed_7(true, 400));

    setup.until("inbox", |rows| rows.len() == 4);
    std::thread::sleep(Duration::from_millis(1100));
    assert_eq!(held_as(&setup, "1")[0], "held");
}

#[test]
fn a_hold_after_a_linear_issue_already_done_releases_the_task_at_once() {
    let mut setup = Setup::new("hold-issue-done");
    setup.memory(0);
    fs::write(
        setup.dir.join("fake/linear"),
        json!({ "data": { "issue": { "state": { "name": "Done" } } } }).to_string(),
    )
    .unwrap();
    setup.publish(&requested(42));
    setup.start_with(
        Path::new(env!("CARGO_BIN_EXE_priory")),
        &[("LINEAR_API_KEY", "lin_api_test")],
    );
    setup.until("tasks", |rows| rows.len() == 1);

    person(&setup, "hold", &["1", "--reason", "a", "--after", "ENG-7"]);

    setup.until("tasks", |rows| rows[0][4] == "queued");
}

#[test]
fn a_hold_after_an_issue_reopened_since_it_was_done_stays_held() {
    let setup = queued_without_room("hold-issue-reopened");
    setup.publish(&moved_to_done("ENG-7"));
    setup.publish(&linear_event(
        "linear.issue.blockers",
        "ENG-7",
        json!({ "blockers": [] }),
    ));
    setup.until("inbox", |rows| rows.len() == 3);

    person(&setup, "hold", &["1", "--reason", "a", "--after", "ENG-7"]);
    std::thread::sleep(Duration::from_millis(1100));

    assert_eq!(held_as(&setup, "1")[0], "held");
}

#[test]
fn dropping_a_task_through_one_merge_ask_closes_its_other_merge_ask() {
    let setup = queued_without_room("hold-two-asks");
    person(
        &setup,
        "hold",
        &["1", "--reason", "a", "--merge", "7", "--merge", "8"],
    );
    setup.publish(&closed_7(false, 400));
    let mut closed_8 = closed_7(false, 401);
    closed_8.data["pull_request"] = json!(8);
    setup.publish(&closed_8);
    let asks = setup.until("asks", |rows| rows.len() == 2);

    person(&setup, "answer", &[&asks[0][0], "drop", "--revision", "1"]);

    assert_eq!(held_as(&setup, "1")[0], "dropped");
    assert_eq!(setup.rows("asks"), Vec::<Vec<String>>::new());
}

#[test]
fn cancelling_a_held_task_closes_its_merge_asks() {
    let setup = queued_without_room("hold-cancel-asks");
    person(&setup, "hold", &["1", "--reason", "a", "--merge", "7"]);
    setup.publish(&closed_7(false, 400));
    setup.until("asks", |rows| rows.len() == 1);

    person(&setup, "cancel", &["1"]);

    assert_eq!(setup.rows("asks"), Vec::<Vec<String>>::new());
}

#[test]
fn a_task_request_whose_hold_names_null_conditions_files_its_task_held() {
    let mut setup = Setup::new("hold-null");
    setup.memory(0);
    let mut request = requested(42);
    request.data["hold"] = json!({ "reason": "a", "after": null, "merge": null });
    setup.publish(&request);
    setup.start();

    setup.until("tasks", |rows| rows.len() == 1);
    assert_eq!(
        held_as(&setup, "1"),
        ["held", "held: a, until a person releases it"]
    );
}

#[test]
fn a_merge_hold_releases_the_task_when_its_pull_request_merges() {
    let setup = queued_without_room("hold-merge");
    let reply = person(
        &setup,
        "hold",
        &["1", "--reason", "needs the schema", "--merge", "7"],
    );
    setup.memory(60);
    std::thread::sleep(Duration::from_millis(1100));
    assert_eq!(held_as(&setup, "1")[0], "held");

    setup.publish(&closed_7(true, 400));

    assert_eq!(
        reply,
        "task 1 held: needs the schema, until github:owner/repo#7 merges, and asks if it closes unmerged\n"
    );
    setup.until("tasks", |rows| rows[0][4] == "running");
}

#[test]
fn a_pull_request_closed_unmerged_drops_or_asks_as_its_hold_says() {
    let setup = queued_without_room("hold-closed");
    setup.publish(&requested(43));
    setup.until("tasks", |rows| rows.len() == 2);
    let merge = ["--merge", "owner/repo#7", "--if-closed"];
    person(
        &setup,
        "hold",
        &[&["1", "--reason", "a"], &merge[..], &["drop"]].concat(),
    );
    person(
        &setup,
        "hold",
        &[&["2", "--reason", "b"], &merge[..], &["ask"]].concat(),
    );

    setup.publish(&closed_7(false, 400));

    setup.until("tasks", |rows| rows[0][4] == "dropped");
    assert_eq!(
        held_as(&setup, "1"),
        ["dropped", "github:owner/repo#7 closed without a merge"]
    );
    let asks = setup.until("asks", |rows| rows.len() == 1);
    assert_eq!(
        asks[0][1..7],
        [
            "2",
            "1",
            "Pull request github:owner/repo#7 closed without a merge, and task 2 was held until it merged: b. Release the task, or drop it?",
            r#"["release","drop"]"#,
            "-",
            "-"
        ]
    );
    assert_eq!(held_as(&setup, "2")[0], "held");

    person(
        &setup,
        "answer",
        &[&asks[0][0], "release", "--revision", "1"],
    );

    // The next tick gives the released task its reason to wait for room.
    assert_eq!(held_as(&setup, "2")[0], "queued");
}

#[test]
fn a_written_answer_on_a_hold_s_ask_keeps_the_hold_and_waits_for_the_task_s_next_run() {
    let setup = queued_without_room("hold-written");
    person(
        &setup,
        "hold",
        &[
            "1",
            "--reason",
            "b",
            "--merge",
            "owner/repo#7",
            "--if-closed",
            "ask",
        ],
    );
    setup.publish(&closed_7(false, 400));
    let asks = setup.until("asks", |rows| rows.len() == 1);
    let outbox = setup.rows("outbox");

    assert_eq!(
        refused_answer(&setup, "relase"),
        "priory answer: ask 1 takes one of: release, drop; did you mean release?\n"
    );
    assert_eq!(held_as(&setup, "1")[0], "held");
    assert_eq!(setup.rows("outbox"), outbox);

    let reply = person(
        &setup,
        "answer",
        &[&asks[0][0], "use the new schema", "--revision", "1"],
    );

    assert_eq!(
        reply,
        "ask 1: the text waits for the task's next run; its hold still takes one of: release, drop\n"
    );
    assert_eq!(held_as(&setup, "1")[0], "held");
    person(
        &setup,
        "answer",
        &[&asks[0][0], "release", "--revision", "1"],
    );
    assert_eq!(held_as(&setup, "1")[0], "queued");
    setup.memory(60);
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);
    let typed = setup.typed();
    assert!(
        typed[0].starts_with("Implement the issue.\n")
            && typed[0].contains("\nA person wrote on ask 1: use the new schema"),
        "{typed:?}"
    );
}

#[test]
fn a_blockers_hold_releases_the_task_when_its_issue_has_no_open_blocker_left() {
    let mut setup = Setup::new("hold-blockers");
    setup.memory(0);
    // A view event carries no blockers: the hold waits for an event that does.
    let mut source = linear_7("linear.issue.entered", &[]);
    source.data.as_object_mut().unwrap().remove("blockers");
    let mut request = requested(42);
    request.data["key"] = json!("linear:ENG-7");
    request.data["source"] = json!(source.id.to_string());
    setup.publish(&source);
    setup.publish(&request);
    setup.publish(&requested(43));
    setup.start();
    setup.until("tasks", |rows| rows.len() == 2);

    let reply = person(&setup, "hold", &["1", "--reason", "blocked", "--blockers"]);
    let refused = setup.priory(&["hold", "2", "--reason", "blocked", "--blockers"]);
    setup.memory(60);
    setup.publish(&linear_7("linear.issue.blockers", &["ENG-4"]));
    std::thread::sleep(Duration::from_millis(1100));
    assert_eq!(held_as(&setup, "1")[0], "held");
    setup.publish(&linear_7("linear.issue.blockers", &[]));

    assert_eq!(
        reply,
        "task 1 held: blocked, until linear:ENG-7 has no open blocker\n"
    );
    assert_eq!(
        String::from_utf8_lossy(&refused.stderr),
        "priory hold: task 2 comes from no Linear issue, so Priory cannot see its blockers\n"
    );
    setup.until("tasks", |rows| rows[0][4] == "running");
}

#[test]
fn under_released_a_blockers_hold_waits_for_the_blockers_release_to_complete() {
    let setup = held_on_an_unreleased_blocker("hold-blockers-released");
    the_blockers_release_completes(&setup);
    setup.until("tasks", |rows| rows[0][4] == "running");
}

#[test]
fn under_released_a_blockers_hold_survives_a_daemon_restart_until_the_release_completes() {
    let mut setup = held_on_an_unreleased_blocker("hold-blockers-restart");
    setup.crash();
    setup.start();
    // Give the restarted daemon time to judge its holds before checking that this one stays.
    std::thread::sleep(Duration::from_secs(2));
    assert_eq!(held_as(&setup, "1"), UNRELEASED);
    the_blockers_release_completes(&setup);
    setup.until("tasks", |rows| rows[0][4] == "running");
}

const UNRELEASED: [&str; 2] = [
    "held",
    "held: blocked, until linear:ENG-7 has no open blocker (ENG-3 is done, waits for a release)",
];

/// Task 1 on ENG-7, held on its blockers under `released`, once ENG-3 moved to Done before its
/// release shipped.
fn held_on_an_unreleased_blocker(name: &str) -> Setup {
    let mut setup = Setup::new(name);
    setup.memory(0);
    let mut source = linear_7("linear.issue.entered", &[]);
    source.data.as_object_mut().unwrap().remove("blockers");
    let mut request = requested(42);
    request.data["key"] = json!("linear:ENG-7");
    request.data["source"] = json!(source.id.to_string());
    setup.publish(&source);
    setup.publish(&request);
    setup.start();
    setup.until("tasks", |rows| rows.len() == 1);
    person(&setup, "hold", &["1", "--reason", "blocked", "--blockers"]);
    let factory = setup.dir.join("intake-factory/factory.toml");
    fs::create_dir_all(factory.parent().unwrap()).unwrap();
    fs::write(
        &factory,
        "name = \"demo\"\n\n[intake]\nlinear_blocker_closes = \"released\"\n",
    )
    .unwrap();
    setup.intake();
    setup.memory(60);

    // ENG-3 moves to Done when its pull request merges; its release has not shipped.
    let mut blocker = blocker_3(DONE);
    blocker["state"] = json!({ "name": "Done" });
    setup.answer_curl(&[
        ("query Issues", linear_page("issues", json!([blocker]))),
        ("query Comments", linear_page("comments", json!([]))),
        ("query Released", linear_page("issues", json!([]))),
        (
            "query Blocked",
            linear_page("issues", json!([blocked_7(&[])])),
        ),
    ]);
    setup.intake();
    // The reason names the blocker that waits for a release, so the hold is not silent.
    let deadline = Instant::now() + Duration::from_secs(20);
    while !held_as(&setup, "1")[1].contains("for a release") && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(held_as(&setup, "1"), UNRELEASED);
    setup
}

const DONE: &str = "2026-11-17T11:00:00.000Z";

/// ENG-3's release reaches a completed stage, which changes no issue.
fn the_blockers_release_completes(setup: &Setup) {
    let mut released = blocker_3(DONE);
    released["releases"] = json!({ "nodes": [
        { "id": "release-1", "completedAt": "2026-11-17T12:00:00.000Z" }
    ] });
    setup.answer_curl(&[
        ("query Issues", linear_page("issues", json!([]))),
        ("query Comments", linear_page("comments", json!([]))),
        ("query Released", linear_page("issues", json!([released]))),
        (
            "query Blocked",
            linear_page("issues", json!([blocked_7(&["completed"])])),
        ),
    ]);
    setup.intake();
}

/// ENG-3, last updated at `time`, which blocks ENG-7.
fn blocker_3(time: &str) -> serde_json::Value {
    json!({
        "id": "issue-3", "identifier": "ENG-3", "title": "Ship the export", "url": "https://linear.app/acme/issue/ENG-3",
        "createdAt": "2026-11-17T09:00:00.000Z", "updatedAt": time,
        "team": { "key": "ENG" }, "project": null, "state": { "name": "In Progress" },
        "labels": { "nodes": [] }, "creator": { "displayName": "sam" }, "history": { "nodes": [] },
        "inverseRelations": { "nodes": [], "pageInfo": { "hasNextPage": false } },
        "relations": { "nodes": [{ "type": "blocks", "relatedIssue": { "id": "issue-7" } }] }
    })
}

/// ENG-7, blocked by ENG-3, which is completed and in releases at the stages `stages`.
fn blocked_7(stages: &[&str]) -> serde_json::Value {
    let releases: Vec<_> = stages
        .iter()
        .map(|stage| json!({ "stage": { "type": stage } }))
        .collect();
    json!({
        "id": "issue-7", "identifier": "ENG-7", "title": "Fix the thing", "url": "https://linear.app/acme/issue/ENG-7",
        "createdAt": "2026-11-17T09:00:00.000Z", "updatedAt": "2026-11-17T09:00:00.000Z",
        "team": { "key": "ENG" }, "project": null, "state": { "name": "Todo" },
        "labels": { "nodes": [] }, "creator": { "displayName": "sam" },
        "inverseRelations": { "pageInfo": { "hasNextPage": false }, "nodes": [{
            "type": "blocks",
            "issue": { "identifier": "ENG-3", "state": { "type": "completed" },
                "releases": { "nodes": releases, "pageInfo": { "hasNextPage": false } } }
        }] }
    })
}

fn left_view() -> Message {
    let mut left = linear_7("linear.issue.left", &[]);
    left.data["view"] = json!("My loop backlog");
    left
}

#[test]
fn an_issue_that_leaves_the_view_before_its_task_ran_asks_to_drop_or_keep_it() {
    for (name, answer, state) in [
        ("left-view-drop", "drop", "dropped"),
        ("left-view-keep", "keep", "queued"),
    ] {
        let mut setup = Setup::new(name);
        setup.memory(0);
        let source = linear_7("linear.issue.entered", &[]);
        let mut request = requested(42);
        request.data["key"] = json!("linear:ENG-7");
        request.data["source"] = json!(source.id.to_string());
        setup.publish(&source);
        setup.publish(&request);
        setup.start();
        setup.until("tasks", |rows| rows.len() == 1);

        setup.publish(&left_view());

        let asks = setup.until("asks", |rows| rows.len() == 1);
        assert_eq!(
            [&*asks[0][1], &asks[0][3], &asks[0][4]],
            [
                "1",
                "ENG-7 left the view My loop backlog. Drop the task?",
                "[\"drop\",\"keep\"]"
            ],
            "{name}"
        );
        assert_eq!(
            held_as(&setup, "1"),
            [
                "held".to_owned(),
                "held: left the view My loop backlog, until a person answers whether to keep it"
                    .to_owned()
            ],
            "{name}"
        );

        person(&setup, "answer", &[&asks[0][0], answer, "--revision", "1"]);

        assert_eq!(held_as(&setup, "1")[0], state, "{name}");
        if answer == "drop" {
            assert_eq!(
                held_as(&setup, "1")[1],
                "dropped by a person after its issue left the view"
            );
        }
    }
}

#[test]
fn an_issue_that_enters_the_view_again_answers_keep_for_its_task() {
    let mut setup = Setup::new("left-view-entered");
    setup.memory(0);
    let source = linear_7("linear.issue.entered", &[]);
    let mut request = requested(42);
    request.data["key"] = json!("linear:ENG-7");
    request.data["source"] = json!(source.id.to_string());
    setup.publish(&source);
    setup.publish(&request);
    setup.start();
    setup.until("tasks", |rows| rows.len() == 1);
    setup.publish(&left_view());
    setup.until("asks", |rows| rows.len() == 1);

    let mut entered = linear_7("linear.issue.entered", &[]);
    entered.data["view"] = json!("My loop backlog");
    setup.publish(&entered);

    setup.until("tasks", |rows| rows[0][4] == "queued");
    assert!(setup.rows("asks").is_empty());
    let (answer, met): (String, String) = rusqlite::Connection::open(setup.dir.join("priory.db"))
        .unwrap()
        .query_row(
            "SELECT asks.answer, holds.met_as FROM holds JOIN asks ON asks.id = holds.ask",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(
        [answer.as_str(), &met],
        ["keep", "ENG-7 entered the view My loop backlog again"]
    );
}

#[test]
fn an_issue_that_enters_another_view_leaves_the_ask_of_the_view_it_left() {
    let mut setup = Setup::new("left-view-other");
    setup.memory(0);
    let source = linear_7("linear.issue.entered", &[]);
    let mut request = requested(42);
    request.data["key"] = json!("linear:ENG-7");
    request.data["source"] = json!(source.id.to_string());
    setup.publish(&source);
    setup.publish(&request);
    setup.start();
    setup.until("tasks", |rows| rows.len() == 1);
    setup.publish(&left_view());
    setup.until("asks", |rows| rows.len() == 1);

    for view in ["Triage", "My loop backlog"] {
        let mut entered = linear_7("linear.issue.entered", &[]);
        entered.data["view"] = json!(view);
        setup.publish(&entered);
    }

    setup.until("tasks", |rows| rows[0][4] == "queued");
    let met: String = rusqlite::Connection::open(setup.dir.join("priory.db"))
        .unwrap()
        .query_row("SELECT met_as FROM holds", [], |row| row.get(0))
        .unwrap();
    assert_eq!(met, "ENG-7 entered the view My loop backlog again");
}

#[test]
fn an_issue_moved_to_another_team_keeps_its_task_and_events() {
    let mut setup = Setup::new("linear-team-move");
    setup.memory(0);
    let mut request = requested(42);
    request.data["key"] = json!("linear:ENG-7");
    setup.publish(&request);
    setup.start();
    setup.until("tasks", |rows| rows.len() == 1);

    let mut moved = Message::new(
        "linear.issue.updated",
        json!({ "issue": "OPS-3", "linear_id": "history-1", "team": "OPS", "state": "Todo",
                "changed": ["identifier"], "previous_issue": "ENG-7" }),
    )
    .subject("OPS-3");
    moved.data["description"] = json!(null);
    setup.publish(&moved);
    setup.publish(
        &Message::new(
            "linear.comment.created",
            json!({ "issue": "OPS-3", "linear_id": "comment-1", "body": "Not before Monday" }),
        )
        .subject("OPS-3"),
    );

    let inbox = setup.until("inbox", |rows| rows.len() == 3);
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    let routed: Vec<(String, Option<i64>)> = db
        .prepare("SELECT type, task FROM inbox ORDER BY seq")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(
        routed[1..],
        [
            ("linear.issue.updated".to_owned(), Some(1)),
            ("linear.comment.created".to_owned(), Some(1)),
        ],
        "{inbox:?}"
    );
    let resources = |table: &str| -> Vec<String> {
        db.prepare(&format!("SELECT resource FROM {table} WHERE task = 1"))
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    };
    let key: String = db
        .query_row("SELECT key FROM tasks WHERE id = 1", [], |row| row.get(0))
        .unwrap();
    assert_eq!(key, "linear:OPS-3");
    assert_eq!(resources("owns"), ["linear:OPS-3"]);
    assert_eq!(resources("subscriptions"), ["linear:OPS-3"]);
}

#[test]
fn an_issue_that_leaves_the_view_wakes_its_asleep_task() {
    let mut setup = Setup::new("left-view-asleep");
    setup.calls(&[wait(json!({ "type": "time", "until": "1 hour" }))]);
    let mut request = requested(42);
    request.data["key"] = json!("linear:ENG-7");
    setup.publish(&request.subject("linear:ENG-7"));
    setup.start();
    setup.until("runs", |rows| rows.len() == 1 && rows[0][7] == "asleep");

    setup.publish(&left_view().time(herdr_bus::Timestamp::now()));

    let inbox = setup.until("inbox", |rows| rows.len() == 2);
    assert_eq!(inbox[1][4], "woke");
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    assert!(
        unmarked(&setup.typed()[1]).starts_with("linear.issue.left ENG-7 {"),
        "{:?}",
        setup.typed()
    );
    assert!(setup.rows("asks").is_empty());
}

#[test]
fn a_blockers_hold_stays_when_the_newest_blockers_are_unknown() {
    let mut setup = Setup::new("hold-blockers-unknown");
    setup.memory(0);
    let source = linear_7("linear.issue.blockers", &[]);
    let mut request = requested(42);
    request.data["key"] = json!("linear:ENG-7");
    request.data["source"] = json!(source.id.to_string());
    setup.publish(&source);
    let mut unknown = linear_7("linear.issue.blockers", &[]);
    unknown.data["blockers"] = json!(null);
    setup.publish(&unknown);
    setup.publish(&request);
    setup.start();
    setup.until("tasks", |rows| rows.len() == 1);

    let reply = person(&setup, "hold", &["1", "--reason", "blocked", "--blockers"]);

    assert_eq!(
        reply,
        "task 1 held: blocked, until linear:ENG-7 has no open blocker\n"
    );
    assert_eq!(held_as(&setup, "1")[0], "held");
}

#[test]
fn a_close_that_does_not_say_whether_it_merged_asks_rather_than_drops() {
    let setup = queued_without_room("hold-merged-unknown");
    person(
        &setup,
        "hold",
        &["1", "--reason", "a", "--merge", "7", "--if-closed", "drop"],
    );

    setup.publish(&on_pull(
        "github.pull_request.closed",
        json!({ "merged": null, "github_id": 400, "head_branch": "feature" }),
    ));

    let asks = setup.until("asks", |rows| rows.len() == 1);
    assert_eq!(
        asks[0][3],
        "Pull request github:owner/repo#7 closed, and GitHub no longer says whether it merged, and task 1 was held until it merged: a. Release the task, or drop it?"
    );
    assert_eq!(held_as(&setup, "1")[0], "held");
}
