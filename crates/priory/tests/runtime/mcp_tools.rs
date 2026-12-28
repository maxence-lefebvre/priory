use super::*;

/// The instructions of `priory mcp --session s` with `flags`.
fn mcp_instructions(setup: &Setup, flags: &[&str]) -> String {
    let initialize = json!({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "t", "version": "0"}}});
    let mut mcp = setup
        .command(env!("CARGO_BIN_EXE_priory"))
        .args(["mcp", "--session", "s"])
        .args(flags)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    std::io::Write::write_all(
        &mut mcp.stdin.take().unwrap(),
        format!("{initialize}\n").as_bytes(),
    )
    .unwrap();
    let out = mcp.wait_with_output().unwrap().stdout;
    let reply: serde_json::Value = serde_json::from_slice(&out).unwrap();
    reply["result"]["instructions"].as_str().unwrap().to_owned()
}

#[test]
fn the_mcp_server_tells_an_agent_to_push_only_when_the_gate_gives_up() {
    let setup = Setup::new("gives-up-rule");

    let told = mcp_instructions(&setup, &["--gives-up", "--consult"]);

    assert!(
        told.contains("If it exits 75 and prints `the command did not run`"),
        "{told}"
    );
    for flags in [&[][..], &["--gives-up", "--investigator"]] {
        let told = mcp_instructions(&setup, flags);
        assert!(!told.contains("75") && !told.contains("push"), "{told}");
    }
}

#[test]
fn a_run_learns_to_push_only_when_its_factory_or_runner_file_sets_a_limit() {
    let limit = "[memory]\ngive_up_after = \"10m\"\n";
    for (name, factory, runner, told) in [
        ("rule-none", "", "", false),
        ("rule-factory", limit, "", true),
        ("rule-runner", "", limit, true),
    ] {
        let mut setup = Setup::new(name);
        let write = |file: &str, text: String| {
            let file = setup.dir.join("factory").join(file);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, text).unwrap();
        };
        write("factory.toml", format!("name = \"demo\"\n\n{factory}"));
        write(
            "runners/runner.toml",
            format!("platform = {{ os = \"linux\" }}\n{runner}"),
        );
        setup.calls(&[result("passed")]);
        setup.publish(&requested(42));
        setup.start();
        let runs = setup.until("runs", |rows| !rows.is_empty());
        let file = format!("home/prompts/{}.mcp.json", runs[0][4]);
        setup.written(&file);
        let config = fs::read_to_string(setup.dir.join(file)).unwrap();
        assert_eq!(config.contains("--gives-up"), told, "{name}: {config}");
    }
}

#[test]
fn the_mcp_server_lists_its_tools() {
    let setup = Setup::new("list");

    let replies = setup.mcp(
        "s",
        &[
            json!({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "t", "version": "0"}}}),
            json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
            json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}),
        ],
    );

    assert_eq!(replies.len(), 2, "{replies:?}");
    assert_eq!(replies[0]["result"]["protocolVersion"], "2025-06-18");
    let instructions = replies[0]["result"]["instructions"].as_str().unwrap();
    assert!(
        instructions.contains(&format!(
            "{} memory acquire --gb N -- <command>",
            env!("CARGO_BIN_EXE_priory")
        )),
        "{instructions}"
    );
    assert!(!instructions.contains("75"), "{instructions}");
    assert!(
        instructions.contains("short paragraphs of one idea each"),
        "an agent learns how to write an ask: {instructions}"
    );
    assert!(
        instructions.contains("Open a result's summary with one plain line that works as a title"),
        "an agent learns that a summary's first line is a title: {instructions}"
    );
    assert_eq!(
        replies[1]["result"]["tools"][0]["inputSchema"]["properties"]["feedback"]["type"],
        "object"
    );
    let names: Vec<_> = replies[1]["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        [
            "result",
            "ask",
            "wait",
            "subscribe",
            "unsubscribe",
            "relate",
            "message",
            "hand_over",
            "finding",
            "check_later",
            "remember",
            "forget",
            "memory",
            "journal_append",
            "journal_read",
            "journal_put",
            "journal_get",
            "note",
            "compact",
            "tldr",
            "report",
            "search",
            "progress",
            "notify",
            "runbook"
        ]
    );
    let on = &replies[1]["result"]["tools"][2]["inputSchema"]["properties"]["on"];
    assert_eq!(
        on["properties"]["type"]["enum"],
        json!([
            "pull_request",
            "checks",
            "review",
            "time",
            "task",
            "linear_comment",
            "linear_state",
            "slack_reply",
            "disk"
        ])
    );
    for field in ["issue", "state", "channel", "thread_ts"] {
        assert!(on["properties"][field].is_object(), "{field} in {on}");
    }
}

