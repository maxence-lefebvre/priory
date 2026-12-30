//! The asks Priory writes itself, and a human step's ask, name a recommendation where one option
//! only waits, and state no confidence, so no automatic answer takes them (docs/daemon/waits.md).

use super::*;

/// Ask `id` of `setup`, as `priory asks --json` lists it.
fn listed(setup: &Setup, id: &str) -> serde_json::Value {
    open_asks(setup)
        .into_iter()
        .find(|ask| ask["id"].to_string().trim_matches('"') == id)
        .unwrap_or_else(|| panic!("no open ask {id}: {:?}", open_asks(setup)))
}

/// Asserts that ask `id`, on a task at `auto_answer = "high"`, recommends `recommendation` with no
/// confidence, and that autopilot at `medium` leaves it for `why`.
fn left_open(setup: &Setup, id: &str, recommendation: serde_json::Value, why: &str) {
    let ask = listed(setup, id);
    assert_eq!(
        [
            &ask["recommendation"],
            &ask["confidence"],
            &ask["answered_by"]
        ],
        [&recommendation, &json!(null), &json!(null)],
        "{ask}"
    );
    assert_eq!(task_json(setup, "1")["auto_answer"], "high");

    setup.autopilot_on(&["--for", "1h", "--level", "medium"]);

    assert_eq!(autopilot::left(setup, id), why);
    assert!(traced(setup, "factory.ask.auto_answered").is_empty());
}

#[test]
fn a_ci_timeout_recommends_try_again_and_stays_open() {
    let setup = gated("daemon-ask-timeout");
    setup.edit("UPDATE tasks SET auto_answer = 'high'");
    setup.publish(&check(1, 1));
    stays_asleep_after(&setup, 2);

    setup.edit(
        "UPDATE waits SET created = strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-2 hours') WHERE id = 2",
    );

    setup.until("asks", |rows| rows.len() == 1);
    let why = "Priory asked it, not an agent";
    left_open(&setup, "ci-timeout-1-2", json!("try again"), why);
}

#[test]
fn an_uncalibrated_gate_recommends_grading_again_and_stays_open() {
    let (setup, _) = held_by_an_uncalibrated_judge("daemon-ask-gate", "name = \"demo\"\n");
    setup.edit("UPDATE tasks SET auto_answer = 'high'");

    let why = "Priory asked it, not an agent";
    left_open(&setup, "gate-1-1", json!("grade again"), why);
}

#[test]
fn an_issue_that_left_its_view_recommends_keep_and_stays_open() {
    let mut setup = Setup::new("daemon-ask-left");
    setup.memory(0);
    let source = linear_7("linear.issue.entered", &[]);
    let mut request = requested(42);
    request.data["key"] = json!("linear:ENG-7");
    request.data["source"] = json!(source.id.to_string());
    setup.publish(&source);
    setup.publish(&request);
    setup.start();
    setup.until("tasks", |rows| rows.len() == 1);
    setup.edit("UPDATE tasks SET auto_answer = 'high'");
    let mut left = linear_7("linear.issue.left", &[]);
    left.data["view"] = json!("My loop backlog");

    setup.publish(&left);

    setup.until("asks", |rows| rows.len() == 1);
    left_open(&setup, "1", json!("keep"), "Priory asked it, not an agent");
}

#[test]
fn a_human_step_that_recommends_an_option_stays_open_for_its_lead_or_person() {
    let workflow = OPEN_PR.replace(
        "options = [\"open\", \"stop\"]\n",
        "options = [\"open\", \"stop\"]\nrecommendation = \"open\"\nrationale = \"The tests pass\"\n",
    );
    let mut setup = auto_answering("daemon-ask-step", &workflow, "high", "");
    setup.calls(&[passed_with_evidence()]);
    setup.publish(&requested(42));

    setup.start();

    let ask = waits_for_a_person(&setup);
    assert_eq!(
        [&ask["step"], &ask["rationale"], &ask["routed_to"]],
        [&json!("approve-pr"), &json!("The tests pass"), &json!(null)],
        "{ask}"
    );
    left_open(
        &setup,
        "1",
        json!("open"),
        "step approve-pr approves irreversible step open-pr",
    );
}
