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
