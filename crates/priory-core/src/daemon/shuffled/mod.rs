//! Random orders of events played through routing, gates and asks, with the rules of `rules.rs`
//! checked after each step. A failure prints its shortest sequence as Rust to paste into a test.
//!
//! `PRIORY_SHUFFLE_CASES` sets how many sequences run, for a long run in a release build, and
//! `PRIORY_SHUFFLE_SEED` which ones. Without a seed every run tries the same sequences, so a pull
//! request's check turns red only over a fault it made. A failure names its seed:
//!
//! ```sh
//! PRIORY_SHUFFLE_SEED=7 PRIORY_SHUFFLE_CASES=2000 cargo test -p priory-core --release --lib shuffled -- --nocapture
//! ```

mod clock;
mod driver;
mod github;
mod rules;
mod steps;

use driver::Shuffle;
use proptest::prelude::*;
use std::collections::BTreeMap;
use steps::{Step, pasteable};

/// Plays `steps` and returns the first broken rule, with the steps up to it.
fn play(steps: &[Step]) -> Result<(), String> {
    let mut shuffle = Shuffle::new(0);
    let mut applied = BTreeMap::new();
    let mut skipped = 0;
    for (at, step) in steps.iter().enumerate() {
        let digested = matches!(step, Step::Restart | Step::Upgrade | Step::Again { .. });
        let before = rules::before(&shuffle, digested);
        let done = shuffle.apply(step);
        // Before the pass, whose timeout re-judges each old gate and so hides a wrong judgment.
        let broken = rules::timeout_withdrawn(&shuffle.db, &before);
        let unchanged = match step {
            Step::Restart | Step::Upgrade => Some(rules::digest(&shuffle.db)),
            Step::Again { .. } if done.again => Some(rules::digest(&shuffle.db)),
            _ => None,
        };
        match done.skipped {
            true => skipped += 1,
            false => shuffle.pass(),
        }
        let broken = broken.or_else(|| {
            rules::broken(&shuffle, &before, &done, unchanged.as_deref(), &mut applied)
        });
        if let Some(broken) = broken {
            return Err(format!(
                "after step {at}, {step:?}: {broken}\n{}",
                pasteable(&steps[..=at])
            ));
        }
    }
    if std::env::var_os("PRIORY_SHUFFLE_STATS").is_some() {
        eprintln!(
            "reached: {} steps, {skipped} skipped, {}",
            steps.len(),
            reached(&shuffle)
        );
    }
    Ok(())
}

/// What a sequence reached, so a long run shows that its steps did more than nothing.
fn reached(shuffle: &Shuffle) -> String {
    let count = |sql: &str| -> i64 {
        shuffle
            .db
            .query_row(sql, [], |row| row.get(0))
            .expect("a count")
    };
    [
        ("done", "SELECT count(*) FROM tasks WHERE state = 'done'"),
        ("gates", "SELECT count(*) FROM waits WHERE daemon AND kind = 'checks'"),
        ("stacked", "SELECT count(*) FROM (SELECT task FROM pull_requests GROUP BY task HAVING count(*) > 1)"),
        ("timeouts", "SELECT count(*) FROM asks WHERE name LIKE 'ci-timeout-%'"),
        ("agent asks", "SELECT count(*) FROM asks WHERE kind = 'agent'"),
        ("held answers", "SELECT count(*) FROM pending_answers WHERE outcome IS NOT NULL"),
        ("green stacks", "SELECT count(*) FROM inbox WHERE json_extract(data, '$.line') LIKE 'the stack of task % is green%'"),
        ("head reads", "SELECT count(*) FROM inbox WHERE type = 'priory.pull_request.head_read'"),
    ]
    .map(|(name, sql)| format!("{name} {}", count(sql)))
    .join(", ")
}

fn cases() -> u32 {
    std::env::var("PRIORY_SHUFFLE_CASES").map_or(24, |cases| {
        cases.parse().expect("PRIORY_SHUFFLE_CASES is a number")
    })
}

fn seed() -> u64 {
    std::env::var("PRIORY_SHUFFLE_SEED").map_or(1, |seed| {
        seed.parse().expect("PRIORY_SHUFFLE_SEED is a number")
    })
}

