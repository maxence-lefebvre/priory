use super::*;

/// Requests a held task with key `cli:<key>` and request `text`, which starts no run.
fn held_request(setup: &Setup, key: &str, text: &str) {
    let factory = setup.dir.join("factory");
    let output = setup.priory(&[
        "request",
        factory.to_str().unwrap(),
        "--workflow",
        "implement",
        "--key",
        key,
        "--hold",
        "related only",
        "--repo",
        "owner/repo",
        text,
    ]);
    assert!(output.status.success(), "{output:?}");
}

#[test]
fn the_relate_tool_records_a_relation_of_the_callers_own_task_only() {
    let mut setup = Setup::new("relate-tool");
    held_request(&setup, "login", "Fix the login page");
    setup.calls(&[json!([
        { "name": "relate", "arguments": { "kind": "builds-on", "task": 1 } },
        { "name": "relate", "arguments": { "kind": "fixes", "task": 2 } },
        { "name": "relate", "arguments": { "kind": "fixes", "task": 1, "from": 1 } },
        wait(json!({ "type": "time", "until": "1 hour" }))
    ])]);
    setup.publish(&requested(42));

    setup.start();

    setup.until("runs", |rows| rows.len() == 1 && rows[0][7] == "asleep");
    let replies = setup.replies();
    assert_eq!(
        reply(&replies[0]),
        ("task 2 builds-on task 1".to_owned(), false)
    );
    assert_eq!(
        reply(&replies[1]),
        ("a task does not relate to itself".to_owned(), true)
    );
    assert!(reply(&replies[2]).1, "{:?}", replies[2]);
    let relations = task_json(&setup, "1")["relations"].clone();
    assert_eq!(relations.as_array().map(Vec::len), Some(1), "{relations}");
    assert_eq!(
        [
            &relations[0]["task"],
            &relations[0]["kind"],
            &relations[0]["other"],
            &relations[0]["by"]
        ],
        [&json!(2), &json!("builds-on"), &json!(1), &json!("agent")]
    );
}

#[test]
fn a_request_that_links_a_pull_request_another_task_merged_fixes_that_task() {
    let setup = asleep_with_a_branch("relate-fixes", serde_json::Value::Null);
    let mut merged = opened_on(7, "priory/1", "main");
    merged.kind = "github.pull_request.closed".to_owned();
    merged.data["merged"] = json!(true);
    merged.data["github_id"] = json!(470);
    setup.publish(&opened_on(7, "priory/1", "main"));
    setup.publish(&merged);
    setup.until("inbox", |rows| rows.len() == 3);
    assert_eq!(task_json(&setup, "1")["stack"][0]["state"], "merged");

    held_request(
        &setup,
        "login-regression",
        "Login broke after https://github.com/owner/repo/pull/7, and https://github.com/owner/repo/pull/8 is unrelated.",
    );

    setup.until("tasks", |rows| rows.len() == 2);
    let relations = task_json(&setup, "2")["relations"].clone();
    assert_eq!(relations.as_array().map(Vec::len), Some(1), "{relations}");
    assert_eq!(
        [
            &relations[0]["task"],
            &relations[0]["kind"],
            &relations[0]["other"],
            &relations[0]["by"]
        ],
        [&json!(2), &json!("fixes"), &json!(1), &json!("priory")]
    );
}

#[test]
fn a_plan_task_waits_for_a_person_after_a_green_grade_then_moves_on_when_approved() {
    let mut setup = intervened("plan-green", GRADED, "plan", "");
    setup.calls(&[json!({ "name": "result", "arguments": {
        "outcome": "green", "summary": "Plan: add a flag"
    } })]);
    setup.publish(&requested(42));

    setup.start();

    let asks = setup.until("asks", |rows| rows.len() == 1);
    assert_eq!(
        [&asks[0][3], &asks[0][4]],
        [
            "plan: approve the plan graded green? Plan: add a flag",
            r#"["approved","rejected"]"#
        ]
    );
    setup.until("tasks", |rows| rows[0][4] == "asleep");
    assert_eq!(setup.rows("tasks")[0][3], "plan");
    let shown = &task_json(&setup, "1")["plan_file"];
    assert_eq!(
        [&shown["ask"], &shown["files"][0]["text"]],
        [&json!(1), &json!("Plan: add a flag")]
    );

    let answered = setup.priory(&["answer", "1", "approved", "--revision", "1"]);

    assert!(answered.status.success(), "{answered:?}");
    setup.until("tasks", |rows| rows[0][3] == "regrade");
}

