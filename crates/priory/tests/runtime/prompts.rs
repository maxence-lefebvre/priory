use super::*;

#[test]
fn the_first_prompt_is_the_step_prompt_and_the_task_events_typed_once_and_confirmed() {
    let mut setup = Setup::new("first-prompt");
    let source = labeled(42);
    let mut request = requested(42);
    request.data["source"] = json!(source.id.to_string());
    let mut kept = labeled(42);
    kept.data["label"] = json!("it's \"urgent\"; C-c Enter");
    for message in [&source, &request, &kept] {
        setup.publish(message);
    }

    setup.start();

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    let typed = setup.typed();
    assert_eq!(typed.len(), 2, "{typed:?}");
    let lines: Vec<_> = typed[0].lines().collect();
    assert_eq!(lines.len(), 5, "{lines:?}");
    assert_eq!(lines[0], "Implement the issue.");
    assert_eq!(
        lines[1],
        "End this step by calling the result tool of the priory MCP server with one of these outcomes: failed, passed."
    );
    assert_eq!(lines[2], OUTSIDE);
    assert_eq!(typed[0].matches(OUTSIDE).count(), 1, "{typed:?}");
    assert!(lines[3].starts_with("github.issues.labeled owner/repo#42 {"));
    assert!(lines[3].contains(r#""label":"agent""#));
    assert!(lines[4].contains(r#""label":"it's \"urgent\"; C-c Enter""#));
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(setup.typed().len(), 2, "the silent turn gets one nudge");
    assert!(setup.typed()[1].starts_with("Your last turn ended"));
}

#[test]
fn the_first_prompt_and_the_brief_carry_the_triggers_intent_and_noop_cases() {
    let mut setup = Setup::new("first-prompt-intent");
    fs::write(
        setup.dir.join("factory/triggers/agent-label.toml"),
        format!("{TRIGGER}{INTENT}"),
    )
    .unwrap();
    let source = labeled(42);
    let mut request = requested(42);
    request.data["source"] = json!(source.id.to_string());
    for message in [&source, &request] {
        setup.publish(message);
    }

    setup.start();

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);
    let typed = setup.typed();
    let lines: Vec<_> = typed[0].lines().collect();
    assert!(
        lines[3].starts_with("github.issues.labeled owner/repo#42 {"),
        "{lines:?}"
    );
    assert_eq!(
        lines[4..],
        [
            "The trigger's intent: Fix each labeled bug with a reviewed pull request.",
            "If one of these cases holds, raise no ask and write nothing: end the step with a result that names the case.",
            "- The issue is a question, not a bug."
        ]
    );
    let brief = task_json(&setup, "1")["brief"].clone();
    assert_eq!(
        brief["intent"],
        "Fix each labeled bug with a reviewed pull request."
    );
    assert_eq!(
        brief["noop"],
        json!(["The issue is a question, not a bug."])
    );
}

#[test]
fn the_first_prompt_carries_the_title_text_and_context_a_pre_script_gave() {
    let mut setup = Setup::new("first-prompt-pre");
    let source = labeled(42);
    let mut request = requested(42);
    request.data["source"] = json!(source.id.to_string());
    request.data["title"] = json!("Division by zero in /divide");
    request.data["text"] = json!("Fix the division.");
    request.data["context"] = json!("312 users hit it today.");
    request.data["pre"] = json!({
        "script": "scripts/sentry-pre",
        "changed": ["title", "text", "context"],
        "seconds": 0.1
    });
    for message in [&source, &request] {
        setup.publish(message);
    }

    setup.start();

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);
    let typed = setup.typed();
    let lines: Vec<_> = typed[0].lines().collect();
    assert!(
        lines[3].starts_with("github.issues.labeled owner/repo#42 {"),
        "{lines:?}"
    );
    assert!(
        lines[3].contains(r#""title":"Division by zero in /divide""#),
        "{lines:?}"
    );
    assert!(
        lines[3].contains(r#""text":"Fix the division.""#),
        "{lines:?}"
    );
    assert_eq!(
        lines[4..],
        [
            "Context from the trigger's pre script scripts/sentry-pre:",
            "312 users hit it today."
        ]
    );
}

#[test]
fn a_persons_own_request_reaches_the_first_prompt_without_the_outside_mark() {
    let mut setup = Setup::new("first-prompt-person");
    let source = Message::new(
        "priory.task.requested.cli",
        json!({ "person": "sam", "text": "Fix the typo", "time": "2026-11-17T18:00:00Z" }),
    )
    .subject("cli:docs-1");
    let mut request = requested(42);
    request.data["source"] = json!(source.id.to_string());
    for message in [&source, &request] {
        setup.publish(message);
    }

    setup.start();

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);
    let typed = setup.typed();
    let lines: Vec<_> = typed[0].lines().collect();
    assert_eq!(lines.len(), 3, "{lines:?}");
    assert!(
        lines[2].starts_with("priory.task.requested.cli cli:docs-1 {"),
        "{lines:?}"
    );
}

#[test]
fn an_event_kept_while_the_run_is_running_is_typed_after_the_next_stop() {
    let mut setup = Setup::new("message");
    setup.publish(&requested(42));
    setup.hold("hold-stop");
    setup.start();
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);

    setup.publish(&labeled(42));

    setup.until("outbox", |rows| rows.len() == 2);
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(setup.rows("outbox")[1][3], "queued");
    assert_eq!(setup.typed().len(), 1);
    setup.release("hold-stop");
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    let typed = setup.typed();
    assert!(typed[1].starts_with("Your last turn ended"), "{typed:?}");
    assert!(
        typed[1].contains("\ngithub.issues.labeled owner/repo#42 {"),
        "{typed:?}"
    );
}

#[test]
fn a_compaction_mid_turn_leaves_the_turn_busy_so_no_prompt_is_typed_into_it() {
    let mut setup = Setup::new("compact");
    setup.publish(&requested(42));
    setup.hold("compact");
    setup.hold("hold-stop");
    setup.start();
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);

    setup.publish(&labeled(42));

    setup.until("outbox", |rows| rows.len() == 2);
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(setup.rows("outbox")[1][3], "queued");
    assert_eq!(setup.typed().len(), 1);
}

#[test]
fn a_restarted_daemon_reattaches_to_its_run_and_types_nothing_twice() {
    let mut setup = Setup::new("restart");
    setup.publish(&requested(42));
    setup.start();
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    let runs = setup.rows("runs");

    setup.crash();
    setup.start();
    setup.publish(&labeled(42));

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 3);
    assert_eq!(setup.rows("runs"), runs);
    let typed = setup.typed();
    assert!(typed[1].starts_with("Your last turn ended"), "{typed:?}");
    assert!(
        unmarked(&typed[2]).starts_with("github.issues.labeled"),
        "{typed:?}"
    );
    assert_eq!(
        typed
            .iter()
            .filter(|prompt| prompt.contains("labeled"))
            .count(),
        1
    );
}

