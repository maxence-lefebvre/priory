use super::*;
use crate::sections;
use priory_factory::factory::{Factory, Loaded};

/// A task of the trigger `morning` that wrote `sections` for `date`, its run begun at `began`.
fn put(db: &mut Connection, id: i64, date: &str, sections: Value) {
    db.execute(
        "INSERT INTO tasks (id, key, workflow, step, state, trigger, source)
         VALUES (?1, 'schedule:morning@' || ?2 || '#' || ?1, 'bonjour', 'write', 'ready', 'morning', 'e' || ?1)",
        params![id, date],
    )
    .unwrap();
    db.execute(
        "UPDATE tasks SET created = ?2 || 'T07:00:00Z' WHERE id = ?1",
        params![id, date],
    )
    .unwrap();
    let report = serde_json::from_value(json!({
        "date": date, "since": "2026-11-19T18:00:00Z", "greeting": "Hi", "sections": sections,
    }))
    .unwrap();
    sections::put(db, id, report, None).unwrap();
}

/// A rows section `id` whose rows each have `key` and `id`, either of which may be null.
fn section(id: &str, rows: &[(Option<&str>, Option<&str>)]) -> Value {
    let rows: Vec<Value> = rows
        .iter()
        .map(|(key, id)| json!({ "key": key, "id": id, "text": format!("{key:?} {id:?}") }))
        .collect();
    json!({ "id": id, "title": id.to_uppercase(), "rows": rows })
}

fn shown(db: &Connection, task: &str) -> Value {
    sections::show(db, Some(task)).unwrap().unwrap()
}

fn counts(changes: &Value) -> [i64; 4] {
    ["new", "gone", "kept", "uncounted"].map(|field| changes[field].as_i64().unwrap())
}

#[test]
fn a_first_report_has_no_changes() {
    let mut db = crate::state::memory();
    put(
        &mut db,
        1,
        "2026-11-20",
        json!([section("s", &[(Some("A"), None)])]),
    );

    assert_eq!(shown(&db, "1")["changes"], Value::Null);
}

#[test]
fn a_repeated_key_counts_once_a_moved_row_stays_and_a_row_with_neither_is_not_counted() {
    let mut db = crate::state::memory();
    put(
        &mut db,
        1,
        "2026-11-19",
        json!([
            section(
                "errors",
                &[
                    (Some("A"), Some("a")),
                    (Some("B"), Some("b")),
                    (Some("G"), Some("g"))
                ]
            ),
            section("later", &[(None, Some("n1")), (None, None)]),
        ]),
    );
    put(
        &mut db,
        2,
        "2026-11-20",
        json!([
            // A sits in two sections; B moved to "later"; N is new twice; a row with neither.
            section(
                "errors",
                &[(Some("A"), Some("a")), (Some("N"), Some("n")), (None, None)]
            ),
            section(
                "later",
                &[
                    (Some("A"), Some("a2")),
                    (Some("B"), Some("b")),
                    (Some("N"), Some("n9")),
                    (None, Some("n1"))
                ]
            ),
        ]),
    );

    let changes = &shown(&db, "2")["changes"];

    assert_eq!(changes["with"], json!(1));
    assert_eq!(changes["date"], json!("2026-11-19"));
    // New: N. Gone: G. Kept: A, B and the keyless n1. One row has neither.
    assert_eq!(counts(changes), [1, 1, 3, 1]);
    assert_eq!(changes["fresh"], json!([["errors", 1], ["later", 2]]));
    assert_eq!(
        changes["sections"],
        json!({ "errors": { "items": 2, "new": 1 }, "later": { "items": 4, "new": 1 } })
    );
}

#[test]
fn an_id_pairs_only_where_one_side_has_no_key() {
    let mut db = crate::state::memory();
    put(
        &mut db,
        1,
        "2026-11-19",
        json!([section(
            "s",
            &[
                (Some("K1"), Some("x")),
                (Some("K2"), Some("y")),
                (None, Some("z"))
            ]
        )]),
    );
    // x came back with another key: two things. y lost its key: the same. z gained one: the same.
    put(
        &mut db,
        2,
        "2026-11-20",
        json!([section(
            "s",
            &[
                (Some("K9"), Some("x")),
                (None, Some("y")),
                (Some("K3"), Some("z"))
            ]
        )]),
    );

    let changes = &shown(&db, "2")["changes"];

    assert_eq!(counts(changes), [1, 1, 2, 0]);
    assert_eq!(changes["fresh"], json!([["s", 0]]));
}