#[test]
fn a_plan_results_brief_and_verification_reach_the_task_the_approval_ask_and_the_next_prompt() {
    let mut setup = intervened("plan-fields", GRADED, "plan", "");
    setup.calls(&[
        json!({ "name": "result", "arguments": {
            "outcome": "green", "summary": "Plan: add a flag",
            "goal": "A person previews sweep deletions.",
            "testing": "Integration test over the sweep verb.",
            "brief": "Add --dry-run to sweep, so a person can preview deletions.",
            "verification": "cargo test sweep; priory sweep --dry-run lists, deletes nothing."
        } }),
        result("green"),
    ]);
    setup.publish(&requested(42));

    setup.start();

    setup.until("asks", |rows| rows.len() == 1);
    let ask = &asks_json(&setup)["asks"][0];
    let text = ask["text"].as_str().unwrap_or_default();
    assert!(
        text.contains("Goal: A person previews sweep deletions.")
            && text.contains("Testing: Integration test over the sweep verb.")
            && text.contains("Brief: Add --dry-run to sweep")
            && text.contains("Verification: cargo test sweep"),
        "{ask}"
    );
    let task = task_json(&setup, "1");
    assert_eq!(
        [
            &task["plan_goal"],
            &task["plan_testing"],
            &task["plan_brief"],
            &task["verification"]
        ],
        [
            &json!("A person previews sweep deletions."),
            &json!("Integration test over the sweep verb."),
            &json!("Add --dry-run to sweep, so a person can preview deletions."),
            &json!("cargo test sweep; priory sweep --dry-run lists, deletes nothing.")
        ]
    );

    let answered = setup.priory(&["answer", "1", "approved", "--revision", "1"]);

    assert!(answered.status.success(), "{answered:?}");
    setup.until("tasks", |rows| rows[0][3] == "regrade");
    let deadline = Instant::now() + Duration::from_secs(60);
    while setup.typed().len() < 2 {
        assert!(Instant::now() < deadline, "no second prompt");
        std::thread::sleep(Duration::from_millis(50));
    }
    let prompt = &setup.typed()[1];
    assert!(
        prompt.contains("Grade the plan again.\n")
            && prompt
                .contains("\nBrief: Add --dry-run to sweep, so a person can preview deletions.\n")
            && prompt.contains("Prove the change with: cargo test sweep; priory sweep --dry-run"),
        "{prompt}"
    );
}

#[test]
fn a_step_with_brief_false_gets_the_verification_but_not_the_stored_brief() {
    let workflow = GRADED.replace(
        "prompt = \"Grade the plan again.\"\n",
        "prompt = \"Grade the plan again.\"\nbrief = false\n",
    );
    let mut setup = intervened("plan-no-brief-line", &workflow, "plan", "");
    setup.calls(&[
        json!({ "name": "result", "arguments": {
            "outcome": "green", "summary": "Plan: add a flag",
            "brief": "Add --dry-run to sweep.", "verification": "cargo test sweep"
        } }),
        result("green"),
    ]);
    setup.publish(&requested(42));

    setup.start();

    setup.until("asks", |rows| rows.len() == 1);
    let answered = setup.priory(&["answer", "1", "approved", "--revision", "1"]);
    assert!(answered.status.success(), "{answered:?}");
    let deadline = Instant::now() + Duration::from_secs(60);
    while setup.typed().len() < 2 {
        assert!(Instant::now() < deadline, "no second prompt");
        std::thread::sleep(Duration::from_millis(50));
    }
    let prompt = &setup.typed()[1];
    assert!(
        prompt.contains("Prove the change with: cargo test sweep") && !prompt.contains("Brief:"),
        "{prompt}"
    );
}

