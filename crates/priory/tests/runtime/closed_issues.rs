use super::*;

/// A Linear state change of `issue` to `to`, of state type `to_type`.
fn moved(issue: &str, to: &str, to_type: &str) -> Message {
    linear_event(
        "linear.issue.state_changed",
        issue,
        json!({ "linear_id": format!("{issue}-{to}"), "from": "Todo", "to": to, "to_type": to_type }),
    )
}

/// Requests a held task with key `cli:<key>` about the Linear issue `issue`.
fn requested_for(setup: &Setup, key: &str, issue: &str) {
    requested_with(setup, key, issue, &[]);
}

/// `requested_for` with the request's `extra` arguments.
fn requested_with(setup: &Setup, key: &str, issue: &str, extra: &[&str]) {
    let factory = setup.dir.join("factory");
    let output = setup.priory(
        &[
            "request",
            factory.to_str().unwrap(),
            "--workflow",
            "implement",
            "--key",
            key,
            "--issue",
            issue,
            "--hold",
            "waits for a person",
            "--repo",
            "owner/repo",
        ]
        .iter()
        .chain(extra)
        .chain(&["Fix the thing"])
        .copied()
        .collect::<Vec<_>>(),
    );
    assert!(output.status.success(), "{output:?}");
}

/// A running daemon with task 1 keyed `linear:<issue>`, held by a person.
fn held_on(name: &str, issue: &str) -> Setup {
    let mut setup = Setup::new(name);
    setup.memory(0);
    setup.publish(&linear_requested(issue, "source"));
    setup.start();
    setup.until("tasks", |rows| rows.len() == 1);
    person(&setup, "hold", &["1", "--reason", "waits for a person"]);
    setup
}

#[test]
fn a_held_cli_task_for_an_issue_drops_when_the_issue_is_canceled() {
    let mut setup = Setup::new("closed-issue-cli");
    requested_for(&setup, "OPS-12", "ENG-7");
    setup.start();
    setup.until("tasks", |rows| rows.len() == 1 && rows[0][4] == "held");

    setup.publish(&moved("ENG-7", "Canceled", "canceled"));

    setup.until("tasks", |rows| rows[0][4] == "dropped");
    assert_eq!(
        held_as(&setup, "1")[1],
        "dropped: its issue ENG-7 moved to Canceled"
    );
    let inbox = setup.rows("inbox");
    assert_eq!(inbox.last().unwrap()[4], "kept", "{inbox:?}");
}

#[test]
fn a_held_linear_task_drops_when_its_issue_is_done() {
    let setup = held_on("closed-issue-done", "ENG-8");

    setup.publish(&moved("ENG-8", "Done", "completed"));

    setup.until("tasks", |rows| rows[0][4] == "dropped");
    assert_eq!(
        held_as(&setup, "1")[1],
        "dropped: its issue ENG-8 moved to Done"
    );
}

#[test]
fn a_task_requested_for_an_issue_already_done_is_dropped() {
    let mut setup = Setup::new("closed-issue-before");
    setup.publish(&moved("ENG-9", "Done", "completed"));
    requested_for(&setup, "late", "ENG-9");

    setup.start();

    setup.until("tasks", |rows| rows.len() == 1 && rows[0][4] == "dropped");
    assert_eq!(
        held_as(&setup, "1")[1],
        "dropped: its issue ENG-9 was already Done"
    );
}

#[test]
fn a_held_task_stays_held_when_its_issue_goes_back_to_todo() {
    let setup = held_on("closed-issue-todo", "ENG-10");

    setup.publish(&moved("ENG-10", "Todo", "unstarted"));

    // The drop runs in the transaction that records the event, so its row shows the decision.
    setup.until("inbox", |rows| rows.len() == 2);
    assert_eq!(held_as(&setup, "1")[0], "held");
}

#[test]
fn a_running_task_keeps_its_run_when_its_issue_is_canceled() {
    let mut setup = Setup::new("closed-issue-running");
    setup.calls(&[json!([bash("ls")])]);
    setup.hold("hold-call");
    setup.publish(&linear_requested("ENG-7", "source"));
    setup.start();
    setup.written("fake/submitted");

    setup.publish(&moved("ENG-7", "Canceled", "canceled"));

    setup.until("inbox", |rows| rows.len() == 2 && rows[1][4] == "kept");
    assert_eq!(held_as(&setup, "1")[0], "running");
    setup.release("hold-call");
    setup.replied(1);
}

