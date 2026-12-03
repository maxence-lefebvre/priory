use super::*;

#[test]
fn answering_a_command_asks_running_option_with_run_runs_its_argv_once_and_wakes_the_task_with_its_exit_and_output()
 {
    let setup = asleep_on_a_command_ask("command-runs", go_in_ops());
    let ops = setup.dir.join("factory/ops");

    let answered = setup.priory(&["answer", "--run", "1", "deploy", "--revision", "1"]);

    assert!(answered.status.success(), "{answered:?}");
    assert_eq!(
        String::from_utf8_lossy(&answered.stdout),
        format!(
            "ask 1 answered: running [\"./go\",\"two words\",\"$HOME\"] in {}\n",
            ops.display()
        )
    );
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    assert_eq!(
        setup.typed()[1],
        format!(
            "Ask 1 was answered \"deploy\" at revision 1, which ran [\"./go\",\"two words\",\"$HOME\"] in {}: exit 3.\nstdout:\ndeployed\nstderr:\nwarned\nEnd this step by calling the result tool of the priory MCP server with one of these outcomes: hopeless, ready, unsure.\n",
            ops.display()
        )
    );
    assert_eq!(
        fs::read_to_string(ops.join("runs.log")).unwrap(),
        format!("{}|two words|$HOME|\n", ops.display())
    );
}

#[test]
fn a_second_answer_or_a_daemon_restart_never_runs_an_answers_command_again() {
    let mut setup = asleep_on_a_command_ask("command-once", go_in_ops());
    let runs = setup.dir.join("factory/ops/runs.log");
    setup.priory(&["answer", "--run", "1", "deploy", "--revision", "1"]);
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);

    let again = setup.priory(&["answer", "--run", "1", "deploy", "--revision", "1"]);
    setup.crash();
    setup.start();
    // The restarted daemon replies only once it passed its start, where it reaps old commands.
    let after = once_listening(
        &setup,
        &["answer", "--run", "1", "deploy", "--revision", "1"],
    );

    assert!(!again.status.success(), "{again:?}");
    assert!(!after.status.success(), "{after:?}");
    assert_eq!(
        String::from_utf8_lossy(&after.stderr),
        "priory answer: ask 1 is already answered: deploy\n"
    );
    assert_eq!(fs::read_to_string(runs).unwrap().lines().count(), 1);
    let actions = setup.rows("actions");
    assert_eq!(actions.len(), 1);
    assert_eq!(actions[0][3..5], ["answer", "failed"]);
}

#[test]
fn a_daemon_killed_while_an_answers_command_runs_leaves_it_uncertain_wakes_the_task_and_shows_it_on_the_desk()
 {
    let command =
        json!({ "argv": ["sh", "-c", "echo $$ > pid; echo started; sleep 60"], "target": "ops" });
    let mut setup = asleep_on_a_command_ask("command-uncertain", command);
    let ops = setup.dir.join("factory/ops");
    setup.priory(&["answer", "--run", "1", "deploy", "--revision", "1"]);
    setup.written("factory/ops/pid");
    let pid = fs::read_to_string(ops.join("pid")).unwrap();

    setup.crash();
    setup.start();

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    assert_eq!(
        setup.typed()[1],
        format!(
            "Ask 1 was answered \"deploy\" at revision 1, which ran [\"sh\",\"-c\",\"echo $$ > pid; echo started; sleep 60\"] in {}, and Priory stopped while it ran, so whether it finished is uncertain. Check the target before you act on it.\nstdout:\nstarted\nstderr:\n\nEnd this step by calling the result tool of the priory MCP server with one of these outcomes: hopeless, ready, unsure.\n",
            ops.display()
        )
    );
    assert!(!alive(pid.trim()), "the interrupted command still runs");
    assert_eq!(setup.rows("actions")[0][3..5], ["answer", "uncertain"]);
    let desk = desk(&setup, &[]);
    let item = desk.iter().find(|item| item[1] == "command").unwrap();
    assert_eq!(
        item[5],
        format!(
            "Priory stopped while answer \"deploy\" to ask 1 ran [\"sh\",\"-c\",\"echo $$ > pid; echo started; sleep 60\"] in {}: check the target",
            ops.display()
        )
    );
}