#[test]
fn a_plan_result_without_a_brief_or_verification_leaves_the_ask_and_next_prompt_as_they_were() {
    let mut setup = intervened("plan-no-fields", GRADED, "plan", "");
    setup.calls(&[
        json!({ "name": "result", "arguments": { "outcome": "green", "summary": "Plan: add a flag" } }),
        result("green"),
    ]);
    setup.publish(&requested(42));

    setup.start();

    setup.until("asks", |rows| rows.len() == 1);
    assert_eq!(
        asks_json(&setup)["asks"][0]["text"],
        serde_json::Value::Null
    );
    let task = task_json(&setup, "1");
    assert_eq!(
        [
            &task["plan_goal"],
            &task["plan_testing"],
            &task["plan_brief"],
            &task["verification"]
        ],
        [&serde_json::Value::Null; 4]
    );
    let answered = setup.priory(&["answer", "1", "approved", "--revision", "1"]);
    assert!(answered.status.success(), "{answered:?}");
    let deadline = Instant::now() + Duration::from_secs(60);
    while setup.typed().len() < 2 {
        assert!(Instant::now() < deadline, "no second prompt");
        std::thread::sleep(Duration::from_millis(50));
    }
    let prompt = &setup.typed()[1];
    assert!(
        !prompt.contains("Prove the change with") && !prompt.contains("Brief:"),
        "{prompt}"
    );
}

#[test]
fn a_hands_off_tasks_ask_reaches_its_lead_whose_answer_wakes_the_task() {
    let mut setup = hands_off("hands-off-ask", WORKFLOW);
    setup.calls(&[ask(), answered("sqlite"), result("passed")]);
    setup.publish(&requested(42));

    setup.start();

    let tasks = setup.until("tasks", |rows| {
        rows.len() == 2 && rows.iter().all(|row| row[4] == "done")
    });
    assert_eq!(tasks[1][1], "priory:ask:1:1");
    let asks = asks_json(&setup);
    assert_eq!(
        [
            &asks["asks"][0]["routed_to"],
            &asks["asks"][0]["answer"],
            &asks["asks"][0]["answered_by"]
        ],
        [&json!("lead"), &json!("sqlite"), &json!("agent:lead")],
        "{asks}"
    );
    let typed = setup.typed();
    assert!(
        typed[1].contains("\"question\":\"Which database?\""),
        "{typed:?}"
    );
    assert!(
        typed[2].starts_with("Answer to ask 1 (revision 1): sqlite\n"),
        "{typed:?}"
    );
}

#[test]
fn a_hands_off_tasks_ask_whose_answer_lets_an_irreversible_step_run_still_reaches_the_person() {
    let mut setup = hands_off("hands-off-irreversible", OPEN_PR);
    setup.calls(&[passed_with_evidence()]);
    setup.publish(&requested(42));

    setup.start();

    setup.until("asks", |rows| rows.len() == 1);
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "asleep")
    });
    assert_eq!(
        asks_json(&setup)["asks"][0].get("routed_to"),
        Some(&json!(null))
    );
    assert_eq!(setup.rows("tasks").len(), 1, "no lead task");
}

#[test]
fn a_hands_off_tasks_command_ask_still_reaches_the_person() {
    let mut setup = hands_off("hands-off-command", STEPS);
    fs::write(
        setup.dir.join("factory/factory.toml"),
        "name = \"demo\"\n\n[asks.targets]\nops = \"ops\"\n",
    )
    .unwrap();
    fs::create_dir_all(setup.dir.join("factory/ops")).unwrap();
    setup.calls(&[command_ask(json!({ "argv": ["./go"], "target": "ops" }))]);
    setup.publish(&requested(42));

    setup.start();

    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "asleep")
    });
    assert_eq!(
        asks_json(&setup)["asks"][0].get("routed_to"),
        Some(&json!(null))
    );
    assert_eq!(setup.rows("tasks").len(), 1, "no lead task");
}

#[test]
fn a_person_who_answers_a_routed_ask_first_drops_its_queued_lead_task() {
    let mut setup = hands_off("hands-off-person-first", STEPS);
    // The lead fits only once more memory is free, so its task stays queued.
    let lead = LEAD.replace(
        "session = \"shared\"\n",
        "session = \"shared\"\nmemory = \"8GB\"\n",
    );
    fs::write(setup.dir.join("factory/agents/lead/agent.md"), lead).unwrap();
    setup.memory(12);
    setup.calls(&[ask()]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| {
        rows.len() == 2 && rows.iter().any(|row| row[0] == "1" && row[4] == "asleep")
    });
    assert_eq!(asks_json(&setup)["asks"][0]["routed_to"], json!("lead"));
    let desk: serde_json::Value =
        serde_json::from_slice(&setup.priory(&["desk", "--json"]).stdout).unwrap();
    let item = &desk["items"][0];
    assert_eq!(
        [&item["kind"], &item["routed_to"]],
        [&json!("ask"), &json!("lead")]
    );
    assert_eq!(desk["next"]["routed_to"], json!("lead"), "{desk}");
    assert!(
        item["what"]
            .as_str()
            .unwrap()
            .starts_with("routed to lead: Which database?"),
        "{item}"
    );

    let answered = setup.priory(&["answer", "1", "sqlite", "--revision", "1"]);

    assert!(answered.status.success(), "{answered:?}");
    let tasks = setup.rows("tasks");
    assert_eq!(
        [&tasks[1][4], &tasks[1][7]],
        ["dropped", "ask 1 was answered first"]
    );
    assert_eq!(asks_json(&setup)["asks"][0]["answered_by"], json!("cli"));
}

