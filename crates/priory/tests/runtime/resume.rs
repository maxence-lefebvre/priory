use super::*;

#[test]
fn reaching_done_marks_the_task_done_and_reaching_stop_drops_it() {
    let mut setup = Setup::with_workflow("done", STEPS);
    setup.calls(&[result("ready"), result("passed")]);
    setup.publish(&requested(42));
    setup.start();

    let runs = setup.until("runs", |rows| rows.len() == 2 && rows[1][7] == "done");
    assert_eq!(setup.rows("tasks")[0][4], "done");
    setup.gone("priory-1");
    assert_ne!(runs[1][6], "-");
    setup.crash();
    fs::remove_file(setup.dir.join("fake/typed.log")).unwrap();
    setup.calls(&[result("hopeless")]);
    setup.publish(&requested(43));
    setup.start();

    let runs = setup.until("runs", |rows| rows.len() == 3 && rows[2][7] == "dropped");
    assert_ne!(runs[2][6], "-");
    assert_eq!(setup.rows("tasks")[1][4], "dropped");
}

#[test]
fn the_built_in_question_tool_is_denied_and_points_to_ask() {
    let mut setup = Setup::new("deny");
    setup.calls(&[json!({ "name": "AskUserQuestion" })]);
    setup.publish(&requested(42));

    setup.start();

    setup.written("fake/tools.log");
    let denied = &setup.replies()[0]["hookSpecificOutput"];
    assert_eq!(denied["permissionDecision"], "deny");
    assert!(
        denied["permissionDecisionReason"]
            .as_str()
            .unwrap()
            .contains("ask tool")
    );
}

#[test]
fn a_permission_request_is_denied_and_tells_the_agent_to_go_on_without_it() {
    let mut setup = Setup::new("permission");
    setup.calls(&[json!({ "name": "Write", "arguments": { "file_path": "/etc/x" } })]);
    setup.publish(&requested(42));

    setup.start();

    setup.written("fake/tools.log");
    let output = &setup.replies()[0]["hookSpecificOutput"];
    assert_eq!(output["hookEventName"], "PermissionRequest");
    assert_eq!(output["decision"]["behavior"], "deny");
    let message = output["decision"]["message"].as_str().unwrap();
    assert!(message.contains("never approves"), "{message}");
    assert!(message.contains("without it"), "{message}");
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(setup.rows("tasks")[0][4], "running");
}

#[test]
fn a_run_that_shows_a_permission_prompt_ends_and_blocks_its_task() {
    let mut setup = Setup::new("prompted");
    setup.hold("undecided");
    setup.hold("hold-stop");
    setup.calls(&[json!({ "name": "Bash", "arguments": { "command": "rm -rf /" } })]);
    setup.publish(&requested(42));

    setup.start();

    let runs = setup.until("runs", |rows| {
        rows.first().is_some_and(|row| row[7] == "permission")
    });
    assert_ne!(runs[0][6], "-");
    let tasks = setup.rows("tasks");
    assert_eq!(tasks[0][4], "blocked");
    assert_eq!(
        tasks[0][7],
        "run 1 stopped on a permission prompt: Claude needs your permission to use Bash"
    );
    setup.gone("priory-1");
}

#[test]
fn the_desk_lists_an_uncertain_prompt_a_blocked_task_and_an_open_ask_oldest_first() {
    let mut setup = Setup::with_workflow("desk", STEPS);
    setup.calls(&[
        json!({ "name": "Bash", "arguments": { "command": "rm -rf /" } }),
        ask(),
    ]);
    setup.hold("undecided");
    setup.hold("hold-stop");
    setup.hold("hold-submit");
    setup.publish(&requested(42));
    setup.start();
    setup.until("outbox", |rows| with(rows, 3, "attempted") == 1);
    setup.written("fake/pending");
    setup.crash();
    setup.start();
    setup.until("outbox", |rows| with(rows, 3, "uncertain") == 1);
    std::thread::sleep(Duration::from_millis(1100));
    // The agent submits other text, so the prompt stays uncertain.
    fs::write(setup.dir.join("fake/trailer"), " Wait.").unwrap();
    setup.release("hold-submit");

    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "blocked")
    });
    fs::remove_file(setup.dir.join("fake/trailer")).unwrap();
    std::thread::sleep(Duration::from_millis(1100));
    setup.hold("hold-submit");
    setup.release("hold-stop");
    setup.publish(&requested(43));
    std::thread::sleep(Duration::from_millis(1100));
    setup.release("hold-submit");
    setup.until("tasks", |rows| rows.len() == 2 && rows[1][4] == "asleep");

    let desk: Vec<_> = setup
        .rows("desk")
        .into_iter()
        .filter(|row| row[1] != "worktree")
        .collect();
    let items: Vec<_> = desk
        .iter()
        .map(|row| [&row[1], &row[2], &row[3]].map(String::as_str))
        .collect();
    assert_eq!(
        items,
        [
            ["prompt", "1", "1"],
            ["blocked", "1", "1"],
            ["ask", "1", "2"]
        ]
    );
    assert_eq!(
        desk[0][5],
        format!(
            "a prompt was typed but never confirmed: {}",
            prompted("Plan the change.", "hopeless, ready, unsure").replace('\n', "\\n")
        )
    );
    assert_eq!(
        desk[1][5],
        "run 1 stopped on a permission prompt: Claude needs your permission to use Bash"
    );
    assert_eq!(desk[2][5], r#"Which database? ["sqlite","postgres"]"#);
    assert!(
        desk.windows(2).all(|pair| pair[0][0] < pair[1][0]),
        "{desk:?}"
    );
}

