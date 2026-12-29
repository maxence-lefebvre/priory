use super::*;

const EVERY: Duration = Duration::from_secs(30 * 60);

fn at(minutes: i64) -> Timestamp {
    let start: Timestamp = "2026-12-09T10:00:00Z".parse().unwrap();
    Timestamp::from_second(start.as_second() + minutes * 60).unwrap()
}

/// A state with a browser subscribed and task 1 in `state`.
fn desk(state: &str) -> Connection {
    let db = crate::state::memory();
    db.execute_batch(
        "INSERT INTO push_subscriptions (endpoint, p256dh, auth)
           VALUES ('https://fcm.googleapis.com/fcm/send/one', 'k', 'a');",
    )
    .unwrap();
    db.execute(
        "INSERT INTO tasks (id, key, workflow, step, state, trigger, source)
           VALUES (1, 'cli:a', 'build', 'code', ?1, 'cli', 'a')",
        [state],
    )
    .unwrap();
    db
}

/// The repeats at each minute in `minutes`, in order.
fn ticks(db: &Connection, minutes: &[i64]) -> Vec<Vec<String>> {
    minutes
        .iter()
        .map(|minute| tick(db, EVERY, at(*minute)).unwrap())
        .collect()
}

fn queued(db: &Connection) -> Vec<String> {
    db.prepare("SELECT kind || ' ' || state FROM push_queue ORDER BY id")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
}

fn acknowledge(db: &Connection, kind: &str, item: &str) {
    let mark = listing::unseen(db, at(0))
        .unwrap()
        .into_iter()
        .find(|seen| seen["kind"] == kind && text(&seen["id"]) == item)
        .unwrap()["mark"]
        .clone();
    db.execute(
        "INSERT INTO acks (kind, item, mark, by, at) VALUES (?1, ?2, ?3, 'me', 'now')",
        params![kind, item, mark.as_str()],
    )
    .unwrap();
}

#[test]
fn an_unacknowledged_alarm_repeats_each_time_repeat_passes() {
    let db = desk("failed");

    let told = ticks(&db, &[0, 29, 30, 31, 59, 60]);

    let again = vec!["again: task cli:a failed".to_owned()];
    assert_eq!(told, [vec![], vec![], again.clone(), vec![], vec![], again]);
    assert_eq!(queued(&db), ["alarm again:stopped", "alarm again:stopped"]);
}

#[test]
fn an_acknowledged_or_snoozed_alarm_and_an_empty_desk_repeat_nothing() {
    let acknowledged = desk("failed");
    acknowledge(&acknowledged, "failed", "1");
    let snoozed = desk("blocked");
    snoozed
        .execute(
            "INSERT INTO snoozes (kind, item, task, snoozed, until)
             VALUES ('task', 1, 1, '2026-01-01T00:00:00Z', '2999-01-01T00:00:00Z')",
            [],
        )
        .unwrap();
    let empty = desk("running");

    for db in [&acknowledged, &snoozed, &empty] {
        assert!(ticks(db, &[0, 30, 60, 90]).iter().all(Vec::is_empty));
        assert!(queued(db).is_empty());
    }
}

#[test]
fn an_ask_repeats_once_and_again_once_asked_again() {
    let db = desk("running");
    db.execute(
        "INSERT INTO asks (task, step, kind, question, options, title)
         VALUES (1, 'code', 'agent', 'which way?', '[]', 'which way')",
        [],
    )
    .unwrap();
    db.execute("DELETE FROM push_queue", []).unwrap();

    let first = ticks(&db, &[0, 30, 60, 90]);
    db.execute("UPDATE asks SET revision = 2", []).unwrap();
    db.execute("DELETE FROM push_queue WHERE state IS NOT 'again:ask'", [])
        .unwrap();
    let asked_again = ticks(&db, &[91, 120, 121, 151]);

    let again = vec!["again: which way".to_owned()];
    assert_eq!(first, [vec![], again.clone(), vec![], vec![]]);
    assert_eq!(asked_again, [vec![], vec![], again, vec![]]);
    assert_eq!(queued(&db), ["ask again:ask", "ask again:ask"]);
}

