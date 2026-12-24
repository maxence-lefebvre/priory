use super::*;

/// The default workflow, whose model step keeps its process when it sleeps.
pub(crate) fn kept_workflow() -> String {
    WORKFLOW.replace(
        "prompt = \"Implement the issue.\"\n",
        "prompt = \"Implement the issue.\"\nkeep = true\n",
    )
}

pub(crate) fn alive(setup: &Setup, name: &str) -> bool {
    setup
        .tmux(&["has-session", "-t", &format!("={name}")])
        .status
        .success()
}

pub(crate) fn hour() -> serde_json::Value {
    wait(json!({ "type": "time", "until": "1 hour" }))
}

/// Starts `tasks` tasks at the kept step, each of whose first turn makes `call`, and returns once
/// every run slept.
fn kept(name: &str, settings: &str, tasks: u64, call: serde_json::Value) -> Setup {
    kept_with(name, settings, tasks, call, Setup::start)
}

/// `kept`, with the daemon started by `start`.
fn kept_with(
    name: &str,
    settings: &str,
    tasks: u64,
    call: serde_json::Value,
    start: impl FnOnce(&mut Setup),
) -> Setup {
    let mut setup = Setup::with_workflow(name, &kept_workflow());
    fs::write(setup.dir.join("factory/factory.toml"), settings).unwrap();
    setup.calls(&vec![call; tasks as usize]);
    for issue in 0..tasks {
        setup.publish(&requested(42 + issue));
    }
    start(&mut setup);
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
    assert!(unmarked(&setup.typed()[1]).starts_with("github.check_run.completed owner/repo#7 {"));
}

