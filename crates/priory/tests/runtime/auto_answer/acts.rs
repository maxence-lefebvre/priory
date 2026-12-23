//! An option that says a person did something is theirs to pick: no automatic answer picks it
//! (docs/daemon/waits.md).

use super::autopilot::left;
use super::*;

/// An ask at high confidence that recommends `recommendation`, one of its two options.
fn recommending(recommendation: &str) -> serde_json::Value {
    let mut ask = confident_ask("high");
    ask["arguments"]["options"] = json!([recommendation, "wait for the close"]);
    ask["arguments"]["recommendation"] = json!(recommendation);
    ask
}

#[test]
fn autopilot_leaves_an_ask_whose_recommendation_says_a_person_closed_a_pull_request() {
    let mut setup = Setup::with_workflow("pilot-act", WORKFLOW);
    setup.calls(&[
        recommending("I closed #8: send the result for #7"),
        result("passed"),
    ]);
    setup.publish(&requested(42));
    setup.start();
    waits_for_a_person(&setup);

    setup.autopilot_on(&["--for", "1h"]);

    assert_eq!(
        left(&setup, "1"),
        "its recommended option says a person did something"
    );
    assert_eq!(setup.rows("tasks")[0][4], "asleep");
}

#[test]
fn auto_answer_leaves_an_ask_whose_recommendation_says_a_person_ran_a_command() {
    let mut setup = auto_answering("auto-act", WORKFLOW, "high", "");
    setup.calls(&[recommending("I ran the migration"), result("passed")]);
    setup.publish(&requested(42));

    setup.start();

    // `waits_for_a_person` fails on an ask that `auto` answered.
    waits_for_a_person(&setup);
}
