//! A task that only waits on a pull request does not count as active on it: the task that made
//! it still reopens on a say or feedback, and the wait still fires
//! (docs/daemon/waits.md#a-wait-claims-no-work).

use super::red_ci::{an_hour, done_green, publish_routed};
use super::*;

/// Task 1 made pull request 7 and is done on green checks; task 2, for issue 8, sleeps on a wait
/// for its merge. `later` are the turns after task 2's wait.
fn waited_on(name: &str, later: &[serde_json::Value]) -> Setup {
    let mut calls = vec![wait(on_pull_7("pull_request"))];
    calls.extend_from_slice(later);
    let setup = done_green(name, &calls);
    setup.publish(&requested(8));
    setup.until("runs", |rows| rows.len() == 2 && rows[1][7] == "asleep");
    std::thread::sleep(Duration::from_millis(1100));
    setup
}

/// Asserts task 2 still sleeps on its wait for the merge.
fn still_waits(setup: &Setup) {
    assert_eq!(setup.rows("tasks")[1][4], "asleep");
    let waits = setup.rows("waits");
    assert!(
        waits
            .iter()
            .any(|row| row[3..5] == ["pull_request", "github:owner/repo#7"]),
        "{waits:?}"
    );
}

#[test]
fn a_say_reopens_the_task_that_made_the_pull_request_while_another_waits_on_it() {
    let setup = waited_on("waiter-say", &[an_hour()]);

    let said = setup.priory(&["say", "1", "Fix the empty case."]);

    assert!(said.status.success(), "{said:?}");
    setup.until("runs", |rows| rows.len() == 3 && rows[2][7] != "-");
    assert_eq!(setup.rows("runs")[2][1], "1");
    still_waits(&setup);
}

#[test]
fn a_review_reopens_the_task_that_made_the_pull_request_and_fires_the_waiters_wait() {
    let setup = waited_on("waiter-review", &[an_hour(), an_hour()]);
    let review = on_pull(
        "github.pull_request_review.submitted",
        json!({ "state": "changes_requested", "actor": "ana", "github_id": 310 }),
    )
    .time(herdr_bus::Timestamp::now());

    setup.publish(&review);

    setup.until("runs", |rows| rows.len() == 4 && rows[3][7] != "-");
    let inbox = setup.rows("inbox");
    assert_eq!(inbox[4][3..5], ["1", "reopened"], "{inbox:?}");
    let runs = setup.rows("runs");
    let mut woken: Vec<&str> = runs[2..].iter().map(|row| row[1].as_str()).collect();
    woken.sort();
    assert_eq!(woken, ["1", "2"], "{runs:?}");
    assert!(
        setup
            .typed()
            .iter()
            .any(|text| text.starts_with("Feedback reopened this done task as generation 2")),
        "{:?}",
        setup.typed()
    );
}

#[test]
fn a_conflict_on_a_done_tasks_pull_request_wakes_no_task_that_waits_on_it() {
    let setup = waited_on("waiter-conflict", &[]);
    let conflicted = on_pull(
        "github.pull_request.conflicted",
        json!({ "url": "https://github.com/owner/repo/pull/7", "base_sha": "bbb0000000000000000000000000000000000000" }),
    );

    publish_routed(&setup, &[conflicted]);

    assert_eq!(setup.rows("runs").len(), 2);
    assert_eq!(setup.rows("tasks")[0][4], "done");
    still_waits(&setup);
}

#[test]
fn the_merge_fires_the_wait_of_the_task_that_waits_on_it() {
    let setup = waited_on("waiter-merge", &[an_hour()]);

    setup.publish(&closed());

    setup.until("runs", |rows| rows.len() == 3 && rows[2][7] != "-");
    assert_eq!(setup.rows("runs")[2][1], "2");
    let typed = setup.typed();
    assert!(
        typed
            .last()
            .unwrap()
            .starts_with("github.pull_request.closed owner/repo#7"),
        "{typed:?}"
    );
    assert_eq!(setup.rows("tasks")[0][4], "done");
}

#[test]
fn a_say_is_refused_while_a_waiter_also_took_over_or_subscribes_to_the_pull_request() {
    let setup = waited_on("waiter-works", &[]);
    let refused = |why: &str| {
        let said = setup.priory(&["say", "1", "Fix the empty case."]);
        assert!(!said.status.success(), "{why}: {said:?}");
        let error = String::from_utf8_lossy(&said.stderr);
        assert!(
            error.contains("task 2 is already active on github:owner/repo#7"),
            "{why}: {error}"
        );
    };

    setup.edit(
        "INSERT INTO pull_requests (task, resource, branch, base)
         VALUES (2, 'github:owner/repo#7', 'priory/1', 'main')",
    );
    refused("took over");
    setup.edit("DELETE FROM pull_requests WHERE task = 2");
    setup.edit("INSERT INTO subscriptions (task, resource) VALUES (2, 'github:owner/repo#7')");
    refused("subscribes");

    assert_eq!(setup.rows("runs").len(), 2);
}
