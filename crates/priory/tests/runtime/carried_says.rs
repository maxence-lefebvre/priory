//! A person's say a task keeps for its first run moves with the task when another runner takes it
//! over (docs/daemon/runners.md#a-say-moves-with-its-task).

use super::*;

const KEY: &str = "github:owner/repo#1";
const SAID: &str = "Read the design note first.";

/// Runner `a` holds task 1 as `waiting`, with no room to start it, and runner `b` shares its log.
fn waiting(test: &str) -> (Setup, Setup) {
    let mut a = runner(test, "a", None);
    let b = runner(test, "b", Some(&a));
    a.publish(&requested(1));
    a.memory(0);
    a.start_with(exe(), &[("PRIORY_NOW", T0)]);
    logged(
        &a,
        "priory.task.held",
        json!({ "key": KEY, "runner": "a", "hold": "waiting" }),
    );
    (a, b)
}

fn exe() -> &'static Path {
    Path::new(env!("CARGO_BIN_EXE_priory"))
}

/// Says `SAID` to `a`'s task 1, then waits for `a` to put it on the log. Returns the say's id.
fn kept_on_a(a: &Setup) -> String {
    let said = a.priory(&["say", "1", SAID]);
    let out = String::from_utf8_lossy(&said.stdout);
    let prompt = out
        .strip_prefix("task 1 has not started: its first run reads it (prompt ")
        .and_then(|rest| rest.split(';').next())
        .unwrap_or_else(|| panic!("{said:?}"));
    let id = on_the_log(a);
    assert_eq!(id, format!("a:{prompt}"));
    id
}

