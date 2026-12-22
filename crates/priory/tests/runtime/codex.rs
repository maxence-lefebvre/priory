use super::*;

#[test]
fn a_codex_agent_runs_codex_with_priorys_hooks_mcp_server_and_a_sandbox_that_asks() {
    let mut setup = Setup::new("codex-start");
    fs::write(setup.dir.join("factory/agents/implementer/agent.md"), CODEX).unwrap();
    setup.publish(&requested(42));

    setup.start();

    // A nudge may follow the silent first turn before the poll sees it alone.
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);
    let args = codex_args(&setup);
    assert_ne!(args.first().map(String::as_str), Some("resume"), "{args:?}");
    assert!(
        !args.iter().any(|arg| arg.contains("bypass")),
        "Priory never skips Codex's hook trust: {args:?}"
    );
    let config = codex_config(&setup);
    let exe = Path::new(env!("CARGO_BIN_EXE_priory"));
    assert_eq!(
        config["mcp_servers"]["priory"],
        json!({
            "command": exe,
            "args": ["mcp", "--session", tmux_tag(&setup)],
            "env": {
                "PRIORY_HOME": setup.dir.join("home"),
                "PRIORY_DB": setup.dir.join("priory.db"),
                "XDG_RUNTIME_DIR": setup.tmux.path(),
            },
            "default_tools_approval_mode": "approve",
        })
    );
    for (key, value) in [
        ("model", "gpt-6-astra"),
        ("model_reasoning_effort", "low"),
        ("developer_instructions", "You review one change."),
        ("sandbox_mode", "read-only"),
        ("approval_policy", "on-request"),
        ("approvals_reviewer", "user"),
    ] {
        assert_eq!(config[key], value, "{key} in {config}");
    }
    for event in [
        "SessionStart",
        "UserPromptSubmit",
        "Stop",
        "PermissionRequest",
        "PreToolUse",
    ] {
        assert!(config["hooks"][event].is_array(), "{event} in {config}");
    }
    let hooks = config["hooks"].to_string();
    assert!(
        !hooks.contains(&tmux_tag(&setup)),
        "a person trusts the hooks once, so no run's session is in them: {hooks}"
    );
    assert_eq!(setup.rows("tasks")[0][4], "running");
}

#[test]
fn a_codex_run_starts_on_its_own_with_the_steps_prompt_as_its_last_argument() {
    // Longer than the 16 KiB tmux takes in one command.
    let long = "context ".repeat(2500);
    let workflow = WORKFLOW.replace(
        "prompt = \"Implement the issue.\"",
        &format!("prompt = '''\n- Read \"the issue\" and Sam's notes.\n  Then implement it; $HOME stays literal.\n{long}\n'''"),
    );
    let mut setup = Setup::with_workflow("codex-prompt", &workflow);
    fs::write(setup.dir.join("factory/agents/implementer/agent.md"), CODEX).unwrap();
    setup.publish(&requested(42));

    setup.start();

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);
    let prompt = format!(
        "- Read \"the issue\" and Sam's notes.\n  Then implement it; $HOME stays literal.\n{long}\n\nEnd this step by calling the result tool of the priory MCP server with one of these outcomes: failed, passed."
    );
    let args = codex_args(&setup);
    assert!(args.contains(&"--no-daemon".to_owned()), "{args:?}");
    assert_eq!(
        fs::read_to_string(setup.dir.join("fake/codex-prompt")).unwrap(),
        prompt
    );
    assert_eq!(setup.typed()[0], format!("{prompt}\n"));
}

#[test]
fn a_run_with_no_session_start_hides_a_secret_that_wraps_across_its_panes_rows() {
    let mut setup = Setup::new("untrusted-wrapped");
    setup.publish(&requested(42));
    let secret = "wrapped-webhook-value-0123456789abcdef";
    // 181 columns before it, so the 200-column pane breaks the secret over two rows.
    fs::write(
        setup.dir.join("fake/silent"),
        format!("{} {secret} end\n  Trust this folder?\n", "a".repeat(180)),
    )
    .unwrap();
    setup.start_with(
        Path::new(env!("CARGO_BIN_EXE_priory")),
        &[("PRIORY_GITHUB_WEBHOOK_SECRET", secret)],
    );
    setup.until("runs", |rows| rows.len() == 1);

    let tasks = setup.within(75, "tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "blocked")
    });

    let reason = &tasks[0][7];
    assert!(
        reason.ends_with("[redacted] end | Trust this folder?"),
        "{reason}"
    );
    let log = fs::read_to_string(setup.dir.join("daemon.log")).unwrap();
    for part in ["wrapped-webhook", "0123456789abcdef", "value-01"] {
        assert!(!reason.contains(part), "the reason shows {part}: {reason}");
        assert!(!log.contains(part), "the log shows {part}: {log}");
    }
}

