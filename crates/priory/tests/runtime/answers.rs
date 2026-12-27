use super::*;

#[test]
fn an_answer_to_a_stale_revision_or_a_second_answer_is_refused() {
    let mut setup = Setup::with_workflow("stale", STEPS);
    setup.calls(&[ask()]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "asleep")
    });

    let asks = setup.priory(&["asks", "--json"]);
    let asks: serde_json::Value = serde_json::from_slice(&asks.stdout).unwrap();
    assert_eq!(
        asks["asks"][0]["dismissable"], true,
        "an agent's ask can be dismissed"
    );
    assert!(takes_text(&setup, 1));
    let stale = setup.priory(&["answer", "1", "sqlite", "--revision", "2"]);
    let first = setup.priory(&["answer", "1", " SQLite ", "--revision", "1"]);
    let second = setup.priory(&["answer", "1", "postgres", "--revision", "1"]);

    assert!(!stale.status.success());
    assert_eq!(
        String::from_utf8_lossy(&stale.stderr),
        "priory answer: ask 1 is at revision 1, not 2\n"
    );
    assert!(first.status.success(), "{first:?}");
    assert!(!second.status.success());
    assert_eq!(
        String::from_utf8_lossy(&second.stderr),
        "priory answer: ask 1 is already answered: sqlite\n"
    );
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    assert_eq!(
        setup.typed()[1],
        "Answer to ask 1 (revision 1): sqlite\nEnd this step by calling the result tool of the priory MCP server with one of these outcomes: hopeless, ready, unsure.\n"
    );
}

#[test]
fn a_written_answer_on_a_human_step_sends_the_task_back_to_the_model_step_before_it() {
    let mut setup = Setup::with_workflow("written", STEPS);
    setup.calls(&[result("unsure")]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "asleep")
    });
    setup.calls(&[result("unsure")]);
    assert!(takes_text(&setup, 1));
    // The plan run's result would move the task on to approve before its step is read.
    setup.hold("hold-call");

    let answered = setup.priory(&["answer", "1", "split the migration out", "--revision", "1"]);

    assert!(answered.status.success(), "{answered:?}");
    assert_eq!(
        String::from_utf8_lossy(&answered.stdout),
        "ask 1 answered: back to step plan\n"
    );
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    let typed = setup.typed();
    assert!(
        typed[1].contains("A person answered step approve in writing: split the migration out\n"),
        "{typed:?}"
    );
    let task = setup.priory(&["task", "1", "--json"]);
    let task: serde_json::Value = serde_json::from_slice(&task.stdout).unwrap();
    assert_eq!(task["step"], "plan");
    setup.release("hold-call");
    let asks = setup.priory(&["asks", "--all", "--json"]);
    let asks: serde_json::Value = serde_json::from_slice(&asks.stdout).unwrap();
    assert_eq!(asks["asks"][0]["answer"], "split the migration out");
    assert_eq!(asks["asks"][0]["dismissable"], false);
    assert!(
        !takes_text(&setup, 1),
        "an answered ask takes no more text, though it took text while open"
    );
    let mut written = traced(&setup, "factory.step.ended");
    written.retain(|event| event["data"]["outcome"] == "written");
    assert_eq!(written.len(), 1, "{written:?}");
    assert_eq!(written[0]["data"]["step"], "approve");
    assert_eq!(written[0]["data"]["decider"], "human");
    setup.until("asks", |rows| rows.iter().any(|row| row[0] == "2"));
    assert_eq!(debate::until_state(&setup, "asleep")[3], "approve");
}

#[test]
fn an_option_typed_on_a_human_step_in_any_case_still_follows_its_next_edge() {
    let mut setup = Setup::with_workflow("written-option", STEPS);
    setup.calls(&[result("unsure")]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "asleep")
    });

    let answered = setup.priory(&["answer", "1", " Approved ", "--revision", "1"]);

    assert!(answered.status.success(), "{answered:?}");
    assert_eq!(asks_json(&setup)["asks"][0]["answer"], "approved");
    let task = setup.priory(&["task", "1", "--json"]);
    let task: serde_json::Value = serde_json::from_slice(&task.stdout).unwrap();
    assert_eq!(task["step"], "implement");
}

