//! Only the newest head of a pull request counts for a task's checks gates
//! (docs/daemon/waits.md#done-and-checks).

use super::*;
use serde_json::Value;

const FED: &str = "fed0000000000000000000000000000000000000";

/// A check at `commit` named `check <id>`, with `pending` checks left there.
fn check_at(id: u64, pending: u64, commit: &str) -> Message {
    let mut check = check(id, pending);
    check.data["head_sha"] = json!(commit);
    check
}

/// Sends `text` to task 1 with `priory say`, once a daemon listens.
fn say(setup: &Setup, text: &str) {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let said = setup.priory(&["say", "1", text]);
        if said.status.success() {
            return;
        }
        assert!(Instant::now() < deadline, "{said:?}");
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// Task 1 gated at `ABC` with a check still pending there, then woken by a person's `say`, whose
/// run sends a result at `DEF`. Returns once that run ended asleep on its gate at `DEF`.
fn replaced_by_def(name: &str) -> Setup {
    let setup = gated(name);
    setup.calls(&[passed_at(DEF)]);
    setup.publish(&check_at(1, 3, ABC));
    stays_asleep_after(&setup, 2);
    say(&setup, "Merge main in.");
    setup.until("runs", |rows| rows.len() == 3 && rows[2][7] == "asleep");
    setup
}

/// The withdraw reason of each wait, by id.
fn reasons(setup: &Setup) -> Vec<serde_json::Value> {
    withdrawn_reasons(setup, "waits")
}

#[test]
fn replaced_head_green_checks_of_the_newer_result_mark_the_task_done() {
    let setup = replaced_by_def("replaced-green");

    setup.publish(&check_at(2, 0, DEF));

    setup.until("tasks", |rows| rows[0][4] == "done");
    assert_eq!(setup.rows("runs").len(), 3);
    assert!(open_asks(&setup).is_empty());
}

#[test]
fn replaced_head_a_newer_result_ends_the_gate_of_the_older_one() {
    let setup = replaced_by_def("replaced-ends");

    let reasons = reasons(&setup);
    assert_eq!(reasons.len(), 3, "{reasons:?}");
    assert_eq!(reasons[1], "moved-on", "{reasons:?}");
    assert!(reasons[2].is_null(), "{reasons:?}");
}

#[test]
fn replaced_head_two_pushes_leave_only_the_newest_gate_and_its_checks_decide() {
    let setup = replaced_by_def("replaced-twice");
    setup.calls(&[passed_at(FED)]);
    say(&setup, "Merge main in again.");
    setup.until("runs", |rows| rows.len() == 4 && rows[3][7] == "asleep");

    setup.publish(&check_at(2, 0, DEF));
    stays_asleep_after(&setup, 4);
    setup.publish(&check_at(3, 0, FED));

    setup.until("tasks", |rows| rows[0][4] == "done");
    let reasons = reasons(&setup);
    assert_eq!(
        reasons[1..],
        [json!("moved-on"), json!("moved-on"), Value::Null],
        "{reasons:?}"
    );
}

#[test]
fn replaced_head_a_daemon_restart_between_the_heads_keeps_the_newest_gate() {
    let mut setup = gated("replaced-restart");
    setup.calls(&[passed_at(DEF)]);
    setup.publish(&check_at(1, 3, ABC));
    stays_asleep_after(&setup, 2);
    setup.crash();
    setup.start();
    say(&setup, "Merge main in.");
    setup.until("runs", |rows| rows.len() == 3 && rows[2][7] == "asleep");
    setup.crash();
    setup.start();

    setup.publish(&check_at(2, 0, DEF));

    setup.until("tasks", |rows| rows[0][4] == "done");
}

#[test]
fn replaced_head_a_new_result_leaves_another_tasks_wait_on_the_pull_request() {
    let setup = gated("replaced-two-tasks");
    setup.calls(&[wait(on_pull_7("pull_request")), passed_at(DEF)]);
    setup.publish(&requested(43));
    setup.until("runs", |rows| rows.len() == 3 && rows[2][7] == "asleep");
    say(&setup, "Merge main in.");
    setup.until("runs", |rows| rows.len() == 4 && rows[3][7] == "asleep");

    setup.publish(&closed());

    setup.until("tasks", |rows| rows[0][4] == "done");
    setup.until("runs", |rows| rows.len() == 5);
    assert_eq!(
        setup.rows("runs")[4][1],
        "2",
        "the waiting task wakes on the merge"
    );
}

#[test]
fn replaced_head_an_agents_checks_wait_pinned_to_a_replaced_head_fires_on_the_newer_ones_green_checks()
 {
    let setup = asleep_on(
        "replaced-agent-wait",
        json!({ "type": "checks", "repo": "owner/repo", "pull_request": 7, "head_sha": ABC }),
    );
    setup.publish(&check_at(1, 2, ABC));
    stays_asleep(&setup);

    setup.publish(&check_at(2, 2, DEF));
    stays_asleep(&setup);
    setup.publish(&check_at(3, 0, DEF));

    setup.until("runs", |rows| rows.len() == 2);
    setup.until("outbox", |_| {
        setup.typed().iter().any(|typed| {
            typed.contains(&format!(
                "wait 1 fired: the head of github:owner/repo#7 moved to {DEF}, away from the commit {ABC} the wait named"
            ))
        })
    });
}

impl Setup {
    /// Makes gate `wait` two hours old, past `ci_timeout`.
    fn aged(&self, wait: i64) {
        self.edit(&format!(
            "UPDATE waits SET created = strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-2 hours') WHERE id = {wait}"
        ));
    }

    /// Makes the fake `gh` read `head`, with `running` checks still running, as pull request 7's.
    fn on_github(&self, head: &str, running: u64) {
        fs::write(self.dir.join("fake/pr-head-7"), format!("{head} {running}")).unwrap();
    }
}

/// Task 1 gated at `ABC` with checks still pending there, past `ci_timeout`, with its ask open.
fn timed_out(name: &str) -> Setup {
    let setup = gated(name);
    setup.publish(&check_at(1, 2, ABC));
    stays_asleep_after(&setup, 2);
    setup.aged(2);
    setup.until("asks", |rows| rows.len() == 1);
    setup
}

#[test]
fn replaced_head_the_timeout_reads_a_newer_head_on_github_and_wakes_the_agent_instead_of_asking() {
    let setup = gated("timeout-newer-head");
    setup.calls(&[passed_at(DEF)]);
    setup.publish(&check_at(1, 2, ABC));
    stays_asleep_after(&setup, 2);
    setup.on_github(DEF, 0);

    setup.aged(2);

    setup.until("runs", |rows| rows.len() == 3);
    setup.until("outbox", |_| {
        setup.typed().iter().any(|typed| {
            typed.contains(&format!(
                "wait 2 fired: the head of github:owner/repo#7 moved to {DEF}, away from your result's commit {ABC}"
            ))
        })
    });
    assert!(open_asks(&setup).is_empty());
}

#[test]
fn replaced_head_the_timeout_asks_when_checks_still_run_at_the_head_on_github() {
    let setup = gated("timeout-still-running");
    setup.publish(&check_at(1, 2, ABC));
    stays_asleep_after(&setup, 2);
    setup.on_github(ABC, 2);

    setup.aged(2);

    setup.until("asks", |rows| rows.len() == 1);
    assert_eq!(open_asks(&setup)[0]["id"], "ci-timeout-1-2");
    assert_eq!(setup.rows("runs").len(), 2);
}

#[test]
fn replaced_head_the_timeout_ask_withdraws_itself_once_the_checks_at_the_head_pass() {
    let setup = timed_out("timeout-then-green");

    setup.publish(&check_at(2, 0, ABC));

    setup.until("tasks", |rows| rows[0][4] == "done");
    assert!(open_asks(&setup).is_empty());
}

#[test]
fn replaced_head_the_timeout_ask_withdraws_itself_once_a_check_at_the_head_fails() {
    let setup = timed_out("timeout-then-red");
    setup.calls(&[passed_at(DEF)]);
    let mut red = check_at(2, 0, ABC);
    red.data["conclusion"] = json!("failure");
    red.data["failing"] = json!(1);

    setup.publish(&red);

    setup.until("runs", |rows| rows.len() == 3);
    setup.until("outbox", |_| {
        setup.typed().iter().any(|typed| {
            typed.contains(&format!(
                "wait 2 fired: check check 2 at {ABC} concluded failure"
            ))
        })
    });
    assert!(open_asks(&setup).is_empty());
}

#[test]
fn replaced_head_the_timeout_ask_withdraws_itself_once_the_pull_request_merges() {
    let setup = timed_out("timeout-then-merged");

    setup.publish(&closed());

    setup.until("tasks", |rows| rows[0][4] == "done");
    assert!(open_asks(&setup).is_empty());
    assert_eq!(setup.rows("runs").len(), 2);
}
