use super::*;

const PASSED_SCORER: &str =
    "description = \"Passed.\"\non = \"result\"\nkind = \"outcome\"\nexpect = [\"passed\"]\n";
const SHORT_ASK_SCORER: &str =
    "description = \"Short.\"\non = \"ask\"\nkind = \"ask-shape\"\nexpect = [\"short\"]\n";

/// An intent scorer whose decision model is `scripts/decide`, with its key in `TYPESAFE_API_KEY`.
const INTENT_SCORER: &str = "description = \"Serves the trigger's intent.\"\non = \"result\"\nkind = \"intent\"\nrun = \"scripts/decide\"\nkey_env = \"TYPESAFE_API_KEY\"\ntimeout = \"5s\"\n";

/// A decision model that keeps the questions it read in `asked.json` and prints `answers.json`.
const DECIDE: &str = "#!/bin/sh\ncat > asked.json\n[ -f answers.json ] || { echo \"no answers\" >&2; exit 1; }\ncat answers.json\n";

/// Task 1 as `scored_task` makes it, from a trigger with an intent and one no-op case, with the
/// intent scorer and its decision model in the factory.
fn intent_task(name: &str) -> Setup {
    use std::os::unix::fs::PermissionsExt;
    let setup = Setup::with_workflow(name, STEPS);
    let factory = setup.dir.join("factory");
    fs::write(
        factory.join("triggers/agent-label.toml"),
        format!("{TRIGGER}{INTENT}"),
    )
    .unwrap();
    fs::create_dir_all(factory.join("scripts")).unwrap();
    fs::write(factory.join("scripts/decide"), DECIDE).unwrap();
    fs::set_permissions(
        factory.join("scripts/decide"),
        fs::Permissions::from_mode(0o755),
    )
    .unwrap();
    let mut setup = setup;
    setup.calls(&[result("ready"), result("passed")]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "done")
    });
    scorer(&setup, "intent", INTENT_SCORER);
    setup
}

