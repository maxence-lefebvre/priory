//! One subject, one active task per workflow: a request about a tracker issue joins the issue's
//! active task of its workflow under any key, and a repeat that brings nothing new settles with no
//! run once the issue's last task ended done (docs/intake/task-requests.md#subjects).

use super::*;

/// `priory request --key <key>` for the `implement` workflow, with `flags` before the text.
fn request(setup: &Setup, key: &str, flags: &[&str], text: &str) {
    request_in(setup, "implement", key, flags, text);
}

/// `priory request --key <key>` for `workflow`, with `flags` before the text.
fn request_in(setup: &Setup, workflow: &str, key: &str, flags: &[&str], text: &str) {
    let factory = setup.dir.join("factory");
    let mut args = vec![
        "request",
        factory.to_str().unwrap(),
        "--workflow",
        workflow,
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

/// Adds a `rebase` workflow, a copy of `implement`.
fn with_rebase(setup: &Setup) {
    fs::write(setup.dir.join("factory/workflows/rebase.toml"), WORKFLOW).unwrap();
}

/// Publishes Linear issue `issue` leaving the view, and the request of `workflow` with which the
/// pool's trigger fills its pool again, as the picker then picks it.
fn refill(setup: &Setup, issue: &str, workflow: &str) {
    let source = linear_event(
        "linear.issue.left",
        issue,
        json!({ "view": "Backlog", "labels": ["zone:yellow"] }),
    );
    let key = format!("linear:{issue}");
    let data = json!({
        "workflow": workflow,
        "key": key,
        "band": null,
        "lane": null,
        "trigger": "backlog",
        "source": source.id.to_string(),
    });
    setup.publish(&source);
    setup.publish(&Message::new("factory.task.requested", data).subject(key));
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
fn a_refill_of_an_issue_whose_cli_task_ended_done_settles_with_no_run() {
    let mut setup = Setup::pooled("subject-settle");
    setup.calls(&[result("passed")]);
    request(&setup, "ENG-5", &[], "Fix the login page");
    setup.start();
    let done = until_tasks(&setup, |tasks| tasks.first().is_some_and(|t| t.1 == "done"));
    assert_eq!(done[0].3, 1);

    refill(&setup, "ENG-5", "implement");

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

#[test]
fn a_pick_after_its_issue_entered_the_view_again_runs_though_its_last_task_ended_done() {
    let mut setup = Setup::pooled("subject-entered");
    setup.calls(&[result("passed"), result("passed")]);
    request(&setup, "ENG-5", &[], "Fix the login page");
    setup.start();
    until_tasks(&setup, |tasks| tasks.first().is_some_and(|t| t.1 == "done"));

    setup.enter("ENG-5", &["zone:yellow"], json!({}));

    let tasks = until_tasks(&setup, |tasks| tasks.len() == 2 && tasks[1].1 == "done");
    assert_eq!(tasks[1].3, 1, "{tasks:?}");
    assert!(!tasks[1].2.starts_with("settled: "), "{tasks:?}");
}

#[test]
fn a_refill_in_another_workflow_runs_though_the_issues_task_ended_done() {
    let mut setup = Setup::pooled("subject-workflow");
    with_rebase(&setup);
    setup.calls(&[result("passed"), result("passed")]);
    request(&setup, "ENG-5", &[], "Fix the login page");
    setup.start();
    until_tasks(&setup, |tasks| tasks.first().is_some_and(|t| t.1 == "done"));

    refill(&setup, "ENG-5", "rebase");

    let tasks = until_tasks(&setup, |tasks| tasks.len() == 2 && tasks[1].1 == "done");
    assert_eq!(tasks[1].3, 1, "{tasks:?}");
    assert!(!tasks[1].2.starts_with("settled: "), "{tasks:?}");
}

#[test]
fn a_trigger_request_in_another_workflow_runs_after_a_done_task_of_its_issue() {
    let mut setup = Setup::new("subject-trigger");
    with_rebase(&setup);
    setup.calls(&[result("passed"), result("passed")]);
    let about = json!({ "subjects": ["github:owner/repo#42"], "hold": null });
    setup.publish(&raw("github:owner/repo#42", about.clone()));
    setup.start();
    until_tasks(&setup, |tasks| tasks.first().is_some_and(|t| t.1 == "done"));

    let mut ship = raw("github:owner/repo#42", about);
    ship.data["workflow"] = json!("rebase");
    setup.publish(&ship);

    let tasks = until_tasks(&setup, |tasks| tasks.len() == 2 && tasks[1].1 == "done");
    assert_eq!(tasks[1].3, 1, "{tasks:?}");
}

#[test]
fn a_cli_follow_up_in_another_workflow_about_an_active_issue_starts_its_own_task_alongside() {
    let mut setup = Setup::pooled("subject-follow-up");
    with_rebase(&setup);
    let held = json!({ "hold": { "reason": "waits for a person" } });
    setup.enter("ENG-5", &["zone:yellow"], held);
    setup.start();
    setup.until_keys(|keys| keys.len() == 1);

    request_in(
        &setup,
        "rebase",
        "ENG-5-rebase",
        &["--issue", "ENG-5", "--alongside", "--hold", "waits"],
        "Rebase it",
    );

    assert_eq!(
        until_request(&setup, "cli:ENG-5-rebase", &["kept", "created"]).0,
        "created"
    );
    let tasks = until_tasks(&setup, |tasks| tasks.len() == 2);
    assert_eq!(tasks[1].0, "cli:ENG-5-rebase");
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
fn a_cli_request_after_a_done_task_of_its_issue_runs_and_again_repeats_its_text() {
    let mut setup = Setup::pooled("subject-again");
    setup.calls(&[result("passed"), result("passed"), result("passed")]);
    request(&setup, "ENG-5", &[], "Fix the login page");
    setup.start();
    until_tasks(&setup, |tasks| tasks.first().is_some_and(|t| t.1 == "done"));

    request(&setup, "ENG-5", &[], "Fix the login page, once more");
    let tasks = until_tasks(&setup, |tasks| tasks.len() == 2 && tasks[1].1 == "done");
    assert_eq!(tasks[1].3, 1, "{tasks:?}");
    request(&setup, "ENG-5", &["--again"], "Fix the login page");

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

    refill(&setup, "ENG-5", "implement");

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
fn two_claims_of_one_issue_under_two_keys_join_the_later_request_to_the_first_task() {
    let plain = "platform = { os = \"linux\" }\n";
    let mut desktop = placed("subject-race", "desktop", plain, plain, None);
    let about = json!({ "subjects": ["linear:ENG-5"] });
    desktop.publish(&raw("cli:ENG-5", about.clone()));
    desktop.publish(&raw("linear:ENG-5", about));
    desktop.start();

    assert_eq!(
        until_request(&desktop, "linear:ENG-5", &["kept", "refused", "elsewhere"]),
        (
            "kept".to_owned(),
            "joined: linear:ENG-5 is active as cli:ENG-5".to_owned()
        )
    );
    let tasks = until_tasks(&desktop, |tasks| !tasks.is_empty());
    assert_eq!(tasks.len(), 1, "{tasks:?}");
    assert_eq!(tasks[0].0, "cli:ENG-5");
    desktop.crash();
}

/// A message of runner `server` about key `cli:ENG-5`.
fn from_server(kind: &str, fields: serde_json::Value) -> Message {
    let mut data = json!({ "key": "cli:ENG-5", "runner": "server" });
    data.as_object_mut()
        .unwrap()
        .extend(fields.as_object().unwrap().clone());
    Message::new(kind, data).subject("cli:ENG-5")
}

#[test]
fn a_request_that_waits_for_another_runners_claim_of_its_issue_is_offered_again_once_it_ends() {
    let plain = "platform = { os = \"linux\" }\n";
    let mut desktop = placed("subject-wait", "desktop", plain, plain, None);
    let about = json!({ "subjects": ["linear:ENG-5"] });
    let first = raw("cli:ENG-5", about.clone());
    desktop.publish(&first);
    desktop.publish(&from_server(
        "priory.task.claimed",
        json!({ "request": first.id.to_string(), "subjects": ["linear:ENG-5"] }),
    ));
    desktop.publish(&from_server(
        "priory.task.held",
        json!({ "hold": "kept", "generation": 1 }),
    ));
    desktop.start();
    desktop.publish(&raw("linear:ENG-5", about));
    assert_eq!(
        until_request(&desktop, "linear:ENG-5", &["elsewhere"]),
        (
            "elsewhere".to_owned(),
            "waiting: linear:ENG-5 is active as cli:ENG-5".to_owned()
        )
    );

    desktop.publish(&from_server(
        "priory.task.held",
        json!({
            "hold": "ended",
            "generation": 2,
            "outcome": "failed",
            "by": "implement/implement",
            "changed": herdr_bus::Timestamp::now().to_string(),
        }),
    ));

    let tasks = until_tasks(&desktop, |tasks| !tasks.is_empty());
    assert_eq!(tasks.len(), 1, "{tasks:?}");
    assert_eq!(tasks[0].0, "linear:ENG-5");
    desktop.crash();
}

#[test]
fn claims_of_three_runners_that_crossed_reach_the_running_task_of_their_issue_once() {
    let plain = "platform = { os = \"linux\" }\n";
    let mut desktop = placed("subject-crossed", "desktop", plain, plain, None);
    fs::write(desktop.dir.join("factory/runners/laptop.toml"), plain).unwrap();
    desktop.hold("hold-stop");
    desktop.calls(&[result("passed")]);
    let about = json!({ "subjects": ["linear:ENG-7"], "hold": null });
    desktop.publish(&raw("linear:ENG-7", about.clone()));
    desktop.start();
    until_tasks(&desktop, |tasks| {
        tasks.first().is_some_and(|t| t.1 == "running")
    });

    // The server and the laptop read the later request before the desktop's claim, so each claims it.
    let later = raw("cli:ENG-7", about);
    desktop.publish(&later);
    for runner in ["server", "laptop"] {
        let data = json!({
            "key": "cli:ENG-7",
            "runner": runner,
            "request": later.id.to_string(),
            "subjects": ["linear:ENG-7"],
        });
        desktop.publish(&Message::new("priory.task.claimed", data).subject("cli:ENG-7"));
    }

    desktop.until("inbox", |rows| {
        rows.iter()
            .filter(|row| row[1] == "priory.task.claimed" && row[2] == "cli:ENG-7")
            .filter(|row| row[4] == "refused")
            .count()
            == 2
    });
    let db = rusqlite::Connection::open(desktop.dir.join("priory.db")).unwrap();
    let heard: i64 = db
        .query_row(
            "SELECT count(*) FROM outbox WHERE task = 1 AND text LIKE '%cli:ENG-7%'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(heard, 1);
    assert_eq!(tasks(&desktop).len(), 1);
    desktop.crash();
}

#[test]
fn a_pick_in_a_zone_with_a_workflow_is_skipped_while_another_keys_task_of_its_issue_is_active() {
    let mut setup = zoned(
        "subject-zone-workflow",
        "[zones.yellow]\nworkflow = \"ship\"\n",
    );
    request_in(
        &setup,
        "ship",
        "ENG-5-ship",
        &["--issue", "ENG-5", "--hold", "waits"],
        "Ship it",
    );
    setup.enter("ENG-5", &["zone:yellow"], json!({}));
    setup.start();

    let items = setup.until_items(|items| items.len() == 1 && items[0].1 != "-");
    assert_eq!(
        items[0].1,
        "task 1 has its subject: linear:ENG-5 is active as cli:ENG-5-ship in ship"
    );
    setup.keys_stay(&["cli:ENG-5-ship"]);
}

#[test]
fn a_pick_is_skipped_while_a_task_of_its_issue_is_active_here_in_another_workflow() {
    let mut setup = zoned("subject-any-workflow", "");
    fs::write(setup.dir.join("factory/workflows/groom.toml"), WORKFLOW).unwrap();
    request_in(
        &setup,
        "groom",
        "ENG-7",
        &["--issue", "ENG-7", "--hold", "waits"],
        "Groom it",
    );
    setup.enter("ENG-7", &["zone:yellow"], json!({}));
    setup.start();

    let items = setup.until_items(|items| items.len() == 1 && items[0].1 != "-");
    assert_eq!(
        items[0].1,
        "task 1 has its subject: linear:ENG-7 is active as cli:ENG-7 in groom"
    );
    setup.keys_stay(&["cli:ENG-7"]);
}

#[test]
fn a_pick_waits_for_another_runners_claim_of_its_issue_in_another_workflow_until_it_ends() {
    let plain = "platform = { os = \"linux\" }\n";
    let mut desktop = placed("subject-remote", "desktop", plain, plain, None);
    super::shared::shared_pool(&desktop);
    fs::write(desktop.dir.join("factory/workflows/groom.toml"), WORKFLOW).unwrap();
    desktop.calls(&[result("passed")]);
    let groom = raw(
        "cli:ENG-7",
        json!({ "workflow": "groom", "subjects": ["linear:ENG-7"] }),
    );
    let server_says = |kind: &str, fields: serde_json::Value| {
        let mut data = json!({ "key": "cli:ENG-7", "runner": "server" });
        data.as_object_mut()
            .unwrap()
            .extend(fields.as_object().unwrap().clone());
        Message::new(kind, data).subject("cli:ENG-7")
    };
    desktop.publish(&groom);
    desktop.publish(&server_says(
        "priory.task.claimed",
        json!({ "request": groom.id.to_string(), "subjects": ["linear:ENG-7"] }),
    ));
    desktop.publish(&server_says(
        "priory.task.held",
        json!({ "hold": "kept", "generation": 1 }),
    ));
    desktop.enter("ENG-7", &["zone:yellow"], json!({}));
    desktop.start();

    let items = desktop.until_items(|items| items.len() == 1 && items[0].1 != "-");
    assert_eq!(
        items[0].1,
        "linear:ENG-7 is active as cli:ENG-7 in groom on runner server"
    );
    desktop.keys_stay(&[]);

    desktop.publish(&server_says(
        "priory.task.held",
        json!({
        "hold": "ended",
        "generation": 2,
        "outcome": "done",
        "by": "groom/groom",
            "changed": herdr_bus::Timestamp::now().to_string(),
        }),
    ));
    desktop.until_keys(|keys| keys == ["linear:ENG-7"]);
    desktop.crash();
}

#[test]
fn a_pick_of_a_key_another_runner_holds_in_another_workflow_goes_to_that_runner() {
    let plain = "platform = { os = \"linux\" }\n";
    let mut desktop = placed("subject-same-key", "desktop", plain, plain, None);
    super::shared::shared_pool(&desktop);
    fs::write(desktop.dir.join("factory/workflows/groom.toml"), WORKFLOW).unwrap();
    let groom = raw("linear:ENG-7", json!({ "workflow": "groom" }));
    let server_says = |kind: &str, fields: serde_json::Value| {
        let mut data = json!({ "key": "linear:ENG-7", "runner": "server" });
        data.as_object_mut()
            .unwrap()
            .extend(fields.as_object().unwrap().clone());
        Message::new(kind, data).subject("linear:ENG-7")
    };
    desktop.publish(&groom);
    desktop.publish(&server_says(
        "priory.task.claimed",
        json!({ "request": groom.id.to_string(), "subjects": ["linear:ENG-7"] }),
    ));
    desktop.publish(&server_says(
        "priory.task.held",
        json!({ "hold": "kept", "generation": 1 }),
    ));
    desktop.enter("ENG-7", &["zone:yellow"], json!({}));
    desktop.start();

    desktop.until("inbox", |rows| {
        rows.iter().any(|row| {
            row[1] == "factory.task.requested" && row[2] == "linear:ENG-7" && row[4] == "elsewhere"
        })
    });
    desktop.until_items(|items| items.is_empty());
    desktop.keys_stay(&[]);
    desktop.crash();
}
