use super::*;

#[test]
fn a_result_with_a_valid_outcome_moves_the_task_to_the_next_model_step_after_stop() {
    let mut setup = Setup::with_workflow("result", STEPS);
    setup.calls(&[result("ready")]);
    setup.publish(&requested(42));

    setup.start();

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    let typed = setup.typed();
    assert_eq!(
        typed[1],
        format!("{}\n", prompted("Implement the plan.", "failed, passed")),
        "{typed:?}"
    );
    let (text, error) = reply(&setup.replies()[0]);
    assert!(!error, "{text}");
    let tasks = setup.rows("tasks");
    assert_eq!([&tasks[0][3], &tasks[0][4]], ["implement", "running"]);
    let runs = setup.rows("runs");
    assert_eq!(runs.len(), 2, "{runs:?}");
    assert_eq!([&runs[0][2], &runs[0][7]], ["plan", "moved"]);
    assert_eq!([&runs[1][2], &runs[1][7]], ["implement", "-"]);
    assert_eq!(
        runs[0][4], runs[1][4],
        "one session carries the conversation"
    );
    assert_eq!(runs[0][3], runs[1][3]);
}

#[test]
fn a_step_ending_green_with_a_reason_sets_the_task_grade_and_reason() {
    let mut setup = Setup::with_workflow("grade-green", GRADED);
    setup.calls(&[json!({ "name": "result", "arguments": {
        "outcome": "green", "summary": "Plan: add a flag", "reason": "one file,\tcovered by tests"
    } })]);
    setup.publish(&requested(42));
    setup.hold("hold-stop");

    setup.start();

    setup.written("fake/tools.log");
    assert_eq!(
        grade(&setup.rows("tasks")),
        ["-", "-"],
        "graded before the step ended"
    );
    setup.release("hold-stop");
    let tasks = setup.until("tasks", |rows| {
        rows.first().is_some_and(|task| task[3] == "regrade")
    });
    assert_eq!(grade(&tasks), ["green", "one file, covered by tests"]);
    let listed: serde_json::Value =
        serde_json::from_slice(&setup.priory(&["tasks", "--json"]).stdout).unwrap();
    assert_eq!(
        [
            &listed["tasks"][0]["grade"],
            &listed["tasks"][0]["grade_reason"]
        ],
        [&json!("green"), &json!("one file, covered by tests")]
    );
}

#[test]
fn a_second_grading_step_overwrites_the_grade_and_the_trace_keeps_both() {
    let mut setup = Setup::with_workflow("grade-twice", GRADED);
    setup.calls(&[
        json!({ "name": "result", "arguments": {
            "outcome": "green", "summary": "Plan: add a flag", "reason": "one file"
        } }),
        json!({ "name": "result", "arguments": {
            "outcome": "red", "summary": "It touches the schema\n\nA migration is needed."
        } }),
    ]);
    setup.publish(&requested(42));

    setup.start();

    let tasks = setup.until("tasks", |rows| {
        rows.first().is_some_and(|task| task[3] == "implement")
    });
    assert_eq!(grade(&tasks), ["red", "It touches the schema"]);
    let grades: Vec<_> = setup
        .trace()
        .iter()
        .filter(|record| record["type"] == "factory.step.ended")
        .map(|record| {
            (
                record["data"]["step"].clone(),
                record["data"]["grade"].clone(),
            )
        })
        .collect();
    assert_eq!(
        grades,
        [
            (json!("plan"), json!("green")),
            (json!("regrade"), json!("red"))
        ]
    );
}

#[test]
fn a_step_ending_with_another_outcome_leaves_the_grade() {
    let mut setup = Setup::with_workflow("grade-kept", GRADED);
    setup.telemetry("http://127.0.0.1:4318");
    setup.calls(&[
        json!({ "name": "result", "arguments": {
            "outcome": "yellow", "summary": "Plan", "reason": "two crates"
        } }),
        result("green"),
        result("passed"),
    ]);
    setup.publish(&requested(42));

    setup.start();

    let tasks = setup.until("tasks", |rows| {
        rows.first().is_some_and(|task| task[4] == "done")
    });
    assert_eq!(grade(&tasks), ["green", "green it"]);
    let spans = setup.until_spans(6);
    let exported = |step: &str| {
        let span = spans.iter().find(|span| span["name"] == step).unwrap();
        attribute(&span["attributes"], "priory.grade")
    };
    assert_eq!(
        [exported("plan"), exported("regrade"), exported("implement")],
        [json!("yellow"), json!("green"), json!(null)]
    );
}

