use super::give_held::{KEY, queued_on_a};
use super::*;

const REASON: &str = "held: later, until a person releases it";

/// Runner `b`'s row of `a`'s task `KEY` in `priory <verb> --json`, under `field`.
fn remote_row(b: &Setup, verb: &str, field: &str) -> serde_json::Value {
    let output = b.priory(&[verb, "--json"]);
    let listed: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    listed[field]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["key"] == KEY && row["runner"] == "a")
        .cloned()
        .unwrap_or_else(|| panic!("no row of {KEY} in {listed}"))
}

#[test]
fn another_runners_held_task_shows_its_hold_reason_and_conditions() {
    let (a, b) = queued_on_a("remote-holds", &[1]);
    person(&a, "hold", &["1", "--reason", "later"]);
    logged(
        &a,
        "priory.task.held",
        json!({ "key": KEY, "runner": "a", "state": "held",
                "spec": { "reason": "later", "conditions": [{ "kind": "person" }] } }),
    );

    let queue = b.until("queue", |rows| {
        rows.iter()
            .any(|row| row.get(3) == Some(&KEY.into()) && row[6] == "held")
    });
    let row = queue.iter().find(|row| row[3] == KEY).unwrap();
    assert_eq!(row[2], "-", "{queue:?}");
    assert_eq!(row[10], REASON, "{queue:?}");

    let waiting = remote_row(&b, "queue", "waiting");
    assert_eq!(waiting["reason"], REASON, "{waiting}");
    assert_eq!(waiting["conditions"][0]["kind"], "person", "{waiting}");
    let task = remote_row(&b, "tasks", "tasks");
    assert_eq!(task["reason"], REASON, "{task}");
    assert_eq!(task["conditions"], waiting["conditions"], "{task}");
    let tasks = b.rows("tasks");
    let row = tasks.iter().find(|row| row[1] == KEY).unwrap();
    assert_eq!(row[7], REASON, "{tasks:?}");

    for named in [KEY.to_owned(), format!("a:{KEY}")] {
        let text = person(&b, "task", &[&named]);
        let lines: Vec<&str> = text.lines().collect();
        assert!(
            lines[0].starts_with(&format!("task a:{KEY}  owned by runner a, last seen ")),
            "{text}"
        );
        assert!(lines[1].ends_with(", held, hold kept"), "{text}");
        assert_eq!(lines[2], REASON, "{text}");
        assert_eq!(
            lines[3],
            format!("its events and runs are on runner a: run `priory task {KEY}` there"),
            "{text}"
        );
        let json: serde_json::Value =
            serde_json::from_str(&person(&b, "task", &[&named, "--json"])).unwrap();
        assert_eq!(json["runner"], "a", "{json}");
        assert_eq!(json["reason"], REASON, "{json}");
    }
    // Its owner reads the same key as its own task.
    let own = person(&a, "task", &[KEY]);
    assert!(own.starts_with(&format!("task 1  {KEY}\n")), "{own}");
    let missing = b.priory(&["task", "github:owner/repo#9"]);
    assert!(!missing.status.success());
    assert!(
        String::from_utf8_lossy(&missing.stderr).contains("no task github:owner/repo#9"),
        "{}",
        String::from_utf8_lossy(&missing.stderr)
    );
}