#[test]
fn a_written_answer_on_a_human_step_with_no_model_step_before_it_is_refused() {
    let workflow = STEPS
        .replace("start = \"plan\"", "start = \"approve\"")
        .replace("approved = \"implement\"", "approved = \"plan\"");
    let mut setup = Setup::with_workflow("written-first", &workflow);
    setup.publish(&requested(42));
    setup.start();
    setup.until("asks", |rows| rows.len() == 1);
    assert!(
        !takes_text(&setup, 1),
        "a human-only step reads no written answer"
    );

    let answered = setup.priory(&["answer", "1", "sure", "--revision", "1"]);

    assert!(!answered.status.success());
    assert_eq!(
        String::from_utf8_lossy(&answered.stderr),
        "priory answer: ask 1 takes one of: approved, rejected; no earlier model step reads a written answer\n"
    );
    assert_eq!(setup.rows("asks").len(), 1, "the ask stays open");
}

#[test]
fn a_blank_or_mistyped_answer_on_a_human_step_is_refused_and_the_ask_stays_open() {
    let mut setup = Setup::with_workflow("written-mistyped", STEPS);
    setup.calls(&[result("unsure")]);
    setup.publish(&requested(42));
    setup.start();
    debate::until_state(&setup, "asleep");

    for blank in ["", " \n\t"] {
        assert_eq!(
            refused_answer(&setup, blank),
            "priory answer: ask 1 takes no blank answer\n"
        );
    }
    for mistyped in ["aproved", "approved:"] {
        assert_eq!(
            refused_answer(&setup, mistyped),
            "priory answer: ask 1 takes one of: approved, rejected; did you mean approved?\n"
        );
    }
    assert_eq!(
        refused_answer(&setup, &"a ".repeat(10_000)),
        "priory answer: ask 1 takes an answer of at most 16384 bytes, not 20000\n"
    );
    let refused = &asks_json(&setup)["asks"][0]["refused"];
    assert_eq!(
        refused.as_array().unwrap().last().unwrap()["answer"],
        "a ".repeat(100)
    );
    let tasks = setup.rows("tasks");
    assert_eq!([&tasks[0][3], &tasks[0][4]], ["approve", "asleep"]);
    assert_eq!(asks_json(&setup)["asks"][0]["state"], "open");
}

#[test]
fn an_answer_of_exactly_the_size_limit_is_taken() {
    let mut setup = Setup::with_workflow("written-at-limit", STEPS);
    setup.calls(&[result("unsure")]);
    setup.publish(&requested(42));
    setup.start();
    debate::until_state(&setup, "asleep");

    let text = "a".repeat(16_384);
    let answered = setup.priory(&["answer", "1", &text, "--revision", "1"]);

    assert!(answered.status.success(), "{:?}", answered.stderr);
    assert_eq!(asks_json(&setup)["asks"][0]["answer"], text);
}

#[test]
fn a_blank_answer_on_an_agents_ask_is_refused() {
    let mut setup = Setup::with_workflow("blank-agent", STEPS);
    setup.calls(&[ask()]);
    setup.publish(&requested(42));
    setup.start();
    debate::until_state(&setup, "asleep");

    assert_eq!(
        refused_answer(&setup, "  "),
        "priory answer: ask 1 takes no blank answer\n"
    );
    assert_eq!(asks_json(&setup)["asks"][0]["state"], "open");
}

