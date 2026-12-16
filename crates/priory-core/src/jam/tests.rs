use super::*;
use jiff::SignedDuration;

const SINCE: &str = "2026-11-17T08:00:00Z";
const AFTER: Duration = Duration::from_secs(30 * 60);

fn at(minutes: i64) -> Timestamp {
    SINCE.parse::<Timestamp>().unwrap() + SignedDuration::from_mins(minutes)
}

fn short(resource: &'static str, missing: &str) -> Short {
    Short {
        resource,
        missing: missing.to_owned(),
        reason: String::new(),
    }
}

/// Task 3 waits in the queue behind task 7, whose run started at 07:50 and which holds a 10 GB
/// grant since 08:12, and a browser takes pushes.
fn queue() -> Connection {
    let db = crate::state::memory();
    db.execute_batch(
        "INSERT INTO tasks (id, key, workflow, step, state, band, trigger, source)
           VALUES (3, 'cli:head', 'build', 'code', 'queued', 'today', 'cli', 'a'),
                  (4, 'cli:next', 'build', 'code', 'queued', 'today', 'cli', 'b'),
                  (7, 'cli:long', 'build', 'code', 'running', 'later', 'cli', 'c');
         INSERT INTO runs (task, step, agent, tmux, session, started)
           VALUES (7, 'code', 'implementer', 'priory-7', 's7', '2026-11-17T07:50:00Z');
         INSERT INTO grants (bytes, pid, started, task, command, state, granted)
           VALUES (10737418240, 1, 1, 7, 'cargo test', 'held', '2026-11-17T08:12:00Z');
         INSERT INTO push_subscriptions (endpoint, p256dh, auth) VALUES ('https://e', 'k', 'a');",
    )
    .unwrap();
    db
}

/// Records `head` as the queue's head that waits for room, and pins a new jam's start at `SINCE`.
fn waits(db: &Connection, head: Option<(i64, &Short)>) {
    record(db, &Factory::default(), head).unwrap();
    db.execute(
        "UPDATE jams SET since = ?1 WHERE ended IS NULL AND alarmed IS NULL",
        [SINCE],
    )
    .unwrap();
}