#[test]
fn a_routed_step_ask_that_changes_while_it_waits_returns_to_the_person_and_drops_its_lead() {
    let mut setup = hands_off("hands-off-told", IMPLEMENT_THEN_APPROVE);
    // The lead fits only once more memory is free, so its task stays queued.
    let lead = LEAD.replace(
        "session = \"shared\"\n",
        "session = \"shared\"\nmemory = \"8GB\"\n",
    );
    fs::write(setup.dir.join("factory/agents/lead/agent.md"), lead).unwrap();
    setup.memory(12);
    setup.calls(&[result("passed")]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| {
        rows.len() == 2 && rows.iter().any(|row| row[0] == "1" && row[4] == "asleep")
    });
    assert_eq!(asks_json(&setup)["asks"][0]["routed_to"], json!("lead"));

    let said = setup.priory(&["say", "1", "Use the v2 API."]);

    assert!(said.status.success(), "{said:?}");
    let ask = &asks_json(&setup)["asks"][0];
    assert_eq!(
        [&ask["state"], &ask["routed_to"], &ask["revision"]],
        [&json!("open"), &json!(null), &json!(2)],
        "{ask}"
    );
    let tasks = setup.rows("tasks");
    assert_eq!(
        [&tasks[1][4], &tasks[1][7]],
        ["dropped", "ask 1 changed while it waited"]
    );
    let answered = setup.priory(&["answer", "1", "approved", "--revision", "2"]);
    assert!(answered.status.success(), "{answered:?}");
    setup.until("tasks", |rows| rows[0][4] == "done");
}

#[test]
fn a_comment_on_its_issue_does_not_wake_a_plan_task_waiting_for_its_approval() {
    let mut setup = intervened("plan-comment", GRADED, "plan", "");
    setup.calls(&[result("green")]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "asleep")
    });

    setup.publish(&issue_commented(901));

    setup.until("inbox", |rows| {
        rows.iter().any(|row| row[1] == "github.issues.comment")
    });
    std::thread::sleep(Duration::from_millis(1500));
    let tasks = setup.rows("tasks");
    assert_eq!([&tasks[0][3], &tasks[0][4]], ["plan", "asleep"]);
    assert_eq!(setup.rows("runs").len(), 1);
}

#[test]
fn a_hands_off_tasks_ask_that_approves_an_irreversible_step_reaches_the_person_even_before_another_human_step()
 {
    let workflow = OPEN_PR.replace(
        "next = { open = \"open-pr\", stop = \"stop\" }",
        "next = { open = \"confirm\", stop = \"stop\" }",
    ) + r#"
[[steps]]
id = "confirm"
decides = "human"
effect = "none"
options = ["go", "stop"]
next = { go = "open-pr", stop = "stop" }
"#;
    let mut setup = hands_off("hands-off-approves", &workflow);
    setup.calls(&[passed_with_evidence()]);
    setup.publish(&requested(42));

    setup.start();

    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "asleep")
    });
    assert_eq!(
        asks_json(&setup)["asks"][0].get("routed_to"),
        Some(&json!(null))
    );
    assert_eq!(setup.rows("tasks").len(), 1, "no lead task");
}

#[test]
fn a_routed_ask_whose_lead_skips_returns_to_the_person_as_a_new_revision() {
    let mut setup = hands_off("hands-off-skipped", WORKFLOW);
    setup.calls(&[
        ask(),
        json!({ "name": "result", "arguments": { "outcome": "skipped", "summary": "Not mine." } }),
    ]);
    setup.publish(&requested(42));

    setup.start();

    setup.until("tasks", |rows| rows.len() == 2 && rows[1][4] == "done");
    let ask = &asks_json(&setup)["asks"][0];
    assert_eq!(
        [&ask["state"], &ask["routed_to"], &ask["revision"]],
        [&json!("open"), &json!(null), &json!(2)],
        "{ask}"
    );
    assert_eq!(
        ask["question"],
        "Which database? (lead did not answer: its task is done)"
    );
    assert_eq!(setup.rows("tasks")[0][4], "asleep");
}

