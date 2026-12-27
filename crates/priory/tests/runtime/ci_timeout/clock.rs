//! `ci_timeout` counts how long a gate's checks have been undecided at the head they run on, not
//! how long ago the gate was stored (docs/daemon/waits.md#checks-that-stay-pending).

use super::*;
use crate::stacks::{opened_stack, stack_check, top_check};

/// The clock of the gate on pull request `number`: its head, and whether green stopped it.
fn clock(setup: &Setup, number: u64) -> Option<(String, bool)> {
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.busy_timeout(Duration::from_secs(10)).unwrap();
    db.query_row(
        "SELECT gate_clocks.head, gate_clocks.decided FROM gate_clocks
         JOIN waits ON waits.id = gate_clocks.wait
         WHERE waits.daemon AND waits.resource = ?1",
        [format!("github:owner/repo#{number}")],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
    .ok()
}

/// How many gates timed out and wait for a read of their head before they ask.
fn timeouts(setup: &Setup) -> i64 {
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.busy_timeout(Duration::from_secs(10)).unwrap();
    db.query_row("SELECT count(*) FROM gate_timeouts", [], |row| row.get(0))
        .unwrap()
}

/// Waits until the gate on pull request `number` runs its clock at `head`.
fn until_running_at(setup: &Setup, number: u64, head: &str) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while clock(setup, number) != Some((head.to_owned(), false)) {
        assert!(Instant::now() < deadline, "{:?}", clock(setup, number));
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Moves the clock of the gate on pull request `number` back by `ago`, such as `-61 minutes`.
fn age_clock(setup: &Setup, number: u64, ago: &str) {
    setup.edit(&format!(
        "UPDATE gate_clocks SET since = strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '{ago}')
         WHERE wait IN (SELECT id FROM waits WHERE daemon AND resource = 'github:owner/repo#{number}')"
    ));
}

/// The 40-character head `prefix` followed by zeros.
fn head(prefix: &str) -> String {
    format!("{prefix:0<40}")
}

/// A check of the lower pull request 7 at `sha`, with one check still running there.
fn pending_below(id: u64, sha: &str) -> Message {
    let mut check = stack_check(7, id, "success", 1);
    check.data["head_sha"] = json!(sha);
    check
}

/// Task 1's stack 7, 8 and 9, all green, its gates stored 2 hours back.
fn green_stack(name: &str) -> Setup {
    let setup = opened_stack(name);
    setup.publish(&stack_check(7, 701, "success", 0));
    setup.publish(&stack_check(8, 801, "success", 0));
    setup.publish(&top_check(&setup, 901, 0));
    let deadline = Instant::now() + Duration::from_secs(10);
    while [7, 8, 9]
        .iter()
        .any(|number| clock(&setup, *number).is_none_or(|(_, decided)| !decided))
    {
        assert!(Instant::now() < deadline, "the stack never turned green");
        std::thread::sleep(Duration::from_millis(50));
    }
    setup.edit(
        "UPDATE waits SET created = strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-2 hours') WHERE daemon",
    );
    setup
}

#[test]
fn ci_timeout_a_new_head_below_a_green_stack_starts_its_clock() {
    let setup = green_stack("ci-timeout-new-head-below");

    // A person merged main into the lower pull request, and its checks started again.
    setup.publish(&pending_below(702, &head("71")));
    until_running_at(&setup, 7, &head("71"));

    stays_asleep_after(&setup, 1);
    assert!(open_asks(&setup).is_empty(), "{:?}", open_asks(&setup));

    age_clock(&setup, 7, "-61 minutes");
    setup.until("asks", |rows| rows.len() == 1);
    let asks = open_asks(&setup);
    assert_eq!(
        asks[0]["title"],
        "ci-timeout: github:owner/repo#7 at 7100000"
    );
    assert_eq!(
        asks[0]["question"],
        "The checks of github:owner/repo#7 at 7100000 have been pending at this commit for 1h 1m. \
         What should the worker do?"
    );
}

#[test]
fn ci_timeout_a_restart_keeps_the_clock_of_a_head() {
    let mut setup = green_stack("ci-timeout-restart");
    setup.publish(&pending_below(702, &head("71")));
    until_running_at(&setup, 7, &head("71"));
    age_clock(&setup, 7, "-50 minutes");

    setup.crash();
    setup.start();
    setup.publish(&pending_below(703, &head("71")));

    stays_asleep_after(&setup, 1);
    assert!(open_asks(&setup).is_empty());
    setup.edit(
        "UPDATE gate_clocks SET since = strftime('%Y-%m-%dT%H:%M:%SZ', since, '-11 minutes')",
    );
    setup.until("asks", |rows| rows.len() == 1);
}

#[test]
fn ci_timeout_heads_that_keep_coming_ask_after_three_timeouts_in_all() {
    let setup = green_stack("ci-timeout-bound");

    for (id, prefix) in [(702, "71"), (703, "72"), (704, "73")] {
        setup.publish(&pending_below(id, &head(prefix)));
        until_running_at(&setup, 7, &head(prefix));
        age_clock(&setup, 7, "-55 minutes");
    }
    setup.publish(&pending_below(705, &head("74")));
    until_running_at(&setup, 7, &head("74"));
    stays_asleep_after(&setup, 1);
    assert!(
        open_asks(&setup).is_empty(),
        "2h 45m in all is under the bound"
    );

    age_clock(&setup, 7, "-20 minutes");
    setup.until("asks", |rows| rows.len() == 1);
    assert_eq!(
        open_asks(&setup)[0]["question"],
        "The checks of github:owner/repo#7 at 7400000 have been pending at this commit for 20m, \
         and for 3h 5m in all since the worker's result. What should the worker do?"
    );
}

/// Task 1 gated on pull request 7 at abc0000 before a step after the merge, its checks green and
/// its gate stored 2 hours back.
fn green_before_the_merge(name: &str) -> Setup {
    let mut setup = Setup::with_workflow(name, AFTER_MERGE);
    setup.calls(&[wait(on_pull_7("review")), passed_at(ABC)]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("runs", |rows| rows.len() == 1 && rows[0][7] == "asleep");
    setup.publish(&reviewed());
    setup.until("runs", |rows| rows.len() == 2 && rows[1][7] != "-");
    setup.publish(&check(1, 0));
    let deadline = Instant::now() + Duration::from_secs(10);
    while clock(&setup, 7) != Some((ABC.to_owned(), true)) {
        assert!(Instant::now() < deadline, "{:?}", clock(&setup, 7));
        std::thread::sleep(Duration::from_millis(50));
    }
    setup.age_gate(2, "-2 hours");
    setup
}

#[test]
fn ci_timeout_a_rerun_after_green_starts_the_clock_again() {
    let setup = green_before_the_merge("ci-timeout-rerun-after-green");

    setup.publish(&check(2, 1));
    until_running_at(&setup, 7, ABC);

    stays_asleep_after(&setup, 2);
    assert_eq!(timeouts(&setup), 0, "the gate never timed out");
    assert!(open_asks(&setup).is_empty(), "{:?}", open_asks(&setup));
    age_clock(&setup, 7, "-61 minutes");
    setup.until("asks", |rows| rows.len() == 1);
    assert_eq!(
        open_asks(&setup)[0]["question"],
        "The checks of github:owner/repo#7 at abc0000 have been pending at this commit for 1h 1m. \
         What should the worker do?"
    );
}

#[test]
fn ci_timeout_a_new_head_on_a_green_pinned_gate_wakes_the_worker_and_asks_no_one() {
    let setup = green_before_the_merge("ci-timeout-pinned-new-head");

    let mut moved = check(2, 1);
    moved.data["head_sha"] = json!(DEF);
    setup.publish(&moved);

    let woke = setup.typed_with("moved to");
    assert!(
        woke.contains(&format!(
            "moved to {DEF}, away from your result's commit {ABC}"
        )),
        "{woke}"
    );
    assert!(open_asks(&setup).is_empty(), "{:?}", open_asks(&setup));
}

#[test]
fn ci_timeout_a_gate_stored_before_the_clock_counts_from_when_it_was_stored() {
    let setup = gated("ci-timeout-upgraded-pending");
    setup.publish(&check(1, 1));
    until_running_at(&setup, 7, ABC);

    setup.edit("DELETE FROM gate_clocks");
    setup.age_gate(2, "-2 hours");

    setup.until("asks", |rows| rows.len() == 1);
    assert_eq!(
        open_asks(&setup)[0]["question"],
        "The checks of github:owner/repo#7 at abc0000 have been pending at this commit for 2h. \
         What should the worker do?"
    );
}