#[test]
fn an_asleep_task_whose_pull_request_merged_survives_its_issue_done() {
    let mut setup = Setup::new("closed-issue-merged");
    setup.calls(&[wait(json!({ "type": "time", "until": "1 hour" }))]);
    setup.publish(&linear_requested("ENG-7", "source"));
    setup.start();
    setup.until("runs", |rows| rows.len() == 1 && rows[0][7] == "asleep");
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.execute(
        "INSERT INTO pull_requests (task, resource, branch, base, state)
         VALUES (1, 'github:owner/repo#7', 'priory/1', 'main', 'merged')",
        [],
    )
    .unwrap();

    setup.publish(&moved("ENG-7", "Done", "completed"));

    setup.until("inbox", |rows| rows.len() == 2);
    assert_ne!(held_as(&setup, "1")[0], "dropped");
}

/// `moved` at `time`, from the intake's baseline when `baseline`.
fn moved_at(
    issue: &str,
    to: &str,
    to_type: &str,
    time: herdr_bus::Timestamp,
    baseline: bool,
) -> Message {
    let mut message = moved(issue, to, to_type);
    message.data["linear_id"] = json!(format!("{issue}-{to}-{time}"));
    message.data["time"] = json!(time.to_string());
    message.data["baseline"] = json!(baseline);
    message
}

/// Gives task 1 the claim `resource`, as a run does, while the daemon runs.
fn owns(setup: &Setup, resource: &str) {
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.execute(
        "INSERT INTO owns (task, resource) VALUES (1, ?1)",
        [resource],
    )
    .unwrap();
}

#[test]
fn a_task_held_on_another_tasks_pull_request_drops_when_its_issue_is_canceled() {
    let mut setup = Setup::new("closed-issue-merge-hold");
    requested_with(&setup, "OPS-15", "ENG-15", &["--merge", "owner/repo#7"]);
    setup.start();
    setup.until("tasks", |rows| rows.len() == 1 && rows[0][4] == "held");

    setup.publish(&moved("ENG-15", "Canceled", "canceled"));

    setup.until("tasks", |rows| rows[0][4] == "dropped");
    assert_eq!(
        held_as(&setup, "1")[1],
        "dropped: its issue ENG-15 moved to Canceled"
    );
}

#[test]
fn a_task_asleep_on_its_own_issue_reaching_done_wakes_and_is_not_dropped() {
    let mut setup = Setup::new("closed-issue-wait");
    setup.calls(&[wait(
        json!({ "type": "linear_state", "issue": "ENG-16", "state": "Done" }),
    )]);
    setup.publish(&linear_requested("ENG-16", "source"));
    setup.start();
    setup.until("runs", |rows| rows.len() == 1 && rows[0][7] == "asleep");

    setup.publish(&moved("ENG-16", "Done", "completed"));

    setup.until("runs", |rows| rows.len() == 2);
    assert_ne!(held_as(&setup, "1")[0], "dropped");
}

#[test]
fn a_task_a_comment_requested_on_a_done_issue_is_not_dropped() {
    let mut setup = Setup::new("closed-issue-comment");
    setup.memory(0);
    setup.publish(&moved("ENG-17", "Done", "completed"));
    setup.publish(&linear_requested("ENG-17", "comment-17"));

    setup.start();

    setup.until("tasks", |rows| rows.len() == 1);
    assert_eq!(held_as(&setup, "1")[0], "queued");
}

#[test]
fn a_baseline_or_older_done_after_a_reopen_drops_nothing() {
    let setup = held_on("closed-issue-reopened", "ENG-18");
    let now = herdr_bus::Timestamp::now();
    let hour_ago = now - jiff::SignedDuration::from_hours(1);
    setup.publish(&moved_at("ENG-18", "Todo", "unstarted", now, false));

    setup.publish(&moved_at("ENG-18", "Done", "completed", now, true));
    setup.publish(&moved_at("ENG-18", "Done", "completed", hour_ago, false));

    setup.until("inbox", |rows| rows.len() == 4);
    assert_eq!(held_as(&setup, "1")[0], "held");
}

