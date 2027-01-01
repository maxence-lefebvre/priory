use super::*;

pub(crate) const PARENT: &str = "github:owner/repo#42";

/// The implement workflow, whose agents leave checks in `verify`.
pub(crate) const LEAVES: &str = r#"
start = "implement"
check_later = "verify"

[[steps]]
id = "implement"
decides = "model"
agent = "implementer"
prompt = "Implement the issue."
effect = "reversible"
next = { passed = "done", failed = "stop" }
"#;

/// A read-only check, which may itself leave a check.
pub(crate) const VERIFY: &str = r#"
start = "verify"
check_later = "verify"

[[steps]]
id = "verify"
decides = "model"
agent = "implementer"
prompt = "Verify it."
effect = "none"
next = { passed = "done", failed = "stop" }
"#;

pub(crate) fn leaving(name: &str) -> Setup {
    let setup = Setup::with_workflow(name, LEAVES);
    fs::write(setup.dir.join("factory/workflows/verify.toml"), VERIFY).unwrap();
    setup
}

pub(crate) fn check_later(title: &str, until: &str) -> serde_json::Value {
    json!({ "name": "check_later", "arguments": {
        "title": title,
        "text": "Compare the error counts with the day before the release.",
        "when": { "until": until },
    } })
}

/// An RFC 3339 instant 30 days from the real clock, whole seconds: inside `check_later`'s 90 days,
/// and never past during a test.
pub(crate) fn in_30_days() -> String {
    let at = jiff::Timestamp::now() + jiff::SignedDuration::from_hours(30 * 24);
    at.round(jiff::Unit::Second).unwrap().to_string()
}

/// The rows of `priory tasks` whose key is a later check of `parent`.
pub(crate) fn checks_of(rows: &[Vec<String>], parent: &str) -> Vec<Vec<String>> {
    let prefix = format!("later:{parent}:");
    rows.iter()
        .filter(|row| row[1].starts_with(&prefix))
        .cloned()
        .collect()
}

/// Whether the parent's row of `priory tasks` is in `state`.
pub(crate) fn parent_is(rows: &[Vec<String>], state: &str) -> bool {
    rows.iter().any(|row| row[1] == PARENT && row[4] == state)
}

pub(crate) fn replies(setup: &Setup) -> Vec<(String, bool)> {
    setup.replies().iter().map(reply).collect()
}

/// Task 1 leaves one check held an hour, then ends done; returns once the check is held.
pub(crate) fn left_and_done(name: &str) -> Setup {
    let mut setup = leaving(name);
    setup.calls(&[json!([
        check_later("Compare errors", "1 hour"),
        result("passed")
    ])]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| {
        parent_is(rows, "done") && checks_of(rows, PARENT).iter().any(|row| row[4] == "held")
    });
    setup
}

#[test]
fn later_check_the_parent_ends_done_while_its_check_waits_held_and_both_pages_name_each_other() {
    let setup = left_and_done("later-done");

    let check = &checks_of(&setup.rows("tasks"), PARENT)[0];
    assert!(
        check[7].starts_with(&format!("held: check of {PARENT}, until 20")),
        "{check:?}"
    );
    let parent = setup.task_json("1");
    assert_eq!(parent["checks"][0]["key"], check[1].as_str(), "{parent}");
    assert_eq!(parent["checks"][0]["state"], "held");
    let reason = parent["reason"].as_str().unwrap_or_default();
    assert!(
        reason.contains(&format!(
            "Leaves a later check: {} (Compare errors) waits until 20",
            check[1]
        )),
        "{reason}"
    );
    let own = setup.task_json(&check[0]);
    assert_eq!(own["check_of"], PARENT);
    assert_eq!(own["tldr"], "Compare errors");
    let request = own["brief"]["request"].as_str().unwrap_or_default();
    assert!(
        request.contains(&format!(
            "An agent of task {PARENT} wrote the title and the text"
        )),
        "{request}"
    );
    assert!(
        request.contains("Its last result when it left the check: none yet"),
        "{request}"
    );
    assert!(request.contains("> Compare the error counts"), "{request}");
    let source = source_of(&setup, &check[1]);
    assert_eq!(
        [&source["by"], &source["task"], &source["person"]],
        [&json!("daemon"), &json!(1), &serde_json::Value::Null],
        "{source}"
    );
}

#[test]
fn later_check_takes_when_as_a_json_string() {
    let mut setup = leaving("later-string");
    let mut call = check_later("Compare errors", "1 hour");
    call["arguments"]["when"] = json!(call["arguments"]["when"].to_string());
    setup.calls(&[json!([call, result("passed")])]);
    setup.publish(&requested(42));
    setup.start();

    setup.until("tasks", |rows| {
        parent_is(rows, "done") && checks_of(rows, PARENT).iter().any(|row| row[4] == "held")
    });
    assert!(
        replies(&setup).iter().all(|(_, failed)| !failed),
        "{:?}",
        replies(&setup)
    );
}

