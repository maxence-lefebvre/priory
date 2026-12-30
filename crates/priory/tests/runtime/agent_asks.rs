use super::*;

#[test]
fn an_agent_ask_sleeps_the_task_and_the_answer_wakes_it_as_its_prompt() {
    let mut setup = Setup::with_workflow("agent-ask", STEPS);
    setup.calls(&[ask()]);
    setup.publish(&requested(42));

    setup.start();

    setup.until("runs", |rows| {
        rows.first().is_some_and(|row| row[7] == "asleep")
    });
    assert_eq!(setup.rows("tasks")[0][4], "asleep");
    assert_eq!(
        setup.rows("asks"),
        [[
            "1",
            "1",
            "1",
            "Which database?",
            r#"["sqlite","postgres"]"#,
            "-",
            "-",
            "-",
            "-",
            "-",
            "-",
            "-",
            "-",
            "github:owner/repo#42",
            "-",
            "-",
            "-",
            "-",
        ]]
    );

    let answered = setup.priory(&["answer", "1", "duckdb, actually", "--revision", "1"]);

    assert!(answered.status.success(), "{answered:?}");
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    assert_eq!(
        setup.typed()[1],
        "Answer to ask 1 (revision 1): duckdb, actually\nEnd this step by calling the result tool of the priory MCP server with one of these outcomes: hopeless, ready, unsure.\n"
    );
    let tasks = setup.rows("tasks");
    assert_eq!([&tasks[0][3], &tasks[0][4]], ["plan", "running"]);
}

#[test]
fn an_answer_or_a_say_starting_with_a_slash_reaches_the_agent_behind_a_fixed_first_line() {
    let mut setup = Setup::with_workflow("slash-answer", STEPS);
    setup.calls(&[ask()]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "asleep")
    });

    let answered = setup.priory(&["answer", "1", "/clear the cache first", "--revision", "1"]);
    assert!(answered.status.success(), "{answered:?}");
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    let said = setup.priory(&["say", "1", "/compact is fine too"]);
    assert!(said.status.success(), "{said:?}");
    setup.until("outbox", |_| {
        setup.typed().iter().any(|typed| typed.contains("/compact"))
    });

    let typed = setup.typed();
    assert!(
        typed[1].starts_with("Answer to ask 1 (revision 1): /clear the cache first\n"),
        "{typed:?}"
    );
    assert!(
        typed
            .iter()
            .any(|typed| typed.contains("A person says: /compact is fine too\n")),
        "{typed:?}"
    );
    assert!(
        !typed.iter().any(|typed| typed.starts_with('/')),
        "{typed:?}"
    );
}

fn asleep_on_an_ask(name: &str) -> Setup {
    let mut setup = Setup::with_workflow(name, STEPS);
    setup.calls(&[ask()]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "asleep")
    });
    setup
}