#[test]
fn a_lead_task_that_blocks_is_dropped_as_its_ask_returns_to_the_person() {
    let mut setup = hands_off("hands-off-blocked", WORKFLOW);
    setup.hold("undecided");
    setup.calls(&[
        ask(),
        json!({ "name": "Bash", "arguments": { "command": "rm -rf /" } }),
    ]);
    setup.publish(&requested(42));

    setup.start();

    // A queued task lists first, so the lead, task 2, is found by its id.
    let lead = |rows: &[Vec<String>]| rows.iter().find(|row| row[0] == "2").cloned();
    let tasks = setup.until("tasks", |rows| {
        lead(rows).is_some_and(|row| !["queued", "ready", "running"].contains(&row[4].as_str()))
    });
    assert_eq!(lead(&tasks).unwrap()[4], "dropped", "{tasks:?}");
    let ask = &asks_json(&setup)["asks"][0];
    assert_eq!(
        [&ask["state"], &ask["routed_to"], &ask["revision"]],
        [&json!("open"), &json!(null), &json!(2)],
        "{ask}"
    );
    let resumed = setup.priory(&["resume", "2"]);
    assert!(!resumed.status.success(), "{resumed:?}");
}

#[test]
fn a_routed_ask_whose_lead_can_never_fit_returns_to_the_person() {
    let mut setup = hands_off("hands-off-never-fits", WORKFLOW);
    let lead = LEAD.replace(
        "session = \"shared\"\n",
        "session = \"shared\"\nmemory = \"1000GB\"\n",
    );
    fs::write(setup.dir.join("factory/agents/lead/agent.md"), lead).unwrap();
    setup.calls(&[ask()]);
    setup.publish(&requested(42));

    setup.start();

    setup.until("tasks", |rows| rows.len() == 2 && rows[1][4] == "dropped");
    let ask = &asks_json(&setup)["asks"][0];
    assert_eq!(
        [&ask["state"], &ask["routed_to"], &ask["revision"]],
        [&json!("open"), &json!(null), &json!(2)],
        "{ask}"
    );
    assert_eq!(
        ask["question"],
        "Which database? (lead did not answer: its task is dropped)"
    );
}

#[test]
fn a_leads_answer_outside_the_asks_options_is_refused() {
    let mut setup = hands_off("hands-off-off-option", WORKFLOW);
    setup.calls(&[
        ask(),
        json!([answered("mysql"), answered("sqlite")]),
        result("passed"),
    ]);
    setup.publish(&requested(42));

    setup.start();

    setup.until("tasks", |rows| {
        rows.len() == 2 && rows.iter().all(|row| row[4] == "done")
    });
    let refused = setup
        .replies()
        .into_iter()
        .map(|line| reply(&line))
        .find(|(_, error)| *error)
        .expect("one refused call");
    assert_eq!(refused.0, "ask 1 takes one of: sqlite, postgres");
    assert_eq!(asks_json(&setup)["asks"][0]["answer"], json!("sqlite"));
}

#[test]
fn a_leads_answer_that_says_a_person_did_something_is_refused() {
    let mut setup = hands_off("hands-off-act", WORKFLOW);
    let act = json!({ "name": "ask", "arguments": {
        "question": "Which database?",
        "options": ["I moved the data to sqlite", "postgres"],
        "recommendation": "postgres: it scales",
        "tradeoff": "postgres scales, sqlite needs no server",
        "rationale": "I cannot tell how large the data grows",
    } });
    setup.calls(&[
        act,
        json!([answered("I moved the data to sqlite"), answered("postgres")]),
        result("passed"),
    ]);
    setup.publish(&requested(42));

    setup.start();

    setup.until("tasks", |rows| {
        rows.len() == 2 && rows.iter().all(|row| row[4] == "done")
    });
    let refused = setup
        .replies()
        .into_iter()
        .map(|line| reply(&line))
        .find(|(_, error)| *error)
        .expect("one refused call");
    assert_eq!(
        refused.0,
        "ask 1 waits for a person: the answer \"I moved the data to sqlite\" says a person did something. End with skipped"
    );
    assert_eq!(asks_json(&setup)["asks"][0]["answer"], json!("postgres"));
}

