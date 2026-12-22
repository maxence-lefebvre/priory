use super::*;

const KEY: (&str, &str) = ("TYPESAFE_API_KEY", "test-key");

/// A decision scorer on the diff whose model is `scripts/decide`, with `extra` lines added.
fn cheap(extra: &str) -> String {
    format!(
        "description = \"Does what was asked, cheaply.\"\non = \"diff\"\nkind = \"decision\"\nrun = \"scripts/decide\"\nkey_env = \"TYPESAFE_API_KEY\"\nevaluation = \"cheap.eval.toml\"\nagreement = 0.5\n{extra}"
    )
}

/// A decision model that answers the labeled cases from `answers.json` and `fails.json`. For a
/// gated change it appends a line to `calls.log`, waits for `go` while `wait` exists, sleeps 3s
/// while `slow` exists, and prints `gated.json`.
const DECIDE: &str = "#!/bin/sh\ninput=$(cat)\ncase \"$input\" in\n  *'Break it.'*) cat fails.json; exit 0 ;;\n  *'Fix the crash.'*) cat answers.json; exit 0 ;;\nesac\necho called >> calls.log\nif [ -f wait ]; then while [ ! -f go ]; do sleep 0.1; done; fi\n[ -f slow ] && sleep 3\ncat gated.json\n";

/// A setup at `GATED_STEP` gated by the decision scorer `cheap`, with `extra` in its file, ten
/// labeled cases and its model. It is calibrated when `calibrated` is true.
fn gated(name: &str, extra: &str, calibrated: bool) -> Setup {
    let setup = Setup::with_workflow(name, &GATED_STEP.replace("check", "cheap"));
    let factory = setup.dir.join("factory");
    scorer(&setup, "cheap", &cheap(extra));
    let cases: String = (0..10)
        .map(|n| {
            let (request, verdict) = if n < 5 {
                ("Fix the crash.", "pass")
            } else {
                ("Break it.", "fail")
            };
            format!("[[cases]]\nname = \"c{n}\"\nrequest = \"{request}\"\ndiff = \"+fix\"\nverdict = \"{verdict}\"\n")
        })
        .collect();
    fs::write(factory.join("scorers/cheap.eval.toml"), cases).unwrap();
    fs::create_dir_all(factory.join("scripts")).unwrap();
    fs::write(factory.join("scripts/decide"), DECIDE).unwrap();
    fs::set_permissions(
        factory.join("scripts/decide"),
        fs::Permissions::from_mode(0o755),
    )
    .unwrap();
    answer(&setup, "answers.json", "yes", 0.97);
    answer(&setup, "fails.json", "no", 0.97);
    if calibrated {
        let output = setup
            .command(env!("CARGO_BIN_EXE_priory"))
            .env(KEY.0, KEY.1)
            .args(["score", factory.to_str().unwrap(), "--calibrate", "cheap"])
            .output()
            .unwrap();
        assert!(
            String::from_utf8_lossy(&output.stdout).ends_with(": calibrated\n"),
            "{output:?}"
        );
    }
    setup
}

/// Makes the model answer `choice` at `probability` in `file` of the factory.
fn answer(setup: &Setup, file: &str, choice: &str, probability: f64) {
    let answer = json!({
        "model": "jev-1.14.0",
        "answers": { "does": { "type": "noul", "choice": choice, "probabilities": { choice: probability } } },
        "usage": { "input_tokens": 120 },
    });
    fs::write(setup.dir.join("factory").join(file), answer.to_string()).unwrap();
}

/// Starts the daemon with the model's key and has task `task` of issue `issue` send `passed` with
/// a commit of `file`, once.
fn send(setup: &mut Setup, task: i64, issue: u64, file: &str) {
    setup.hold("hold-call");
    setup.publish(&requested(issue));
    if setup.daemon.is_none() {
        setup.start_with(Path::new(env!("CARGO_BIN_EXE_priory")), &[KEY]);
    }
    setup.until("runs", |rows| rows.len() == task as usize);
    let commit = setup.commit(task, file);
    setup.calls(&[json!({ "name": "result", "arguments": {
        "outcome": "passed", "summary": "Adds the file.", "commit": commit
    } })]);
    setup.release("hold-call");
}

