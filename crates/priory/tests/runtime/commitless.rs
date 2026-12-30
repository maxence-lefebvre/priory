//! A result that leads to `done` through steps no agent runs names the commit its gate matches
//! (docs/daemon/waits.md#what-the-gate-pins).

use super::*;

/// A build step whose check, a code step, waits for `$FAKE_DIR/go` and then ends the task.
const CHECKED: &str = r#"
start = "build"

[[steps]]
id = "build"
decides = "model"
agent = "implementer"
prompt = "Build the change."
effect = "reversible"
next = { shipped = "check", failed = "stop" }

[[steps]]
id = "check"
decides = "code"
action = "run"
run = 'while [ ! -e "$FAKE_DIR/go" ]; do sleep 0.1; done; echo fine'
effect = "reversible"
next = { fine = "done", missing = "build", failed = "stop" }
"#;

fn task(setup: &Setup, column: &str) -> Option<String> {
    setup.sql(&format!("SELECT {column} FROM tasks WHERE id = 1"))
}

fn gate(setup: &Setup) -> Option<String> {
    setup.sql("SELECT max(gate) FROM commitless_gates WHERE task = 1")
}

#[test]
fn a_commitless_result_whose_code_step_leads_to_done_is_refused() {
    let mut setup = Setup::with_workflow("commitless-through-code", CHECKED);
    setup.calls(&[wait(on_pull_7("review")), result("shipped")]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("runs", |rows| rows.len() == 1 && rows[0][7] == "asleep");

    setup.publish(&reviewed());

    setup.until("runs", |_| setup.replies().len() == 2);
    let (text, error) = reply(&setup.replies()[1]);
    assert!(error, "{text}");
    assert_eq!(
        text,
        "task 1 owns github:owner/repo#7: send the result with the commit its head must match"
    );
}

#[test]
fn a_task_blocked_at_done_for_want_of_a_commit_ends_once_its_pull_request_merges() {
    let mut setup = Setup::with_workflow("commitless-merged", CHECKED);
    setup.calls(&[result("shipped")]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("actions", |rows| rows.len() == 1);
    // The task owns pull request 7 only after its result, so the result needed no commit.
    let labeled = on_pull("github.pull_request.labeled", json!({ "github_id": 500 }));
    setup.publish(&labeled);
    setup.until("inbox", |_| {
        setup.sql(&format!(
            // max() reads a row even before the inbox holds the message.
            "SELECT max(outcome) FROM inbox WHERE id = '{}'",
            labeled.id
        )) == Some("kept".to_owned())
    });
    fs::write(setup.dir.join("fake/go"), "").unwrap();
    setup.until("tasks", |_| {
        task(&setup, "state").as_deref() == Some("blocked")
    });
    assert_eq!(gate(&setup).as_deref(), Some("done"));

    setup.publish(&closed());

    setup.until("tasks", |_| {
        task(&setup, "state").as_deref() == Some("done")
    });
    assert_eq!(gate(&setup), None);
}
