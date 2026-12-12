//! The asks decision model: the daemon answers an eligible ask by `auto` only when a calibrated
//! model also says a person would pick the recommendation (docs/daemon/decisions.md#asks).

use super::*;

const ASKS: &str = "\n[decisions.asks]\nrun = \"decision\"\nkey_env = \"TYPESAFE_API_KEY\"\nevaluation = \"asks.eval.toml\"\ntimeout = \"2s\"\n";

/// The fake model's answers to the labeled asks: renames picked, drops not, at 0.95 or more.
const CALIBRATION: &str =
    "Rename\tpicked\tyes 0.97\tjev-1.14.0\nDrop\tpicked\tno 0.95\tjev-1.14.0\n";

/// Ten asks a person labeled: five renames whose recommendation they picked, five drops they did not.
fn asks_cases() -> String {
    let case = |name: &str, n: usize, question: &str, picked: bool| {
        format!(
            "[[cases]]\nname = \"{name}-{n}\"\nquestion = \"{question} {n}?\"\noptions = [\"yes\", \"no\"]\nrecommendation = \"yes\"\npicked = {picked}\n\n"
        )
    };
    (1..=5)
        .map(|n| {
            case("rename", n, "Rename the flag", true) + &case("drop", n, "Drop the table", false)
        })
        .collect()
}

/// A setup whose trigger sets `auto_answer = "<level>"` and whose factory, `head` then the asks
/// point, names the fake model. Calibrated when `calibrated`, the model then answers by `answers`.
fn weighing(name: &str, workflow: &str, head: &str, calibrated: bool, answers: &str) -> Setup {
    let setup = auto_answering(name, workflow, "high", "");
    let factory = setup.dir.join("factory");
    fs::write(factory.join("factory.toml"), format!("{head}{ASKS}")).unwrap();
    audit_one_in(&setup, u32::MAX);
    fs::write(factory.join("asks.eval.toml"), asks_cases()).unwrap();
    if calibrated {
        fs::write(factory.join("answers.tsv"), CALIBRATION).unwrap();
        let output = calibrate(&setup);
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(output.status.success(), "{output:?}");
        assert!(
            stdout.contains("10/10 labeled cases, 100%, needs 90%: calibrated"),
            "{stdout}"
        );
    }
    fs::write(factory.join("answers.tsv"), answers).unwrap();
    setup
}

fn calibrate(setup: &Setup) -> Exit {
    setup
        .command(env!("CARGO_BIN_EXE_priory"))
        .env(KEY.0, KEY.1)
        .args(["calibrate", "asks"])
        .arg(setup.dir.join("factory"))
        .output()
        .unwrap()
}

fn start(setup: &mut Setup) {
    setup.start_with(Path::new(env!("CARGO_BIN_EXE_priory")), &[KEY]);
}

/// The calls the fake model took, calibration included.
fn calls(setup: &Setup) -> usize {
    fs::read_to_string(setup.dir.join("factory/calls.log"))
        .unwrap_or_default()
        .lines()
        .count()
}

/// Whether the desk lists ask 1 for the person.
fn on_the_desk(setup: &Setup) -> bool {
    let desk: serde_json::Value =
        serde_json::from_slice(&setup.priory(&["desk", "--json"]).stdout).unwrap();
    desk["items"]
        .as_array()
        .unwrap()
        .iter()
        .any(|item| item["kind"] == "ask" && item["id"] == 1)
}

const DEMO: &str = "name = \"demo\"\n";

#[test]
fn both_confidences_at_their_levels_answer_the_ask_by_auto() {
    let answers = "Which database?\tpicked\tyes 0.97\tjev-1.14.0\n";
    let mut setup = weighing("asks-both-high", WORKFLOW, DEMO, true, answers);
    setup.calls(&[confident_ask("high"), result("passed")]);
    setup.publish(&requested(42));

    start(&mut setup);

    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "done")
    });
    assert_eq!(only_ask(&setup)["answered_by"], "auto");
    assert_eq!(traced(&setup, "factory.ask.auto_answered").len(), 1);
    let decided = setup.until_decided(1);
    assert_eq!(
        [
            &decided[0]["point"],
            &decided[0]["item"],
            &decided[0]["acted"],
            &decided[0]["choice"],
            &decided[0]["probability"]
        ],
        [
            &json!("asks"),
            &json!("1"),
            &json!(true),
            &json!("yes"),
            &json!(0.97)
        ],
        "{decided:?}"
    );
}

