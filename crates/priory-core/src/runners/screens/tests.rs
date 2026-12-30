use super::*;
use priory_factory::factory::Loaded;
use proptest::prelude::*;

const CONSUMER: &str = "priory.b";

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

fn sent(taken: &str, extra: Value) -> Value {
    let mut data = json!({ "runner": "a", "run": 3, "to": CONSUMER, "taken": taken });
    for (field, value) in extra.as_object().unwrap() {
        data[field] = value.clone();
    }
    data
}

#[test]
fn a_screen_over_48_kb_loses_its_top_rows_and_counts_them() {
    let lines: Vec<String> = (0..100)
        .map(|n| format!("{n:03} {}", "z".repeat(1000)))
        .collect();
    let screen = json!({ "width": 200, "height": 100, "lines": lines, "cut": 0, "redacted": 2,
                         "scrollback": 9, "task": 7 });
    let fitted = fit(screen);
    let kept = fitted["lines"].as_array().unwrap();
    assert!(serde_json::to_vec(kept).unwrap().len() <= MOST + kept.len());
    assert!(
        kept.last().unwrap().as_str().unwrap().starts_with("099"),
        "the bottom stays"
    );
    assert_eq!(fitted["cut"], json!(100 - kept.len()));
    assert_eq!(fitted["redacted"], 2);
    assert!(
        fitted.get("task").is_none() && fitted.get("scrollback").is_none(),
        "{fitted}"
    );
}

#[test]
fn a_same_reply_moves_the_kept_screens_time_and_another_desks_screen_is_dropped() {
    let mut db = crate::state::memory();
    let tx = db.transaction().unwrap();
    let screen = json!({ "width": 80, "height": 2, "lines": ["one", "two"] });
    let first = sent(
        "2026-12-28T10:00:00Z",
        json!({ "hash": "h1", "screen": screen }),
    );
    received(&tx, &first, Some("b"), CONSUMER, &factory()).unwrap();
    let same = sent(
        "2026-12-28T10:00:20Z",
        json!({ "hash": "h1", "same": true }),
    );
    received(&tx, &same, Some("b"), CONSUMER, &factory()).unwrap();
    let mut other = sent(
        "2026-12-28T10:00:30Z",
        json!({ "hash": "h2", "screen": screen }),
    );
    other["to"] = json!("priory.view.laptop");
    received(&tx, &other, Some("b"), CONSUMER, &factory()).unwrap();

    let (kept, _) = kept(&tx, "a", 3).unwrap();
    let kept = kept.unwrap();
    assert_eq!(kept["lines"], json!(["one", "two"]));
    assert_eq!(kept["hash"], "h1");
    assert_eq!(kept["taken"], "2026-12-28T10:00:20Z");
}

#[test]
fn a_runner_without_the_key_notes_no_want() {
    let mut db = crate::state::memory();
    let tx = db.transaction().unwrap();
    let message = want(CONSUMER, "a", 3, priory_runtime::clock::wall());
    wanted(&tx, &message, Some("a"), &factory()).unwrap();
    let wants: i64 = tx
        .query_row("SELECT count(*) FROM screen_wants", [], |row| row.get(0))
        .unwrap();
    assert_eq!(wants, 0);
}

#[test]
fn a_secret_an_application_broke_across_rows_keeps_the_screen_on_its_runner() {
    let exact = vec!["s3cret-serve-token-41".to_owned()];
    let text = "  the token is s3cret-serve\n  -token-41 here";
    let (shown, _) = crate::screen::redact(text, &exact, Some(80)).unwrap();
    let screen = json!({ "lines": shown.split('\n').collect::<Vec<_>>() });
    assert!(split_secret(&screen, &exact), "{shown:?}");
    let plain = json!({ "lines": ["cargo build", "   Compiling priory"] });
    assert!(!split_secret(&plain, &exact));
}

#[test]
fn a_secret_broken_across_rows_inside_box_borders_keeps_the_screen_on_its_runner() {
    let exact = vec!["s3cret-serve-token-41".to_owned()];
    let text = "\u{256d}\u{2500}\u{2500}\u{256e}\n\u{2502} the token is s3cret-serve \u{2502}\n\u{2502} -token-41 here         \u{2502}\n| ascii s3cret-ser |";
    let (shown, _) = crate::screen::redact(text, &exact, Some(80)).unwrap();
    let screen = json!({ "lines": shown.split('\n').collect::<Vec<_>>() });
    assert!(split_secret(&screen, &exact), "{shown:?}");
}

