//! One subject, one active task: a request about a tracker issue joins the issue's active task
//! under any key, and a repeat of an issue whose last task ended done settles with no run
//! (docs/intake/task-requests.md#subjects).

use super::*;

/// `priory request --key <key>` for the `implement` workflow, with `flags` before the text.
fn request(setup: &Setup, key: &str, flags: &[&str], text: &str) {
    let factory = setup.dir.join("factory");
    let mut args = vec![
        "request",
        factory.to_str().unwrap(),
        "--workflow",
        "implement",
        "--key",
        key,
        "--repo",
        "owner/repo",
    ];
    args.extend(flags);
    args.push(text);
    let output = setup.priory(&args);
    assert!(output.status.success(), "{output:?}");
}

/// Each task's key, state, reason and number of runs, in order.
fn tasks(setup: &Setup) -> Vec<(String, String, String, i64)> {
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.busy_timeout(Duration::from_secs(10)).unwrap();
    db.prepare(
        "SELECT key, state, coalesce(reason, '-'),
           (SELECT count(*) FROM runs WHERE runs.task = tasks.id) FROM tasks ORDER BY id",
    )
    .unwrap()
    .query_map([], |row| {
        Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
    })
    .unwrap()
    .collect::<rusqlite::Result<_>>()
    .unwrap()
}

