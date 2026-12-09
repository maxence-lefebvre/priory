use super::*;
use linear::view_with;

const POOL_TRIGGER: &str = r#"
source = "linear.view"
view = "6b3c2f9a1d4e"
on = "issue.entered"
workflow = "implement"
key = "issue.identifier"
pool = "backlog"
backfill = true
"#;

const KEEP_BUSY: &str = "depth = 1\n\n[[pools]]\nname = \"backlog\"\n";

/// A view factory with `triggers` and the `backlog` pool, polled once with filter Todo and ENG-7,
/// then again with filter In Progress and ENG-8 and ENG-9.
fn refiltered(name: &str, triggers: &[(&str, &str)]) -> Setup {
    let setup = Setup::linear(name, triggers);
    write(&setup.dir.join("factory/keep-busy.toml"), KEEP_BUSY);
    setup.answer_linear(&view_with(json!({ "state": "Todo" }), &[7]));
    succeeded(&setup.intake());
    let started = json!({ "state": "In Progress" });
    setup.answer_linear(&view_with(started, &[8, 9]));
    succeeded(&setup.intake());
    setup
}

/// Each event after the first poll's, as its type, issue or view, and triggers.
fn after_baseline(setup: &Setup) -> Vec<(String, String, serde_json::Value)> {
    setup
        .published()
        .into_iter()
        .skip_while(|stored| stored.message.data["baseline"] == true)
        .filter(|stored| stored.message.kind != "factory.task.requested")
        .map(|stored| {
            let data = &stored.message.data;
            let subject = data.get("issue").unwrap_or(&data["view"]);
            (
                stored.message.kind.clone(),
                subject.as_str().unwrap().to_owned(),
                data["triggers"].clone(),
            )
        })
        .collect()
}

fn requested(setup: &Setup) -> Vec<String> {
    setup
        .published()
        .into_iter()
        .filter(|stored| stored.message.kind == "factory.task.requested")
        .map(|stored| stored.message.data["key"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn a_refiltered_view_feeds_its_backfill_pool_trigger_entered_and_left() {
    let setup = refiltered(
        "linear-refilter-pool",
        &[("backlog", POOL_TRIGGER), ("agent-ready", VIEW_TRIGGER)],
    );

    let entered = |issue: &str| {
        let triggers = json!(["backlog"]);
        (
            "linear.issue.entered".to_owned(),
            issue.to_owned(),
            triggers,
        )
    };
    assert_eq!(
        after_baseline(&setup),
        [
            entered("ENG-8"),
            entered("ENG-9"),
            ("linear.issue.left".into(), "ENG-7".into(), json!([])),
            (
                "linear.view.changed".into(),
                "6b3c2f9a1d4e".into(),
                json!([])
            ),
        ]
    );
    assert_eq!(
        requested(&setup),
        ["linear:ENG-7", "linear:ENG-8", "linear:ENG-9"]
    );
    let changed = setup.published().pop().unwrap().message;
    assert_eq!(changed.data["pools"], json!(["backlog"]));
    setup.inbox();
    let desk = harness::priory()
        .arg("desk")
        .env("PRIORY_DB", setup.dir.join("priory.db"))
        .output()
        .unwrap();
    succeeded(&desk);
    let desk = String::from_utf8(desk.stdout).unwrap();
    assert!(
        desk.contains(
            "linear: view 6b3c2f9a1d4e changed its filter: 2 issues entered and 1 left, fed to pool backlog"
        ),
        "{desk}"
    );
}

#[test]
fn a_refiltered_view_publishes_each_id_once() {
    let setup = refiltered("linear-refilter-once", &[("backlog", POOL_TRIGGER)]);
    let before = setup.published().len();

    succeeded(&setup.intake());

    let published = setup.published();
    assert_eq!(published.len(), before);
    let ids: BTreeSet<String> = published
        .iter()
        .map(|stored| stored.message.id.to_string())
        .collect();
    assert_eq!(ids.len(), published.len());
}

#[test]
fn a_refiltered_view_without_a_backfill_pool_trigger_publishes_only_the_change() {
    let unfilled = POOL_TRIGGER.replace("backfill = true\n", "");
    let setup = refiltered(
        "linear-refilter-no-backfill",
        &[("backlog", &unfilled), ("agent-ready", VIEW_TRIGGER)],
    );

    assert_eq!(
        after_baseline(&setup),
        [(
            "linear.view.changed".into(),
            "6b3c2f9a1d4e".into(),
            json!([])
        )]
    );
    assert_eq!(requested(&setup), Vec::<String>::new());
    let changed = setup.published().pop().unwrap().message;
    assert_eq!(changed.data["pools"], json!([]));
}
