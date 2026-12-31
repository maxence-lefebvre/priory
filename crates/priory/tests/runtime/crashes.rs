use super::*;

#[test]
fn a_crash_on_a_full_disk_the_sweep_cannot_free_fails_without_a_restart() {
    let mut setup = Setup::new("repair-disk");
    setup.publish(&requested(42));
    setup.start();
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);
    setup.disk(10);

    setup.quit("priory-1");

    let tasks = setup.until("tasks", |rows| rows[0][4] == "failed");
    let cause = "disk full (10.0 GB of disk free, keeps 20.0 GB free)";
    assert_eq!(
        tasks[0][7],
        format!(
            "run 1 exited: claude no longer runs in tmux session priory-1. Cause: {cause}. Action: sweep. The cause persists, so Priory did not restart the agent."
        )
    );
    assert_eq!(
        repairs(&setup),
        [[cause, "sweep", "failed"].map(str::to_owned)]
    );
    setup.disk(100);
    std::thread::sleep(Duration::from_millis(1100));
    assert_eq!(setup.rows("runs").len(), 1);
    let desk = setup.rows("desk");
    assert_eq!([&desk[0][1], &desk[0][3]], ["failed", "1"]);
}

#[test]
fn a_crash_after_its_repair_leaves_the_task_failed_until_a_revive() {
    let mut setup = Setup::new("crash");
    setup.hold("crash");
    setup.publish(&requested(42));

    setup.start_probing();

    let tasks = setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "failed")
    });
    assert_eq!(
        tasks[0][7],
        "run 2 exited: claude no longer runs in tmux session priory-1; it failed again after its repair, so Priory did not restart the agent"
    );
    let runs = setup.rows("runs");
    assert_eq!([&runs[0][7], &runs[1][7]], ["exited", "exited"]);
    assert!(setup.typed()[1].starts_with(
        "Priory repaired this task after: run 1 exited: claude no longer runs in tmux session priory-1. Cause: the harness crashed. Action: restart."
    ));
    assert_eq!(
        repairs(&setup),
        [["the harness crashed", "restart", "ready"].map(str::to_owned)]
    );
    setup.assert_blocks_commit_with_their_repairs();
    setup.gone("priory-1");
    setup.release("crash");

    let revived = setup.priory(&["revive", "1"]);

    assert!(revived.status.success(), "{revived:?}");
    setup.until("runs", |rows| rows.len() == 3);
    setup.until("tasks", |rows| rows[0][4] == "running");
}

/// The `factory.task.repaired` records' cause, action and outcome, oldest first.
fn repairs(setup: &Setup) -> Vec<[String; 3]> {
    let output = setup.priory(&["trace"]);
    String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
        .filter(|event| event["type"] == "factory.task.repaired")
        .map(|event| {
            ["cause", "action", "outcome"]
                .map(|field| event["data"][field].as_str().unwrap().to_owned())
        })
        .collect()
}

#[test]
fn a_crash_out_of_memory_restarts_the_agent_once_room_is_back_with_the_cause_in_its_prompt() {
    let mut setup = Setup::new("repair-memory");
    setup.hold("hold-submit");
    setup.publish(&requested(42));
    setup.start();
    setup.written("fake/pending");
    setup.memory(1);
    setup.hold("crash");

    setup.release("hold-submit");

    let tasks = setup.until("tasks", |rows| {
        rows[0][4] == "ready" && rows[0][7].starts_with("waits for room: 1.0 GB of memory free")
    });
    assert_eq!(setup.rows("runs")[0][7], "exited");
    assert_eq!(setup.rows("runs").len(), 1, "{tasks:?}");
    let cause = "out of memory (1.0 GB of memory free, needs 4.0 GB and keeps 6.4 GB free)";
    assert_eq!(
        repairs(&setup),
        [[cause, "wait for room", "ready"].map(str::to_owned)]
    );
    setup.release("crash");
    setup.memory(60);
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    assert_eq!(
        setup.typed()[1],
        format!(
            "Priory repaired this task after: run 1 exited: claude no longer runs in tmux session priory-1. Cause: {cause}. Action: wait for room. Check the worktree, then continue.\nEnd this step by calling the result tool of the priory MCP server with one of these outcomes: failed, passed.\n"
        )
    );
    assert_eq!(setup.rows("tasks")[0][4], "running");
}

