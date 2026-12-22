//! An abbot's projects: the daily wake starts the project's next issue while a slot under its
//! `workers` is free, waits while the project has as many workers as its cap, and adds no more
//! workers than it had free slots. A wake without the project gives no worker its label.

use super::abbot_wakes::{acting, lookout, woken};
use super::*;
use rusqlite::OptionalExtension;

const PROJECT: &str = "\n[caps]\nworkers = 2\n\n[projects.admin]\nname = \"Admin\"\nsource = { label = \"team=admin\" }\ngoal = \"Ship it.\"\nworkers = 1\n";

/// The daily wake of Lookout's project `admin`, for day `day`.
pub(crate) fn daily(day: u64) -> Message {
    let mut request = woken(day);
    let name = "abbot-lookout.admin";
    request.data["trigger"] = json!(name);
    request.data["workflow"] = json!(name);
    request.data["key"] = json!(format!("schedule:{name}-{day}"));
    request.data["labels"]["project"] = json!("admin");
    request
}

/// Lookout, given the project `admin`.
pub(crate) fn with_project(name: &str) -> Setup {
    let setup = lookout(name);
    let file = setup.dir.join("factory/abbots/lookout.toml");
    let abbot = fs::read_to_string(&file).unwrap();
    fs::write(&file, format!("{abbot}{PROJECT}")).unwrap();
    setup
}

/// `priory add` of a worker that does `text`, as a run's agent types it, with `flags`.
fn adding(setup: &Setup, flags: &[&str], text: &str) -> Command {
    let mut add = setup.command(env!("CARGO_BIN_EXE_priory"));
    add.args(["add", "--workflow", "implement", "--repo", "owner/repo"])
        .args(flags)
        .arg(setup.dir.join("factory"))
        .arg(text);
    add
}

/// Lookout with the project `admin`, whose first daily wake added one worker from its pane.
fn started_one(name: &str) -> (Setup, String) {
    let mut setup = with_project(name);
    setup.calls(&[ask(), ask()]);
    setup.publish(&daily(1));
    setup.start();
    setup.until("runs", |rows| {
        rows.first().is_some_and(|run| run[7] == "asleep")
    });
    let session = setup.rows("runs")[0][4].clone();
    let add = adding(&setup, &[], "Build the admin shell.");
    let added = setup.in_pane(&session, &add).output();
    assert!(added.status.success(), "{added:?}");
    let key = String::from_utf8_lossy(&added.stdout).trim().to_owned();
    setup.until("runs", |rows| rows.len() == 2 && rows[1][7] == "asleep");
    (setup, key)
}

fn db(setup: &Setup) -> rusqlite::Connection {
    rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap()
}

#[test]
fn the_daily_wake_starts_one_issue_when_a_slot_is_free() {
    let (setup, key) = started_one("abbot-project-daily");

    let (project, runs): (Option<String>, i64) = db(&setup)
        .query_row(
            "SELECT json_extract(labels, '$.project'), (SELECT count(*) FROM runs WHERE runs.task = tasks.id)
             FROM tasks WHERE key = ?1",
            [&key],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!((project.as_deref(), runs), (Some("admin"), 1));
}

#[test]
fn the_daily_wake_starts_none_while_the_projects_workers_are_full() {
    let (setup, _) = started_one("abbot-project-full");

    setup.publish(&daily(2));
    let wait = "waits: project admin of abbot lookout has 1 of 1 workers";
    let deadline = Instant::now() + Duration::from_secs(60);
    let reason = loop {
        let reason: Option<String> = db(&setup)
            .query_row(
                "SELECT reason FROM tasks WHERE key = 'schedule:abbot-lookout.admin-2'",
                [],
                |row| row.get(0),
            )
            .optional()
            .unwrap()
            .flatten();
        if reason.as_deref() == Some(wait) || Instant::now() > deadline {
            break reason;
        }
        std::thread::sleep(Duration::from_millis(100));
    };

    assert_eq!(
        reason.as_deref(),
        Some(wait),
        "{:?} {:?}",
        setup.rows("tasks"),
        setup.rows("runs")
    );
    assert_eq!(setup.rows("runs").len(), 2);
    let workers: i64 = db(&setup)
        .query_row(
            "SELECT count(*) FROM tasks WHERE trigger = 'cli'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(workers, 1);
}

#[test]
fn a_daily_wake_adds_no_more_workers_than_it_had_free_slots() {
    let (setup, _) = started_one("abbot-project-one-a-day");
    let session = setup.rows("runs")[0][4].clone();

    let add = adding(&setup, &[], "Build the admin tables.");
    let refused = setup.in_pane(&session, &add).output();

    assert!(!refused.status.success(), "{refused:?}");
    assert!(
        String::from_utf8_lossy(&refused.stderr).contains(
            "add refused: project admin of abbot lookout had 1 free worker slots when this wake started, and this wake added 1"
        ),
        "{refused:?}"
    );
    assert_eq!(setup.rows("runs").len(), 2);
}

#[test]
fn a_main_wakes_worker_drops_the_project_label_its_agent_passed() {
    let mut setup = with_project("abbot-project-main-wake");
    let session = acting(&mut setup);

    let add = adding(
        &setup,
        &["--label", "project=admin", "--label", "size=s"],
        "Find out why checkout fails.",
    );
    let added = setup.in_pane(&session, &add).output();

    assert!(added.status.success(), "{added:?}");
    let key = String::from_utf8_lossy(&added.stdout).trim().to_owned();
    setup.until("tasks", |rows| rows.iter().any(|row| row.contains(&key)));
    let labels: String = db(&setup)
        .query_row("SELECT labels FROM tasks WHERE key = ?1", [&key], |row| {
            row.get(0)
        })
        .unwrap();
    let labels: serde_json::Value = serde_json::from_str(&labels).unwrap();
    assert_eq!(labels, json!({ "abbot": "lookout", "size": "s" }));
}
