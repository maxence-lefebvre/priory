use super::*;

/// A task asleep on its ask, whose agent session is in the first run's row.
fn asleep(name: &str) -> (Setup, String) {
    let mut setup = Setup::new(name);
    setup.calls(&[ask()]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "asleep")
    });
    let session = setup.rows("runs")[0][4].clone();
    (setup, session)
}

fn answer(setup: &Setup) {
    let answered = setup.priory(&["answer", "1", "sqlite", "--revision", "1"]);
    assert!(answered.status.success(), "{answered:?}");
}

/// The actions of the `factory.task.repaired` records, oldest first.
fn repairs(setup: &Setup) -> Vec<String> {
    String::from_utf8(setup.priory(&["trace"]).stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
        .filter(|event| event["type"] == "factory.task.repaired")
        .map(|event| event["data"]["action"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn a_resume_whose_session_is_gone_goes_on_in_a_new_session_that_says_the_conversation_is_lost() {
    let (setup, session) = asleep("lost-session");
    fs::write(setup.dir.join("fake/missing-resume"), "").unwrap();

    answer(&setup);

    let runs = setup.within(30, "runs", |rows| {
        rows.get(1).is_some_and(|row| row[7] == "unresumed")
    });
    assert_eq!(runs[1][4], session);
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    let runs = setup.rows("runs");
    assert_eq!(runs.len(), 3, "{runs:?}");
    assert_ne!(runs[2][4], session);
    assert!(has(&launched(&setup), ["--session-id", &runs[2][4]]));
    let typed = setup.typed();
    let (branch, _) = branch(&setup);
    let first = format!(
        "Priory repaired this task after: run 2 exited: claude has no conversation of session {session} to resume. Cause: claude no longer has the earlier conversation, so it is lost; this task works on branch {branch}. Action: new session. Check the worktree, then continue."
    );
    assert!(typed[1].starts_with(&first), "{typed:?}");
    assert!(!typed[1].contains("transcript"), "{typed:?}");
    let answer = "Answer to ask 1 (revision 1): sqlite";
    assert_eq!(
        typed
            .iter()
            .map(|prompt| prompt.matches(answer).count())
            .sum::<usize>(),
        1
    );
    assert!(typed[1].contains(answer), "{typed:?}");
    assert_eq!(repairs(&setup), ["new session"]);
    assert_ne!(setup.rows("tasks")[0][4], "blocked");
}

#[test]
fn a_resume_that_fails_for_another_reason_still_blocks_with_it() {
    let (setup, session) = asleep("resume-login");
    fs::write(
        setup.dir.join("fake/die"),
        format!("Invalid API key for session {session}. Please run /login\n"),
    )
    .unwrap();

    answer(&setup);

    let tasks = setup.within(30, "tasks", |rows| rows[0][4] == "blocked");
    assert_eq!(
        tasks[0][7],
        "run 2 exited: claude no longer runs in tmux session priory-1"
    );
    assert_eq!(setup.rows("runs")[1][7], "exited");
    assert_eq!(repairs(&setup), Vec::<String>::new());
}

#[test]
fn a_new_session_that_never_starts_after_the_repair_blocks() {
    let (setup, _) = asleep("lost-then-die");
    fs::write(setup.dir.join("fake/missing-resume"), "").unwrap();
    fs::write(setup.dir.join("fake/die"), "").unwrap();

    answer(&setup);

    let tasks = setup.within(30, "tasks", |rows| rows[0][4] == "blocked");
    assert_eq!(
        tasks[0][7],
        "run 3 exited: claude no longer runs in tmux session priory-1"
    );
    let runs = setup.rows("runs");
    let ends: Vec<_> = runs.iter().map(|row| &row[7]).collect();
    assert_eq!(ends, ["asleep", "unresumed", "exited"]);
    assert_eq!(repairs(&setup), ["new session"]);
}

#[test]
fn a_new_session_that_exits_with_no_progress_after_the_repair_fails() {
    let (setup, _) = asleep("lost-then-crash");
    fs::write(setup.dir.join("fake/missing-resume"), "").unwrap();
    fs::write(setup.dir.join("fake/crash"), "").unwrap();

    answer(&setup);

    let tasks = setup.within(30, "tasks", |rows| rows[0][4] == "failed");
    assert_eq!(
        tasks[0][7],
        "run 3 exited: claude no longer runs in tmux session priory-1; it failed again after its repair, so Priory did not restart the agent"
    );
    assert_eq!(repairs(&setup), ["new session"]);
}

#[test]
fn a_task_blocked_on_a_lost_session_before_the_repair_existed_starts_a_new_one_on_resume() {
    let (setup, session) = asleep("lost-before");
    // A blank pane and a readable transcript give no evidence, so the run blocks as it did before.
    fs::write(setup.dir.join("fake/die"), "").unwrap();
    answer(&setup);
    let tasks = setup.within(30, "tasks", |rows| rows[0][4] == "blocked");
    assert_eq!(
        tasks[0][7],
        "run 2 exited: claude no longer runs in tmux session priory-1"
    );
    assert_eq!(setup.rows("runs")[1][7], "exited");
    fs::remove_file(setup.dir.join("fake/die")).unwrap();
    fs::write(setup.dir.join("fake/missing-resume"), "").unwrap();

    let resumed = setup.priory(&["resume", "1"]);

    assert!(resumed.status.success(), "{resumed:?}");
    let runs = setup.within(30, "runs", |rows| {
        rows.len() == 4 && rows[2][7] == "unresumed"
    });
    assert_eq!(runs[2][4], session);
    assert_ne!(runs[3][4], session);
    setup.until("tasks", |rows| rows[0][4] == "running");
    assert_eq!(repairs(&setup), ["new session"]);
}
