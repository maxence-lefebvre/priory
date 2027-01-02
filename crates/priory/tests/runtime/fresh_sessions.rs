//! `priory fresh`: a person drops a task's session, so its next run starts a new one, which picks
//! an account with room, while the task keeps its asks, waits and schedule.

use super::account_picks::{accounts, config_dirs, reading, start, until_config_dirs};
use super::*;

/// Task 1 asleep on its ask, whose session started on main while main had room. Main is full now,
/// and second has room.
fn asleep_on_full_main(name: &str, calls: &[serde_json::Value]) -> (Setup, String) {
    let mut setup = accounts(Setup::new(name), "room", 10.0, 50.0);
    setup.calls(calls);
    setup.publish(&requested(42));
    start(&mut setup);
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "asleep")
    });
    assert_eq!(setup.rows("runs")[0][12], "main");
    let session = setup.rows("runs")[0][4].clone();
    reading(
        &setup,
        "default",
        &setup.dir.join("fake/rate-limit-info"),
        90.0,
    );
    (setup, session)
}

fn answer(setup: &Setup, ask: &str) {
    let answered = setup.priory(&["answer", ask, "sqlite", "--revision", "1"]);
    assert!(answered.status.success(), "{answered:?}");
}

fn refused(setup: &Setup) -> String {
    let fresh = setup.priory(&["fresh", "1"]);
    assert!(!fresh.status.success(), "{fresh:?}");
    String::from_utf8(fresh.stderr).unwrap()
}

#[test]
fn without_fresh_a_task_whose_session_is_on_full_main_waits_and_its_reason_names_fresh() {
    let (setup, _) = asleep_on_full_main("fresh-waits", &[ask()]);

    answer(&setup, "1");

    // A start that found main full after the queue admitted it writes the cap's reason alone first.
    let tasks = setup.until("tasks", |rows| rows[0][7].contains("priory fresh"));
    assert_eq!(
        tasks[0][7],
        "waits: usage cap: seven_day at 90% of its ceiling of 40%; `priory fresh 1` starts a new session on second, which has room, and loses the conversation"
    );
    assert_eq!(tasks[0][4], "ready");
    assert_eq!(setup.rows("runs").len(), 1);
}

#[test]
fn fresh_keeps_the_open_ask_and_its_answer_starts_a_new_session_on_second_that_later_resumes_there()
{
    let (setup, session) = asleep_on_full_main("fresh-moves", &[ask(), ask()]);
    let before = branch(&setup);

    let fresh = setup.priory(&["fresh", "1"]);

    assert!(fresh.status.success(), "{fresh:?}");
    assert_eq!(
        String::from_utf8(fresh.stdout).unwrap().trim(),
        format!(
            "task 1 stays asleep, and its next run starts a new session: session {session} is dropped"
        )
    );
    assert_eq!(setup.rows("tasks")[0][4], "asleep");
    assert!(refused(&setup).contains(
        "task 1 has no session of agent implementer to drop: its next run starts a new one"
    ));

    answer(&setup, "1");

    let runs = setup.until("runs", |rows| rows.len() == 2 && rows[1][7] == "asleep");
    let new = runs[1][4].clone();
    assert_ne!(new, session);
    assert_eq!(runs[1][12], "second");
    assert_eq!(branch(&setup), before);
    let dir = setup.dir.display().to_string();
    assert_eq!(config_dirs(&setup)[1], format!("{dir}/second"));
    let args = launched(&setup);
    assert!(has(&args, ["--session-id", &new]), "{args:?}");
    assert!(!args.iter().any(|arg| arg == "--resume"), "{args:?}");
    let typed = setup.typed()[1..].join("");
    let handover = format!(
        "A person started this task in a new session: an earlier session did the work so far, and its conversation is not carried over. This task works on branch {}. Before you continue, read the worktree, the branch's commits, `.priory/` and the task's pull request.",
        before.0
    );
    assert!(typed.contains(&handover), "{typed}");
    assert_eq!(
        typed
            .matches("Answer to ask 1 (revision 1): sqlite")
            .count(),
        1,
        "{typed}"
    );

    // Main has room again, and the new session still resumes on second.
    reading(
        &setup,
        "default",
        &setup.dir.join("fake/rate-limit-info"),
        10.0,
    );
    answer(&setup, "2");

    let runs = setup.until("runs", |rows| rows.len() == 3);
    assert_eq!([&runs[2][4], &runs[2][12]], [&new, "second"]);
    assert_eq!(until_config_dirs(&setup, 3)[2], format!("{dir}/second"));
    assert!(has(&launched(&setup), ["--resume", &new]));
}

#[test]
fn fresh_refuses_a_running_task() {
    let mut setup = Setup::new("fresh-running");
    setup.hold("hold-stop");
    setup.calls(&[result("passed")]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "running")
    });

    assert!(
        refused(&setup).contains("task 1 is running: a new session starts only between its runs")
    );
    setup.release("hold-stop");
}

#[test]
fn fresh_refuses_a_shared_agents_session() {
    let mut setup = shared("fresh-shared");
    setup.calls(&[ask()]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "asleep")
    });

    assert!(refused(&setup).contains(
        "agent implementer shares one session with every task, so task 1 has no session of its own to drop"
    ));
    assert_eq!(setup.rows("tasks")[0][4], "asleep");
}
