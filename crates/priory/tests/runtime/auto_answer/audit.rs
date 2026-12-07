//! The audit sample: one ask in `[auto_answer] audit` that auto would answer goes to a person, with
//! its confidence hidden until they answer (docs/daemon/waits.md).

use super::*;

/// Sets `[auto_answer] audit = <one_in>` in the setup's `factory.toml`.
fn audit(setup: &Setup, one_in: u32) {
    let settings = setup.dir.join("factory/factory.toml");
    let text = fs::read_to_string(&settings).unwrap();
    fs::write(
        &settings,
        format!("{text}\n[auto_answer]\naudit = {one_in}\n"),
    )
    .unwrap();
}

#[test]
fn every_second_eligible_ask_goes_to_a_person_with_its_confidence_hidden_until_answered() {
    let mut setup = auto_answering("audit-second", WORKFLOW, "high", "");
    audit(&setup, 2);
    setup.calls(&[
        confident_ask("high"),
        confident_ask("high"),
        result("passed"),
    ]);
    setup.publish(&requested(42));

    setup.start();

    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "asleep")
    });
    let asks = asks_json(&setup);
    let [first, second] = [&asks["asks"][0], &asks["asks"][1]];
    assert_eq!(
        [&first["answered_by"], &first["audit"]],
        [&json!("auto"), &json!(false)],
        "{asks}"
    );
    assert_eq!(
        [
            &second["state"],
            &second["audit"],
            &second["confidence"],
            &second["rationale"]
        ],
        [&json!("open"), &json!(true), &json!(null), &json!(null)],
        "{asks}"
    );
    assert_eq!(traced(&setup, "factory.ask.auto_answered").len(), 1);

    person(&setup, "answer", &["2", "postgres", "--revision", "1"]);

    setup.until("tasks", |rows| rows[0][4] == "done");
    let answered = &asks_json(&setup)["asks"][1];
    assert_eq!(
        [
            &answered["answer"],
            &answered["confidence"],
            &answered["rationale"]
        ],
        [&json!("postgres"), &json!("high"), &json!(RATIONALE)]
    );
}

#[test]
fn autopilot_leaves_an_audit_sample() {
    let mut setup = auto_answering("audit-pilot", WORKFLOW, "high", "");
    audit(&setup, 1);
    setup.calls(&[confident_ask("high"), result("passed")]);
    setup.publish(&requested(42));
    setup.start();
    waits_for_a_person(&setup);

    setup.autopilot_on(&["--for", "1h"]);

    assert_eq!(
        autopilot::left(&setup, "1"),
        "it is an audit sample of auto_answer"
    );
}

#[test]
fn an_audit_sample_of_a_hands_off_task_skips_its_lead() {
    let mut setup = hands_off("audit-lead", WORKFLOW);
    let trigger = setup.dir.join("factory/triggers/agent-label.toml");
    let with_level = fs::read_to_string(&trigger).unwrap() + "auto_answer = \"high\"\n";
    fs::write(&trigger, with_level).unwrap();
    audit(&setup, 1);
    setup.calls(&[confident_ask("high")]);
    setup.publish(&requested(42));

    setup.start();

    let ask = waits_for_a_person(&setup);
    assert_eq!(
        [&ask["routed_to"], &ask["audit"]],
        [&json!(null), &json!(true)]
    );
    assert_eq!(setup.rows("tasks").len(), 1, "no lead task");
}

#[test]
fn a_plan_auto_would_approve_can_be_the_audit_sample() {
    let mut setup = auto_answering("audit-plan", GRADED, "high", "intervention = \"plan\"\n");
    audit(&setup, 1);
    setup.calls(&[json!({ "name": "result", "arguments": {
        "outcome": "green", "summary": "Plan: add a flag",
        "confidence": "high", "rationale": RATIONALE
    } })]);
    setup.publish(&requested(42));

    setup.start();

    let ask = waits_for_a_person(&setup);
    assert_eq!(
        [&ask["step"], &ask["audit"], &ask["confidence"]],
        [&json!("plan"), &json!(true), &json!(null)]
    );
}
