//! A lower pull request whose local branch fell behind its pushed head or holds a commit GitHub
//! lacks, and a `stop` answer to a breaker's ask (docs/daemon/waits.md#a-stack-of-pull-requests).

use super::*;

/// The open `ci-timeout` asks.
const ASKED: &str = "SELECT count(*) FROM asks WHERE name LIKE 'ci-timeout-%' AND answer IS NULL
  AND withdrawn IS NULL";

/// A stack of two whose bottom checks ran at its first head, then `bottom`, then a result that
/// pushed only the top, approved, and green checks at the top.
fn restacked(bottom: &[Step]) -> Vec<Step> {
    let mut steps = vec![Step::Request { issue: 0 }];
    steps.extend(result_answered(2));
    steps.push(Step::Green {
        task: 0,
        pull: 0,
        check: 0,
    });
    steps.extend_from_slice(bottom);
    steps.extend([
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

/// A stack whose bottom a person rebased and pushed, green there, so the worktree's bottom branch
/// still names the head before the rebase.
fn stale_bottom() -> Vec<Step> {
    restacked(&[
        Step::Push { task: 0, pull: 0 },
        Step::AllGreen { task: 0, pull: 0 },
    ])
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

/// The prompts that name a commit the worktree holds and GitHub lacks.
const UNPUSHED: &str =
    "SELECT count(*) FROM outbox WHERE text LIKE '%a commit GitHub does not have%'";

#[test]
fn a_lower_branch_with_an_unpushed_commit_on_its_green_head_is_never_green() {
    let mut steps = restacked(&[
        Step::AllGreen { task: 0, pull: 0 },
        Step::Unpushed { task: 0, pull: 0 },
    ]);
    steps.push(Step::HeadRead { fails: false });
    assert_eq!(
        green_reports(&steps),
        0,
        "the bottom's commit is not on GitHub"
    );
    assert_eq!(play(&steps), Ok(()));
    steps.extend([
        Step::Elapse { seconds: 3700 },
        Step::HeadRead { fails: false },
        Step::Elapse { seconds: 60 },
    ]);
    assert_eq!(count_after(&steps, UNPUSHED), 1, "the worker hears it");
    assert_eq!(count_after(&steps, ASKED), 0);
    assert_eq!(green_reports(&steps), 0);
    assert_eq!(play(&steps), Ok(()));
}

#[test]
fn a_lower_branch_rebased_locally_and_not_pushed_is_never_green() {
    let mut steps = restacked(&[
        Step::Push { task: 0, pull: 0 },
        Step::AllGreen { task: 0, pull: 0 },
        Step::Unpushed { task: 0, pull: 0 },
    ]);
    steps.push(Step::HeadRead { fails: false });
    assert_eq!(
        green_reports(&steps),
        0,
        "the bottom's commit is not on GitHub"
    );
    assert_eq!(play(&steps), Ok(()));
}

#[test]
fn a_push_that_githubs_first_read_does_not_show_is_green_only_at_its_head() {
    let mut steps = vec![Step::Request { issue: 0 }];
    steps.extend(result_answered(2));
    steps.extend([
        Step::AllGreen { task: 0, pull: 0 },
        Step::Say { task: 0 },
        Step::Elapse { seconds: 2 },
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
        Step::LateRead,
    ]);
    assert_eq!(
        green_reports(&steps),
        0,
        "GitHub read the head before the push"
    );
    assert_eq!(play(&steps), Ok(()));
    steps.push(Step::AllGreen { task: 0, pull: 0 });
    assert_eq!(green_reports(&steps), 1, "green at the pushed head");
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