#[test]
fn resume_restarts_a_blocked_task_in_its_session_and_cancel_drops_it_and_ends_its_run() {
    let mut setup = Setup::new("resume");
    setup.hold("undecided");
    setup.hold("hold-stop");
    setup.calls(&[json!({ "name": "Bash", "arguments": { "command": "rm -rf /" } })]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);
    let session = setup.rows("runs")[0][4].clone();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "blocked")
    });

    let resumed = setup.priory(&["resume", "1"]);

    assert!(resumed.status.success(), "{resumed:?}");
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    let runs = setup.rows("runs");
    assert_eq!([&runs[1][4], &runs[1][7]], [&session, "-"]);
    let args = fs::read_to_string(setup.dir.join("fake/args.log")).unwrap();
    assert!(args.contains(&format!("--resume\n{session}\n")), "{args}");
    assert!(args.contains("--permission-mode\nmanual\n"), "{args}");
    assert_eq!(
        setup.typed()[1],
        "A person resumed this task after: run 1 stopped on a permission prompt: Claude needs your permission to use Bash. Check the worktree, then continue.\nEnd this step by calling the result tool of the priory MCP server with one of these outcomes: failed, passed.\n"
    );
    let again = setup.priory(&["resume", "1"]);
    assert!(!again.status.success());
    assert_eq!(
        String::from_utf8_lossy(&again.stderr),
        "priory resume: task 1 is running, not blocked\n"
    );

    let cancelled = setup.priory(&["cancel", "1"]);

    assert!(cancelled.status.success(), "{cancelled:?}");
    let tasks = setup.rows("tasks");
    assert_eq!(
        [&tasks[0][4], &tasks[0][7]],
        ["dropped", "cancelled from the desk"]
    );
    assert_eq!(setup.rows("runs")[1][7], "cancelled");
    setup.gone("priory-1");
    assert!(setup.rows("desk").is_empty());
}

