//! Tasks behind the head of the queue that waits for room (docs/daemon/room.md).

use super::*;
use std::time::{SystemTime, UNIX_EPOCH};

const BEHIND: &str = "waits behind task 1, which waits for room";

/// The row of task `id`.
fn task<'a>(rows: &'a [Vec<String>], id: &str) -> &'a [String] {
    rows.iter().find(|row| row[0] == id).unwrap()
}

/// The task of each run, in start order.
fn started(setup: &Setup) -> Vec<String> {
    setup
        .rows("runs")
        .into_iter()
        .map(|row| row[1].clone())
        .collect()
}

#[test]
fn a_task_behind_a_head_that_waits_for_load_shows_the_load_and_the_head_starts_first() {
    let mut setup = Setup::new("passes-load");
    setup.load(100.0);
    setup.publish(&requested(42));
    setup.publish(&requested(43));

    setup.start();

    let load = "waits for room: load 100.00 on ";
    setup.until("tasks", |rows| {
        rows.len() == 2 && rows.iter().all(|row| row[7].starts_with(load))
    });
    assert!(setup.rows("runs").is_empty());
    setup.load(0.0);
    setup.until("tasks", |rows| with(rows, 4, "running") == 2);
    assert_eq!(started(&setup), ["1", "2"]);
}

#[test]
fn a_head_that_waits_for_memory_lets_two_tasks_that_fit_start_first_then_holds_the_rest() {
    let mut setup = Setup::new("passes-memory");
    with_review(&setup, "20GB");
    // 20 GB free keeps 6.4: room for three reviewers of 4 GB, not for the implementer's 20.
    setup.memory(20);
    setup.hold("hold-stop");
    setup.publish(&requested_in(42, Some("now")));
    for issue in [43, 44, 45] {
        setup.publish(&review_requested(issue));
    }

    setup.start();

    let tasks = setup.until("tasks", |rows| {
        rows.len() == 4 && task(rows, "4")[7] == BEHIND
    });
    assert!(
        task(&tasks, "1")[7].starts_with("waits for room: "),
        "{tasks:?}"
    );
    // Their worktrees are made on threads, so their runs start a pass or two later.
    setup.until("runs", |rows| rows.len() == 2);
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(started(&setup), ["2", "3"]);
    setup.memory(40);
    setup.until("tasks", |rows| with(rows, 4, "running") == 4);
    assert_eq!(started(&setup), ["2", "3", "1", "4"]);
}

#[test]
fn a_head_that_waits_for_a_pause_in_its_wait_for_memory_gives_no_new_passes() {
    let mut setup = Setup::new("passes-pause");
    with_review(&setup, "20GB");
    setup.memory(20);
    setup.hold("hold-stop");
    setup.publish(&requested_in(42, Some("now")));
    for issue in [43, 44, 45] {
        setup.publish(&review_requested(issue));
    }
    setup.start();
    setup.until("tasks", |rows| {
        rows.len() == 4 && task(rows, "4")[7] == BEHIND
    });
    setup.until("runs", |rows| rows.len() == 2);
    assert_eq!(started(&setup), ["2", "3"]);

    assert!(setup.priory(&["pause"]).status.success());
    setup.until("tasks", |rows| {
        task(rows, "1")[7].starts_with("waits: priory is paused")
    });
    assert!(setup.priory(&["unpause"]).status.success());

    setup.until("tasks", |rows| {
        task(rows, "1")[7].starts_with("waits for room: ")
    });
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(started(&setup), ["2", "3"]);
    assert_eq!(task(&setup.rows("tasks"), "4")[7], BEHIND);
}

#[test]
fn a_head_a_person_moved_to_the_top_holds_every_task_behind_it() {
    let mut setup = Setup::new("passes-moved");
    with_review(&setup, "20GB");
    setup.memory(20);
    setup.publish(&review_requested(42));
    setup.publish(&requested(43));
    route(&setup);
    moved(&setup, &["2", "--top"]);

    setup.start();

    setup.until("tasks", |rows| {
        rows.len() == 2 && task(rows, "1")[7] == "waits behind task 2, which waits for room"
    });
    std::thread::sleep(Duration::from_millis(1500));
    assert!(setup.rows("runs").is_empty());
}

#[test]
fn a_head_that_waits_for_a_usage_cap_holds_no_one() {
    let mut setup = Setup::new("passes-usage");
    with_review(&setup, "4GB");
    fs::write(setup.dir.join("factory/agents/reviewer/agent.md"), CODEX).unwrap();
    fs::write(
        setup.dir.join("factory/factory.toml"),
        "name = \"demo\"\n\n[caps.usage.seven_day]\nceiling = 40\n",
    )
    .unwrap();
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let snapshot = format!(
        r#"{{"at": {}, "five_hour": null, "seven_day": {{"used_percentage": 41, "resets_at": {}}}}}"#,
        now - 30,
        now + 3600
    );
    let home = setup.dir.join("home");
    let file = home.join(".cache/over9k/usage/claude.json");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, snapshot).unwrap();
    setup.publish(&requested(42));
    setup.publish(&review_requested(43));
    let exe = Path::new(env!("CARGO_BIN_EXE_priory"));

    setup.start_with(exe, &[("HOME", home.to_str().unwrap())]);

    let tasks = setup.until("tasks", |rows| {
        rows.len() == 2 && task(rows, "2")[4] == "running"
    });
    assert!(
        task(&tasks, "1")[7].starts_with("waits: usage cap"),
        "{tasks:?}"
    );
}

#[test]
fn a_head_that_a_runners_filter_holds_holds_no_one() {
    let mut setup = Setup::new("passes-filter");
    for (path, content) in [
        ("factory/runners/desktop.toml", OSS_OFF_BY_DAY),
        ("proc/sys/kernel/hostname", "desktop\n"),
    ] {
        let file = setup.dir.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, content).unwrap();
    }
    setup.publish(&oss(42));
    setup.publish(&requested(43));
    let exe = Path::new(env!("CARGO_BIN_EXE_priory"));

    setup.start_with(exe, &[("PRIORY_NOW", WORK_HOURS)]);

    let tasks = setup.until("tasks", |rows| {
        rows.len() == 2 && task(rows, "2")[4] == "running"
    });
    assert_eq!(
        task(&tasks, "1")[7],
        "runner desktop's filter !project=oss holds it until 18:00"
    );
}