#[test]
fn a_signal_the_daemon_dies_holding_is_spooled_for_the_next_daemon() {
    let setup = Setup::new("dying");
    fs::create_dir_all(setup.dir.join("home")).unwrap();
    fs::create_dir_all(setup.socket().parent().unwrap()).unwrap();
    let listener = std::os::unix::net::UnixListener::bind(setup.socket()).unwrap();
    // A daemon killed after it accepted the line closes the connection with no reply.
    let daemon = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut line = String::new();
        std::io::BufRead::read_line(&mut std::io::BufReader::new(&stream), &mut line).unwrap();
    });

    let mut hook = setup
        .command(env!("CARGO_BIN_EXE_priory"))
        .args(["hook", "Stop"])
        .stdin(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    std::io::Write::write_all(&mut hook.stdin.take().unwrap(), br#"{"session_id":"s1"}"#).unwrap();
    assert!(hook.wait().unwrap().success());
    daemon.join().unwrap();

    let spool = fs::read_to_string(setup.dir.join("home/signals.spool")).unwrap_or_default();
    assert_eq!(spool.lines().count(), 1, "{spool:?}");
}

#[test]
fn a_signal_a_stopping_daemon_did_not_apply_is_spooled_for_the_next_daemon() {
    let setup = Setup::new("stop-not-applied");
    fs::create_dir_all(setup.dir.join("home")).unwrap();
    fs::create_dir_all(setup.socket().parent().unwrap()).unwrap();
    let listener = std::os::unix::net::UnixListener::bind(setup.socket()).unwrap();
    let daemon = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut line = String::new();
        std::io::BufRead::read_line(&mut std::io::BufReader::new(&stream), &mut line).unwrap();
        let reply = json!({ "Err": priory_runtime::runtime::NOT_APPLIED });
        std::io::Write::write_all(&mut stream, format!("{reply}\n").as_bytes()).unwrap();
        line
    });

    let mut hook = setup
        .command(env!("CARGO_BIN_EXE_priory"))
        .args(["hook", "Stop"])
        .stdin(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    std::io::Write::write_all(&mut hook.stdin.take().unwrap(), br#"{"session_id":"s1"}"#).unwrap();
    assert!(hook.wait().unwrap().success());
    let sent = daemon.join().unwrap();

    let spool = fs::read_to_string(setup.dir.join("home/signals.spool")).unwrap_or_default();
    assert_eq!(spool, sent);
}

#[test]
fn a_daemon_started_while_a_dead_daemons_lock_lingers_waits_for_it() {
    let mut setup = Setup::new("lingering-lock");
    fs::create_dir_all(setup.dir.join("home")).unwrap();
    let lock = fs::File::create(setup.dir.join("home/daemon.lock")).unwrap();
    lock.lock().unwrap();

    setup.publish(&requested(42));
    setup.start();
    std::thread::sleep(Duration::from_millis(1500));
    drop(lock);

    setup.until("runs", |rows| rows.len() == 1);
}

#[test]
fn a_submitted_prompt_with_text_after_its_pasted_content_tag_is_not_confirmed() {
    let mut setup = Setup::new("trailer");
    fs::write(setup.dir.join("fake/trailer"), " Wait for approval.").unwrap();
    setup.publish(&requested(42));

    setup.start();

    setup.written("fake/typed.log");
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(setup.rows("outbox")[0][3], "attempted");
}

#[test]
fn a_prompt_whose_first_enter_is_lost_is_submitted_by_one_more_enter_and_never_typed_again() {
    let mut setup = Setup::new("enter-lost");
    fs::write(setup.dir.join("fake/drop-enter"), "1").unwrap();
    setup.publish(&requested(42));

    setup.start();

    setup.until("outbox", |rows| {
        rows.first().is_some_and(|row| row[3] == "confirmed")
    });
    assert_eq!(dropped(&setup), 1);
    let typed = setup.typed();
    assert!(typed[0].starts_with("Implement the issue.\n"), "{typed:?}");
    assert_eq!(
        typed
            .iter()
            .filter(|typed| typed.contains("Implement the issue."))
            .count(),
        1,
        "{typed:?}"
    );
}

#[test]
fn a_long_multi_line_prompt_typed_as_the_session_starts_is_submitted() {
    let mut setup = Setup::new("enter-burst");
    setup.hold("burst");
    let text = "Say bonjour to the team and list what changed overnight. ".repeat(80);
    let mut source = labeled(42);
    source.data["body"] = json!(text);
    let mut request = requested(42);
    request.data["source"] = json!(source.id.to_string());
    setup.publish(&source);
    setup.publish(&request);

    setup.start();

    setup.until("outbox", |rows| {
        rows.first().is_some_and(|row| row[3] == "confirmed")
    });
    let typed = setup.typed();
    let lines: Vec<_> = typed[0].lines().collect();
    assert_eq!(lines.len(), 4, "{lines:?}");
    assert_eq!(lines[0], "Implement the issue.");
    assert!(lines[1].starts_with("End this step by calling the result tool"));
    assert!(lines[3].contains(text.trim_end()), "{lines:?}");
}

#[test]
fn a_prompt_still_unconfirmed_after_one_more_enter_is_uncertain_on_the_desk() {
    let mut setup = Setup::new("enter-lost-twice");
    fs::write(setup.dir.join("fake/drop-enter"), "2").unwrap();
    setup.publish(&requested(42));

    setup.start();

    setup.until("outbox", |rows| with(rows, 3, "uncertain") == 1);
    assert_eq!(dropped(&setup), 2);
    assert!(setup.typed().is_empty());
    let items: Vec<_> = desk(&setup, &[])
        .into_iter()
        .map(|row| row[1].clone())
        .collect();
    assert_eq!(items, ["prompt"]);
}

#[test]
fn a_prompt_attempted_before_a_crash_becomes_uncertain_is_not_typed_again_and_its_late_submit_confirms_it()
 {
    let mut setup = Setup::new("uncertain");
    setup.publish(&requested(42));
    setup.hold("hold-submit");
    setup.hold("hold-stop");
    setup.start();
    setup.until("outbox", |rows| with(rows, 3, "attempted") == 1);
    setup.written("fake/pending");

    setup.crash();
    setup.start();

    setup.until("outbox", |rows| with(rows, 3, "uncertain") == 1);
    setup.release("hold-submit");
    setup.until("outbox", |rows| rows[0][3] == "confirmed");
    assert_eq!(setup.typed().len(), 1);
}

#[test]
fn a_prompt_submitted_while_the_daemon_is_down_is_confirmed_when_it_comes_back() {
    let mut setup = Setup::new("uncertain-spooled");
    setup.publish(&requested(42));
    setup.hold("hold-submit");
    setup.hold("hold-stop");
    setup.start();
    setup.until("outbox", |rows| with(rows, 3, "attempted") == 1);
    setup.written("fake/pending");

    setup.crash();
    setup.release("hold-submit");
    setup.written("home/signals.spool");
    setup.start();

    setup.until("outbox", |rows| rows[0][3] == "confirmed");
    assert_eq!(setup.typed().len(), 1);
}

#[test]
fn a_signal_sent_while_the_daemon_is_down_is_applied_when_it_comes_back() {
    let mut setup = Setup::new("spool");
    setup.publish(&requested(42));
    setup.hold("hold-stop");
    setup.start();
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);

    setup.crash();
    setup.release("hold-stop");
    setup.written("home/signals.spool");
    setup.publish(&labeled(42));
    setup.start();

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
}

