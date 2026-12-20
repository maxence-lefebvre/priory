//! An abbot's projects: the daily wake starts the project's next issue while a slot under its
//! `workers` is free, and waits while the project runs as many workers as its cap.

use super::abbot_wakes::{lookout, woken};
use super::*;
use rusqlite::OptionalExtension;

const PROJECT: &str = "\n[caps]\nworkers = 2\n\n[projects.admin]\nname = \"Admin\"\nsource = { label = \"team=admin\" }\ngoal = \"Ship it.\"\nworkers = 1\n";

/// The daily wake of Lookout's project `admin`, for day `day`.
fn daily(day: u64) -> Message {
    let mut request = woken(day);
    let name = "abbot-lookout.admin";
    request.data["trigger"] = json!(name);
    request.data["workflow"] = json!(name);
    request.data["key"] = json!(format!("schedule:{name}-{day}"));
    request.data["labels"]["project"] = json!("admin");
    request
}

/// Lookout with the project `admin`, whose first daily wake added one worker from its pane.
fn started_one(name: &str) -> (Setup, String) {
    let mut setup = lookout(name);
    let file = setup.dir.join("factory/abbots/lookout.toml");
    let abbot = fs::read_to_string(&file).unwrap();
    fs::write(&file, format!("{abbot}{PROJECT}")).unwrap();
    setup.calls(&[ask(), ask()]);
    setup.publish(&daily(1));
    setup.start();
    setup.until("runs", |rows| {
        rows.first().is_some_and(|run| run[7] == "asleep")
    });
    let session = setup.rows("runs")[0][4].clone();
    let mut add = setup.command(env!("CARGO_BIN_EXE_priory"));
    add.args(["add", "--workflow", "implement", "--repo", "owner/repo"])
        .arg(setup.dir.join("factory"))
        .arg("Build the admin shell.");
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
    let wait = "waits: project admin of abbot lookout runs 1 of 1 workers";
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