/// A sequence that starts with a request, and half the time with the result and the answer that
/// open its pull requests, so most steps have a task and a pull request to act on.
fn sequence() -> impl Strategy<Value = Vec<Step>> {
    let opened = (1..=3u8).prop_map(|stack| {
        vec![
            Step::Request { issue: 0 },
            Step::Result {
                task: 0,
                failed: false,
                stack,
            },
            Step::Answer {
                ask: 0,
                option: 0,
                stale: false,
            },
        ]
    });
    let start = prop_oneof![Just(vec![Step::Request { issue: 0 }]), opened];
    (start, prop::collection::vec(steps::step(), 1..60)).prop_map(|(mut start, steps)| {
        start.extend(steps);
        start
    })
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: cases(),
        rng_seed: prop::test_runner::RngSeed::Fixed(seed()),
        ..ProptestConfig::default()
    })]

    #[test]
    fn shuffled_events_keep_the_rules(steps in sequence()) {
        if let Err(broken) = play(&steps) {
            prop_assert!(false, "PRIORY_SHUFFLE_SEED={} {}", seed(), broken);
        }
    }
}

#[test]
fn a_result_answered_open_and_green_checks_end_the_task_done() {
    let steps = vec![
        Step::Request { issue: 0 },
        Step::Result {
            task: 0,
            failed: false,
            stack: 1,
        },
        Step::Answer {
            ask: 0,
            option: 0,
            stale: false,
        },
        Step::Green {
            task: 0,
            pull: 0,
            check: 0,
        },
        Step::Green {
            task: 0,
            pull: 0,
            check: 1,
        },
    ];
    let mut shuffle = Shuffle::new(1);
    for step in &steps {
        let done = shuffle.apply(step);
        assert!(!done.skipped, "{step:?} did nothing");
        shuffle.pass();
    }
    let state: String = shuffle
        .db
        .query_row("SELECT state FROM tasks", [], |row| row.get(0))
        .unwrap();
    assert_eq!(state, "done");
    assert_eq!(play(&steps), Ok(()));
}

#[test]
#[ignore = "fails on main: a result after a say stores no gate before its approval, so the old gates still post the stack's green report"]
fn found_a_stack_is_green_while_its_top_has_a_newer_head() {
    let steps = vec![
        Step::Request { issue: 0 },
        Step::Result {
            task: 0,
            failed: false,
            stack: 2,
        },
        Step::Answer {
            ask: 0,
            option: 0,
            stale: false,
        },
        Step::AllGreen { task: 0, pull: 1 },
        Step::Say { task: 0 },
        Step::Result {
            task: 0,
            failed: false,
            stack: 1,
        },
        Step::AllGreen { task: 0, pull: 2 },
    ];
    assert_eq!(
        green_reports(&steps),
        0,
        "the top's newest head has no check yet"
    );
}

/// How many green stack reports `steps` post, with no rule judging them.
fn green_reports(steps: &[Step]) -> i64 {
    let mut shuffle = Shuffle::new(2);
    for step in steps {
        if !shuffle.apply(step).skipped {
            shuffle.pass();
        }
    }
    shuffle
        .db
        .query_row(
            "SELECT count(*) FROM inbox WHERE json_extract(data, '$.line') LIKE '%is green%'",
            [],
            |row| row.get(0),
        )
        .expect("reports read")
}

#[test]
fn a_close_that_fires_a_gate_behind_an_unread_prompt_applies() {
    let steps = vec![
        Step::Request { issue: 0 },
        Step::Result {
            task: 0,
            failed: false,
            stack: 1,
        },
        Step::Answer {
            ask: 0,
            option: 0,
            stale: false,
        },
        Step::Elapse { seconds: 3700 },
        Step::Close { task: 0, pull: 0 },
    ];
    assert_eq!(play(&steps), Ok(()));
}

