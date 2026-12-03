use super::*;

#[test]
fn a_say_sent_as_a_task_ships_is_typed_before_green_checks_end_it() {
    let setup = gated("say-green");
    setup.calls(&[serde_json::Value::Null, serde_json::Value::Null]);
    setup.hold("hold-stop");
    assert!(setup.priory(&["say", "1", "Hold on."]).status.success());
    setup.until("outbox", |_| {
        setup
            .typed()
            .iter()
            .any(|text| text.starts_with("A person says: Hold on."))
    });
    // The run is in its turn, so this one waits in the outbox.
    assert!(setup.priory(&["say", "1", "And this."]).status.success());

    setup.publish(&check(1, 0));
    setup.until("inbox", |rows| rows.len() == 3);
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(
        setup.rows("tasks")[0][4],
        "running",
        "the said turn goes on"
    );
    setup.release("hold-stop");

    setup.until("tasks", |rows| rows[0][4] == "done");
    let typed = setup.typed();
    assert!(
        typed
            .iter()
            .any(|text| text.contains("A person says: And this.")),
        "{typed:?}"
    );
    setup.gone("priory-1");
    let runs = setup.rows("runs");
    assert_eq!(runs.len(), 3, "{runs:?}");
    assert_eq!(runs[2][7], "done", "{runs:?}");
}

#[test]
fn a_say_left_unread_on_a_done_task_opens_the_first_prompt_when_an_event_reopens_it() {
    let setup = gated("say-reopen-carry");
    setup.publish(&check(1, 0));
    setup.until("tasks", |rows| rows[0][4] == "done");
    // The row a gate's verdict leaves when it ends a task before its run read a say.
    rusqlite::Connection::open(setup.dir.join("priory.db"))
        .unwrap()
        .execute_batch(
            "INSERT INTO outbox (task, text, wakes) VALUES (1, 'A person says: Also the docs.', 1)",
        )
        .unwrap();
    // The comment comes after the task was done, to the second.
    std::thread::sleep(Duration::from_millis(1100));

    setup.publish(&commented());

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 3);
    let typed = setup.typed();
    assert!(
        typed[2].starts_with("Feedback reopened this done task as generation 2"),
        "{typed:?}"
    );
    assert!(
        typed[2].contains("\nA person says: Also the docs."),
        "{typed:?}"
    );
}

#[test]
fn a_say_queued_before_a_task_is_dropped_opens_the_revived_runs_first_prompt() {
    let mut setup = Setup::with_workflow("say-revive-carry", STEPS);
    setup.calls(&[result("ready")]);
    setup.hold("hold-stop");
    setup.publish(&requested(42));
    setup.start();
    setup.written("fake/tools.log");
    assert!(
        setup
            .priory(&["say", "1", "Keep the old API."])
            .status
            .success()
    );
    let cancelled = setup.priory(&["cancel", "1"]);
    assert!(cancelled.status.success(), "{cancelled:?}");
    setup.until("tasks", |rows| rows[0][4] == "dropped");
    setup.release("hold-stop");
    setup.gone("priory-1");

    let revived = setup.priory(&["revive", "1"]);

    assert!(revived.status.success(), "{revived:?}");
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    let typed = setup.typed();
    assert!(
        typed[1].starts_with("A person revived this task as generation 2"),
        "{typed:?}"
    );
    assert!(
        typed[1].contains("\nA person says: Keep the old API."),
        "{typed:?}"
    );
}
