use super::*;

#[test]
fn two_tasks_of_a_shared_agent_resume_one_session_one_after_the_other() {
    let mut setup = shared("shared-resume");
    setup.calls(&[result("passed")]);
    setup.publish(&requested(42));
    setup.publish(&requested(43));

    setup.start();

    let runs = setup.until("runs", |rows| rows.len() == 2);
    assert_eq!([&runs[0][1], &runs[0][7]], ["1", "done"], "{runs:?}");
    assert_eq!(runs[1][1], "2");
    assert_eq!(runs[0][4], runs[1][4], "one session serves both tasks");
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    assert!(has(&launched(&setup), ["--resume", &runs[0][4]]));
    let typed = setup.typed();
    let worktree = setup.dir.join("home/worktrees/owner/repo/2");
    let intro = typed[1].lines().next().unwrap();
    for part in [
        "task 2",
        "github:owner/repo#43",
        "agent-label",
        worktree.to_str().unwrap(),
    ] {
        assert!(intro.contains(part), "{part} in {intro}");
    }
}

#[test]
fn a_shared_session_whose_tasks_each_end_in_one_result_is_compacted_when_resumed() {
    let mut setup = shared("shared-compact");
    let lead = LEAD.replace(
        "session = \"shared\"\n",
        "session = \"shared\"\ncompactAt = 5000\n",
    );
    fs::write(setup.dir.join("factory/agents/implementer/agent.md"), lead).unwrap();
    setup.contexts(&[6000, 6000, 1000]);
    // Task 2's first result is refused while the compact is queued, so it ends its turn.
    setup.calls(&[
        result("passed"),
        result("passed"),
        result("passed"),
        result("passed"),
    ]);
    setup.publish(&requested(42));
    setup.publish(&requested(43));

    setup.start();

    setup.until("tasks", |rows| {
        rows.len() == 2 && rows.iter().all(|row| row[4] == "done")
    });
    let typed = setup.typed();
    assert_eq!(setup.compactions(), 1, "{typed:?}");
    assert!(
        typed[2].starts_with("/compact Keep what task "),
        "{typed:?}"
    );
    assert!(
        typed[3].starts_with(
            "Priory compacted this conversation, as you asked. You are on task 2, at step implement."
        ),
        "{typed:?}"
    );
}

#[test]
fn a_task_waits_for_a_shared_agent_while_another_task_runs_it_then_starts() {
    let mut setup = shared("shared-wait");
    setup.calls(&[result("passed")]);
    setup.hold("hold-stop");
    setup.publish(&requested(42));
    setup.publish(&requested(43));

    setup.start();

    let reason = "waits for agent implementer: its shared session serves task 1";
    // Task 1's worktree is made on a thread, and its start holds the session meanwhile.
    let tasks = setup.until("tasks", |rows| {
        rows.len() == 2 && rows[1][7] == reason && rows[0][4] == "running"
    });
    assert_eq!([&tasks[0][4], &tasks[1][4]], ["running", "queued"]);
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(setup.rows("runs").len(), 1);
    setup.release("hold-stop");
    let tasks = setup.until("tasks", |rows| rows[1][4] == "running");
    assert_eq!([&tasks[0][4], &tasks[1][7]], ["done", "-"]);
}

#[test]
fn a_per_task_agent_gets_one_session_per_task() {
    let mut setup = Setup::new("per-task-sessions");
    setup.publish(&requested(42));
    setup.publish(&requested(43));

    setup.start();

    let runs = setup.until("runs", |rows| with(rows, 6, "-") == 2);
    assert_ne!(runs[0][4], runs[1][4]);
}