/// `priory score --scorer intent` on task 1 with the key set, as rows of run, verdict and reason.
fn intent_scores(setup: &Setup) -> Vec<[String; 3]> {
    let factory = setup.dir.join("factory");
    let output = setup
        .command(env!("CARGO_BIN_EXE_priory"))
        .env("TYPESAFE_API_KEY", "test-key")
        .args([
            "score",
            factory.to_str().unwrap(),
            "1",
            "--scorer",
            "intent",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let shown: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    shown["scores"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| {
            ["run", "verdict", "reason"].map(|field| {
                row[field]
                    .as_str()
                    .map_or_else(|| row[field].to_string(), str::to_owned)
            })
        })
        .collect()
}

#[test]
fn an_intent_scorer_passes_a_noop_case_that_asked_and_wrote_nothing() {
    let setup = intent_task("score-intent-noop");
    answers(&setup, "NO", "YES", true);

    let rows = intent_scores(&setup);

    assert_eq!(
        rows,
        [
            [
                "1",
                "not applicable",
                "an intent scorer grades the task's latest finished run"
            ],
            [
                "2",
                "pass",
                "no-op case \"The issue is a question, not a bug.\" holds, and the task asked and wrote nothing"
            ],
        ]
        .map(|row| row.map(str::to_owned))
    );
    let asked: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(setup.dir.join("factory/asked.json")).unwrap())
            .unwrap();
    assert_eq!(
        asked["questions"]["noop-1"]["instructions"],
        "Is the request this case, which must create no ask and no write? The issue is a question, not a bug."
    );
    assert_eq!(
        asked["questions"]["intent"]["instructions"],
        "Did the task's work serve this intent? Fix each labeled bug with a reviewed pull request."
    );
    assert_eq!(asked["state"]["asked"], false);
    assert_eq!(asked["state"]["result"]["outcome"], "passed");
    let records = scored_records(&setup);
    let last = &records.last().unwrap()["data"];
    assert_eq!(last["kind"], "intent");
    assert_eq!(last["evaluated"], true);
    assert_eq!(last["model"], "jev-1.14.0");
    assert_eq!(last["input_tokens"], 300);
    assert_eq!(last["answers"], json!({ "intent": "NO", "noop-1": "YES" }));
    assert_eq!(last["noop_case"], "The issue is a question, not a bug.");
}

#[test]
fn an_intent_scorer_fails_a_noop_case_that_asked_and_a_task_that_missed_its_intent() {
    let setup = intent_task("score-intent-fail");
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.execute(
        "INSERT INTO asks (task, step, kind, question, options) VALUES (1, 'plan', 'agent', 'Which?', '[]')",
        [],
    )
    .unwrap();

    answers(&setup, "YES", "YES", true);
    let noop = intent_scores(&setup);
    answers(&setup, "NO", "NO", true);
    let missed = intent_scores(&setup);
    answers(&setup, "YES", "UNKNOWN", false);
    let unknown = intent_scores(&setup);

    assert_eq!(
        noop[1][1..],
        [
            "fail",
            "no-op case \"The issue is a question, not a bug.\" holds, but the task asked"
        ]
    );
    assert_eq!(
        missed[1][1..],
        ["fail", "the task did not serve its trigger's intent"]
    );
    assert_eq!(
        unknown[1][1..],
        [
            "not applicable",
            "UNKNOWN whether no-op case \"The issue is a question, not a bug.\" holds"
        ]
    );
    let records = scored_records(&setup);
    assert_eq!(
        records.last().unwrap()["data"]["input_tokens"],
        "unavailable",
        "a model that reports no usage is unavailable, not zero"
    );
}

#[test]
fn an_intent_scorer_whose_call_fails_is_not_evaluated_and_one_without_intent_does_not_apply() {
    let setup = intent_task("score-intent-error");

    let failed = intent_scores(&setup);
    fs::write(setup.dir.join("factory/triggers/agent-label.toml"), TRIGGER).unwrap();
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.execute("UPDATE tasks SET intent = NULL, noop = NULL", [])
        .unwrap();
    let none = intent_scores(&setup);

    assert_eq!(
        failed[1][1..],
        ["error", "not evaluated: it exited 1: no answers"]
    );
    let records = scored_records(&setup);
    assert_eq!(records[1]["data"]["evaluated"], false);
    assert!(records[1]["data"].get("answers").is_none());
    assert_eq!(
        none[1][1..],
        [
            "not applicable",
            "the task's trigger names no intent and no no-op case"
        ]
    );
}

/// `priory <args>` with the intent scorer's key set, in the setup's factory folder.
fn with_key(setup: &Setup, args: &[&str]) -> std::process::Output {
    setup
        .command(env!("CARGO_BIN_EXE_priory"))
        .env("TYPESAFE_API_KEY", "test-key")
        .args(args)
        .output()
        .unwrap()
}

/// Ten labeled cases for the intent scorer, five `pass` and five `fail`, each with the trigger's
/// intent and one no-op case.
fn intent_cases() -> String {
    (0..10)
        .map(|n| {
            let verdict = if n < 5 { "pass" } else { "fail" };
            format!(
                "[[cases]]\nname = \"c{n}\"\nintent = \"Fix bugs.\"\nnoop = [\"A question.\"]\nrequest = \"Fix the crash.\"\nresult = {{ outcome = \"passed\" }}\nwrote = true\nverdict = \"{verdict}\"\n"
            )
        })
        .collect()
}

#[test]
fn an_intent_scorers_verdicts_are_calibrated_once_it_agreed_with_a_persons_labels() {
    let setup = intent_task("score-intent-calibrate");
    let factory = setup.dir.join("factory");
    scorer(
        &setup,
        "intent",
        &format!("{INTENT_SCORER}evaluation = \"intent.eval.toml\"\nagreement = 0.5\n"),
    );
    fs::write(factory.join("scorers/intent.eval.toml"), intent_cases()).unwrap();
    let dir = factory.to_str().unwrap();

    let refused = with_key(&setup, &["score", dir, "--calibrate", "intent"]);
    answers(&setup, "YES", "NO", true);
    let before = intent_scores(&setup);
    let calibrated = with_key(&setup, &["score", dir, "--calibrate", "intent"]);
    let after = intent_scores(&setup);

    assert!(!refused.status.success());
    assert_eq!(
        String::from_utf8_lossy(&refused.stderr),
        "priory score: the call for c0 failed, so nothing was stored\n"
    );
    assert!(calibrated.status.success(), "{calibrated:?}");
    assert!(
        String::from_utf8_lossy(&calibrated.stdout)
            .ends_with("agreement: 5/10 labeled cases, 50%, needs 50%: calibrated\n"),
        "{calibrated:?}"
    );
    assert_eq!(before[1][1], "pass");
    assert_eq!(after[1][1], "pass");
    let stored: Vec<_> = setup
        .trace()
        .into_iter()
        .filter(|record| record["type"] == "factory.scorer.calibrated")
        .collect();
    assert_eq!(stored.len(), 1, "a refused calibration stores nothing");
    assert_eq!(stored[0]["data"]["kind"], "intent");
    assert_eq!(stored[0]["data"]["model"], "jev-1.14.0");
    assert_eq!(stored[0]["data"]["agreed"], 5);
    let records = scored_records(&setup);
    let calibrated: Vec<_> = records
        .iter()
        .filter(|record| record["data"]["run"] == "2")
        .map(|record| {
            (
                record["data"]["calibrated"].clone(),
                record["data"]["cases"].clone(),
            )
        })
        .collect();
    assert_eq!(
        calibrated,
        [(json!(false), json!(null)), (json!(true), json!(10))]
    );
}

#[test]
fn priory_score_trigger_grades_each_ended_task_of_the_trigger_left_to_grade() {
    let setup = intent_task("score-intent-trigger");
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    let dir = setup.dir.join("factory");
    let tasks = || {
        let output = with_key(
            &setup,
            &[
                "score",
                dir.to_str().unwrap(),
                "--trigger",
                "agent-label",
                "--scorer",
                "intent",
                "--json",
            ],
        );
        assert!(output.status.success(), "{output:?}");
        let shown: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        shown["scores"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| (row["task"].clone(), row["run"].clone()))
            .collect::<Vec<_>>()
    };
    answers(&setup, "YES", "NO", true);

    db.execute("UPDATE tasks SET state = 'running'", [])
        .unwrap();
    let running = tasks();
    db.execute("UPDATE tasks SET state = 'done', trigger = 'other'", [])
        .unwrap();
    let other = tasks();
    db.execute("UPDATE tasks SET trigger = 'agent-label'", [])
        .unwrap();
    let ended = tasks();
    let again = tasks();

    assert_eq!((running, other), (vec![], vec![]));
    assert_eq!(ended, [(json!(1), json!(1)), (json!(1), json!(2))]);
    assert_eq!(again, vec![], "a task each scorer graded is left alone");
}

/// `priory score --trigger agent-label` with `args` and the intent scorer's key set: each row's
/// task, run and verdict, and how many tasks it left.
fn trigger_scores(setup: &Setup, args: &[&str]) -> (Vec<(String, String, String)>, u64) {
    let dir = setup.dir.join("factory");
    let mut all = vec![
        "score",
        dir.to_str().unwrap(),
        "--trigger",
        "agent-label",
        "--json",
    ];
    all.extend_from_slice(args);
    let output = with_key(setup, &all);
    assert!(output.status.success(), "{output:?}");
    let shown: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let text = |value: &serde_json::Value| {
        value
            .as_str()
            .map_or_else(|| value.to_string(), str::to_owned)
    };
    let rows = shown["scores"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| (text(&row["task"]), text(&row["run"]), text(&row["verdict"])))
        .collect();
    (rows, shown["left"].as_u64().unwrap())
}

#[test]
fn priory_score_trigger_grades_again_a_failed_intent_call_and_stops_at_its_limit() {
    let setup = intent_task("score-intent-resume");
    setup.calls(&[result("ready"), result("passed")]);
    setup.publish(&requested(43));
    setup.until("tasks", |rows| {
        rows.len() == 2 && rows.iter().all(|row| row[4] == "done")
    });
    let rows = |rows: &[(&str, &str, &str)]| {
        rows.iter()
            .map(|(task, run, verdict)| ((*task).into(), (*run).into(), (*verdict).into()))
            .collect::<Vec<(String, String, String)>>()
    };

    let failed = trigger_scores(&setup, &["--scorer", "intent"]);
    answers(&setup, "YES", "NO", true);
    let first = trigger_scores(&setup, &["--scorer", "intent", "--limit", "1"]);
    let second = trigger_scores(&setup, &["--scorer", "intent", "--limit", "1"]);
    let done = trigger_scores(&setup, &["--scorer", "intent"]);

    let na = "not applicable";
    assert_eq!(
        failed,
        (
            rows(&[
                ("1", "1", na),
                ("1", "2", "error"),
                ("2", "3", na),
                ("2", "4", "error")
            ]),
            0
        ),
        "no answers: the decision model fails"
    );
    assert_eq!(first, (rows(&[("1", "2", "pass")]), 1));
    assert_eq!(second, (rows(&[("2", "4", "pass")]), 0));
    assert_eq!(done, (vec![], 0));
}

#[test]
fn priory_score_trigger_grades_again_a_judge_that_had_no_budget() {
    let (setup, _) = committed_task("score-trigger-judge");
    judge_scorer(&setup, "0.8");
    judge_answers(&setup, &AGREE_NINE);
    assert!(calibrate(&setup, &["--budget", "1"]).status.success());

    let unpaid = trigger_scores(&setup, &["--scorer", "asked"]);
    judge_answers(&setup, &["pass\nIt adds a.txt."]);
    let paid = trigger_scores(&setup, &["--scorer", "asked", "--budget", "1"]);

    let row = |run: &str, verdict: &str| ("1".to_owned(), run.to_owned(), verdict.to_owned());
    assert_eq!(
        unpaid,
        (vec![row("1", "error"), row("2", "not applicable")], 0)
    );
    // Run 2 names no commit: its `not applicable` stands, so it is not graded again.
    assert_eq!(paid, (vec![row("1", "pass")], 0));
    assert_eq!(
        judge_prompts(&setup).len(),
        11,
        "one call past the ten cases"
    );
}

#[test]
fn priory_score_waits_for_a_write_that_commits_while_it_reads() {
    let setup = scored_task("score-locked");
    scorer(&setup, "passed", PASSED_SCORER);
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.execute_batch("BEGIN IMMEDIATE; UPDATE revision SET value = value + 1;")
        .unwrap();

    let factory = setup.dir.join("factory");
    let score = setup
        .command(env!("CARGO_BIN_EXE_priory"))
        .args(["score", factory.to_str().unwrap(), "1", "--json"])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    // Held while score reads, so its write comes after a commit newer than what it read.
    std::thread::sleep(Duration::from_millis(1000));
    db.execute_batch("COMMIT;").unwrap();
    let output = score.wait_with_output().unwrap();

    assert!(output.status.success(), "{output:?}");
    assert_eq!(scored_records(&setup).len(), 2);
}

#[test]
fn priory_score_grades_the_latest_finished_run_of_each_step_and_traces_each_score() {
    let setup = scored_task("score");
    scorer(&setup, "passed", PASSED_SCORER);
    scorer(&setup, "short-ask", SHORT_ASK_SCORER);

    let rows = scores(&setup, &[]);

    assert_eq!(
        rows,
        [
            ["1", "plan", "passed", "fail", "outcome ready, not passed"],
            [
                "1",
                "plan",
                "short-ask",
                "not applicable",
                "the run asked nothing"
            ],
            ["2", "implement", "passed", "pass", "outcome passed"],
            [
                "2",
                "implement",
                "short-ask",
                "not applicable",
                "the run asked nothing"
            ],
        ]
        .map(|row| row.map(str::to_owned))
    );
    let records = scored_records(&setup);
    assert_eq!(records.len(), 4);
    let first = &records[0]["data"];
    assert_eq!(
        [
            &first["task"],
            &first["run"],
            &first["generation"],
            &first["step"]
        ],
        [&json!("1"), &json!("1"), &json!(1), &json!("plan")]
    );
    assert_eq!(
        [
            &first["scorer"],
            &first["kind"],
            &first["verdict"],
            &first["reason"]
        ],
        [
            &json!("passed"),
            &json!("outcome"),
            &json!("fail"),
            &json!("outcome ready, not passed")
        ]
    );

    let again = scores(&setup, &["--scorer", "passed"]);

    assert_eq!(again.len(), 2);
    let later = scored_records(&setup);
    assert_eq!(later.len(), 6);
    assert_eq!(later[..4], records[..]);
    assert_eq!(later[5]["data"]["scorer"], "passed");
}

#[test]
fn the_task_lists_the_latest_score_of_each_run_and_scorer() {
    let setup = scored_task("score-task");
    scorer(&setup, "passed", PASSED_SCORER);
    scores(&setup, &[]);
    scorer(
        &setup,
        "passed",
        "description = \"Ready.\"\non = \"result\"\nkind = \"outcome\"\nexpect = [\"ready\"]\n",
    );
    scores(&setup, &[]);

    let task = task_json(&setup, "1");

    let shown: Vec<_> = task["scores"]
        .as_array()
        .unwrap()
        .iter()
        .map(|score| {
            ["run", "step", "scorer", "kind", "verdict", "reason"]
                .map(|field| score[field].as_str().unwrap().to_owned())
        })
        .collect();
    assert_eq!(
        shown,
        [
            ["1", "plan", "passed", "outcome", "pass", "outcome ready"],
            [
                "2",
                "implement",
                "passed",
                "outcome",
                "fail",
                "outcome passed, not ready"
            ],
        ]
        .map(|row| row.map(str::to_owned))
    );
}

#[test]
fn a_run_that_asked_passes_an_ask_shape_scorer_and_fails_an_outcome_scorer() {
    let mut setup = Setup::with_workflow("score-ask", STEPS);
    setup.calls(&[ask()]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "asleep")
    });
    scorer(&setup, "passed", PASSED_SCORER);
    scorer(&setup, "short-ask", SHORT_ASK_SCORER);
    scorer(
        &setup,
        "what-waits",
        "description = \"Says what waits.\"\non = \"ask\"\nkind = \"ask-shape\"\nexpect = [\"short\", \"whatWaits\"]\n",
    );

    let rows = scores(&setup, &[]);

    assert_eq!(
        rows.iter()
            .map(|row| [row[2].as_str(), row[3].as_str(), row[4].as_str()])
            .collect::<Vec<_>>(),
        [
            ["passed", "fail", "the run asked and sent no result"],
            ["short-ask", "pass", "1 ask(s) show short"],
            ["what-waits", "fail", "ask 1 lacks whatWaits"],
        ]
    );
}

#[test]
fn priory_score_names_a_scorer_the_factory_lacks() {
    let setup = scored_task("score-unknown");
    scorer(&setup, "passed", PASSED_SCORER);
    let factory = setup.dir.join("factory");

    let output = setup.priory(&["score", factory.to_str().unwrap(), "1", "--scorer", "gate"]);

    assert!(!output.status.success());
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        "priory score: no scorer gate in scorers/\n"
    );
}
