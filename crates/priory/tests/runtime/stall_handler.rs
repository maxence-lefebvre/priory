use super::*;

#[test]
fn a_stalled_run_gets_a_handler_call_whose_nudge_reaches_its_pane_and_whose_cost_is_reported() {
    let mut setup = stalls("handler-nudge", WORKFLOW);
    setup.answers(&[json!({ "action": "nudge", "text": "Run the tests, then call result." })]);
    setup.publish(&requested(42));

    setup.start();

    // The silent turn, its Stop nudge, then the handler's nudge, after a real 2 s stall.
    setup.until("outbox", |rows| with(rows, 3, "confirmed") == 3);
    let typed = setup.typed();
    assert!(
        typed[2].contains("Run the tests, then call result."),
        "{typed:?}"
    );
    let asked = setup.handled();
    assert_eq!(asked.len(), 1, "{asked:?}");
    for part in ["Implement the issue.", "fake turn 2 ended", "\"action\""] {
        assert!(asked[0].contains(part), "{part} not in {}", asked[0]);
    }
    let args = fs::read_to_string(setup.dir.join("fake/handler-args.log")).unwrap();
    assert!(args.contains("haiku"), "{args}");
    assert!(args.contains("--tools\n\n"), "{args}");
    let attachments = fs::read_to_string(setup.dir.join("fake/handler-attachments.log")).unwrap();
    assert_eq!(attachments, "1\n");
    let records = setup.handler_records();
    assert_eq!(records.len(), 1, "{records:?}");
    let data = &records[0]["data"];
    assert_eq!(
        [&data["task"], &data["run"], &data["action"], &data["model"]],
        ["1", "1", "nudge", "claude-fake-haiku"]
    );
    fs::write(
        setup.dir.join("factory/prices.toml"),
        "[claude-fake-haiku]\ninput = 1.0\noutput = 5.0\ncache_read = 0.1\ncache_write = 1.25\n",
    )
    .unwrap();
    let report = setup.report(&["--workflow", "implement", "--cost"]);
    assert!(
        report.contains(
            &[
                "1",
                "handler",
                "claude-fake-haiku",
                "300",
                "20",
                "0",
                "40",
                "$0.000450"
            ]
            .map(str::to_owned)
            .to_vec()
        ),
        "{report:?}"
    );
}

#[test]
fn the_handler_reads_the_agent_pane_when_a_person_opened_another_pane() {
    let mut setup = stalls("handler-pane", WORKFLOW);
    setup.answers(&[json!({ "action": "nudge", "text": "Run the tests, then call result." })]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);

    // The new pane is active and changes all the time, while the agent's pane stays still.
    let ticker = "while :; do echo tick-$(date +%s%N); sleep 0.2; done";
    assert!(
        setup
            .tmux(&["split-window", "-t", "=priory-1:", "--", "sh", "-c", ticker])
            .status
            .success()
    );

    setup.written("fake/handler.log");
    let asked = setup.handled();
    assert!(asked[0].contains("fake turn"), "{asked:?}");
    assert!(!asked[0].contains("tick-"), "{asked:?}");
}

#[test]
fn a_restart_answer_ends_the_stalled_run_and_resumes_its_session_in_a_new_run() {
    let mut setup = stalls("handler-restart", WORKFLOW);
    setup.answers(&[json!({ "action": "restart", "why": "its input looks wedged" })]);
    setup.publish(&requested(42));

    setup.start();

    setup.until("runs", |rows| {
        rows.first().is_some_and(|row| row[7] == "restarted")
    });
    let runs = setup.within(20, "runs", |rows| rows.len() == 2);
    assert_eq!(runs[1][4], runs[0][4]);
    // The new run's silent turn earns a Stop nudge, which may already be confirmed too.
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 3);
    assert!(has(&launched(&setup), ["--resume", &runs[0][4]]));
    let typed = setup.typed();
    assert!(
        typed[2].starts_with(
            "Priory's handler restarted this run after it stalled: its input looks wedged."
        ),
        "{typed:?}"
    );
    assert_eq!(setup.handler_records()[0]["data"]["action"], "restart");
}

