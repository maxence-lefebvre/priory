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

mod claims_trace;
mod driver;
mod found;
mod github;
mod grants;
mod moves;
mod relayed;
mod rules;
mod steps;
mod timeouts;

use crate::clock;
use driver::Shuffle;
use proptest::prelude::*;
use std::collections::BTreeMap;
use steps::{Step, pasteable};

/// Plays `steps` and returns the first broken rule, with the steps up to it.
fn play(steps: &[Step]) -> Result<(), String> {
    play_on(steps, None)
}

/// Plays `steps` on a daemon that is `runner` of a factory with runners, or has none.
fn play_on(steps: &[Step], runner: Option<&'static str>) -> Result<(), String> {
    play_in(Shuffle::on(0, runner), steps).map(drop)
}

/// Plays `steps` on runner `a` of a factory with `[moves]`, beside runner `b` that the steps play.
fn play_moving(steps: &[Step]) -> Result<(), String> {
    play_in(Shuffle::moving(0), steps).map(drop)
}

/// Plays `steps` on `shuffle`, and returns it once every rule held.
fn play_in(mut shuffle: Shuffle, steps: &[Step]) -> Result<Shuffle, String> {
    let mut applied = BTreeMap::new();
    let (mut skipped, mut released_asleep) = (0, 0);
    for (at, step) in steps.iter().enumerate() {
        let digested = matches!(
            step,
            Step::Restart | Step::Upgrade | Step::Again { .. } | Step::Reread { .. }
        );
        let before = rules::before(&shuffle, digested);
        let granted = grants::before(&shuffle);
        let done = shuffle.apply(step);
        released_asleep += usize::from(rules::released_asleep(&before, &done));
        // Before the pass, whose timeout re-judges each old gate and so hides a wrong judgment.
        let broken = rules::timeout_withdrawn(&shuffle.db, &before);
        let unchanged = match step {
            Step::Restart | Step::Upgrade => Some(rules::digest(&shuffle.db)),
            Step::Again { .. } | Step::Reread { .. } if done.again => {
                Some(rules::digest(&shuffle.db))
            }
            _ => None,
        };
        match done.skipped {
            true => skipped += 1,
            false => shuffle.pass(),
        }
        let broken = broken
            .or_else(|| rules::broken(&shuffle, &before, &done, unchanged.as_deref(), &mut applied))
            .or_else(|| grants::head_first(&shuffle, &granted));
        if let Some(broken) = broken {
            return Err(format!(
                "after step {at}, {step:?}: {broken}\n{}",
                pasteable(&steps[..=at])
            ));
        }
    }
    claims_trace::write(&mut shuffle);
    if std::env::var_os("PRIORY_SHUFFLE_STATS").is_some() {
        eprintln!(
            "reached: {} steps, {skipped} skipped, {released_asleep} asleep releases, {} builds, {}",
            steps.len(),
            shuffle.builds.len(),
            reached(&shuffle)
        );
    }
    Ok(shuffle)
}

/// Plays `steps` on a daemon whose passes skip the quiet parts, as with `[daemon] skip_quiet`, and
/// on one that runs every part, at the same times. Returns the first pass after which what those
/// parts wrote differs, so a part skipped past its due time shows at the pass it was due.
fn skipped_alike(steps: &[Step]) -> Result<(), String> {
    let mut skipping = Shuffle::new(0);
    skipping.skip_quiet = true;
    let mut every = Shuffle::new(1);
    every.now = skipping.now;
    clock::set(Some(skipping.now));
    for (at, step) in steps.iter().enumerate() {
        for shuffle in [&mut skipping, &mut every] {
            if !shuffle.apply(step).skipped {
                shuffle.pass();
            }
        }
        let (skipped, ran) = (quiet_writes(&skipping.db), quiet_writes(&every.db));
        if skipped != ran {
            return Err(format!(
                "after step {at}, {step:?}, skipping wrote\n{skipped}\nand running every part wrote\n{ran}\n{}",
                pasteable(&steps[..=at])
            ));
        }
    }
    Ok(())
}