fn row(db: &Connection, now: Timestamp) -> Option<Value> {
    let home = std::env::temp_dir().join(format!("priory-jam-row-{}", std::process::id()));
    let desk = crate::listing::desk(db, &home, true, "me", now).unwrap();
    desk["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["kind"] == "jam")
        .cloned()
}

fn pushes(db: &Connection) -> i64 {
    db.query_row(
        "SELECT count(*) FROM push_queue WHERE state = 'jam'",
        [],
        |row| row.get(0),
    )
    .unwrap()
}

#[test]
fn a_jam_shows_nothing_before_jam_after_then_one_alarm_that_names_its_holders() {
    let db = queue();
    let memory = short("memory", "6.0 GB");
    waits(&db, Some((3, &memory)));

    alarm(&db, AFTER, at(29)).unwrap();
    assert_eq!(row(&db, at(29)), None);
    assert_eq!(pushes(&db), 0);

    alarm(&db, AFTER, at(30)).unwrap();
    alarm(&db, AFTER, at(31)).unwrap();
    let row = row(&db, at(31)).unwrap();
    assert_eq!(
        (&row["priority"], &row["since"], &row["what"]),
        (
            &json!("alarm"),
            &json!(SINCE),
            &json!(
                "task 3 waits for memory, short 6.0 GB; held by task 7's run promises 4.0 GB \
                 since 07:50, task 7 holds a 10.0 GB grant since 08:12"
            )
        )
    );
    let (title, task) = crate::listing::alarm(&db, "jam", &row["id"], at(31))
        .unwrap()
        .unwrap();
    assert_eq!(
        (title.as_str(), task),
        ("the queue is jammed: task 3 waits for memory", Some(3))
    );
    assert_eq!(pushes(&db), 1, "the push is queued once");
}

#[test]
fn a_jam_keeps_its_start_when_the_head_changes_and_ends_when_no_head_waits() {
    let db = queue();
    waits(&db, Some((3, &short("memory", "6.0 GB"))));
    let first: i64 = db
        .query_row("SELECT id FROM jams", [], |row| row.get(0))
        .unwrap();

    record(
        &db,
        &Factory::default(),
        Some((4, &short("CPU", "load 0.50"))),
    )
    .unwrap();
    let (id, task, since): (i64, i64, String) = db
        .query_row(
            "SELECT id, task, since FROM jams WHERE ended IS NULL",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    assert_eq!((id, task, since.as_str()), (first, 4, SINCE));

    alarm(&db, AFTER, at(30)).unwrap();
    assert!(row(&db, at(30)).is_some());
    record(&db, &Factory::default(), None).unwrap();
    assert_eq!(row(&db, at(31)), None, "the jam ends when no head waits");
}

#[test]
fn an_open_stall_hides_the_jam_and_its_push() {
    let db = queue();
    waits(&db, Some((3, &short("disk", "3.0 GB"))));
    db.execute(
        "INSERT INTO stalls (resource, missing, task, since) VALUES ('disk', '3.0 GB', 3, ?1)",
        [SINCE],
    )
    .unwrap();

    alarm(&db, AFTER, at(40)).unwrap();
    assert_eq!(row(&db, at(40)), None);
    assert_eq!(pushes(&db), 0);

    crate::stall::record(&db, None).unwrap();
    alarm(&db, AFTER, at(41)).unwrap();
    assert_eq!(row(&db, at(41)).unwrap()["priority"], "alarm");
}

#[test]
fn an_acknowledged_jam_stays_a_warning_and_its_push_sends_nothing() {
    let db = queue();
    waits(&db, Some((3, &short("memory", "6.0 GB"))));
    alarm(&db, AFTER, at(30)).unwrap();
    db.execute(
        "INSERT INTO acks (kind, item, mark, by, at) SELECT 'jam', CAST(id AS TEXT), since,
           'ana', since FROM jams WHERE ended IS NULL",
        [],
    )
    .unwrap();

    let row = row(&db, at(31)).unwrap();
    assert_eq!(
        (&row["priority"], &row["acknowledged_by"]),
        (&json!("warning"), &json!("ana"))
    );
    let id = row["id"].clone();
    // The push reads the item through the desk's alarms, so an acknowledged jam sends nothing.
    assert_eq!(
        crate::listing::alarm(&db, "jam", &id, at(31)).unwrap(),
        None
    );
}

/// The jam agent tasks.
fn agents(db: &Connection) -> Vec<(i64, String)> {
    let mut statement = db
        .prepare(
            "SELECT tasks.id, inbox.data FROM tasks JOIN inbox ON inbox.task = tasks.id
             WHERE tasks.key = 'priory:jam' AND inbox.type = 'priory.queue.jammed' ORDER BY tasks.id",
        )
        .unwrap();
    statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
}

#[test]
fn a_jam_starts_one_agent_with_its_facts_and_a_new_jam_waits_for_it_to_end() {
    let mut db = queue();
    waits(&db, Some((3, &short("memory", "6.0 GB"))));

    call_agent(&mut db, Some("blocker"), "decide", at(20)).unwrap();
    assert!(agents(&db).is_empty(), "no agent before the alarm");

    alarm(&db, AFTER, at(30)).unwrap();
    call_agent(&mut db, Some("blocker"), "decide", at(302)).unwrap();
    call_agent(&mut db, Some("blocker"), "decide", at(303)).unwrap();
    let started = agents(&db);
    assert_eq!(started.len(), 1, "one agent per jam");
    let (agent, data) = &started[0];
    let data: Value = serde_json::from_str(data).unwrap();
    assert_eq!(
        (&data["task"], &data["resource"], &data["waited"]),
        (&json!(3), &json!("memory"), &json!(302 * 60))
    );
    assert_eq!(
        (&data["holders"][1]["holds"], &data["holders"][1]["task"]),
        (&json!("grant"), &json!(7))
    );
    let (band, workflow, trigger): (String, String, String) = db
        .query_row(
            "SELECT band, workflow, trigger FROM tasks WHERE id = ?1",
            [agent],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    assert_eq!(
        (band.as_str(), workflow.as_str(), trigger.as_str()),
        ("blocker", JAM, TRIGGER)
    );

    record(&db, &Factory::default(), None).unwrap();
    waits(&db, Some((4, &short("memory", "2.0 GB"))));
    alarm(&db, AFTER, at(330)).unwrap();
    call_agent(&mut db, Some("blocker"), "decide", at(330)).unwrap();
    assert_eq!(agents(&db).len(), 1, "a new jam waits for the active agent");

    db.execute("UPDATE tasks SET state = 'done' WHERE id = ?1", [agent])
        .unwrap();
    call_agent(&mut db, Some("blocker"), "decide", at(331)).unwrap();
    assert_eq!(agents(&db).len(), 2);
}
