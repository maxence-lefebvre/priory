use super::*;

#[test]
fn an_upgrade_from_121_adds_the_indexes_over_the_rows_it_keeps() {
    let mut db = Connection::open_in_memory().unwrap();
    db.execute_batch(&MIGRATIONS[..121].concat()).unwrap();
    db.execute_batch(
        r#"INSERT INTO tasks (key, workflow, step, state, trigger, source)
               VALUES ('k', 'w', 's', 'done', 't', 'e');
             INSERT INTO inbox (id, type, time, data, links, outcome)
               VALUES ('e', 'github.pull_request.closed', 'x',
                 '{"repo":"owner/repo","pull_request":1}', '[]', 'ignored');"#,
    )
    .unwrap();

    apply(&mut db, false).unwrap();

    let found: i64 = db
        .query_row(
            "SELECT count(*) FROM tasks INDEXED BY tasks_by_source
                 JOIN inbox INDEXED BY inbox_closed_pulls ON inbox.id = tasks.source
                 WHERE tasks.source = 'e' AND inbox.type = 'github.pull_request.closed'
                   AND 'github:' || json_extract(data, '$.repo') || '#'
                     || json_extract(data, '$.pull_request') = 'github:owner/repo#1'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(found, 1);
}

#[test]
fn the_upgrade_to_206_adds_the_abbot_panel_indexes_and_keeps_the_floor() {
    let mut db = Connection::open_in_memory().unwrap();
    db.execute_batch(&MIGRATIONS[..205].concat()).unwrap();
    let floor = floor_after(0, 0);
    db.pragma_update(None, "application_id", floor).unwrap();

    apply(&mut db, false).unwrap();

    let found = schema(&db).unwrap();
    assert_eq!((found.version, found.floor), (VERSION, floor));
    // A release of schema 205 still opens the file.
    assert!(found.floor > 0 && found.floor <= 205);
    let indexes: Vec<String> = db
        .prepare("SELECT name FROM sqlite_schema WHERE name IN ('trace_by_task', 'tasks_by_abbot') ORDER BY name")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(indexes, ["tasks_by_abbot", "trace_by_task"]);
}

#[test]
fn the_upgrade_to_226_adds_the_prune_indexes_and_keeps_the_floor() {
    let mut db = Connection::open_in_memory().unwrap();
    db.execute_batch(&MIGRATIONS[..225].concat()).unwrap();
    let floor = floor_after(0, 0);
    db.pragma_update(None, "application_id", floor).unwrap();

    apply(&mut db, false).unwrap();

    let found = schema(&db).unwrap();
    assert_eq!((found.version, found.floor), (super::VERSION, floor));
    // A release of schema 225 still opens the file.
    assert!(found.floor > 0 && found.floor <= 225);
    let indexes: Vec<String> = db
        .prepare(
            "SELECT name FROM sqlite_schema WHERE name IN ('results_by_inbox', 'actions_by_inbox',
               'waits_by_inbox', 'inbox_beats', 'inbox_posts') ORDER BY name",
        )
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(
        indexes,
        [
            "actions_by_inbox",
            "inbox_beats",
            "inbox_posts",
            "results_by_inbox",
            "waits_by_inbox"
        ]
    );
}

#[test]
fn the_upgrade_to_231_adds_the_pull_comment_index_and_keeps_the_floor() {
    let mut db = Connection::open_in_memory().unwrap();
    db.execute_batch(&MIGRATIONS[..230].concat()).unwrap();
    let floor = floor_after(0, 0);
    db.pragma_update(None, "application_id", floor).unwrap();

    apply(&mut db, false).unwrap();

    let found = schema(&db).unwrap();
    assert_eq!((found.version, found.floor), (super::VERSION, floor));
    let index: i64 = db
        .query_row(
            "SELECT count(*) FROM sqlite_schema WHERE name = 'inbox_pull_comments'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(index, 1);
}

#[test]
fn the_upgrade_to_252_reads_cost_messages_by_their_indexes_and_keeps_the_floor() {
    let mut db = Connection::open_in_memory().unwrap();
    db.execute_batch(&MIGRATIONS[..251].concat()).unwrap();
    let floor = floor_after(0, 0);
    db.pragma_update(None, "application_id", floor).unwrap();

    apply(&mut db, false).unwrap();

    let found = schema(&db).unwrap();
    assert_eq!((found.version, found.floor), (VERSION, floor));
    assert!(found.floor > 0 && found.floor <= 251);
    let plan = |sql: &str| -> String {
        db.prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
            .unwrap()
            .raw_query()
            .mapped(|row| row.get::<_, String>(3))
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap()
            .join("; ")
    };
    let window = plan(&crate::report::priced("'-'", "'-'"));
    let last = plan(crate::report::costs::LAST_SENT);
    let landed = plan(&crate::report::costs::landing());
    assert!(window.contains("INDEX inbox_costs_by_time "), "{window}");
    assert!(!window.contains("SCAN inbox"), "{window}");
    assert!(last.contains("INDEX inbox_costs_by_runner "), "{last}");
    assert!(landed.contains("INDEX inbox_closes_by_day "), "{landed}");
}