/// A runbook: a check, then a step whose `run` answer runs `argv` in the `ops` target.
fn runbook(argv: &str) -> String {
    format!(
        r#"
start = "check"

[[steps]]
id = "check"
decides = "human"
effect = "none"
options = ["ok", "abort"]
next = {{ ok = "test", abort = "stop" }}

[[steps]]
id = "test"
decides = "human"
effect = "reversible"
options = ["run", "skip"]
command = {{ argv = {argv}, target = "ops", runs = ["run"] }}
next = {{ run = "done", skip = "done" }}
"#
    )
}

/// A runbook task asleep at its first step, with no agent ever started.
fn on_a_runbook(name: &str, argv: &str) -> Setup {
    let mut setup = Setup::with_workflow(name, &runbook(argv));
    fs::write(
        setup.dir.join("factory/factory.toml"),
        "name = \"demo\"\n\n[asks.targets]\nops = \"ops\"\n",
    )
    .unwrap();
    fs::create_dir_all(setup.dir.join("factory/ops")).unwrap();
    setup.publish(&requested(42));
    setup.start();
    setup.until("asks", |rows| rows.len() == 1);
    setup
}

#[test]
fn a_runbook_of_human_steps_advances_on_answers_and_runs_its_step_command_once_on_the_run_option() {
    let setup = on_a_runbook("runbook", r#"["sh", "-c", "echo ran >> runs.log"]"#);
    let ops = setup.dir.join("factory/ops");

    let checked = setup.priory(&["answer", "1", "ok", "--revision", "1"]);
    let asks = setup.until("asks", |rows| rows.first().is_some_and(|row| row[0] == "2"));
    let desk: serde_json::Value =
        serde_json::from_slice(&setup.priory(&["desk", "--json"]).stdout).unwrap();
    let without = setup.priory(&["answer", "2", "run", "--revision", "1"]);
    let ran = setup.priory(&["answer", "--run", "2", "run", "--revision", "1"]);
    let tasks = setup.until("tasks", |rows| with(rows, 4, "done") == 1);
    let again = setup.priory(&["answer", "--run", "2", "run", "--revision", "1"]);

    assert!(checked.status.success(), "{checked:?}");
    assert_eq!(asks[0][3], "test");
    assert_eq!(desk["next"]["why"], "it runs `sh` in ops", "{desk}");
    assert!(!without.status.success(), "{without:?}");
    assert!(ran.status.success(), "{ran:?}");
    assert_eq!(tasks.len(), 1);
    assert!(!again.status.success(), "{again:?}");
    assert_eq!(fs::read_to_string(ops.join("runs.log")).unwrap(), "ran\n");
    assert!(setup.rows("runs").is_empty(), "a runbook starts no agent");
}

#[test]
fn a_crash_while_a_runbook_steps_command_runs_leaves_it_uncertain_and_asks_the_step_again() {
    let argv = r#"["sh", "-c", "echo $$ > pid; sleep 60"]"#;
    let mut setup = on_a_runbook("runbook-uncertain", argv);
    let ops = setup.dir.join("factory/ops");
    setup.priory(&["answer", "1", "ok", "--revision", "1"]);
    setup.until("asks", |rows| rows.first().is_some_and(|row| row[0] == "2"));
    setup.priory(&["answer", "--run", "2", "run", "--revision", "1"]);
    setup.written("factory/ops/pid");
    let pid = fs::read_to_string(ops.join("pid")).unwrap();

    setup.crash();
    setup.start();

    let asks = setup.until("asks", |rows| rows.first().is_some_and(|row| row[0] == "3"));
    assert_eq!(
        asks[0][3],
        format!(
            "test: answer \"run\" ran [\"sh\",\"-c\",\"echo $$ > pid; sleep 60\"] in {}, and Priory stopped while it ran, so whether it finished is uncertain. Check the target before you act on it.",
            ops.display()
        )
    );
    assert!(!alive(pid.trim()), "the interrupted command still runs");
    assert_eq!(setup.rows("actions")[0][3..5], ["answer", "uncertain"]);
    assert!(desk(&setup, &[]).iter().any(|item| item[1] == "command"));
    assert_eq!(with(&setup.rows("tasks"), 4, "asleep"), 1);
}

#[test]
fn a_runbook_step_whose_command_runs_in_a_worktree_the_task_lacks_blocks_the_task() {
    let workflow = runbook(r#"["true"]"#).replace(r#"target = "ops", "#, "");
    let mut setup = Setup::with_workflow("runbook-no-worktree", &workflow);
    setup.publish(&requested(42));
    setup.start();
    setup.until("asks", |rows| rows.len() == 1);

    setup.priory(&["answer", "1", "ok", "--revision", "1"]);

    let tasks = setup.until("tasks", |rows| with(rows, 4, "blocked") == 1);
    assert!(
        tasks[0]
            .contains(&"step test: command target worktree: this task has no worktree".to_owned()),
        "{tasks:?}"
    );
}

#[test]
fn a_runbook_steps_command_that_fails_asks_the_step_again_with_its_exit() {
    let setup = on_a_runbook("runbook-fails", r#"["sh", "-c", "exit 3"]"#);
    setup.priory(&["answer", "1", "ok", "--revision", "1"]);
    setup.until("asks", |rows| rows.first().is_some_and(|row| row[0] == "2"));

    setup.priory(&["answer", "--run", "2", "run", "--revision", "1"]);

    let asks = setup.until("asks", |rows| rows.first().is_some_and(|row| row[0] == "3"));
    assert!(asks[0][3].ends_with(": exit 3."), "{:?}", asks[0][3]);
    assert_eq!(setup.rows("actions")[0][3..5], ["answer", "failed"]);
}

#[test]
fn a_runbook_steps_timeout_bounds_its_command_in_place_of_command_timeout() {
    let workflow = runbook(r#"["sleep", "30"]"#).replace(
        "next = { run = \"done\"",
        "timeout = \"1s\"\nnext = { run = \"done\"",
    );
    let mut setup = Setup::with_workflow("runbook-timeout", &workflow);
    fs::write(
        setup.dir.join("factory/factory.toml"),
        "name = \"demo\"\n\n[asks.targets]\nops = \"ops\"\n",
    )
    .unwrap();
    fs::create_dir_all(setup.dir.join("factory/ops")).unwrap();
    setup.publish(&requested(42));
    setup.start();
    setup.until("asks", |rows| rows.len() == 1);
    setup.priory(&["answer", "1", "ok", "--revision", "1"]);
    setup.until("asks", |rows| rows.first().is_some_and(|row| row[0] == "2"));

    setup.priory(&["answer", "--run", "2", "run", "--revision", "1"]);

    let asks = setup.until("asks", |rows| rows.first().is_some_and(|row| row[0] == "3"));
    assert!(
        asks[0][3].ends_with(": timed out after 1s."),
        "{:?}",
        asks[0][3]
    );
}

/// A task whose run asked a command ask and holds its Stop, as an agent still ending its turn.
fn ending_its_turn_on_a_command_ask(name: &str, command: serde_json::Value) -> Setup {
    let mut setup = Setup::with_workflow(name, STEPS);
    fs::write(
        setup.dir.join("factory/factory.toml"),
        "name = \"demo\"\n\n[asks.targets]\nops = \"ops\"\n",
    )
    .unwrap();
    fs::create_dir_all(setup.dir.join("factory/ops")).unwrap();
    setup.calls(&[command_ask(command)]);
    setup.hold("hold-stop");
    setup.publish(&requested(42));
    setup.start();
    setup.until("asks", |rows| rows.len() == 1);
    setup
}

#[test]
fn a_wait_after_an_answer_that_beats_the_stop_is_refused_and_the_command_wakes_the_task() {
    let command = json!({ "argv": ["sh", "-c", "sleep 2; echo shipped"], "target": "ops" });
    let setup = ending_its_turn_on_a_command_ask("command-before-stop", command);
    let answered = setup.priory(&["answer", "--run", "1", "deploy", "--revision", "1"]);
    let session = setup.rows("runs")[0][4].clone();
    let wait =
        json!({ "name": "wait", "arguments": { "on": { "type": "time", "until": "1 hour" } } });

    let replies = setup.mcp(
        &session,
        &[json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": wait})],
    );
    setup.release("hold-stop");

    assert!(answered.status.success(), "{answered:?}");
    let (text, error) = reply(&replies[0]);
    assert!(error, "{text}");
    assert_eq!(
        text,
        "an answer or event for this run is queued: end your turn to read it"
    );
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    let typed = setup.typed();
    assert!(
        typed[1].starts_with("Ask 1 was answered \"deploy\" at revision 1, which ran [\"sh\",\"-c\",\"sleep 2; echo shipped\"] in "),
        "{typed:?}"
    );
    assert!(
        typed[1].contains(": exit 0.\nstdout:\nshipped\n"),
        "{typed:?}"
    );
    assert_eq!(setup.rows("actions")[0][3..5], ["answer", "done"]);
}

#[test]
fn a_result_while_an_answers_command_runs_is_refused_and_the_command_wakes_the_task_at_its_step() {
    let command = json!({
        "argv": ["sh", "-c", "while [ ! -e go ]; do sleep 0.05; done; echo shipped"],
        "target": "ops",
    });
    let setup = ending_its_turn_on_a_command_ask("command-then-result", command);
    let answered = setup.priory(&["answer", "--run", "1", "deploy", "--revision", "1"]);
    let session = setup.rows("runs")[0][4].clone();

    let replies = setup.mcp(
        &session,
        &[json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": result("unsure")})],
    );
    setup.release("hold-stop");
    fs::write(setup.dir.join("factory/ops/go"), "").unwrap();

    assert!(answered.status.success(), "{answered:?}");
    let (text, error) = reply(&replies[0]);
    assert!(error, "{text}");
    assert_eq!(
        text,
        "an answer's command for this task runs: end your turn, and its end wakes the task"
    );
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    assert!(
        setup.typed()[1].contains(": exit 0.\nstdout:\nshipped\n"),
        "{:?}",
        setup.typed()
    );
    assert_eq!(setup.rows("tasks")[0][3], "plan");
}

#[test]
fn a_reboot_while_an_answers_command_runs_before_the_stop_wakes_the_task_with_the_uncertain_outcome()
 {
    let command = json!({ "argv": ["sh", "-c", "echo $$ > pid; sleep 60"], "target": "ops" });
    let mut setup = ending_its_turn_on_a_command_ask("command-reboot", command);
    setup.priory(&["answer", "--run", "1", "deploy", "--revision", "1"]);
    setup.written("factory/ops/pid");

    setup.reboot();
    setup.start();

    let outbox = setup.until("outbox", |rows| {
        rows.iter()
            .any(|row| row[4].contains("whether it finished is uncertain"))
    });
    assert!(
        outbox
            .iter()
            .any(|row| row[4].starts_with("Ask 1 was answered \"deploy\" at revision 1")),
        "{outbox:?}"
    );
    assert_eq!(setup.rows("actions")[0][3..5], ["answer", "uncertain"]);
}

#[test]
fn an_answer_to_a_stale_revision_of_a_command_ask_is_refused_and_runs_nothing() {
    let setup = asleep_on_a_command_ask("command-stale", go_in_ops());

    let stale = setup.priory(&["answer", "--run", "1", "deploy", "--revision", "2"]);

    assert!(!stale.status.success(), "{stale:?}");
    assert_eq!(
        String::from_utf8_lossy(&stale.stderr),
        "priory answer: ask 1 is at revision 1, not 2\n"
    );
    assert_eq!(setup.rows("actions"), Vec::<Vec<String>>::new());
    assert!(!setup.dir.join("factory/ops/runs.log").exists());
    assert_eq!(setup.rows("tasks")[0][4], "asleep");
}

#[test]
fn an_answer_that_runs_a_command_is_refused_without_run_and_shows_the_command_target_and_revision()
{
    let setup = asleep_on_a_command_ask("command-confirm", json!({ "argv": ["pwd"] }));

    let unconfirmed = setup.priory(&["answer", "1", "deploy", "--revision", "1"]);

    assert!(!unconfirmed.status.success(), "{unconfirmed:?}");
    let refusal = String::from_utf8_lossy(&unconfirmed.stderr).into_owned();
    let worktree = refusal
        .strip_prefix("priory answer: ask 1 runs [\"pwd\"] in ")
        .and_then(|rest| rest.strip_suffix(" (target worktree), bound to revision 1, when answered \"deploy\": answer again with --run to run it\n"))
        .unwrap_or_else(|| panic!("{refusal}"));
    assert!(
        Path::new(worktree).starts_with(setup.dir.join("home")),
        "{worktree}"
    );
    assert_eq!(setup.rows("asks").len(), 1, "the ask stays open");

    let confirmed = setup.priory(&["answer", "--run", "1", "deploy", "--revision", "1"]);

    assert!(confirmed.status.success(), "{confirmed:?}");
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    assert!(
        setup.typed()[1].contains(&format!(": exit 0.\nstdout:\n{worktree}\nstderr:\n\n")),
        "{:?}",
        setup.typed()
    );
}

#[test]
fn the_ask_tool_refuses_a_command_outside_the_allowed_targets_or_not_an_argv() {
    let mut setup = Setup::with_workflow("command-refused", STEPS);
    let elsewhere = json!({ "argv": ["./go"], "target": "/etc" });
    setup.calls(&[json!([
        command_ask(elsewhere),
        command_ask(json!("cargo test")),
        command_ask(json!({ "argv": ["./go"], "runs": ["ship"] })),
        ask(),
    ])]);
    setup.publish(&requested(42));

    setup.start();

    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "asleep")
    });
    let replies = setup.replies();
    let refused: Vec<_> = replies[..3]
        .iter()
        .map(|reply| reply["result"]["content"][0]["text"].as_str().unwrap())
        .collect();
    assert_eq!(
        refused,
        [
            "command target \"/etc\" is not allowed: use worktree or a name in [asks.targets]: ",
            "command must be an object with argv, and optionally target and runs: invalid type: string \"cargo test\", expected struct Asked",
            "command runs \"ship\", which is not one of the options",
        ]
    );
    let asks = setup.rows("asks");
    assert_eq!(asks.len(), 1);
    assert_eq!(asks[0][3], "Which database?");
}

#[test]
fn an_option_outside_a_commands_runs_answers_without_running_it() {
    let setup = asleep_on_a_command_ask("command-other-option", go_in_ops());

    let answered = setup.priory(&["answer", "1", "wait", "--revision", "1"]);

    assert!(answered.status.success(), "{answered:?}");
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    assert!(
        setup.typed()[1].starts_with("Answer to ask 1 (revision 1): wait\n"),
        "{:?}",
        setup.typed()
    );
    assert_eq!(setup.rows("actions"), Vec::<Vec<String>>::new());
    assert!(!setup.dir.join("factory/ops/runs.log").exists());
}

#[test]
fn an_outside_asks_command_is_stored_and_never_runs() {
    let mut setup = Setup::new("command-outside");
    setup.start();
    listening(&setup);
    let mut fields: serde_json::Value =
        serde_json::from_str(&fleet_ask(&["ship", "wait"])).unwrap();
    // An outside command is a string, even one that reads as an agent's command object.
    let looks_runnable = r#"{"argv": ["touch", "shipped"], "runs": ["ship"]}"#;
    fields["command"] = json!(looks_runnable);
    setup.priory(&["ask", "cache.ship", &fields.to_string()]);

    let answered = setup.priory(&[
        "answer",
        "--run",
        "--expected",
        "1",
        "--",
        "cache.ship",
        "ship",
    ]);

    assert!(answered.status.success(), "{answered:?}");
    assert_eq!(
        String::from_utf8_lossy(&answered.stdout),
        "ask cache.ship answered; its command does not run: Priory runs only the commands of its own runs' asks\n"
    );
    assert_eq!(setup.rows("actions"), Vec::<Vec<String>>::new());
    let asks: serde_json::Value =
        serde_json::from_slice(&setup.priory(&["asks", "--all", "--json"]).stdout).unwrap();
    assert_eq!(asks["asks"][0]["command"], looks_runnable);
}
