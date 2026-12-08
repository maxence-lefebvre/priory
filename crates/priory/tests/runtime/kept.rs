use super::*;

/// The default workflow, whose model step keeps its process when it sleeps.
fn kept_workflow() -> String {
    WORKFLOW.replace(
        "prompt = \"Implement the issue.\"\n",
        "prompt = \"Implement the issue.\"\nkeep = true\n",
    )
}

fn alive(setup: &Setup, name: &str) -> bool {
    setup
        .tmux(&["has-session", "-t", &format!("={name}")])
        .status
        .success()
}

fn hour() -> serde_json::Value {
    wait(json!({ "type": "time", "until": "1 hour" }))
}

/// Starts `tasks` tasks at the kept step, each of whose first turn makes `call`, and returns once
/// every run slept.
fn kept(name: &str, settings: &str, tasks: u64, call: serde_json::Value) -> Setup {
    let mut setup = Setup::with_workflow(name, &kept_workflow());
    fs::write(setup.dir.join("factory/factory.toml"), settings).unwrap();
    setup.calls(&vec![call; tasks as usize]);
    for issue in 0..tasks {
        setup.publish(&requested(42 + issue));
    }
    setup.start();
    setup.until("runs", |rows| {
        rows.len() == tasks as usize && rows.iter().all(|row| row[7] == "asleep")
    });
    setup
}

#[test]
fn a_kept_step_that_sleeps_keeps_its_agent_and_a_wake_types_into_the_same_process() {
    let setup = kept("kept-wake", "name = \"demo\"", 1, wait(on_pull_7("checks")));
    let pid = fs::read_to_string(setup.dir.join("fake/pid")).unwrap();
    std::thread::sleep(Duration::from_millis(1500));
    assert!(alive(&setup, "priory-1"));
    assert_eq!(setup.rows("tasks")[0][4], "asleep");

    setup.publish(&check(2, 0));

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    let runs = setup.rows("runs");
    assert_eq!(runs.len(), 2);
    assert_eq!(runs[1][3..5], runs[0][3..5]);
    assert_eq!(fs::read_to_string(setup.dir.join("fake/pid")).unwrap(), pid);
    assert!(setup.typed()[1].starts_with("github.check_run.completed owner/repo#7 {"));
}

#[test]
fn a_kept_run_past_keep_max_stops_the_longest_idle_process() {
    let setup = kept(
        "kept-max",
        "name = \"demo\"\n\n[keep]\nmax = 2\n",
        3,
        hour(),
    );

    setup.gone("priory-1");

    std::thread::sleep(Duration::from_millis(1500));
    assert!(alive(&setup, "priory-2") && alive(&setup, "priory-3"));
    assert_eq!(with(&setup.rows("tasks"), 4, "asleep"), 3);
}

#[test]
fn a_daemon_start_keeps_a_kept_process_and_stops_one_that_started_with_another_kit() {
    let mut setup = kept("kept-restart", "name = \"demo\"", 2, hour());
    setup.crash();
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.execute("UPDATE runs SET kit_hash = 'stale' WHERE task = 2", [])
        .unwrap();

    setup.start();

    setup.gone("priory-2");
    std::thread::sleep(Duration::from_millis(1500));
    assert!(alive(&setup, "priory-1"));
}

#[test]
fn attach_watches_a_kept_run_and_refuses_to_type_into_it() {
    let setup = kept("kept-attach", "name = \"demo\"", 1, hour());

    let typing = setup.priory(&["attach", "1", "--print"]);
    let watching = setup.priory(&["attach", "--run", "1", "--read-only", "--print"]);

    assert_eq!(
        String::from_utf8(typing.stderr).unwrap(),
        "priory attach: run 1 of task 1 is kept between wakes, and no one types into a kept run; attach with --read-only to watch it\n"
    );
    assert!(watching.status.success(), "{watching:?}");
    assert_eq!(
        String::from_utf8(watching.stdout).unwrap(),
        format!(
            "tmux -S {} attach-session -f read-only,ignore-size -t '=priory-1'\n",
            socket(&setup)
        )
    );
    assert_eq!(setup.rows("runs").len(), 1);
}

#[test]
fn cancelling_a_task_stops_its_kept_process() {
    let setup = kept("kept-cancel", "name = \"demo\"", 1, hour());
    assert!(alive(&setup, "priory-1"));

    person(&setup, "cancel", &["1"]);

    setup.gone("priory-1");
}