#[test]
fn a_run_that_ends_its_turn_with_a_result_or_an_ask_is_not_flagged_when_its_agent_exits() {
    let mut setup = Setup::with_workflow("crash-after-call", STEPS);
    setup.hold("crash");
    setup.calls(&[result("hopeless"), ask()]);
    setup.publish(&requested(42));

    setup.start();

    // The two runs share one fake `claude`, so the second task arrives after the first run ends.
    setup.until("runs", |rows| rows.len() == 1 && rows[0][7] != "-");
    setup.publish(&requested(43));
    let runs = setup.until("runs", |rows| rows.len() == 2 && rows[1][7] != "-");
    assert_eq!([&runs[0][7], &runs[1][7]], ["dropped", "asleep"]);
    let tasks = setup.rows("tasks");
    assert_eq!([&tasks[0][4], &tasks[1][4]], ["dropped", "asleep"]);
    setup.gone("priory-2");
}

#[test]
fn a_turn_longer_than_its_step_timeout_ends_the_run_and_blocks_its_task() {
    let mut setup = Setup::with_workflow(
        "timeout",
        &WORKFLOW.replace(
            "effect = \"reversible\"",
            "effect = \"reversible\"\ntimeout = \"2s\"",
        ),
    );
    setup.hold("hold-stop");
    setup.publish(&requested(42));

    setup.start();

    let runs = setup.until("runs", |rows| {
        rows.first().is_some_and(|row| row[7] == "timeout")
    });
    assert_ne!(runs[0][6], "-");
    let tasks = setup.rows("tasks");
    assert_eq!(tasks[0][4], "blocked");
    assert_eq!(tasks[0][7], "run 1 timed out: its turn ran past 2s");
    setup.gone("priory-1");
}

#[test]
fn a_tmux_socket_path_over_the_limit_blocks_the_task_with_the_cause_first() {
    let mut setup = Setup::new("tmux-long");
    let long = setup.tmux.path().join("t".repeat(100));
    fs::create_dir_all(&long).unwrap();
    setup.publish(&requested(42));

    setup.start_with(
        Path::new(env!("CARGO_BIN_EXE_priory")),
        &[("TMUX_TMPDIR", long.to_str().unwrap())],
    );

    let tasks = setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "blocked")
    });
    let reason = &tasks[0][7];
    assert!(
        reason.starts_with("the tmux socket path ")
            && reason.contains("over the 108-byte limit of a Unix socket; set TMUX_TMPDIR"),
        "{reason}"
    );
    assert!(!reason.contains("new-session"), "{reason}");
}

/// Task 1's run live in priory-1, in a turn that does not end.
fn running(name: &str) -> Setup {
    let mut setup = Setup::new(name);
    setup.hold("hold-stop");
    setup.publish(&requested(42));
    setup.start();
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);
    setup
}

#[test]
fn an_exit_then_a_loss_with_no_progress_between_blocks_the_task() {
    let setup = running("exit-then-lost");
    setup.quit("priory-1");
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);

    setup.tmux(&["kill-server"]);

    let tasks = setup.until("tasks", |rows| rows[0][4] == "blocked");
    assert_eq!(
        tasks[0][7],
        "run 2 was lost right after its repair, before it made progress: tmux session priory-1 is gone"
    );
    let runs = setup.rows("runs");
    assert_eq!(
        runs.iter().map(|row| &row[7]).collect::<Vec<_>>(),
        ["exited", "lost"]
    );
}

#[test]
fn a_loss_then_an_exit_is_repaired_and_a_loss_after_the_repair_blocks_the_task() {
    let setup = running("lost-exit-lost");
    setup.tmux(&["kill-server"]);
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);

    setup.quit("priory-1");

    setup.until("outbox", |rows| {
        rows.iter()
            .any(|row| row[3] == "confirmed" && row[4].starts_with("Priory repaired this task"))
    });
    let runs = setup.rows("runs");
    assert_eq!(
        runs.iter().map(|row| &row[7]).collect::<Vec<_>>(),
        ["lost", "exited", "-"]
    );

    setup.tmux(&["kill-server"]);

    let tasks = setup.until("tasks", |rows| rows[0][4] == "blocked");
    assert_eq!(
        tasks[0][7],
        "run 3 was lost right after its repair, before it made progress: tmux session priory-1 is gone"
    );
    let runs = setup.rows("runs");
    assert_eq!(
        runs.iter().map(|row| &row[7]).collect::<Vec<_>>(),
        ["lost", "exited", "lost"]
    );
}

#[test]
fn a_loss_then_a_resume_with_no_session_start_goes_on_in_a_new_session() {
    let setup = running("lost-unresumed");
    let session = setup.rows("runs")[0][4].clone();
    fs::write(setup.dir.join("fake/silent-resume"), READY_PROMPT).unwrap();

    setup.tmux(&["kill-server"]);

    let runs = setup.within(150, "runs", |rows| {
        rows.len() == 3 && rows[1][7] == "unresumed"
    });
    assert_eq!(runs[0][7], "lost");
    assert_eq!(runs[1][4], session);
    assert_ne!(runs[2][4], session);
    setup.until("tasks", |rows| rows[0][4] == "running");
}