fn until_tasks(
    setup: &Setup,
    done: impl Fn(&[(String, String, String, i64)]) -> bool,
) -> Vec<(String, String, String, i64)> {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let tasks = tasks(setup);
        if done(&tasks) {
            return tasks;
        }
        assert!(Instant::now() < deadline, "{tasks:?}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// The outcome and reason of each task request of `key` in the inbox, once one has an outcome
/// in `outcomes`.
fn until_request(setup: &Setup, key: &str, outcomes: &[&str]) -> (String, String) {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
        db.busy_timeout(Duration::from_secs(10)).unwrap();
        let found: Option<(String, String)> = db
            .query_row(
                "SELECT outcome, coalesce(reason, '-') FROM inbox
                 WHERE type = 'factory.task.requested' AND json_extract(data, '$.key') = ?1
                 ORDER BY seq DESC LIMIT 1",
                [key],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .ok();
        if let Some(found) = found
            .as_ref()
            .filter(|(outcome, _)| outcomes.contains(&outcome.as_str()))
        {
            return found.clone();
        }
        assert!(Instant::now() < deadline, "{found:?}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// A task request as a publisher sends it, with `extra` fields.
fn raw(key: &str, extra: serde_json::Value) -> Message {
    let mut data = json!({
        "workflow": "implement",
        "key": key,
        "band": null,
        "lane": null,
        "trigger": "agent-label",
        "source": "source",
        "hold": { "reason": "waits for a person" },
    });
    data.as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    Message::new("factory.task.requested", data).subject(key)
}

#[test]
fn a_cli_request_joins_the_active_pick_of_its_issue() {
    let mut setup = Setup::pooled("subject-join");
    let held = json!({ "hold": { "reason": "waits for a person" } });
    setup.enter("ENG-5", &["zone:yellow"], held);
    setup.start();
    setup.until_keys(|keys| keys.len() == 1);

    request(&setup, "ENG-5", &[], "Fix the login page");

    assert_eq!(
        until_request(&setup, "cli:ENG-5", &["kept", "created"]),
        (
            "kept".to_owned(),
            "joined: linear:ENG-5 is active as linear:ENG-5".to_owned()
        )
    );
    setup.keys_stay(&["linear:ENG-5"]);
}

#[test]
fn a_pick_of_an_issue_whose_cli_task_ended_done_settles_with_no_run() {
    let mut setup = Setup::pooled("subject-settle");
    setup.calls(&[result("passed")]);
    request(&setup, "ENG-5", &[], "Fix the login page");
    setup.start();
    let done = until_tasks(&setup, |tasks| tasks.first().is_some_and(|t| t.1 == "done"));
    assert_eq!(done[0].3, 1);

    setup.enter("ENG-5", &["zone:yellow"], json!({}));

    let tasks = until_tasks(&setup, |tasks| tasks.len() == 2);
    let date = &tasks_changed(&setup)[..10];
    assert_eq!(
        tasks[1],
        (
            "linear:ENG-5".to_owned(),
            "done".to_owned(),
            format!("settled: linear:ENG-5 ended done as cli:ENG-5 on {date}"),
            0
        )
    );
    assert!(setup.until_items(|items| items.is_empty()).is_empty());
}

/// When task 1 last changed state.
fn tasks_changed(setup: &Setup) -> String {
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.query_row("SELECT changed FROM tasks WHERE id = 1", [], |row| {
        row.get(0)
    })
    .unwrap()
}

#[test]
fn again_starts_a_fresh_task_for_an_issue_whose_task_ended_done() {
    let mut setup = Setup::pooled("subject-again");
    setup.calls(&[result("passed"), result("passed")]);
    request(&setup, "ENG-5", &[], "Fix the login page");
    setup.start();
    until_tasks(&setup, |tasks| tasks.first().is_some_and(|t| t.1 == "done"));

    request(&setup, "ENG-5", &[], "Fix the login page, once more");
    let settled = until_tasks(&setup, |tasks| tasks.len() == 2);
    assert!(settled[1].2.starts_with("settled: "), "{settled:?}");
    request(&setup, "ENG-5", &["--again"], "Fix the login page, really");

    let tasks = until_tasks(&setup, |tasks| tasks.len() == 3 && tasks[2].1 == "done");
    assert_eq!(tasks[2].3, 1, "{tasks:?}");
    assert!(!tasks[2].2.starts_with("settled: "), "{tasks:?}");
}

#[test]
fn a_persons_drop_of_an_issues_task_settles_no_pick_of_it() {
    let mut setup = Setup::pooled("subject-person");
    setup.calls(&[result("passed")]);
    request(&setup, "ENG-5", &["--hold", "waits"], "Fix the login page");
    setup.start();
    until_tasks(&setup, |tasks| tasks.len() == 1);
    assert!(setup.priory(&["cancel", "1"]).status.success());

    setup.enter("ENG-5", &["zone:yellow"], json!({}));

    let tasks = until_tasks(&setup, |tasks| tasks.len() == 2 && tasks[1].1 == "done");
    assert_eq!(tasks[1].3, 1, "{tasks:?}");
    assert!(!tasks[1].2.starts_with("settled: "), "{tasks:?}");
}

#[test]
fn a_request_without_subjects_from_an_older_binary_joins_nothing() {
    let mut setup = Setup::new("subject-none");
    setup.publish(&raw("cli:ENG-5", json!({})));
    setup.publish(&raw("linear:ENG-5", json!({})));
    setup.start();

    let tasks = until_tasks(&setup, |tasks| tasks.len() == 2);
    assert_eq!(tasks[0].0, "cli:ENG-5");
    assert_eq!(tasks[1].0, "linear:ENG-5");
}

#[test]
fn two_runners_claim_one_issue_under_two_keys_and_the_later_claim_is_refused() {
    let plain = "platform = { os = \"linux\" }\n";
    let mut desktop = placed("subject-race", "desktop", plain, plain, None);
    let about = json!({ "subjects": ["linear:ENG-5"] });
    desktop.publish(&raw("cli:ENG-5", about.clone()));
    desktop.publish(&raw("linear:ENG-5", about));
    desktop.start();

    assert_eq!(
        until_request(&desktop, "linear:ENG-5", &["refused"]),
        (
            "refused".to_owned(),
            "refused: linear:ENG-5 is active as cli:ENG-5".to_owned()
        )
    );
    let tasks = until_tasks(&desktop, |tasks| !tasks.is_empty());
    assert_eq!(tasks.len(), 1, "{tasks:?}");
    assert_eq!(tasks[0].0, "cli:ENG-5");
    desktop.crash();
}
