//! `priory overturn`: a person says an auto answer was wrong, which the trace records and the
//! task's agent hears (docs/daemon/waits.md).

use super::*;

const TEXT: &str = "use postgres: the service already runs one";

/// A task whose first ask auto-answers at `high`, and whose second ask waits for a person.
fn overturnable(name: &str) -> Setup {
    let mut setup = auto_answering(name, WORKFLOW, "high", "");
    setup.calls(&[confident_ask("high"), ask(), result("passed")]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("asks", |rows| rows.first().is_some_and(|row| row[0] == "2"));
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "asleep")
    });
    setup
}

fn overturned(setup: &Setup) -> Vec<serde_json::Value> {
    traced(setup, "factory.ask.overturned")
}

#[test]
fn overturn_of_an_auto_answer_records_it_and_the_task_hears_the_text() {
    let setup = overturnable("overturn-auto");

    let output = setup.priory(&["overturn", "1", TEXT]);

    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "ask 1 overturned: task 1 will hear it\n"
    );
    let records = overturned(&setup);
    assert_eq!(records.len(), 1, "{records:?}");
    let data = &records[0]["data"];
    assert_eq!(
        [
            &data["task"],
            &data["step"],
            &data["ask"],
            &data["revision"],
            &data["option"],
            &data["confidence"],
            &data["level"],
            &data["text"]
        ],
        [
            &json!("1"),
            &json!("implement"),
            &json!("1"),
            &json!(1),
            &json!("sqlite"),
            &json!("high"),
            &json!("high"),
            &json!(TEXT)
        ],
        "{data}"
    );
    let first = &asks_json(&setup)["asks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|ask| ask["id"].to_string().trim_matches('"') == "1")
        .unwrap()
        .clone();
    assert_eq!(
        [&first["answer"], &first["answered_by"]],
        ["sqlite", "auto"]
    );
    let desk: serde_json::Value =
        serde_json::from_slice(&setup.priory(&["desk", "--json"]).stdout).unwrap();
    let lines: Vec<&str> = desk["since_you_looked"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|event| event["what"].as_str())
        .collect();
    assert!(
        lines.contains(&format!("ask 1 overturned \"sqlite\" by a person: {TEXT}").as_str()),
        "{lines:?}"
    );

    let said = format!("A person says: {TEXT}");
    assert!(setup.typed_with(&said).starts_with(&said));
}

#[test]
fn overturn_of_an_open_ask_is_refused_and_records_nothing() {
    let setup = overturnable("overturn-open");

    let output = setup.priory(&["overturn", "2", TEXT]);

    assert!(!output.status.success(), "{output:?}");
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        "priory overturn: ask 2 is open: answer it with priory answer\n"
    );
    assert!(overturned(&setup).is_empty());
}

#[test]
fn overturn_of_an_ask_a_person_answered_is_refused_and_records_nothing() {
    let setup = overturnable("overturn-person");
    let answered = setup.priory(&["answer", "2", "postgres", "--revision", "1"]);
    assert!(answered.status.success(), "{answered:?}");
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "done")
    });

    let output = setup.priory(&["overturn", "2", TEXT]);

    assert!(!output.status.success(), "{output:?}");
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        "priory overturn: ask 2 was answered by cli, not auto: only an auto answer can be overturned\n"
    );
    assert!(overturned(&setup).is_empty());
}

#[test]
fn overturn_of_an_ask_already_overturned_is_refused() {
    let setup = overturnable("overturn-twice");
    let first = setup.priory(&["overturn", "1", TEXT]);
    assert!(first.status.success(), "{first:?}");

    let again = setup.priory(&["overturn", "1", "and use its replica"]);

    assert!(!again.status.success(), "{again:?}");
    assert_eq!(
        String::from_utf8_lossy(&again.stderr),
        "priory overturn: ask 1 is already overturned\n"
    );
    assert_eq!(overturned(&setup).len(), 1);
}