#[test]
fn an_ask_a_lead_holds_never_repeats() {
    let db = desk("running");
    db.execute(
        "INSERT INTO asks (task, step, kind, question, options, routed)
         VALUES (1, 'code', 'agent', 'which way?', '[]', 'lead')",
        [],
    )
    .unwrap();

    assert!(ticks(&db, &[0, 30, 60]).iter().all(Vec::is_empty));
}

#[test]
fn an_alarm_that_comes_back_counts_from_when_it_came_back() {
    let db = desk("failed");
    let before = ticks(&db, &[0, 30]);
    db.execute("UPDATE tasks SET state = 'running' WHERE id = 1", [])
        .unwrap();
    db.execute("UPDATE tasks SET state = 'failed' WHERE id = 1", [])
        .unwrap();

    let after = ticks(&db, &[40, 60, 70]);

    let again = vec!["again: task cli:a failed".to_owned()];
    assert_eq!(before, [vec![], again.clone()]);
    assert_eq!(after, [vec![], vec![], again]);
}

#[test]
fn quiet_holds_every_repeat_and_each_unacknowledged_alarm_repeats_once_when_it_ends() {
    let db = desk("failed");
    db.execute(
        "INSERT INTO tasks (id, key, workflow, step, state, trigger, source)
           VALUES (2, 'cli:b', 'build', 'code', 'blocked', 'cli', 'b')",
        [],
    )
    .unwrap();
    acknowledge(&db, "blocked", "2");
    db.execute(
        "INSERT INTO quiet (id, since, until) VALUES (1, ?1, ?2)",
        [at(0).to_string(), at(100).to_string()],
    )
    .unwrap();

    let told = ticks(&db, &[0, 30, 60, 99, 100, 101, 129, 130]);

    let again = vec!["again: task cli:a failed".to_owned()];
    assert_eq!(
        told,
        [
            vec![],
            vec![],
            vec![],
            vec![],
            again.clone(),
            vec![],
            vec![],
            again
        ]
    );
}

#[test]
fn next_names_when_an_alarm_repeats_and_when_a_snooze_or_quiet_ends() {
    let db = desk("failed");
    tick(&db, EVERY, at(0)).unwrap();
    // The alarm was first told at minute 0, and repeats at 30 unless a person acknowledges it.
    assert_eq!(tick(&db, EVERY, at(1)).unwrap(), Vec::<String>::new());
    assert_eq!(next(&db, EVERY, at(1)).unwrap(), Some(at(30)));

    db.execute(
        "INSERT INTO snoozes (kind, item, task, snoozed, until) VALUES ('task', 1, 1, ?1, ?2)",
        params![at(1).to_string(), at(12).to_string()],
    )
    .unwrap();
    db.execute(
        "INSERT INTO quiet (id, since, until) VALUES (1, ?1, ?2)",
        params![at(1).to_string(), at(7).to_string()],
    )
    .unwrap();
    assert_eq!(next(&db, EVERY, at(1)).unwrap(), Some(at(7)));
    assert_eq!(next(&db, EVERY, at(7)).unwrap(), Some(at(12)));
}

#[test]
fn a_tick_run_only_when_next_comes_tells_what_a_tick_each_minute_does() {
    let every_minute = desk("failed");
    let gated = desk("failed");
    let mut due = Some(at(0));
    for minute in 0..=95 {
        let told = tick(&every_minute, EVERY, at(minute)).unwrap();
        let ran = due.is_some_and(|due| due <= at(minute));
        let gated_told = if ran {
            let told = tick(&gated, EVERY, at(minute)).unwrap();
            due = next(&gated, EVERY, at(minute)).unwrap();
            told
        } else {
            Vec::new()
        };
        assert_eq!(gated_told, told, "at minute {minute}");
    }
    assert_eq!(queued(&gated), queued(&every_minute));
}