#[test]
fn a_run_whose_agent_dies_ends_exited_and_its_repair_restarts_the_agent() {
    let mut setup = Setup::new("exited");
    setup.publish(&requested(42));
    setup.start();
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);

    setup.quit("priory-1");

    let runs = setup.until("runs", |rows| rows.len() == 2);
    assert_eq!([&runs[0][7], &runs[1][7]], ["exited", "-"]);
    assert_ne!(runs[0][6], "-");
    setup.until("tasks", |rows| rows[0][4] == "running");
}

#[test]
fn say_types_its_text_into_an_idle_run() {
    let mut setup = Setup::new("say-idle");
    setup.publish(&requested(42));
    setup.start();
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);

    let said = setup.priory(&["say", "1", "Also fix the typo in the README."]);

    assert!(said.status.success(), "{said:?}");
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 3);
    assert_eq!(
        setup.typed()[2],
        "A person says: Also fix the typo in the README.\nEnd this step by calling the result tool of the priory MCP server with one of these outcomes: failed, passed.\n"
    );
}

#[test]
fn a_say_whose_enter_fails_after_tmux_delivered_it_gets_no_second_enter() {
    let mut setup = Setup::new("say-enter-fails");
    setup.bound_commands();
    setup.publish(&requested(42));
    setup.start();
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    setup.hold("input-row");
    setup.hold("tmux-hang-enter");
    // The submit waits, so only the empty input row shows that the failed press took.
    setup.hold("hold-submit");
    let _ = fs::remove_file(setup.dir.join("fake/empty-enter.log"));

    let said = setup.priory(&["say", "1", "Also fix the typo in the README."]);

    assert!(said.status.success(), "{said:?}");
    setup.logged("timed out after");
    // The old retry pressed Enter 300 ms after the failed press.
    std::thread::sleep(Duration::from_secs(2));
    setup.release("hold-submit");
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 3);
    // The agent reads a second Enter, sent before this say, before it reads this say.
    setup.release("input-row");
    let said = setup.priory(&["say", "1", "Then push."]);
    assert!(said.status.success(), "{said:?}");
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 4);
    assert!(setup.typed()[2].starts_with("A person says: Also fix the typo in the README.\n"));
    assert!(
        !setup.dir.join("fake/empty-enter.log").exists(),
        "a second Enter reached the agent's empty input"
    );
}