/// The `n`th ask, once it exists.
fn ask(setup: &Setup, n: usize) -> serde_json::Value {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let asks = asks_json(setup);
        if let Some(ask) = asks["asks"].as_array().and_then(|asks| asks.get(n)) {
            return ask.clone();
        }
        assert!(Instant::now() < deadline, "no ask {n}: {asks}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn answered(setup: &Setup) -> Vec<serde_json::Value> {
    setup
        .trace()
        .into_iter()
        .filter(|record| record["type"] == "factory.decision.answered")
        .map(|record| record["data"].clone())
        .collect()
}

fn model_calls(setup: &Setup) -> usize {
    fs::read_to_string(setup.dir.join("factory/calls.log"))
        .unwrap_or_default()
        .lines()
        .count()
}

/// Task 1's result held on an ask by the scorer `cheap`: asserts the ask names `line` and `next`,
/// that no result is stored and the task is not done, and returns the answered records.
fn held(setup: &mut Setup, line: &str, next: &str) -> Vec<serde_json::Value> {
    send(setup, 1, 42, "a.txt");

    let ask = ask(setup, 0);

    let question = ask["question"].as_str().unwrap();
    assert!(question.contains(line), "{question}");
    assert!(question.contains(next), "{question}");
    assert!(!question.contains("is not calibrated"), "{question}");
    assert_eq!(ask["options"], json!(["grade again", "let it through"]));
    assert_eq!(results(setup), 0, "a held result is never stored");
    assert_ne!(setup.rows("tasks")[0][4], "done");
    let scores = gate_scores(setup);
    assert_eq!(
        [&scores[0][0], &scores[0][1]],
        [&json!("cheap"), &json!("error")]
    );
    answered(setup)
}

#[test]
fn a_calibrated_yes_in_a_gate_stores_the_result_and_writes_its_answered_record() {
    let mut setup = gated("decision-gate-pass", "", true);
    answer(&setup, "gated.json", "yes", 0.97);
    send(&mut setup, 1, 42, "a.txt");

    setup.until("tasks", |rows| rows[0][4] == "done");

    assert_eq!(results(&setup), 1);
    assert_eq!(model_calls(&setup), 1);
    let scores = gate_scores(&setup);
    assert_eq!(
        scores,
        [[
            json!("cheap"),
            json!("pass"),
            json!("the decision model answered yes at 0.97"),
            json!("passed")
        ]]
    );
    let records = answered(&setup);
    assert_eq!(records.len(), 1, "{records:?}");
    let shown = [
        "point",
        "scorer",
        "called",
        "acted",
        "choice",
        "probability",
        "model",
    ]
    .map(|field| records[0][field].clone());
    assert_eq!(
        shown,
        [
            json!("scorer"),
            json!("cheap"),
            json!(true),
            json!(true),
            json!("yes"),
            json!(0.97),
            json!("jev-1.14.0")
        ]
    );
    assert_eq!(records[0]["item"], "1", "the record names the gated run");
    let scored = scored_records(&setup);
    assert_eq!(scored[0]["data"]["model"], "jev-1.14.0");
    assert_eq!(scored[0]["data"]["cases"], 10);
}

#[test]
fn a_calibrated_no_in_a_gate_refuses_the_result() {
    let mut setup = gated("decision-gate-fail", "", true);
    answer(&setup, "gated.json", "no", 0.97);
    send(&mut setup, 1, 42, "a.txt");

    let deadline = Instant::now() + Duration::from_secs(60);
    while setup.typed().len() < 2 {
        assert!(Instant::now() < deadline, "no refusal: {:?}", setup.typed());
        std::thread::sleep(Duration::from_millis(50));
    }

    assert_eq!(
        setup.typed()[1],
        format!(
            "The gate refused outcome passed. cheap: the decision model answered no at 0.97. Fix it, then send the result again. A second refusal in this run goes to a person.\n{IMPLEMENT_ENDING}\n"
        )
    );
    assert_eq!(results(&setup), 0);
    assert_eq!(answered(&setup)[0]["acted"], true);
}

#[test]
fn an_uncalibrated_decision_scorer_holds_the_result_and_asks_for_a_calibration() {
    let mut setup = gated("decision-gate-uncalibrated", "", false);
    answer(&setup, "gated.json", "yes", 0.97);

    let records = held(
        &mut setup,
        "cheap gave no score: not calibrated: no calibration for this command, threshold and cases",
        "Calibrate it with priory score --calibrate, then grade again",
    );

    assert_eq!(model_calls(&setup), 0);
    assert_eq!(records.len(), 1);
    assert_eq!(records[0]["called"], false);
}

#[test]
fn an_unsure_answer_holds_the_result_and_asks_a_person_to_read_the_change() {
    let mut setup = gated("decision-gate-unsure", "", true);
    answer(&setup, "gated.json", "yes", 0.6);

    let records = held(
        &mut setup,
        "cheap gave no score: unsure: yes at 0.6, under the threshold 0.9",
        "Read the change: the model was not sure enough to grade it",
    );

    assert_eq!(model_calls(&setup), 1);
    assert_eq!(
        [&records[0]["called"], &records[0]["acted"]],
        [&json!(true), &json!(false)]
    );
}

#[test]
fn a_model_past_its_timeout_holds_the_result_and_asks_to_check_the_model() {
    let mut setup = gated("decision-gate-timeout", "timeout = \"1s\"\n", true);
    answer(&setup, "gated.json", "yes", 0.97);
    fs::write(setup.dir.join("factory/slow"), "").unwrap();

    let records = held(
        &mut setup,
        "cheap gave no score: it ran past 1s",
        "Check its model command, key and timeout, then grade again",
    );

    assert_eq!(records[0]["why"], "it ran past 1s");
}

#[test]
fn two_gates_at_the_daily_cap_minus_one_make_one_call_and_the_other_holds() {
    // Task 1's call stays open while task 2 runs and asks. A slow machine can take longer than the
    // 5s default, so the call gets the most a decision scorer allows.
    let mut setup = gated(
        "decision-gate-cap",
        "daily_calls = 1\ntimeout = \"30s\"\n",
        true,
    );
    answer(&setup, "gated.json", "yes", 0.97);
    fs::write(setup.dir.join("factory/wait"), "").unwrap();
    send(&mut setup, 1, 42, "a.txt");
    let deadline = Instant::now() + Duration::from_secs(60);
    while model_calls(&setup) < 1 {
        assert!(Instant::now() < deadline, "task 1's gate never called");
        std::thread::sleep(Duration::from_millis(50));
    }

    send(&mut setup, 2, 43, "b.txt");
    let ask = ask(&setup, 0);
    fs::write(setup.dir.join("factory/go"), "").unwrap();
    setup.until("tasks", |rows| rows[0][4] == "done");

    assert_eq!(
        model_calls(&setup),
        1,
        "the second gate called past the cap"
    );
    let question = ask["question"].as_str().unwrap();
    assert!(
        question.contains("cheap gave no score: the day's 1 calls are spent"),
        "{question}"
    );
    assert!(
        question.contains("Raise its daily_calls or wait until tomorrow, then grade again"),
        "{question}"
    );
    assert_eq!(results(&setup), 1, "only task 1's result is stored");
    assert_ne!(setup.rows("tasks")[1][4], "done");
}