#[test]
fn tasks_filtered_by_grade_lists_only_that_grade() {
    let mut setup = Setup::with_workflow("grade-filter", GRADED);
    setup.calls(&[result("green")]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|task| task[3] == "regrade")
    });
    setup.publish(&requested(43));
    setup.until("tasks", |rows| rows.len() == 2);

    let listed = |grade: &str| {
        let output = setup.priory(&["tasks", "--grade", grade]);
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout)
            .unwrap()
            .lines()
            .skip(1)
            .map(|line| line.split('\t').next().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(listed("green"), ["1"]);
    assert!(listed("red").is_empty());
    assert!(!setup.priory(&["tasks", "--grade", "blue"]).status.success());
}

#[test]
fn a_task_request_for_a_workflow_the_factory_lacks_waits_queued_and_starts_once_it_is_back() {
    let mut setup = Setup::new("missing-workflow");
    let mut triage = requested(42);
    triage.data["workflow"] = json!("triage");
    setup.publish(&triage);
    setup.publish(&requested(43));

    setup.start();

    setup.until("tasks", |rows| {
        rows.len() == 2 && rows[1][4] == "running" && rows[0][7] != "-"
    });
    let tasks = setup.rows("tasks");
    assert_eq!(
        [&tasks[0][2], &tasks[0][4], &tasks[0][7]],
        [
            "triage",
            "queued",
            "waits for workflow triage, which the factory lacks"
        ]
    );
    setup.crash();
    fs::write(setup.dir.join("factory/workflows/triage.toml"), WORKFLOW).unwrap();
    setup.start();
    let tasks = setup.until("tasks", |rows| rows[0][4] == "running");
    assert_eq!(tasks[0][3], "implement");
}

#[test]
fn a_queued_task_at_a_step_its_workflow_lost_is_blocked_with_the_reason() {
    let mut setup = Setup::with_workflow("lost-step", STEPS);
    setup.publish(&requested(42));
    route(&setup);
    fs::write(setup.dir.join("factory/workflows/implement.toml"), WORKFLOW).unwrap();

    setup.start();

    let tasks = setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "blocked")
    });
    assert_eq!(tasks[0][7], "step plan is not in workflow implement");
}

#[test]
fn a_workflow_that_starts_at_a_human_step_asks_its_question_when_the_task_is_created() {
    let workflow = STEPS
        .replace("start = \"plan\"", "start = \"approve\"")
        .replace("approved = \"implement\"", "approved = \"plan\"");
    let mut setup = Setup::with_workflow("human-start", &workflow);
    setup.publish(&requested(42));

    setup.start();

    let asks = setup.until("asks", |rows| rows.len() == 1);
    assert_eq!(
        [&asks[0][3], &asks[0][4]],
        ["approve", r#"["approved","rejected"]"#]
    );
    let tasks = setup.rows("tasks");
    assert_eq!([&tasks[0][3], &tasks[0][4]], ["approve", "asleep"]);
}

#[test]
fn a_task_queued_before_schema_11_ends_its_first_step_once_upgraded() {
    let mut setup = Setup::with_workflow("legacy-entered", STEPS);
    setup.calls(&[result("ready")]);
    setup.publish(&requested(42));
    route(&setup);
    // Schema 10 inserted a queued task with no `changed`, which migration 11 copied into `entered`.
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.execute_batch(UNDO_SINCE_SEARCH).unwrap();
    db.execute_batch(
        "UPDATE tasks SET entered = NULL; ALTER TABLE outbox DROP COLUMN compact;
         PRAGMA user_version = 24;",
    )
    .unwrap();

    setup.start();

    let tasks = setup.until("tasks", |rows| rows[0][3] == "implement");
    assert_eq!(tasks[0][4], "running");
    assert_eq!(setup.trace()[0]["data"]["step"], "plan");
}

#[test]
fn a_result_with_an_unknown_outcome_is_refused_with_the_valid_outcomes_and_the_task_stays() {
    let mut setup = Setup::with_workflow("unknown-outcome", STEPS);
    setup.calls(&[result("maybe")]);
    setup.publish(&requested(42));

    setup.start();

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);
    setup.written("fake/tools.log");
    let (text, error) = reply(&setup.replies()[0]);
    assert!(error, "{text}");
    assert_eq!(
        text,
        r#"outcome "maybe" is not one of step plan's outcomes: hopeless, ready, unsure"#
    );
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    std::thread::sleep(Duration::from_millis(1500));
    let tasks = setup.rows("tasks");
    assert_eq!([&tasks[0][3], &tasks[0][4]], ["plan", "running"]);
    assert_eq!(setup.rows("runs").len(), 1);
    assert_eq!(
        setup.typed().len(),
        2,
        "the refused result leaves a silent turn"
    );
}