#[test]
fn a_task_held_on_overlap_after_its_run_drops_when_its_issue_is_canceled() {
    let mut request = requested(43);
    request.data["issue"] = json!("ENG-21");
    let setup = super::overlap::overlapping_as(
        "closed-issue-overlap",
        &request,
        "name = \"demo\"",
        |_| {},
        |setup| {
            setup.commit(2, "shared.txt");
        },
    );
    setup.until("tasks", |rows| {
        rows.iter().any(|row| row[0] == "2" && row[4] == "held")
    });
    // Its run claimed its branch, as every run does before it pushes.
    let branches: i64 = rusqlite::Connection::open(setup.dir.join("priory.db"))
        .unwrap()
        .query_row(
            "SELECT count(*) FROM owns WHERE task = 2 AND resource GLOB 'github:owner/repo@*'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(branches, 1);

    setup.publish(&moved("ENG-21", "Canceled", "canceled"));

    setup.until("tasks", |rows| {
        rows.iter().any(|row| row[0] == "2" && row[4] == "dropped")
    });
    assert_eq!(
        held_as(&setup, "2")[1],
        "dropped: its issue ENG-21 moved to Canceled"
    );
}

#[test]
fn a_task_whose_branch_has_a_pull_request_the_inbox_saw_is_not_dropped() {
    let setup = held_on("closed-issue-branch", "ENG-19");
    owns(&setup, "github:owner/repo@priory/1-fix");
    rusqlite::Connection::open(setup.dir.join("priory.db"))
        .unwrap()
        .execute(
            "INSERT INTO inbox (id, type, subject, time, data, links, outcome) VALUES
               ('opened-9', 'github.pull_request.opened', 'owner/repo#9', '2026-11-17T10:00:00Z',
                json_object('repo', 'owner/repo', 'pull_request', 9,
                  'head_branch', 'priory/1-fix'), '[]', 'ignored')",
            [],
        )
        .unwrap();

    setup.publish(&moved("ENG-19", "Done", "completed"));

    setup.until("inbox", |rows| rows.len() == 3);
    let claimed: i64 = rusqlite::Connection::open(setup.dir.join("priory.db"))
        .unwrap()
        .query_row("SELECT count(*) FROM pull_requests", [], |row| row.get(0))
        .unwrap();
    assert_eq!(claimed, 0);
    assert_eq!(held_as(&setup, "1")[0], "held");
}

#[test]
fn a_close_with_no_time_drops_nothing() {
    let setup = held_on("closed-issue-no-time", "ENG-22");
    let mut canceled = moved("ENG-22", "Canceled", "canceled");
    canceled.data.as_object_mut().unwrap().remove("time");

    setup.publish(&canceled);

    setup.until("inbox", |rows| rows.len() == 2);
    assert_eq!(held_as(&setup, "1")[0], "held");
}

#[test]
fn a_task_requested_after_a_done_with_a_malformed_time_is_not_dropped() {
    let mut setup = Setup::new("closed-issue-bad-time");
    let mut done = moved("ENG-23", "Done", "completed");
    done.data["time"] = json!("not a time");
    setup.publish(&done);
    requested_for(&setup, "bad-time", "ENG-23");

    setup.start();

    setup.until("tasks", |rows| rows.len() == 1);
    assert_eq!(held_as(&setup, "1")[0], "held");
}

#[test]
fn a_task_its_issue_done_requested_survives_the_move_to_released() {
    let mut setup = Setup::new("closed-issue-released");
    setup.memory(0);
    let done = moved("ENG-20", "Done", "completed");
    setup.publish(&done);
    setup.publish(&linear_requested("ENG-20", &done.id.to_string()));
    setup.start();
    setup.until("tasks", |rows| rows.len() == 1);

    setup.publish(&moved("ENG-20", "Released", "completed"));

    setup.until("inbox", |rows| rows.len() == 3);
    assert_eq!(held_as(&setup, "1")[0], "queued");
}
