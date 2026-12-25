use super::*;

/// A batch over `ENG-40`, `ENG-41` and `ENG-43`, with task 1 held on `ENG-41` and `calls` queued
/// for the planner, task 2.
fn held_elsewhere(name: &str, calls: &[serde_json::Value]) -> Setup {
    let mut setup = batched(name);
    let mut other = requested(42);
    other.data["key"] = json!("linear:ENG-41");
    other.data["hold"] = json!({ "reason": "later" });
    setup.publish(&other.subject("linear:ENG-41"));
    setup.calls(calls);
    batch_add(&setup, &["ENG-40", "ENG-41", "ENG-43"]);
    setup.start();
    setup
}

/// The reply to the planner's first result.
fn first_reply(setup: &Setup) -> (String, bool) {
    setup.written("fake/tools.log");
    reply(&setup.replies()[0])
}

/// A plan of `ENG-40` and `ENG-43` that leaves `ENG-41` to `held`.
fn leaving_eng_41(held: serde_json::Value) -> serde_json::Value {
    let entries = [entry("e1", "ENG-40", &[]), entry("e3", "ENG-43", &["e1"])];
    planned(json!({ "title": "t", "entries": entries, "held": held }))
}

/// `held_elsewhere` with the plan that leaves `ENG-41` to task 1, at its go ask with no room to
/// start an entry. Returns the ask's id.
fn at_the_held_go(name: &str) -> (Setup, String) {
    let setup = held_elsewhere(
        name,
        &[leaving_eng_41(json!([{ "issue": "ENG-41", "task": 1 }]))],
    );
    let asks = setup.until("asks", |rows| rows.len() == 1);
    setup.memory(0);
    (setup, asks[0][0].clone())
}

#[test]
fn a_held_issue_left_out_or_planned_is_refused_with_the_way_to_list_it_in_held() {
    let entries = [entry("e1", "ENG-40", &[]), entry("e3", "ENG-43", &["e1"])];
    let left_out = held_elsewhere(
        "batch-held-left-out",
        &[planned(json!({ "title": "t", "entries": entries }))],
    );
    let planned_too = held_elsewhere(
        "batch-held-planned",
        &[planned(json!({ "title": "t", "entries": three_entries() }))],
    );

    assert_eq!(
        [first_reply(&left_out), first_reply(&planned_too)],
        [
            (
                "issue linear:ENG-41 of the batch is in no entry, no close and not in held; task 1 (held) holds it, so list it in held with task 1".to_owned(),
                true
            ),
            (
                "linear:ENG-41 already has task 1 (held); list it in held with task 1".to_owned(),
                true
            )
        ]
    );
}

#[test]
fn a_held_issue_no_task_holds_or_another_task_holds_is_refused() {
    let unheld = held_elsewhere(
        "batch-held-unheld",
        &[planned(json!({
            "title": "t",
            "entries": [entry("e1", "ENG-40", &[])],
            "held": [{ "issue": "ENG-41", "task": 1 }, { "issue": "ENG-43", "task": 1 }]
        }))],
    );
    let wrong = held_elsewhere(
        "batch-held-wrong",
        &[leaving_eng_41(json!([{ "issue": "ENG-41", "task": 7 }]))],
    );

    assert_eq!(
        [first_reply(&unheld), first_reply(&wrong)],
        [
            (
                "linear:ENG-43 is in held, but no active task holds it; put it in an entry or a close".to_owned(),
                true
            ),
            (
                "linear:ENG-41 is held by task 1 (held), not task 7".to_owned(),
                true
            )
        ]
    );
}

#[test]
fn a_plan_leaving_a_held_issue_to_its_task_shows_it_at_the_go_and_keeps_it_through_an_edit() {
    let (setup, _) = at_the_held_go("batch-held-go");

    let asks: serde_json::Value =
        serde_json::from_slice(&setup.priory(&["asks", "--json"]).stdout).unwrap();
    let ask = &asks["asks"][0];
    assert_eq!(
        ask["question"],
        "Start batch 1: 2 tasks from 3 issues, with 1 held by another task?"
    );
    let text = ask["text"].as_str().unwrap();
    assert!(
        text.ends_with("\n\nHeld by other tasks:\n\n- linear:ENG-41: task 1 (held)"),
        "{text}"
    );
    assert_eq!(
        batch_json(&setup, &["1"])["held"],
        json!([{ "issue": "ENG-41", "task": 1 }])
    );

    person(
        &setup,
        "batch",
        &["edit", "1", "--expected", "1", "--drop", "e3"],
    );

    assert_eq!(
        setup.rows("asks")[0][3],
        "Start batch 1: 1 task from 2 issues, with 1 held by another task?"
    );
    assert_eq!(
        batch_json(&setup, &["1"])["held"],
        json!([{ "issue": "ENG-41", "task": 1 }])
    );
}

#[test]
fn a_held_issue_whose_task_ends_before_the_go_starts_the_rest_and_names_the_gap() {
    let (setup, ask) = at_the_held_go("batch-held-ended");
    assert!(setup.priory(&["cancel", "1"]).status.success());
    setup.until("tasks", |rows| rows[0][4] == "dropped");

    person(&setup, "answer", &[&ask, "go", "--revision", "1"]);

    let mut tasks = setup.until("tasks", |rows| rows.len() == 4);
    tasks.sort_by_key(|row| row[0].parse::<i64>().unwrap());
    let keys: Vec<_> = tasks.iter().skip(2).map(|row| &*row[1]).collect();
    assert_eq!(keys, ["linear:ENG-40", "linear:ENG-43"]);
    let actions = setup.rows("actions");
    let start = actions
        .iter()
        .find(|row| row.iter().any(|cell| cell == "start-batch"))
        .unwrap();
    assert_eq!(
        start[8], "linear:ENG-41 is in no task: task 1 ended since the plan",
        "{actions:?}"
    );
}