/// What the parts a pass may skip wrote, and each task's state.
fn quiet_writes(db: &rusqlite::Connection) -> String {
    [
        "SELECT kind, item, mark, count, at FROM repeats ORDER BY kind, item",
        "SELECT kind, item, revision, state FROM push_queue ORDER BY rowid",
        "SELECT task, status FROM summaries ORDER BY task",
        "SELECT id, state, step FROM tasks ORDER BY id",
    ]
    .map(|sql| {
        let mut statement = db.prepare(sql).expect("the rows read");
        let columns = statement.column_count();
        let mut rows = statement.query([]).expect("the rows read");
        let mut text = String::new();
        while let Some(row) = rows.next().expect("a row") {
            for at in 0..columns {
                let value: rusqlite::types::Value = row.get(at).expect("a value");
                text.push_str(&format!("{value:?} "));
            }
            text.push('\n');
        }
        text
    })
    .join("--\n")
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
        ("carried plans", "SELECT count(*) FROM plan_carries WHERE broken IS NULL"),
        ("broken carries", "SELECT count(*) FROM plan_carries WHERE broken IS NOT NULL"),
        ("moves", "SELECT count(*) FROM tasks WHERE reason LIKE 'moved to runner b: no room%'"),
        ("offers", "SELECT count(*) FROM inbox WHERE type = 'priory.task.offered'"),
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
    (start, prop::collection::vec(steps::chunk(), 1..60)).prop_map(|(mut start, chunks)| {
        start.extend(chunks.into_iter().flatten());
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
    fn shuffled_events_keep_the_rules(runner in any::<bool>(), steps in sequence()) {
        let runner = runner.then_some("a");
        if let Err(broken) = play_on(&steps, runner) {
            prop_assert!(false, "PRIORY_SHUFFLE_SEED={} on runner {runner:?}: {}", seed(), broken);
        }
    }

    #[test]
    fn shuffled_moves_keep_the_rules(steps in moving_sequence()) {
        if let Err(broken) = play_moving(&steps) {
            prop_assert!(false, "PRIORY_SHUFFLE_SEED={} with moves: {}", seed(), broken);
        }
    }
}

/// A full machine and two requests, then steps that fill or free it, send `b`'s wants and answer
/// offers among the rest, so the tasks wait for room and some move.
fn moving_sequence() -> impl Strategy<Value = Vec<Step>> {
    prop::collection::vec(steps::moves_chunk(), 1..50).prop_map(|chunks| {
        let mut steps = vec![
            Step::Full { on: true },
            Step::Request { issue: 0 },
            Step::Request { issue: 1 },
        ];
        steps.extend(chunks.into_iter().flatten());
        steps
    })
}

#[test]
fn a_task_moves_once_a_late_claim_moves_nothing_and_a_silent_taker_gives_it_back() {
    let steps = vec![
        Step::Full { on: true },
        Step::Request { issue: 0 },
        Step::Elapse { seconds: 660 },
        Step::Want,
        Step::Reply { how: 2 },
        Step::Request { issue: 1 },
        Step::Elapse { seconds: 660 },
        Step::Want,
        Step::Elapse { seconds: 3_700 },
        Step::Reply { how: 0 },
        Step::Again { back: 0 },
        Step::Full { on: false },
        Step::Elapse { seconds: 11 },
    ];
    let shuffle = play_in(Shuffle::moving(0), &steps).unwrap();

    // The first task moved. The second, whose claim came after its want's life, stays and runs.
    // Runner `b` never said it kept the first, so once its lease ended this runner took it back.
    let tasks: Vec<(String, String, Option<String>)> = shuffle
        .db
        .prepare("SELECT key, state, reason FROM tasks ORDER BY id")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(tasks.len(), 3, "{tasks:?}");
    assert_eq!(
        (tasks[0].1.as_str(), tasks[0].2.as_deref()),
        (
            "dropped",
            Some("moved to runner b: no room on a for 11 minutes")
        ),
        "{tasks:?}"
    );
    assert_eq!(tasks[1].1, "running", "{tasks:?}");
    assert_eq!(
        (&tasks[2].0, tasks[2].1.as_str()),
        (&tasks[0].0, "running"),
        "{tasks:?}"
    );
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: cases().div_ceil(2),
        rng_seed: prop::test_runner::RngSeed::Fixed(seed()),
        ..ProptestConfig::default()
    })]

    #[test]
    fn skipping_the_quiet_parts_changes_nothing_a_pass_writes(steps in sequence()) {
        if let Err(differs) = skipped_alike(&steps) {
            prop_assert!(false, "PRIORY_SHUFFLE_SEED={}: {}", seed(), differs);
        }
    }
}