#[test]
fn a_snoozed_ask_leaves_the_desk_and_asks_until_its_time_while_the_task_stays_asleep() {
    let setup = asleep_on_an_ask("snooze");

    let snoozed = setup.priory(&["snooze", "ask", "1", "--for", "3s"]);

    assert!(snoozed.status.success(), "{snoozed:?}");
    assert_eq!(desk(&setup, &[]), Vec::<Vec<String>>::new());
    assert_eq!(setup.rows("asks"), Vec::<Vec<String>>::new());
    let all = desk(&setup, &["--all"]);
    assert_eq!([&all[0][1], &all[0][2]], ["ask", "1"]);
    assert_ne!(all[0][7], "-", "{all:?}");
    let json: serde_json::Value =
        serde_json::from_slice(&setup.priory(&["desk", "--json"]).stdout).unwrap();
    assert_eq!(json["counts"]["snoozed"], 1);
    assert!(
        json["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|item| item["kind"] != "ask")
    );
    let json: serde_json::Value =
        serde_json::from_slice(&setup.priory(&["desk", "--all", "--json"]).stdout).unwrap();
    assert_eq!(json["counts"]["snoozed"], 1);
    let json: serde_json::Value =
        serde_json::from_slice(&setup.priory(&["asks", "--json"]).stdout).unwrap();
    let json = &json["asks"];
    assert_eq!(json[0]["snoozed_until"].as_str(), Some(all[0][7].as_str()));
    assert!(json[0]["snoozed_at"].is_string(), "{json}");
    assert!(json[0]["back_early"].is_null(), "{json}");
    assert_eq!(setup.listed(&["asks", "--all"]).len(), 1);
    let tasks = setup.rows("tasks");
    assert_eq!([&tasks[0][3], &tasks[0][4]], ["plan", "asleep"]);

    std::thread::sleep(Duration::from_secs(4));

    let back = desk(&setup, &[]);
    assert_eq!([&back[0][1], &back[0][2], &back[0][7]], ["ask", "1", "-"]);
    assert_eq!(setup.rows("asks").len(), 1);
}

#[test]
fn a_snooze_ending_at_its_time_bumps_the_revision_and_is_traced() {
    let setup = asleep_on_an_ask("snooze-ends");
    // The daemon stores the ended run's changed files a tick later, which moves the revision.
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let run = rusqlite::Connection::open(setup.dir.join("priory.db")).and_then(|db| {
            db.query_row("SELECT files_run FROM tasks", [], |row| {
                row.get::<_, Option<i64>>(0)
            })
        });
        if run.as_ref().is_ok_and(Option::is_some) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the files were never stored: {run:?}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    let snoozed = setup.priory(&["snooze", "ask", "1", "--for", "4s"]);
    assert!(snoozed.status.success(), "{snoozed:?}");
    let json: serde_json::Value =
        serde_json::from_slice(&setup.priory(&["asks", "--json"]).stdout).unwrap();
    let revision = json["revision"].as_i64().unwrap().to_string();
    let idle = setup.priory(&["wait", "--since", &revision, "--timeout", "1s"]);
    assert_eq!(
        String::from_utf8_lossy(&idle.stdout),
        format!("{revision}\n")
    );

    let woke = setup.priory(&["wait", "--since", &revision, "--timeout", "30s"]);

    assert_ne!(
        String::from_utf8_lossy(&woke.stdout),
        format!("{revision}\n")
    );
    let json: serde_json::Value =
        serde_json::from_slice(&setup.priory(&["asks", "--json"]).stdout).unwrap();
    assert!(json["asks"][0]["snoozed_until"].is_null(), "{json}");
    let ended = traced(&setup, "factory.task.snooze_ended");
    assert_eq!(
        ended[0]["data"]["item"],
        json!({ "kind": "ask", "id": "1" })
    );
    assert_eq!(ended[0]["data"]["reason"], "time");
    assert!(traced(&setup, "factory.task.unsnoozed").is_empty());
}

#[test]
fn clearing_a_snooze_brings_the_ask_back_and_the_trace_records_both() {
    let setup = asleep_on_an_ask("snooze-clear");
    let snoozed = setup.priory(&["snooze", "ask", "1", "--until", "2099-01-01T00:00:00+01:00"]);
    assert_eq!(
        String::from_utf8_lossy(&snoozed.stdout),
        "ask 1 is snoozed until 2098-12-31T23:00:00Z\n"
    );

    let cleared = setup.priory(&["snooze", "ask", "1", "--clear"]);

    assert_eq!(
        String::from_utf8_lossy(&cleared.stdout),
        "ask 1 is back on the desk\n"
    );
    assert_eq!(setup.rows("asks")[0][5], "-");
    let events: Vec<serde_json::Value> = String::from_utf8(setup.priory(&["trace"]).stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .filter(|event: &serde_json::Value| event["type"].as_str().unwrap().contains("snooze"))
        .collect();
    let kinds: Vec<_> = events.iter().map(|event| &event["type"]).collect();
    assert_eq!(kinds, ["factory.task.snoozed", "factory.task.unsnoozed"]);
    assert_eq!(events[0]["data"]["task"], "1");
    assert_eq!(
        events[0]["data"]["item"],
        json!({ "kind": "ask", "id": "1" })
    );
    assert_eq!(events[0]["data"]["until"], "2098-12-31T23:00:00Z");
    let again = setup.priory(&["snooze", "ask", "1", "--clear"]);
    assert_eq!(
        String::from_utf8_lossy(&again.stderr),
        "priory snooze: ask 1 is not snoozed\n"
    );
}

#[test]
fn a_snooze_until_a_past_time_is_refused() {
    let setup = asleep_on_an_ask("snooze-past");

    let past = setup.priory(&["snooze", "ask", "1", "--until", "2020-01-01T00:00:00Z"]);

    assert!(!past.status.success());
    assert_eq!(
        String::from_utf8_lossy(&past.stderr),
        "priory snooze: 2020-01-01T00:00:00Z is not in the future\n"
    );
    assert_eq!(setup.rows("asks")[0][5], "-");
}

#[test]
fn an_agent_ask_stores_and_lists_its_title_text_what_waits_next_action_and_command() {
    let mut setup = Setup::with_workflow("ask-fields", STEPS);
    setup.calls(&[json!({ "name": "ask", "arguments": {
        "question": "Which database?",
        "title": "Which database?",
        "text": "The cache needs a store.\n\nPick one.",
        "options": ["sqlite", "postgres"],
        "recommendation": "sqlite: one file",
        "tradeoff": "postgres scales, sqlite needs no server",
        "rationale": "I cannot tell how large the cache grows",
        "whatWaits": "the cache PR",
        "nextAction": "wire the store",
        "command": { "argv": ["cargo", "test"], "runs": ["sqlite"] },
    } })]);
    setup.publish(&requested(42));

    setup.start();

    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "asleep")
    });
    let mut asks = setup.rows("asks");
    let command: serde_json::Value = serde_json::from_str(&asks[0][11]).unwrap();
    assert_eq!(command["argv"], json!(["cargo", "test"]));
    assert_eq!(command["target"], "worktree");
    assert_eq!(command["runs"], json!(["sqlite"]));
    asks[0][11] = "stored".to_owned();
    assert_eq!(
        asks,
        [[
            "1",
            "1",
            "1",
            "Which database?",
            r#"["sqlite","postgres"]"#,
            "-",
            "-",
            "Which database?",
            r"The cache needs a store.\n\nPick one.",
            "the cache PR",
            "wire the store",
            "stored",
            "-",
            "github:owner/repo#42",
            "-",
            "-",
            "-",
            "-",
        ]]
    );
}