#[test]
fn a_snoozed_blocked_task_that_blocks_again_comes_back_early_with_a_new_failure() {
    let mut setup = Setup::new("snooze-blocked");
    setup.hold("undecided");
    setup.hold("hold-stop");
    let prompt = json!({ "name": "Bash", "arguments": { "command": "rm -rf /" } });
    setup.calls(&[prompt.clone(), prompt]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "blocked")
    });
    let snoozed = setup.priory(&["snooze", "blocked", "1", "--for", "1d"]);
    assert!(snoozed.status.success(), "{snoozed:?}");
    assert!(desk(&setup, &[]).is_empty());
    assert_eq!(setup.rows("tasks")[0][4], "blocked");

    let resumed = setup.priory(&["resume", "1"]);

    assert!(resumed.status.success(), "{resumed:?}");
    setup.until("runs", |rows| rows.len() == 2);
    setup.until("tasks", |rows| rows[0][4] == "blocked");
    let back = desk(&setup, &[]);
    assert_eq!([&back[0][1], &back[0][2]], ["blocked", "1"]);
    assert_eq!(back[0][7], "-");
    assert!(back[0][8].contains(r#""reason":"new failure""#), "{back:?}");
}

#[test]
fn resuming_a_task_whose_runs_never_started_queues_one_resume_line_and_one_ending() {
    let typed = resume_three_failed_launches(Setup::new("resume-unstarted"));
    assert_eq!(
        typed,
        "A person resumed this task. Check the worktree, then continue.\nImplement the issue.\nEnd this step by calling the result tool of the priory MCP server with one of these outcomes: failed, passed.\n"
    );
}

#[test]
fn resuming_a_shared_agents_task_whose_runs_never_started_queues_one_resume_line() {
    let typed = resume_three_failed_launches(shared("resume-shared"));
    assert_eq!(
        typed.matches("A person resumed this task").count(),
        1,
        "{typed}"
    );
}

/// The first prompt a run takes after three launches that died and a fourth resume.
fn resume_three_failed_launches(mut setup: Setup) -> String {
    setup.publish(&requested(42));
    setup.hold("die");
    setup.start();
    let blocked = |rows: &[Vec<String>]| rows.first().is_some_and(|row| row[4] == "blocked");
    setup.until("tasks", blocked);
    for _ in 0..2 {
        assert!(setup.priory(&["resume", "1"]).status.success());
        setup.until("runs", |rows| {
            rows.len() >= 2 && rows.iter().all(|row| row[6] != "-")
        });
        setup.until("tasks", blocked);
    }
    setup.release("die");

    let resumed = setup.priory(&["resume", "1"]);

    assert!(resumed.status.success(), "{resumed:?}");
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);
    setup.typed().remove(0)
}

const INTERRUPTED: &str = "Priory found tmux session priory-2 gone, as after a reboot or a killed tmux server, so this run was interrupted. Check the worktree, then continue.\nEnd this step by calling the result tool of the priory MCP server with one of these outcomes: hopeless, ready, unsure.\n";

#[test]
fn a_daemon_started_after_its_tmux_server_died_resumes_each_lost_run_once() {
    let mut setup = Setup::with_workflow("lost", STEPS);
    setup.calls(&[ask()]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "asleep")
    });
    setup.hold("hold-submit");
    setup.publish(&requested(43));
    setup.until("outbox", |rows| with(rows, 3, "attempted") == 1);
    setup.written("fake/pending");
    let session = setup.rows("runs")[1][4].clone();
    setup.reboot();
    setup.release("hold-submit");

    setup.start();

    let outbox = setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    assert_eq!(with(&outbox, 3, "uncertain"), 1);
    let runs = setup.rows("runs");
    assert_eq!(
        [&runs[1][7], &runs[2][4], &runs[2][7]],
        ["lost", &session, "-"]
    );
    let args = fs::read_to_string(setup.dir.join("fake/args.log")).unwrap();
    assert!(
        args.starts_with(&format!("--resume\n{session}\n")),
        "{args}"
    );
    assert_eq!(setup.typed()[1..2], [INTERRUPTED]);
    let tasks = setup.rows("tasks");
    assert_eq!([&tasks[0][4], &tasks[1][4]], ["asleep", "running"]);

    setup.reboot();
    setup.start();

    let tasks = setup.until("tasks", |rows| rows[1][4] == "blocked");
    assert_eq!(
        tasks[1][7],
        "run 3 was lost again before it made progress: tmux session priory-2 is gone"
    );
    assert_eq!(tasks[0][4], "asleep");
    let runs = setup.rows("runs");
    assert_eq!([runs.len(), with(&runs, 7, "lost")], [3, 2]);
}

#[test]
fn a_worktree_a_person_deleted_is_added_back_from_its_branch_on_the_next_run() {
    let mut setup = Setup::new("deleted-worktree");
    setup.publish(&requested(42));
    setup.start();
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);
    setup.reboot();
    let worktree = setup.dir.join("home/worktrees/owner/repo/1");
    fs::remove_dir_all(&worktree).unwrap();

    setup.start();

    let runs = setup.until("runs", |rows| rows.len() == 2 && rows[1][7] == "-");
    assert_eq!(runs[0][7], "lost");
    assert!(worktree.join("README.md").exists());
}

#[test]
fn an_answer_to_the_ask_of_a_cancelled_task_is_refused() {
    let mut setup = Setup::with_workflow("cancel-ask", STEPS);
    setup.calls(&[result("unsure")]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "asleep")
    });
    assert!(setup.priory(&["cancel", "1"]).status.success());

    let answered = setup.priory(&["answer", "1", "approved", "--revision", "1"]);

    assert!(!answered.status.success());
    assert_eq!(
        String::from_utf8_lossy(&answered.stderr),
        "priory answer: ask 1 was withdrawn when task 1 ended\n"
    );
    assert_eq!(setup.rows("tasks")[0][4], "dropped");
}

