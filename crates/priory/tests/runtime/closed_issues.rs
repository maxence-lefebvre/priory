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
    let factory = setup.dir.join("factory");
    let output = setup.priory(&[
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
        "Fix the thing",
    ]);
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
    requested_for(&setup, "AGE-734", "ENG-7");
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

    setup.until("inbox", |rows| rows.len() == 2);
    std::thread::sleep(Duration::from_millis(1100));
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
    std::thread::sleep(Duration::from_millis(1100));
    assert_ne!(held_as(&setup, "1")[0], "dropped");
}