#[test]
fn a_codex_run_with_no_session_start_names_the_codex_command_whose_hooks_to_trust() {
    let mut setup = Setup::new("codex-untrusted");
    fs::write(setup.dir.join("factory/agents/implementer/agent.md"), CODEX).unwrap();
    setup.publish(&requested(42));
    fs::write(
        setup.dir.join("fake/silent"),
        "  token ghp_abcdefghijklmnopqrstuvwxyz0123 refused\n  Hooks need review\n\n  3 hooks are new or changed\n  › 1. Review hooks\n",
    )
    .unwrap();
    setup.start();
    setup.until("runs", |rows| rows.len() == 1);

    let tasks = setup.within(75, "tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "blocked")
    });

    let clone = setup.dir.join("home/repos/owner/repo");
    let reason = &tasks[0][7];
    let prefix = format!(
        "codex showed no SessionStart within 60s; trust the clone and Priory's hooks once: cd {} && codex -c ",
        clone.display()
    );
    assert!(reason.starts_with(&prefix), "{reason}");
    assert!(
        reason.ends_with(
            ", accept the folder, type /hooks and trust Priory's hooks, then exit. Resume the task to try again. Its pane ended with: token [redacted] refused | Hooks need review | 3 hooks are new or changed | › 1. Review hooks"
        ),
        "{reason}"
    );
    let log = fs::read_to_string(setup.dir.join("daemon.log")).unwrap();
    assert!(log.contains("  3 hooks are new or changed\n"), "{log}");
    assert!(
        !log.contains("ghp_abcdefghij"),
        "the log shows no secret: {log}"
    );
    let outbox = setup.rows("outbox");
    assert_eq!(
        [outbox.len(), with(&outbox, 3, "queued")],
        [1, 1],
        "the next run gets the prompt this one never saw: {outbox:?}"
    );
    for event in [
        "SessionStart",
        "UserPromptSubmit",
        "Stop",
        "PreToolUse",
        "PermissionRequest",
    ] {
        assert!(
            reason.contains(&format!(" -c 'hooks.{event}=")),
            "{event} in {reason}"
        );
    }
}

#[test]
fn a_codex_run_names_priory_by_the_path_it_was_invoked_by_so_an_upgrade_keeps_hook_trust() {
    let mut setup = Setup::new("codex-stable-exe");
    fs::write(setup.dir.join("factory/agents/implementer/agent.md"), CODEX).unwrap();
    let profile = setup.dir.join("profile/bin/priory");
    fs::create_dir_all(profile.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_priory"), &profile).unwrap();
    setup.publish(&requested(42));

    setup.start_as(&profile);

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);
    let config = codex_config(&setup);
    let hook = &config["hooks"]["SessionStart"][0]["hooks"][0]["command"];
    assert_eq!(
        hook.as_str().unwrap(),
        format!("'{}' hook SessionStart", profile.display())
    );
    assert_eq!(config["mcp_servers"]["priory"]["command"], json!(profile));
}

