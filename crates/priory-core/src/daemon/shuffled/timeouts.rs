//! A lower pull request whose local branch fell behind its pushed head, and a `stop` answer to a
//! breaker's ask (docs/daemon/waits.md#checks-that-stay-pending).

use super::*;

/// The open `ci-timeout` asks.
const ASKED: &str = "SELECT count(*) FROM asks WHERE name LIKE 'ci-timeout-%' AND answer IS NULL
  AND withdrawn IS NULL";

/// A stack whose bottom a person rebased and pushed, green there, then a result that pushed only
/// the top, so the worktree's bottom branch still names the head before the rebase.
fn stale_bottom() -> Vec<Step> {
    let mut steps = vec![Step::Request { issue: 0 }];
    steps.extend(result_answered(2));
    steps.extend([
        Step::Push { task: 0, pull: 0 },
        Step::AllGreen { task: 0, pull: 0 },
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
        Step::AllGreen { task: 0, pull: 1 },
    ]);
    steps
}

#[test]
fn a_lower_branch_behind_its_pushed_head_is_judged_at_the_head_github_reads() {
    let mut steps = stale_bottom();
    steps.push(Step::HeadRead { fails: false });
    assert_eq!(
        green_reports(&steps),
        1,
        "green at the bottom's pushed head"
    );
    steps.push(Step::Elapse { seconds: 3700 });
    assert_eq!(count_after(&steps, ASKED), 0, "nobody is asked");
    assert_eq!(play(&steps), Ok(()));
}

/// A gate whose second check never comes, which times out and asks once GitHub read its head.
fn timed_out() -> Vec<Step> {
    let mut steps = vec![Step::Request { issue: 0 }];
    steps.extend(result_answered(1));
    steps.extend([
        Step::Green {
            task: 0,
            pull: 0,
            check: 0,
        },
        Step::Elapse { seconds: 3700 },
        Step::HeadRead { fails: false },
        Step::Elapse { seconds: 60 },
    ]);
    steps
}

/// Every run started and prompt queued.
const WOKEN: &str = "SELECT (SELECT count(*) FROM runs) + (SELECT count(*) FROM outbox)";

#[test]
fn stop_on_a_timeout_ends_the_watch_until_a_new_head() {
    let mut steps = timed_out();
    assert_eq!(count_after(&steps, ASKED), 1, "the gate timed out");
    let before = count_after(&steps, WOKEN);
    steps.push(Step::Answer {
        ask: 0,
        option: 1,
        stale: false,
    });
    steps.extend(std::iter::repeat_n(Step::Elapse { seconds: 3700 }, 3));
    let open = "SELECT count(*) FROM asks WHERE answer IS NULL AND withdrawn IS NULL";
    assert_eq!(count_after(&steps, open), 0, "nobody is asked again");
    assert_eq!(count_after(&steps, WOKEN), before, "no run and no prompt");
    assert_eq!(play(&steps), Ok(()));
    steps.extend([
        Step::Push { task: 0, pull: 0 },
        Step::Green {
            task: 0,
            pull: 0,
            check: 0,
        },
    ]);
    assert!(
        count_after(&steps, WOKEN) > before,
        "a new head wakes the worker"
    );
    assert_eq!(play(&steps), Ok(()));
}