#[test]
#[ignore = "fails on main: a result names its branches with no commit, so a lower gate trusts its old head's green checks until the intake hears of the new head"]
fn found_a_stack_is_green_while_its_bottom_has_a_newer_head() {
    let steps = vec![
        Step::Request { issue: 0 },
        Step::Result {
            task: 0,
            failed: false,
            stack: 2,
        },
        Step::Answer {
            ask: 0,
            option: 0,
            stale: false,
        },
        Step::AllGreen { task: 0, pull: 2 },
        Step::Red {
            task: 0,
            pull: 0,
            check: 1,
        },
        Step::Green {
            task: 0,
            pull: 0,
            check: 1,
        },
        Step::Result {
            task: 0,
            failed: false,
            stack: 2,
        },
        Step::AllGreen { task: 0, pull: 1 },
        Step::Answer {
            ask: 0,
            option: 0,
            stale: false,
        },
    ];
    assert_eq!(
        green_reports(&steps),
        0,
        "the bottom's newest head has no check yet"
    );
}

#[test]
fn a_merged_top_ends_a_stack_whose_closed_bottom_was_restacked() {
    let steps = vec![
        Step::Request { issue: 0 },
        Step::Result {
            task: 0,
            failed: false,
            stack: 2,
        },
        Step::Answer {
            ask: 0,
            option: 0,
            stale: false,
        },
        Step::Close { task: 0, pull: 0 },
        Step::Answer {
            ask: 0,
            option: 0,
            stale: false,
        },
        Step::Result {
            task: 0,
            failed: false,
            stack: 1,
        },
        Step::Cancelled {
            task: 0,
            pull: 0,
            check: 0,
        },
        Step::Answer {
            ask: 0,
            option: 0,
            stale: false,
        },
        Step::Elapse { seconds: 2 },
        Step::Merge { task: 0, pull: 0 },
    ];
    assert_eq!(play(&steps), Ok(()));
}

#[test]
fn an_answer_queued_while_a_run_works_is_read_before_its_result_moves_the_task() {
    let steps = vec![
        Step::Request { issue: 0 },
        Step::AskOn { task: 0 },
        Step::Answer {
            ask: 0,
            option: 0,
            stale: false,
        },
        Step::Result {
            task: 0,
            failed: false,
            stack: 1,
        },
        Step::Answer {
            ask: 0,
            option: 0,
            stale: false,
        },
        Step::AllGreen { task: 0, pull: 0 },
    ];
    assert_eq!(play(&steps), Ok(()));
}

#[test]
fn a_result_after_a_say_waits_for_checks_at_its_own_commit() {
    let steps = vec![
        Step::Request { issue: 0 },
        Step::Result {
            task: 0,
            failed: false,
            stack: 1,
        },
        Step::Answer {
            ask: 0,
            option: 0,
            stale: false,
        },
        Step::Say { task: 0 },
        Step::AllGreen { task: 0, pull: 0 },
        Step::Elapse { seconds: 2 },
        Step::Result {
            task: 0,
            failed: false,
            stack: 1,
        },
    ];
    assert_eq!(play(&steps), Ok(()));
}

#[test]
fn a_late_check_of_a_head_before_the_result_moves_no_head() {
    let steps = vec![
        Step::Request { issue: 0 },
        Step::Result {
            task: 0,
            failed: false,
            stack: 1,
        },
        Step::Answer {
            ask: 0,
            option: 0,
            stale: false,
        },
        Step::Red {
            task: 0,
            pull: 0,
            check: 0,
        },
        Step::Push { task: 0, pull: 0 },
        Step::Result {
            task: 0,
            failed: false,
            stack: 1,
        },
        Step::Late {
            task: 0,
            pull: 0,
            check: 0,
            red: false,
        },
        Step::AllGreen { task: 0, pull: 0 },
        Step::Answer {
            ask: 0,
            option: 0,
            stale: false,
        },
    ];
    assert_eq!(play(&steps), Ok(()));
}

#[test]
fn green_checks_at_a_result_after_a_say_end_the_task_done() {
    let steps = vec![
        Step::Request { issue: 0 },
        Step::Result {
            task: 0,
            failed: false,
            stack: 1,
        },
        Step::Answer {
            ask: 0,
            option: 0,
            stale: false,
        },
        Step::Say { task: 0 },
        Step::Elapse { seconds: 2 },
        Step::Result {
            task: 0,
            failed: false,
            stack: 1,
        },
        Step::Answer {
            ask: 0,
            option: 0,
            stale: false,
        },
        Step::AllGreen { task: 0, pull: 0 },
    ];
    assert_eq!(play(&steps), Ok(()));
}

