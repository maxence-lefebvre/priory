use super::*;
use rusqlite::OptionalExtension;

/// Queues the fake's API errors, one per turn: an empty line is a turn with none.
fn errors(setup: &Setup, lines: &[&str]) {
    fs::write(setup.dir.join("fake/api-errors"), lines.join("\n") + "\n").unwrap();
}

/// Waits for the carry-on prompt after the task's `count`th error in a row to be scheduled, brings
/// it forward to now, and returns how many seconds after the error it was due.
fn retry_now(setup: &Setup, count: i64) -> i64 {
    let due = scheduled(setup, count);
    forward(setup);
    due
}

/// Waits until the carry-on prompt after the task's `count`th error in a row is scheduled, and
/// returns in how many seconds it is due.
fn scheduled(setup: &Setup, count: i64) -> i64 {
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let due: Option<i64> = db
            .query_row(
                "SELECT unixepoch(retry_at) - unixepoch('now') FROM api_errors
                 WHERE retry_at IS NOT NULL AND count = ?1",
                [count],
                |row| row.get(0),
            )
            .optional()
            .unwrap();
        if let Some(due) = due {
            return due;
        }
        assert!(Instant::now() < deadline, "no retry was scheduled");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Brings the scheduled carry-on prompt forward to now, as the clock passing its wait would.
fn forward(setup: &Setup) {
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.execute(
        "UPDATE api_errors SET retry_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')",
        [],
    )
    .unwrap();
}

/// The prompts typed into the fake that tell it an API error cut its response.
fn carried_on(setup: &Setup) -> Vec<String> {
    setup
        .typed()
        .into_iter()
        .filter(|text| text.starts_with("Priory: an API error ("))
        .collect()
}

fn started(name: &str, lines: &[&str]) -> Setup {
    let mut setup = Setup::new(name);
    errors(&setup, lines);
    setup.calls(&[result("passed")]);
    setup.publish(&requested(42));
    setup.start();
    setup
}

fn done(setup: &Setup) {
    until_state(setup, "done");
}

fn until_state(setup: &Setup, state: &str) -> Vec<Vec<String>> {
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == state)
    })
}

#[test]
fn a_cut_turn_carries_on_after_a_wait_with_one_prompt() {
    let setup = started("api-cut", &["server_error"]);

    let due = retry_now(&setup, 1);

    assert!((25..=30).contains(&due), "{due}");
    done(&setup);
    let carried = carried_on(&setup);
    assert_eq!(carried.len(), 1, "{:?}", setup.typed());
    assert!(
        carried[0].starts_with(
            "Priory: an API error (server_error) cut your last response, so it may be incomplete."
        ),
        "{carried:?}"
    );
}

#[test]
fn a_turn_cut_again_and_again_waits_longer_each_time_then_blocks() {
    let setup = started("api-cut-again", &["unknown"; 4]);

    let waits: Vec<i64> = (1..=3).map(|count| retry_now(&setup, count)).collect();

    let tasks = until_state(&setup, "blocked");
    assert!(
        tasks[0][7].starts_with("an API error (unknown) cut run 1 4 times in a row."),
        "{tasks:?}"
    );
    assert!(
        waits[0] <= 30 && waits[1] > 100 && waits[2] > 400,
        "{waits:?}"
    );
    assert_eq!(carried_on(&setup).len(), 3);
    setup.gone("priory-1");
}

#[test]
fn a_say_that_waited_for_the_turn_goes_in_the_carry_on_prompt_once() {
    let mut setup = Setup::new("api-say");
    errors(&setup, &["server_error"]);
    setup.calls(&[result("passed")]);
    setup.hold("hold-call");
    setup.publish(&requested(42));
    setup.start();
    setup.written("fake/submitted");
    assert!(
        setup
            .priory(&["say", "1", "Keep the old API."])
            .status
            .success()
    );

    setup.release("hold-call");

    done(&setup);
    let carried = carried_on(&setup);
    assert_eq!(carried.len(), 1, "{:?}", setup.typed());
    assert!(
        carried[0].contains("\nA person says: Keep the old API."),
        "{carried:?}"
    );
    let said = setup
        .typed()
        .iter()
        .filter(|text| text.contains("Keep the old API."))
        .count();
    assert_eq!(said, 1, "{:?}", setup.typed());
}

#[test]
fn a_daemon_restart_between_the_error_and_its_retry_types_the_retry_once() {
    let mut setup = started("api-restart", &["server_error"]);
    scheduled(&setup, 1);
    setup.crash();
    forward(&setup);

    setup.start();

    done(&setup);
    assert_eq!(carried_on(&setup).len(), 1, "{:?}", setup.typed());
}