#[test]
fn the_report_before_is_the_newest_earlier_run_across_a_late_revision_and_a_gap() {
    let mut db = crate::state::memory();
    let rows = |key: &str| json!([section("s", &[(Some(key), None)])]);
    put(&mut db, 1, "2026-11-16", rows("A"));
    put(&mut db, 2, "2026-11-19", rows("B"));
    put(&mut db, 3, "2026-11-19", rows("C"));
    put(&mut db, 4, "2026-11-20", rows("D"));
    // Task 2's run began before task 3's on the same day, and its report was revised after 3's.
    db.execute_batch(
        "UPDATE tasks SET created = '2026-11-19T07:00:00Z' WHERE id = 2;
         UPDATE tasks SET created = '2026-11-19T12:00:00Z' WHERE id = 3;
         UPDATE reports SET put = '2026-11-19T13:00:00Z' WHERE task = 3;
         UPDATE reports SET put = '2026-11-19T18:00:00Z' WHERE task = 2;",
    )
    .unwrap();

    let before = |task: &str| shown(&db, task)["changes"]["with"].clone();

    assert_eq!(before("4"), json!(3));
    assert_eq!(before("3"), json!(2));
    assert_eq!(before("2"), json!(1));
    assert_eq!(shown(&db, "1")["changes"], Value::Null);
}

/// Stores a post of task `task` on runner `a`, as another machine's mirror does.
fn mirrored(db: &mut Connection, task: i64, date: &str, report: Value) {
    let mut factory = Factory::default();
    factory.runners.insert(
        "a".into(),
        Loaded {
            file: "runners/a.toml".into(),
            value: serde_json::from_value(json!({ "platform": { "os": "linux" } })).unwrap(),
            lines: Default::default(),
        },
    );
    let data = json!({ "runner": "a", "task": task, "key": format!("schedule:morning@{date}"),
                       "revision": 1, "written": 1, "put": format!("{date}T07:30:00Z"), "report": report });
    let tx = db.transaction().unwrap();
    crate::runners::reports::mirror(&tx, &data, Some("b"), &factory).unwrap();
    tx.commit().unwrap();
}

#[test]
fn the_report_before_may_live_on_another_runner_or_have_its_rows_only_there() {
    let mut db = crate::state::memory();
    let post = json!({ "date": "2026-11-19", "since": "2026-11-18T18:00:00Z", "greeting": "Hi",
                       "series": "trigger/morning",
                       "sections": [section("s", &[(Some("A"), None), (Some("B"), None)])] });
    mirrored(&mut db, 9, "2026-11-19", post.clone());
    put(
        &mut db,
        1,
        "2026-11-20",
        json!([section("s", &[(Some("A"), None), (Some("C"), None)])]),
    );

    let changes = &shown(&db, "1")["changes"];
    assert_eq!(
        [&changes["with"], &changes["runner"]],
        [&json!("a:9"), &json!("a")]
    );
    assert_eq!(counts(changes), [1, 1, 1, 0]);

    db.execute("UPDATE remote_reports SET cut = 600000, report = json_set(report, '$.sections', json('[]')) WHERE task = 9", [])
        .unwrap();
    let changes = &shown(&db, "1")["changes"];
    assert_eq!(changes["cut"], json!("a"));
    assert_eq!(changes["new"], Value::Null);
}

