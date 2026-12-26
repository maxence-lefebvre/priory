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

impl Setup {
    /// Makes gate `wait` just past `ci_timeout`, so the timeout's read is still fresh.
    fn just_timed_out(&self, wait: i64) {
        self.edit(&format!(
            "UPDATE waits SET created = strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-61 minutes') WHERE id = {wait}"
        ));
    }

    /// How many times the daemon read pull request 7's head through the fake `gh`.
    fn head_reads_on_github(&self) -> usize {
        fs::read_to_string(self.dir.join("fake/gh.log"))
            .unwrap_or_default()
            .lines()
            .filter(|line| line.starts_with(r#"["pr","view""#) && line.contains("headRefOid"))
            .count()
    }
}

/// Task 1 gated at `ABC`, whose timeout read `DEF` on GitHub and woke the agent, which sent its
/// result at `commit`. Returns once that run ended asleep on its gate, wait 3.
fn woken_by_a_moved_head(name: &str, commit: &str) -> Setup {
    let setup = gated(name);
    setup.calls(&[passed_at(commit)]);
    setup.publish(&check_at(1, 2, ABC));
    stays_asleep_after(&setup, 2);
    setup.on_github(DEF, 0);
    setup.just_timed_out(2);
    setup.until("runs", |rows| rows.len() == 3 && rows[2][7] == "asleep");
    setup
}

#[test]
fn replaced_head_a_second_timeout_read_at_the_same_newest_check_is_kept_and_asks() {
    let setup = woken_by_a_moved_head("timeout-second-read", DEF);

    // No check at the new head completes, and GitHub still says it is the head.
    setup.just_timed_out(3);

    setup.until("asks", |rows| rows.len() == 1);
    assert_eq!(open_asks(&setup)[0]["id"], "ci-timeout-1-3");
    std::thread::sleep(Duration::from_secs(3));
    assert_eq!(setup.head_reads_on_github(), 2, "one read per timeout");
}

#[test]
fn replaced_head_a_new_result_withdraws_the_open_timeout_ask_of_its_pull_request() {
    let setup = timed_out("timeout-then-pushed");
    setup.calls(&[passed_at(DEF)]);
    say(&setup, "Merge main in.");
    setup.until("runs", |rows| rows.len() == 3 && rows[2][7] == "asleep");
    assert!(
        open_asks(&setup).is_empty(),
        "the new result withdraws the ask"
    );

    setup.publish(&check_at(2, 3, DEF));

    stays_asleep_after(&setup, 3);
    let reasons = reasons(&setup);
    assert_eq!(reasons[1], "asked", "{reasons:?}");
    assert!(reasons[2].is_null(), "the new gate stays open: {reasons:?}");
    setup.publish(&check_at(3, 0, DEF));
    setup.until("tasks", |rows| rows[0][4] == "done");
}

#[test]
fn replaced_head_a_timeout_reads_again_instead_of_trusting_the_read_that_woke_the_agent() {
    let setup = woken_by_a_moved_head("timeout-stale-read", ABC);
    // The head went back to the gate's commit, and its checks still run.
    setup.on_github(ABC, 2);

    setup.just_timed_out(3);

    setup.until("asks", |rows| rows.len() == 1);
    assert_eq!(open_asks(&setup)[0]["id"], "ci-timeout-1-3");
    assert_eq!(setup.rows("runs").len(), 3);
}

#[test]
fn replaced_head_a_second_moved_head_in_a_row_asks_a_person() {
    let setup = woken_by_a_moved_head("timeout-moved-twice", ABC);

    setup.just_timed_out(3);

    setup.until("asks", |rows| rows.len() == 1);
    let asks = open_asks(&setup);
    assert_eq!(asks[0]["id"], "ci-timeout-1-3");
    assert_eq!(
        asks[0]["question"],
        "GitHub says the head of github:owner/repo#7 moved to def0000, away from abc0000, and \
         the worker was already woken once for a moved head. What should the worker do?"
    );
    assert_eq!(
        setup.rows("runs").len(),
        3,
        "the second moved head wakes no agent"
    );
}

#[test]
fn replaced_head_green_checks_withdraw_the_timeout_ask_of_a_gate_that_waits_for_the_merge() {
    let mut setup = Setup::with_workflow("timeout-after-merge", AFTER_MERGE);
    setup.calls(&[wait(on_pull_7("review")), passed_at(ABC)]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("runs", |rows| rows.len() == 1 && rows[0][7] == "asleep");
    setup.publish(&reviewed());
    setup.until("runs", |rows| rows.len() == 2 && rows[1][7] != "-");
    setup.publish(&check_at(1, 2, ABC));
    stays_asleep_after(&setup, 2);
    setup.aged(2);
    setup.until("asks", |rows| rows.len() == 1);

    setup.publish(&check_at(2, 0, ABC));

    setup.until("asks", |_| open_asks(&setup).is_empty());
    assert_eq!(setup.rows("tasks")[0][4], "asleep");
    assert!(reasons(&setup)[1].is_null(), "the gate waits for the merge");
    setup.publish(&closed());
    setup.until("runs", |rows| rows.len() == 3);
}

#[test]
fn replaced_head_green_checks_during_a_say_turn_withdraw_the_timeout_ask_and_finish_after_it() {
    let setup = timed_out("timeout-green-in-say");
    setup.hold("hold-call");
    say(&setup, "How is it going?");
    setup.until("runs", |rows| rows.len() == 3);
    setup.written("fake/pending");

    setup.publish(&check_at(2, 0, ABC));
    setup.until("asks", |_| open_asks(&setup).is_empty());
    setup.release("hold-call");

    setup.until("tasks", |rows| rows[0][4] == "done");
}

impl Setup {
    /// How many rows the table `table` of the state file holds.
    fn count(&self, table: &str) -> i64 {
        rusqlite::Connection::open(self.dir.join("priory.db"))
            .unwrap()
            .query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
                row.get(0)
            })
            .unwrap()
    }
}

#[test]
fn replaced_head_a_task_done_after_a_moved_head_wake_keeps_no_timeout_rows() {
    let setup = woken_by_a_moved_head("timeout-rows-cleared", DEF);
    assert_eq!(
        setup.count("gate_timeouts"),
        0,
        "the fired gate keeps no row"
    );
    assert_eq!(setup.count("moved_wakes"), 1);

    setup.publish(&check_at(2, 0, DEF));

    setup.until("tasks", |rows| rows[0][4] == "done");
    assert_eq!(setup.count("moved_wakes"), 0, "a reopened task wakes again");
    assert_eq!(setup.count("gate_timeouts"), 0);
}

#[test]
fn replaced_head_a_read_that_comes_after_the_ask_and_names_a_moved_head_ends_it() {
    let setup = gated("timeout-late-read");
    setup.calls(&[passed_at(DEF)]);
    setup.publish(&check_at(1, 2, ABC));
    stays_asleep_after(&setup, 2);
    fs::write(setup.dir.join("fake/pr-head-hold"), "").unwrap();
    setup.on_github(DEF, 0);
    setup.just_timed_out(2);
    let deadline = Instant::now() + Duration::from_secs(60);
    while setup.count("gate_timeouts") == 0 {
        assert!(Instant::now() < deadline, "the timeout recorded no read");
        std::thread::sleep(Duration::from_millis(100));
    }
    // The read has taken longer than the bound, so the timeout asks without it.
    setup.edit("UPDATE gate_timeouts SET at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-6 minutes')");
    setup.until("asks", |rows| rows.len() == 1);

    fs::remove_file(setup.dir.join("fake/pr-head-hold")).unwrap();

    setup.until("runs", |rows| rows.len() == 3);
    setup.until("outbox", |_| {
        setup.typed().iter().any(|typed| typed.contains(&format!(
            "wait 2 fired: the head of github:owner/repo#7 moved to {DEF}, away from your result's commit {ABC}"
        )))
    });
    assert!(open_asks(&setup).is_empty());
}
