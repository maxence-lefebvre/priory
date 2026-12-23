use super::*;

/// A decision scorer on the diff whose model is `scripts/decide`, with its key in `TYPESAFE_API_KEY`.
const CHEAP: &str = "description = \"Does what was asked, cheaply.\"\non = \"diff\"\nkind = \"decision\"\nrun = \"scripts/decide\"\nkey_env = \"TYPESAFE_API_KEY\"\nevaluation = \"cheap.eval.toml\"\nagreement = 0.5\ndaily_calls = 2\n";

/// A decision model that keeps the question it read in `asked.json`. It prints `fails.json` for a
/// case that asks to break something, when that file exists, and `answers.json` otherwise.
const DECIDE: &str = "#!/bin/sh\ninput=$(cat)\nprintf '%s' \"$input\" > asked.json\ncase \"$input\" in *'Break it.'*) [ -f fails.json ] && { cat fails.json; exit 0; } ;; esac\n[ -f answers.json ] || { echo \"no answers\" >&2; exit 1; }\ncat answers.json\n";

/// Task 1 as `committed_task` makes it, with the decision scorer `cheap`, its model and ten labeled
/// cases: five ask to fix a crash and pass, five ask to break it and fail.
fn cheap_task(name: &str) -> Setup {
    let (setup, _) = committed_task(name);
    let factory = setup.dir.join("factory");
    scorer(&setup, "cheap", CHEAP);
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
    setup
}

/// Makes the model answer `choice` at `probability`, to the scored change or, as `file`, to the
/// cases that ask to break something.
fn answer(setup: &Setup, file: &str, choice: &str, probability: f64) {
    let answer = json!({
        "model": "jev-1.14.0",
        "answers": { "does": { "type": "noul", "choice": choice, "probabilities": { choice: probability } } },
        "usage": { "input_tokens": 120 },
    });
    fs::write(setup.dir.join("factory").join(file), answer.to_string()).unwrap();
}

/// `priory <args>` with the model's key set.
fn with_key(setup: &Setup, args: &[&str]) -> std::process::Output {
    setup
        .command(env!("CARGO_BIN_EXE_priory"))
        .env("TYPESAFE_API_KEY", "test-key")
        .args(args)
        .output()
        .unwrap()
}

/// `priory score 1 --scorer cheap` with the key set, as each run's verdict and reason.
fn cheap_scores(setup: &Setup) -> Vec<[String; 2]> {
    let factory = setup.dir.join("factory");
    let output = with_key(
        setup,
        &[
            "score",
            factory.to_str().unwrap(),
            "1",
            "--scorer",
            "cheap",
            "--json",
        ],
    );
    assert!(output.status.success(), "{output:?}");
    let shown: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    shown["scores"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| ["verdict", "reason"].map(|field| row[field].as_str().unwrap().to_owned()))
        .collect()
}

fn calibrate(setup: &Setup) -> std::process::Output {
    let factory = setup.dir.join("factory");
    with_key(
        setup,
        &["score", factory.to_str().unwrap(), "--calibrate", "cheap"],
    )
}

fn answered(setup: &Setup) -> Vec<serde_json::Value> {
    setup
        .trace()
        .into_iter()
        .filter(|record| record["type"] == "factory.decision.answered")
        .map(|record| record["data"].clone())
        .collect()
}

