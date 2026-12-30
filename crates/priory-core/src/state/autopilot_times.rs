use super::*;

#[test]
fn an_upgrade_from_123_keeps_an_unread_setting_and_the_last_off_it_applied() {
    let mut db = Connection::open_in_memory().unwrap();
    db.execute_batch(&MIGRATIONS[..123].concat()).unwrap();
    db.execute_batch(
        "UPDATE autopilot_state SET unread = 'mine';
             INSERT INTO inbox (id, type, time, data, links, outcome) VALUES
               ('1', 'priory.autopilot.set', '2026-01-01T00:00:01.5Z', '{}', '[]', 'noted'),
               ('2', 'priory.autopilot.set', '2026-01-01T00:00:01.52Z', '{}', '[]', 'noted'),
               ('3', 'priory.autopilot.set', '2026-01-01T00:00:01Z', '{}', '[]', 'noted'),
               ('4', 'priory.autopilot.set', '2026-01-02T00:00:00Z', '{}', '[]', 'refused'),
               ('5', 'priory.autopilot.set', '2026-01-02T00:00:00Z', '{}', '[]', 'outsider'),
               ('6', 'priory.autopilot.set', '2026-01-02T00:00:00Z', '{\"level\":\"high\"}', '[]', 'noted'),
               ('7', 'priory.task.requested.cli', '2026-01-02T00:00:00Z', '{}', '[]', 'noted');",
    )
    .unwrap();

    apply(&mut db, false).unwrap();

    let row: (String, String, Option<String>) = db
        .query_row(
            "SELECT unread, off, unread_at FROM autopilot_state, autopilot_times",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    assert_eq!(
        row,
        (
            "mine".to_owned(),
            "2026-01-01T00:00:01.52Z".to_owned(),
            None
        )
    );
}

#[test]
fn an_upgrade_counts_an_off_dated_ahead_as_made_now() {
    let mut db = Connection::open_in_memory().unwrap();
    db.execute_batch(&MIGRATIONS[..123].concat()).unwrap();
    db.execute(
        "INSERT INTO inbox (id, type, time, data, links, outcome)
             VALUES ('1', 'priory.autopilot.set', '2099-01-01T00:00:00Z', '{}', '[]', 'noted')",
        [],
    )
    .unwrap();

    apply(&mut db, false).unwrap();

    let off: String = db
        .query_row("SELECT off FROM autopilot_times", [], |row| row.get(0))
        .unwrap();
    let off: jiff::Timestamp = off.parse().unwrap();
    assert!(off <= priory_runtime::clock::wall(), "{off}");
}
