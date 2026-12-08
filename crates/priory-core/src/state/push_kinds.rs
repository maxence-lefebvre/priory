use super::*;

#[test]
fn an_upgrade_keeps_the_subscriptions_with_no_choice() {
    let mut db = Connection::open_in_memory().unwrap();
    db.execute_batch(&MIGRATIONS[..112].concat()).unwrap();
    db.execute(
        "INSERT INTO push_subscriptions (endpoint, p256dh, auth) VALUES ('e', 'p', 'a')",
        [],
    )
    .unwrap();

    apply(&mut db, false).unwrap();

    let row: (String, Option<String>) = db
        .query_row(
            "SELECT endpoint, kinds FROM push_subscriptions",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(row, ("e".to_owned(), None));
}
