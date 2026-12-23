use super::*;

const IRREVERSIBLE_THEN_CHECK: &str = r#"
start = "implement"

[[steps]]
id = "implement"
decides = "model"
agent = "implementer"
prompt = "Implement the issue."
effect = "reversible"
next = { passed = "approve", failed = "stop" }

[[steps]]
id = "approve"
decides = "human"
effect = "none"
approves = ["publish"]
options = ["go", "stop"]
next = { go = "publish", stop = "stop" }

[[steps]]
id = "publish"
decides = "model"
agent = "implementer"
prompt = "Publish the change."
effect = "irreversible"
next = { passed = "check", failed = "stop" }

[[steps]]
id = "check"
decides = "model"
agent = "implementer"
prompt = "Check the change."
effect = "reversible"
next = { passed = "done", failed = "stop" }
"#;

#[test]
fn a_spend_cap_holds_no_run_at_an_irreversible_step_and_holds_the_task_at_its_next_step() {
    let mut setup = Setup::with_workflow("cap-irreversible", IRREVERSIBLE_THEN_CHECK);
    // Turn 1 spends $101 and turn 2, silent at the irreversible step, takes the task to $203.
    setup.caps("[caps]\ntask = 200.0\n");
    setup.calls(&[
        passed_with_evidence(),
        serde_json::Value::Null,
        result("passed"),
    ]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("asks", |rows| rows.len() == 1);
    setup.gone("priory-1");
    let answered = setup.priory(&["answer", "1", "go", "--revision", "1"]);
    assert!(answered.status.success(), "{answered:?}");

    let held = setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "held")
    });

    assert_eq!(held[0][3], "check", "{held:?}");
    let runs = setup.rows("runs");
    let capped: Vec<&str> = runs
        .iter()
        .filter(|run| run[7] == "capped")
        .map(|run| run[2].as_str())
        .collect();
    assert_eq!(capped, ["check"], "{runs:?}");
    assert_eq!(setup.open_asks().len(), 1);
}

#[test]
fn a_failing_gate_scorer_refuses_the_outcome_and_its_reason_reaches_the_agent_once() {
    let tried = Path::new(env!("CARGO_TARGET_TMPDIR")).join("rt/gate-once-tried");
    let _ = fs::remove_file(&tried);
    let script = format!(
        "#!/bin/sh\nif [ -e {0} ]; then echo the tests pass; exit 0; fi\ntouch {0}\necho a.txt has no test\nexit 1\n",
        tried.display()
    );
    let (setup, _) = gated_step("gate-once", &script, 2);

    setup.until("tasks", |rows| rows[0][4] == "done");

    let replies = setup.replies();
    assert_eq!(
        reply(&replies[0]),
        (
            "result held: its gate grades outcome passed when this turn ends, and the task moves to done unless the gate refuses it".to_owned(),
            false
        )
    );
    assert_eq!(
        setup.typed()[1],
        format!(
            "The gate refused outcome passed. check: a.txt has no test. Fix it, then send the result again. A second refusal in this run goes to a person.\n{IMPLEMENT_ENDING}\n"
        )
    );
    assert_eq!(setup.typed().len(), 2, "{:?}", setup.typed());
    assert_eq!(results(&setup), 1, "a refused result is never stored");
    assert_eq!(setup.rows("runs").len(), 1, "one run took the refusal");
    assert_eq!(
        gate_scores(&setup),
        [
            [
                json!("check"),
                json!("fail"),
                json!("a.txt has no test"),
                json!("passed")
            ],
            [
                json!("check"),
                json!("pass"),
                json!("the tests pass"),
                json!("passed")
            ],
        ]
    );
}

#[test]
fn a_second_refusal_in_the_same_run_blocks_the_task_for_a_person() {
    let script = "#!/bin/sh\necho a.txt has no test\nexit 1\n";
    let (setup, _) = gated_step("gate-twice", script, 3);

    let tasks = setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "blocked")
    });

    assert_eq!(
        tasks[0][7],
        "the gate refused outcome passed twice: check: a.txt has no test"
    );
    assert_eq!(results(&setup), 0);
    assert_eq!(setup.typed().len(), 2, "{:?}", setup.typed());
    assert_eq!(setup.rows("runs")[0][7], "refused");
}

