//! A pause holds a task whose hold lifts, that a person revives or that feedback reopens, until
//! `priory unpause` (docs/daemon/desk.md#pause).

use super::*;

const PAUSED: &str = "waits: priory is paused: budget";

/// Starts task 1, pauses priory, and holds the task mid-turn with `flags`, so its hold resumes it
/// `ready`.
fn held_mid_turn(setup: &mut Setup, others: usize, flags: &[&str]) {
    setup.hold("hold-stop");
    setup.publish(&requested(42));
    setup.go();
    setup.until("outbox", |rows| with(rows, 3, "confirmed") == 1);
    person(setup, "pause", &["budget"]);
    for issue in (43..).take(others) {
        setup.publish(&requested(issue));
    }
    setup.until("tasks", |rows| rows.len() == 1 + others);
    let args = [&["1", "--reason", "later", "--now"], flags].concat();
    person(setup, "hold", &args);
    setup.gone("priory-1");
    setup.release("hold-stop");
}

/// Asserts task 1 is ready and waits on the pause with one run, then unpauses and sees it run.
fn waits_for_unpause(setup: &Setup) {
    setup.until("tasks", |rows| {
        rows[0][4] == "ready" && rows[0][7] == PAUSED
    });
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(held_as(setup, "1"), ["ready", PAUSED]);
    assert_eq!(setup.rows("runs").len(), 1);

    person(setup, "unpause", &[]);

    setup.until("runs", |rows| rows.len() == 2);
}

#[test]
fn paused_holds_a_task_whose_time_hold_lifts() {
    let mut setup = Setup::new("paused-until");
    held_mid_turn(&mut setup, 0, &["--until", "2 seconds"]);
    waits_for_unpause(&setup);
}

#[test]
fn paused_holds_a_task_whose_task_hold_lifts() {
    let mut setup = Setup::new("paused-after");
    held_mid_turn(&mut setup, 1, &["--after", "2"]);
    std::thread::sleep(Duration::from_millis(1100));
    assert_eq!(held_as(&setup, "1")[0], "held");
    person(&setup, "cancel", &["2"]);
    waits_for_unpause(&setup);
}

#[test]
fn paused_holds_a_task_whose_merge_hold_lifts() {
    let mut setup = Setup::new("paused-merge");
    held_mid_turn(&mut setup, 0, &["--merge", "7"]);
    std::thread::sleep(Duration::from_millis(1100));
    assert_eq!(held_as(&setup, "1")[0], "held");
    setup.publish(&closed_7(true, 400));
    waits_for_unpause(&setup);
}

#[test]
fn paused_holds_a_revived_task_until_unpause() {
    let mut setup = Setup::with_workflow("paused-revive", STEPS);
    setup.calls(&[result("hopeless"), result("ready")]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "dropped")
    });
    setup.gone("priory-1");
    person(&setup, "pause", &["budget"]);

    let revived = person(&setup, "revive", &["1"]);

    assert_eq!(
        revived,
        "task 1 is ready at plan, generation 2; waits: priory is paused: budget, until priory unpause\n"
    );
    waits_for_unpause(&setup);
}

#[test]
fn a_revive_during_a_timed_pause_names_the_pauses_end() {
    let mut setup = Setup::with_workflow("paused-revive-timed", STEPS);
    setup.calls(&[result("hopeless")]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "dropped")
    });
    setup.gone("priory-1");
    let paused = person(&setup, "pause", &["budget", "--for", "1h"]);
    let end = paused
        .strip_prefix("priory is paused until ")
        .and_then(|rest| rest.get(..20))
        .unwrap_or_else(|| panic!("{paused}"));

    let revived = person(&setup, "revive", &["1"]);

    assert_eq!(
        revived,
        format!(
            "task 1 is ready at plan, generation 2; waits: priory is paused until {end}: budget\n"
        )
    );
}

