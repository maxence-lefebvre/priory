//! `priory runners`: each runner's lease, features and newest want, in text and JSON.

#[allow(dead_code)]
mod harness;

use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Output;

/// A factory of runners `desktop`, `laptop` and `server`, and a state file whose log time is 10:05.
/// `desktop` wanted at 10:04 and names a feature, `laptop` wanted at 10:01, and `server` never.
fn setup(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("runners")
        .join(name);
    let _ = fs::remove_dir_all(&dir);
    for (path, text) in [
        ("factory/factory.toml", "name = \"runners\"\n"),
        (
            "factory/runners/desktop.toml",
            "platform = { os = \"linux\" }\n",
        ),
        (
            "factory/runners/laptop.toml",
            "platform = { os = \"linux\" }\n",
        ),
        (
            "factory/runners/server.toml",
            "platform = { os = \"linux\" }\n",
        ),
    ] {
        let file = dir.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }
    // Any write opens the state file and brings its schema up to date.
    let opened = priory(&dir, &["pause"]);
    assert!(opened.status.success(), "{opened:?}");
    let db = rusqlite::Connection::open(dir.join("priory.db")).unwrap();
    let second = |time: &str| time.parse::<jiff::Timestamp>().unwrap().as_second();
    let want = |runner: &str, time: &str, lanes: Value| {
        let data = json!({
            "runner": runner,
            "want": format!("want-{runner}"),
            "room": { "memory_gb": 21, "disk_gb": 140, "load": 3.2, "ceiling": 19.8 },
            "full": {
                "lanes": lanes, "triggers": [], "review_lanes": [], "review_batches": [],
                "spend_lanes": [], "spend_triggers": []
            },
            "clones": ["owner/name"],
        });
        db.execute(
            "INSERT INTO runner_wants (runner, want, time, data) VALUES (?1, ?2, ?3, ?4)",
            rusqlite::params![runner, format!("want-{runner}"), time, data.to_string()],
        )
        .unwrap();
    };
    db.execute_batch(&format!(
        "DELETE FROM pause;
         INSERT INTO leases (runner, alive) VALUES ('desktop', {}), ('laptop', {});
         INSERT INTO runner_features (runner, features) VALUES ('desktop', '[\"wants\"]');",
        second("2026-12-22T10:05:00Z"),
        second("2026-12-22T10:04:30Z"),
    ))
    .unwrap();
    want("desktop", "2026-12-22T10:04:00Z", json!(["owner/name"]));
    want("laptop", "2026-12-22T10:01:00Z", json!([]));
    dir
}

fn priory(dir: &Path, args: &[&str]) -> Output {
    harness::priory()
        .args(args)
        .env("PRIORY_DB", dir.join("priory.db"))
        .env("PRIORY_HOME", dir.join("home"))
        .output()
        .unwrap()
}

#[test]
fn runners_prints_each_runners_room_and_reads_a_stale_want_as_no_room() {
    let dir = setup("text");
    let factory = dir.join("factory");

    let output = priory(&dir, &["runners", factory.to_str().unwrap()]);

    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        "runner\talive\tfeatures\troom\tfull\n\
         desktop\t0s ago\twants\t21 GB memory, 140 GB disk, load 3.2 under 19.8; want 60s old\tlanes owner/name\n\
         laptop\t30s ago\t-\tno room: its want is 4m old\t-\n\
         server\tnever\t-\tno room: no want\t-\n"
    );
}

#[test]
fn runners_json_names_each_wants_age_and_whether_it_is_live() {
    let dir = setup("json");
    let factory = dir.join("factory");

    let output = priory(&dir, &["runners", factory.to_str().unwrap(), "--json"]);

    assert!(output.status.success(), "{output:?}");
    let listed: Value = serde_json::from_slice(&output.stdout).unwrap();
    let runners = listed["runners"].as_array().unwrap();
    assert_eq!(runners.len(), 3);
    assert_eq!(runners[0]["runner"], "desktop");
    assert_eq!(runners[0]["alive"], "2026-12-22T10:05:00Z");
    assert_eq!(runners[0]["features"], json!(["wants"]));
    assert_eq!(runners[0]["room"], true);
    assert_eq!(runners[0]["want"]["age_seconds"], 60);
    assert_eq!(runners[0]["want"]["live"], true);
    assert_eq!(runners[0]["want"]["full"]["lanes"], json!(["owner/name"]));
    assert_eq!(runners[0]["want"]["clones"], json!(["owner/name"]));
    assert_eq!(runners[1]["room"], false);
    assert_eq!(runners[1]["want"]["age_seconds"], 240);
    assert_eq!(runners[1]["want"]["live"], false);
    assert_eq!(runners[2]["alive"], Value::Null);
    assert_eq!(runners[2]["want"], Value::Null);
    assert_eq!(runners[2]["room"], false);
}
