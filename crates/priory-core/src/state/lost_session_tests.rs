use super::*;

/// Task 1's agent `fix` ran session `old`, then session `new`, whose resume found it gone.
fn lost_after_an_older_session() -> Connection {
    let db = memory();
    db.execute_batch(
        "INSERT INTO tasks (id, key, workflow, step, state, trigger, source)
           VALUES (1, 'k', 'w', 'fix', 'ready', 't', 'e');
         INSERT INTO runs (id, task, step, agent, tmux, session, ready, ended, ended_as)
           VALUES (1, 1, 'fix', 'fix', 'priory-1', 'old', 1, '2026-12-01T10:00:00Z', 'asleep'),
                  (2, 1, 'fix', 'fix', 'priory-1', 'new', 1, '2026-12-02T10:00:00Z', 'asleep'),
                  (3, 1, 'fix', 'fix', 'priory-1', 'new', 0, '2026-12-28T10:00:00Z', 'unresumed');",
    )
    .unwrap();
    db
}

#[test]
fn a_lost_session_starts_a_new_one_rather_than_resume_an_older_one() {
    let db = lost_after_an_older_session();

    assert_eq!(resumable(&db, 1, "fix").unwrap(), None);
    assert_eq!(own_shared(&db, 1, "fix").unwrap(), None);
}

#[test]
fn the_new_session_is_the_one_later_runs_resume() {
    let db = lost_after_an_older_session();
    db.execute(
        "INSERT INTO runs (id, task, step, agent, tmux, session, ready)
           VALUES (4, 1, 'fix', 'fix', 'priory-1', 'fresh', 1)",
        [],
    )
    .unwrap();

    assert_eq!(resumable(&db, 1, "fix").unwrap().as_deref(), Some("fresh"));
    assert_eq!(own_shared(&db, 1, "fix").unwrap().as_deref(), Some("fresh"));
}

#[test]
fn a_dropped_session_starts_a_new_one_rather_than_resume_an_older_one() {
    let db = memory();
    db.execute_batch(
        "INSERT INTO tasks (id, key, workflow, step, state, trigger, source)
           VALUES (1, 'k', 'w', 'fix', 'asleep', 't', 'e');
         INSERT INTO runs (id, task, step, agent, tmux, session, ready, ended, ended_as)
           VALUES (1, 1, 'fix', 'fix', 'priory-1', 'old', 1, '2026-12-01T10:00:00Z', 'asleep'),
                  (2, 1, 'fix', 'fix', 'priory-1', 'new', 1, '2026-12-02T10:00:00Z', 'asleep');
         INSERT INTO dropped_sessions (session, task) VALUES ('new', 1);",
    )
    .unwrap();

    assert_eq!(resumable(&db, 1, "fix").unwrap(), None);
}