/// Waits until `setup`'s log holds a held message of task 1 that carries `SAID`, and returns its id.
fn on_the_log(setup: &Setup) -> String {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let messages = setup
            .bus()
            .messages(&herdr_bus::MessageQuery {
                output: Some(OUTPUT.into()),
                limit: 1000,
                ..herdr_bus::MessageQuery::default()
            })
            .unwrap();
        let id = messages
            .iter()
            .filter(|stored| stored.message.kind == "priory.task.held")
            .flat_map(|stored| {
                stored.message.data["says"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default()
            })
            .find(|say| say["said"] == SAID)
            .and_then(|say| say["id"].as_str().map(str::to_owned));
        if let Some(id) = id {
            return id;
        }
        assert!(Instant::now() < deadline, "no held message carries the say");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// `b` takes the task over an hour later, with `memory` GB of room.
fn taken_by_b(b: &mut Setup, memory: u64) {
    b.memory(memory);
    b.start_with(exe(), &[("PRIORY_NOW", AN_HOUR_LATER)]);
    logged(
        b,
        "priory.task.claimed",
        json!({ "key": KEY, "runner": "b", "from": "a" }),
    );
}

/// Each prompt `setup`'s fake `claude` got that holds the say.
fn heard(setup: &Setup) -> usize {
    let said = format!("A person says: {SAID}");
    setup
        .typed()
        .iter()
        .filter(|typed| typed.contains(&said))
        .count()
}

/// The lines of the notes `setup`'s daemon posted for a person.
fn notes(setup: &Setup) -> Vec<String> {
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.prepare(
        "SELECT json_extract(data, '$.line') FROM inbox
         WHERE type = 'priory.report' AND subject = 'notify' ORDER BY seq",
    )
    .unwrap()
    .query_map([], |row| row.get(0))
    .unwrap()
    .collect::<Result<_, _>>()
    .unwrap()
}

/// The trace TLC found for `NoLostSay` in `docs/daemon/claims.tla` before says travelled in
/// `priory.task.held`: now the run that the takeover starts reads the say, and `a`, back, reads it
/// nowhere.
#[test]
fn a_say_kept_for_a_first_run_moves_with_the_task_when_another_runner_takes_it_over() {
    let (mut a, mut b) = waiting("say-takeover");
    kept_on_a(&a);
    a.crash();

    taken_by_b(&mut b, 60);
    b.until_own_tasks(|rows| rows.iter().any(|row| row[4] == "running"));
    b.until("outbox", |_| !b.typed().is_empty());
    assert!(b.typed()[0].contains(&format!("A person says: {SAID}")));

    a.memory(60);
    a.start_with(exe(), &[("PRIORY_NOW", AN_HOUR_LATER)]);
    a.until_own_tasks(|rows| rows.iter().all(|row| row[4] == "dropped"));
    assert!(a.rows("runs").is_empty(), "a never ran task 1");
    assert_eq!(heard(&b), 1);
    assert!(notes(&a).is_empty(), "{:?}", notes(&a));
}

#[test]
fn a_say_sent_over_the_log_to_a_task_that_has_not_started_moves_with_it() {
    let (mut a, mut b) = waiting("say-remote-takeover");
    b.start_with(exe(), &[("PRIORY_NOW", T0)]);
    b.until("tasks", |rows| rows.iter().any(|row| row[1] == KEY));
    let factory = b.dir.join("factory");
    let said = b.priory(&[
        "say",
        "--generation",
        "1",
        factory.to_str().unwrap(),
        KEY,
        SAID,
    ]);
    assert!(said.status.success(), "{said:?}");
    logged(
        &a,
        "priory.task.applied",
        json!({ "key": KEY, "runner": "a", "outcome": "applied" }),
    );
    assert!(on_the_log(&a).starts_with("a:"));
    a.crash();
    b.crash();

    taken_by_b(&mut b, 60);
    b.until("outbox", |_| heard(&b) == 1);
}

#[test]
fn priory_unsay_takes_a_carried_say_back_on_the_runner_that_holds_the_task_now() {
    let (mut a, mut b) = waiting("unsay-takeover");
    let id = kept_on_a(&a);
    a.crash();
    taken_by_b(&mut b, 0);
    b.until_own_tasks(|rows| rows.len() == 1);

    let factory = b.dir.join("factory");
    let unsaid = b.priory(&["unsay", factory.to_str().unwrap(), KEY, &id]);

    assert!(unsaid.status.success(), "{unsaid:?}");
    assert!(
        String::from_utf8_lossy(&unsaid.stdout).ends_with("of task 1 taken back\n"),
        "{unsaid:?}"
    );
    b.memory(60);
    b.until("outbox", |_| !b.typed().is_empty());
    assert_eq!(heard(&b), 0);
}

#[test]
fn a_say_the_log_never_carried_reaches_the_person_as_a_note_once_its_runner_is_back() {
    let (mut a, mut b) = waiting("say-left-behind");
    a.crash();
    // As a say `a` committed just before it stopped, before it could put it on the log.
    let db = rusqlite::Connection::open(a.dir.join("priory.db")).unwrap();
    db.execute_batch(&format!(
        "INSERT INTO outbox (task, text, state) VALUES (1, 'A person says: {SAID}', 'held');
         INSERT INTO says (outbox, said) VALUES (last_insert_rowid(), 'A person says: {SAID}');"
    ))
    .unwrap();
    drop(db);

    taken_by_b(&mut b, 60);
    b.until("outbox", |_| !b.typed().is_empty());
    a.start_with(exe(), &[("PRIORY_NOW", AN_HOUR_LATER)]);
    a.until_own_tasks(|rows| rows.iter().all(|row| row[4] == "dropped"));

    assert_eq!(heard(&b), 0);
    a.until("tasks", |_| !notes(&a).is_empty());
    assert_eq!(
        notes(&a),
        [format!(
            "Your say to task 1 was not sent: runner b took the task over before this runner put the say on the log. You said: {SAID}"
        )]
    );
}

#[test]
fn priory_unsay_takes_back_a_say_kept_for_a_done_task_by_its_late_id() {
    let (a, _b) = waiting("unsay-late");
    // As a say to the task once it is done, before an event names its pull request.
    let db = rusqlite::Connection::open(a.dir.join("priory.db")).unwrap();
    db.execute_batch(&format!(
        "UPDATE tasks SET state = 'done' WHERE id = 1;
         INSERT INTO late_says (task, text, until)
         VALUES (1, 'A person says: {SAID}', '2099-01-01T00:00:00Z');"
    ))
    .unwrap();
    let id = on_the_log(&a);
    assert_eq!(id, "a:late/1");

    let factory = a.dir.join("factory");
    let unsaid = a.priory(&["unsay", factory.to_str().unwrap(), KEY, &id]);

    assert!(unsaid.status.success(), "{unsaid:?}");
    assert!(
        String::from_utf8_lossy(&unsaid.stdout).ends_with("late say 1 of task 1 taken back\n"),
        "{unsaid:?}"
    );
    let ended: Option<String> = db
        .query_row("SELECT ended_as FROM late_says WHERE id = 1", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(ended.as_deref(), Some("refused"));
}