#[test]
fn a_revive_onto_a_human_step_leaves_the_answer_free_to_start_the_task_while_paused() {
    let mut setup = Setup::with_workflow("paused-revive-asleep", STEPS);
    setup.calls(&[result("hopeless"), result("passed")]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "dropped")
    });
    setup.gone("priory-1");
    person(&setup, "pause", &["budget"]);

    person(&setup, "revive", &["1", "--step", "approve"]);
    let asks = setup.until("asks", |rows| rows.len() == 1);
    assert_eq!(held_as(&setup, "1")[0], "asleep");
    person(
        &setup,
        "answer",
        &[&asks[0][0], "approved", "--revision", "1"],
    );

    setup.until("runs", |rows| rows.len() == 2);
}

#[test]
fn paused_holds_a_done_task_that_feedback_reopens_until_unpause() {
    let mut setup = Setup::new("paused-reopen");
    setup.calls(&[result("passed")]);
    setup.publish(&requested(42).subject("github:owner/repo#42"));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "done")
    });
    person(&setup, "pause", &["budget"]);
    // The comment comes after the task was done, to the second.
    std::thread::sleep(Duration::from_millis(1100));

    let comment = Message::new(
        "github.issues.comment",
        json!({ "repo": "owner/repo", "issue": 42, "actor": "ana", "body": "Still broken.",
                "url": "u", "github_id": 901 }),
    )
    .subject("owner/repo#42");
    setup.publish(&comment.time(herdr_bus::Timestamp::now()));

    waits_for_unpause(&setup);
}

/// The time a pause starts and its end 2 s later, years ahead, so a pause that ends there holds on
/// the real clock.
fn t0_and_end() -> (String, String) {
    (years_on("10:00:00"), years_on("10:00:02"))
}

/// `priory` with `args`, standing at the time `now`.
fn at(setup: &Setup, now: &str, args: &[&str]) -> Exit {
    setup
        .command(env!("CARGO_BIN_EXE_priory"))
        .env("PRIORY_NOW", now)
        .args(args)
        .output()
        .unwrap()
}

/// The desk's `paused` and `paused_until`, at the time `now`.
fn desk_pause(setup: &Setup, now: &str) -> (serde_json::Value, serde_json::Value) {
    let desk = at(setup, now, &["desk", "--json"]);
    assert!(desk.status.success(), "{desk:?}");
    let desk: serde_json::Value = serde_json::from_slice(&desk.stdout).unwrap();
    (desk["paused"].clone(), desk["paused_until"].clone())
}

#[test]
fn a_pause_with_an_end_lifts_by_itself_once_the_clock_passes_it() {
    let mut setup = Setup::new("pause-ends");
    let (t0, end) = t0_and_end();
    let paused = at(&setup, &t0, &["pause", "lunch", "--for", "2s"]);
    assert!(paused.status.success(), "{paused:?}");
    assert!(
        String::from_utf8_lossy(&paused.stdout).contains(&format!("paused until {end}")),
        "{paused:?}"
    );
    let (banner, until) = desk_pause(&setup, &years_on("10:00:01"));
    assert!(
        banner
            .as_str()
            .is_some_and(|banner| banner.starts_with("paused since ")
                && banner.ends_with(&format!(" until {end}: lunch"))),
        "{banner}"
    );
    assert_eq!(until, end);
    assert_eq!(
        desk_pause(&setup, &years_on("10:00:03")),
        (serde_json::Value::Null, serde_json::Value::Null)
    );

    setup.publish(&requested(42));
    setup.start();
    let waits = format!("waits: priory is paused until {end}: lunch");
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[7] == waits)
    });
    assert!(setup.rows("runs").is_empty());
    setup.crash();
    setup.start_with(
        Path::new(env!("CARGO_BIN_EXE_priory")),
        &[("PRIORY_NOW", &years_on("10:00:03"))],
    );

    setup.until("runs", |rows| rows.len() == 1);
    let log = fs::read_to_string(setup.dir.join("daemon.log")).unwrap();
    assert_eq!(
        log.matches(&format!("the pause ended at {end}")).count(),
        1,
        "{log}"
    );
    assert_eq!(setup.banner(), None);
}

