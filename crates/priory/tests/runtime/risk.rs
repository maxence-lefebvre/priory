use super::*;

/// `OPEN_PR` with a `risk` step between the implementation and its `approve-pr` ask.
fn risked() -> String {
    OPEN_PR.replace("passed = \"approve-pr\"", "passed = \"risk\"")
        + r#"
[[steps]]
id = "risk"
decides = "model"
agent = "implementer"
prompt = "Grade the change's merge risk low, medium or high."
effect = "reversible"
next = { low = "approve-pr", medium = "approve-pr", high = "approve-pr" }
"#
}

#[test]
fn a_risk_step_stores_its_verdict_on_the_task_and_its_result() {
    let mut setup = Setup::with_workflow("risk-verdict", &risked());
    setup.calls(&[passed_with_evidence(), verdict("medium")]);
    setup.publish(&requested(42));

    setup.start();

    setup.until("asks", |rows| rows.len() == 1);
    let task = task_json(&setup, "1");
    let expected = json!({
        "verdict": "medium",
        "ask": "medium: does what the issue asks",
        "blast_radius": "low: one widget",
        "verification": "medium: a test draws the box",
        "rollback": "low: one revert",
        "detection": "low: the widget test fails",
    });
    assert_eq!(task["merge_risk"], expected, "{task}");
    assert_eq!(task["results"][1]["merge_risk"], expected, "{task}");
}

#[test]
fn a_risk_verdict_below_its_highest_line_or_with_a_tab_in_a_line_is_refused() {
    let mut setup = Setup::with_workflow("risk-refused", &risked());
    let mut lowered = verdict("medium");
    lowered["arguments"]["outcome"] = json!("low");
    let mut tabbed = verdict("low");
    tabbed["arguments"]["risk"]["rollback"] = json!("low: one\trevert");
    setup.calls(&[passed_with_evidence(), lowered, tabbed]);
    setup.publish(&requested(42));

    setup.start();

    let deadline = Instant::now() + Duration::from_secs(60);
    while setup.replies().len() < 3 {
        assert!(Instant::now() < deadline, "{:?}", setup.replies());
        std::thread::sleep(Duration::from_millis(50));
    }
    let replies = setup.replies();
    assert_eq!(
        reply(&replies[1]),
        (
            "outcome low must be the highest level of risk's lines: medium".to_owned(),
            true
        )
    );
    assert_eq!(
        reply(&replies[2]),
        (
            "risk must be an object with one line per dimension, ask, blast_radius, verification, rollback, detection, each its level, a colon and why, on one line".to_owned(),
            true
        )
    );
    assert_eq!(task_json(&setup, "1")["merge_risk"], json!(null));
}

#[test]
fn the_approve_pr_ask_shows_its_tasks_merge_risk_and_asks_filter_by_it() {
    let mut setup = Setup::with_workflow("risk-ask", &risked());
    setup.calls(&[passed_with_evidence(), verdict("medium")]);
    setup.publish(&requested(42));

    setup.start();

    setup.until("asks", |rows| rows.len() == 1);
    let ask = &asks_json(&setup)["asks"][0];
    assert_eq!(ask["risk"], json!(["irreversible", "medium"]), "{ask}");
    assert_eq!(
        ask["merge_risk"]["verification"], "medium: a test draws the box",
        "{ask}"
    );
    assert_eq!(
        ask["text"],
        "Merge risk: medium\n\n- ask: medium: does what the issue asks\n- blast_radius: low: one widget\n- verification: medium: a test draws the box\n- rollback: low: one revert\n- detection: low: the widget test fails"
    );
    let listed = |risk: &str| -> usize {
        let output = setup.priory(&["asks", "--all", "--json", "--risk", risk]);
        assert!(output.status.success(), "{output:?}");
        serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap()["asks"]
            .as_array()
            .unwrap()
            .len()
    };
    assert_eq!([listed("medium"), listed("low"), listed("high")], [1, 0, 0]);
    let text = String::from_utf8(setup.priory(&["asks"]).stdout).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(
        lines[0].split('\t').rev().take(2).collect::<Vec<_>>(),
        ["risk_estimate", "merge_risk"],
        "{text}"
    );
    // No task reached the step yet, so the ask has no History line.
    assert!(
        lines[1].ends_with("\tmedium: does what the issue asks; low: one widget; medium: a test draws the box; low: one revert; low: the widget test fails\t-"),
        "{text}"
    );
}

#[test]
fn a_hands_off_tasks_approval_reaches_the_person_even_on_a_low_merge_risk() {
    let mut setup = hands_off("hands-off-low-risk", &risked());
    setup.calls(&[passed_with_evidence(), verdict("low")]);
    setup.publish(&requested(42));

    setup.start();

    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "asleep")
    });
    let ask = &asks_json(&setup)["asks"][0];
    assert_eq!(
        [&ask["routed_to"], &ask["merge_risk"]["verdict"]],
        [&json!(null), &json!("low")],
        "{ask}"
    );
    assert_eq!(setup.rows("tasks").len(), 1, "no lead task");
}