#[test]
fn a_calibrated_decision_scorer_passes_or_fails_a_change_by_its_answer_and_an_unsure_one_gives_no_score()
 {
    let setup = cheap_task("decision-scorer");
    answer(&setup, "answers.json", "yes", 0.97);
    answer(&setup, "fails.json", "no", 0.97);
    let calibrated = calibrate(&setup);

    let sure = cheap_scores(&setup);
    answer(&setup, "answers.json", "yes", 0.6);
    let unsure = cheap_scores(&setup);

    assert!(calibrated.status.success(), "{calibrated:?}");
    assert!(
        String::from_utf8_lossy(&calibrated.stdout)
            .ends_with("agreement: 10/10 labeled cases, 100%, needs 50%: calibrated\n"),
        "{calibrated:?}"
    );
    assert_eq!(
        sure,
        [
            ["pass", "the decision model answered yes at 0.97"],
            ["not applicable", "the result names no commit"]
        ]
    );
    assert_eq!(
        unsure[0],
        [
            "error",
            "no score: unsure: yes at 0.6, under the threshold 0.9"
        ]
    );
    let asked: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(setup.dir.join("factory/asked.json")).unwrap())
            .unwrap();
    assert_eq!(asked["questions"]["does"]["type"], "noul");
    assert!(
        asked["state"]["untrusted"]["diff"]
            .as_str()
            .unwrap()
            .contains("a.txt"),
        "{asked}"
    );
    let records = answered(&setup);
    let shown: Vec<_> = records
        .iter()
        .map(|record| {
            (
                record["point"].clone(),
                record["scorer"].clone(),
                record["item"].clone(),
                record["called"].clone(),
                record["acted"].clone(),
                record["probability"].clone(),
            )
        })
        .collect();
    assert_eq!(
        shown,
        [
            (
                json!("scorer"),
                json!("cheap"),
                json!("1"),
                json!(true),
                json!(true),
                json!(0.97)
            ),
            (
                json!("scorer"),
                json!("cheap"),
                json!("1"),
                json!(true),
                json!(false),
                json!(0.6)
            ),
        ],
        "one record per call, none for the run without a commit"
    );
    assert_eq!(records[0]["model"], "jev-1.14.0");
    assert_eq!(
        records[1]["why"],
        "unsure: yes at 0.6, under the threshold 0.9"
    );
    let scored = scored_records(&setup);
    assert_eq!(scored[0]["data"]["model"], "jev-1.14.0");
    assert_eq!(scored[0]["data"]["cases"], 10);
}

#[test]
fn an_uncalibrated_decision_scorer_gives_no_score_with_its_reason_and_calls_no_model() {
    let setup = cheap_task("decision-scorer-uncalibrated");
    answer(&setup, "answers.json", "yes", 0.97);

    let scores = cheap_scores(&setup);

    assert_eq!(
        scores[0],
        [
            "error",
            "no score: not calibrated: no calibration for this command, threshold and cases: run priory score --calibrate cheap"
        ]
    );
    assert!(
        !setup.dir.join("factory/asked.json").exists(),
        "an uncalibrated scorer called its model"
    );
    let records = answered(&setup);
    assert_eq!(records.len(), 1);
    assert_eq!(records[0]["called"], false);
    assert_eq!(
        records[0]["why"],
        "not calibrated: no calibration for this command, threshold and cases: run priory score --calibrate cheap"
    );
}

#[test]
fn a_costly_miss_leaves_a_decision_scorer_uncalibrated_and_calls_past_daily_calls_give_no_score() {
    let setup = cheap_task("decision-scorer-caps");
    answer(&setup, "answers.json", "yes", 0.97);

    let missed = calibrate(&setup);
    let uncalibrated = cheap_scores(&setup);
    answer(&setup, "fails.json", "no", 0.97);
    let calibrated = calibrate(&setup);
    let first = cheap_scores(&setup);
    let second = cheap_scores(&setup);
    let spent = cheap_scores(&setup);

    assert!(
        String::from_utf8_lossy(&missed.stdout).ends_with(
            "agreement: 5/10 labeled cases, 50%, needs 50%: not calibrated: it passed c5, c6, c7, c8, c9 at the threshold\n"
        ),
        "{missed:?}"
    );
    assert_eq!(
        uncalibrated[0],
        [
            "error",
            "no score: not calibrated: it passed a change a person failed"
        ]
    );
    assert!(calibrated.status.success(), "{calibrated:?}");
    assert_eq!(first[0][0], "pass");
    assert_eq!(second[0][0], "pass");
    assert_eq!(
        spent[0],
        ["error", "no score: the day's 2 calls are spent"],
        "calibration calls do not count toward daily_calls"
    );
}
