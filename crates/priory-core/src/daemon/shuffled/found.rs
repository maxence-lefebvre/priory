//! Orders that the search found while each CI run drew new seeds, kept as fixed cases.

use super::driver::Shuffle;
use super::{Step, play, play_on};

/// Plays `steps` on a daemon with no runners, and on runner `a` of a factory with runners.
fn keeps_the_rules(steps: &[Step]) {
    assert_eq!(play(steps), Ok(()));
    assert_eq!(play_on(steps, Some("a")), Ok(()));
}

/// The green event handed again is older than the cancelled check, so the task stays asleep.
#[test]
fn an_old_green_event_handed_again_after_a_cancelled_check_ends_no_task() {
    let steps = [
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
        Step::Elapse { seconds: 2 },
        Step::Result {
            task: 0,
            failed: false,
            stack: 1,
        },
        Step::AllGreen { task: 0, pull: 0 },
        Step::Answer {
            ask: 0,
            option: 0,
            stale: false,
        },
        Step::AllGreen { task: 0, pull: 0 },
        Step::Cancelled {
            task: 0,
            pull: 0,
            check: 0,
        },
        Step::Release { task: 0 },
        Step::Again { back: 1 },
    ];
    keeps_the_rules(&steps);
    let mut shuffle = Shuffle::new(1);
    for step in &steps {
        if !shuffle.apply(step).skipped {
            shuffle.pass();
        }
    }
    let state: String = shuffle
        .db
        .query_row("SELECT state FROM tasks", [], |row| row.get(0))
        .unwrap();
    assert_eq!(state, "asleep");
}

#[test]
fn a_say_answered_on_an_approval_after_a_held_answer_leaves_a_restart_nothing_to_change() {
    keeps_the_rules(&[
        Step::Request { issue: 0 },
        Step::Result {
            task: 0,
            failed: false,
            stack: 1,
        },
        Step::HeldAnswer {
            ask: 0,
            option: 0,
            seconds: 1,
        },
        Step::Say { task: 0 },
        Step::Answer {
            ask: 0,
            option: 0,
            stale: false,
        },
        Step::Restart,
    ]);
}

#[test]
fn a_say_answered_after_an_ask_and_two_results_leaves_a_restart_nothing_to_change() {
    keeps_the_rules(&[
        Step::Request { issue: 0 },
        Step::Elapse { seconds: 2 },
        Step::Say { task: 0 },
        Step::Ask { task: 0 },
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
    ]);
}
