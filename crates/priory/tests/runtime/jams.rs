use super::*;

const JAMMED: &str = r#"name = "demo"

[queue]
jam_after = "1s"
jam_agent = "unjammer"

[sweep]
repo = "owner/repo"
"#;

#[test]
fn a_head_held_back_by_a_grant_jams_the_queue_and_starts_one_jam_agent() {
    let mut setup = Setup::new("jammed");
    fs::write(setup.dir.join("factory/factory.toml"), JAMMED).unwrap();
    let agent = setup.dir.join("factory/agents/unjammer/agent.md");
    fs::create_dir_all(agent.parent().unwrap()).unwrap();
    fs::write(
        agent,
        "+++\ndescription = \"Unjams the queue.\"\nharness = \"claude-code\"\nmemory = \"512MB\"\n+++\nYou unjam.\n",
    )
    .unwrap();
    setup.start();
    listening(&setup);
    // 60 GB free keeps 6.4 GB: a person's 50 GB grant leaves no room for the task's 4 GB, though
    // the task would fit with no grant, so the queue is not stalled.
    setup.hold("hold-grant");
    let grant = acquire(&setup, "50", "while [ -e hold-grant ]; do sleep 0.1; done");
    setup.until("memory", |rows| rows.len() == 1 && rows[0][2] == "held");
    setup.publish(&requested(42));

    let desk = setup.until("desk", |rows| rows.iter().any(|row| row[1] == "jam"));
    let jam = desk.iter().find(|row| row[1] == "jam").unwrap();
    assert!(
        jam[5].starts_with("The queue is full: owner/repo#42 has waited ")
            && jam[5].contains("; held by ")
            && jam[5].contains("a person: a 50.0 GB grant since "),
        "{jam:?}"
    );
    assert_eq!(setup.stall(), None, "backpressure opens no stall");

    // The jam agent takes the highest band, so it lists first, and skips the room check.
    let tasks = setup.until("tasks", |rows| rows.len() == 2 && rows[0][4] == "running");
    assert_eq!(
        [&tasks[0][1], &tasks[0][2], &tasks[0][6], &tasks[1][4]],
        ["priory:jam", "jam", "priory/jam", "queued"]
    );
    setup.until("outbox", |rows| with(rows, 3, "confirmed") == 1);
    setup.written("fake/typed.log");
    let prompt = setup.typed().join("\n");
    for part in [
        "priory.queue.jammed",
        r#""task":1"#,
        r#""resource":"memory""#,
        r#""holds":"grant""#,
        r#""memory":"50.0 GB""#,
    ] {
        assert!(prompt.contains(part), "{part} not in {prompt}");
    }
    std::thread::sleep(Duration::from_millis(2500));
    assert_eq!(setup.rows("tasks").len(), 2, "one jam agent per jam");

    setup.release("hold-grant");
    assert!(grant.wait_with_output().unwrap().status.success());
    setup.until("tasks", |rows| {
        rows.iter()
            .any(|row| row[1] == "github:owner/repo#42" && row[4] == "running")
    });
    setup.until("desk", |rows| !rows.iter().any(|row| row[1] == "jam"));
}

