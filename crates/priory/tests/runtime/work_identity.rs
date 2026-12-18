//! Requests about one Linear issue join one active task whatever their key, and a tracker's task on
//! an issue that is closed or already has a pull request is skipped before its first run
//! (docs/intake/task-requests.md#one-task-per-issue, docs/intake/linear.md#pre-start-check).

use super::*;

/// Requests a held task keyed `cli:<key>` about the Linear issue `issue`.
fn requested_for(setup: &Setup, key: &str, issue: &str) {
    let factory = setup.dir.join("factory");
    let output = setup.priory(&[
        "request",
        factory.to_str().unwrap(),
        "--workflow",
        "implement",
        "--key",
        key,
        "--issue",
        issue,
        "--hold",
        "waits for a person",
        "--repo",
        "owner/repo",
        "Fix the thing",
    ]);
    assert!(output.status.success(), "{output:?}");
}

/// One SQL query's rows, each column as text.
fn query(setup: &Setup, sql: &str) -> Vec<Vec<String>> {
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.busy_timeout(Duration::from_secs(10)).unwrap();
    let mut statement = db.prepare(sql).unwrap();
    let columns = statement.column_count();
    statement
        .query_map([], |row| {
            (0..columns)
                .map(|at| {
                    row.get::<_, rusqlite::types::Value>(at)
                        .map(|value| match value {
                            rusqlite::types::Value::Integer(number) => number.to_string(),
                            rusqlite::types::Value::Text(text) => text,
                            _ => String::new(),
                        })
                })
                .collect()
        })
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
}

/// The rows of `sql` once `done` holds for them.
fn until_rows(setup: &Setup, sql: &str, done: impl Fn(&[Vec<String>]) -> bool) -> Vec<Vec<String>> {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let rows = query(setup, sql);
        if done(&rows) {
            return rows;
        }
        assert!(Instant::now() < deadline, "{rows:?}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

const TASKS: &str = "SELECT key, state, coalesce(reason, '') FROM tasks ORDER BY id";

/// The outcome, task and reason of each task request, in inbox order.
const REQUESTS: &str = "SELECT subject, outcome, coalesce(task, ''), coalesce(reason, '')
     FROM inbox WHERE type = 'factory.task.requested' ORDER BY seq";

#[test]
fn a_cli_request_and_the_trackers_request_for_one_issue_give_one_task() {
    let mut setup = Setup::new("identity-cli-then-tracker");
    requested_for(&setup, "OPS-1", "ENG-1");
    setup.start();
    until_rows(&setup, TASKS, |rows| {
        rows.len() == 1 && rows[0][1] == "held"
    });

    setup.publish(&linear_requested("ENG-1", "source"));

    let requests = until_rows(&setup, REQUESTS, |rows| rows.len() == 2);
    assert_eq!(
        requests[1],
        [
            "linear:ENG-1",
            "kept",
            "1",
            "joined task 1, which owns linear:ENG-1"
        ]
    );
    assert_eq!(query(&setup, TASKS).len(), 1);
}

#[test]
fn requests_for_two_issues_give_two_tasks() {
    let mut setup = Setup::new("identity-two-issues");
    requested_for(&setup, "OPS-2", "ENG-2");
    setup.publish(&linear_requested("ENG-3", "source"));

    setup.start();

    let tasks = until_rows(&setup, TASKS, |rows| rows.len() == 2);
    assert_eq!(tasks[0][0], "cli:OPS-2");
    assert_eq!(tasks[1][0], "linear:ENG-3");
}

#[test]
fn a_dropped_task_leaves_its_issue_to_a_new_request() {
    let mut setup = Setup::new("identity-after-drop");
    requested_for(&setup, "OPS-4", "ENG-4");
    setup.start();
    until_rows(&setup, TASKS, |rows| {
        rows.len() == 1 && rows[0][1] == "held"
    });
    person(&setup, "cancel", &["1"]);
    until_rows(&setup, TASKS, |rows| rows[0][1] == "dropped");

    setup.publish(&linear_requested("ENG-4", "source"));

    let tasks = until_rows(&setup, TASKS, |rows| rows.len() == 2);
    assert_eq!(tasks[1][0], "linear:ENG-4");
}

/// A Linear trigger's request for `issue`, from a recorded `linear.issue.entered` event.
fn entered(setup: &Setup, issue: &str) {
    let source = linear_event("linear.issue.entered", issue, json!({}));
    setup.publish(&source);
    let mut request = linear_requested(issue, &source.id.to_string());
    request.data["issue"] = json!(issue);
    setup.publish(&request);
}

/// Linear's answer to the read of an issue in state `state` of type `kind`, with `links` attached.
fn issue_is(setup: &Setup, state: &str, kind: &str, links: serde_json::Value) {
    let answer = json!({ "data": {
        "viewer": { "id": "factory" },
        "issue": {
            "createdAt": "2026-01-01T00:00:00Z",
            "creator": { "id": "person" },
            "state": { "name": state, "type": kind },
            "history": { "nodes": [] },
            "attachments": { "nodes": links },
        },
    } });
    fs::write(setup.dir.join("fake/linear"), answer.to_string()).unwrap();
}

const LINEAR_KEY: [(&str, &str); 1] = [("LINEAR_API_KEY", "lin_api_test")];

/// Whether `priory.db` marks task 1 as skipped.
fn skipped(setup: &Setup) -> bool {
    !query(setup, "SELECT task FROM skipped_tasks WHERE task = 1").is_empty()
}

#[test]
fn a_trackers_task_on_a_done_issue_is_skipped_before_any_run() {
    let mut setup = Setup::new("prestart-done");
    issue_is(&setup, "Done", "completed", json!([]));
    entered(&setup, "ENG-5");

    setup.start_with(Path::new(env!("CARGO_BIN_EXE_priory")), &LINEAR_KEY);

    let tasks = until_rows(&setup, TASKS, |rows| {
        rows.len() == 1 && rows[0][1] == "dropped"
    });
    assert_eq!(tasks[0][2], "skipped: its issue ENG-5 is already Done");
    assert!(skipped(&setup));
    assert!(setup.rows("runs").is_empty());
}

#[test]
fn a_trackers_task_whose_issue_links_a_merged_pull_request_is_skipped() {
    let mut setup = Setup::new("prestart-merged");
    let link =
        json!({ "url": "https://github.com/acme/app/pull/12", "metadata": { "status": "merged" } });
    issue_is(&setup, "Todo", "unstarted", json!([link]));
    entered(&setup, "ENG-6");

    setup.start_with(Path::new(env!("CARGO_BIN_EXE_priory")), &LINEAR_KEY);

    let tasks = until_rows(&setup, TASKS, |rows| {
        rows.len() == 1 && rows[0][1] == "dropped"
    });
    assert_eq!(
        tasks[0][2],
        "skipped: pull request github:acme/app#12 is linked to ENG-6"
    );
    assert!(skipped(&setup));
    assert!(setup.rows("runs").is_empty());
}

#[test]
fn a_trackers_task_starts_when_linear_cannot_be_read() {
    for (name, env) in [
        ("prestart-no-key", &[][..]),
        ("prestart-failed-read", &LINEAR_KEY[..]),
    ] {
        let mut setup = Setup::new(name);
        setup.calls(&[json!([bash("ls")])]);
        setup.hold("hold-call");
        entered(&setup, "ENG-7");

        setup.start_with(Path::new(env!("CARGO_BIN_EXE_priory")), env);

        setup.written("fake/submitted");
        assert!(!skipped(&setup), "{name}");
        setup.release("hold-call");
    }
}
