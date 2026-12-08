//! A pool item's zone follows its labels: a label edit, as `linear.issue.updated`, changes the zone
//! the picker reads, and leaves a task it already picked alone.

use super::*;

/// Publishes a label edit of Linear issue `issue` that leaves it with `labels`.
fn relabel(setup: &Setup, issue: &str, labels: &[&str]) {
    setup.publish(&linear_event(
        "linear.issue.updated",
        issue,
        json!({ "labels": labels, "changed": ["labels"], "description": null }),
    ));
}

#[test]
fn an_item_relabelled_from_red_to_yellow_is_picked_as_yellow() {
    let mut setup = Setup::pooled("zones-red-to-yellow");
    setup.calls(&[result("passed")]);
    setup.enter("ENG-5", &["zone:red"], json!({}));
    setup.start();
    let items = setup.until_items(|items| items.len() == 1 && items[0].1 != "-");
    assert_eq!(items[0].1, "zone red: never picked");
    setup.keys_stay(&[]);

    relabel(&setup, "ENG-5", &["zone:yellow"]);

    setup.until_keys(|keys| keys == ["linear:ENG-5"]);
    assert_eq!(
        zone_fields(&setup)[0],
        [
            "linear:ENG-5",
            "implement",
            "plan",
            r#"{"pool":"backlog","zone":"yellow"}"#
        ]
        .map(str::to_owned)
    );
}

#[test]
fn an_item_relabelled_green_is_read_again_and_picked_as_green() {
    let mut setup = zoned("zones-to-green", "[zones.green]\nworkflow = \"ship\"\n");
    // The factory's own login set green first, so the paused picker records the item as yellow.
    set_by(&setup, "zone:green", "factory");
    setup.calls(&[result("passed")]);
    assert!(setup.priory(&["pause"]).status.success());
    setup.enter("ENG-5", &["zone:green"], json!({}));
    setup.start_with(Path::new(env!("CARGO_BIN_EXE_priory")), &linear_key());
    setup.until_pools(|_| linear_log(&setup).contains("query ZoneSetter"));

    relabel(&setup, "ENG-5", &["zone:yellow"]);
    setup.until_pools(|pools| pools["pools"][0]["items"][0]["zone"] == "yellow");
    set_by(&setup, "zone:green", "person");
    relabel(&setup, "ENG-5", &["zone:green"]);
    setup.until_pools(|pools| pools["pools"][0]["items"][0]["zone"] == "green");
    assert!(setup.priory(&["unpause"]).status.success());

    setup.until_keys(|keys| keys == ["linear:ENG-5"]);
    assert!(linear_log(&setup).matches("query ZoneSetter").count() >= 2);
    assert_eq!(
        zone_fields(&setup)[0],
        [
            "linear:ENG-5",
            "ship",
            "hands-off",
            r#"{"pool":"backlog","zone":"green"}"#
        ]
        .map(str::to_owned)
    );
}

#[test]
fn a_green_item_whose_read_failed_is_picked_at_once_when_relabelled_yellow() {
    let mut setup = zoned("zones-failed-read", "[zones.green]\nworkflow = \"ship\"\n");
    fs::write(
        setup.dir.join("fake/linear"),
        r#"{"errors":[{"message":"rate limited"}]}"#,
    )
    .unwrap();
    setup.calls(&[result("passed")]);
    setup.enter("ENG-5", &["zone:green"], json!({}));
    setup.start_with(Path::new(env!("CARGO_BIN_EXE_priory")), &linear_key());
    let items = setup.until_items(|items| items.len() == 1 && items[0].1 != "-");
    assert_eq!(
        items[0].1,
        "the read of who set its zone failed: it is tried again within the hour"
    );

    relabel(&setup, "ENG-5", &["zone:yellow"]);

    setup.until_keys(|keys| keys == ["linear:ENG-5"]);
    assert_eq!(zone_fields(&setup)[0][2], "plan");
}

#[test]
fn a_label_edit_of_a_picked_item_changes_no_task() {
    let mut setup = Setup::pooled("zones-edit-picked");
    let held = json!({ "hold": { "reason": "waits for a person" } });
    setup.enter("ENG-5", &["zone:yellow"], held);
    setup.start();
    setup.until_keys(|keys| keys.len() == 1);
    let picked = zone_fields(&setup);

    relabel(&setup, "ENG-5", &["zone:red"]);

    setup.keys_stay(&["linear:ENG-5"]);
    assert_eq!(zone_fields(&setup), picked);
    assert_eq!(picked[0][3], r#"{"pool":"backlog","zone":"yellow"}"#);
    assert!(setup.until_items(|items| items.is_empty()).is_empty());
}
