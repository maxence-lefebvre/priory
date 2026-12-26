use super::*;

/// What `priory say` printed for a task that has not started, and the prompt id it names.
fn kept(setup: &Setup, text: &str) -> String {
    let said = setup.priory(&["say", "1", text]);
    assert!(said.status.success(), "{said:?}");
    let out = String::from_utf8_lossy(&said.stdout).into_owned();
    assert!(
        out.starts_with("task 1 has not started: its first run reads it"),
        "{out}"
    );
    let at = out.find("(prompt ").unwrap() + "(prompt ".len();
    out[at..].split(';').next().unwrap().to_owned()
}

fn shown(setup: &Setup) -> serde_json::Value {
    let shown = setup.priory(&["task", "1", "--json"]);
    serde_json::from_slice(&shown.stdout).unwrap()
}

#[test]
fn a_say_to_a_task_that_has_not_started_reaches_its_first_run_once_in_order_unless_taken_back() {
    let mut setup = queued_without_room("kept-says");
    kept(&setup, "Read the design note first.");
    let dropped = kept(&setup, "Never mind this one.");
    kept(&setup, "Then keep the diff small.");

    let refused = setup.priory(&["unsay", "1", "999"]);
    assert!(!refused.status.success(), "{refused:?}");
    let unsaid = setup.priory(&["unsay", "1", &dropped]);
    assert!(unsaid.status.success(), "{unsaid:?}");
    let task = shown(&setup);
    let saids: Vec<&str> = task["prompts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|prompt| prompt["said"].as_str().unwrap())
        .collect();
    assert_eq!(saids.len(), 2, "{task}");
    assert_eq!(setup.rows("tasks")[0][4], "queued");
    assert!(setup.rows("runs").is_empty());

    // A restart keeps them, as they live in the state file.
    setup.crash();
    setup.memory(64);
    setup.start();

    setup.until("runs", |rows| !rows.is_empty());
    setup.until("outbox", |_| !setup.typed().is_empty());
    let first = setup.typed().remove(0);
    let design = first.find("Read the design note first.").unwrap();
    let small = first.find("Then keep the diff small.").unwrap();
    assert!(design < small, "{first}");
    assert!(!first.contains("Never mind this one."), "{first}");
    assert_eq!(first.matches("Read the design note first.").count(), 1);
    let task = shown(&setup);
    assert!(
        task["prompts"]
            .as_array()
            .unwrap()
            .iter()
            .all(|prompt| prompt["state"] != "held"),
        "{task}"
    );
}

#[test]
fn a_say_to_a_task_that_ended_without_a_run_is_still_refused() {
    let setup = queued_without_room("kept-says-ended");
    assert!(setup.priory(&["cancel", "1"]).status.success());
    setup.until("tasks", |rows| rows[0][4] == "dropped");

    let said = setup.priory(&["say", "1", "Too late."]);

    assert!(!said.status.success(), "{said:?}");
    assert_eq!(
        String::from_utf8_lossy(&said.stderr),
        "priory say: task 1 is dropped\n"
    );
}
