//! A pause holds a task whose hold lifts, that a person revives or that feedback reopens, until
//! `priory unpause` (docs/daemon/desk.md#pause).

use super::*;

const PAUSED: &str = "waits: priory is paused: budget";

/// Starts task 1, pauses priory, and holds the task mid-turn with `flags`, so its hold resumes it
/// `ready`.
fn held_mid_turn(setup: &mut Setup, others: usize, flags: &[&str]) {
    setup.hold("hold-stop");
    setup.publish(&requested(42));
    setup.go();
    setup.until("outbox", |rows| with(rows, 3, "confirmed") == 1);
    person(setup, "pause", &["budget"]);
    for issue in (43..).take(others) {
        setup.publish(&requested(issue));
    }
    setup.until("tasks", |rows| rows.len() == 1 + others);
    let args = [&["1", "--reason", "later", "--now"], flags].concat();
    person(setup, "hold", &args);
    setup.gone("priory-1");
    setup.release("hold-stop");
}

/// Asserts task 1 is ready and waits on the pause with one run, then unpauses and sees it run.
fn waits_for_unpause(setup: &Setup) {
    setup.until("tasks", |rows| {
        rows[0][4] == "ready" && rows[0][7] == PAUSED
    });
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(held_as(setup, "1"), ["ready", PAUSED]);
    assert_eq!(setup.rows("runs").len(), 1);

    person(setup, "unpause", &[]);

    setup.until("runs", |rows| rows.len() == 2);
}

#[test]
fn paused_holds_a_task_whose_time_hold_lifts() {
    let mut setup = Setup::new("paused-until");
    held_mid_turn(&mut setup, 0, &["--until", "2 seconds"]);
    waits_for_unpause(&setup);
}

#[test]
fn paused_holds_a_task_whose_task_hold_lifts() {
    let mut setup = Setup::new("paused-after");
    held_mid_turn(&mut setup, 1, &["--after", "2"]);
    std::thread::sleep(Duration::from_millis(1100));
    assert_eq!(held_as(&setup, "1")[0], "held");
    person(&setup, "cancel", &["2"]);
    waits_for_unpause(&setup);
}

#[test]
fn paused_holds_a_task_whose_merge_hold_lifts() {
    let mut setup = Setup::new("paused-merge");
    held_mid_turn(&mut setup, 0, &["--merge", "7"]);
    std::thread::sleep(Duration::from_millis(1100));
    assert_eq!(held_as(&setup, "1")[0], "held");
    setup.publish(&closed_7(true, 400));
    waits_for_unpause(&setup);
}

#[test]
fn paused_holds_a_revived_task_until_unpause() {
    let mut setup = Setup::with_workflow("paused-revive", STEPS);
    setup.calls(&[result("hopeless"), result("ready")]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "dropped")
    });
    setup.gone("priory-1");
    person(&setup, "pause", &["budget"]);

    let revived = person(&setup, "revive", &["1"]);

    assert_eq!(
        revived,
        "task 1 is ready at plan, generation 2; waits: priory is paused: budget, until priory unpause\n"
    );
    waits_for_unpause(&setup);
}

#[test]
fn a_revive_onto_a_human_step_leaves_the_answer_free_to_start_the_task_while_paused() {
    let mut setup = Setup::with_workflow("paused-revive-asleep", STEPS);
    setup.calls(&[result("hopeless"), result("passed")]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "dropped")
    });
    setup.gone("priory-1");
    person(&setup, "pause", &["budget"]);

    person(&setup, "revive", &["1", "--step", "approve"]);
    let asks = setup.until("asks", |rows| rows.len() == 1);
    assert_eq!(held_as(&setup, "1")[0], "asleep");
    person(
        &setup,
        "answer",
        &[&asks[0][0], "approved", "--revision", "1"],
    );

    setup.until("runs", |rows| rows.len() == 2);
}

#[test]
fn paused_holds_a_done_task_that_feedback_reopens_until_unpause() {
    let mut setup = Setup::new("paused-reopen");
    setup.calls(&[result("passed")]);
    setup.publish(&requested(42).subject("github:owner/repo#42"));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "done")
    });
    person(&setup, "pause", &["budget"]);
    // The comment comes after the task was done, to the second.
    std::thread::sleep(Duration::from_millis(1100));

    let comment = Message::new(
        "github.issues.comment",
        json!({ "repo": "owner/repo", "issue": 42, "actor": "ana", "body": "Still broken.",
                "url": "u", "github_id": 901 }),
    )
    .subject("owner/repo#42");
    setup.publish(&comment.time(herdr_bus::Timestamp::now()));

    waits_for_unpause(&setup);
}