#[test]
fn a_read_handed_again_after_a_crash_changes_nothing_on_a_runner() {
    let mut steps = vec![Step::Request { issue: 0 }];
    steps.extend(result_answered(1));
    steps.extend([Step::Merge { task: 0, pull: 0 }, Step::Reread { count: 3 }]);
    assert_eq!(play_on(&steps, Some("a")), Ok(()));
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
        Step::Elapse { seconds: 2 },
        Step::Result {
            task: 0,
            failed: false,
            stack: 1,
        },
        Step::AllGreen { task: 0, pull: 2 },
    ];
    assert_eq!(play(&steps), Ok(()));
    assert_eq!(
        green_reports(&steps),
        0,
        "the top's newest head has no check yet"
    );
}

/// How many green stack reports `steps` post, with no rule judging them.
fn green_reports(steps: &[Step]) -> i64 {
    count_after(
        steps,
        "SELECT count(*) FROM inbox WHERE json_extract(data, '$.line') LIKE '%is green%'",
    )
}

/// The count `sql` reads once `steps` played, with no rule judging them.
fn count_after(steps: &[Step], sql: &str) -> i64 {
    let mut shuffle = Shuffle::new(2);
    for step in steps {
        if !shuffle.apply(step).skipped {
            shuffle.pass();
        }
    }
    shuffle
        .db
        .query_row(sql, [], |row| row.get(0))
        .expect("the count reads")
}