/// The `@priory` tag of task 1's pane: the id Priory gave its run, which its tools carry too.
fn tmux_tag(setup: &Setup) -> String {
    let out = setup.tmux(&["list-panes", "-s", "-t", "=priory-1:", "-F", "#{@priory}"]);
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

#[test]
fn a_codex_run_stores_the_thread_codex_chose_and_an_answer_resumes_it() {
    let mut setup = Setup::with_workflow("codex-resume", STEPS);
    fs::write(setup.dir.join("factory/agents/implementer/agent.md"), CODEX).unwrap();
    setup.calls(&[ask()]);
    setup.publish(&requested(42));
    setup.start();
    let runs = setup.until("runs", |rows| {
        rows.first().is_some_and(|row| row[7] == "asleep")
    });
    let thread = fs::read_to_string(setup.dir.join("fake/thread")).unwrap();
    assert_eq!(
        runs[0][4], thread,
        "priory runs shows the thread Codex chose"
    );
    setup.gone("priory-1");

    let answered = setup.priory(&["answer", "1", "sqlite", "--revision", "1"]);

    assert!(answered.status.success(), "{answered:?}");
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    let args = codex_args(&setup);
    assert_eq!(args[..2], ["resume", thread.as_str()], "{args:?}");
    assert!(args.contains(&"--no-daemon".to_owned()), "{args:?}");
    assert!(
        fs::read_to_string(setup.dir.join("fake/codex-prompt"))
            .unwrap()
            .starts_with("Answer to ask 1 (revision 1): sqlite\n")
    );
    let runs = setup.rows("runs");
    assert_eq!([&runs[1][2], &runs[1][4]], ["plan", &thread]);
    assert!(
        setup.typed()[1].starts_with("Answer to ask 1 (revision 1): sqlite\n"),
        "{:?}",
        setup.typed()
    );
}

#[test]
fn a_codex_run_carried_into_the_next_step_keeps_its_thread() {
    let mut setup = Setup::with_workflow("codex-carry", STEPS);
    fs::write(setup.dir.join("factory/agents/implementer/agent.md"), CODEX).unwrap();
    setup.calls(&[result("ready")]);
    setup.publish(&requested(42));

    setup.start();

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    let thread = fs::read_to_string(setup.dir.join("fake/thread")).unwrap();
    let runs = setup.rows("runs");
    assert_eq!([&runs[0][2], &runs[0][4]], ["plan", &thread]);
    assert_eq!([&runs[1][2], &runs[1][4]], ["implement", &thread]);
}

#[test]
fn a_workflow_with_a_claude_step_then_a_codex_step_runs_to_done() {
    let mut setup = Setup::with_workflow("mixed", TWO_AGENTS);
    fs::write(setup.dir.join("factory/agents/reviewer/agent.md"), CODEX).unwrap();
    setup.calls(&[result("passed"), result("approved")]);
    setup.publish(&requested(42));

    setup.start();

    let tasks = setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "done")
    });
    assert_eq!(tasks[0][3], "review");
    let runs = setup.rows("runs");
    assert_eq!(runs.len(), 2, "{runs:?}");
    assert_eq!([&runs[0][2], &runs[0][7]], ["implement", "moved"]);
    assert_eq!([&runs[1][2], &runs[1][7]], ["review", "done"]);
    let thread = fs::read_to_string(setup.dir.join("fake/thread")).unwrap();
    assert_eq!(runs[1][4], thread);
    assert_ne!(runs[0][4], thread);
    assert_eq!(
        codex_config(&setup)["developer_instructions"],
        "You review one change."
    );
    let typed = setup.typed();
    assert_eq!(
        typed[1],
        format!("{}\n", prompted("Review the change.", "approved, changes"))
    );
    let replies = setup.replies();
    assert!(replies.iter().all(|r| !reply(r).1), "{replies:?}");
}

/// A Codex run whose tmux commands time out after 5 seconds.
fn codex_bound(name: &str) -> Setup {
    let setup = Setup::new(name);
    fs::write(setup.dir.join("factory/agents/implementer/agent.md"), CODEX).unwrap();
    setup.bound_commands();
    setup
}

#[test]
fn a_codex_say_whose_enter_times_out_after_tmux_delivered_it_gets_no_second_enter() {
    let mut setup = codex_bound("codex-enter-hangs");
    setup.publish(&requested(42));
    setup.start();
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    setup.hold("tmux-hang-enter");
    // The submit waits, so nothing on Codex's pane shows whether the timed-out press took.
    setup.hold("hold-submit");
    let _ = fs::remove_file(setup.dir.join("fake/empty-enter.log"));

    let said = setup.priory(&["say", "1", "Also fix the typo in the README."]);

    assert!(said.status.success(), "{said:?}");
    setup.logged("gets no second Enter");
    setup.release("hold-submit");
    // The agent reads a second Enter, sent before the nudge that follows the say's turn, before it
    // reads that nudge. A second say would come as news during that turn and never be typed.
    let outbox = setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 4);
    assert!(
        !setup.dir.join("fake/empty-enter.log").exists(),
        "a second Enter reached the agent's empty input: {outbox:?}"
    );
}

#[test]
fn a_codex_say_whose_second_enter_is_refused_gets_no_third_enter() {
    let mut setup = Setup::new("codex-again-refused");
    fs::write(setup.dir.join("factory/agents/implementer/agent.md"), CODEX).unwrap();
    setup.publish(&requested(42));
    setup.start();
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    // The submit waits, so the first Enter brings none, and the second Enter goes after 5 s.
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
    setup.hold("tmux-fail-enter");
    setup.logged("tmux: refused");
    let outbox = setup.until("outbox", |rows| {
        rows.iter()
            .any(|row| row[3] == "uncertain" && row[4].starts_with("A person says: Also"))
    });
    assert_eq!(sent() - before, 2, "{outbox:?}");
}

#[test]
fn a_codex_compact_whose_enter_times_out_is_uncertain_until_its_post_compact_confirms_it() {
    let mut setup = codex_bound("codex-compact-hangs");
    setup.calls(&[compact("the failing test")]);
    setup.hold("hold-call");
    setup.publish(&requested(42));
    setup.start();
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);
    setup.hold("tmux-hang-enter");
    setup.hold("hold-submit");

    setup.release("hold-call");

    setup.until("outbox", |rows| {
        rows.iter()
            .any(|row| row[3] == "uncertain" && row[4].starts_with("/compact"))
    });
    setup.release("hold-submit");
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 3);
    let typed = setup.typed();
    assert_eq!(typed[1], "/compact\n", "{typed:?}");
    assert!(
        typed[2].starts_with("Priory compacted this conversation"),
        "{typed:?}"
    );
}
