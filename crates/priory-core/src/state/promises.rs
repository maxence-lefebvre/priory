use super::*;
use std::collections::BTreeSet;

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

    let promised = promised_with(&db, &Factory::default(), None, Grants::All, used).unwrap();

    // 0.5 GB each for runs 1 and 2, and none for run 3, which uses more than it promised.
    assert_eq!(promised.memory, GB);
}

#[test]
fn a_run_with_no_scope_keeps_its_full_promise_and_a_persons_grant_counts_in_full() {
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

    let promised = promised_with(&db, &Factory::default(), Some(3), Grants::All, used).unwrap();

    // Run 1 uses all of its 4 GB, run 2 has no scope, run 3 is left out, and the person's grant
    // counts all of its 10 GB.
    assert_eq!(promised.memory, 14 * GB);
}

/// Holds a 10 GB grant owned by run `owner`'s session, or a person's with none, whose command took
/// it over when `ran`.
fn grant(db: &Connection, owner: Option<i64>, ran: bool) -> i64 {
    db.execute(
        "INSERT INTO grants (bytes, pid, started, command, state) VALUES (?1, 1, 1, 'test', 'held')",
        [(10 * GB) as i64],
    )
    .unwrap();
    let id = db.last_insert_rowid();
    if let Some(run) = owner {
        db.execute(
            "INSERT INTO grant_owners (grant_id, session) VALUES (?1, 's' || ?2)",
            [id, run],
        )
        .unwrap();
    }
    if ran {
        db.execute("INSERT INTO grant_runs (grant_id) VALUES (?1)", [id])
            .unwrap();
    }
    id
}

/// Runs 2 and 3 use all of their 4 GB, and run 1 uses `first`.
fn using(first: Option<u64>) -> impl FnMut(i64, &str, &str) -> Option<u64> {
    move |run, _, _| if run == 1 { first } else { Some(4 * GB) }
}

#[test]
fn a_grant_counts_only_what_its_runs_scope_does_not_use_yet() {
    let db = three_runs();
    let id = grant(&db, Some(1), true);
    let factory = Factory::default();

    let promised = promised_with(&db, &factory, None, Grants::All, using(Some(9 * GB))).unwrap();

    // Run 1 declared 4 GB and holds 10 GB, and its scope already uses 9 GB of the 14.
    assert_eq!(promised.memory, 5 * GB);
    let room = Room {
        memory_total: 30 * GB,
        memory_free: 10 * GB,
        disk_total: 1000 * GB,
        disk_free: 500 * GB,
        load: 0.0,
        cpus: 8,
    };
    let share = Share {
        memory: 0.9,
        cpu: 0.9,
    };
    let agent = room::Need {
        memory: GB / 2,
        disk: 0,
    };
    assert!(room::wait(&room, &share, promised, agent).is_none());
    let ended = BTreeSet::from([id]);
    let without = promised_with(
        &db,
        &factory,
        None,
        Grants::Except(&ended),
        using(Some(9 * GB)),
    );
    assert_eq!(without.unwrap().memory, 0);
}

#[test]
fn a_grant_counts_in_full_when_its_runs_use_cannot_be_read() {
    let db = three_runs();
    grant(&db, Some(1), true);

    let promised = promised_with(&db, &Factory::default(), None, Grants::All, using(None)).unwrap();

    assert_eq!(promised.memory, 14 * GB);
}

#[test]
fn a_grant_whose_command_has_not_started_counts_in_full() {
    let db = three_runs();
    grant(&db, Some(1), false);

    let used = using(Some(13 * GB));
    let promised = promised_with(&db, &Factory::default(), None, Grants::All, used).unwrap();

    // Run 1 uses more than it declared, which takes nothing off the grant.
    assert_eq!(promised.memory, 10 * GB);
}

#[test]
fn a_persons_grant_counts_in_full_whatever_the_runs_use() {
    let db = three_runs();
    grant(&db, None, true);

    let used = using(Some(13 * GB));
    let promised = promised_with(&db, &Factory::default(), None, Grants::All, used).unwrap();

    assert_eq!(promised.memory, 10 * GB);
}
