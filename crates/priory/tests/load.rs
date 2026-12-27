//! A load test: one daemon state with hundreds of tasks, thousands of inbox events, hundreds of
//! asks and thousands of trace records. It prints how long each read and routing step takes and
//! fails when one passes its budget. Run it with:
//!
//! ```sh
//! cargo test -p priory --test load --release -- --ignored --nocapture
//! LOAD_SCALE=10 cargo test -p priory --test load --release -- --ignored --nocapture
//! ```
//!
//! `LOAD_SCALE` multiplies every count. The budgets do not scale: they hold at ten times the load.

#[allow(dead_code)]
mod harness;
#[allow(dead_code)]
mod loaded;

use loaded::*;
use std::time::{Duration, Instant};

/// The longest each measurement may take, in milliseconds, on a release build.
const BUDGETS: [(&str, u128); 11] = [
    ("daemon tick", 1_000),
    ("route 100 issues", 3_000),
    ("desk --json", 500),
    ("report attention", 500),
    ("report costs", 500),
    ("GET /api/asks", 500),
    ("GET /api/tasks", 500),
    ("GET /api/runbooks, 19 PRs", 500),
    ("GET /api/runbooks, 500 steps", 500),
    ("GET /api/events wake", 250),
    ("revision bump, one write", 50),
];

#[test]
#[ignore = "a load test: run it with --ignored, on a release build"]
fn the_daemon_reads_and_routes_within_budget_on_a_loaded_state() {
    let mut load = Load::new();
    load.seed();
    let factory = load.factory();
    let mut measured: Vec<(&str, Duration)> = Vec::new();

    measured.push((
        "daemon tick",
        slowest(3, || load.time(&["daemon", &factory, "--once"])),
    ));
    load.publish_new_issues();
    measured.push((
        "route 100 issues",
        load.time(&["daemon", &factory, "--once"]),
    ));
    measured.push(("desk --json", slowest(3, || load.time(&["desk", "--json"]))));
    measured.push((
        "report attention",
        slowest(3, || {
            load.time(&["report", "attention", "--since", "2026-11-10T00:00:00Z"])
        }),
    ));
    measured.push((
        "report costs",
        slowest(3, || load.time(&["costs", &factory])),
    ));

    let address = load.serve();
    measured.push((
        "GET /api/asks",
        slowest(5, || timed_get(&address, "/api/asks")),
    ));
    measured.push((
        "GET /api/tasks",
        slowest(5, || timed_get(&address, "/api/tasks")),
    ));
    load.seed_runbook("runbook:nineteen", 100_000, 19);
    measured.push((
        "GET /api/runbooks, 19 PRs",
        slowest(5, || timed_get(&address, "/api/runbooks")),
    ));
    load.seed_runbook("runbook:five-hundred", 200_000, 500);
    measured.push((
        "GET /api/runbooks, 500 steps",
        slowest(5, || timed_get(&address, "/api/runbooks")),
    ));
    let runbooks: serde_json::Value =
        serde_json::from_str(&get(&address, "/api/runbooks")).unwrap();
    let statuses: Vec<&str> = runbooks["runbooks"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|runbook| runbook["steps"].as_array().unwrap())
        .map(|step| step["status"].as_str().unwrap())
        .collect();
    assert_eq!(statuses.len(), 519);
    assert!(
        statuses.iter().all(|status| *status == "ready to merge"),
        "{statuses:?}"
    );

    let seeded: serde_json::Value = serde_json::from_str(&get(&address, "/api/tasks")).unwrap();
    assert_eq!(
        seeded["tasks"].as_array().unwrap().len() as i64,
        counts().tasks + NEW_ISSUES as i64
    );
    let attention = load.priory(&[
        "report",
        "attention",
        "--since",
        "2026-11-10T00:00:00Z",
        "--json",
    ]);
    let attention: serde_json::Value = serde_json::from_slice(&attention.stdout).unwrap();
    assert_eq!(
        attention["tasks"].as_array().unwrap().len() as i64,
        counts().tasks
    );

    let revision = revision(&load);
    let waiting = {
        let address = address.clone();
        std::thread::spawn(move || {
            get(
                &address,
                &format!("/api/events?since={revision}&timeout=10"),
            );
            Instant::now()
        })
    };
    std::thread::sleep(Duration::from_millis(500));
    let db = load.db();
    let written = Instant::now();
    db.execute("UPDATE tasks SET lane = 'lane-9' WHERE id = 1", [])
        .unwrap();
    let committed = Instant::now();
    let write = committed - written;
    measured.push((
        "GET /api/events wake",
        waiting.join().unwrap().saturating_duration_since(committed),
    ));
    measured.push(("revision bump, one write", write));

    println!("\n{:<28}{:>10}{:>10}", "measure", "ms", "budget");
    let mut over = Vec::new();
    for (name, took) in &measured {
        let budget = BUDGETS.iter().find(|(budget, _)| budget == name).unwrap().1;
        println!("{name:<28}{:>10}{budget:>10}", took.as_millis());
        if took.as_millis() > budget {
            over.push(*name);
        }
    }
    assert!(over.is_empty(), "over budget: {over:?}");
}