/// A result that pushes a stack of `stack` and the answer that opens its pull requests.
fn result_answered(stack: u8) -> Vec<Step> {
    vec![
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
}

#[test]
fn the_answer_to_a_results_approval_gates_the_top_it_withdrew() {
    let mut steps = vec![Step::Request { issue: 0 }];
    steps.extend(result_answered(2));
    steps.extend([
        Step::AllGreen { task: 0, pull: 0 },
        Step::AllGreen { task: 0, pull: 1 },
        Step::Say { task: 0 },
        Step::Elapse { seconds: 2 },
        Step::Result {
            task: 0,
            failed: false,
            stack: 1,
        },
    ]);
    let open = "SELECT count(*) FROM waits WHERE daemon AND fired IS NULL AND withdrawn IS NULL";
    assert_eq!(
        count_after(&steps, open),
        1,
        "the result ends the top's gate"
    );
    steps.push(Step::Answer {
        ask: 0,
        option: 0,
        stale: false,
    });
    assert_eq!(count_after(&steps, open), 2, "the answer gates both again");
    steps.push(Step::AllGreen { task: 0, pull: 1 });
    assert_eq!(green_reports(&steps), 2, "green at the top's new head");
    assert_eq!(play(&steps), Ok(()));
}

#[test]
fn a_lower_branch_the_result_could_not_read_is_green_once_github_reads_its_head() {
    let mut steps = vec![Step::Request { issue: 0 }];
    steps.extend(result_answered(2));
    steps.extend([
        Step::Say { task: 0 },
        Step::Elapse { seconds: 2 },
        Step::Unread { task: 0, pull: 0 },
    ]);
    steps.extend(result_answered(2));
    steps.extend([
        Step::AllGreen { task: 0, pull: 0 },
        Step::AllGreen { task: 0, pull: 1 },
    ]);
    assert_eq!(green_reports(&steps), 0, "the bottom's head is unread");
    let mut read = steps.clone();
    read.push(Step::HeadRead { fails: false });
    assert_eq!(green_reports(&read), 1, "GitHub's read confirms the head");
    assert_eq!(play(&read), Ok(()));
    steps.extend([
        Step::HeadRead { fails: true },
        Step::Elapse { seconds: 3700 },
        Step::Elapse { seconds: 400 },
    ]);
    let asked = "SELECT count(*) FROM asks WHERE name LIKE 'ci-timeout-%' AND answer IS NULL
                   AND withdrawn IS NULL";
    assert_eq!(
        count_after(&steps, asked),
        1,
        "a failed read waits for a person"
    );
    assert_eq!(green_reports(&steps), 0);
    assert_eq!(play(&steps), Ok(()));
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
    assert_eq!(play(&steps), Ok(()));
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
fn a_red_check_of_a_lower_head_delivered_again_wakes_no_one() {
    let mut steps = vec![Step::Request { issue: 0 }];
    steps.extend(result_answered(3));
    steps.extend([
        Step::Merge { task: 0, pull: 1 },
        Step::Result {
            task: 0,
            failed: false,
            stack: 2,
        },
        Step::HeldAnswer {
            ask: 0,
            option: 0,
            seconds: 1,
        },
        Step::Request { issue: 0 },
        Step::Green {
            task: 0,
            pull: 0,
            check: 0,
        },
        Step::Red {
            task: 0,
            pull: 0,
            check: 0,
        },
        Step::Say { task: 0 },
        Step::Result {
            task: 0,
            failed: false,
            stack: 1,
        },
        Step::AllGreen { task: 0, pull: 0 },
        Step::Green {
            task: 0,
            pull: 0,
            check: 0,
        },
        Step::Answer {
            ask: 1,
            option: 0,
            stale: false,
        },
        Step::Again { back: 3 },
    ]);
    assert_eq!(play(&steps), Ok(()));
}

#[test]
fn a_late_check_at_the_results_commit_hides_no_newer_head_from_the_report() {
    let mut steps = vec![Step::Request { issue: 0 }];
    steps.extend(result_answered(3));
    steps.extend([
        Step::Say { task: 0 },
        Step::Result {
            task: 0,
            failed: false,
            stack: 1,
        },
        Step::AllGreen { task: 0, pull: 2 },
        Step::Merge { task: 0, pull: 0 },
        Step::Result {
            task: 0,
            failed: false,
            stack: 1,
        },
        Step::Green {
            task: 0,
            pull: 1,
            check: 0,
        },
        Step::Late {
            task: 0,
            pull: 1,
            check: 0,
            red: false,
        },
        Step::Green {
            task: 0,
            pull: 2,
            check: 1,
        },
        Step::Green {
            task: 0,
            pull: 2,
            check: 0,
        },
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
    ]);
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

#[test]
fn a_task_held_while_it_sleeps_hears_what_arrived_by_its_release() {
    let started = vec![Step::Request { issue: 0 }];
    let woken = vec![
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
    ];
    let sleeps = [
        Step::Ask { task: 0 },
        Step::Result {
            task: 0,
            failed: false,
            stack: 1,
        },
    ];
    let news = [
        None,
        Some(Step::Say { task: 0 }),
        Some(Step::Answer {
            ask: 0,
            option: 0,
            stale: false,
        }),
        Some(Step::Comment { task: 0, pull: 0 }),
        Some(Step::Red {
            task: 0,
            pull: 0,
            check: 1,
        }),
    ];
    for start in [&started, &woken] {
        for sleep in &sleeps {
            for heard in &news {
                for restart in [false, true] {
                    let mut steps = start.clone();
                    steps.extend([Step::Hold { task: 0 }, sleep.clone()]);
                    steps.extend(heard.clone());
                    steps.extend(restart.then_some(Step::Restart));
                    steps.push(Step::Release { task: 0 });
                    assert_eq!(play(&steps), Ok(()), "{}", pasteable(&steps));
                }
            }
        }
    }
}

#[test]
fn a_plan_approved_before_its_task_builds_with_no_ask_and_an_edit_brings_the_ask_back() {
    let approved = vec![
        Step::Planned { approval: 1 },
        Step::PlanResult {
            edit: false,
            say: false,
        },
    ];
    let mut shuffle = Shuffle::new(2);
    for step in &approved {
        let done = shuffle.apply(step);
        assert!(!done.skipped, "{step:?} did nothing");
        shuffle.pass();
    }
    let (step, carried): (String, i64) = shuffle
        .db
        .query_row(
            "SELECT step, (SELECT count(*) FROM plan_carries WHERE broken IS NULL) FROM tasks",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!((step.as_str(), carried), ("build", 1));
    assert_eq!(shuffle.builds.len(), 1, "the build started");
    assert_eq!(play(&approved), Ok(()));

    // A say merges with the build's queued prompt under a new id, and the paste still checks.
    for say in [false, true] {
        let edited = vec![
            Step::Planned { approval: 1 },
            Step::PlanResult { edit: true, say },
        ];
        let mut shuffle = Shuffle::new(3);
        for step in &edited {
            shuffle.apply(step);
            shuffle.pass();
        }
        let step: String = shuffle
            .db
            .query_row("SELECT step FROM tasks", [], |row| row.get(0))
            .unwrap();
        assert_eq!(step, "approve-plan", "say: {say}");
        assert!(shuffle.builds.is_empty(), "say: {say}");
        assert_eq!(play(&edited), Ok(()));
    }
}

#[test]
fn a_fault_in_one_tasks_carry_check_still_lets_the_next_ready_task_start_in_that_pass() {
    let mut shuffle = Shuffle::new(4);
    for issue in [0, 1] {
        let done = shuffle.apply(&Step::Request { issue });
        assert!(!done.skipped);
    }
    // A pending carry of task 1 whose row no longer reads makes its start's check fail.
    shuffle
        .db
        .execute(
            "INSERT INTO plan_carries (task, step, author, target, ask, revision, answered,
               contents, files)
             SELECT 1, 'approve', 'plan', step, 1, 'one', 'now', '[]', '[]'
             FROM tasks WHERE id = 1",
            [],
        )
        .unwrap();

    shuffle.pass();

    let runs = driver::rows(
        &shuffle.db,
        "SELECT count(runs.id) FROM tasks LEFT JOIN runs ON runs.task = tasks.id
         GROUP BY tasks.id ORDER BY tasks.id",
    );
    assert_eq!(runs, [0, 1], "task 2 started and task 1 waits");
}

#[test]
fn an_older_task_revived_after_a_newer_task_of_its_key_ended_runs_again_on_a_runner() {
    let failed = |task| Step::Result {
        task,
        failed: true,
        stack: 1,
    };
    let steps = vec![
        Step::Request { issue: 0 },
        failed(0),
        Step::Request { issue: 0 },
        failed(1),
        Step::Reopen { task: 0 },
    ];
    assert_eq!(play_on(&steps, Some("a")), Ok(()));
    let mut shuffle = Shuffle::on(3, Some("a"));
    for step in &steps {
        shuffle.apply(step);
        shuffle.pass();
    }
    let runs = driver::rows(
        &shuffle.db,
        "SELECT count(*) FROM runs GROUP BY task ORDER BY task",
    );
    assert_eq!(runs, [2, 1], "the revived older task ran again");
}