#[test]
fn a_run_asleep_on_a_wait_never_gets_a_handler_call() {
    let mut setup = stalls("handler-asleep", WORKFLOW);
    setup.calls(&[wait(json!({ "type": "time", "until": "1 hour" }))]);
    // The run stays live on its open wait until its Stop.
    setup.hold("hold-stop");
    setup.publish(&requested(42));

    setup.start();

    setup.until("waits", |rows| rows.len() == 1);
    std::thread::sleep(Duration::from_secs(4));
    setup.release("hold-stop");
    setup.until("tasks", |rows| rows[0][4] == "asleep");
    std::thread::sleep(Duration::from_secs(3));
    assert!(setup.handled().is_empty(), "{:?}", setup.handled());
    assert!(setup.handler_records().is_empty());
}

#[test]
fn a_run_gets_at_most_three_handler_calls() {
    let mut setup = stalls("handler-cap", WORKFLOW);
    let nudge = json!({ "action": "nudge", "text": "Carry on." });
    setup.answers(&[nudge.clone(), nudge.clone(), nudge.clone(), nudge]);
    setup.publish(&requested(42));

    setup.start();

    // The silent turn, its Stop nudge, then one prompt per handler call, each after a 2 s stall.
    setup.until("outbox", |rows| with(rows, 3, "confirmed") == 5);
    std::thread::sleep(Duration::from_secs(5));
    assert_eq!(setup.handled().len(), 3);
    assert_eq!(setup.handler_records().len(), 3);
    assert_eq!(setup.rows("outbox").len(), 5);
}

#[test]
fn a_left_stall_gets_no_second_call_even_after_a_daemon_restart() {
    let mut setup = stalls("handler-leave", WORKFLOW);
    setup.answers(&[json!({ "action": "leave", "why": "it reads a long log" })]);
    setup.publish(&requested(42));

    setup.start();

    setup.until("outbox", |rows| with(rows, 3, "confirmed") == 2);
    let deadline = Instant::now() + Duration::from_secs(60);
    while setup.handler_records().is_empty() {
        assert!(Instant::now() < deadline, "no handler call");
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(calls_on_the_last_screen(&setup), 1, "{:?}", setup.handled());
    setup.crash();
    setup.start();
    std::thread::sleep(Duration::from_secs(5));
    assert_eq!(calls_on_the_last_screen(&setup), 1, "{:?}", setup.handled());
    let records = setup.handler_records();
    assert_eq!(
        [&records[0]["data"]["action"], &records[0]["data"]["text"]],
        ["leave", "it reads a long log"]
    );
}

#[test]
fn a_free_disk_wait_fires_when_room_comes_back() {
    let mut setup = Setup::new("disk-wait");
    setup.disk(30);
    setup.calls(&[wait(json!({ "type": "disk", "gb": 50 }))]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("runs", |rows| {
        rows.first().is_some_and(|row| row[7] == "asleep")
    });
    assert_eq!(setup.rows("waits")[0][3..5], ["disk", "50.0 GB free"]);
    stays_asleep(&setup);

    setup.disk(60);

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    assert_eq!(
        setup.typed()[1],
        "wait 1 fired: 60.0 GB of disk free\nEnd this step by calling the result tool of the priory MCP server with one of these outcomes: failed, passed.\n"
    );
}

#[test]
fn a_revive_into_a_code_step_recreates_a_swept_worktree() {
    let mut setup = Setup::with_workflow("revive-code-step", AUTONOMOUS);
    let mut failed = passed_with_evidence();
    failed["arguments"]["outcome"] = json!("failed");
    setup.calls(&[failed]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "dropped")
    });
    setup.gone("priory-1");
    let commit = setup.commit(1, "widget.txt");
    setup.git(
        &setup.clone(),
        &["worktree", "remove", setup.worktree(1).to_str().unwrap()],
    );

    let revived = setup.priory(&["revive", "1", "--step", "open-pr"]);

    assert!(revived.status.success(), "{revived:?}");
    let actions = setup.until("actions", |rows| rows.len() == 1);
    assert_eq!(actions[0][4..7], ["opened", "github:owner/repo#7", &commit]);
    assert_eq!(setup.pushed("priory/1"), commit);
}