#[test]
fn a_resumed_task_gets_its_prompts_although_its_exited_run_left_an_uncertain_one() {
    let mut setup = Setup::new("resume-uncertain");
    setup.hold("undecided");
    setup.hold("hold-stop");
    setup.calls(&[json!({ "name": "Bash", "arguments": { "command": "rm -rf /" } })]);
    setup.hold("hold-submit");
    setup.publish(&requested(42));
    setup.start();
    setup.until("outbox", |rows| with(rows, 3, "attempted") == 1);
    setup.written("fake/pending");
    setup.crash();
    setup.start();
    setup.until("outbox", |rows| with(rows, 3, "uncertain") == 1);
    // The agent submits other text, so the prompt stays uncertain.
    fs::write(setup.dir.join("fake/trailer"), " Wait.").unwrap();
    setup.release("hold-submit");
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "blocked")
    });
    fs::remove_file(setup.dir.join("fake/trailer")).unwrap();

    assert!(setup.priory(&["resume", "1"]).status.success());

    let outbox = setup.until("outbox", |rows| {
        rows.iter()
            .any(|row| row[3] == "confirmed" && row[4].starts_with("A person resumed"))
    });
    assert_eq!(with(&outbox, 3, "uncertain"), 1);
    assert!(
        setup
            .typed()
            .iter()
            .any(|prompt| prompt.starts_with("A person resumed"))
    );
}

#[test]
fn a_run_moved_into_another_agents_step_with_an_unconfirmed_prompt_does_not_hold_back_the_next_run()
{
    let workflow = STEPS.replace(
        "agent = \"implementer\"\nprompt = \"Implement the plan.\"",
        "agent = \"reviewer\"\nprompt = \"Implement the plan.\"",
    );
    let mut setup = Setup::with_workflow("moved-unconfirmed", &workflow);
    // The agent submits other text, so its first prompt is never confirmed.
    fs::write(setup.dir.join("fake/trailer"), " Wait.").unwrap();
    setup.calls(&[result("ready")]);
    setup.hold("hold-call");
    setup.publish(&requested(42));
    setup.start();
    setup.written("fake/submitted");
    fs::remove_file(setup.dir.join("fake/trailer")).unwrap();
    setup.release("hold-call");

    // The first prompt turns uncertain once its run ends, before or after the next run's confirms.
    setup.until("outbox", |rows| {
        rows[0][3] == "uncertain"
            && rows
                .iter()
                .any(|row| row[3] == "confirmed" && row[4].starts_with("Implement the plan."))
    });

    assert_eq!(setup.rows("runs")[0][7], "moved");
    let typed = setup.typed();
    assert_eq!(
        typed
            .iter()
            .filter(|prompt| prompt.contains("Plan the change."))
            .count(),
        1,
        "{typed:?}"
    );
}

#[test]
fn a_run_carried_into_the_next_step_gets_no_prompt_while_its_process_may_hold_an_unconfirmed_one() {
    let mut setup = Setup::with_workflow("carried-unconfirmed", STEPS);
    // The agent submits other text, so its first prompt stays attempted.
    fs::write(setup.dir.join("fake/trailer"), " Wait.").unwrap();
    setup.calls(&[result("ready")]);
    setup.publish(&requested(42));
    setup.start();

    let runs = setup.until("runs", |rows| rows.len() == 2);
    std::thread::sleep(Duration::from_millis(1500));

    assert_eq!(runs[0][7], "moved");
    assert_eq!(setup.typed().len(), 1);
    assert_eq!(setup.rows("outbox")[1][3], "queued");
}