#[test]
fn a_gate_scorer_that_errors_refuses_the_outcome_as_a_failing_one_does() {
    let script = "#!/bin/sh\necho no cargo\nexit 2\n";
    let (setup, _) = gated_step("gate-error", script, 1);

    setup.until("outbox", |rows| rows.len() == 2);

    assert!(
        setup
            .priory(&["outbox"])
            .stdout
            .escape_ascii()
            .to_string()
            .contains("The gate refused outcome passed. check: exit 2: no cargo. Fix it"),
        "{:?}",
        setup.rows("outbox")
    );
    assert_eq!(results(&setup), 0);
}

#[test]
fn a_gate_scorer_that_exits_3_refuses_the_outcome_as_an_error() {
    let script = "#!/bin/sh\necho no code here\nexit 3\n";
    let (setup, _) = gated_step("gate-exit-3", script, 1);

    setup.until("outbox", |rows| rows.len() == 2);

    assert!(
        setup
            .priory(&["outbox"])
            .stdout
            .escape_ascii()
            .to_string()
            .contains("The gate refused outcome passed. check: exit 3: no code here. Fix it"),
        "{:?}",
        setup.rows("outbox")
    );
    assert_eq!(results(&setup), 0);
}

#[test]
fn a_gate_on_a_diff_scorer_refuses_a_result_that_names_no_commit() {
    let mut setup = Setup::with_workflow("gate-no-commit", GATED_STEP);
    command_scorer(&setup, "check", "1m", "#!/bin/sh\n");
    setup.publish(&requested(42));
    setup.calls(&[json!({ "name": "result", "arguments": {
        "outcome": "passed", "summary": "Changes nothing."
    } })]);
    setup.start();

    setup.until("outbox", |rows| rows.len() == 2);

    assert!(
        setup
            .priory(&["outbox"])
            .stdout
            .escape_ascii()
            .to_string()
            .contains("The gate refused outcome passed. check: the result names no commit. Fix it"),
        "{:?}",
        setup.rows("outbox")
    );
    assert_eq!(results(&setup), 0);
}