#[test]
fn a_written_answer_on_a_plan_approval_sends_the_task_back_to_its_grading_step() {
    let mut setup = intervened("redirect-plan", GRADED, "plan", "");
    setup.calls(&[result("green")]);
    setup.publish(&requested(42));
    setup.start();
    debate::until_state(&setup, "asleep");
    setup.calls(&[result("green")]);
    assert!(takes_text(&setup, 1));

    let answered = setup.priory(&[
        "answer",
        "1",
        "film a way to reproduce first.",
        "--revision",
        "1",
    ]);

    assert_eq!(
        String::from_utf8_lossy(&answered.stdout),
        "ask 1 answered: back to step plan\n",
        "{answered:?}"
    );
    setup.until("asks", |rows| rows.iter().any(|row| row[0] == "2"));
    assert!(
        setup.typed()[1].starts_with(
            "A person answered your plan with an instruction instead of approving it: film a way \
             to reproduce first. Revise your plan or your result to follow it, then end the step \
             again.\n"
        ),
        "{:?}",
        setup.typed()
    );
    let tasks = debate::until_state(&setup, "asleep");
    assert_eq!(tasks[3], "plan");
    let asks = asks_json(&setup);
    let ask = |id: i64| {
        asks["asks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|ask| ask["id"] == id)
            .unwrap()
            .clone()
    };
    assert_eq!(ask(1)["answer"], "film a way to reproduce first.");
    assert_eq!(ask(1)["answered_by"], "cli");
    assert_eq!(ask(1)["redirected"], true);
    assert_eq!(ask(2)["state"], "open");
    assert_eq!(
        ask(2)["options"],
        serde_json::json!(["approved", "rejected"])
    );
    assert_eq!(ask(2)["redirected"], false);
    let mut redirected = traced(&setup, "factory.step.ended");
    redirected.retain(|event| event["data"]["outcome"] == "redirected");
    assert_eq!(redirected.len(), 1, "{redirected:?}");
    assert_eq!(redirected[0]["data"]["step"], "plan");
    assert_eq!(redirected[0]["data"]["decider"], "human");
}

#[test]
fn a_plan_approvals_options_ignore_case_and_space_and_a_typo_is_still_refused() {
    let mut setup = intervened("plan-options", GRADED, "plan", "");
    setup.calls(&[result("green")]);
    setup.publish(&requested(42));
    setup.start();
    debate::until_state(&setup, "asleep");

    assert_eq!(
        refused_answer(&setup, "aproved"),
        "priory answer: ask 1 takes one of: approved, rejected; did you mean approved?\n"
    );
    let rejected = setup.priory(&["answer", "1", " Rejected ", "--revision", "1"]);

    assert!(rejected.status.success(), "{rejected:?}");
    setup.until("tasks", |rows| rows[0][4] == "dropped");
    assert_eq!(asks_json(&setup)["asks"][0]["answer"], "rejected");
    assert_eq!(asks_json(&setup)["asks"][0]["redirected"], false);
}

#[test]
fn an_approved_plan_moves_the_task_by_its_grade() {
    let mut setup = intervened("plan-approved", GRADED, "plan", "");
    setup.calls(&[result("green")]);
    setup.publish(&requested(42));
    setup.start();
    debate::until_state(&setup, "asleep");

    let answered = setup.priory(&["answer", "1", "approved", "--revision", "1"]);

    assert!(answered.status.success(), "{answered:?}");
    setup.until("tasks", |rows| rows[0][3] == "regrade");
}

#[test]
fn a_written_answer_after_an_irreversible_step_goes_back_before_its_approval() {
    let polish = APPROVE_THEN_SHIP
        .find("[[steps]]\nid = \"polish\"")
        .unwrap();
    let ship = APPROVE_THEN_SHIP.find("[[steps]]\nid = \"ship\"").unwrap();
    let direct = format!(
        "{}{}",
        &APPROVE_THEN_SHIP[..polish],
        &APPROVE_THEN_SHIP[ship..]
    )
    .replace("open = \"polish\"", "open = \"ship\"");
    let setup = shipped("written-announced", &direct, &[passed_with_evidence()]);
    setup.calls(&[passed_with_evidence()]);

    let answered = setup.priory(&["answer", "2", "fix the typo first", "--revision", "1"]);

    assert_eq!(
        String::from_utf8_lossy(&answered.stdout),
        "ask 2 answered: back to step implement\n",
        "{answered:?}"
    );
    setup.until("tasks", |rows| rows[0][3] == "approve-pr");
    assert_eq!(ships(&setup), 1);
}

/// Waits until the approval of ask 1 is asked again at `revision`, which `ship` waits for.
fn reasked(setup: &Setup, revision: &str) {
    setup.until("asks", |rows| {
        rows.iter().any(|row| row[0] == "1" && row[2] == revision)
    });
    let task = debate::until_state(setup, "asleep");
    assert_eq!(task[3], "approve-pr");
}

#[test]
fn a_written_answer_voids_the_approval_so_the_approved_step_asks_again() {
    let setup = shipped(
        "written-shipped",
        APPROVE_THEN_SHIP,
        &[passed_with_evidence(), passed_with_evidence()],
    );
    setup.gone("priory-1");
    setup.calls(&[passed_with_evidence()]);

    let answered = setup.priory(&["answer", "2", "fix the typo first", "--revision", "1"]);

    assert_eq!(
        String::from_utf8_lossy(&answered.stdout),
        "ask 2 answered: back to step polish\n",
        "{answered:?}"
    );
    reasked(&setup, "2");
    assert_eq!(ships(&setup), 1);
    let asks = asks_json(&setup);
    let question = asks["asks"][0]["question"].as_str().unwrap();
    assert!(
        question.ends_with("asked again: a person wrote an answer since this was answered, or the branch had no commit then"),
        "{question}"
    );
    let outbox = setup.rows("outbox");
    assert!(
        outbox.iter().all(|row| row[3] != "queued"),
        "the step's prompt is taken back: {outbox:?}"
    );
    let trace = setup.priory(&["trace"]);
    assert!(trace.status.success(), "{trace:?}");

    setup.gone("priory-1");
    setup.calls(&[passed_with_evidence()]);
    let written = setup.priory(&["answer", "1", "and the changelog", "--revision", "2"]);
    assert_eq!(
        String::from_utf8_lossy(&written.stdout),
        "ask 1 answered: back to step polish\n",
        "{written:?}"
    );
    reasked(&setup, "3");
    assert_eq!(ships(&setup), 1);

    setup.calls(&[passed_with_evidence(), passed_with_evidence()]);
    let approved = setup.priory(&["answer", "1", "open", "--revision", "3"]);
    assert!(approved.status.success(), "{approved:?}");
    setup.until("runs", |rows| {
        rows.iter().filter(|run| run[2] == "ship").count() == 2
    });
}

#[test]
fn a_written_answer_voids_an_approval_a_person_s_edge_leads_to() {
    let workflow = APPROVE_THEN_SHIP.replace(
        "next = { passed = \"ship\" }",
        "next = { passed = \"ship\" }\nby = { passed = \"human\" }",
    );
    let setup = shipped(
        "written-by-human",
        &workflow,
        &[passed_with_evidence(), passed_with_evidence()],
    );
    setup.gone("priory-1");
    setup.calls(&[passed_with_evidence()]);

    let answered = setup.priory(&["answer", "2", "fix the typo first", "--revision", "1"]);

    assert!(answered.status.success(), "{answered:?}");
    reasked(&setup, "2");
    assert_eq!(ships(&setup), 1);
}

#[test]
fn a_written_answer_voids_an_approval_past_a_human_step_that_approves_nothing() {
    let workflow = APPROVE_THEN_SHIP.replace(
        "next = { passed = \"ship\" }",
        r#"next = { passed = "check" }

[[steps]]
id = "check"
decides = "human"
effect = "none"
options = ["go", "halt"]
next = { go = "ship", halt = "stop" }"#,
    );
    let setup = shipped("written-checked", &workflow, &[passed_with_evidence()]);
    setup.gone("priory-1");
    setup.calls(&[passed_with_evidence()]);
    let answered = setup.priory(&["answer", "2", "go", "--revision", "1"]);
    assert!(answered.status.success(), "{answered:?}");
    setup.until("asks", |rows| rows.iter().any(|row| row[0] == "3"));
    debate::until_state(&setup, "asleep");
    setup.gone("priory-1");
    setup.calls(&[passed_with_evidence()]);

    let answered = setup.priory(&["answer", "3", "fix the typo first", "--revision", "1"]);
    assert!(answered.status.success(), "{answered:?}");
    setup.until("asks", |rows| rows.iter().any(|row| row[0] == "4"));
    let answered = setup.priory(&["answer", "4", "go", "--revision", "1"]);

    assert!(answered.status.success(), "{answered:?}");
    reasked(&setup, "2");
    assert_eq!(ships(&setup), 1);
}

#[test]
fn an_edit_after_a_written_answer_cannot_reach_a_step_on_its_old_approval() {
    let ships_first =
        then_confirm(&APPROVE_THEN_SHIP.replace("open = \"polish\"", "open = \"ship\""))
            .replace(
                "next = { passed = \"ship\" }",
                "next = { passed = \"confirm\" }",
            )
            .replace("undo = \"stop\"", "undo = \"polish\"");
    let setup = asked_to_open("written-edited", &ships_first);
    for (ask, option) in [("1", "open"), ("2", "undo")] {
        setup.calls(&[passed_with_evidence()]);
        let answered = setup.priory(&["answer", ask, option, "--revision", "1"]);
        assert!(answered.status.success(), "{answered:?}");
        let next = (ask.parse::<u32>().unwrap() + 1).to_string();
        setup.until("asks", |rows| rows.iter().any(|row| row[0] == next));
        debate::until_state(&setup, "asleep");
        setup.gone("priory-1");
    }
    setup.calls(&[passed_with_evidence()]);
    setup.hold("hold-stop");
    let answered = setup.priory(&["answer", "3", "fix the typo first", "--revision", "1"]);
    assert!(answered.status.success(), "{answered:?}");
    let edited = ships_first.replace(
        "effect = \"reversible\"\nnext = { passed = \"confirm\" }",
        "effect = \"reversible\"\nnext = { passed = \"ship\" }",
    );
    assert_ne!(edited, ships_first);

    write_atomic(&setup.dir.join("factory/workflows/implement.toml"), &edited);
    until_record(&setup, "factory.config.reloaded");
    setup.release("hold-stop");

    reasked(&setup, "2");
    assert_eq!(ships(&setup), 1);
}

#[test]
fn a_written_answer_voids_both_approvals_one_answer_gave() {
    let workflow = APPROVE_THEN_SHIP
        .replace(
            "approves = [\"ship\"]",
            "approves = [\"ship\", \"announce\"]",
        )
        .replace(
            "effect = \"irreversible\"\nnext = { passed = \"done\" }",
            "effect = \"irreversible\"\nnext = { passed = \"announce\" }",
        )
        + r#"
[[steps]]
id = "announce"
decides = "model"
agent = "implementer"
prompt = "Announce it."
effect = "irreversible"
next = { passed = "done" }
"#;
    let setup = shipped(
        "written-two",
        &workflow,
        &[
            passed_with_evidence(),
            passed_with_evidence(),
            passed_with_evidence(),
        ],
    );
    setup.gone("priory-1");
    setup.calls(&[passed_with_evidence()]);

    let answered = setup.priory(&["answer", "2", "fix the typo first", "--revision", "1"]);

    assert!(answered.status.success(), "{answered:?}");
    reasked(&setup, "2");
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    let voided: i64 = db
        .query_row(
            "SELECT count(*) FROM approvals WHERE commit_sha IS NULL",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(voided, 2);
    setup.gone("priory-1");
    setup.calls(&[
        passed_with_evidence(),
        passed_with_evidence(),
        passed_with_evidence(),
    ]);
    let approved = setup.priory(&["answer", "1", "open", "--revision", "2"]);
    assert!(approved.status.success(), "{approved:?}");
    setup.until("runs", |rows| {
        rows.iter().filter(|run| run[2] == "announce").count() == 2
    });
    assert_eq!(ships(&setup), 2);
}

#[test]
fn text_on_a_hold_s_ask_voids_the_approval_of_the_held_step() {
    let setup = asked_to_open("hold-approved", APPROVE_THEN_SHIP);
    setup.calls(&[passed_with_evidence()]);
    setup.hold("hold-stop");
    let answered = setup.priory(&["answer", "1", "open", "--revision", "1"]);
    assert!(answered.status.success(), "{answered:?}");
    setup.replied(2);
    setup.memory(0);
    std::thread::sleep(Duration::from_millis(2100));
    setup.release("hold-stop");
    setup.until("tasks", |rows| {
        rows[0][3] == "ship" && rows[0][4] == "ready"
    });
    person(
        &setup,
        "hold",
        &[
            "1",
            "--reason",
            "b",
            "--merge",
            "owner/repo#7",
            "--if-closed",
            "ask",
        ],
    );
    setup.publish(&closed_7(false, 400));
    setup.until("asks", |rows| rows.iter().any(|row| row[0] == "2"));
    assert!(takes_text(&setup, 2));
    person(
        &setup,
        "answer",
        &["2", "use the new schema", "--revision", "1"],
    );

    person(&setup, "answer", &["2", "release", "--revision", "1"]);
    setup.memory(60);

    reasked(&setup, "2");
    assert_eq!(ships(&setup), 0);
    let queued: Vec<String> = setup
        .rows("outbox")
        .into_iter()
        .filter(|row| row[3] == "queued")
        .map(|row| row[4].clone())
        .collect();
    assert_eq!(queued, ["A person wrote on ask 2: use the new schema"]);
}

#[test]
fn text_near_a_short_option_is_a_written_answer() {
    for (option, text) in [("no", "now"), ("go", "No: use X")] {
        let workflow = STEPS
            .replace("\"approved\"", &format!("\"{option}\""))
            .replace("approved =", &format!("{option} ="));
        let mut setup = Setup::with_workflow(&format!("written-short-{option}"), &workflow);
        setup.calls(&[result("unsure")]);
        setup.publish(&requested(42));
        setup.start();
        debate::until_state(&setup, "asleep");

        let answered = setup.priory(&["answer", "1", text, "--revision", "1"]);

        assert_eq!(
            String::from_utf8_lossy(&answered.stdout),
            "ask 1 answered: back to step plan\n",
            "{answered:?}"
        );
    }
}

#[test]
fn an_option_that_holds_a_colon_matches_in_another_case() {
    let workflow = STEPS
        .replace("\"approved\"", "\"ship: now\"")
        .replace("approved =", "\"ship: now\" =");
    let mut setup = Setup::with_workflow("written-colon", &workflow);
    setup.calls(&[result("unsure")]);
    setup.publish(&requested(42));
    setup.start();
    debate::until_state(&setup, "asleep");

    let answered = setup.priory(&["answer", "1", "Ship: Now", "--revision", "1"]);

    assert!(answered.status.success(), "{answered:?}");
    assert_eq!(asks_json(&setup)["asks"][0]["answer"], "ship: now");
    setup.until("tasks", |rows| rows[0][3] == "implement");
}

#[test]
fn a_written_answer_never_goes_back_to_a_step_of_an_earlier_generation() {
    let mut setup = Setup::with_workflow("written-revived", STEPS);
    setup.calls(&[result("hopeless")]);
    setup.publish(&requested(42));
    setup.start();
    debate::until_state(&setup, "dropped");
    setup.gone("priory-1");
    let revived = setup.priory(&["revive", "1", "--step", "approve"]);
    assert!(revived.status.success(), "{revived:?}");
    setup.until("asks", |rows| rows.len() == 1);
    assert!(
        !takes_text(&setup, 1),
        "a human-only step reads no written answer"
    );

    assert_eq!(
        refused_answer(&setup, "split the migration out"),
        "priory answer: ask 1 takes one of: approved, rejected; no earlier model step reads a written answer\n"
    );
}

#[test]
fn a_note_after_a_step_ask_s_option_reaches_the_next_step_s_prompt() {
    let workflow = STEPS
        .replace("start = \"plan\"", "start = \"approve\"")
        .replace("approved = \"implement\"", "approved = \"plan\"");
    let mut setup = Setup::with_workflow("step-note", &workflow);
    setup.publish(&requested(42));
    setup.start();
    setup.until("asks", |rows| rows.len() == 1);

    let answered = setup.priory(&[
        "answer",
        "1",
        "approved: skip the migration",
        "--revision",
        "1",
    ]);

    assert!(answered.status.success(), "{answered:?}");
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);
    let typed = setup.typed();
    assert!(typed[0].starts_with("Plan the change.\n"), "{typed:?}");
    assert!(
        typed[0].contains(
            "\nA person answered approved on step approve, with a note: skip the migration\n"
        ),
        "{typed:?}"
    );
}

#[test]
fn a_note_after_a_step_ask_s_option_that_stops_the_task_is_its_reason() {
    let workflow = STEPS
        .replace("start = \"plan\"", "start = \"approve\"")
        .replace("approved = \"implement\"", "approved = \"plan\"");
    let mut setup = Setup::with_workflow("step-note-stop", &workflow);
    setup.publish(&requested(42));
    setup.start();
    setup.until("asks", |rows| rows.len() == 1);

    let answered = setup.priory(&["answer", "1", "rejected: too big", "--revision", "1"]);

    assert!(answered.status.success(), "{answered:?}");
    let task = setup.priory(&["task", "1", "--json"]);
    let task: serde_json::Value = serde_json::from_slice(&task.stdout).unwrap();
    assert_eq!(task["state"], "dropped");
    assert_eq!(
        task["reason"],
        "A person answered rejected on step approve, with a note: too big"
    );
    let asks = setup.priory(&["asks", "--all", "--json"]);
    let asks: serde_json::Value = serde_json::from_slice(&asks.stdout).unwrap();
    assert_eq!(asks["asks"][0]["answer"], "rejected: too big");
    assert_eq!(asks["asks"][0]["dismissable"], false);
}

#[test]
fn a_stopping_note_keeps_its_first_line_with_no_tab_as_the_reason() {
    let workflow = STEPS
        .replace("start = \"plan\"", "start = \"approve\"")
        .replace("approved = \"implement\"", "approved = \"plan\"");
    let mut setup = Setup::with_workflow("step-note-tab", &workflow);
    setup.publish(&requested(42));
    setup.start();
    setup.until("asks", |rows| rows.len() == 1);

    let answered = setup.priory(&[
        "answer",
        "1",
        "rejected: too\tbig\nsplit it first",
        "--revision",
        "1",
    ]);

    assert!(answered.status.success(), "{answered:?}");
    let task = setup.priory(&["task", "1", "--json"]);
    let task: serde_json::Value = serde_json::from_slice(&task.stdout).unwrap();
    assert_eq!(
        task["reason"],
        "A person answered rejected on step approve, with a note: too big"
    );
}

#[test]
fn a_note_on_a_step_ask_whose_option_leads_to_done_is_refused() {
    let workflow = STEPS
        .replace("start = \"plan\"", "start = \"approve\"")
        .replace(
            "approved = \"implement\", rejected = \"stop\"",
            "approved = \"done\", rejected = \"plan\"",
        );
    let mut setup = Setup::with_workflow("step-note-done", &workflow);
    setup.publish(&requested(42));
    setup.start();
    setup.until("asks", |rows| rows.len() == 1);

    let answered = setup.priory(&["answer", "1", "approved: ship it", "--revision", "1"]);

    assert!(!answered.status.success());
    assert_eq!(
        String::from_utf8_lossy(&answered.stderr),
        "priory answer: ask 1 answered approved leads to done, which reads no note: answer approved alone\n"
    );
}

/// Whether `priory asks --all` lists ask `id` as taking a person's written answer.
fn takes_text(setup: &Setup, id: i64) -> bool {
    let asks = asks_json(setup);
    let ask = asks["asks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|ask| ask["id"] == id);
    ask.unwrap_or_else(|| panic!("no ask {id} in {asks}"))["takes_text"]
        .as_bool()
        .unwrap()
}