#[test]
fn later_check_a_restart_before_the_date_keeps_it_held() {
    let mut setup = left_and_done("later-restart");
    let held = |setup: &Setup| -> Vec<[String; 3]> {
        checks_of(&setup.rows("tasks"), PARENT)
            .into_iter()
            .map(|row| [row[1].clone(), row[4].clone(), row[7].clone()])
            .collect()
    };
    let before = held(&setup);

    setup.crash();
    setup.start();
    std::thread::sleep(Duration::from_secs(5));

    assert_eq!(held(&setup), before);
}

#[test]
fn later_check_starts_once_when_its_date_passes() {
    let mut setup = leaving("later-starts");
    setup.calls(&[
        json!([check_later("Compare errors", "2 seconds"), result("passed")]),
        result("passed"),
    ]);
    setup.publish(&requested(42));
    setup.start();

    let rows = setup.until("tasks", |rows| {
        checks_of(rows, PARENT).iter().any(|row| row[4] == "done")
    });
    std::thread::sleep(Duration::from_secs(3));

    assert_eq!(checks_of(&rows, PARENT).len(), 1, "{rows:?}");
    assert_eq!(setup.rows("runs").len(), 2, "one run each");
}

#[test]
fn later_check_whose_date_passed_while_the_daemon_was_down_starts_on_its_next_start() {
    let mut setup = leaving("later-down");
    setup.calls(&[
        json!([check_later("Compare errors", "3 seconds"), result("passed")]),
        result("passed"),
    ]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| {
        parent_is(rows, "done") && checks_of(rows, PARENT).iter().any(|row| row[4] == "held")
    });

    setup.crash();
    std::thread::sleep(Duration::from_secs(4));
    setup.start();

    setup.until("tasks", |rows| {
        checks_of(rows, PARENT).iter().any(|row| row[4] == "done")
    });
}

#[test]
fn later_check_the_same_call_twice_leaves_one_check() {
    let mut setup = leaving("later-twice");
    let call = check_later("Compare errors", &in_30_days());
    setup.calls(&[json!([call.clone(), call, result("passed")])]);
    setup.publish(&requested(42));
    setup.start();

    let rows = setup.until("tasks", |rows| {
        parent_is(rows, "done") && !checks_of(rows, PARENT).is_empty()
    });
    std::thread::sleep(Duration::from_secs(2));

    assert_eq!(checks_of(&setup.rows("tasks"), PARENT).len(), 1, "{rows:?}");
    let replies = replies(&setup);
    assert!(
        !replies[1].1 && replies[1].0.contains("is already left"),
        "{replies:?}"
    );
}

#[test]
fn later_check_refuses_a_fourth_open_check_a_past_date_and_one_past_90_days() {
    let mut setup = leaving("later-limits");
    setup.calls(&[json!([
        check_later("One", "1 hour"),
        check_later("Two", "1 hour"),
        check_later("Three", "1 hour"),
        check_later("Four", "1 hour"),
        check_later("Past", "2000-01-01T00:00:00Z"),
        check_later("Far", "91 days"),
        result("passed"),
    ])]);
    let mut request = requested_in(42, Some("today"));
    request.data["lane"] = json!("a/x");
    request.data["labels"] = json!({ "project": "oss" });
    setup.publish(&request);
    setup.start();

    let rows = setup.until("tasks", |rows| {
        parent_is(rows, "done") && checks_of(rows, PARENT).len() == 3
    });
    std::thread::sleep(Duration::from_secs(2));

    let checks = checks_of(&setup.rows("tasks"), PARENT);
    assert_eq!(checks.len(), 3, "{rows:?}");
    for check in &checks {
        assert_eq!(
            check[5..7],
            ["today", "a/x"],
            "the check takes the parent's band and lane"
        );
        assert_eq!(
            setup.task_json(&check[0])["labels"],
            json!({ "project": "oss" })
        );
    }
    let replies = replies(&setup);
    assert!(
        replies[3].1
            && replies[3]
                .0
                .contains("already holds 3 open later checks, the most a task may"),
        "{replies:?}"
    );
    assert!(
        replies[4].1
            && replies[4]
                .0
                .contains("has passed: give a time ahead of now"),
        "{replies:?}"
    );
    assert!(
        replies[5].1 && replies[5].0.contains("is more than 90 days ahead"),
        "{replies:?}"
    );
}