#[test]
fn an_event_kept_during_a_step_reaches_the_agent_after_the_next_step_prompt() {
    let mut setup = Setup::with_workflow("event-order", STEPS);
    setup.calls(&[result("ready")]);
    setup.hold("hold-stop");
    setup.publish(&requested(42));
    setup.start();
    setup.written("fake/tools.log");

    setup.publish(&labeled(42));
    setup.until("outbox", |rows| rows.len() == 2);
    setup.release("hold-stop");

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    let typed = setup.typed();
    assert!(typed.len() >= 2, "{typed:?}");
    assert!(
        typed[1].starts_with(&format!(
            "{}\n{OUTSIDE}\ngithub.issues.labeled owner/repo#42 {{",
            prompted("Implement the plan.", "failed, passed")
        )),
        "{typed:?}"
    );
    let inbox = setup.rows("inbox");
    assert_eq!(inbox.len(), 2);
}

#[test]
fn a_state_file_whose_asks_an_approval_names_upgrades_to_outside_asks() {
    let mut setup = Setup::with_workflow("asks-upgrade", STEPS);
    setup.calls(&[ask()]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "asleep")
    });
    setup.crash();
    // The state file as version 32 left it: every ask belongs to a task.
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.execute_batch(UNDO_PRE).unwrap();
    db.execute_batch(
        "ALTER TABLE claims DROP COLUMN generation; ALTER TABLE claims DROP COLUMN published_generation;
         ALTER TABLE runs DROP COLUMN kit_hash; ALTER TABLE deliveries DROP COLUMN cleared; ALTER TABLE snoozes DROP COLUMN ended;
         DROP TRIGGER ask_withdrawn_at; DROP TRIGGER wait_withdrawn_at;
         ALTER TABLE asks DROP COLUMN withdrawn_at; ALTER TABLE waits DROP COLUMN withdrawn_at;
         DROP TABLE idle_compactions; ALTER TABLE shared_sessions DROP COLUMN definition;
         ALTER TABLE subscriptions DROP COLUMN chosen; ALTER TABLE approvals DROP COLUMN generation;
         ALTER TABLE tasks DROP COLUMN plan_goal; ALTER TABLE tasks DROP COLUMN plan_testing; ALTER TABLE tasks DROP COLUMN plan_brief; ALTER TABLE tasks DROP COLUMN verification;
         ALTER TABLE tasks DROP COLUMN merge_risk; ALTER TABLE results DROP COLUMN merge_risk;
         DROP TRIGGER ask_returns_from_its_lead; ALTER TABLE waits DROP COLUMN green;
         ALTER TABLE tasks DROP COLUMN intervention; ALTER TABLE tasks DROP COLUMN lead;
         ALTER TABLE runs DROP COLUMN crossed; DROP TRIGGER task_created; DROP TRIGGER task_ended; DROP TRIGGER task_restarted;
         DROP TABLE task_ends; ALTER TABLE exports DROP COLUMN ended; ALTER TABLE tasks DROP COLUMN created;
         ALTER TABLE actions DROP COLUMN ask; ALTER TABLE actions DROP COLUMN revision;
         ALTER TABLE actions DROP COLUMN command; ALTER TABLE actions DROP COLUMN generation;
         ALTER TABLE actions DROP COLUMN stdout; ALTER TABLE actions DROP COLUMN stderr;
         DROP INDEX actions_unstarted_answers;
         ALTER TABLE actions DROP COLUMN pid; ALTER TABLE actions DROP COLUMN pid_started;
         ALTER TABLE actions DROP COLUMN ended;
         ALTER TABLE tasks DROP COLUMN progress; DROP TABLE memories_repo; ALTER TABLE runs DROP COLUMN memories_commit; DROP TABLE kit; ALTER TABLE runs DROP COLUMN debate; ALTER TABLE runs DROP COLUMN kit_commit; ALTER TABLE runs DROP COLUMN preempted_for; ALTER TABLE tasks DROP COLUMN intent; ALTER TABLE tasks DROP COLUMN noop; ALTER TABLE runs DROP COLUMN marked; ALTER TABLE tasks DROP COLUMN preempted; ALTER TABLE tasks DROP COLUMN protected; ALTER TABLE tasks DROP COLUMN base_sha;
         ALTER TABLE tasks DROP COLUMN parent_pull_request; ALTER TABLE tasks DROP COLUMN parent_branch; ALTER TABLE tasks DROP COLUMN parent_head;
         DROP TABLE deliveries;
         DROP TABLE reports;
         DROP TABLE dispatches;
         ALTER TABLE irreversible_asks DROP COLUMN lets;
         ALTER TABLE tasks DROP COLUMN files; ALTER TABLE tasks DROP COLUMN files_run;
         DROP TABLE findings;
         DROP TRIGGER ask_withdrawn; ALTER TABLE asks DROP COLUMN withdrawn_reason;
         ALTER TABLE waits DROP COLUMN withdrawn_reason; ALTER TABLE ask_withdrawals DROP COLUMN reason;
         ALTER TABLE tasks DROP COLUMN base_task; ALTER TABLE tasks DROP COLUMN batch; ALTER TABLE tasks DROP COLUMN batch_entry; DROP INDEX todos_open_connector; ALTER TABLE todos DROP COLUMN connector; ALTER TABLE waits DROP COLUMN after;
         DROP TABLE ask_revisions;
         DROP TABLE ask_refusals;
         PRAGMA legacy_alter_table = ON;
         CREATE TABLE asks_32 (
           id INTEGER PRIMARY KEY AUTOINCREMENT, task INTEGER NOT NULL REFERENCES tasks (id),
           run INTEGER REFERENCES runs (id), step TEXT NOT NULL,
           kind TEXT NOT NULL CHECK (kind IN ('step', 'agent')), revision INTEGER NOT NULL DEFAULT 1,
           question TEXT NOT NULL, options TEXT NOT NULL, recommendation TEXT, tradeoff TEXT,
           answer TEXT, answered TEXT, created TEXT NOT NULL, withdrawn INTEGER);
         INSERT INTO asks_32 SELECT id, task, run, step, kind, revision, question, options,
           recommendation, tradeoff, answer, answered, created, withdrawn FROM asks;
         DROP TABLE asks;
         ALTER TABLE asks_32 RENAME TO asks;
         INSERT INTO approvals (task, step, ask, revision) VALUES (1, 'plan', 1, 1);
         PRAGMA user_version = 32;",
    )
    .unwrap();
    drop(db);
    let factory = setup.dir.join("factory");
    let migrated = setup.priory(&["upgrade", "probe", factory.to_str().unwrap()]);
    assert!(migrated.status.success(), "{migrated:?}");

    let asks = setup.rows("asks");

    assert_eq!(asks.len(), 1, "{asks:?}");
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    let approvals: String = db
        .query_row(
            "SELECT sql FROM sqlite_master WHERE name = 'approvals'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!(approvals.contains("REFERENCES asks (id)"), "{approvals}");
}