#[test]
fn a_say_whose_input_row_cannot_be_read_after_a_timed_out_enter_waits_to_read_it_again() {
    let mut setup = Setup::new("say-capture-fails");
    setup.bound_commands();
    setup.publish(&requested(42));
    setup.start();
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    setup.hold("input-row");
    setup.hold("tmux-hang-enter");
    setup.hold("hold-submit");
    let enters = setup.dir.join("fake/enters.log");
    let sent = || {
        fs::read_to_string(&enters)
            .unwrap_or_default()
            .lines()
            .count()
    };
    let before = sent();

    let said = setup.priory(&["say", "1", "Also fix the typo in the README."]);

    assert!(said.status.success(), "{said:?}");
    // A pane tmux cannot read before the paste gets none, so the capture fails once the Enter hangs.
    setup.until("outbox", |_| sent() > before);
    setup.hold("tmux-fail-capture");
    setup.logged("cannot read its input row");
    // The daemon reads the row again every 0.3 s, and logs only the first failure.
    let fails = setup.dir.join("fake/capture-fails.log");
    setup.until("outbox", |_| {
        fs::read_to_string(&fails)
            .unwrap_or_default()
            .lines()
            .count()
            >= 10
    });
    setup.release("tmux-fail-capture");
    let log = fs::read_to_string(setup.dir.join("daemon.log")).unwrap_or_default();
    assert_eq!(log.matches("cannot read its input row").count(), 1, "{log}");
    setup.release("hold-submit");
    let outbox = setup.until("outbox", |rows| {
        rows.iter()
            .any(|row| row[3] == "confirmed" && row[4].starts_with("A person says: Also"))
    });
    let log = fs::read_to_string(setup.dir.join("daemon.log")).unwrap_or_default();
    assert!(
        !log.contains("gets no second Enter") && !log.contains("is uncertain"),
        "an unread row passed for no row: {outbox:?}\n{log}"
    );
}