#[test]
fn a_kept_run_past_keep_max_stops_the_longest_idle_process() {
    let mut setup = Setup::with_workflow("kept-max", &kept_workflow());
    fs::write(
        setup.dir.join("factory/factory.toml"),
        "name = \"demo\"\n\n[keep]\nmax = 2\n",
    )
    .unwrap();
    setup.calls(&vec![hour(); 3]);
    setup.start();
    // Each task starts once the one before it sleeps, so task 1's process is the longest idle.
    for (tasks, issue) in (1..=3).zip(42..) {
        setup.publish(&requested(issue));
        setup.until("runs", |rows| {
            rows.len() == tasks && rows.iter().all(|row| row[7] == "asleep")
        });
    }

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
fn a_daemon_start_keeps_a_kept_process_whose_step_names_its_skills() {
    let workflow = kept_workflow().replacen("keep = true\n", "keep = true\nskills = [\"a\"]\n", 1);
    let mut setup = Setup::with_workflow("kept-step-skills", &workflow);
    for name in ["a", "b"] {
        let folder = setup.dir.join("factory/skills").join(name);
        fs::create_dir_all(&folder).unwrap();
        let skill = format!("---\nname: {name}\ndescription: Does {name}.\n---\nDo {name}.\n");
        fs::write(folder.join("SKILL.md"), skill).unwrap();
    }
    setup.calls(&[hour()]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("runs", |rows| rows.len() == 1 && rows[0][7] == "asleep");
    setup.crash();

    setup.start();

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

/// Writes a plan snapshot of `used` percent of the seven-day window, taken now, in `home`.
fn plan_snapshot(home: &Path, used: f64) {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let file = home.join(".cache/over9k/usage/claude.json");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(
        &file,
        format!(
            r#"{{"at": {now}, "five_hour": null, "seven_day": {{"used_percentage": {used}, "resets_at": {}}}}}"#,
            now + 3600
        ),
    )
    .unwrap();
}

#[test]
fn a_usage_cap_holds_a_wake_into_a_kept_process() {
    let setup = kept_with(
        "kept-usage",
        "name = \"demo\"\n\n[caps.usage.seven_day]\nceiling = 40\n",
        1,
        wait(on_pull_7("checks")),
        |setup| {
            let home = setup.dir.join("home");
            plan_snapshot(&home, 10.0);
            let exe = Path::new(env!("CARGO_BIN_EXE_priory"));
            setup.start_with(exe, &[("HOME", home.to_str().unwrap())]);
        },
    );
    std::thread::sleep(Duration::from_secs(1));
    plan_snapshot(&setup.dir.join("home"), 90.0);

    setup.publish(&check(2, 0));

    let tasks = setup.until("tasks", |rows| rows[0][7].starts_with("waits: usage cap"));
    assert_eq!(tasks[0][4], "ready", "{tasks:?}");
    assert_eq!(setup.rows("runs").len(), 1);
    assert!(alive(&setup, "priory-1"));
}

#[test]
fn a_kept_process_idle_past_keep_idle_stops_and_its_task_sleeps_on() {
    let setup = kept(
        "kept-idle",
        "name = \"demo\"\n\n[keep]\nidle = \"2s\"\n",
        1,
        hour(),
    );

    setup.gone("priory-1");

    assert_eq!(setup.rows("tasks")[0][4], "asleep");
    assert_eq!(setup.rows("runs").len(), 1);
}

#[test]
fn a_task_that_waits_for_memory_stops_an_idle_kept_process() {
    let setup = kept("kept-yield", "name = \"demo\"", 1, hour());
    assert!(alive(&setup, "priory-1"));

    setup.memory(1);
    setup.publish(&requested(43));

    setup.gone("priory-1");
    let tasks = setup.rows("tasks");
    assert_eq!(tasks[0][4], "asleep");
    assert_eq!(setup.rows("runs").len(), 1);
}

/// Starts one kept task per message of `requests` on runner `desktop`, the factory's one runner,
/// whose file has no filter yet, each with `calls` for its turns, and returns once every run slept.
fn kept_on_desktop(name: &str, requests: &[Message], calls: &[serde_json::Value]) -> Setup {
    let mut setup = Setup::with_workflow(name, &kept_workflow());
    for (path, content) in [
        (
            "factory/runners/desktop.toml",
            "platform = { os = \"linux\" }\n",
        ),
        ("proc/sys/kernel/hostname", "desktop\n"),
    ] {
        let file = setup.dir.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, content).unwrap();
    }
    setup.calls(calls);
    for request in requests {
        setup.publish(request);
    }
    setup.start();
    setup.until("runs", |rows| {
        rows.len() == requests.len() && rows.iter().all(|row| row[7] == "asleep")
    });
    setup
}

fn filter(setup: &Setup, runner_file: &str) {
    write_atomic(&setup.dir.join("factory/runners/desktop.toml"), runner_file);
}

pub(crate) fn kept_stops(setup: &Setup, task: &str) -> serde_json::Value {
    let shown = setup.priory(&["task", task, "--json"]);
    let task: serde_json::Value = serde_json::from_slice(&shown.stdout).unwrap();
    task["kept_stops"].clone()
}

#[test]
fn a_filter_that_now_excludes_a_kept_task_stops_its_process_and_says_why() {
    let setup = kept_on_desktop("kept-filter", &[oss(42)], &[hour()]);
    assert!(alive(&setup, "priory-1"));

    filter(&setup, NO_OSS);

    setup.gone("priory-1");
    assert_eq!(setup.rows("tasks")[0][4], "asleep");
    let stops = kept_stops(&setup, "1");
    assert_eq!(
        [&stops[0]["run"], &stops[0]["reason"], &stops[0]["why"]],
        [
            &json!("1"),
            &json!("filter"),
            &json!("runner desktop's filter !project=oss holds it")
        ],
        "{stops}"
    );
    let text = String::from_utf8(setup.priory(&["task", "1"]).stdout).unwrap();
    assert!(
        text.contains("kept process of run 1 stopped at ")
            && text.contains(": runner desktop's filter !project=oss holds it\n"),
        "{text}"
    );
}

#[test]
fn a_filter_change_keeps_the_process_of_a_kept_task_it_still_accepts() {
    let setup = kept_on_desktop(
        "kept-filter-match",
        &[oss(42), requested(43)],
        &[hour(), hour()],
    );

    filter(&setup, NO_OSS);

    assert!(setup.rows("tasks")[0][1].ends_with("#42"));
    setup.gone("priory-1");
    assert!(alive(&setup, "priory-2"));
    assert_eq!(kept_stops(&setup, "2"), json!([]));
}

#[test]
fn a_filter_change_during_a_wakes_turn_stops_the_process_only_once_the_turn_ends() {
    let setup = kept_on_desktop(
        "kept-filter-live",
        &[oss(42)],
        &[wait(on_pull_7("checks")), hour()],
    );
    setup.hold("hold-stop");
    setup.publish(&check(2, 0));
    setup.until("runs", |rows| rows.len() == 2 && rows[1][7] == "-");

    filter(&setup, NO_OSS);
    // A reload takes about two seconds; the turn still runs after it.
    std::thread::sleep(Duration::from_secs(4));
    assert!(alive(&setup, "priory-1"));
    assert_eq!(setup.rows("runs")[1][7], "-");
    assert_eq!(kept_stops(&setup, "1"), json!([]));
    setup.release("hold-stop");

    setup.gone("priory-1");
    assert_eq!(kept_stops(&setup, "1")[0]["run"], json!("2"));
}
