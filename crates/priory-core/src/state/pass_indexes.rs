use super::*;

/// What each pass and each message runs on the outbox, waits, asks and actions.
fn guarded() -> [(&'static str, String); 10] {
    [
        ("delivery::candidates", delivery::candidates()),
        (
            "steps::pull_request_sql",
            crate::tools::steps::pull_request_sql(),
        ),
        ("cloud::SWEEPS_DUE", crate::cloud::SWEEPS_DUE.to_owned()),
        (
            "gauge::LATE_COMPACTS",
            crate::gauge::LATE_COMPACTS.to_owned(),
        ),
        ("turn::STUCK", crate::turn::STUCK.to_owned()),
        ("handler::QUIET", crate::handler::QUIET.to_owned()),
        ("wakes::DUE", crate::tools::wakes::DUE.to_owned()),
        (
            "red_base::PARKED_TOO_LONG",
            crate::red_base::PARKED_TOO_LONG.to_owned(),
        ),
        (
            "stacks::TIMEOUT_ASKS",
            crate::tools::stacks::TIMEOUT_ASKS.to_owned(),
        ),
        (
            "reruns::EXHAUSTED_ASKS",
            crate::tools::reruns::EXHAUSTED_ASKS.to_owned(),
        ),
    ]
}

/// The names these statements give the four tables, aliases included.
const GROWING: [&str; 8] = [
    "outbox", "waits", "asks", "actions", "open", "typed", "later", "asked",
];

/// Each line of the statements' plans that reads one of the four tables whole, or builds an index
/// for one run of a statement.
fn scans(db: &Connection) -> Vec<String> {
    let mut found = Vec::new();
    for (name, sql) in guarded() {
        let mut plan = db.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
        let nulls = vec![rusqlite::types::Null; plan.parameter_count()];
        let lines: Vec<String> = plan
            .query_map(rusqlite::params_from_iter(nulls), |row| row.get(3))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        for line in lines {
            let table = line
                .strip_prefix("SCAN ")
                .and_then(|rest| rest.split(' ').next());
            let whole =
                table.is_some_and(|table| GROWING.contains(&table)) && !line.contains(" USING ");
            if whole || line.contains("AUTOMATIC") || line.contains("PRIMARY KEY (rowid>") {
                found.push(format!("{name}: {line}"));
            }
        }
    }
    found
}

#[test]
fn a_pass_reads_no_growing_table_whole_on_a_file_with_no_statistics() {
    let mut db = Connection::open_in_memory().unwrap();
    apply(&mut db, true).unwrap();

    assert_eq!(scans(&db), Vec::<String>::new());
}

#[test]
fn a_pass_reads_no_growing_table_whole_once_analyzed() {
    let mut db = Connection::open_in_memory().unwrap();
    apply(&mut db, true).unwrap();
    db.execute_batch(
        "PRAGMA foreign_keys = OFF;
         WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 5000)
         INSERT INTO outbox (task, run, text, state) SELECT i % 1000 + 1, i % 2000 + 1, 'x',
           CASE WHEN i % 50 = 0 THEN 'queued' ELSE 'confirmed' END FROM n;
         WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 3000)
         INSERT INTO waits (task, run, kind, fired) SELECT i % 1000 + 1, i % 2000 + 1,
           CASE i % 3 WHEN 0 THEN 'checks' WHEN 1 THEN 'review' ELSE 'time' END,
           CASE WHEN i % 20 = 0 THEN NULL ELSE 'x' END FROM n;
         WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 1000)
         INSERT INTO asks (task, run, step, kind, question, options, answer, name)
           SELECT i, i, 's', 'agent', 'q', '[]', CASE WHEN i % 20 = 0 THEN NULL ELSE 'a' END,
             'ci-timeout-' || i || '-' || i FROM n;
         WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 5000)
         INSERT INTO actions (task, step, action, status, pull_request)
           SELECT i % 1000 + 1, 's', 'a', 'done',
             CASE WHEN i % 10 = 0 THEN 'github:o/r#1' END FROM n;
         ANALYZE;",
    )
    .unwrap();

    assert_eq!(scans(&db), Vec::<String>::new());
}

