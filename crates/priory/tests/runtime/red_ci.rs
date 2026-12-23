//! A red check at the head of a pull request reaches the task that owns it with no wait
//! (docs/daemon/waits.md#red-checks-with-no-wait).

use super::*;

/// A red check `name` at `commit`, GitHub's check run `id`, one of `failing` red ones there.
fn red(id: u64, name: &str, commit: &str, failing: u64) -> Message {
    let mut red = check(id, 0);
    red.data["name"] = json!(name);
    red.data["conclusion"] = json!("failure");
    red.data["failing"] = json!(failing);
    red.data["head_sha"] = json!(commit);
    red.data["url"] = json!(format!("https://github.com/owner/repo/runs/{id}"));
    red
}

/// A wait an hour long.
fn an_hour() -> serde_json::Value {
    wait(json!({ "type": "time", "until": "1 hour" }))
}

/// Task 1, keyed by pull request 7, asleep on a time wait, with `calls` for its later turns.
fn asleep_on_pull_7(name: &str, calls: &[serde_json::Value]) -> Setup {
    let mut setup = Setup::new(name);
    let mut all = vec![an_hour()];
    all.extend_from_slice(calls);
    setup.calls(&all);
    setup.publish(&requested(7));
    setup.start();
    setup.until("runs", |rows| rows.len() == 1 && rows[0][7] == "asleep");
    setup
}

/// `gated`, whose checks then pass at its result's commit: the task is done on a green gate.
fn done_green(name: &str) -> Setup {
    let setup = gated(name);
    setup.publish(&check(1, 0));
    setup.until("tasks", |rows| rows[0][4] == "done");
    setup
}

/// The texts of task 1's prompts, oldest first.
fn prompts(setup: &Setup) -> Vec<String> {
    setup
        .rows("outbox")
        .into_iter()
        .filter(|row| row[1] == "1")
        .map(|row| row[4].replace("\\n", "\n"))
        .collect()
}

/// Waits until the inbox holds `count` events, then gives the daemon time to act on them.
fn routed(setup: &Setup, count: usize) {
    setup.until("inbox", |rows| rows.len() == count);
    std::thread::sleep(Duration::from_millis(1500));
}

#[test]
fn a_red_rerun_after_a_green_gate_reopens_the_done_task() {
    let setup = done_green("red-ci-rerun");
    setup.calls(&[passed_at(DEF)]);

    setup.publish(&red(2, "test", ABC, 1));

    setup.until("runs", |rows| rows.len() == 3 && rows[2][7] != "-");
    let typed = setup.typed();
    assert!(
        typed.last().unwrap().starts_with(
            "Red CI reopened this done task as generation 2: checks at abc0000 of \
             github:owner/repo#7 are red:\n- test concluded failure https://github.com/owner/repo/runs/2"
        ),
        "{typed:?}"
    );
}

#[test]
fn a_fix_after_a_red_reopen_that_fails_the_same_way_asks_a_person() {
    let setup = done_green("red-ci-repeated");
    setup.calls(&[passed_at(DEF)]);
    setup.publish(&red(2, "test", ABC, 1));
    setup.until("runs", |rows| rows.len() == 3 && rows[2][7] == "asleep");

    setup.publish(&red(3, "test", DEF, 1));

    setup.until("asks", |rows| rows.len() == 1);
    let asks = open_asks(&setup);
    assert!(
        asks[0]["id"]
            .as_str()
            .unwrap()
            .starts_with("ci-fix-exhausted-1-"),
        "{asks:?}"
    );
    assert_eq!(setup.rows("runs").len(), 3, "the loop starts no run");
}

#[test]
fn a_done_task_with_no_gate_reopens_on_a_red_check_of_its_pull_request() {
    let mut setup = Setup::new("red-ci-no-gate");
    setup.calls(&[
        json!({ "name": "result", "arguments": { "outcome": "passed", "summary": "Nothing to change." } }),
        an_hour(),
    ]);
    setup.publish(&requested(7));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "done")
    });

    setup.publish(&red(1, "test", ABC, 1));

    setup.until("runs", |rows| rows.len() == 2 && rows[1][7] == "asleep");
    assert!(
        setup
            .typed()
            .last()
            .unwrap()
            .starts_with("Red CI reopened this done task as generation 2: checks at abc0000"),
        "{:?}",
        setup.typed()
    );
}

