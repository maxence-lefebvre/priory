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

/// Measures no grant's process tree.
fn no_tree(_: i64, _: u32) -> u64 {
    0
}

#[test]
fn runs_that_use_near_their_promise_reserve_only_what_they_do_not_use_yet() {
    let db = three_runs();
    let used = |run: i64, _: &str, _: &str| match run {
        1 | 2 => Some(3 * GB + GB / 2),
        3 => Some(6 * GB),
        _ => None,
    };

    let factory = Factory::default();
    let promised = promised_with(&db, &factory, None, Grants::All, used, no_tree).unwrap();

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
    let tree = |_, _| 10 * GB;

    let factory = Factory::default();
    let promised = promised_with(&db, &factory, Some(3), Grants::All, used, tree).unwrap();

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

/// Each grant's process tree uses `gb` GB.
fn trees(gb: u64) -> impl FnMut(i64, u32) -> u64 {
    move |_, _| gb * GB
}

#[test]
fn a_grant_counts_only_what_its_own_command_does_not_use_yet() {
    let db = three_runs();
    let id = grant(&db, Some(1), true);
    let factory = Factory::default();
    let used = using(Some(9 * GB));

    let promised = promised_with(&db, &factory, None, Grants::All, used, trees(6)).unwrap();

    // The test uses 6 GB of its 10, and run 1's agent the other 3 GB of its 4.
    assert_eq!(promised.memory, 4 * GB + GB);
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
    let used = using(Some(3 * GB));
    let without = promised_with(&db, &factory, None, Grants::Except(&ended), used, trees(6));
    assert_eq!(without.unwrap().memory, GB);
}

#[test]
fn a_grant_its_command_has_not_allocated_yet_counts_in_full_beside_an_agent_over_its_memory() {
    let db = three_runs();
    grant(&db, Some(1), true);
    let agent = serde_json::json!({
        "description": "Implements",
        "harness": "claude-code",
        "memory": "512MB",
    });
    let mut factory = Factory::default();
    let agent = priory_factory::factory::Loaded {
        file: "implementer.md".into(),
        value: serde_json::from_value(agent).unwrap(),
        lines: priory_factory::lines::Lines::default(),
    };
    factory.agents.insert("implementer".to_owned(), agent);
    // Ungated builds and the agent use 6 GB of the scope, and the test has allocated nothing yet.
    let used = |run, _: &str, _: &str| (run == 1).then_some(6 * GB);

    let promised = promised_with(&db, &factory, Some(2), Grants::All, used, no_tree).unwrap();

    // Run 3 has no scope and keeps its 0.5 GB, run 1 uses more than its 0.5 GB, and the test
    // counts all of its 10 GB: before, the scope's 6 GB left 0.5 + 10 - 6 = 4.5 GB for both.
    assert_eq!(promised.memory, 10 * GB + GB / 2);
}

#[test]
fn a_run_whose_use_cannot_be_read_keeps_its_whole_promise_beside_its_grant() {
    let db = three_runs();
    grant(&db, Some(1), true);

    let factory = Factory::default();
    let promised = promised_with(&db, &factory, None, Grants::All, using(None), trees(6)).unwrap();

    assert_eq!(promised.memory, 4 * GB + 4 * GB);
}

#[test]
fn a_grant_whose_command_has_not_started_counts_in_full() {
    let db = three_runs();
    grant(&db, Some(1), false);

    let used = using(Some(13 * GB));
    let factory = Factory::default();
    let promised = promised_with(&db, &factory, None, Grants::All, used, trees(6)).unwrap();

    // Run 1 uses more than it declared, which takes nothing off the grant.
    assert_eq!(promised.memory, 10 * GB);
}

#[test]
fn a_persons_grant_counts_in_full_whatever_the_runs_use() {
    let db = three_runs();
    grant(&db, None, true);

    let used = using(Some(13 * GB));
    let factory = Factory::default();
    let promised = promised_with(&db, &factory, None, Grants::All, used, trees(6)).unwrap();

    assert_eq!(promised.memory, 10 * GB);
}