#[test]
fn a_say_whose_input_row_cannot_be_read_after_a_good_enter_gets_no_second_enter_yet() {
    let mut setup = Setup::new("say-entered-unread");
    setup.publish(&requested(42));
    setup.start();
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    setup.hold("input-row");
    // The submit waits, so the daemon reads the row 5 s after the Enter, to choose a second one.
    setup.hold("hold-submit");
    let enters = setup.dir.join("fake/enters.log");
    let sent = || {
        fs::read_to_string(&enters)
            .unwrap_or_default()
            .lines()
            .count()
    };
    let before = sent();

    let said = setup.priory(&["say", "1", "Also fix the typo in the README."]);

    assert!(said.status.success(), "{said:?}");
    setup.until("outbox", |_| sent() > before);
    setup.hold("tmux-fail-capture");
    setup.logged("cannot read its input row");
    assert_eq!(sent() - before, 1, "an Enter went into a pane nobody read");
    setup.release("tmux-fail-capture");
    setup.release("hold-submit");
    setup.until("outbox", |rows| {
        rows.iter()
            .any(|row| row[3] == "confirmed" && row[4].starts_with("A person says: Also"))
    });
}

#[test]
fn a_say_a_dialog_took_is_typed_again_with_a_note_and_leaves_the_desk() {
    let mut setup = Setup::new("say-dialog");
    setup.publish(&requested(42));
    setup.start();
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    setup.hold("dialog");

    let said = setup.priory(&["say", "1", "Also fix the typo in the README."]);

    assert!(said.status.success(), "{said:?}");
    let outbox = setup.until("outbox", |rows| {
        rows.iter()
            .any(|row| row[3] == "confirmed" && row[4].starts_with("Priory typed the prompt below"))
    });
    let states: Vec<_> = outbox
        .iter()
        .filter(|row| row[4].contains("README"))
        .map(|row| row[3].as_str())
        .collect();
    assert_eq!(states, ["uncertain", "confirmed"], "{outbox:?}");
    let typed: Vec<_> = setup
        .typed()
        .into_iter()
        .filter(|typed| typed.contains("README"))
        .collect();
    assert_eq!(typed.len(), 1, "{typed:?}");
    assert!(
        typed[0].contains("\n\nA person says: Also fix the typo in the README."),
        "{typed:?}"
    );
    let items: Vec<_> = desk(&setup, &[])
        .into_iter()
        .map(|row| row[1].clone())
        .collect();
    assert!(!items.contains(&"prompt".to_owned()), "{items:?}");
}

#[test]
fn a_say_into_an_irreversible_step_a_dialog_took_gets_no_copy_and_stays_on_the_desk() {
    let workflow = WORKFLOW.replace(
        "effect = \"reversible\"",
        "effect = \"irreversible\"\nautonomous = \"it only files issues\"",
    );
    let mut setup = Setup::with_workflow("say-dialog-irreversible", &workflow);
    setup.publish(&requested(42));
    setup.start();
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    setup.hold("dialog");

    let said = setup.priory(&["say", "1", "Also fix the typo in the README."]);

    assert!(said.status.success(), "{said:?}");
    setup.until("outbox", |rows| with(rows, 3, "uncertain") == 1);
    std::thread::sleep(Duration::from_secs(2));
    let outbox = setup.rows("outbox");
    assert!(
        !outbox
            .iter()
            .any(|row| row[4].starts_with("Priory typed the prompt below")),
        "{outbox:?}"
    );
    let items: Vec<_> = desk(&setup, &[])
        .into_iter()
        .map(|row| row[1].clone())
        .collect();
    assert!(items.contains(&"prompt".to_owned()), "{items:?}");
}

/// A run whose pane shows Claude Code 2.1.357's LSP plugin offer after its second turn, which
/// takes every key, and a say for it.
fn say_into_a_dialog(name: &str) -> Setup {
    let mut setup = Setup::new(name);
    fs::write(
        setup.dir.join("fake/panel-2"),
        "\u{2500}\u{2500}\u{2500}\u{2500}\nInstall this LSP plugin?\n\u{276f} 1. Not now\n  2. Install\nenter to confirm \u{b7} esc to cancel\n",
    )
    .unwrap();
    setup.publish(&requested(42));
    setup.start();
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    std::thread::sleep(Duration::from_secs(2));
    let said = setup.priory(&["say", "1", "Also fix the typo in the README."]);
    assert!(said.status.success(), "{said:?}");
    setup
}