#[test]
fn a_dismiss_that_beats_the_stop_is_typed_into_the_same_run() {
    let mut setup = Setup::with_workflow("early-dismiss", STEPS);
    setup.calls(&[ask()]);
    setup.hold("hold-stop");
    setup.publish(&requested(42));
    setup.start();
    setup.until("asks", |rows| rows.len() == 1);

    let dismissed = setup.priory(&["dismiss", "1"]);

    assert!(dismissed.status.success(), "{dismissed:?}");
    setup.release("hold-stop");
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    assert_eq!(
        setup.typed()[1],
        format!(
            "{}\n",
            prompted(
                "A person dismissed ask 1 without an answer. Continue your task.",
                "hopeless, ready, unsure"
            )
        )
    );
    assert_eq!(setup.rows("runs").len(), 1);
}

#[test]
fn an_answer_that_beats_the_stop_is_typed_into_the_same_run_once() {
    let mut setup = Setup::with_workflow("early-answer", STEPS);
    setup.calls(&[ask()]);
    setup.hold("hold-stop");
    setup.publish(&requested(42));
    setup.start();
    setup.until("asks", |rows| rows.len() == 1);

    let answered = setup.priory(&["answer", "1", "sqlite", "--revision", "1"]);

    assert!(answered.status.success(), "{answered:?}");
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(setup.rows("tasks")[0][4], "running");
    assert_eq!(setup.rows("outbox")[1][3], "queued");
    assert_eq!(setup.typed().len(), 1);
    setup.release("hold-stop");
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 3);
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(
        setup.typed(),
        [
            format!(
                "{}\n",
                prompted("Plan the change.", "hopeless, ready, unsure")
            ),
            format!(
                "{}\n",
                prompted(
                    "Answer to ask 1 (revision 1): sqlite",
                    "hopeless, ready, unsure"
                )
            ),
            NUDGE.replace("failed, passed", "hopeless, ready, unsure")
        ]
    );
    let runs = setup.rows("runs");
    assert_eq!(runs.len(), 1, "{runs:?}");
    assert_eq!(runs[0][7], "-");
    assert_eq!(setup.rows("tasks")[0][4], "running");
}

#[test]
fn a_restarted_daemon_kills_the_session_of_a_run_that_ended() {
    let mut setup = Setup::with_workflow("orphan", STEPS);
    setup.calls(&[ask()]);
    setup.publish(&requested(42));
    setup.start();
    let runs = setup.until("runs", |rows| {
        rows.first().is_some_and(|row| row[7] == "asleep")
    });
    setup.gone("priory-1");
    setup.crash();
    // As if the daemon had crashed after ending the run and before killing its session.
    let session = &runs[0][4];
    assert!(
        setup
            .tmux(&[
                "new-session",
                "-d",
                "-s",
                "priory-1",
                "--",
                "cat",
                ";",
                "set-option",
                "-p",
                "@priory",
                session
            ])
            .status
            .success()
    );

    setup.start();

    setup.gone("priory-1");
}
