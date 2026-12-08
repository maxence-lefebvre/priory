use super::*;

const GB: u64 = 1 << 30;

/// A state with tasks 1 to 3, each with a live run of an agent that declares the default 4 GB.
fn three_runs() -> Connection {
    let db = memory();
    for task in 1..=3 {
        db.execute(
            "INSERT INTO tasks
                   (key, workflow, step, state, band, lane, lane_derived, trigger, source, entered)
                 VALUES ('cli:' || ?1, 'build', 'implement', 'running', 'now', 'cli', 0, 'cli', 'a',
                   strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))",
            [task],
        )
        .unwrap();
        db.execute(
            "INSERT INTO runs (task, step, agent, tmux, session)
                 VALUES (?1, 'implement', 'implementer', 'priory-' || ?1, 's' || ?1)",
            [task],
        )
        .unwrap();
    }
    db
}

#[test]
fn runs_that_use_near_their_promise_reserve_only_what_they_do_not_use_yet() {
    let db = three_runs();
    let used = |run: i64, _: &str, _: &str| match run {
        1 | 2 => Some(3 * GB + GB / 2),
        3 => Some(6 * GB),
        _ => None,
    };

    let promised = promised_with(&db, &Factory::default(), None, used).unwrap();

    // 0.5 GB each for runs 1 and 2, and none for run 3, which uses more than it promised.
    assert_eq!(promised.memory, GB);
}

#[test]
fn a_run_with_no_scope_keeps_its_full_promise_and_held_grants_count_in_full() {
    let db = three_runs();
    db.execute(
        "INSERT INTO grants (bytes, pid, started, command, state)
             VALUES (?1, 1, 1, 'build', 'held')",
        [(10 * GB) as i64],
    )
    .unwrap();
    let used = |run: i64, _: &str, session: &str| {
        assert_eq!(session, format!("s{run}"));
        (run == 1).then_some(4 * GB)
    };

    let promised = promised_with(&db, &Factory::default(), Some(3), used).unwrap();

    // Run 1 uses all of its 4 GB, run 2 has no scope, run 3 is the grant's own, and the grant
    // counts all of its 10 GB.
    assert_eq!(promised.memory, 14 * GB);
}