/// Waits until the desk lists the say as a prompt held back with `why`.
fn held_back_on_the_desk(setup: &Setup, why: &str) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !desk(setup, &[]).iter().any(|row| {
        row[1] == "prompt"
            && row
                .iter()
                .any(|cell| cell.contains(why) && cell.contains("README"))
    }) {
        assert!(
            Instant::now() < deadline,
            "the desk never named the wait: {:?}",
            desk(setup, &[])
        );
        std::thread::sleep(Duration::from_millis(500));
    }
}

#[test]
fn a_say_waits_while_a_dialog_shows_and_the_desk_names_the_wait() {
    let setup = say_into_a_dialog("say-dialog-wait");

    held_back_on_the_desk(
        &setup,
        "a dialog on the agent's pane holds this prompt back: Install this LSP plugin?",
    );

    let desk = setup.priory(&["desk", "--json"]);
    let desk: serde_json::Value = serde_json::from_slice(&desk.stdout).unwrap();
    let prompt = desk["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["kind"] == "prompt");
    assert_eq!(
        prompt.unwrap()["turn"]["why"],
        "task github:owner/repo#42: a dialog asks: Install this LSP plugin?",
        "the push's title names the task and the dialog's question"
    );
    let outbox = setup.rows("outbox");
    let say = outbox.iter().find(|row| row[4].contains("README")).unwrap();
    assert_eq!(say[3], "queued", "{outbox:?}");
}

#[test]
fn a_say_is_not_typed_into_a_dialog_while_tmux_cannot_read_its_pane() {
    let setup = say_into_a_dialog("say-dialog-unread");
    let enters = || {
        fs::read_to_string(setup.dir.join("fake/enters.log"))
            .unwrap_or_default()
            .lines()
            .count()
    };
    let before = enters();
    setup.logged("its pane shows a dialog");

    setup.hold("tmux-fail-capture");
    setup.logged("tmux cannot read its pane");
    held_back_on_the_desk(&setup, "tmux cannot read the agent's pane");
    setup.release("tmux-fail-capture");
    std::thread::sleep(Duration::from_secs(2));

    assert_eq!(enters(), before, "an Enter went into the dialog");
    let outbox = setup.rows("outbox");
    let say = outbox.iter().find(|row| row[4].contains("README")).unwrap();
    assert_eq!(say[3], "queued", "{outbox:?}");
}

/// Says `text` to an idle run whose agent, as the say is pasted, starts a turn of its own for a
/// finished background task, one that outlasts the daemon's second Enter.
fn say_into_a_turn_of_its_own(name: &str, text: &str) -> Setup {
    let mut setup = Setup::new(name);
    setup.publish(&requested(42));
    setup.start();
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    fs::write(setup.dir.join("fake/self-turn"), "6").unwrap();

    let said = setup.priory(&["say", "1", text]);

    assert!(said.status.success(), "{said:?}");
    setup
}

fn says(setup: &Setup) -> Vec<String> {
    setup
        .typed()
        .into_iter()
        .filter(|typed| typed.starts_with("A person says:"))
        .collect()
}

#[test]
fn a_multi_line_say_pasted_as_the_agent_starts_a_turn_of_its_own_is_submitted_once() {
    let setup = say_into_a_turn_of_its_own(
        "say-own-turn",
        "Rebase on main.\nRun the tests.\nPush the branch.",
    );

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 3);
    assert_eq!(
        says(&setup),
        [
            "A person says: Rebase on main.\nRun the tests.\nPush the branch.\nEnd this step by calling the result tool of the priory MCP server with one of these outcomes: failed, passed.\n"
        ]
    );
}

#[test]
fn a_one_line_say_pasted_as_the_agent_starts_a_turn_of_its_own_is_submitted_once() {
    let setup = say_into_a_turn_of_its_own("say-own-turn-line", "Rebase on main.");

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 3);
    assert_eq!(says(&setup).len(), 1, "{:?}", setup.typed());
}

#[test]
fn a_say_the_agent_never_takes_after_a_turn_of_its_own_is_uncertain_on_the_desk() {
    let setup = say_into_a_turn_of_its_own("say-own-turn-lost", "Rebase on main.\nPush.");
    fs::write(setup.dir.join("fake/drop-enter"), "1").unwrap();

    let outbox = setup.until("outbox", |rows| with(rows, 3, "uncertain") == 1);
    assert!(says(&setup).is_empty(), "{:?}", setup.typed());
    let uncertain: Vec<_> = outbox.iter().filter(|row| row[3] == "uncertain").collect();
    assert!(uncertain[0][4].starts_with("A person says: Rebase on main."));
    let items: Vec<_> = desk(&setup, &[])
        .into_iter()
        .map(|row| row[1].clone())
        .collect();
    assert_eq!(items, ["prompt"]);
}

