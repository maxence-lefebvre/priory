use super::*;

#[test]
fn a_queued_task_names_the_task_before_it_and_the_first_starts_when_a_runner_has_room() {
    let db = task("queued");
    db.execute_batch(
        "INSERT INTO tasks (key, workflow, step, state, trigger, source, changed, lane)
           VALUES ('linear:ENG-231', 'w', 'build', 'queued', 't', 'e', '2026-12-25T10:30:00Z', 'core');",
    )
    .unwrap();
    let why = |id| turn_of(&db, id).why;
    assert_eq!(why(1), "starts when a runner has room");
    assert_eq!(why(2), "behind 1");
    db.execute_batch("UPDATE tasks SET position = 0 WHERE id = 2")
        .unwrap();
    assert_eq!(why(1), "behind ENG-231");
    assert_eq!(turn_of(&db, 1).party, Party::Room);
    db.execute_batch("UPDATE tasks SET key = 'schedule:bonjour@2026-12-25T06:00:00Z' WHERE id = 2")
        .unwrap();
    assert_eq!(why(1), "behind bonjour");
}

#[test]
fn a_task_asleep_on_nothing_open_waits_on_a_person_to_look_at_it() {
    let db = task("asleep");
    assert_eq!(
        said(&turn_of(&db, 1)),
        (
            Party::You,
            Some("2026-12-25T10:00:00Z"),
            "asleep with nothing to wake it",
            Source::End
        )
    );
}

#[test]
fn behind_names_the_task_the_start_pass_reaches_first_and_its_band_when_that_differs() {
    let db = task("queued");
    db.execute_batch(
        "INSERT INTO bands (name, rank) VALUES ('now', 0), ('later', 1);
         UPDATE tasks SET band = 'later' WHERE id = 1;
         INSERT INTO tasks (key, workflow, step, state, trigger, source, changed, band)
           VALUES ('cli:A-1', 'w', 'build', 'queued', 't', 'e', '2026-12-25T09:00:00Z', 'now'),
                  ('cli:B-1', 'w', 'build', 'queued', 't', 'e', '2026-12-25T09:30:00Z', 'now');
         INSERT INTO holds (task, reason, kind, resume) VALUES (3, 'marked', 'person', 'queued');",
    )
    .unwrap();
    // B-1 has a hold the start pass skips, so task 1, first of band later, is behind A-1 of band now.
    assert_eq!(turn_of(&db, 1).why, "behind A-1, band now");
    assert_eq!(turn_of(&db, 2).why, "starts when a runner has room");
    db.execute_batch("UPDATE holds SET released = '2026-12-25T11:00:00Z'")
        .unwrap();
    assert_eq!(turn_of(&db, 1).why, "behind B-1, band now");
    assert_eq!(turn_of(&db, 3).why, "behind A-1");
}

thread_local! {
    static SQL: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn traced(event: TraceEvent<'_>) {
    if let TraceEvent::Stmt(_, sql) = event {
        SQL.with_borrow_mut(|all| all.push(sql.to_owned()));
    }
}

/// The statements `read` runs on `db`.
fn statements(db: &Connection, read: impl FnOnce(&Connection)) -> Vec<String> {
    SQL.with_borrow_mut(Vec::clear);
    db.trace_v2(TraceEventCodes::SQLITE_TRACE_STMT, Some(traced));
    read(db);
    db.trace_v2(TraceEventCodes::empty(), None);
    SQL.with_borrow_mut(std::mem::take)
}

#[test]
fn the_queue_is_sorted_only_for_a_queued_task_with_no_reason_and_read_once_per_queue_listing() {
    let db = task("queued");
    let sorts = |db: &Connection| {
        let mut rows = vec![json!({ "id": 1 })];
        statements(db, |db| attach(db, &mut rows, "id", None).unwrap())
            .iter()
            .filter(|sql| sql.contains("ORDER BY coalesce("))
            .count()
    };
    assert_eq!(
        sorts(&db),
        1,
        "a queued task with no reason names the task ahead"
    );
    db.execute_batch("UPDATE tasks SET reason = 'waits for room: 4 GB short'")
        .unwrap();
    assert_eq!(sorts(&db), 0, "its own reason needs no place");
    let lanes = BTreeMap::new();
    let read = statements(&db, |db| {
        crate::listing::queue(db, &[], None, None, &lanes, None, now()).unwrap();
    });
    let pauses = read.iter().filter(|sql| sql.contains("FROM pause")).count();
    assert_eq!(
        pauses, 1,
        "the four lists of /api/queue read the facts once"
    );
}

#[test]
fn the_desk_reads_the_facts_once() {
    let db = task("failed");
    let home = std::env::temp_dir().join(format!("priory-desk-facts-{}", std::process::id()));
    let read = statements(&db, |db| {
        crate::listing::desk(db, &home, true, now()).unwrap();
    });
    let pauses = read
        .iter()
        .filter(|sql| sql.contains("SELECT since FROM pause"))
        .count();
    assert_eq!(pauses, 1, "/api/desk reads the facts once");
}

#[test]
fn a_dropped_task_keeps_why_it_was_dropped() {
    let db = task("dropped");
    assert_eq!(turn_of(&db, 1).why, "dropped");
    db.execute_batch("UPDATE tasks SET reason = 'ENG-300 replaces it'")
        .unwrap();
    assert_eq!(said(&turn_of(&db, 1)).0, Party::Nobody);
    assert_eq!(turn_of(&db, 1).why, "dropped: ENG-300 replaces it");
    db.execute_batch("UPDATE tasks SET reason = 'dropped by a person'")
        .unwrap();
    assert_eq!(turn_of(&db, 1).why, "dropped by a person");
}

#[test]
fn a_search_names_no_queue_place_so_it_never_sorts_the_queue() {
    let db = task("queued");
    let mut rows = vec![json!({ "task": 1 })];
    let read = statements(&db, |db| attach_unplaced(db, &mut rows, "task").unwrap());
    assert!(
        !read.iter().any(|sql| sql.contains("ORDER BY coalesce(")),
        "{read:?}"
    );
    assert_eq!(rows[0]["turn"]["why"], "waits in the queue");
}
