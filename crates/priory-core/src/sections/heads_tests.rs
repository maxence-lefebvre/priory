use super::*;
use crate::sections::{self, Choice, Comment, Remark};
use priory_factory::factory::Loaded;
use proptest::prelude::*;

fn loaded<T: serde::de::DeserializeOwned>(file: &str, value: Value) -> Loaded<T> {
    Loaded {
        file: file.into(),
        value: serde_json::from_value(value).unwrap(),
        lines: Default::default(),
    }
}

/// Two schedules and a CLI request start `bonjour`, whose step an agent runs; the abbot Wren owns
/// the trigger `wake`.
fn factory() -> Factory {
    let mut factory = Factory::default();
    let schedule = |name: &str| {
        let trigger =
            json!({ "source": "schedule", "repo": "o/n", "at": "09:00", "workflow": "bonjour" });
        (
            name.to_owned(),
            loaded(&format!("triggers/{name}.toml"), trigger),
        )
    };
    factory
        .triggers
        .extend([schedule("morning"), schedule("evening"), schedule("wake")]);
    let step = json!({ "id": "write", "decides": "model", "agent": "a", "prompt": "Write it.",
                       "effect": "reversible", "next": { "passed": "done" } });
    let workflow = json!({ "start": "write", "steps": [step] });
    factory
        .workflows
        .insert("bonjour".into(), loaded("workflows/bonjour.toml", workflow));
    let abbot = json!({ "name": "Wren", "agent": "a", "lane": "me/wren", "triggers": ["wake"] });
    factory
        .abbots
        .insert("wren".into(), loaded("abbots/wren.toml", abbot));
    factory
}

/// A task of `trigger` with `key` and `labels`, as a request or firing starts it.
fn task(db: &Connection, id: i64, trigger: &str, key: &str, labels: Option<&str>) {
    db.execute(
        "INSERT INTO tasks (id, key, workflow, step, state, trigger, source, labels)
         VALUES (?1, ?2, 'bonjour', 'write', 'ready', ?3, 'e', ?4)",
        params![id, key, trigger, labels],
    )
    .unwrap();
}

/// A report for `date` with one row per pick id.
fn report(date: &str, picks: &[&str]) -> sections::Report {
    let rows: Vec<Value> = picks
        .iter()
        .map(|pick| json!({ "id": pick, "text": "x", "pick": { "id": pick, "options": ["Take", "Later"] } }))
        .collect();
    serde_json::from_value(json!({
        "date": date, "since": "2026-11-19T18:00:00Z", "greeting": "Bonjour",
        "sections": [{ "id": "s", "title": "S", "rows": rows }],
    }))
    .unwrap()
}

fn put(db: &mut Connection, task: i64, date: &str, picks: &[&str], factory: &Factory) {
    sections::put(db, task, report(date, picks), Some(factory)).unwrap();
}

fn listed(db: &Connection, filter: &Filter) -> Vec<Value> {
    sections::list(db, filter)
        .unwrap()
        .as_array()
        .unwrap()
        .clone()
}

fn shown(db: &Connection, task: &str) -> Value {
    sections::show(db, Some(task)).unwrap().unwrap()
}