#[test]
fn the_model_under_its_threshold_leaves_the_ask_to_a_person() {
    let answers = "Which database?\tpicked\tyes 0.6\tjev-1.14.0\n";
    let mut setup = weighing("asks-under", WORKFLOW, DEMO, true, answers);
    setup.calls(&[confident_ask("high")]);
    setup.publish(&requested(42));

    start(&mut setup);

    let decided = setup.until_decided(1);
    assert_eq!(
        [&decided[0]["acted"], &decided[0]["why"]],
        [&json!(false), &json!("under the threshold 0.9")]
    );
    waits_for_a_person(&setup);
    assert!(on_the_desk(&setup));
}

#[test]
fn a_failed_or_slow_model_leaves_the_ask_to_a_person() {
    let cases = [
        (
            "asks-failed",
            "Nothing\tpicked\tyes 0.97\tjev-1.14.0\n",
            "it exited 1",
        ),
        (
            "asks-slow",
            "Which database?\tsleep\t5\tjev-1.14.0\n",
            "it ran past 2s",
        ),
    ];
    for (name, answers, why) in cases {
        let mut setup = weighing(name, WORKFLOW, DEMO, true, answers);
        setup.calls(&[confident_ask("high")]);
        setup.publish(&requested(42));

        start(&mut setup);

        let decided = setup.until_decided(1);
        assert_eq!(decided[0]["called"], true, "{decided:?}");
        assert!(
            decided[0]["why"].as_str().unwrap().starts_with(why),
            "{decided:?}"
        );
        waits_for_a_person(&setup);
        assert!(on_the_desk(&setup), "{name}");
    }
}

#[test]
fn an_ineligible_ask_never_reaches_the_model() {
    let answers = "Which database?\tpicked\tyes 0.97\tjev-1.14.0\n";
    let mut irreversible = weighing("asks-irreversible", AUTONOMOUS, DEMO, true, answers);
    irreversible.calls(&[confident_ask("high")]);
    let targets = "name = \"demo\"\n\n[asks.targets]\nops = \"ops\"\n";
    let mut command = weighing("asks-command", STEPS, targets, true, answers);
    fs::create_dir_all(command.dir.join("factory/ops")).unwrap();
    let mut ask = command_ask(json!({ "argv": ["./go"], "target": "ops" }));
    ask["arguments"]["confidence"] = json!("high");
    ask["arguments"]["rationale"] = json!("the fix is tested");
    command.calls(&[ask]);

    for setup in [&mut irreversible, &mut command] {
        setup.publish(&requested(42));
        start(setup);

        waits_for_a_person(setup);
        assert!(on_the_desk(setup));
        assert_eq!(calls(setup), 10, "only the calibration called the model");
        assert!(setup.decided().is_empty());
    }
}

#[test]
fn an_uncalibrated_model_is_not_called_and_leaves_the_ask_to_a_person() {
    let answers = "Which database?\tpicked\tyes 0.97\tjev-1.14.0\n";
    let mut setup = weighing("asks-uncalibrated", WORKFLOW, DEMO, false, answers);
    setup.calls(&[confident_ask("high")]);
    setup.publish(&requested(42));

    start(&mut setup);

    let decided = setup.until_decided(1);
    assert_eq!(decided[0]["called"], false);
    assert!(
        decided[0]["why"]
            .as_str()
            .unwrap()
            .starts_with("not calibrated"),
        "{decided:?}"
    );
    waits_for_a_person(&setup);
    assert_eq!(calls(&setup), 0);
}

#[test]
fn a_yes_to_a_recommendation_the_person_did_not_pick_fails_the_calibration() {
    let setup = weighing("asks-miss", WORKFLOW, DEMO, false, "");
    let missing = CALIBRATION.replace("Drop\tpicked\tno 0.95", "Drop\tpicked\tyes 0.95");
    fs::write(setup.dir.join("factory/answers.tsv"), missing).unwrap();

    let output = calibrate(&setup);

    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains(
            "not calibrated: it said the person would pick the recommendation of drop-1, drop-2, \
             drop-3, drop-4, drop-5 at the threshold"
        ),
        "{stdout}"
    );
    let record = setup
        .trace()
        .into_iter()
        .find(|record| record["type"] == "factory.decision.calibrated")
        .unwrap();
    assert_eq!(record["data"]["point"], "asks");
    assert_eq!(record["data"]["misses"].as_array().map(Vec::len), Some(5));
}