#[test]
fn ten_red_checks_at_one_head_wake_the_asleep_owner_once_with_all_of_them() {
    let setup = asleep_on_pull_7("red-ci-ten", &[an_hour()]);

    for id in 1..=10 {
        setup.publish(&red(id, &format!("job {id}"), ABC, 10));
    }

    setup.until("runs", |rows| rows.len() == 2 && rows[1][7] == "asleep");
    routed(&setup, 11);
    assert_eq!(setup.rows("runs").len(), 2, "one wake");
    let woke = setup.typed().last().unwrap().clone();
    assert!(
        woke.starts_with("Red CI: checks at abc0000 of github:owner/repo#7 are red:"),
        "{woke}"
    );
    let jobs = woke
        .lines()
        .filter(|line| line.starts_with("- job "))
        .count();
    assert_eq!(jobs, 10, "{woke}");
}

#[test]
fn a_running_owner_hears_its_red_checks_once_as_its_turn_ends_and_never_green_ones() {
    let mut setup = Setup::new("red-ci-running");
    setup.calls(&[an_hour(), an_hour()]);
    setup.hold("hold-submit");
    setup.publish(&requested(7));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "running")
    });

    for id in 1..=3 {
        setup.publish(&check(id, 0));
    }
    for id in 4..=6 {
        setup.publish(&red(id, &format!("job {id}"), ABC, 3));
    }
    routed(&setup, 7);
    assert_eq!(prompts(&setup).len(), 1, "nothing during the turn");
    setup.release("hold-submit");

    setup.until("runs", |rows| rows.len() == 2 && rows[1][7] == "asleep");
    let queued = prompts(&setup);
    assert_eq!(queued.len(), 2, "{queued:?}");
    assert!(
        queued[1].starts_with("Red CI: checks at abc0000"),
        "{queued:?}"
    );
    assert_eq!(
        queued[1]
            .lines()
            .filter(|line| line.starts_with("- job "))
            .count(),
        3,
        "{queued:?}"
    );
}

#[test]
fn a_red_check_the_gate_already_delivered_wakes_nobody() {
    let setup = gated("red-ci-told");
    setup.calls(&[an_hour()]);
    setup.hold("hold-submit");
    setup.publish(&red(1, "test", ABC, 1));
    setup.until("outbox", |rows| with(rows, 3, "attempted") == 1);
    let before = prompts(&setup).len();

    setup.publish(&red(2, "test", ABC, 1));

    routed(&setup, 4);
    assert_eq!(prompts(&setup).len(), before, "{:?}", prompts(&setup));
    setup.release("hold-submit");
}

#[test]
fn a_red_check_its_base_branch_fails_too_reopens_nothing() {
    let setup = done_green("red-ci-base");
    setup.publish(
        &Message::new(
            "github.branch.check_runs",
            json!({
                "repo": "owner/repo", "branch": "main", "head_sha": DEF,
                "url": format!("https://github.com/owner/repo/commit/{DEF}"),
                "red": ["test"], "pending": [], "passed": [], "errors": {},
            }),
        )
        .subject("owner/repo@main"),
    );

    setup.publish(&red(2, "test", ABC, 1));

    routed(&setup, 5);
    assert_eq!(setup.rows("tasks")[0][4], "done");
    assert_eq!(setup.rows("runs").len(), 2);
}

#[test]
fn a_red_check_on_a_handed_over_pull_request_wakes_the_task_that_took_it_up() {
    let mut setup = Setup::new("red-ci-handed");
    setup.calls(&[an_hour(), an_hour(), an_hour()]);
    setup.publish(&requested(7));
    setup.publish(&requested(8));
    setup.start();
    setup.until("runs", |rows| {
        rows.len() == 2 && rows.iter().all(|row| row[7] == "asleep")
    });
    rusqlite::Connection::open(setup.dir.join("priory.db"))
        .unwrap()
        .execute_batch(
            "UPDATE tasks SET state = 'dropped' WHERE id = 1;
             INSERT INTO relations (task, kind, other, by) VALUES (2, 'takes-up', 1, 'agent');",
        )
        .unwrap();

    setup.publish(&red(1, "test", ABC, 1));

    setup.until("runs", |rows| rows.len() == 3);
    let runs = setup.rows("runs");
    assert_eq!(runs[2][1], "2", "{runs:?}");
    setup.until("outbox", |rows| {
        rows.iter()
            .any(|row| row[1] == "2" && row[4].starts_with("Red CI: checks at abc0000"))
    });
}
