//! The walk past a full lane, `cooldown`, and a drop that a zone change lifts.

use super::*;

pub(super) const ERRORS_TRIGGER: &str = r#"
source = "linear.view"
view = "0a1b2c3d4e5f"
on = "issue.entered"
repo = "owner/repo"
workflow = "implement"
key = "issue.identifier"
pool = "errors"
"#;

/// A factory whose `errors` pool comes before `backlog`, and whose lane `a/x` runs one task at most.
pub(super) fn two_pools(name: &str) -> Setup {
    let setup = Setup::pooled(name);
    for (path, content) in [
        ("factory/triggers/errors.toml", ERRORS_TRIGGER),
        (
            "factory/keep-busy.toml",
            "[[pools]]\nname = \"errors\"\n\n[[pools]]\nname = \"backlog\"\n",
        ),
        ("factory/lanes.toml", "[lane.\"a/x\"]\nmax_running = 1\n"),
    ] {
        fs::write(setup.dir.join(path), content).unwrap();
    }
    setup
}

/// Fills the errors pool with ENG-1 of lane `a/x` and the backlog pool with ENG-2 of lane `b/y`.
pub(super) fn enter_both(setup: &Setup) {
    setup.enter(
        "ENG-1",
        &["zone:yellow"],
        json!({ "trigger": "errors", "lane": "a/x" }),
    );
    setup.enter("ENG-2", &["zone:yellow"], json!({ "lane": "b/y" }));
}

#[test]
fn a_full_lane_lets_a_lower_pools_item_start_and_the_pause_stops_the_walk() {
    let mut setup = two_pools("walk-full-lane");
    setup.hold("hold-call");
    setup.calls(&vec![result("passed"); 3]);
    setup.publish(&requested_lane(42, "a/x"));
    setup.start();
    setup.until("tasks", |rows| with(rows, 4, "running") == 1);
    assert!(setup.priory(&["pause"]).status.success());

    enter_both(&setup);
    setup.until_items(|items| items.len() == 1);
    setup.keys_stay(&["github:owner/repo#42"]);

    assert!(setup.priory(&["unpause"]).status.success());
    setup.until_keys(|keys| keys == ["github:owner/repo#42", "linear:ENG-2"]);
    setup.keys_stay(&["github:owner/repo#42", "linear:ENG-2"]);

    setup.release("hold-call");
    setup.until_keys(|keys| keys.len() == 3);
    assert_eq!(setup.picked()[2][0], "linear:ENG-1");
}

#[test]
fn a_lane_spend_cap_passes_to_the_next_pool_and_a_factory_cap_stops_the_walk() {
    for (name, caps, picked) in [
        (
            "walk-lane-cap",
            "[caps.lanes.\"a/x\"]\nday = 50.0\n",
            &["github:owner/repo#42", "linear:ENG-2"][..],
        ),
        (
            "walk-factory-cap",
            "[caps]\nday = 50.0\n",
            &["github:owner/repo#42"][..],
        ),
    ] {
        let mut setup = two_pools(name);
        setup.caps(caps);
        setup.calls(&[result("passed"), result("passed")]);
        setup.publish(&requested_lane(42, "a/x"));
        setup.start();
        // Task 1 spends $101 of the day's $50.
        setup.until("tasks", |rows| {
            rows.first()
                .is_some_and(|row| ["done", "held"].contains(&row[4].as_str()))
        });

        enter_both(&setup);

        setup.until_keys(|keys| keys.len() == picked.len());
        setup.keys_stay(picked);
    }
}

#[test]
fn a_failed_item_waits_out_its_cooldown_and_the_line_names_it() {
    let mut setup = Setup::pooled("walk-cooldown");
    fs::write(
        setup.dir.join("factory/keep-busy.toml"),
        "[[pools]]\nname = \"backlog\"\ncooldown = \"1h\"\n",
    )
    .unwrap();
    // Every run crashes before any result, which fails the task.
    setup.calls(&[]);
    setup.hold("crash");
    setup.enter("ENG-5", &["zone:yellow"], json!({}));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "failed")
    });
    setup.release("crash");
    setup.calls(&[result("passed")]);

    setup.enter("ENG-5", &["zone:yellow"], json!({}));

    let items = setup.until_items(|items| items.len() == 1 && items[0].1 != "-");
    assert!(
        items[0]
            .1
            .starts_with("task 1 failed: it waits out its cooldown until "),
        "{items:?}"
    );
    setup.until_keep_busy(|line| {
        line["idle"]
            .as_str()
            .is_some_and(|idle| idle.starts_with("task 1 failed: it waits out its cooldown until "))
    });
    setup.keys_stay(&["linear:ENG-5"]);

    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.busy_timeout(Duration::from_secs(10)).unwrap();
    db.execute(
        "UPDATE tasks SET changed = strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-61 minutes')
         WHERE id = 1",
        [],
    )
    .unwrap();
    setup.until_keys(|keys| keys == ["linear:ENG-5", "linear:ENG-5"]);
}