#[test]
fn most_rows_of_a_large_report_are_new_and_each_section_says_how_many() {
    let mut db = crate::state::memory();
    let keys = |from: usize, to: usize| -> Vec<(Option<String>, Option<String>)> {
        (from..to).map(|n| (Some(format!("K-{n}")), None)).collect()
    };
    let rows = |id: &str, keys: Vec<(Option<String>, Option<String>)>| {
        let borrowed: Vec<(Option<&str>, Option<&str>)> = keys
            .iter()
            .map(|(key, id)| (key.as_deref(), id.as_deref()))
            .collect();
        section(id, &borrowed)
    };
    // 250 rows before; 300 now, of which 80 kept in "backlog" and 220 new, most in "moved".
    put(
        &mut db,
        1,
        "2026-11-19",
        json!([rows("backlog", keys(0, 100)), rows("moved", keys(100, 250))]),
    );
    put(
        &mut db,
        2,
        "2026-11-20",
        json!([
            rows("backlog", [keys(0, 80), keys(1000, 1020)].concat()),
            rows("moved", keys(2000, 2200))
        ]),
    );

    let changes = &shown(&db, "2")["changes"];

    assert_eq!(counts(changes), [220, 170, 80, 0]);
    assert_eq!(changes["fresh"].as_array().unwrap().len(), 220);
    assert_eq!(
        changes["sections"],
        json!({ "backlog": { "items": 100, "new": 20 }, "moved": { "items": 200, "new": 200 } })
    );
}

#[test]
fn compare_pairs_numbers_by_label_and_lists_each_item_once() {
    let mut db = crate::state::memory();
    let stats =
        |values: Value| json!({ "id": "n", "title": "Numbers", "kind": "stats", "stats": values });
    put(
        &mut db,
        1,
        "2026-11-19",
        json!([
            stats(json!([{ "label": "Orders", "value": 35 }, { "label": "Refunds", "value": 2 }])),
            section("s", &[(Some("A"), None), (Some("G"), None)]),
        ]),
    );
    put(
        &mut db,
        2,
        "2026-11-20",
        json!([
            stats(
                json!([{ "label": "Orders", "value": 41, "unit": "orders" }, { "label": "Errors", "value": 14 }])
            ),
            section(
                "s",
                &[(Some("A"), None), (Some("N"), None), (Some("N"), None)]
            ),
        ]),
    );

    let compared = compare(&db, "2", "1").unwrap().unwrap();

    let numbers: Vec<_> = compared["stats"]
        .as_array()
        .unwrap()
        .iter()
        .map(|stat| {
            (
                stat["label"].clone(),
                stat["then"].clone(),
                stat["now"].clone(),
            )
        })
        .collect();
    assert_eq!(
        numbers,
        [
            (json!("Orders"), json!(35.0), json!(41.0)),
            (json!("Errors"), Value::Null, json!(14.0)),
            (json!("Refunds"), json!(2.0), Value::Null),
        ]
    );
    let keys = |field: &str| -> Vec<Value> {
        compared[field]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["key"].clone())
            .collect()
    };
    assert_eq!(keys("new"), [json!("N")]);
    assert_eq!(keys("gone"), [json!("G")]);
    assert_eq!(keys("kept"), [json!("A")]);
    assert_eq!(compared["new"][0]["section_title"], json!("S"));
    assert_eq!(
        [&compared["report"]["date"], &compared["against"]["date"]],
        [&json!("2026-11-20"), &json!("2026-11-19")]
    );
}

#[test]
fn compare_refuses_a_report_no_machine_holds_and_two_series() {
    let mut db = crate::state::memory();
    put(&mut db, 1, "2026-11-19", json!([]));
    db.execute(
        "INSERT INTO tasks (id, key, workflow, step, state, trigger, source)
         VALUES (2, 'schedule:evening@x', 'bonjour', 'write', 'ready', 'evening', 'e2')",
        [],
    )
    .unwrap();
    let report = serde_json::from_value(json!({
        "date": "2026-11-20", "since": "2026-11-19T18:00:00Z", "greeting": "Hi", "sections": [],
    }))
    .unwrap();
    sections::put(&mut db, 2, report, None).unwrap();

    assert_eq!(
        compare(&db, "1", "a:7").unwrap(),
        Err(Refused::Gone(
            "no machine here holds the report of task a:7".into()
        ))
    );
    assert_eq!(
        compare(&db, "2", "1").unwrap(),
        Err(Refused::Apart(
            "task 2 is of trigger/evening and task 1 of trigger/morning".into()
        ))
    );
}