#[test]
fn a_request_that_links_a_pull_request_a_waiting_task_saw_merged_fixes_that_task() {
    let mut setup = Setup::new("relate-fixes-wait");
    setup.calls(&[wait(on_pull_7("pull_request"))]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("runs", |rows| rows.len() == 1 && rows[0][7] == "asleep");
    setup.publish(&closed());
    setup.until("inbox", |rows| rows.len() == 2);

    held_request(
        &setup,
        "login-regression",
        "Login broke after https://github.com/owner/repo/pull/7.",
    );

    setup.until("tasks", |rows| rows.len() == 2);
    let relations = task_json(&setup, "2")["relations"].clone();
    assert_eq!(
        [
            &relations[0]["task"],
            &relations[0]["kind"],
            &relations[0]["other"]
        ],
        [&json!(2), &json!("fixes"), &json!(1)],
        "{relations}"
    );
}

#[test]
fn a_request_whose_source_text_is_not_a_string_still_creates_its_task() {
    let setup = Setup::new("relate-number-text");
    let source = Message::new(
        "priory.task.requested.cli",
        json!({ "text": 42, "person": null, "time": "2026-11-21T09:00:00Z", "repo": "owner/repo" }),
    )
    .subject("cli:numbers");
    let task = Message::new(
        "factory.task.requested",
        json!({
            "workflow": "implement",
            "key": "cli:numbers",
            "band": null,
            "lane": null,
            "trigger": "cli",
            "source": source.id.to_string(),
            "repo": "owner/repo"
        }),
    )
    .subject("cli:numbers");
    setup.publish(&source);
    setup.publish(&task);

    let factory = setup.dir.join("factory");
    let once = setup.priory(&["daemon", factory.to_str().unwrap(), "--once"]);

    assert!(once.status.success(), "{once:?}");
    assert_eq!(setup.rows("tasks").len(), 1);
}

#[test]
fn a_todo_ranks_with_the_info_items_oldest_first_until_it_is_done() {
    let mut setup = Setup::new("todos");
    setup.start();
    listening(&setup);
    let posted = setup.priory(&["post", "ci", "the nightly build is red"]);
    let asked = setup.priory(&[
        "ask",
        "cache.ship",
        r#"{"title": "Ship the cache?", "options": ["ship", "wait"]}"#,
    ]);

    let added = setup.priory(&[
        "todo",
        "add",
        "Renew the TLS cert",
        "--band",
        "today",
        "--due",
        "2026-12-01T09:00:00Z",
    ]);
    let desk_json = |setup: &Setup| -> serde_json::Value {
        serde_json::from_slice(&setup.priory(&["desk", "--json"]).stdout).unwrap()
    };
    let desk = desk_json(&setup);
    let listed = setup.priory(&["todo", "list", "--json"]);
    let done = setup.priory(&["todo", "done", "1"]);
    let after = desk_json(&setup);
    let again = setup.priory(&["todo", "done", "1"]);

    assert!(posted.status.success() && asked.status.success());
    assert!(added.status.success(), "{added:?}");
    assert_eq!(String::from_utf8_lossy(&added.stdout), "1\n");
    let kinds: Vec<&str> = desk["ranked"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["ask", "report", "todo"], "{desk}");
    assert_eq!(
        desk["ranked"][2]["what"], "Renew the TLS cert, due 2026-12-01T09:00:00Z",
        "{desk}"
    );
    assert_eq!(desk["ranked"][2]["why"], "a to-do of yours", "{desk}");
    let listed: serde_json::Value = serde_json::from_slice(&listed.stdout).unwrap();
    assert_eq!(
        [
            &listed[0]["id"],
            &listed[0]["text"],
            &listed[0]["band"],
            &listed[0]["due"],
            &listed[0]["done"]
        ],
        [
            &json!(1),
            &json!("Renew the TLS cert"),
            &json!("today"),
            &json!("2026-12-01T09:00:00Z"),
            &json!(null)
        ]
    );
    assert!(done.status.success(), "{done:?}");
    assert!(
        after["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|item| item["kind"] != "todo"),
        "{after}"
    );
    assert!(!again.status.success(), "{again:?}");
    assert_eq!(
        String::from_utf8_lossy(&again.stderr),
        "priory todo: to-do 1 is already done\n"
    );
}