#[test]
fn a_say_that_arrives_while_the_gate_grades_is_typed_before_its_verdict_ends_the_task() {
    let hold = Path::new(env!("CARGO_TARGET_TMPDIR")).join("rt/gate-hold-file");
    fs::write(&hold, "").unwrap();
    let script = format!(
        "#!/bin/sh\nwhile [ -e {0} ]; do sleep 0.05; done\necho the tests pass\n",
        hold.display()
    );
    let (setup, _) = gated_step("gate-holds-events", &script, 1);
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    let deadline = Instant::now() + Duration::from_secs(60);
    while db
        .query_row("SELECT count(*) FROM gates WHERE stopped = 1", [], |row| {
            row.get::<_, i64>(0)
        })
        .unwrap_or(0)
        == 0
    {
        assert!(Instant::now() < deadline, "the turn never ended");
        std::thread::sleep(Duration::from_millis(50));
    }
    let call = setup.mcp(
        &setup.rows("runs")[0][4],
        &[json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": result("failed") })],
    );
    assert_eq!(
        reply(&call[0]),
        (
            "run 1 holds outcome passed while its gate grades it: end your turn, and Priory sends the verdict".to_owned(),
            true
        )
    );
    assert!(
        setup
            .priory(&["say", "1", "Also add b.txt."])
            .status
            .success()
    );
    setup.until("outbox", |rows| rows.len() == 2);

    fs::remove_file(&hold).unwrap();

    // The verdict lets outcome passed through to done, which no agent runs, so the say is typed
    // first, and the turn after it ends the task.
    setup.until("tasks", |rows| rows.is_empty() || rows[0][4] == "done");
    let typed = setup.typed();
    assert_eq!(typed.len(), 2, "{typed:?}");
    assert!(
        typed[1].starts_with("A person says: Also add b.txt."),
        "{typed:?}"
    );
    assert_eq!(setup.listed(&["tasks", "--all"])[0][4], "done");
}

#[test]
fn the_pre_review_judge_in_an_ordinary_gate_still_holds_the_result_while_uncalibrated() {
    let (_setup, ask) = held_by_an_uncalibrated_judge(
        "gate-judge-pre-review-uncalibrated",
        "name = \"demo\"\npre_review = \"asked\"\n",
    );

    let question = ask["question"].as_str().unwrap();
    assert!(question.contains("asked is not calibrated"), "{ask}");
}

#[test]
fn a_judge_that_lost_its_calibration_holds_the_result_on_one_ask_that_names_it() {
    let (setup, ask) =
        held_by_an_uncalibrated_judge("gate-judge-uncalibrated", "name = \"demo\"\n");

    let question = ask["question"].as_str().unwrap();
    assert!(
        question.contains("asked is not calibrated: no agreement stored"),
        "{ask}"
    );
    assert_eq!(ask["options"], json!(["grade again", "let it through"]));
    assert_eq!(results(&setup), 0);
    let scores = gate_scores(&setup);
    assert_eq!(
        [&scores[0][0], &scores[0][1]],
        [&json!("asked"), &json!("error")]
    );
    assert!(!setup.dir.join("fake/handler-args.log").exists());
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(asks_json(&setup)["asks"].as_array().unwrap().len(), 1);
    assert_eq!(gate_scores(&setup).len(), 1, "the judge graded once");

    let answered = setup.priory(&["answer", "1", " Let it through ", "--revision", "1"]);

    assert!(answered.status.success(), "{answered:?}");
    assert_eq!(asks_json(&setup)["asks"][0]["answer"], "let it through");
    setup.until("tasks", |rows| rows[0][4] == "done");
    assert_eq!(results(&setup), 1);
    assert_eq!(setup.typed().len(), 1, "{:?}", setup.typed());
}

#[test]
fn a_result_held_on_a_judges_ask_ends_its_run_asleep_and_a_say_left_unread_is_kept() {
    let (setup, _) = held_by_an_uncalibrated_judge("gate-judge-asleep", "name = \"demo\"\n");

    let runs = setup.until("runs", |rows| rows[0][7] != "-");

    assert_eq!(runs[0][7], "asleep", "{runs:?}");
    setup.gone("priory-1");
    assert_eq!(setup.rows("tasks")[0][4], "asleep");
    let said = setup.priory(&["say", "1", "Also add b.txt."]);
    assert!(said.status.success(), "{said:?}");
    assert_eq!(
        String::from_utf8_lossy(&said.stdout).trim(),
        "task 1 waits for the answer to ask gate-1-1: its next run reads it"
    );
    let outbox = setup.rows("outbox");
    assert!(
        outbox
            .iter()
            .any(|row| row[4].contains("Also add b.txt.") && row[3] == "queued"),
        "the text waits for the next run: {outbox:?}"
    );
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(
        setup.rows("tasks")[0][4],
        "asleep",
        "the say waits for the answer"
    );
    assert_eq!(setup.rows("runs").len(), 1);

    let answered = setup.priory(&["answer", "1", "let it through", "--revision", "1"]);

    assert!(answered.status.success(), "{answered:?}");
    setup.until("tasks", |rows| rows[0][4] == "done");
    assert_eq!(results(&setup), 1);
    assert_eq!(
        setup.rows("runs").len(),
        1,
        "no run started for the held result"
    );
    let outbox = setup.rows("outbox");
    assert!(
        outbox
            .iter()
            .any(|row| row[4].contains("Also add b.txt.") && row[3] == "queued"),
        "the next generation's first prompt carries it: {outbox:?}"
    );
    let kept = traced(&setup, "factory.say.kept");
    assert_eq!(kept.len(), 1, "{kept:?}");
    assert_eq!(kept[0]["data"]["prompts"], 1);
}

#[test]
fn an_event_for_a_task_whose_result_waits_on_a_judges_ask_is_kept_not_woke() {
    let (setup, _) = held_by_an_uncalibrated_judge("gate-judge-event", "name = \"demo\"\n");
    setup.until("runs", |rows| rows[0][7] == "asleep");

    setup.publish(&issue_commented(901));

    let inbox = setup.until("inbox", |rows| rows.len() == 2);
    assert_eq!(inbox[1][4], "kept", "{inbox:?}");
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(setup.rows("tasks")[0][4], "asleep");
    let listed = setup.priory(&["inbox"]);
    let listed = String::from_utf8_lossy(&listed.stdout);
    let line = listed
        .lines()
        .find(|line| line.contains("github.issues.comment"))
        .unwrap_or_else(|| panic!("{listed}"));
    assert!(line.contains("kept") && !line.contains("woke"), "{listed}");
}

#[test]
fn results_that_wait_on_one_uncalibrated_judge_share_one_ask_whose_answer_grades_each() {
    let (setup, _) = held_by_an_uncalibrated_judge("gate-judge-one-ask", "name = \"demo\"\n");
    setup.until("runs", |rows| rows[0][7] == "asleep");
    setup.hold("hold-call");
    setup.publish(&requested(43));
    setup.until("runs", |rows| rows.len() == 2);
    let commit = setup.commit(2, "b.txt");
    setup.calls(&[json!({ "name": "result", "arguments": {
        "outcome": "passed", "summary": "Adds b.txt.", "commit": commit
    } })]);
    setup.release("hold-call");
    setup.until("runs", |rows| rows.len() == 2 && rows[1][7] == "asleep");
    let deadline = Instant::now() + Duration::from_secs(60);
    while gate_scores(&setup).len() < 2 {
        assert!(Instant::now() < deadline, "task 2's gate never graded");
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(asks_json(&setup)["asks"].as_array().unwrap().len(), 1);
    for task in ["1", "2"] {
        let asks = task_json(&setup, task)["asks"].clone();
        assert_eq!(
            asks.as_array().map(Vec::len),
            Some(1),
            "task {task}: {asks}"
        );
        assert_eq!(asks[0]["id"], "gate-1-1", "task {task}: {asks}");
        assert_eq!(asks[0]["state"], "open", "task {task}: {asks}");
    }

    let again = setup.priory(&["answer", "1", "grade again", "--revision", "1"]);

    assert!(again.status.success(), "{again:?}");
    let deadline = Instant::now() + Duration::from_secs(60);
    while gate_scores(&setup).len() < 4 || asks_json(&setup)["asks"].as_array().unwrap().len() < 2 {
        assert!(
            Instant::now() < deadline,
            "the held results were not graded again"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(
        asks_json(&setup)["asks"].as_array().unwrap().len(),
        2,
        "one new ask for the judge, not one per task"
    );
    let through = setup.priory(&["answer", "2", "let it through", "--revision", "1"]);
    assert!(through.status.success(), "{through:?}");
    setup.until("tasks", |rows| rows.iter().all(|row| row[4] == "done"));
    assert_eq!(results(&setup), 2);
    assert_eq!(setup.rows("runs").len(), 2);
}

#[test]
fn a_persons_written_answer_on_a_judges_ask_reruns_the_step_with_it_first() {
    let (setup, _) = held_by_an_uncalibrated_judge("gate-judge-redirect", "name = \"demo\"\n");
    setup.until("runs", |rows| rows[0][7] == "asleep");
    let commit = setup.commit(1, "b.txt");
    setup.calls(&[json!({ "name": "result", "arguments": {
        "outcome": "passed", "summary": "Adds b.txt.", "commit": commit
    } })]);

    let answered = setup.priory(&["answer", "1", "Add b.txt too.", "--revision", "1"]);

    assert_eq!(
        String::from_utf8_lossy(&answered.stdout),
        "ask gate-1-1 answered: task 1 back to step implement\n",
        "{answered:?}"
    );
    let deadline = Instant::now() + Duration::from_secs(60);
    while asks_json(&setup)["asks"].as_array().unwrap().len() < 2 {
        assert!(Instant::now() < deadline, "the new result raised no ask");
        std::thread::sleep(Duration::from_millis(50));
    }
    let typed = setup.typed();
    assert!(
        typed[1].starts_with(
            "A person answered the gate that holds your result with an instruction instead of \
             grading it again: Add b.txt too. Follow it, then end the step again.\n"
        ),
        "{typed:?}"
    );
    let asks = asks_json(&setup);
    assert_eq!(asks["asks"][0]["answer"], "Add b.txt too.", "{asks}");
    assert_eq!(asks["asks"][0]["redirected"], true, "{asks}");
    assert_eq!(asks["asks"][1]["state"], "open", "{asks}");
    assert_eq!(results(&setup), 0);
    assert_eq!(gate_scores(&setup).len(), 2, "the new result was graded");
}

#[test]
fn grade_again_after_a_calibration_lets_the_judge_grade_the_held_result() {
    let (setup, _) = held_by_an_uncalibrated_judge("gate-judge-regrade", "name = \"demo\"\n");
    let mut answers = AGREE_NINE.to_vec();
    answers.push("pass\nIt adds a.txt.");
    judge_answers(&setup, &answers);
    assert!(calibrate(&setup, &["--budget", "1"]).status.success());

    let answered = setup.priory(&["answer", "1", "grade again", "--revision", "1"]);

    assert!(answered.status.success(), "{answered:?}");
    setup.until("tasks", |rows| rows[0][4] == "done");
    let scores = gate_scores(&setup);
    assert_eq!(
        [&scores[1][0], &scores[1][1]],
        [&json!("asked"), &json!("pass")]
    );
    assert_eq!(results(&setup), 1);
}

#[test]
fn a_calibrated_judge_that_fails_refuses_the_outcome_within_its_per_call_budget() {
    let mut setup = Setup::with_workflow("gate-judge", &GATED_STEP.replace("check", "asked"));
    judge_scorer(&setup, "0.8");
    let mut answers = AGREE_NINE.to_vec();
    answers.extend(["fail\nIt adds more than asked.", "pass\nIt adds a.txt."]);
    judge_answers(&setup, &answers);
    assert!(calibrate(&setup, &["--budget", "1"]).status.success());
    setup.hold("hold-call");
    setup.publish(&requested(42));
    setup.start();
    setup.until("runs", |rows| rows.len() == 1);
    let commit = setup.commit(1, "a.txt");
    let passed = json!({ "name": "result", "arguments": {
        "outcome": "passed", "summary": "Adds a.txt.", "commit": commit
    } });
    setup.calls(&[passed.clone(), passed]);
    setup.release("hold-call");

    setup.until("tasks", |rows| rows[0][4] == "done");

    assert_eq!(
        setup.typed()[1],
        format!(
            "The gate refused outcome passed. asked: It adds more than asked.. Fix it, then send the result again. A second refusal in this run goes to a person.\n{IMPLEMENT_ENDING}\n"
        )
    );
    let records = scored_records(&setup);
    assert_eq!(records.len(), 2);
    assert_eq!(
        [&records[0]["data"]["model"], &records[0]["data"]["cases"]],
        [&json!("opus"), &json!(10)]
    );
    let prompts = judge_prompts(&setup);
    assert!(prompts[10].contains("+++ b/a.txt"), "{}", prompts[10]);
    let args = fs::read_to_string(setup.dir.join("fake/handler-args.log")).unwrap();
    let call = args.rsplit("-p\n").next().unwrap();
    assert!(call.contains("--max-budget-usd\n0.0105\n"), "{call}");
}