#[test]
fn a_timeout_ask_on_a_stack_stays_while_a_gate_is_not_green() {
    let steps = vec![
        Step::Request { issue: 0 },
        Step::Result {
            task: 0,
            failed: false,
            stack: 2,
        },
        Step::Answer {
            ask: 0,
            option: 0,
            stale: false,
        },
        Step::Elapse { seconds: 3700 },
        Step::AllGreen { task: 0, pull: 0 },
    ];
    assert_eq!(play(&steps), Ok(()));
}

#[test]
fn a_late_red_check_of_a_replaced_head_reopens_no_done_task() {
    let steps = vec![
        Step::Request { issue: 0 },
        Step::Result {
            task: 0,
            failed: false,
            stack: 1,
        },
        Step::Answer {
            ask: 0,
            option: 0,
            stale: false,
        },
        Step::Green {
            task: 0,
            pull: 0,
            check: 1,
        },
        Step::Green {
            task: 0,
            pull: 0,
            check: 0,
        },
        Step::Push { task: 0, pull: 0 },
        Step::Late {
            task: 0,
            pull: 0,
            check: 0,
            red: true,
        },
    ];
    assert_eq!(play(&steps), Ok(()));
}

#[test]
fn a_late_red_check_of_an_answered_head_keeps_a_restacked_task_asleep() {
    let steps = vec![
        Step::Request { issue: 0 },
        Step::Result {
            task: 0,
            failed: false,
            stack: 2,
        },
        Step::Answer {
            ask: 0,
            option: 0,
            stale: false,
        },
        Step::Red {
            task: 0,
            pull: 0,
            check: 0,
        },
        Step::Result {
            task: 0,
            failed: false,
            stack: 2,
        },
        Step::Close { task: 0, pull: 1 },
        Step::Late {
            task: 0,
            pull: 0,
            check: 0,
            red: true,
        },
        Step::Answer {
            ask: 0,
            option: 0,
            stale: false,
        },
    ];
    assert_eq!(play(&steps), Ok(()));
}

#[test]
fn a_say_shown_on_an_approval_wakes_the_task_once_it_is_answered() {
    let steps = vec![
        Step::Request { issue: 0 },
        Step::Result {
            task: 0,
            failed: false,
            stack: 1,
        },
        Step::Say { task: 0 },
        Step::Answer {
            ask: 0,
            option: 0,
            stale: false,
        },
        Step::Restart,
    ];
    assert_eq!(play(&steps), Ok(()));
}

#[test]
fn a_say_answered_on_an_approval_is_read_before_a_later_result_moves_the_task() {
    let steps = vec![
        Step::Request { issue: 0 },
        Step::Request { issue: 1 },
        Step::Result {
            task: 1,
            failed: false,
            stack: 1,
        },
        Step::Result {
            task: 0,
            failed: false,
            stack: 1,
        },
        Step::Answer {
            ask: 2,
            option: 0,
            stale: false,
        },
        Step::Say { task: 0 },
        Step::Say { task: 0 },
        Step::Answer {
            ask: 0,
            option: 0,
            stale: false,
        },
        Step::Red {
            task: 0,
            pull: 0,
            check: 0,
        },
        Step::AskOn { task: 0 },
        Step::Result {
            task: 0,
            failed: false,
            stack: 1,
        },
    ];
    assert_eq!(play(&steps), Ok(()));
}

#[test]
fn a_red_check_heard_during_a_hold_wakes_the_task_at_its_release() {
    let steps = vec![
        Step::Request { issue: 0 },
        Step::Result {
            task: 0,
            failed: false,
            stack: 1,
        },
        Step::Answer {
            ask: 0,
            option: 0,
            stale: false,
        },
        Step::Red {
            task: 0,
            pull: 0,
            check: 0,
        },
        Step::Hold { task: 0 },
        Step::Result {
            task: 0,
            failed: false,
            stack: 1,
        },
        Step::Green {
            task: 0,
            pull: 0,
            check: 1,
        },
        Step::Answer {
            ask: 0,
            option: 0,
            stale: false,
        },
        Step::Red {
            task: 0,
            pull: 0,
            check: 0,
        },
        Step::HeadRead { fails: false },
        Step::Release { task: 0 },
    ];
    assert_eq!(play(&steps), Ok(()));
}