#[test]
fn a_say_whose_run_ends_before_its_enter_takes_is_uncertain() {
    let setup = say_into_a_turn_of_its_own("say-run-ends", "Rebase on main.\nPush.");
    setup.until("outbox", |rows| with(rows, 3, "attempted") == 1);
    // The fake removes the file as its own turn starts.
    let own_turn = setup.dir.join("fake/self-turn");
    setup.until("outbox", |_| !own_turn.exists());

    setup.quit("priory-1");

    let outbox = setup.until("outbox", |rows| {
        rows.iter()
            .any(|row| row[3] == "uncertain" && row[4].starts_with("A person says:"))
    });
    // The repaired run 2 may already be typing its own prompts.
    let ended: Vec<_> = outbox.iter().filter(|row| row[2] == "1").cloned().collect();
    assert_eq!(with(&ended, 3, "attempted"), 0, "{outbox:?}");
}

#[test]
fn say_before_the_stop_of_a_turn_that_asked_is_typed_into_the_same_run() {
    let mut setup = Setup::with_workflow("say-before-stop", STEPS);
    setup.hold("hold-stop");
    setup.calls(&[ask()]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("asks", |rows| rows.len() == 1);

    let said = setup.priory(&["say", "1", "Pick sqlite and go on."]);

    assert!(said.status.success(), "{said:?}");
    setup.release("hold-stop");
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    assert!(
        setup.typed()[1].starts_with("A person says: Pick sqlite and go on.\n"),
        "{:?}",
        setup.typed()
    );
    assert_eq!(setup.rows("runs").len(), 1);
}

#[test]
fn say_to_a_ready_task_no_run_took_yet_comes_before_its_step_prompt() {
    let workflow = STEPS
        .replace("start = \"plan\"", "start = \"approve\"")
        .replace("approved = \"implement\"", "approved = \"plan\"");
    let mut setup = Setup::with_workflow("say-ready", &workflow);
    setup.publish(&requested(42));
    setup.memory(0);
    setup.start();
    setup.until("asks", |rows| rows.len() == 1);
    assert!(
        setup
            .priory(&["answer", "1", "approved", "--revision", "1"])
            .status
            .success()
    );
    setup.until("tasks", |rows| rows[0][4] == "ready");

    let said = setup.priory(&["say", "1", "Keep it small."]);

    assert!(said.status.success(), "{said:?}");
    setup.memory(60);
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);
    let typed = setup.typed();
    assert!(
        typed[0].starts_with("A person says: Keep it small.\n"),
        "{typed:?}"
    );
    assert!(typed[0].contains("\nPlan the change.\n"), "{typed:?}");
}

#[test]
fn say_wakes_an_asleep_task_with_its_text_in_its_session() {
    let mut setup = Setup::with_workflow("say-asleep", STEPS);
    setup.calls(&[ask()]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "asleep")
    });
    let session = setup.rows("runs")[0][4].clone();

    let said = setup.priory(&["say", "1", "Pick sqlite and go on."]);

    assert!(said.status.success(), "{said:?}");
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    assert_eq!(
        setup.typed()[1],
        "A person says: Pick sqlite and go on.\nEnd this step by calling the result tool of the priory MCP server with one of these outcomes: hopeless, ready, unsure.\n"
    );
    assert_eq!(setup.rows("runs")[1][4], session);
}

#[test]
fn pause_holds_queued_tasks_while_an_answer_still_wakes_its_task() {
    let mut setup = Setup::with_workflow("pause", STEPS);
    setup.calls(&[ask()]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "asleep")
    });

    let paused = setup.priory(&["pause", "draining for the switch"]);

    assert!(paused.status.success(), "{paused:?}");
    let banner = setup.banner().unwrap();
    assert!(banner.starts_with("paused since "), "{banner}");
    assert!(banner.ends_with(": draining for the switch"), "{banner}");
    setup.publish(&requested(43));
    setup.until("tasks", |rows| {
        rows.get(1)
            .is_some_and(|row| row[7] == "waits: priory is paused: draining for the switch")
    });
    assert!(
        setup
            .priory(&["answer", "1", "sqlite", "--revision", "1"])
            .status
            .success()
    );
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    std::thread::sleep(Duration::from_millis(1500));
    let tasks = setup.rows("tasks");
    assert_eq!([&tasks[1][4], &tasks[1][3]], ["queued", "plan"]);
    assert_eq!(setup.rows("runs").len(), 2, "only task 1 ran again");
}

