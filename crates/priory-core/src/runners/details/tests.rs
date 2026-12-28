use super::*;
use priory_factory::factory::Loaded;
use proptest::prelude::*;

const CONSUMER: &str = "priory.b";

/// A factory whose runners are `a`, the owner, and `b`, the machine that wants.
fn factory() -> Factory {
    let mut factory = Factory::default();
    for name in ["a", "b"] {
        let runner = serde_json::from_value(json!({ "platform": { "os": "linux" } })).unwrap();
        let loaded = Loaded {
            file: format!("runners/{name}.toml").into(),
            value: runner,
            lines: Default::default(),
        };
        factory.runners.insert(name.into(), loaded);
    }
    factory
}

fn sent(read: &str, detail: Value) -> Value {
    json!({ "runner": "a", "key": "cli:7", "to": CONSUMER, "read": read, "detail": detail })
}

#[test]
fn a_text_with_a_token_shape_crosses_as_withheld_and_a_long_one_is_cut() {
    let mut prompts = json!([
        { "id": 1, "text": "Fix the build, the key is ghp_0123456789abcdefghijklmnopqrstuvwxyz" },
        { "id": 2, "text": "x".repeat(10 * 1024), "said": "short" },
    ]);
    withhold(&mut prompts, &[]);
    assert_eq!(prompts[0]["text"], Value::Null, "{prompts}");
    assert_eq!(prompts[0]["withheld"], WITHHELD);
    assert_eq!(prompts[1]["text"], format!("{}{CUT}", "x".repeat(TEXT)));
    assert_eq!(prompts[1]["said"], "short");
    assert!(prompts[1].get("withheld").is_none(), "{prompts}");
}

#[test]
fn a_text_that_holds_one_of_the_factorys_secret_values_is_withheld() {
    let mut checks =
        json!([{ "title": "Compare the counts", "text": "log in with hunter2-plain" }]);
    withhold(&mut checks, &["hunter2-plain".to_owned()]);
    assert_eq!(checks[0]["text"], Value::Null);
    assert_eq!(checks[0]["title"], "Compare the counts");
}

#[test]
fn a_detail_over_64_kb_drops_its_oldest_prompts_first_and_counts_them() {
    let prompts: Vec<Value> = (0..40)
        .map(|n| json!({ "id": n, "text": "y".repeat(3 * 1024) }))
        .collect();
    let mut detail = json!({ "prompts": prompts, "checks": [{ "key": "later:1" }] });
    let mut dropped = Map::new();
    fit(&mut detail, &mut dropped);
    let size = serde_json::to_vec(&detail).unwrap().len();
    assert!(size + MARGIN <= MOST, "{size}");
    let kept = detail["prompts"].as_array().unwrap();
    assert_eq!(kept.last().unwrap()["id"], 39, "the newest stay");
    assert_eq!(dropped["prompts"], json!(40 - kept.len()));
    assert_eq!(
        detail["checks"].as_array().unwrap().len(),
        1,
        "checks go only after prompts"
    );
}

#[test]
fn a_detail_sent_to_another_machine_is_not_kept_and_an_older_one_never_replaces_a_newer() {
    let mut db = crate::state::memory();
    let tx = db.transaction().unwrap();
    let mut other = sent("2026-12-28T10:00:00Z", json!({ "prompts": [] }));
    other["to"] = json!("priory.view.laptop");
    received(&tx, &other, Some("b"), CONSUMER, &factory()).unwrap();
    let rows: i64 = tx
        .query_row("SELECT count(*) FROM remote_task_details", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(rows, 0);

    let newer = sent("2026-12-28T10:02:00Z", json!({ "prompts": [{ "id": 2 }] }));
    received(&tx, &newer, Some("b"), CONSUMER, &factory()).unwrap();
    let older = sent("2026-12-28T10:01:00Z", json!({ "prompts": [{ "id": 1 }] }));
    received(&tx, &older, Some("b"), CONSUMER, &factory()).unwrap();
    let kept = kept(&tx, true, "a", "cli:7", Timestamp::now()).unwrap();
    assert_eq!(kept.detail["prompts"][0]["id"], 2, "{:?}", kept.detail);
    assert_eq!(kept.detail["read"], "2026-12-28T10:02:00Z");
}

#[test]
fn a_page_wants_nothing_from_a_runner_without_the_feature_or_quiet_past_3_minutes() {
    let db = crate::state::memory();
    let now = Timestamp::now();
    let state = |db: &Connection| {
        let kept = kept(db, true, "a", "cli:7", now).unwrap();
        (kept.state, kept.due)
    };
    assert_eq!(state(&db), ("older", false));

    db.execute(
        "INSERT INTO runner_features (runner, features) VALUES ('a', ?1)",
        [json!([FEATURE]).to_string()],
    )
    .unwrap();
    db.execute(
        "INSERT INTO leases (runner, alive) VALUES ('a', ?1)",
        [now.as_second() - 4 * 60],
    )
    .unwrap();
    assert_eq!(state(&db), ("away", false));

    db.execute("UPDATE leases SET alive = ?1", [now.as_second()])
        .unwrap();
    assert_eq!(state(&db), ("fetching", true));
    let off = kept(&db, false, "a", "cli:7", now).unwrap();
    assert_eq!((off.state, off.due), ("off", false));
}

#[test]
fn a_kept_detail_puts_each_part_and_each_runs_usage_on_the_post() {
    let mut task = json!({ "key": "cli:7", "runs": [{ "id": 3, "step": "build" }] });
    let detail = json!({
        "prompts": [{ "id": 9, "state": "queued", "text": "go on" }],
        "spent_usd": 1.25,
        "runs": [{ "id": 3, "usage": { "cpu_usec": 5 } }],
        "read": "2026-12-28T10:00:00Z",
    });
    attach(
        &mut task,
        Kept {
            detail,
            state: "kept",
            due: false,
        },
    );
    assert_eq!(task["prompts"][0]["text"], "go on");
    assert_eq!(task["spent_usd"], 1.25);
    assert_eq!(task["runs"][0]["usage"]["cpu_usec"], 5);
    assert_eq!(task["runs"][0]["step"], "build");
    assert_eq!(task["detail"]["state"], "kept");
    assert_eq!(task["detail"]["read"], "2026-12-28T10:00:00Z");
}

thread_local! {
    // One state database for every case: each case's transaction rolls back when it drops.
    static DB: std::cell::RefCell<rusqlite::Connection> = std::cell::RefCell::new(crate::state::memory());
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn any_sent_message_is_kept_or_refused_without_a_panic(
        runner in "[ab]|.{0,4}",
        key in ".{0,12}",
        read in ".{0,30}",
        detail in prop_oneof![Just(json!({})), Just(json!(null)), Just(json!([1])), ".{0,20}".prop_map(|text| json!(text))],
        reason in prop_oneof![Just(json!(null)), ".{0,300}".prop_map(|text| json!(text))],
    ) {
        DB.with_borrow_mut(|db| {
            let tx = db.transaction().unwrap();
            let data = json!({ "runner": runner, "key": key, "to": CONSUMER, "read": read,
                               "detail": detail, "reason": reason });
            received(&tx, &data, Some("b"), CONSUMER, &factory()).unwrap();
            let reason: Option<String> = tx
                .query_row("SELECT json_extract(data, '$.reason') FROM remote_task_details", [], |row| row.get(0))
                .optional()
                .unwrap()
                .flatten();
            prop_assert!(reason.is_none_or(|reason| reason.chars().count() <= 200));
            Ok(())
        })?;
    }
}