#[test]
fn a_second_result_for_a_run_is_refused() {
    let mut setup = Setup::with_workflow("second-result", STEPS);
    setup.calls(&[result("ready")]);
    setup.hold("hold-stop");
    setup.publish(&requested(42));
    setup.start();
    setup.written("fake/tools.log");
    let session = setup.rows("runs")[0][4].clone();

    // The same turn calls result again before its Stop.
    let replies = setup.mcp(
        &session,
        &[json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": result("unsure")})],
    );

    let (text, error) = reply(&replies[0]);
    assert!(error, "{text}");
    assert_eq!(text, "run 1 already has a result, ready; a result is final");
    setup.release("hold-stop");
    let tasks = setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[3] == "implement")
    });
    assert_eq!(tasks[0][4], "running");
}

#[test]
fn a_human_step_asks_ends_the_run_and_sleeps_until_an_answer_resumes_the_session() {
    let mut setup = Setup::with_workflow("human", STEPS);
    setup.calls(&[result("unsure")]);
    setup.publish(&requested(42));

    setup.start();

    let runs = setup.until("runs", |rows| {
        rows.first().is_some_and(|row| row[7] == "asleep")
    });
    let session = runs[0][4].clone();
    let tasks = setup.rows("tasks");
    assert_eq!([&tasks[0][3], &tasks[0][4]], ["approve", "asleep"]);
    setup.gone("priory-1");
    let asks = setup.rows("asks");
    assert_eq!(
        [&asks[0][..7]],
        [[
            "1",
            "1",
            "1",
            "approve: unsure it",
            r#"["approved","rejected"]"#,
            "-",
            "-"
        ]]
    );

    let answered = setup.priory(&["answer", "1", "approved", "--revision", "1"]);

    assert!(answered.status.success(), "{answered:?}");
    assert!(setup.rows("asks").is_empty());
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    let runs = setup.rows("runs");
    assert_eq!([&runs[1][2], &runs[1][4]], ["implement", &session]);
    let args = fs::read_to_string(setup.dir.join("fake/args.log")).unwrap();
    let args: Vec<_> = args.lines().collect();
    assert!(
        args.windows(2).any(|w| w == ["--resume", session.as_str()]),
        "{args:?}"
    );
    assert_eq!(
        setup.typed()[1],
        format!("{}\n", prompted("Implement the plan.", "failed, passed"))
    );
    assert_eq!(setup.rows("tasks")[0][4], "running");
}

#[test]
fn a_human_step_after_a_plan_step_asks_with_the_summarys_first_line_only() {
    let mut setup = Setup::with_workflow("human-plan-line", STEPS);
    // One long first line, as an agent that writes no title line sends it.
    let line = format!("Plan: {}", "x".repeat(300));
    setup.calls(&[json!({ "name": "result", "arguments": {
        "outcome": "unsure",
        "summary": format!("{line}\n\nThe role reads only.")
    } })]);
    setup.publish(&requested(42));

    setup.start();

    setup.until("asks", |rows| rows.len() == 1);
    // The Plan section shows the summary whole, so Why does not repeat it.
    assert_eq!(
        asks_json(&setup)["asks"][0]["question"],
        format!("approve: {}…", &line[..160])
    );
}

#[test]
fn a_workflow_edit_while_a_task_waits_at_a_human_step_takes_effect_at_its_next_step() {
    let mut setup = Setup::with_workflow("reload-next", STEPS);
    setup.calls(&[result("unsure")]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("runs", |rows| {
        rows.first().is_some_and(|row| row[7] == "asleep")
    });

    let edited = STEPS.replace(
        "next = { approved = \"implement\", rejected = \"stop\" }",
        "next = { approved = \"done\", rejected = \"stop\" }",
    );
    write_atomic(&setup.dir.join("factory/workflows/implement.toml"), &edited);
    until_record(&setup, "factory.config.reloaded");
    let answered = setup.priory(&["answer", "1", "approved", "--revision", "1"]);

    assert!(answered.status.success(), "{answered:?}");
    let tasks = setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "done")
    });
    // The task ends from approve, as the edited `next` says, and no run starts for implement.
    assert_eq!(tasks[0][3], "approve");
    assert_eq!(setup.rows("runs").len(), 1);
}