#[test]
fn later_check_a_check_may_leave_one_check_and_that_one_leaves_none() {
    let mut setup = leaving("later-depth");
    setup.calls(&[
        json!([check_later("First", "2 seconds"), result("passed")]),
        json!([check_later("Second", "2 seconds"), result("passed")]),
        json!([check_later("Third", "2 seconds"), result("passed")]),
    ]);
    setup.publish(&requested(42));
    setup.start();

    let rows = setup.until("tasks", |rows| {
        rows.len() == 3 && rows.iter().all(|row| row[4] == "done")
    });
    std::thread::sleep(Duration::from_secs(3));

    assert_eq!(setup.rows("tasks").len(), 3, "{rows:?}");
    let replies = replies(&setup);
    assert!(
        replies[4].1
            && replies[4]
                .0
                .contains("is a later check left by a later check"),
        "{replies:?}"
    );
}

#[test]
fn later_check_is_refused_when_the_workflow_names_none() {
    let mut setup = Setup::new("later-unset");
    setup.calls(&[json!([
        check_later("Compare errors", "1 hour"),
        result("passed")
    ])]);
    setup.publish(&requested(42));
    setup.start();

    let rows = setup.until("tasks", |rows| parent_is(rows, "done"));

    assert_eq!(rows.len(), 1, "{rows:?}");
    let replies = replies(&setup);
    assert!(
        replies[0].1 && replies[0].0.contains("workflow implement names no workflow for later checks: a person adds check_later = \"<workflow>\" to workflows/implement.toml"),
        "{replies:?}"
    );
}

#[test]
fn later_check_a_dropped_parent_drops_its_held_check_and_a_revive_leaves_it_dropped() {
    let mut setup = leaving("later-revive");
    setup.calls(&[json!([
        check_later("Compare errors", "1 hour"),
        result("failed")
    ])]);
    setup.publish(&requested(42));
    setup.start();

    let rows = setup.until("tasks", |rows| {
        parent_is(rows, "dropped")
            && checks_of(rows, PARENT)
                .iter()
                .any(|row| row[4] == "dropped")
    });
    let check = &checks_of(&rows, PARENT)[0];
    assert_eq!(
        check[7],
        format!("dropped: its parent task {PARENT} was dropped")
    );

    person(&setup, "revive", &["1"]);
    std::thread::sleep(Duration::from_secs(3));
    let after = checks_of(&setup.rows("tasks"), PARENT);
    assert_eq!(after.len(), 1, "{after:?}");
    assert_eq!(after[0][4], "dropped", "{after:?}");
}

#[test]
fn later_check_given_to_another_runner_stays_held_there_and_the_parent_page_follows_it() {
    let mut a = runner("later-give", "a", None);
    let mut b = runner("later-give", "b", Some(&a));
    for setup in [&a, &b] {
        fs::write(setup.dir.join("factory/workflows/implement.toml"), LEAVES).unwrap();
        fs::write(setup.dir.join("factory/workflows/verify.toml"), VERIFY).unwrap();
    }
    b.memory(0);
    a.calls(&[json!([
        check_later("Compare errors", "1 hour"),
        result("passed")
    ])]);
    a.publish(&requested(42));
    let exe = Path::new(env!("CARGO_BIN_EXE_priory"));
    a.start_with(exe, &[("PRIORY_NOW", T0)]);
    let rows = a.until_own_tasks(|rows| {
        parent_is(rows, "done") && checks_of(rows, PARENT).iter().any(|row| row[4] == "held")
    });
    let key = checks_of(&rows, PARENT)[0][1].clone();
    b.start_with(exe, &[("PRIORY_NOW", T0)]);
    b.until("tasks", |rows| rows.iter().any(|row| row[1] == key));

    let factory = b.dir.join("factory");
    let given = b.priory(&["give", factory.to_str().unwrap(), &key, "b", "--force"]);
    assert!(given.status.success(), "{given:?}");

    let held = b.until_own_tasks(|rows| rows.iter().any(|row| row[1] == key && row[4] == "held"));
    let check = held.iter().find(|row| row[1] == key).unwrap();
    assert!(
        check[7].starts_with(&format!("held: check of {PARENT}, until 20")),
        "{check:?}"
    );
    assert_eq!(b.task_json(&check[0])["check_of"], PARENT);
    assert_eq!(
        person(&b, "release", &[&check[0]]),
        format!("task {} is queued\n", check[0])
    );
    let deadline = Instant::now() + Duration::from_secs(60);
    while a.task_json("1")["checks"][0]["state"] != "queued" {
        assert!(Instant::now() < deadline, "{}", a.task_json("1"));
        std::thread::sleep(Duration::from_millis(100));
    }
    a.crash();
    b.crash();
}