#[test]
fn an_agent_turned_back_to_per_task_starts_new_sessions_rather_than_resume_the_shared_one() {
    let mut setup = shared("unshared");
    setup.calls(&[ask(), ask()]);
    setup.publish(&requested(42));
    setup.publish(&requested(43));
    setup.start();
    let runs = setup.until("runs", |rows| with(rows, 7, "asleep") == 2);
    let shared = runs[0][4].clone();
    setup.crash();
    fs::write(setup.dir.join("factory/agents/implementer/agent.md"), AGENT).unwrap();
    setup.start();

    let deadline = Instant::now() + Duration::from_secs(60);
    for ask in ["1", "2"] {
        while !setup
            .priory(&["answer", ask, "sqlite", "--revision", "1"])
            .status
            .success()
        {
            assert!(
                Instant::now() < deadline,
                "the daemon never took answer {ask}"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    let runs = setup.until("runs", |rows| with(rows, 6, "-") == 2);
    let (first, second) = (&runs[2][4], &runs[3][4]);
    assert!(
        first != &shared && second != &shared && first != second,
        "{runs:?}"
    );
}

#[test]
fn an_idle_shared_session_past_idle_compact_at_is_compacted_once_before_its_cache_expires() {
    let mut setup = idle_compacted("idle-compact");
    setup.contexts(&[6000]);
    setup.calls(&[result("passed")]);
    setup.publish(&requested(42));
    setup.start();
    let runs = setup.until("runs", |rows| with(rows, 7, "done") == 1);

    setup.idle_for(56);

    setup.until_compactions(1);
    assert!(has(&launched(&setup), ["--resume", &runs[0][4]]));
    setup.gone("priory-idle-implementer");
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(setup.compactions(), 1, "{:?}", setup.typed());
}

#[test]
fn a_busy_shared_session_is_not_compacted_however_long_its_turn() {
    let mut setup = idle_compacted("idle-compact-busy");
    setup.contexts(&[6000]);
    setup.calls(&[result("passed")]);
    setup.hold("hold-stop");
    setup.publish(&requested(42));
    setup.start();
    setup.written("fake/submitted");

    setup.idle_for(56);

    std::thread::sleep(Duration::from_millis(2500));
    assert_eq!(setup.compactions(), 0, "{:?}", setup.typed());
    setup.release("hold-stop");
    setup.until("runs", |rows| with(rows, 7, "done") == 1);
}

#[test]
fn a_resumed_shared_session_hears_once_that_its_agent_prompt_changed() {
    let mut setup = shared("definition-drift");
    setup.calls(&[result("passed"), result("passed"), result("passed")]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("runs", |rows| with(rows, 7, "done") == 1);
    setup.crash();
    let lead = LEAD.replace(
        "You implement one issue.",
        "You implement one issue, test first.",
    );
    fs::write(setup.dir.join("factory/agents/implementer/agent.md"), lead).unwrap();

    setup.publish(&requested(43));
    setup.start();
    setup.until("runs", |rows| with(rows, 7, "done") == 2);
    setup.publish(&requested(44));
    setup.until("runs", |rows| with(rows, 7, "done") == 3);

    let changed = "Your agent definition changed since this conversation started: its prompt.";
    let typed = setup.typed();
    assert_eq!(typed[1].lines().next(), Some(changed), "{typed:?}");
    assert!(typed[2].starts_with("This is task 3"), "{typed:?}");
    assert_eq!(
        typed
            .iter()
            .filter(|prompt| prompt.contains(changed))
            .count(),
        1,
        "{typed:?}"
    );
}

#[test]
fn a_shared_agent_that_asks_for_a_fresh_session_on_change_starts_one() {
    let mut setup = shared("definition-fresh");
    let lead = LEAD.replace(
        "session = \"shared\"\n",
        "session = \"shared\"\nonChange = \"fresh\"\n",
    );
    fs::write(setup.dir.join("factory/agents/implementer/agent.md"), &lead).unwrap();
    setup.calls(&[result("passed"), result("passed")]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("runs", |rows| with(rows, 7, "done") == 1);
    setup.crash();
    let lead = lead.replace("+++\nYou", "model = \"opus\"\n+++\nYou");
    fs::write(setup.dir.join("factory/agents/implementer/agent.md"), lead).unwrap();

    setup.publish(&requested(43));
    setup.start();

    let runs = setup.until("runs", |rows| with(rows, 7, "done") == 2);
    assert_ne!(runs[0][4], runs[1][4]);
    assert!(!launched(&setup).contains(&"--resume".to_owned()));
}

#[test]
fn fresh_after_idle_keeps_a_burst_in_one_session_and_starts_a_new_one_after_the_idle_time() {
    let mut setup = fresh_after_idle("fresh-after-idle");
    setup.calls(&[
        result("passed"),
        result("passed"),
        result("passed"),
        result("passed"),
    ]);
    setup.publish(&requested(42));
    setup.publish(&requested(43));
    setup.start();
    let runs = setup.until("runs", |rows| with(rows, 7, "done") == 2);
    assert_eq!(runs[0][4], runs[1][4], "a burst shares one session");

    setup.ended_ago(11);
    setup.publish(&requested(44));
    setup.until("runs", |rows| with(rows, 7, "done") == 3);
    setup.publish(&requested(45));

    let runs = setup.until("runs", |rows| with(rows, 7, "done") == 4);
    assert_ne!(runs[2][4], runs[0][4], "{runs:?}");
    assert_eq!(runs[3][4], runs[2][4], "{runs:?}");
    assert!(has(&launched(&setup), ["--resume", &runs[2][4]]));
}

#[test]
fn fresh_after_idle_counts_across_a_daemon_restart() {
    let mut setup = fresh_after_idle("fresh-after-idle-restart");
    setup.calls(&[result("passed"), result("passed"), result("passed")]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("runs", |rows| with(rows, 7, "done") == 1);
    setup.crash();
    setup.ended_ago(11);

    setup.publish(&requested(43));
    setup.start();
    setup.until("runs", |rows| with(rows, 7, "done") == 2);
    setup.publish(&requested(44));

    let runs = setup.until("runs", |rows| with(rows, 7, "done") == 3);
    assert_ne!(runs[1][4], runs[0][4], "{runs:?}");
    assert_eq!(runs[2][4], runs[1][4], "{runs:?}");
}

#[test]
fn fresh_after_idle_never_counts_a_live_run_as_idle() {
    let mut setup = fresh_after_idle("fresh-after-idle-live");
    setup.calls(&[result("passed"), result("passed"), result("passed")]);
    setup.publish(&requested(41));
    setup.start();
    setup.until("runs", |rows| with(rows, 7, "done") == 1);
    setup.hold("hold-stop");
    setup.publish(&requested(42));
    setup.publish(&requested(43));
    setup.until("tasks", |rows| rows.len() == 3 && rows[2][4] == "queued");
    setup.ended_ago(11);

    setup.release("hold-stop");

    let runs = setup.until("runs", |rows| with(rows, 7, "done") == 3);
    assert_eq!(
        runs[2][4], runs[1][4],
        "the queued task answers in the live run's session"
    );
}

#[test]
fn fresh_after_idle_lets_a_task_that_wakes_past_it_resume_its_own_session_while_others_join_the_new_one()
 {
    let mut setup = fresh_after_idle("fresh-after-idle-wake");
    setup.calls(&[ask(), result("passed"), result("passed"), result("passed")]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("runs", |rows| with(rows, 7, "asleep") == 1);
    setup.ended_ago(11);
    setup.publish(&requested(43));
    setup.until("runs", |rows| with(rows, 7, "done") == 1);

    let deadline = Instant::now() + Duration::from_secs(60);
    while !setup
        .priory(&["answer", "1", "sqlite", "--revision", "1"])
        .status
        .success()
    {
        assert!(
            Instant::now() < deadline,
            "the daemon never took the answer"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    setup.until("runs", |rows| with(rows, 7, "done") == 2);
    setup.publish(&requested(44));

    let runs = setup.until("runs", |rows| with(rows, 7, "done") == 3);
    let (s1, s2) = (&runs[0][4], &runs[1][4]);
    assert_ne!(s1, s2, "task 2 starts a new session: {runs:?}");
    assert_eq!(&runs[2][4], s1, "task 1 wakes in its own session: {runs:?}");
    assert_eq!(
        &runs[3][4], s2,
        "task 3 joins the newer shared session: {runs:?}"
    );
}

#[test]
fn a_shared_session_without_fresh_after_idle_is_resumed_however_long_it_sat_idle() {
    let mut setup = shared("no-fresh-after-idle");
    setup.calls(&[result("passed"), result("passed")]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("runs", |rows| with(rows, 7, "done") == 1);
    setup.ended_ago(24 * 60);
    setup.publish(&requested(43));

    let runs = setup.until("runs", |rows| with(rows, 7, "done") == 2);
    assert_eq!(runs[1][4], runs[0][4], "{runs:?}");
}

#[test]
fn a_listing_exits_quietly_when_its_reader_closes_the_pipe() {
    let setup = Setup::new("closed-pipe");
    let mut child = setup
        .command(env!("CARGO_BIN_EXE_priory"))
        .arg("desk")
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    drop(child.stdout.take());
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success(), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
}