#[test]
fn an_edit_that_removes_the_step_a_task_is_at_keeps_the_last_good_factory() {
    let mut setup = Setup::with_workflow("reload-stranded", STEPS);
    setup.calls(&[result("unsure")]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("runs", |rows| {
        rows.first().is_some_and(|row| row[7] == "asleep")
    });

    let start = STEPS.find("[[steps]]\nid = \"approve\"").unwrap();
    let end = STEPS.find("[[steps]]\nid = \"implement\"").unwrap();
    let edited = format!("{}{}", &STEPS[..start], &STEPS[end..])
        .replace("unsure = \"approve\"", "unsure = \"stop\"");
    write_atomic(&setup.dir.join("factory/workflows/implement.toml"), &edited);

    let refused = until_record(&setup, "factory.config.refused");
    assert_eq!(
        refused[0]["problems"],
        json!([
            "workflows/implement.toml: task 1 is at step approve, which this edit removes: end or move task 1, or keep the step"
        ])
    );
    assert!(trace_records(&setup, "factory.config.reloaded").is_empty());
    let log = fs::read_to_string(setup.dir.join("daemon.log")).unwrap();
    assert!(log.contains("kept the last good factory"), "{log}");
    // The held edit is reported once, however many ticks it waits.
    std::thread::sleep(Duration::from_secs(3));
    assert_eq!(trace_records(&setup, "factory.config.refused").len(), 1);

    let cancelled = setup.priory(&["cancel", "1"]);

    assert!(cancelled.status.success(), "{cancelled:?}");
    let reloaded = until_record(&setup, "factory.config.reloaded");
    assert_eq!(reloaded.len(), 1, "{reloaded:?}");
    let log = fs::read_to_string(setup.dir.join("daemon.log")).unwrap();
    assert_eq!(log.matches("which this edit removes").count(), 1, "{log}");
}

#[test]
fn a_result_moving_to_another_agent_ends_the_run_and_starts_that_agent_in_a_new_session() {
    let mut setup = Setup::with_workflow("other-agent", TWO_AGENTS);
    setup.calls(&[result("passed")]);
    setup.publish(&requested(42));

    setup.start();

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    let runs = setup.rows("runs");
    assert_eq!(runs.len(), 2, "{runs:?}");
    assert_eq!([&runs[0][2], &runs[0][7]], ["implement", "moved"]);
    assert_eq!([&runs[1][2], &runs[1][7]], ["review", "-"]);
    assert_ne!(runs[0][4], runs[1][4], "each agent has its own session");
    let args = launched(&setup);
    assert!(has(&args, ["--session-id", &runs[1][4]]), "{args:?}");
    assert!(
        has(&args, ["--append-system-prompt", "You review one change."]),
        "{args:?}"
    );
    assert!(!args.iter().any(|arg| arg == "--model"), "{args:?}");
    assert_eq!(
        setup.typed()[1],
        format!("{}\n", prompted("Review the change.", "approved, changes"))
    );
    let tasks = setup.rows("tasks");
    assert_eq!([&tasks[0][3], &tasks[0][4]], ["review", "running"]);
}

#[test]
fn a_workflow_coming_back_to_an_agent_resumes_that_agent_session() {
    let mut setup = Setup::with_workflow("back-to-agent", TWO_AGENTS);
    setup.calls(&[result("passed"), result("changes")]);
    setup.publish(&requested(42));

    setup.start();

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 3);
    let runs = setup.rows("runs");
    assert_eq!(runs.len(), 3, "{runs:?}");
    assert_eq!([&runs[1][2], &runs[1][7]], ["review", "moved"]);
    assert_eq!([&runs[2][2], &runs[2][4]], ["implement", &runs[0][4]]);
    let args = launched(&setup);
    assert!(has(&args, ["--resume", &runs[0][4]]), "{args:?}");
    assert!(
        has(
            &args,
            ["--append-system-prompt", "You implement one issue."]
        ),
        "{args:?}"
    );
    assert_eq!(
        setup.typed()[2],
        format!("{}\n", prompted("Implement the issue.", "failed, passed"))
    );
}

#[test]
fn an_answer_on_the_second_agent_step_resumes_the_second_agent_session() {
    let mut setup = Setup::with_workflow("wake-agent", TWO_AGENTS);
    setup.calls(&[result("passed"), ask()]);
    setup.publish(&requested(42));
    setup.start();
    let runs = setup.until("runs", |rows| {
        rows.get(1).is_some_and(|row| row[7] == "asleep")
    });
    setup.gone("priory-1");

    let answered = setup.priory(&["answer", "1", "sqlite", "--revision", "1"]);

    assert!(answered.status.success(), "{answered:?}");
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 3);
    let resumed = setup.rows("runs");
    assert_eq!([&resumed[2][2], &resumed[2][4]], ["review", &runs[1][4]]);
    assert_ne!(runs[0][4], runs[1][4]);
    let args = launched(&setup);
    assert!(has(&args, ["--resume", &runs[1][4]]), "{args:?}");
    assert!(
        has(&args, ["--append-system-prompt", "You review one change."]),
        "{args:?}"
    );
    assert_eq!(
        setup.typed()[2],
        format!(
            "Answer to ask 1 (revision 1): sqlite\n{}\n",
            "End this step by calling the result tool of the priory MCP server with one of these outcomes: approved, changes."
        )
    );
}
