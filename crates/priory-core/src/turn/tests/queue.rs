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
