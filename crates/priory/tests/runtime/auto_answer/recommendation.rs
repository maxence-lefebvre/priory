//! With a confidence, an ask's recommendation is one of its options. The tool takes an option
//! followed by its why, and moves the why out of the recommendation (docs/reference/tools.md).

use super::*;

/// `ask()`, whose recommendation is `sqlite: one file`, stated at `confidence` with no rationale.
fn with_its_why(confidence: &str) -> serde_json::Value {
    let mut ask = ask();
    ask["arguments"]["confidence"] = json!(confidence);
    ask["arguments"]
        .as_object_mut()
        .unwrap()
        .remove("rationale");
    ask
}

#[test]
fn an_option_and_its_why_are_answered_by_auto_with_the_why_as_the_rationale() {
    let mut setup = auto_answering("auto-why", WORKFLOW, "high", "");
    setup.calls(&[with_its_why("high"), result("passed")]);
    setup.publish(&requested(42));

    setup.start();

    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "done")
    });
    let ask = only_ask(&setup);
    assert_eq!(
        [
            &ask["recommendation"],
            &ask["answer"],
            &ask["answered_by"],
            &ask["rationale"]
        ],
        [
            &json!("sqlite"),
            &json!("sqlite"),
            &json!("auto"),
            &json!("one file")
        ],
        "{ask}"
    );
}

#[test]
fn an_option_and_its_why_with_a_rationale_add_the_why_to_the_text() {
    let mut setup = auto_answering("auto-why-text", WORKFLOW, "high", "");
    let mut ask = with_its_why("medium");
    ask["arguments"]["rationale"] = json!(RATIONALE);
    ask["arguments"]["text"] = json!("Both run here.\n");
    setup.calls(&[ask]);
    setup.publish(&requested(42));

    setup.start();

    let ask = waits_for_a_person(&setup);
    assert_eq!(
        [&ask["recommendation"], &ask["rationale"], &ask["text"]],
        [
            &json!("sqlite"),
            &json!(RATIONALE),
            &json!("Both run here.\n\none file")
        ],
        "{ask}"
    );
}