#[test]
fn the_upgrade_to_260_adds_the_pass_indexes_and_keeps_the_floor() {
    let mut db = Connection::open_in_memory().unwrap();
    db.execute_batch(&MIGRATIONS[..259].concat()).unwrap();
    let floor = floor_after(0, 0);
    db.pragma_update(None, "application_id", floor).unwrap();

    apply(&mut db, false).unwrap();

    let found = schema(&db).unwrap();
    assert_eq!((found.version, found.floor), (VERSION, floor));
    // A release of schema 259 still opens the file.
    assert!(found.floor > 0 && found.floor <= 259);
}

#[test]
fn the_upgrade_to_263_adds_the_branch_index_and_keeps_the_floor() {
    let mut db = Connection::open_in_memory().unwrap();
    db.execute_batch(&MIGRATIONS[..262].concat()).unwrap();
    let floor = floor_after(0, 0);
    db.pragma_update(None, "application_id", floor).unwrap();

    apply(&mut db, false).unwrap();

    let found = schema(&db).unwrap();
    assert_eq!((found.version, found.floor), (VERSION, floor));
    // A release of schema 262 still opens the file.
    assert!(found.floor > 0 && found.floor <= 262);
    let indexes: i64 = db
        .query_row(
            "SELECT count(*) FROM sqlite_schema WHERE name IN ('inbox_by_branch', 'runs_with_thread')",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(indexes, 2);
}

#[test]
fn the_upgrade_to_265_adds_the_tables_of_moves_and_keeps_the_floor() {
    let mut db = Connection::open_in_memory().unwrap();
    db.execute_batch(&MIGRATIONS[..264].concat()).unwrap();
    let floor = floor_after(0, 0);
    db.pragma_update(None, "application_id", floor).unwrap();

    apply(&mut db, false).unwrap();

    let found = schema(&db).unwrap();
    assert_eq!((found.version, found.floor), (VERSION, floor));
    // A release of schema 264 still opens the file.
    assert!(found.floor > 0 && found.floor <= 264);
    let tables: i64 = db
        .query_row(
            "SELECT count(*) FROM sqlite_schema WHERE type = 'table' AND name IN ('task_offers',
               'offer_answers', 'offer_consents', 'offer_declines', 'room_waits', 'task_moves',
               'moves_off')",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(tables, 7);
}

#[test]
fn the_wait_read_from_an_asks_name_is_the_wait_it_names() {
    let mut db = Connection::open_in_memory().unwrap();
    apply(&mut db, true).unwrap();
    db.execute_batch(
        "PRAGMA foreign_keys = OFF;
         INSERT INTO tasks (id, key, workflow, step, state, trigger, source)
           VALUES (12, 'k', 'w', 's', 'running', 't', 'e');
         INSERT INTO waits (id, task, run, kind, resource, head_sha, withdrawn, withdrawn_at,
             withdrawn_reason, daemon)
           VALUES (34, 12, 1, 'checks', 'github:o/r#1', 'abc', 'x', 'x', 'asked', 1),
                  (4, 12, 1, 'checks', 'github:o/r#1', 'abc', 'x', 'x', 'asked', 1);
         INSERT INTO asks (task, step, kind, question, options, name)
           VALUES (12, 's', 'step', 'q', '[]', 'ci-timeout-12-34'),
                  (12, 's', 'step', 'q', '[]', 'ci-rerun-exhausted-12-4');",
    )
    .unwrap();
    let waits = |sql: &str| -> Vec<i64> {
        db.prepare(sql)
            .unwrap()
            .query_map(["github:o/r#1"], |row| row.get(2))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    };

    assert_eq!(waits(crate::tools::stacks::TIMEOUT_ASKS), [34]);
    assert_eq!(waits(crate::tools::reruns::EXHAUSTED_ASKS), [4]);
}