#[test]
fn a_code_step_that_waits_for_disk_lets_a_younger_code_step_act() {
    let mut setup = Setup::with_workflow("disk-wait-skipped", AUTONOMOUS);
    let mut failed = passed_with_evidence();
    failed["arguments"]["outcome"] = json!("failed");
    setup.calls(&[failed.clone(), failed]);
    setup.publish(&requested(42));
    setup.publish(&requested(43));
    setup.start();
    setup.until("tasks", |rows| {
        rows.len() == 2 && rows.iter().all(|row| row[4] == "dropped")
    });
    setup.gone("priory-1");
    setup.gone("priory-2");
    setup.commit(1, "widget.txt");
    let younger = setup.commit(2, "gadget.txt");
    setup.git(
        &setup.clone(),
        &["worktree", "remove", setup.worktree(1).to_str().unwrap()],
    );
    setup.disk(10);

    for task in ["1", "2"] {
        let revived = setup.priory(&["revive", task, "--step", "open-pr"]);
        assert!(revived.status.success(), "{revived:?}");
    }

    let actions = setup.until("actions", |rows| rows.len() == 1);
    assert_eq!(actions[0][4], "opened");
    assert_eq!(setup.pushed("priory/2"), younger);
    let tasks = setup.rows("tasks");
    assert_eq!(
        tasks[0][4..8],
        [
            "ready",
            "later",
            "none/misc",
            "waits for room to add back its worktree"
        ]
    );
}

#[test]
fn an_approval_answered_while_retired_opens_the_pull_request_once_disk_allows() {
    let mut setup = asked_to_open("retire-approval", OPEN_PR);
    let commit = setup.commit(1, "widget.txt");
    setup.crash();
    setup.disk(10);
    setup.start();
    setup.removed(1);

    let answered = setup.priory(&["answer", "1", "open", "--revision", "1"]);

    assert!(answered.status.success(), "{answered:?}");
    setup.until("tasks", |rows| {
        rows[0][4] == "ready" && rows[0][7] == "waits for room to add back its worktree"
    });
    assert!(setup.rows("actions").is_empty());
    setup.disk(100);
    let actions = setup.until("actions", |rows| rows.len() == 1);
    assert_eq!(actions[0][4..7], ["opened", "github:owner/repo#7", &commit]);
}

#[test]
fn a_handler_call_that_fails_never_acts_but_its_cost_is_traced() {
    let mut setup = stalls("handler-fail", WORKFLOW);
    setup.answers(&[json!({ "action": "restart", "why": "wedged" })]);
    setup.hold("handler-fail");
    setup.publish(&requested(42));

    setup.start();

    let deadline = Instant::now() + Duration::from_secs(20);
    while setup.handler_records().is_empty() {
        assert!(Instant::now() < deadline, "no handler call");
        std::thread::sleep(Duration::from_millis(100));
    }
    let data = &setup.handler_records()[0]["data"];
    assert_eq!(data["action"], "leave");
    assert_eq!(data["text"], "the handler call failed: exit 1");
    assert_eq!(data["tokens"]["input"], 300);
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(setup.rows("runs").len(), 1);
}

/// The stall reports the desk shows, by their line.
fn stall_reports(setup: &Setup) -> Vec<String> {
    desk(setup, &[])
        .into_iter()
        .filter(|row| row[1] == "report" && row[5].starts_with("stall: run "))
        .map(|row| row[5].clone())
        .collect()
}