/// The first column of each row `sql` reads from the daemon's state.
fn query(setup: &Setup, sql: &str) -> Vec<String> {
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.busy_timeout(Duration::from_secs(10)).unwrap();
    let mut statement = db.prepare(sql).unwrap();
    statement
        .query_map([], |row| row.get::<_, String>(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
}

/// The replies of a jam agent's tool server to `lines`, run in the pane of the run `session`.
fn in_pane(setup: &Setup, session: &str, lines: &[serde_json::Value]) -> Vec<serde_json::Value> {
    let input = setup.dir.join(format!("mcp-{session}.jsonl"));
    let text: String = lines.iter().map(|line| format!("{line}\n")).collect();
    fs::write(&input, text).unwrap();
    let mut mcp = setup.command("sh");
    mcp.arg("-c")
        .arg(r#"exec "$0" mcp --session "$1" --jam < "$2""#)
        .arg(env!("CARGO_BIN_EXE_priory"))
        .arg(session)
        .arg(&input);
    let exit = setup.in_pane(session, &mcp).output();
    assert!(
        exit.status.success(),
        "{}",
        String::from_utf8_lossy(&exit.stderr)
    );
    String::from_utf8(exit.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

/// The text of a `tools/call` reply, and whether it is an error.
fn said(reply: &serde_json::Value) -> (String, bool) {
    let text = reply["result"]["content"][0]["text"]
        .as_str()
        .or(reply["error"]["message"].as_str())
        .unwrap_or_default()
        .to_owned();
    (
        text,
        reply["result"]["isError"] == true || reply["error"].is_object(),
    )
}

#[test]
fn the_jam_agent_moves_a_queued_task_and_asks_a_holder_to_release_and_a_person_sees_each() {
    let mut setup = Setup::new("jam-tools");
    fs::write(setup.dir.join("factory/factory.toml"), JAMMED).unwrap();
    let agent = setup.dir.join("factory/agents/unjammer/agent.md");
    fs::create_dir_all(agent.parent().unwrap()).unwrap();
    fs::write(
        agent,
        "+++\ndescription = \"Unjams the queue.\"\nharness = \"claude-code\"\nmemory = \"512MB\"\n+++\nYou unjam.\n",
    )
    .unwrap();
    // Every run stays in its first turn, so the holder's run stays live.
    setup.hold("hold-stop");
    setup.start();
    listening(&setup);
    setup.publish(&requested(41));
    setup.until("tasks", |rows| rows.len() == 1 && rows[0][4] == "running");
    let holding = query(&setup, "SELECT session FROM runs WHERE ended IS NULL")
        .pop()
        .unwrap();
    // 60 GB free keeps 6.4 GB: task 1's run promises 4 GB, so its 47 GB grant fits, and leaves
    // too little for the next task's 4 GB. The run's own process takes it, in its pane.
    setup.hold("hold-grant");
    let mut gated = setup.command(env!("CARGO_BIN_EXE_priory"));
    gated
        .args(["memory", "acquire", "--gb", "47", "--", "sh", "-c"])
        .arg("while [ -e hold-grant ]; do sleep 0.1; done")
        .current_dir(setup.dir.join("fake"));
    let grant = setup.in_pane(&holding, &gated);
    setup.until("memory", |rows| rows.len() == 1 && rows[0][2] == "held");
    setup.publish(&requested(42));
    setup.until("desk", |rows| rows.iter().any(|row| row[1] == "jam"));
    setup.publish(&requested(43));
    setup.until("tasks", |rows| {
        rows.iter()
            .any(|row| row[1] == "github:owner/repo#43" && row[4] == "queued")
    });
    let sessions = |trigger: &str| {
        query(
            &setup,
            &format!(
                "SELECT runs.session FROM runs JOIN tasks ON tasks.id = runs.task
                 WHERE runs.ended IS NULL AND tasks.trigger = '{trigger}'"
            ),
        )
    };
    let deadline = Instant::now() + Duration::from_secs(60);
    let jam = loop {
        if let Some(session) = sessions("priory/jam").pop() {
            break session;
        }
        assert!(Instant::now() < deadline, "no jam agent's run");
        std::thread::sleep(Duration::from_millis(100));
    };
    let worker = sessions("agent-label").pop().unwrap();
    let task_of = |key: &str| {
        query(
            &setup,
            &format!("SELECT CAST(id AS TEXT) FROM tasks WHERE key = 'github:owner/repo#{key}'"),
        )[0]
        .parse::<i64>()
        .unwrap()
    };
    let (holder, last) = (task_of("41"), task_of("43"));

    // A worker's server lists no jam tool, and the daemon refuses one from a worker's run.
    let listed = setup.mcp(
        &worker,
        &[json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" })],
    );
    let names: Vec<_> = listed[0]["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap().to_owned())
        .collect();
    assert!(!names.contains(&"queue_move".to_owned()), "{names:?}");
    let refused = in_pane(
        &setup,
        &worker,
        &[tool_call(
            "queue_move",
            json!({ "task": last, "top": true, "why": "no" }),
        )],
    );
    assert_eq!(
        said(&refused[0]),
        (
            "unknown tool queue_move: only a jam agent's run has it".to_owned(),
            true
        )
    );
    // The jam agent's session is on its command line: a process outside its pane that sends it
    // is refused, and nothing moves.
    let spoofed = setup.mcp_with(
        &jam,
        &["--jam"],
        &[tool_call(
            "queue_move",
            json!({ "task": last, "top": true, "why": "Mine first." }),
        )],
    );
    let (text, error) = said(&spoofed[0]);
    assert!(
        error
            && text.starts_with(&format!(
                "queue_move: the process that sent it is not session {jam}'s run"
            )),
        "{text}"
    );

    let replies = in_pane(
        &setup,
        &jam,
        &[
            tool_call(
                "queue_move",
                json!({ "task": last, "top": true, "why": "It needs little memory." }),
            ),
            tool_call(
                "ask_release",
                json!({ "task": holder, "text": "Task 2 waits for 4 GB." }),
            ),
        ],
    );
    let replies: Vec<_> = replies.iter().map(said).collect();
    assert_eq!(
        replies,
        [
            (
                format!("task {last} moved to the top; a person gets a note"),
                false
            ),
            (
                format!("task {holder} has your message; a person gets a note"),
                false
            ),
        ]
    );
    let notes = query(
        &setup,
        "SELECT data ->> '$.title' FROM inbox WHERE subject = 'notify' ORDER BY seq",
    );
    assert_eq!(
        notes,
        [
            format!("The jam agent moved task {last} to the top"),
            format!("The jam agent asked task {holder} to release its 47.0 GB grant"),
        ]
    );
    let asked = query(
        &setup,
        &format!("SELECT text FROM outbox WHERE task = {holder}"),
    );
    assert!(
        asked.iter().any(
            |text| text.contains("the jam agent, asks you to finish or release")
                && text.contains("> Task 2 waits for 4 GB.")
        ),
        "{asked:?}"
    );

    setup.release("hold-grant");
    setup.release("hold-stop");
    assert!(grant.output().status.success());
}
