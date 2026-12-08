//! A `plan` task's green plan, graded at or above the task's `auto_answer` level, is approved by
//! `auto` when a person decides again before any irreversible step (docs/daemon/tools.md).

use super::*;

/// A green plan stated at `confidence`, with its rationale.
fn confident_plan(confidence: &str) -> serde_json::Value {
    json!({ "name": "result", "arguments": {
        "outcome": "green", "summary": "Plan: add a flag",
        "confidence": confidence, "rationale": RATIONALE
    } })
}

fn planned(name: &str, workflow: &str, level: &str) -> Setup {
    auto_answering(name, workflow, level, "intervention = \"plan\"\n")
}

#[test]
fn a_green_plan_at_the_tasks_level_is_approved_by_auto_and_moves_on() {
    let mut setup = planned("auto-plan-green", GRADED, "high");
    setup.calls(&[confident_plan("high")]);
    setup.publish(&requested(42));

    setup.start();

    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[3] == "regrade")
    });
    let ask = only_ask(&setup);
    assert_eq!(
        [
            &ask["step"],
            &ask["answer"],
            &ask["answered_by"],
            &ask["confidence"],
            &ask["rationale"]
        ],
        [
            &json!("plan"),
            &json!("approved"),
            &json!("auto"),
            &json!("high"),
            &json!(RATIONALE)
        ],
        "{ask}"
    );
    let records = traced(&setup, "factory.ask.auto_answered");
    assert_eq!(records.len(), 1, "{records:?}");
    assert_eq!(
        [&records[0]["data"]["option"], &records[0]["data"]["level"]],
        [&json!("approved"), &json!("high")]
    );
}

#[test]
fn a_plan_under_the_level_or_not_green_waits_for_a_person_with_its_confidence() {
    let mut medium = planned("auto-plan-medium", GRADED, "high");
    medium.calls(&[confident_plan("medium")]);
    medium.publish(&requested(42));
    let mut yellow = planned("auto-plan-yellow", GRADED, "medium");
    let mut graded_yellow = confident_plan("high");
    graded_yellow["arguments"]["outcome"] = json!("yellow");
    yellow.calls(&[graded_yellow]);
    yellow.publish(&requested(42));

    medium.start();
    yellow.start();

    let ask = waits_for_a_person(&medium);
    assert_eq!(
        [
            &ask["confidence"],
            &ask["rationale"],
            &ask["recommendation"]
        ],
        [&json!("medium"), &json!(RATIONALE), &json!("approved")]
    );
    assert_eq!(waits_for_a_person(&yellow)["step"], "plan");
}

#[test]
fn a_confidence_is_refused_without_a_grade_or_a_rationale() {
    let mut setup = Setup::with_workflow("auto-plan-refused", WORKFLOW);
    let mut passed = result("passed");
    passed["arguments"]["confidence"] = json!("high");
    passed["arguments"]["rationale"] = json!(RATIONALE);
    let mut bare = confident_plan("high");
    bare["arguments"]["rationale"] = json!(null);
    setup.calls(&[json!([passed, bare, result("passed")])]);
    setup.publish(&requested(42));

    setup.start();

    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "done")
    });
    let refused: Vec<(String, bool)> = setup.replies().iter().take(2).map(reply).collect();
    assert_eq!(
        refused,
        [
            (
                "a confidence goes only with a grade: red, yellow, green".to_owned(),
                true
            ),
            (
                "a confidence needs a rationale: one line on why".to_owned(),
                true
            ),
        ]
    );
}

#[test]
fn the_critic_reads_a_plan_auto_may_approve() {
    let mut setup = planned("auto-plan-critic", CRITICIZED, "high");
    critic(&setup, &["fail\nThe plan names no test."]);
    setup.calls(&[confident_plan("high")]);
    setup.publish(&requested(42));

    setup.start();

    let deadline = Instant::now() + Duration::from_secs(60);
    while !setup
        .typed()
        .iter()
        .any(|typed| typed.contains("The plan names no test."))
    {
        assert!(Instant::now() < deadline, "{:?}", setup.typed());
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(traced(&setup, "factory.ask.auto_answered").is_empty());
}
