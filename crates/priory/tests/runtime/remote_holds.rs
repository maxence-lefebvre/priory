use super::give_held::{KEY, give_to_b, queued_on_a};
use super::task_pages::until_page;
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

#[test]
fn another_runners_task_page_keeps_its_owners_hold_reason_and_follows_its_new_owner() {
    let mut a = runner("remote-reason", "a", None);
    let mut b = runner("remote-reason", "b", Some(&a));
    with_serve(&b);
    a.publish(&requested(1));
    a.memory(0);
    b.memory(0);
    a.start_with(
        Path::new(env!("CARGO_BIN_EXE_priory")),
        &[("PRIORY_NOW", T0)],
    );
    a.until_own_tasks(|rows| rows.len() == 1);
    let address = start_serving(&mut b, T0);
    person(&a, "hold", &["1", "--reason", "later"]);
    logged(
        &a,
        "priory.task.held",
        json!({ "key": KEY, "runner": "a", "state": "held",
                "spec": { "reason": "later", "conditions": [{ "kind": "person" }] } }),
    );
    // A hold whose rebuilt reason, `held: later, until github:owner/repo#9 ends`, is not the
    // owner's words.
    let rebuilt = json!({ "key": KEY, "runner": "a", "hold": "kept", "generation": 1,
        "state": "held", "spec": { "reason": "later",
            "conditions": [{ "kind": "task", "key": "github:owner/repo#9" }] } });
    a.publish(&Message::new("priory.task.held", rebuilt).subject(KEY));

    let page = until_page(&address, "a:github%3Aowner%2Frepo%231", |page| {
        page["state"] == "held" && page["conditions"][0]["kind"] == "task"
    });
    assert_eq!(page["reason"], REASON, "{page}");
    let text = person(&b, "task", &[KEY]);
    assert_eq!(text.lines().nth(2), Some(REASON), "{text}");
    let json: serde_json::Value =
        serde_json::from_str(&person(&b, "task", &[&format!("a:{KEY}"), "--json"])).unwrap();
    assert_eq!(json["reason"], REASON, "{json}");
    assert_eq!(json["conditions"][0]["kind"], "task", "{json}");

    // Once b takes the key, a's old post no longer answers for it.
    give_to_b(&b);
    b.until_own_tasks(|rows| rows.iter().any(|row| row[1] == KEY));
    let text = person(&b, "task", &[&format!("a:{KEY}")]);
    assert!(!text.contains("owned by runner a"), "{text}");
    assert!(text.starts_with("task "), "{text}");
    assert!(text.lines().next().unwrap().ends_with(KEY), "{text}");
}