#[test]
fn a_row_that_ends_in_a_redacted_half_before_token_characters_keeps_the_screen_on_its_runner() {
    let cut =
        json!({ "lines": ["\u{2502} key: [redacted]", "\u{2502} mnopqrstuvwxyz0123 \u{2502}"] });
    assert!(split_secret(&cut, &[]));
    let coloured = json!({ "lines": ["key: \u{1b}[31m[redacted]\u{1b}[0m", "Zk9-rest"] });
    assert!(split_secret(&coloured, &[]));
    let apart = json!({ "lines": ["TOKEN=[redacted]", "", "$ ls"] });
    assert!(!split_secret(&apart, &[]), "a blank row between them");
    let prose = json!({ "lines": ["TOKEN=[redacted] set", "next line"] });
    assert!(
        !split_secret(&prose, &[]),
        "the row goes on past the redaction"
    );
}

#[test]
fn a_screen_of_the_wrong_shape_is_not_kept() {
    let mut db = crate::state::memory();
    let tx = db.transaction().unwrap();
    let odd = sent(
        "2026-12-28T10:00:00Z",
        json!({ "hash": "h1", "screen": { "lines": [7, "two"] } }),
    );
    received(&tx, &odd, Some("b"), CONSUMER, &factory()).unwrap();
    assert!(kept(&tx, "a", 3).unwrap().0.is_none());
    let big = json!({ "lines": ["z".repeat(MOST + 2048)] });
    let big = sent(
        "2026-12-28T10:00:01Z",
        json!({ "hash": "h2", "screen": big }),
    );
    received(&tx, &big, Some("b"), CONSUMER, &factory()).unwrap();
    assert!(kept(&tx, "a", 3).unwrap().0.is_none());
    let odd = json!({ "width": "wide", "cursor": { "x": "a" }, "lines": ["ok"], "extra": 1 });
    let odd = sent(
        "2026-12-28T10:00:02Z",
        json!({ "hash": "h3", "screen": odd }),
    );
    received(&tx, &odd, Some("b"), CONSUMER, &factory()).unwrap();
    let screen = kept(&tx, "a", 3).unwrap().0.unwrap();
    assert_eq!(screen["lines"], json!(["ok"]));
    assert_eq!(screen["width"], Value::Null);
    assert_eq!(screen["cursor"], Value::Null);
    assert!(screen.get("extra").is_none(), "{screen}");
}

#[test]
fn the_hourly_prune_drops_a_screen_kept_past_10_minutes() {
    let mut db = crate::state::memory();
    let tx = db.transaction().unwrap();
    let screen = json!({ "width": 80, "height": 2, "lines": ["one", "two"] });
    let first = sent(
        "2026-12-28T10:00:00Z",
        json!({ "hash": "h1", "screen": screen }),
    );
    received(&tx, &first, Some("b"), CONSUMER, &factory()).unwrap();
    assert_eq!(prune(&tx).unwrap(), 0);
    tx.execute(
        "UPDATE remote_screens SET received = received - ?1",
        [KEEP + 1],
    )
    .unwrap();
    assert_eq!(prune(&tx).unwrap(), 1);
}

thread_local! {
    // One state database for every case: each case's transaction rolls back when it drops.
    static DB: std::cell::RefCell<rusqlite::Connection> = std::cell::RefCell::new(crate::state::memory());
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn any_sent_screen_is_kept_or_refused_without_a_panic(
        run in prop_oneof![Just(json!(3)), Just(json!("3")), Just(json!(null))],
        taken in prop_oneof![Just("2026-12-28T10:00:00Z".to_owned()), ".{0,30}"],
        screen in prop_oneof![Just(json!({ "lines": ["x"] })), Just(json!({ "lines": 7 })), Just(json!(null)), ".{0,20}".prop_map(|text| json!(text))],
        same in prop_oneof![Just(json!(null)), Just(json!(true)), Just(json!("yes"))],
        reason in prop_oneof![Just(json!(null)), ".{0,300}".prop_map(|text| json!(text))],
    ) {
        DB.with_borrow_mut(|db| {
            let tx = db.transaction().unwrap();
            let data = json!({ "runner": "a", "run": run, "to": CONSUMER, "taken": taken,
                               "hash": "h", "screen": screen, "same": same, "reason": reason });
            received(&tx, &data, Some("b"), CONSUMER, &factory()).unwrap();
            let (kept, _) = kept(&tx, "a", 3).unwrap();
            if let Some(kept) = kept {
                prop_assert!(kept["lines"].is_array() || kept["reason"].as_str().is_some_and(|why| why.chars().count() <= 200));
            }
            Ok(())
        })?;
    }
}
