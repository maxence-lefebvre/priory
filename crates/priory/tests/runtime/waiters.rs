//! A task that only waits on a pull request does not count as active on it: the task that made
//! it still reopens on a say or feedback, and the wait still fires
//! (docs/daemon/waits.md#a-wait-claims-no-work).

use super::red_ci::{an_hour, done_green, made, publish_routed};
use super::*;

/// Task 1 made pull request 7 and is done on green checks; task 2, for issue 8, sleeps on a wait
/// for its merge. `later` are the turns after task 2's wait.
fn waited_on(name: &str, later: &[serde_json::Value]) -> Setup {
    waited_on_by(name, "pull_request", later)
}

/// As `waited_on`, with task 2 waiting on a condition of `kind` on pull request 7.
fn waited_on_by(name: &str, kind: &str, later: &[serde_json::Value]) -> Setup {
    let mut calls = vec![wait(on_pull_7(kind))];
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
    // The two runs start at once, so task 1's may get its prompt after task 2's run ended.
    let reopened = setup.typed_with("Feedback reopened this done task as generation 2");
    assert!(
        unmarked(&reopened).starts_with("Feedback reopened this done task as generation 2"),
        "{reopened:?}"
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
        unmarked(typed.last().unwrap()).starts_with("github.pull_request.closed owner/repo#7"),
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

/// Asserts `priory <args>` fails with `why` in its error.
fn refused(setup: &Setup, args: &[&str], why: &str) {
    let out = setup.priory(args);
    assert!(!out.status.success(), "{out:?}");
    let error = String::from_utf8_lossy(&out.stderr);
    assert!(error.contains(why), "{error}");
}

#[test]
fn a_say_is_refused_while_another_task_waits_on_the_checks_of_the_pull_request() {
    let setup = waited_on_by("waiter-checks", "checks", &[]);

    refused(
        &setup,
        &["say", "1", "Fix the empty case."],
        "task 2 is already active on github:owner/repo#7",
    );
}

#[test]
fn a_revive_is_refused_while_the_task_that_took_its_work_over_waits_for_the_merge() {
    let setup = waited_on("waiter-taker", &[]);
    setup.edit("UPDATE tasks SET state = 'dropped' WHERE id = 1");
    setup.edit("INSERT INTO relations (task, kind, other, by) VALUES (2, 'takes-up', 1, 'agent')");

    refused(
        &setup,
        &["revive", "1"],
        "task 2 is already active on github:owner/repo#7",
    );
}

#[test]
fn a_comment_reopens_the_maker_and_not_a_done_task_that_once_waited_on_the_pull_request() {
    let setup = waited_on(
        "waiter-past",
        &[wait(on_pull_7("pull_request")), an_hour(), an_hour()],
    );
    setup.edit(
        "UPDATE waits SET withdrawn = 1, withdrawn_reason = 'moved-on' WHERE task = 2 AND fired IS NULL",
    );
    setup.edit(
        "UPDATE tasks SET state = 'done', changed = strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-1 minute')
         WHERE id = 2",
    );
    setup.publish(&requested(9));
    setup.until("runs", |rows| rows.len() == 3 && rows[2][7] == "asleep");
    std::thread::sleep(Duration::from_millis(1100));

    setup.publish(&commented());

    setup.until("inbox", |rows| {
        rows.last()
            .is_some_and(|row| row[1] == "github.pull_request.comment")
    });
    let inbox = setup.rows("inbox");
    assert_eq!(inbox.last().unwrap()[3..5], ["1", "reopened"], "{inbox:?}");
}

#[test]
fn a_waiter_that_ended_revives_while_the_task_that_made_the_pull_request_works_again() {
    let setup = waited_on("waiter-revived", &[an_hour(), an_hour()]);
    assert!(setup.priory(&["say", "1", "Fix it."]).status.success());
    setup.until("runs", |rows| rows.len() == 3 && rows[2][7] == "asleep");
    assert!(setup.priory(&["cancel", "2"]).status.success());
    setup.until("tasks", |rows| rows[1][4] == "dropped");

    let revived = setup.priory(&["revive", "2"]);

    assert!(revived.status.success(), "{revived:?}");
}

#[test]
fn a_late_comment_on_a_closed_pull_request_stays_with_a_waiter_that_subscribed_to_it() {
    let setup = waited_on("waiter-closed", &[an_hour(), an_hour()]);
    setup.edit(
        "INSERT INTO subscriptions (task, resource, chosen) VALUES (2, 'github:owner/repo#7', 1)",
    );
    let mut close = closed().time(herdr_bus::Timestamp::now());
    close.data["merged"] = json!(false);
    close.data["open"] = json!(false);
    setup.publish(&close);
    setup.until("runs", |rows| rows.len() == 3 && rows[2][7] == "asleep");
    let mut late = commented();
    late.data["open"] = json!(false);
    late.data["pull_state"] = json!("closed");

    publish_routed(&setup, &[late]);

    let inbox = setup.rows("inbox");
    assert_ne!(inbox.last().unwrap()[4], "reopened", "{inbox:?}");
    assert_eq!(setup.rows("tasks")[0][4], "done");
}

/// The pull request 7 waits of `task`, as `[task, kind, resource]`.
fn merge_waits(setup: &Setup, task: &str) -> Vec<Vec<String>> {
    setup
        .rows("waits")
        .into_iter()
        .filter(|row| row[1] == task && row[3] == "pull_request")
        .map(|row| vec![row[1].clone(), row[3].clone(), row[4].clone()])
        .collect()
}

#[test]
fn a_second_task_waits_for_the_merge_beside_a_task_that_only_waits_on_it() {
    let setup = waited_on("two-waiters", &[wait(on_pull_7("pull_request")), an_hour()]);

    setup.publish(&requested(9));

    setup.until("runs", |rows| rows.len() == 3 && rows[2][7] == "asleep");
    assert_eq!(
        merge_waits(&setup, "3"),
        [["3", "pull_request", "github:owner/repo#7"]]
    );
}

#[test]
fn a_task_waits_for_the_merge_of_a_pull_request_whose_maker_still_works_on_it() {
    let setup = made(
        "maker-active",
        &[passed_at(ABC), wait(on_pull_7("pull_request")), an_hour()],
    );
    assert_eq!(setup.rows("tasks")[0][4], "asleep");

    setup.publish(&requested(8));

    setup.until("runs", |rows| rows.len() == 2 && rows[1][7] == "asleep");
    assert_eq!(
        merge_waits(&setup, "2"),
        [["2", "pull_request", "github:owner/repo#7"]]
    );
}

#[test]
fn a_comment_on_a_pull_request_a_task_only_waits_on_reaches_its_next_prompt() {
    let mut setup = Setup::new("waiter-alone-comment");
    setup.calls(&[wait(on_pull_7("pull_request")), an_hour()]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("runs", |rows| {
        rows.first().is_some_and(|row| row[7] == "asleep")
    });
    let comment = on_pull(
        "github.pull_request.comment",
        json!({ "actor": "ana", "body": "Please rename the flag.", "github_id": 701, "open": true }),
    );

    publish_routed(&setup, &[comment]);
    let inbox = setup.rows("inbox");
    assert!(
        inbox
            .iter()
            .any(|row| row[1] == "github.pull_request.comment" && row[3..5] == ["1", "kept"]),
        "{inbox:?}"
    );
    setup.publish(&closed());

    setup.until("runs", |rows| rows.len() == 2 && rows[1][7] != "-");
    let typed = setup.typed();
    assert!(
        typed.last().unwrap().contains("Please rename the flag."),
        "{typed:?}"
    );
}