#[test]
fn an_upgrade_hands_the_unconfirmed_prompt_of_a_moved_run_to_the_live_run_that_carries_its_process()
{
    let mut setup = Setup::with_workflow("carried-upgrade", STEPS);
    fs::write(setup.dir.join("fake/trailer"), " Wait.").unwrap();
    setup.calls(&[result("ready")]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("runs", |rows| rows.len() == 2);
    setup.crash();
    // The state as the version before this fix left it.
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.execute_batch(UNDO_SINCE_SEARCH).unwrap();
    db.execute_batch(
        "UPDATE outbox SET run = 1 WHERE id = 1; ALTER TABLE tasks DROP COLUMN repo; ALTER TABLE outbox DROP COLUMN compact;
         PRAGMA user_version = 22;",
    )
    .unwrap();

    setup.start();

    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(setup.typed().len(), 1);
    assert_eq!(setup.rows("outbox")[1][3], "queued");
}

#[test]
fn a_task_blocked_before_its_first_run_gets_its_step_prompt_when_resumed() {
    let mut setup = Setup::new("blocked-unstarted");
    let origin = setup.dir.join("origin/owner/repo.git");
    let away = setup.dir.join("origin/away.git");
    fs::rename(&origin, &away).unwrap();
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "blocked")
    });
    fs::rename(&away, &origin).unwrap();

    assert!(setup.priory(&["resume", "1"]).status.success());

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);
    let first = &setup.typed()[0];
    assert!(first.starts_with("Implement the issue.\n"), "{first}");
}

#[test]
fn a_codex_run_lost_before_its_session_start_hands_its_first_prompt_to_the_next_run() {
    let mut setup = Setup::new("codex-lost-unstarted");
    fs::write(setup.dir.join("factory/agents/implementer/agent.md"), CODEX).unwrap();
    setup.hold("silent");
    setup.publish(&requested(42));
    setup.start();
    setup.written("fake/pid");
    setup.reboot();
    setup.release("silent");

    setup.start();

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);
    let prompt = fs::read_to_string(setup.dir.join("fake/codex-prompt")).unwrap();
    assert!(
        prompt.starts_with("Priory found tmux session priory-1 gone"),
        "{prompt}"
    );
    assert!(prompt.contains("\nImplement the issue.\n"), "{prompt}");
}

#[test]
fn a_revived_task_gets_none_of_the_prompts_its_earlier_generation_left_queued() {
    let mut setup = Setup::new("revive-queued");
    setup.publish(&requested(42));
    setup.hold("hold-stop");
    setup.start();
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);
    setup.publish(&labeled(42));
    setup.until("outbox", |rows| rows.len() == 2);
    assert!(setup.priory(&["cancel", "1"]).status.success());

    assert!(setup.priory(&["revive", "1"]).status.success());

    setup.until("outbox", |rows| {
        rows.iter()
            .any(|row| row[3] == "confirmed" && row[4].starts_with("A person revived"))
    });
    let revived = setup.typed().pop().unwrap();
    assert!(revived.contains("\nImplement the issue.\n"), "{revived}");
    assert!(!revived.contains("github.issues.labeled"), "{revived}");
}

#[test]
fn a_codex_run_that_exits_before_its_session_start_after_a_daemon_restart_keeps_its_first_prompt() {
    let mut setup = Setup::new("codex-exit-unstarted");
    fs::write(setup.dir.join("factory/agents/implementer/agent.md"), CODEX).unwrap();
    setup.hold("silent");
    setup.publish(&requested(42));
    setup.start();
    setup.written("fake/pid");
    setup.crash();
    setup.start();
    setup.until("outbox", |rows| with(rows, 3, "uncertain") == 1);
    let pid = fs::read_to_string(setup.dir.join("fake/pid")).unwrap();
    // The restarted daemon checks the panes it found before this one exits.
    std::thread::sleep(Duration::from_millis(1500));
    let _ = harness::command("kill").args(["-9", pid.trim()]).status();
    setup.until("tasks", |rows| rows[0][4] == "blocked");
    setup.release("silent");

    assert!(setup.priory(&["resume", "1"]).status.success());

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);
    let prompt = fs::read_to_string(setup.dir.join("fake/codex-prompt")).unwrap();
    assert!(prompt.contains("Implement the issue.\n"), "{prompt}");
}

#[test]
fn a_lost_run_that_asked_since_the_last_loss_resumes_again() {
    let mut setup = Setup::with_workflow("lost-progress", STEPS);
    setup.publish(&requested(42));
    setup.start();
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);
    setup.reboot();
    setup.calls(&[ask()]);
    setup.hold("hold-stop");
    setup.start();
    setup.written("fake/tools.log");
    assert!(
        setup
            .priory(&["answer", "1", "sqlite", "--revision", "1"])
            .status
            .success()
    );

    setup.reboot();
    setup.release("hold-stop");
    setup.start();

    let runs = setup.until("runs", |rows| rows.len() == 3);
    assert_eq!(
        [&runs[0][7], &runs[1][7], &runs[2][7]],
        ["lost", "lost", "-"]
    );
    assert_eq!(setup.rows("tasks")[0][4], "running");
}