/// Waits for a handler call that read the run's last screen, which ends in `fake turn 2 ended`,
/// and returns how many did. The fake draws that line after its Stop hook returns, which can be
/// past the 2 s stall under load: a call on the screen before it is then a stall of its own.
fn calls_on_the_last_screen(setup: &Setup) -> usize {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let calls = setup
            .handled()
            .iter()
            .filter(|asked| asked.contains("fake turn 2 ended"))
            .count();
        if calls > 0 {
            return calls;
        }
        assert!(Instant::now() < deadline, "{:?}", setup.handled());
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Polls the desk until it shows `count` stall reports, and returns them.
fn until_stall_reports(setup: &Setup, count: usize) -> Vec<String> {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let reports = stall_reports(setup);
        if reports.len() == count {
            return reports;
        }
        assert!(Instant::now() < deadline, "{reports:?}");
        std::thread::sleep(Duration::from_millis(200));
    }
}

#[test]
fn a_factory_without_a_handler_reports_a_stall_on_the_desk_until_the_pane_changes() {
    let mut setup = Setup::new("handler-unset");
    fs::write(
        setup.dir.join("factory/factory.toml"),
        "name = \"demo\"\nstalled = \"2s\"\n",
    )
    .unwrap();
    setup.publish(&requested(42));

    setup.start();

    setup.until("outbox", |rows| with(rows, 3, "confirmed") == 2);
    let reports = until_stall_reports(&setup, 1);
    assert!(
        reports[0].starts_with(
            "stall: run 1 of task 1 sent no hook event and its screen did not change for "
        ) && reports[0].ends_with("its screen ends with: fake turn 2 ended"),
        "{reports:?}"
    );
    std::thread::sleep(Duration::from_secs(3));
    assert_eq!(stall_reports(&setup), reports, "one report per stall");
    assert!(setup.handled().is_empty(), "{:?}", setup.handled());
    assert!(setup.handler_records().is_empty());

    setup.tmux(&["send-keys", "-t", "priory-1", "-l", "still there?"]);

    let deadline = Instant::now() + Duration::from_secs(30);
    let reports = loop {
        let now = stall_reports(&setup);
        if now.len() == 1 && now != reports {
            break now;
        }
        assert!(Instant::now() < deadline, "{now:?}");
        std::thread::sleep(Duration::from_millis(200));
    };
    assert!(
        reports[0].ends_with("its screen ends with: still there?"),
        "the first report reads itself once the pane changes, and the next stall posts its own: {reports:?}"
    );
}

