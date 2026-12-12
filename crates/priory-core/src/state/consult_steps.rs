use super::*;

#[test]
fn an_upgrade_from_179_indexes_the_consults_it_keeps_by_step() {
    let mut db = Connection::open_in_memory().unwrap();
    db.execute_batch(&MIGRATIONS[..179].concat()).unwrap();
    db.execute_batch(
        "INSERT INTO tasks (id, key, workflow, step, state, trigger, source)
           VALUES (7, 'k', 'w', 'build', 'running', 't', 's');
         INSERT INTO runs (id, task, step, tmux, session) VALUES (1, 7, 'build', 't', 's');
         INSERT INTO consults (task, run, generation, step, agent, investigator, question, asked,
           deadline, cap)
           VALUES (7, 1, 1, 'build', 'coder', 'sentry', 'q', 'a', 'd', 0.5);",
    )
    .unwrap();

    apply(&mut db, false).unwrap();
    apply(&mut db, false).unwrap();

    let found: i64 = db
        .query_row(
            "SELECT count(*) FROM consults INDEXED BY consults_by_step
             WHERE task = 7 AND generation = 1 AND step = 'build'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(found, 1);
}