#[test]
fn a_pause_survives_a_daemon_restart_and_unpause_admits_again() {
    let mut setup = Setup::new("unpause");
    assert!(setup.priory(&["pause"]).status.success());
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first()
            .is_some_and(|row| row[7] == "waits: priory is paused")
    });
    setup.crash();
    setup.start();
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(setup.rows("tasks")[0][4], "queued");
    assert!(setup.banner().unwrap().starts_with("paused since "));

    let unpaused = setup.priory(&["unpause"]);

    assert!(unpaused.status.success(), "{unpaused:?}");
    setup.until("runs", |rows| rows.len() == 1);
    assert_eq!(setup.banner(), None);
}

#[test]
fn say_to_a_done_task_is_refused() {
    let mut setup = Setup::new("say-done");
    setup.calls(&[result("passed")]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "done")
    });

    let said = setup.priory(&["say", "1", "One more thing."]);

    assert!(!said.status.success());
    assert_eq!(
        String::from_utf8_lossy(&said.stderr),
        "priory say: task 1 is done and owns no pull request\n"
    );
}

#[test]
fn a_silent_turn_gets_one_nudge_and_a_second_silent_turn_gets_none() {
    let mut setup = Setup::new("nudge-once");
    setup.publish(&requested(42));
    setup.start();
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);

    std::thread::sleep(Duration::from_millis(2500));

    assert_eq!(setup.typed()[1], NUDGE);
    assert_eq!(setup.rows("outbox").len(), 2);
    assert_eq!(setup.typed().len(), 2);
    assert_eq!(setup.rows("tasks")[0][4], "running");
}

#[test]
fn a_turn_that_called_wait_gets_no_nudge() {
    let setup = asleep_on("nudge-wait", on_pull_7("checks"));

    std::thread::sleep(Duration::from_millis(1500));

    assert_eq!(setup.rows("outbox").len(), 1);
    assert_eq!(setup.typed().len(), 1);
}

#[test]
fn a_turn_a_person_typed_into_the_pane_gets_no_nudge() {
    let mut setup = Setup::new("nudge-person");
    setup.publish(&requested(42));
    setup.start();
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    std::thread::sleep(Duration::from_millis(1000));

    assert!(
        setup
            .tmux(&["set-buffer", "hello from a person"])
            .status
            .success()
    );
    assert!(
        setup
            .tmux(&["paste-buffer", "-p", "-t", "priory-1"])
            .status
            .success()
    );
    assert!(
        setup
            .tmux(&["send-keys", "-t", "priory-1", "Enter"])
            .status
            .success()
    );
    let deadline = Instant::now() + Duration::from_secs(60);
    while setup.typed().len() < 3 {
        assert!(
            Instant::now() < deadline,
            "the person's prompt never arrived"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    std::thread::sleep(Duration::from_millis(2500));

    assert_eq!(setup.typed().len(), 3, "{:?}", setup.typed());
    assert_eq!(setup.rows("outbox").len(), 2);
}

/// The errors starter's prompts call their factory script this way. The agent runs in the task's
/// worktree, where a bare `bin/filed` does not exist.
const FILED: &str = "\"$PRIORY_FACTORY/bin/filed\"";

#[test]
fn a_model_steps_agent_runs_a_factory_script_the_way_the_errors_starter_calls_it() {
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/errors");
    for file in ["workflows/triage-errors.toml", "agents/triager/agent.md"] {
        let text = fs::read_to_string(examples.join(file)).unwrap();
        let calls = text.matches("bin/filed").count();
        let escaped = FILED.replace('"', "\\\"");
        let ours = text.matches(FILED).count() + text.matches(escaped.as_str()).count();
        assert!(
            calls > 0 && calls == ours,
            "{file} calls bin/filed another way"
        );
    }
    let mut setup = Setup::new("factory-script");
    let bin = setup.dir.join("factory/bin");
    fs::create_dir_all(&bin).unwrap();
    fs::write(
        bin.join("filed"),
        "#!/bin/sh\necho \"ENG-7 Canceled for $1\"\n",
    )
    .unwrap();
    fs::set_permissions(bin.join("filed"), fs::Permissions::from_mode(0o755)).unwrap();
    fs::write(
        setup.dir.join("fake/probe"),
        format!("[ -e bin/filed ] || echo 'no bin/filed here'\n{FILED} ERR-1\n"),
    )
    .unwrap();
    setup.publish(&requested(42));

    setup.start();

    setup.written("fake/probe.log");
    let deadline = Instant::now() + Duration::from_secs(60);
    let mut log = String::new();
    while !log.ends_with("ERR-1\n") && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
        log = fs::read_to_string(setup.dir.join("fake/probe.log")).unwrap();
    }
    assert_eq!(log, "no bin/filed here\nENG-7 Canceled for ERR-1\n");
}