#[test]
fn an_agent_that_prints_the_error_s_words_or_a_subagent_s_error_ends_no_turn() {
    for (name, line) in [
        ("api-print", "print:server_error"),
        ("api-sub", "sub:server_error"),
    ] {
        let setup = started(name, &[line]);

        done(&setup);

        assert!(carried_on(&setup).is_empty(), "{line}: {:?}", setup.typed());
        assert_eq!(setup.typed().len(), 1, "{line}: {:?}", setup.typed());
    }
}

#[test]
fn a_login_that_ended_blocks_the_task_with_its_cause() {
    let setup = started("api-login", &["authentication_failed"]);

    let tasks = until_state(&setup, "blocked");

    assert!(
        tasks[0][7].starts_with(
            "run 1 stopped on an API error: Claude's login ended or was refused (authentication_failed). Log in again on the runner, then resume the task"
        ),
        "{tasks:?}"
    );
    assert!(carried_on(&setup).is_empty());
    setup.gone("priory-1");
}

#[test]
fn a_usage_limit_ends_the_run_and_its_task_waits_for_the_usage_cap() {
    let mut setup = Setup::new("api-limit");
    fs::write(
        setup.dir.join("factory/factory.toml"),
        "name = \"demo\"\n\n[caps.usage.seven_day]\nceiling = 40\n",
    )
    .unwrap();
    let home = setup.dir.join("home");
    let snapshot = home.join(".cache/over9k/usage/claude.json");
    fs::create_dir_all(snapshot.parent().unwrap()).unwrap();
    let plan = |used: u32| {
        let now = jiff::Timestamp::now().as_second();
        format!(
            r#"{{"at": {now}, "seven_day": {{"used_percentage": {used}, "resets_at": {}}}}}"#,
            now + 3600
        )
    };
    fs::write(&snapshot, plan(10)).unwrap();
    errors(&setup, &["rate_limit"]);
    setup.calls(&[result("passed")]);
    setup.hold("hold-call");
    setup.publish(&requested(42));
    setup.start_with(
        Path::new(env!("CARGO_BIN_EXE_priory")),
        &[("HOME", home.to_str().unwrap())],
    );
    setup.written("fake/submitted");
    fs::write(&snapshot, plan(41)).unwrap();

    setup.release("hold-call");

    let tasks = setup.until("tasks", |rows| {
        rows.first()
            .is_some_and(|row| row[7].starts_with("waits: usage cap"))
    });
    assert_eq!(tasks[0][4], "ready", "{tasks:?}");
    assert_eq!(setup.rows("runs")[0][7], "capped");
    fs::write(&snapshot, plan(10)).unwrap();
    done(&setup);
    let carried = carried_on(&setup);
    assert!(
        carried.len() == 1 && carried[0].starts_with("Priory: an API error (rate_limit) cut"),
        "{:?}",
        setup.typed()
    );
}

#[test]
fn an_error_at_an_irreversible_step_blocks_it_rather_than_retrying() {
    let setup = asked_to_open("api-irreversible", APPROVE_THEN_SHIP);
    setup.calls(&[passed_with_evidence()]);
    errors(&setup, &["", "server_error"]);

    let answered = setup.priory(&["answer", "1", "open", "--revision", "1"]);

    assert!(answered.status.success(), "{answered:?}");
    let tasks = until_state(&setup, "blocked");
    assert!(
        tasks[0][7].contains("stopped on an API error (server_error) at irreversible step ship."),
        "{tasks:?}"
    );
    assert!(carried_on(&setup).is_empty());
}

#[test]
fn a_stall_report_names_an_api_error_that_sent_no_hook() {
    let mut setup = Setup::new("api-stall");
    fs::write(
        setup.dir.join("factory/factory.toml"),
        "name = \"demo\"\nstalled = \"2s\"\n",
    )
    .unwrap();
    errors(&setup, &["quiet:server_error"]);
    setup.publish(&requested(42));

    setup.start();

    let deadline = Instant::now() + Duration::from_secs(60);
    let report = loop {
        let found = desk(&setup, &[])
            .into_iter()
            .find(|row| row[1] == "report" && row[5].starts_with("stall: run 1 "));
        if let Some(row) = found {
            break row[5].clone();
        }
        assert!(Instant::now() < deadline, "no stall report");
        std::thread::sleep(Duration::from_millis(200));
    };
    assert!(
        report.contains(
            "; its transcript shows that an API error (server_error) ended its last turn, and Claude Code sent no StopFailure hook for it; its screen ends with: "
        ),
        "{report}"
    );
}