#[test]
fn pause_refuses_a_past_end_and_both_flags() {
    let setup = Setup::new("pause-refused");
    let (t0, _) = t0_and_end();
    let past = years_on("09:00:00");
    let not_ahead = format!("{past} is not in the future");
    for (args, error) in [
        (&["pause", "--until", past.as_str()][..], not_ahead.as_str()),
        (
            &["pause", "x", "--until", "11:00", "--for", "1h"][..],
            "give --until or --for, not both",
        ),
    ] {
        let refused = at(&setup, &t0, args);

        assert!(!refused.status.success(), "{args:?}");
        assert!(
            String::from_utf8_lossy(&refused.stderr).contains(error),
            "{args:?}: {refused:?}"
        );
    }
    assert_eq!(
        desk_pause(&setup, &t0),
        (serde_json::Value::Null, serde_json::Value::Null)
    );
}

/// The desk's `queue` items and its `pause`, at the time `now`.
fn desk_queue(setup: &Setup, now: &str) -> (Vec<serde_json::Value>, serde_json::Value) {
    let desk = at(setup, now, &["desk", "--json"]);
    assert!(desk.status.success(), "{desk:?}");
    let desk: serde_json::Value = serde_json::from_slice(&desk.stdout).unwrap();
    let items = desk["items"].as_array().unwrap().iter();
    let queue = items.filter(|item| item["kind"] == "queue").cloned();
    (queue.collect(), desk["pause"].clone())
}

#[test]
fn the_pause_folds_the_tasks_it_holds_until_it_ends() {
    let mut setup = Setup::new("pause-folds");
    let (t0, end) = t0_and_end();
    let paused = at(&setup, &t0, &["pause", "lunch", "--for", "2s"]);
    assert!(paused.status.success(), "{paused:?}");
    setup.publish(&requested(42));
    setup.publish(&requested(43));
    setup.start();
    let waits = format!("waits: priory is paused until {end}: lunch");
    setup.until("tasks", |rows| {
        rows.len() == 2 && rows.iter().all(|row| row[7] == waits)
    });

    let (queue, pause) = desk_queue(&setup, &years_on("10:00:01"));
    assert_eq!(queue, Vec::<serde_json::Value>::new());
    let folded = pause["folded"].as_array().unwrap().iter();
    let folded: Vec<_> = folded
        .map(|item| (item["kind"].clone(), item["task"].clone()))
        .collect();
    assert_eq!(
        folded,
        [("queue".into(), 1.into()), ("queue".into(), 2.into())]
    );
    assert_eq!(pause["until"], end);
    let desk = at(&setup, &years_on("10:00:01"), &["desk"]);
    let line =
        format!(" until {end}: lunch; 2 queued tasks wait for it; see them with `priory queue`");
    assert!(
        String::from_utf8_lossy(&desk.stdout)
            .lines()
            .any(|text| text.starts_with("paused since ") && text.ends_with(&line)),
        "{desk:?}"
    );

    setup.crash();
    let (queue, pause) = desk_queue(&setup, &years_on("10:00:03"));
    assert_eq!(pause, serde_json::Value::Null);
    let tasks: Vec<_> = queue.iter().map(|item| item["task"].clone()).collect();
    assert_eq!(tasks, [1, 2]);
}

#[test]
fn the_pause_folds_no_task_that_waits_on_a_cap_or_max_running() {
    let mut setup = super::budgets::capped_and_crowded("pause-folds-none");
    // The daemon is down, so the tasks keep the reasons they had before the pause.
    setup.crash();
    person(&setup, "pause", &["budget"]);

    let desk = setup.priory(&["desk", "--json"]);
    let desk: serde_json::Value = serde_json::from_slice(&desk.stdout).unwrap();
    assert_eq!(desk["pause"]["folded"], json!([]));
    let (queue, caps) = super::budgets::desk_folds(&setup);
    assert_eq!(queue, [3]);
    assert_eq!(caps, [json!(["lane:b/y.day", [4]])]);
    assert_eq!(held_as(&setup, "4"), ["queued", super::budgets::CAPPED]);
}