#[test]
fn a_run_stalled_on_a_known_claude_panel_gets_one_esc_and_a_desk_report() {
    let mut setup = Setup::new("handler-panel");
    fs::write(
        setup.dir.join("factory/factory.toml"),
        "name = \"demo\"\nstalled = \"2s\"\n",
    )
    .unwrap();
    fs::write(
        setup.dir.join("fake/panel-2"),
        "Teach auto mode about your environment?\nBackground update waiting while this panel is open\n",
    )
    .unwrap();
    setup.publish(&requested(42));

    setup.start();

    let deadline = Instant::now() + Duration::from_secs(30);
    while !setup.dir.join("fake/keys.log").exists() {
        assert!(Instant::now() < deadline, "no Esc reached the pane");
        std::thread::sleep(Duration::from_millis(100));
    }
    let pressed = || -> Vec<String> {
        desk(&setup, &[])
            .into_iter()
            .filter(|row| row[1] == "report" && row[5].contains("pressed Esc"))
            .map(|row| row[5].clone())
            .collect()
    };
    let expected = [
        "stall: Priory pressed Esc on Claude Code's panel \"Teach auto mode about your environment?\" in run 1 of task 1, since it held the session",
    ];
    while pressed().is_empty() {
        assert!(Instant::now() < deadline, "no report of the Esc");
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(pressed(), expected);
    std::thread::sleep(Duration::from_secs(4));
    assert_eq!(pressed(), expected, "one Esc per panel");
    let keys = fs::read_to_string(setup.dir.join("fake/keys.log")).unwrap();
    assert_eq!(keys, "escape\n");

    let said = setup.priory(&["say", "1", "Go on."]);
    assert!(said.status.success(), "{said:?}");

    let deadline = Instant::now() + Duration::from_secs(30);
    while !pressed().is_empty() {
        assert!(
            Instant::now() < deadline,
            "the Esc's report stays after the next turn started"
        );
        std::thread::sleep(Duration::from_millis(200));
    }
    assert!(
        setup.typed().iter().any(|typed| typed.contains("Go on.")),
        "{:?}",
        setup.typed()
    );
}

#[test]
fn a_stall_the_handler_leaves_reaches_the_desk() {
    let mut setup = stalls("handler-leave-report", WORKFLOW);
    setup.answers(&[json!({ "action": "leave", "why": "it waits on a build" })]);
    setup.publish(&requested(42));

    setup.start();

    let reports = until_stall_reports(&setup, 1);
    assert!(
        reports[0].starts_with("stall: run 1 of task 1 "),
        "{reports:?}"
    );
    assert_eq!(calls_on_the_last_screen(&setup), 1, "{:?}", setup.handled());
    let records = setup.handler_records();
    assert!(
        records
            .iter()
            .all(|record| record["data"]["action"] == "leave"),
        "{records:?}"
    );
}

#[test]
fn the_tldr_tool_refuses_a_tldr_over_the_limit_with_its_count_then_stores_one_the_search_tool_finds()
 {
    let mut setup = Setup::new("tldr-tool");
    let long = vec!["gate"; 181].join(" ");
    setup.calls(&[
        json!({ "name": "tldr", "arguments": { "text": long } }),
        json!({ "name": "tldr", "arguments": { "text": "Rework the done gate so it ends on a close." } }),
    ]);
    setup.publish(&requested(42));

    setup.start();

    setup.calls_left(0);
    let deadline = Instant::now() + Duration::from_secs(60);
    while setup.replies().len() < 2 {
        assert!(Instant::now() < deadline, "{:?}", setup.replies());
        std::thread::sleep(Duration::from_millis(50));
    }
    let (refused, error) = reply(&setup.replies()[0]);
    assert!(
        error && refused.contains("181 words") && refused.contains("180"),
        "{refused}"
    );
    let (stored, error) = reply(&setup.replies()[1]);
    assert!(!error, "{stored}");
    let session = setup.rows("runs")[0][4].clone();
    let replies = setup.mcp(
        &session,
        &[json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "search", "arguments": {"query": "who touches the done gate?"}}})],
    );
    let (found, error) = reply(&replies[0]);
    assert!(!error, "{found}");
    let rows: Vec<&str> = found.lines().skip(1).collect();
    assert_eq!(rows.len(), 1, "{found}");
    assert!(
        rows[0].starts_with("1\t")
            && rows[0].ends_with("Rework the done gate so it ends on a close."),
        "{found}"
    );
}

#[test]
fn a_step_gets_at_most_two_handler_restarts() {
    let mut setup = stalls("handler-restart-cap", WORKFLOW);
    let restart = json!({ "action": "restart", "why": "its input looks wedged" });
    setup.answers(&[restart.clone(), restart.clone(), restart.clone(), restart]);
    setup.publish(&requested(42));

    setup.start();

    setup.within(60, "runs", |rows| rows.len() == 3);
    let deadline = Instant::now() + Duration::from_secs(60);
    while setup.handler_records().len() < 3 {
        assert!(Instant::now() < deadline, "no third handler call");
        std::thread::sleep(Duration::from_millis(100));
    }
    std::thread::sleep(Duration::from_secs(5));
    assert_eq!(setup.rows("runs").len(), 3);
    assert_eq!(
        setup.handler_records()[2]["data"]["text"],
        "its input looks wedged (not applied: the handler already restarted this step twice)"
    );
}
