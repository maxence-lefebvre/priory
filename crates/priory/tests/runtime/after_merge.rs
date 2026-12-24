//! `--after-merge TASK` holds a task until the other task's pull requests merge, where `--after`
//! releases it once that task is done (docs/daemon/runs.md#holds).

use super::red_ci::done_green;
use super::*;

const AFTER_MERGE: &str =
    "until the pull requests of task 1 merge, and asks if one closes unmerged";

/// Task 1 is done on green checks with pull request 7 open, and tasks 2 and 3, for issues 8 and 9,
/// are queued with no room to start.
fn done_with_an_open_pull_request(name: &str) -> Setup {
    let setup = done_green(name, &[]);
    setup.memory(0);
    setup.publish(&requested(8));
    setup.publish(&requested(9));
    setup.until("tasks", |rows| rows.len() == 3);
    setup
}

#[test]
fn an_after_merge_hold_waits_for_the_merge_where_after_releases_at_done() {
    let setup = done_with_an_open_pull_request("after-merge");

    let reply = person(
        &setup,
        "hold",
        &["2", "--reason", "slice", "--after-merge", "1"],
    );
    person(&setup, "hold", &["3", "--reason", "slice", "--after", "1"]);

    assert_eq!(reply, format!("task 2 held: slice, {AFTER_MERGE}\n"));
    setup.until("tasks", |_| held_as(&setup, "3")[0] == "queued");
    std::thread::sleep(Duration::from_millis(1100));
    assert_eq!(held_as(&setup, "2")[0], "held");

    setup.publish(&closed());

    setup.until("tasks", |_| held_as(&setup, "2")[0] == "queued");
}

#[test]
fn an_after_merge_hold_asks_when_the_pull_request_closes_unmerged() {
    let setup = done_with_an_open_pull_request("after-merge-closed");
    person(
        &setup,
        "hold",
        &["2", "--reason", "slice", "--after-merge", "1"],
    );

    setup.publish(&on_pull(
        "github.pull_request.closed",
        json!({ "merged": false, "github_id": 401 }),
    ));

    let asks = setup.until("asks", |rows| rows.iter().any(|row| row[1] == "2"));
    let ask = asks.iter().find(|row| row[1] == "2").unwrap();
    assert!(
        ask[3].starts_with("A pull request of task 1 (")
            && ask[3].ends_with(
                ") closed without a merge, and task 2 was held until it merged. Release the task, or drop it?"
            ),
        "{ask:?}"
    );
    assert_eq!(ask[4], r#"["release","drop"]"#);
    assert_eq!(held_as(&setup, "2")[0], "held");
}

#[test]
fn an_after_merge_hold_releases_when_the_other_task_is_done_with_no_pull_request() {
    let mut setup = Setup::new("after-merge-none");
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
        &["2", "--reason", "slice", "--after-merge", "1"],
    );
    setup.release("hold-stop");

    assert_eq!(reply, format!("task 2 held: slice, {AFTER_MERGE}\n"));
    setup.until("tasks", |rows| {
        with(rows, 4, "done") == 1 && with(rows, 4, "running") == 1
    });
}

#[test]
fn a_request_holds_its_task_after_the_merge_of_another() {
    let setup = done_with_an_open_pull_request("request-after-merge");

    let requested = setup.priory(&[
        "request",
        setup.dir.join("factory").to_str().unwrap(),
        "--workflow",
        "implement",
        "--key",
        "slice-2",
        "--repo",
        "owner/repo",
        "--hold",
        "slice",
        "--after-merge",
        "1",
        "Build the next slice",
    ]);

    assert!(requested.status.success(), "{requested:?}");
    setup.until("tasks", |rows| rows.len() == 4);
    assert_eq!(
        held_as(&setup, "4"),
        ["held".to_owned(), format!("held: slice, {AFTER_MERGE}")]
    );
}
