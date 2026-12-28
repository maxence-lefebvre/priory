//! Reading wants and listing them in `priory runners`.

use super::*;

#[test]
fn a_want_3_minutes_old_in_log_time_reads_as_no_room_and_one_renewed_in_time_never_lapses() {
    let mut fixture = Fixture::new();
    fixture.read(&want("a", 0));
    fixture.read(&alive("b", 60, json!({})));

    let row = fixture.listed("a");
    assert_eq!(row["room"], true);
    assert_eq!(row["want"]["age_seconds"], 60);
    assert_eq!(row["want"]["room"]["memory_gb"], 21);

    // A renewal is due at 120 s and may come a tick later: the want still counts past it.
    fixture.read(&alive("b", 150, json!({})));
    assert_eq!(fixture.listed("a")["room"], true);

    fixture.read(&alive("b", 180, json!({})));
    let row = fixture.listed("a");
    assert_eq!(row["room"], false);
    assert_eq!(row["want"]["live"], false);
    assert_eq!(fixture.listed("b")["room"], false);
}

#[test]
fn a_want_takes_one_row_per_runner_and_wakes_no_task() {
    let mut fixture = Fixture::new();
    for seconds in [0, 120, 240] {
        fixture.read(&want("a", seconds));
    }
    // A log read again from an earlier place keeps the newest.
    fixture.read(&want("a", 120));

    assert_eq!(fixture.count("SELECT count(*) FROM runner_wants"), 1);
    assert_eq!(
        fixture.count("SELECT count(*) FROM runner_wants WHERE time = '2026-12-22T10:04:00Z'"),
        1
    );
    assert_eq!(fixture.count("SELECT count(*) FROM inbox"), 0);
    assert_eq!(fixture.count("SELECT count(*) FROM tasks"), 0);
    assert_eq!(fixture.count("SELECT count(*) FROM sends"), 0);
}

#[test]
fn a_want_of_a_runner_the_factory_lacks_writes_nothing() {
    let mut fixture = Fixture::new();

    fixture.read(&want("stranger", 0));

    assert_eq!(fixture.count("SELECT count(*) FROM runner_wants"), 0);
    assert_eq!(fixture.count("SELECT count(*) FROM inbox"), 0);
}

#[test]
fn a_view_only_machine_ignores_a_want() {
    let mut fixture = Fixture::new();
    let trace = Trace {
        factory: &fixture.factory,
        revision: None,
        machine: None,
        runner: None,
        usage: |_, _| None,
    };

    crate::runners::view(&mut fixture.db, None, &want("a", 0), "laptop", &trace).unwrap();

    assert_eq!(fixture.count("SELECT count(*) FROM runner_wants"), 0);
    assert_eq!(fixture.count("SELECT count(*) FROM inbox"), 0);
}

#[test]
fn an_older_build_routes_a_want_to_no_task() {
    let mut fixture = Fixture::new();
    let trace = Trace {
        factory: &fixture.factory,
        revision: None,
        machine: None,
        runner: Some("b".to_owned()),
        usage: |_, _| None,
    };
    let tx = fixture.db.transaction().unwrap();
    // A build without the want's handler takes it through routing, as any message it does not know.
    crate::state::route_in(&tx, &want("a", 0), &trace, None).unwrap();
    tx.commit().unwrap();

    assert_eq!(fixture.count("SELECT count(*) FROM tasks"), 0);
    assert_eq!(fixture.count("SELECT count(*) FROM sends"), 0);
    let stored: (String, String) = fixture
        .db
        .query_row("SELECT type, outcome FROM inbox", [], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .unwrap();
    assert_eq!(stored, (WANTED.to_owned(), "ignored".to_owned()));

    // Once the machine upgrades, its prune deletes what the older build kept.
    crate::runners::prune(&fixture.db, usize::MAX).unwrap();
    assert_eq!(fixture.count("SELECT count(*) FROM inbox"), 0);
}

#[test]
fn an_alive_message_without_features_reads_as_no_features() {
    let mut fixture = Fixture::new();
    fixture.read(&alive("a", 0, json!({ "features": ["wants"] })));
    assert_eq!(fixture.listed("a")["features"], json!(["wants"]));

    fixture.read(&alive("a", 60, json!({ "jam": false })));

    assert_eq!(fixture.listed("a")["features"], json!([]));
    assert_eq!(fixture.count("SELECT count(*) FROM runner_features"), 0);
}

#[test]
fn a_want_takes_the_logs_time_as_an_alive_message_does() {
    let message = want("a", 0);

    assert_eq!(
        crate::runners::clocked(message.clone(), Some(at(3600))).time,
        at(3600)
    );
    assert_eq!(crate::runners::clocked(message, None).time, at(0));
}

#[test]
fn runners_counts_ages_from_now_while_the_local_daemon_is_stopped() {
    let mut fixture = Fixture::new();
    fixture.read(&want("a", 0));
    fixture.read(&alive("b", 60, json!({})));
    let stopped = Here {
        runner: Some("b"),
        daemon: false,
        now: at(600),
    };

    let row = fixture.listed_on("a", &stopped);

    assert_eq!(row["room"], false);
    assert_eq!(row["want"]["age_seconds"], 600);
    assert_eq!(fixture.listed_on("b", &stopped)["alive_age_seconds"], 540);
}

#[test]
fn runners_shows_the_room_as_unknown_on_a_view_only_machine_and_in_a_factory_of_one_runner() {
    let mut fixture = Fixture::new();
    fixture.read(&want("a", 0));
    let laptop = Here {
        runner: Some("laptop"),
        daemon: true,
        now: at(0),
    };

    let listed = listing(&fixture.db, &fixture.factory, &laptop).unwrap();
    assert_eq!(listed["unknown"], "a view-only machine keeps no wants");
    assert_eq!(listed["runners"][0]["room"], Value::Null);
    assert_eq!(listed["runners"][0]["want"], Value::Null);

    std::fs::remove_file(fixture.dir.join("factory/runners/a.toml")).unwrap();
    fixture.factory = priory_factory::factory::load(&fixture.dir.join("factory")).0;
    let listed = listing(&fixture.db, &fixture.factory, &laptop).unwrap();
    assert_eq!(listed["unknown"], "a factory of one runner sends no wants");
    assert_eq!(listed["runners"][0]["room"], Value::Null);
}

#[test]
fn runners_counts_ages_from_now_while_the_daemon_runs_cut_off_from_the_log() {
    let mut fixture = Fixture::new();
    fixture.read(&want("a", 0));
    fixture.read(&alive("b", 60, json!({})));
    fixture
        .db
        .execute(
            "INSERT INTO log_link (id, since, error) VALUES (1, '2026-12-22T10:01:00Z', 'down')",
            [],
        )
        .unwrap();
    let cut = Here {
        runner: Some("b"),
        daemon: true,
        now: at(8 * 3600),
    };

    let row = fixture.listed_on("a", &cut);

    assert_eq!(row["room"], false);
    assert_eq!(row["want"]["age_seconds"], 8 * 3600);
    assert_eq!(
        fixture.listed_on("b", &cut)["alive_age_seconds"],
        8 * 3600 - 60
    );
}