#[test]
fn a_dropped_item_is_picked_again_after_a_zone_change() {
    let mut setup = zoned("walk-drop-zone", "[zones.green]\nworkflow = \"ship\"\n");
    set_by(&setup, "zone:green", "person");
    setup.calls(&[result("passed")]);
    let held = json!({ "hold": { "reason": "waits for a person" } });
    setup.enter("ENG-5", &["zone:yellow"], held);
    setup.start_with(Path::new(env!("CARGO_BIN_EXE_priory")), &linear_key());
    setup.until_keys(|keys| keys.len() == 1);
    assert!(setup.priory(&["cancel", "1"]).status.success());

    setup.enter("ENG-5", &["zone:yellow"], json!({}));
    let items = setup.until_items(|items| items.len() == 1);
    assert_eq!(
        items[0].1,
        "a person dropped task 1: `priory pools unskip linear:ENG-5` or a zone change puts it back"
    );
    setup.keys_stay(&["linear:ENG-5"]);

    setup.enter("ENG-5", &["zone:green"], json!({}));
    setup.until_keys(|keys| keys == ["linear:ENG-5", "linear:ENG-5"]);
    assert_eq!(zone_fields(&setup)[1][2], "hands-off");
}

#[test]
fn a_drop_with_no_recorded_zone_holds_until_unskip() {
    let mut setup = zoned("walk-drop-unzoned", "[zones.green]\nworkflow = \"ship\"\n");
    set_by(&setup, "zone:green", "person");
    setup.calls(&[result("passed")]);
    let held = json!({ "hold": { "reason": "waits for a person" } });
    setup.enter("ENG-5", &["zone:yellow"], held);
    setup.start_with(Path::new(env!("CARGO_BIN_EXE_priory")), &linear_key());
    setup.until_keys(|keys| keys.len() == 1);
    assert!(setup.priory(&["cancel", "1"]).status.success());
    // A pick from before the picker recorded zones: its task's label still says `zone=yellow`.
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.busy_timeout(Duration::from_secs(10)).unwrap();
    db.execute("DELETE FROM pool_pick_zones", []).unwrap();

    setup.enter("ENG-5", &["zone:green"], json!({}));

    let items = setup.until_items(|items| items.len() == 1 && items[0].1 != "-");
    assert_eq!(
        items[0].1,
        "a person dropped task 1: `priory pools unskip linear:ENG-5` or a zone change puts it back"
    );
    setup.keys_stay(&["linear:ENG-5"]);
}

#[test]
fn a_claimed_item_is_passed_over_until_a_person_releases_the_claim() {
    let mut setup = Setup::pooled("walk-claimed");
    setup.calls(&[result("passed")]);
    setup.start();
    listening(&setup);
    let factory = setup.dir.join("factory");
    let factory = factory.to_str().unwrap();
    let claimed = setup.priory(&["claim", factory, "linear:ENG-5", "--for", "2h"]);
    assert!(claimed.status.success(), "{claimed:?}");
    setup.until("tasks", |rows| {
        rows.iter()
            .any(|row| row[1] == "linear:ENG-5" && row[4] == "claimed")
    });

    setup.enter("ENG-5", &["zone:yellow"], json!({}));

    let items = setup.until_items(|items| items.len() == 1 && items[0].1 != "-");
    assert!(
        items[0].1.starts_with("a person holds linear:ENG-5 until "),
        "{items:?}"
    );
    setup.keys_stay(&[]);

    let released = setup.priory(&["claim", "--release", factory, "linear:ENG-5"]);
    assert!(released.status.success(), "{released:?}");
    setup.until_keys(|keys| keys == ["linear:ENG-5"]);
}