#[test]
fn an_abbots_report_names_the_abbot_by_its_label_or_by_the_trigger_it_owns() {
    let mut db = crate::state::memory();
    let factory = factory();
    task(&db, 1, "morning", "schedule:a", Some(r#"{"abbot":"wren"}"#));
    task(&db, 2, "wake", "schedule:b", None);
    put(&mut db, 1, "2026-11-20", &[], &factory);
    put(&mut db, 2, "2026-11-20", &[], &factory);

    let wren = json!({ "id": "wren", "name": "Wren" });
    for task in ["1", "2"] {
        assert_eq!(shown(&db, task)["writer"]["abbot"], wren, "task {task}");
    }
    let only = Filter {
        abbot: Some("wren".into()),
        ..Filter::default()
    };
    assert_eq!(listed(&db, &only).len(), 2);
}

#[test]
fn a_scheduled_report_with_no_abbot_names_its_trigger_source_and_workflow() {
    let mut db = crate::state::memory();
    task(
        &db,
        1,
        "morning",
        "schedule:morning@2026-11-20T09:00:00Z",
        None,
    );
    put(&mut db, 1, "2026-11-20", &[], &factory());

    let head = &listed(&db, &Filter::default())[0];

    assert_eq!(
        [&head["writer"], &head["series"]],
        [
            &json!({ "abbot": null, "trigger": "morning", "source": "schedule", "workflow": "bonjour" }),
            &json!("trigger/morning")
        ]
    );
}

#[test]
fn a_report_from_the_cli_is_a_one_off_unless_its_key_holds_a_date() {
    let mut db = crate::state::memory();
    let factory = factory();
    task(&db, 1, "cli", "cli:fix-the-docs", None);
    task(&db, 2, "cli", "cli:digest-2026-11-20", None);
    put(&mut db, 1, "2026-11-20", &[], &factory);
    put(&mut db, 2, "2026-11-20", &[], &factory);

    assert_eq!(shown(&db, "1")["series"], Value::Null);
    assert_eq!(shown(&db, "1")["writer"]["source"], "cli");
    assert_eq!(shown(&db, "2")["series"], "cli/bonjour/cli:digest-*");
}

#[test]
fn two_triggers_of_one_workflow_are_two_series_and_a_filter_keeps_one() {
    let mut db = crate::state::memory();
    let factory = factory();
    task(
        &db,
        1,
        "morning",
        "schedule:morning@2026-11-20T09:00:00Z",
        None,
    );
    task(
        &db,
        2,
        "evening",
        "schedule:evening@2026-11-20T18:00:00Z",
        None,
    );
    put(&mut db, 1, "2026-11-20", &[], &factory);
    put(&mut db, 2, "2026-11-20", &[], &factory);

    let morning = Filter {
        series: Some("trigger/morning".into()),
        ..Filter::default()
    };
    let tasks: Vec<_> = listed(&db, &morning)
        .iter()
        .map(|head| head["task"].clone())
        .collect();

    assert_eq!(tasks, [json!(1)]);
    assert_eq!(shown(&db, "1")["newer"], Value::Null);
}

#[test]
fn a_renamed_trigger_keeps_the_writer_and_series_its_reports_were_written_with() {
    let mut db = crate::state::memory();
    let before = factory();
    task(&db, 1, "wake", "schedule:wake@2026-11-20T09:00:00Z", None);
    put(&mut db, 1, "2026-11-20", &["a"], &before);
    let mut after = factory();
    let renamed = after.triggers.remove("wake").unwrap();
    after.triggers.insert("dawn".into(), renamed);
    after.abbots.get_mut("wren").unwrap().value.triggers = vec!["dawn".into()];
    after.abbots.get_mut("wren").unwrap().value.name = "Robin".into();

    put(&mut db, 1, "2026-11-20", &["a", "b"], &after);

    let shown = shown(&db, "1");
    assert_eq!(
        [
            &shown["writer"]["abbot"],
            &shown["writer"]["trigger"],
            &shown["series"]
        ],
        [
            &json!({ "id": "wren", "name": "Wren" }),
            &json!("wake"),
            &json!("trigger/wake")
        ]
    );
    assert_eq!(shown["picks"], json!({ "open": 2, "total": 2 }));
}

/// The state's revision, which a list's `revision` reads.
fn revision(db: &Connection) -> i64 {
    crate::state::revision(db).unwrap()
}

fn trace(factory: &Factory) -> crate::trace::Trace<'_> {
    crate::trace::Trace {
        factory,
        revision: None,
        machine: None,
        runner: None,
        usage: |_, _| None,
    }
}

#[test]
fn picks_and_comments_move_the_counts_and_the_lists_revision() {
    let mut db = crate::state::memory();
    let factory = factory();
    task(
        &db,
        1,
        "morning",
        "schedule:morning@2026-11-20T09:00:00Z",
        None,
    );
    put(&mut db, 1, "2026-11-20", &["a", "b"], &factory);
    let counts = |db: &Connection| {
        let head = &listed(db, &Filter::default())[0];
        (head["picks"].clone(), head["comments_open"].clone())
    };
    let mut seen = vec![(counts(&db), revision(&db))];
    let mut act = |db: &mut Connection, act: &dyn Fn(&Transaction) -> Result<String, String>| {
        let tx = db.transaction().unwrap();
        act(&tx).unwrap();
        tx.commit().unwrap();
        seen.push((counts(db), revision(db)));
    };
    let pick = |option: &str, expected| Choice {
        pick: "a".into(),
        option: option.into(),
        expected,
        report: None,
    };
    let remark = |comment, on: &str, text: Option<&str>| Comment {
        comment,
        on: on.into(),
        anchor: None,
        text: text.map(str::to_owned),
        expected: None,
        session: None,
        report: None,
    };
    let trace = trace(&factory);

    act(&mut db, &|tx| {
        sections::pick_in(tx, &pick("Take", 1), &trace).unwrap()
    });
    act(&mut db, &|tx| {
        sections::pick_in(tx, &pick("Later", 2), &trace).unwrap()
    });
    act(&mut db, &|tx| {
        sections::comment_in(
            tx,
            &remark(Remark::Comment, "b", Some("Why?")),
            None,
            &factory,
        )
        .unwrap()
    });
    act(&mut db, &|tx| {
        sections::comment_in(tx, &remark(Remark::Resolve, "1", None), None, &factory).unwrap()
    });
    act(&mut db, &|tx| {
        sections::comment_in(tx, &remark(Remark::Reopen, "1", None), None, &factory).unwrap()
    });

    let counts: Vec<_> = seen.iter().map(|(counts, _)| counts.clone()).collect();
    let open = |picks: i64, comments: i64| (json!({ "open": picks, "total": 2 }), json!(comments));
    assert_eq!(
        counts,
        [
            open(2, 0),
            open(1, 0),
            open(1, 0),
            open(1, 1),
            open(1, 0),
            open(1, 1)
        ]
    );
    assert!(
        seen.windows(2).all(|pair| pair[1].1 > pair[0].1),
        "{seen:?}"
    );
}

/// Stores a post of task `task` on runner `a`, as another machine's mirror does.
fn mirrored(db: &mut Connection, task: i64, key: &str, revision: i64, report: Value) {
    let mut factory = Factory::default();
    let runner = json!({ "platform": { "os": "linux" } });
    factory
        .runners
        .insert("a".into(), loaded("runners/a.toml", runner));
    let data = json!({ "runner": "a", "task": task, "key": key, "revision": revision,
                       "written": revision, "put": "2026-11-20T06:00:00Z", "report": report });
    let tx = db.transaction().unwrap();
    crate::runners::reports::mirror(&tx, &data, Some("b"), &factory).unwrap();
    tx.commit().unwrap();
}

#[test]
fn an_older_runners_post_has_no_writer_and_a_series_only_from_a_firings_key() {
    let mut db = crate::state::memory();
    let mut old = serde_json::to_value(report("2026-11-20", &["a", "b"])).unwrap();
    old["sections"][0]["rows"][0]["pick"]["chosen"] = json!("Take");
    old["sections"][0]["rows"][1]["comments"] =
        json!([{ "id": 4, "resolved": false, "replies": [] }]);
    mirrored(
        &mut db,
        7,
        "schedule:morning@2026-11-20T09:00:00Z",
        1,
        old.clone(),
    );
    mirrored(&mut db, 8, "schedule:support-day", 1, old.clone());
    let before = revision(&db);
    old["sections"][0]["rows"][1]["pick"]["chosen"] = json!("Take");
    mirrored(&mut db, 7, "schedule:morning@2026-11-20T09:00:00Z", 2, old);

    let firing = shown(&db, "a:7");
    let fixed = shown(&db, "a:8");

    assert_eq!(
        [&firing["writer"], &firing["series"], &fixed["series"]],
        [&Value::Null, &json!("trigger/morning"), &Value::Null]
    );
    assert_eq!(
        [&firing["picks"], &firing["comments_open"], &fixed["picks"]],
        [
            &json!({ "open": 0, "total": 2 }),
            &json!(1),
            &json!({ "open": 1, "total": 2 })
        ]
    );
    assert!(revision(&db) > before);
}

#[test]
fn an_abbots_list_keeps_a_report_with_no_writer_whose_series_is_a_trigger_it_owns_now() {
    let mut db = crate::state::memory();
    let factory = factory();
    task(&db, 1, "morning", "schedule:a", Some(r#"{"abbot":"wren"}"#));
    task(&db, 2, "wake", "schedule:b", None);
    task(&db, 3, "wake", "schedule:c", Some(r#"{"abbot":"otter"}"#));
    for id in 1..=3 {
        put(&mut db, id, "2026-11-20", &[], &factory);
    }
    // As a release before the writer was kept left it.
    db.execute(
        "UPDATE report_heads SET writer = NULL, abbot = NULL WHERE task = 2",
        [],
    )
    .unwrap();
    let old = serde_json::to_value(report("2026-11-19", &[])).unwrap();
    mirrored(
        &mut db,
        7,
        "schedule:wake@2026-11-19T09:00:00Z",
        1,
        old.clone(),
    );
    mirrored(&mut db, 8, "schedule:morning@2026-11-19T09:00:00Z", 1, old);
    let kept = |owned: &[&str]| {
        let filter = Filter {
            abbot: Some("wren".into()),
            owned: owned.iter().map(|name| name.to_string()).collect(),
            ..Filter::default()
        };
        let mut kept: Vec<(String, Value)> = listed(&db, &filter)
            .iter()
            .map(|head| {
                (
                    crate::listing::shown(&head["task"]),
                    head["matched"].clone(),
                )
            })
            .collect();
        kept.sort_by(|a, b| a.0.cmp(&b.0));
        kept
    };

    assert_eq!(
        kept(&["wake"]),
        [
            ("1".to_owned(), json!("writer")),
            ("2".to_owned(), json!("series")),
            ("a:7".to_owned(), json!("series"))
        ]
    );
    assert_eq!(kept(&[]), [("1".to_owned(), json!("writer"))]);
    assert!(listed(&db, &Filter::default())[0].get("matched").is_none());
}

#[test]
fn a_post_whose_counts_are_no_integers_counts_from_its_sections_and_the_list_still_reads() {
    let mut db = crate::state::memory();
    let mut post = serde_json::to_value(report("2026-11-20", &["a", "b"])).unwrap();
    post["sections"][0]["rows"][0]["pick"]["chosen"] = json!("Take");
    post["picks"] = json!({ "open": "lots", "total": 2.5 });
    post["comments_open"] = json!("none");
    mirrored(&mut db, 7, "cli:7", 1, post);

    let heads = listed(&db, &Filter::default());

    assert_eq!(
        [&heads[0]["picks"], &heads[0]["comments_open"]],
        [&json!({ "open": 1, "total": 2 }), &json!(0)]
    );
}

#[test]
fn a_post_carries_its_runners_head_even_when_its_sections_are_cut() {
    let mut db = crate::state::memory();
    let factory = factory();
    task(&db, 1, "wake", "schedule:wake@2026-11-20T09:00:00Z", None);
    put(&mut db, 1, "2026-11-20", &["a"], &factory);
    let mut post = sections::show_local(&db, Some(1)).unwrap().unwrap();
    post["sections"] = json!([]);
    let mut view = crate::state::memory();

    mirrored(&mut view, 1, "schedule:wake@2026-11-20T09:00:00Z", 1, post);

    let shown = shown(&view, "a:1");
    let local = sections::show_local(&db, Some(1)).unwrap().unwrap();
    for field in ["writer", "series", "picks", "comments_open"] {
        assert_eq!(shown[field], local[field], "{field}");
    }
}

#[test]
fn older_and_newer_follow_the_series_by_date_across_a_missing_day_and_runners() {
    let mut db = crate::state::memory();
    let factory = factory();
    for (id, date) in [(1, "2026-11-20"), (2, "2026-11-17"), (3, "2026-11-18")] {
        task(
            &db,
            id,
            "morning",
            &format!("schedule:morning@{date}T09:00:00Z"),
            None,
        );
        put(&mut db, id, date, &[], &factory);
    }
    let mut post = serde_json::to_value(report("2026-11-19", &[])).unwrap();
    post["series"] = json!("trigger/morning");
    mirrored(&mut db, 9, "schedule:morning@2026-11-19T09:00:00Z", 1, post);
    task(
        &db,
        4,
        "evening",
        "schedule:evening@2026-11-19T18:00:00Z",
        None,
    );
    put(&mut db, 4, "2026-11-19", &[], &factory);

    let around = |task: &str| {
        let shown = shown(&db, task);
        (shown["older"].clone(), shown["newer"].clone())
    };

    assert_eq!(around("2"), (Value::Null, json!(3)));
    assert_eq!(around("3"), (json!(2), json!("a:9")));
    assert_eq!(around("a:9"), (json!(3), json!(1)));
    assert_eq!(around("1"), (json!("a:9"), Value::Null));
    assert_eq!(around("4"), (Value::Null, Value::Null));
}

#[test]
fn a_series_report_of_a_date_is_the_last_written_of_that_date_and_a_gap_names_its_neighbours() {
    let mut db = crate::state::memory();
    let factory = factory();
    for (id, date, when) in [
        (1, "2026-11-16", "2026-11-16T07:00:00Z"),
        (2, "2026-11-18", "2026-11-18T09:00:00Z"),
        (3, "2026-11-18", "2026-11-18T07:00:00Z"),
        (4, "2026-11-18", "2026-11-18T08:00:00Z"),
        (5, "2026-11-20", "2026-11-20T07:00:00Z"),
    ] {
        task(
            &db,
            id,
            "morning",
            &format!("schedule:morning@{date}T{id}"),
            None,
        );
        put(&mut db, id, date, &[], &factory);
        db.execute(
            "UPDATE reports SET put = ?2 WHERE task = ?1",
            params![id, when],
        )
        .unwrap();
    }
    let on = |date: Option<&str>| dated(&db, "trigger/morning", date).unwrap();
    let found = |task: &str, on_date| Dated::Found {
        task: task.into(),
        on_date,
    };
    let gap = |before: Option<&str>, after: Option<&str>| Dated::Gap {
        before: before.map(Into::into),
        after: after.map(Into::into),
    };

    assert_eq!(on(None), found("5", 1));
    assert_eq!(on(Some("2026-11-18")), found("2", 3));
    assert_eq!(
        on(Some("2026-11-17")),
        gap(Some("2026-11-16"), Some("2026-11-18"))
    );
    assert_eq!(on(Some("2026-11-01")), gap(None, Some("2026-11-16")));
    assert_eq!(on(Some("2026-12-01")), gap(Some("2026-11-20"), None));
    assert_eq!(dated(&db, "trigger/noon", None).unwrap(), Dated::Empty);
    let shown = sections::show_dated(&db, "trigger/morning", Some("2026-11-18"))
        .unwrap()
        .unwrap();
    assert_eq!([&shown["task"], &shown["on_date"]], [&json!(2), &json!(3)]);
}

proptest! {
    #[test]
    fn a_series_never_holds_a_date_and_tells_two_jobs_apart(
        trigger in "(cli|[a-z]{1,8})",
        stem in "[a-z:-]{0,12}",
        day in "[0-9]{4}-[0-9]{2}-[0-9]{2}",
        other in "[0-9]{4}-[0-9]{2}-[0-9]{2}",
        any in "\\PC{0,40}",
    ) {
        let _ = series(&trigger, "w", &any);
        let first = series(&trigger, "w", &format!("{stem}{day}"));
        let second = series(&trigger, "w", &format!("{stem}{other}"));
        prop_assert_eq!(&first, &second);
        let first = first.unwrap();
        prop_assert!(!first.contains(&day), "{}", first);
        if trigger == "cli" {
            prop_assert!(first.starts_with("cli/w/"));
            prop_assert_ne!(series("cli", "w", &format!("x{stem}{day}")), Some(first));
        } else {
            prop_assert_eq!(first, format!("trigger/{trigger}"));
        }
    }
}
