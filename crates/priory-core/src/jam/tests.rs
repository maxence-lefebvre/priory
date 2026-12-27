use super::*;
use jiff::SignedDuration;

const SINCE: &str = "2026-11-17T08:00:00Z";
const AFTER: Duration = Duration::from_secs(30 * 60);

fn at(minutes: i64) -> Timestamp {
    SINCE.parse::<Timestamp>().unwrap() + SignedDuration::from_mins(minutes)
}

fn short(resource: &'static str, missing: &str) -> Short {
    Short {
        resource,
        missing: missing.to_owned(),
        reason: String::new(),
    }
}

/// Task 3 waits in the queue behind task 7, whose run started at 07:50 and which holds a 10 GB
/// grant since 08:12, and a browser takes pushes.
fn queue() -> Connection {
    let db = crate::state::memory();
    db.execute_batch(
        "INSERT INTO tasks (id, key, workflow, step, state, band, trigger, source)
           VALUES (3, 'cli:head', 'build', 'code', 'queued', 'today', 'cli', 'a'),
                  (4, 'cli:next', 'build', 'code', 'queued', 'today', 'cli', 'b'),
                  (7, 'cli:long', 'build', 'code', 'running', 'later', 'cli', 'c');
         INSERT INTO runs (task, step, agent, tmux, session, started)
           VALUES (7, 'code', 'implementer', 'priory-7', 's7', '2026-11-17T07:50:00Z');
         INSERT INTO grants (bytes, pid, started, task, command, state, granted)
           VALUES (10737418240, 1, 1, 7, 'cargo test', 'held', '2026-11-17T08:12:00Z');
         INSERT INTO push_subscriptions (endpoint, p256dh, auth) VALUES ('https://e', 'k', 'a');",
    )
    .unwrap();
    db
}

/// Records `head` as the queue's head that waits for room, and pins a new jam's start at `SINCE`.
fn waits(db: &Connection, head: Option<(i64, &Short)>) {
    record(db, &Factory::default(), None, head).unwrap();
    db.execute(
        "UPDATE jams SET since = ?1 WHERE ended IS NULL AND alarmed IS NULL",
        [SINCE],
    )
    .unwrap();
}

fn row(db: &Connection, now: Timestamp) -> Option<Value> {
    let home = std::env::temp_dir().join(format!("priory-jam-row-{}", std::process::id()));
    let desk = crate::listing::desk(db, &home, true, now).unwrap();
    desk["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["kind"] == "jam")
        .cloned()
}

fn pushes(db: &Connection) -> i64 {
    db.query_row(
        "SELECT count(*) FROM push_queue WHERE state = 'jam'",
        [],
        |row| row.get(0),
    )
    .unwrap()
}

#[test]
fn a_jam_shows_nothing_before_jam_after_then_one_alarm_that_names_its_holders() {
    let db = queue();
    let memory = short("memory", "6.0 GB");
    waits(&db, Some((3, &memory)));

    alarm(&db, None, AFTER, at(29)).unwrap();
    assert_eq!(row(&db, at(29)), None);
    assert_eq!(pushes(&db), 0);

    alarm(&db, None, AFTER, at(30)).unwrap();
    alarm(&db, None, AFTER, at(31)).unwrap();
    let row = row(&db, at(31)).unwrap();
    let title = "The queue is full: head has waited 31 min for 6.0 GB";
    assert_eq!(
        (&row["priority"], &row["since"], &row["title"], &row["what"]),
        (
            &json!("alarm"),
            &json!(SINCE),
            &json!(title),
            &json!(format!(
                "{title}; held by long: a 10.0 GB grant since 08:12, long: a run that promises \
                 4.0 GB since 07:50"
            ))
        )
    );
    assert_eq!(row["next"], "It starts when a run or a grant ends.");
    assert_eq!(row["turn"]["party"], "room");
    let (push, task) = crate::listing::alarm(&db, "jam", &row["id"], at(31))
        .unwrap()
        .unwrap();
    assert_eq!((push.as_str(), task), (title, Some(3)));
    assert_eq!(pushes(&db), 1, "the push is queued once");
}

#[test]
fn a_jam_keeps_its_start_when_the_head_changes_and_ends_when_no_head_waits() {
    let db = queue();
    waits(&db, Some((3, &short("memory", "6.0 GB"))));
    let first: i64 = db
        .query_row("SELECT id FROM jams", [], |row| row.get(0))
        .unwrap();

    record(
        &db,
        &Factory::default(),
        None,
        Some((4, &short("CPU", "load 0.50"))),
    )
    .unwrap();
    let (id, task, since): (i64, i64, String) = db
        .query_row(
            "SELECT id, task, since FROM jams WHERE ended IS NULL",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    assert_eq!((id, task, since.as_str()), (first, 4, SINCE));

    alarm(&db, None, AFTER, at(30)).unwrap();
    assert!(row(&db, at(30)).is_some());
    record(&db, &Factory::default(), None, None).unwrap();
    assert_eq!(row(&db, at(31)), None, "the jam ends when no head waits");
}

#[test]
fn an_open_stall_hides_the_jam_and_its_push() {
    let db = queue();
    waits(&db, Some((3, &short("disk", "3.0 GB"))));
    db.execute(
        "INSERT INTO stalls (resource, missing, task, since) VALUES ('disk', '3.0 GB', 3, ?1)",
        [SINCE],
    )
    .unwrap();

    alarm(&db, None, AFTER, at(40)).unwrap();
    assert_eq!(row(&db, at(40)), None);
    assert_eq!(pushes(&db), 0);

    crate::stall::record(&db, None).unwrap();
    alarm(&db, None, AFTER, at(41)).unwrap();
    assert_eq!(row(&db, at(41)).unwrap()["priority"], "alarm");
}

#[test]
fn an_acknowledged_jam_stays_a_warning_and_its_push_sends_nothing() {
    let db = queue();
    waits(&db, Some((3, &short("memory", "6.0 GB"))));
    alarm(&db, None, AFTER, at(30)).unwrap();
    db.execute(
        "INSERT INTO acks (kind, item, mark, by, at) SELECT 'jam', CAST(id AS TEXT), since,
           'ana', since FROM jams WHERE ended IS NULL",
        [],
    )
    .unwrap();

    let row = row(&db, at(31)).unwrap();
    assert_eq!(
        (&row["priority"], &row["acknowledged_by"]),
        (&json!("warning"), &json!("ana"))
    );
    let id = row["id"].clone();
    // The push reads the item through the desk's alarms, so an acknowledged jam sends nothing.
    assert_eq!(
        crate::listing::alarm(&db, "jam", &id, at(31)).unwrap(),
        None
    );
}

/// The jam agent tasks.
fn agents(db: &Connection) -> Vec<(i64, String)> {
    let mut statement = db
        .prepare(
            "SELECT tasks.id, inbox.data FROM tasks JOIN inbox ON inbox.task = tasks.id
             WHERE tasks.key = 'priory:jam' AND inbox.type = 'priory.queue.jammed' ORDER BY tasks.id",
        )
        .unwrap();
    statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
}

#[test]
fn a_jam_starts_one_agent_with_its_facts_and_a_new_jam_waits_for_it_to_end() {
    let mut db = queue();
    waits(&db, Some((3, &short("memory", "6.0 GB"))));

    call_agent(&mut db, None, Some("blocker"), "decide", at(20)).unwrap();
    assert!(agents(&db).is_empty(), "no agent before the alarm");

    alarm(&db, None, AFTER, at(30)).unwrap();
    call_agent(&mut db, None, Some("blocker"), "decide", at(302)).unwrap();
    call_agent(&mut db, None, Some("blocker"), "decide", at(303)).unwrap();
    let started = agents(&db);
    assert_eq!(started.len(), 1, "one agent per jam");
    let (agent, data) = &started[0];
    let data: Value = serde_json::from_str(data).unwrap();
    assert_eq!(
        (&data["task"], &data["resource"], &data["waited"]),
        (&json!(3), &json!("memory"), &json!(302 * 60))
    );
    assert_eq!(
        (&data["holders"][1]["holds"], &data["holders"][1]["task"]),
        (&json!("grant"), &json!(7))
    );
    let (band, workflow, trigger): (String, String, String) = db
        .query_row(
            "SELECT band, workflow, trigger FROM tasks WHERE id = ?1",
            [agent],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    assert_eq!(
        (band.as_str(), workflow.as_str(), trigger.as_str()),
        ("blocker", JAM, TRIGGER)
    );

    record(&db, &Factory::default(), None, None).unwrap();
    waits(&db, Some((4, &short("memory", "2.0 GB"))));
    alarm(&db, None, AFTER, at(330)).unwrap();
    call_agent(&mut db, None, Some("blocker"), "decide", at(330)).unwrap();
    assert_eq!(agents(&db).len(), 1, "a new jam waits for the active agent");

    db.execute("UPDATE tasks SET state = 'done' WHERE id = ?1", [agent])
        .unwrap();
    call_agent(&mut db, None, Some("blocker"), "decide", at(331)).unwrap();
    assert_eq!(agents(&db).len(), 2);
}

/// The jams this machine queued for the log, as `(state, key)`.
fn posted(db: &Connection) -> Vec<(String, String)> {
    let mut statement = db
        .prepare(
            "SELECT message ->> '$.data.state', message ->> '$.data.key' FROM sends
             WHERE message ->> '$.type' = ?1 ORDER BY rowid",
        )
        .unwrap();
    statement
        .query_map([JAM_POSTED], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
}

#[test]
fn a_runner_posts_its_jam_when_it_turns_an_alarm_and_when_it_ends_and_keys_its_agent_by_name() {
    let mut db = queue();
    let memory = short("memory", "6.0 GB");
    record(
        &db,
        &Factory::default(),
        Some("desktop"),
        Some((3, &memory)),
    )
    .unwrap();
    db.execute("UPDATE jams SET since = ?1", [SINCE]).unwrap();
    alarm(&db, Some("desktop"), AFTER, at(29)).unwrap();
    assert!(posted(&db).is_empty(), "a jam before jam_after stays here");

    alarm(&db, Some("desktop"), AFTER, at(30)).unwrap();
    alarm(&db, Some("desktop"), AFTER, at(31)).unwrap();
    assert_eq!(posted(&db), [("opened".to_owned(), "cli:head".to_owned())]);
    let holders: Vec<String> = db
        .prepare(
            "SELECT holder.value ->> '$.key' FROM sends, json_each(message, '$.data.holders')
               AS holder WHERE message ->> '$.type' = ?1",
        )
        .unwrap()
        .query_map([JAM_POSTED], |row| row.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(
        holders,
        ["cli:long", "cli:long"],
        "a diocese names them too"
    );

    call_agent(&mut db, Some("desktop"), Some("blocker"), "decide", at(31)).unwrap();
    let keys: Vec<String> = db
        .prepare("SELECT key FROM tasks WHERE trigger = ?1")
        .unwrap()
        .query_map([TRIGGER], |row| row.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(keys, ["priory:jam:desktop"]);

    record(&db, &Factory::default(), Some("desktop"), None).unwrap();
    record(&db, &Factory::default(), Some("desktop"), None).unwrap();
    assert_eq!(
        posted(&db),
        [
            ("opened".to_owned(), "cli:head".to_owned()),
            ("ended".to_owned(), "cli:head".to_owned())
        ]
    );
}

#[test]
fn the_holders_name_the_jam_agents_own_run_that_the_room_counts() {
    let mut db = queue();
    waits(&db, Some((3, &short("memory", "6.0 GB"))));
    alarm(&db, None, AFTER, at(30)).unwrap();
    call_agent(&mut db, None, Some("blocker"), "decide", at(30)).unwrap();
    db.execute(
        "INSERT INTO runs (task, step, agent, tmux, session, started)
         SELECT id, 'decide', 'unjammer', 'priory-j', 'sj', '2026-11-17T08:31:00Z' FROM tasks
         WHERE trigger = ?1",
        [TRIGGER],
    )
    .unwrap();

    record(
        &db,
        &Factory::default(),
        None,
        Some((3, &short("memory", "6.0 GB"))),
    )
    .unwrap();
    let line: String = db
        .query_row("SELECT line FROM jams WHERE ended IS NULL", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert!(
        line.contains(", task 8 (jam agent)'s run promises 4.0 GB since 08:31, "),
        "{line}"
    );
}

/// A runner's posted jam, `minutes` before `at(40)`.
fn jam_posted(state: &str, minutes: i64) -> Message {
    crate::runners::stamped(
        JAM_POSTED,
        json!({
            "runner": "desktop", "state": state, "key": "cli:head", "resource": "memory",
            "missing": "6.0 GB", "line": "task 3 waits for memory, short 6.0 GB", "since": SINCE,
        }),
        &format!("jam/desktop/1/{state}/{minutes}"),
    )
    .time(at(40) - SignedDuration::from_mins(minutes))
}

#[test]
fn a_diocese_shows_and_pushes_a_fresh_jam_of_another_runner_until_it_ends() {
    let mut db = queue();
    let tx = db.transaction().unwrap();
    mirror(&tx, &jam_posted("opened", 1), at(40)).unwrap();
    tx.commit().unwrap();

    // A runner before holders were posted sends none: the jam draws its short title alone.
    let item = row(&db, at(40)).unwrap();
    let title = "The queue on desktop is full: head has waited 40 min for 6.0 GB";
    assert_eq!(
        (&item["priority"], &item["what"], &item["holders"]),
        (&json!("alarm"), &json!(title), &json!([]))
    );
    let (push, _) = crate::listing::alarm(&db, "jam", &item["id"], at(40))
        .unwrap()
        .unwrap();
    assert_eq!(push, title);
    assert_eq!(pushes(&db), 1);
    let row_id: i64 = db
        .query_row("SELECT max(id) FROM push_queue", [], |row| row.get(0))
        .unwrap();
    let id = item["id"].as_i64().unwrap();
    assert_eq!(pushed(&db, id, row_id).unwrap(), Some(false));

    // The diocese's own queue has no head that waits: its own record leaves the mirror open.
    record(&db, &Factory::default(), None, None).unwrap();
    assert!(row(&db, at(40)).is_some());

    let tx = db.transaction().unwrap();
    mirror(&tx, &jam_posted("ended", 0), at(40)).unwrap();
    tx.commit().unwrap();
    assert_eq!(row(&db, at(40)), None);
}

#[test]
fn a_jam_lists_its_holders_largest_first_and_folds_the_small_runs_into_one() {
    let run = |key: &str, gb: f64, since: &str| {
        json!({ "holds": "run", "task": 9, "key": key, "title": null, "bytes": (gb * GB) as u64,
                "memory": format!("{gb:.1} GB"), "since": since, "marked": false, "is": null })
    };
    let mut holders: Vec<Value> = (0..7)
        .map(|at| run(&format!("linear:ENG-{at}"), 0.5, "2026-11-17T07:00:00Z"))
        .collect();
    holders.push(run("linear:ENG-20", 2.0, "2026-11-17T07:10:00Z"));
    holders.push(
        json!({ "holds": "grant", "task": 21, "key": "linear:ENG-21",
        "title": "Fix the login", "bytes": 10 * (1u64 << 30), "memory": "10.0 GB",
        "since": "2026-11-17T08:12:00Z" }),
    );
    holders.push(json!({ "holds": "grant", "task": null, "bytes": 1u64 << 30,
        "memory": "1.0 GB", "since": "2026-11-17T08:20:00Z" }));
    let mut message = jam_posted("opened", 1);
    message.data["key"] = json!("linear:ENG-12");
    message.data["title"] = json!("Speed up the build");
    message.data["holders"] = json!(holders);
    let mut db = queue();
    let tx = db.transaction().unwrap();
    mirror(&tx, &message, at(40)).unwrap();
    tx.commit().unwrap();

    let item = row(&db, at(40)).unwrap();
    assert_eq!(
        item["what"],
        "The queue on desktop is full: ENG-12 has waited 40 min for 6.0 GB; held by ENG-21 Fix \
         the login: a 10.0 GB grant since 08:12, 7 runs promise 3.5 GB, ENG-20: a run that \
         promises 2.0 GB since 07:10, a person: a 1.0 GB grant since 08:20"
    );
    let names: Vec<&str> = item["holders"]
        .as_array()
        .unwrap()
        .iter()
        .map(|holder| holder["name"].as_str().unwrap_or("folded"))
        .collect();
    assert_eq!(names, ["ENG-21", "folded", "ENG-20", "a person"]);
    assert_eq!(
        (&item["runner"], &item["head"]),
        (
            &json!("desktop"),
            &json!({ "name": "ENG-12", "key": "linear:ENG-12", "title": "Speed up the build" })
        )
    );
}

#[test]
fn a_diocese_keeps_a_backlog_jam_older_than_the_heartbeat_gap_unpushed() {
    let mut db = queue();
    let tx = db.transaction().unwrap();
    mirror(&tx, &jam_posted("opened", 60), at(40)).unwrap();
    tx.commit().unwrap();

    assert!(row(&db, at(40)).is_some(), "the desk shows it");
    assert_eq!(pushes(&db), 0, "its runner pushed it during the outage");
}

#[test]
#[cfg(target_os = "linux")]
fn a_jam_tool_call_moves_only_from_the_jam_agents_own_pane() {
    use priory_runtime::peer::{self, Peer};
    let mut db = queue();
    db.execute_batch(
        "INSERT INTO tasks (id, key, workflow, step, state, trigger, source)
           VALUES (9, 'priory:jam', 'jam', 'unjam', 'running', 'priory/jam', 'j');
         INSERT INTO runs (task, step, tmux, session) VALUES (9, 'unjam', 'priory-9', 'jam');",
    )
    .unwrap();
    let call = crate::tools::Call {
        tool: "queue_move".to_owned(),
        session: "jam".to_owned(),
        arguments: serde_json::json!({ "task": 4, "top": true, "why": "It is small." }),
    };
    let notes = |db: &Connection| -> i64 {
        db.query_row("SELECT count(*) FROM inbox", [], |row| row.get(0))
            .unwrap()
    };
    let (mut worker, mut agent) = (crate::panes::pane("s7"), crate::panes::pane("jam"));
    // This test process stands in for the tmux server, so each child is a run's pane.
    let sent = |db: &mut Connection, pid: u32| {
        peer::with_server(std::process::id(), || {
            tools::queue_move(db, &call, Peer::Process(pid), None, at(0)).unwrap()
        })
    };

    let spoofed = sent(&mut db, worker.id());
    let from_outside = tools::queue_move(
        &mut db,
        &call,
        Peer::Process(std::process::id()),
        None,
        at(0),
    )
    .unwrap();
    let before = notes(&db);
    let moved = sent(&mut db, agent.id());

    for child in [&mut worker, &mut agent] {
        child.kill().unwrap();
        child.wait().unwrap();
    }
    assert_eq!(
        spoofed,
        Err(
            "queue_move: the process that sent it is not session jam's run (it runs in another \
             run's pane). Priory changed nothing."
                .to_owned()
        )
    );
    assert!(from_outside.is_err(), "{from_outside:?}");
    assert_eq!(before, 0, "a refused call posted a note");
    assert_eq!(
        moved,
        Ok("task 4 moved to the top; a person gets a note".to_owned())
    );
    assert_eq!(notes(&db), 1);
}

/// A factory whose runners are `runners`, loaded from a new folder.
fn with_runners(runners: &[&str]) -> Factory {
    let dir = std::env::temp_dir().join(format!("priory-jam-runners-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(dir.join("runners")).unwrap();
    std::fs::write(dir.join("factory.toml"), "name = \"jams\"\n").unwrap();
    for runner in runners {
        let file = dir.join(format!("runners/{runner}.toml"));
        std::fs::write(file, "platform = { os = \"linux\" }\n").unwrap();
    }
    let factory = priory_factory::factory::load(&dir).0;
    let _ = std::fs::remove_dir_all(&dir);
    factory
}

/// A diocese that keeps runner desktop's opened jam, posted a minute before `at(40)`.
fn kept() -> Connection {
    let mut db = queue();
    let tx = db.transaction().unwrap();
    mirror(&tx, &jam_posted("opened", 1), at(40)).unwrap();
    tx.commit().unwrap();
    db
}

/// Reads runner desktop's alive message `data` at `time` on a view-only machine.
fn alive(db: &mut Connection, factory: &Factory, data: Value, time: Timestamp) {
    let trace = crate::trace::Trace {
        factory,
        revision: None,
        machine: None,
        runner: None,
        usage: |_, _| None,
    };
    let tx = db.transaction().unwrap();
    let message = Message::new(priory_intake::intake::RUNNER_ALIVE, data).time(time);
    crate::runners::handle(&tx, &message, "diocese", &trace, None).unwrap();
    tx.commit().unwrap();
}

#[test]
fn a_diocese_ends_a_kept_jam_only_when_its_runners_alive_says_it_has_none() {
    let factory = with_runners(&["desktop"]);
    let mut db = kept();

    alive(&mut db, &factory, json!({ "runner": "desktop" }), at(40));
    assert!(row(&db, at(40)).is_some(), "an older runner says nothing");
    alive(
        &mut db,
        &factory,
        json!({ "runner": "desktop", "jam": true }),
        at(40),
    );
    assert!(row(&db, at(40)).is_some(), "the runner is still jammed");
    alive(
        &mut db,
        &factory,
        json!({ "runner": "desktop", "jam": false }),
        at(41),
    );
    assert_eq!(row(&db, at(41)), None);
}

#[test]
fn a_diocese_ends_a_kept_jam_whose_runner_is_retired_or_lost() {
    let db = kept();
    forget_gone(&db, &with_runners(&["laptop"]), at(40)).unwrap();
    assert_eq!(row(&db, at(40)), None, "a retired runner's jam stays");

    let factory = with_runners(&["desktop"]);
    let mut db = kept();
    alive(&mut db, &factory, json!({ "runner": "desktop" }), at(40));
    forget_gone(&db, &factory, at(69)).unwrap();
    assert!(row(&db, at(69)).is_some(), "the runner's lease still runs");
    forget_gone(&db, &factory, at(70)).unwrap();
    assert_eq!(row(&db, at(70)), None, "a lost runner's jam stays");
}

#[test]
fn a_runners_alive_says_it_is_jammed_only_while_its_jam_is_an_alarm() {
    let factory = with_runners(&["desktop"]);
    let mut db = queue();
    let said = |db: &mut Connection, minute: i64| -> Value {
        crate::runners::tick(db, "desktop", &factory, at(minute), &mut None).unwrap();
        let sent: String = db
            .query_row(
                "SELECT message FROM sends WHERE message LIKE '%runner.alive%'
                 ORDER BY id DESC LIMIT 1",
                [],
                |row| row.get(0),
            )
            .unwrap();
        serde_json::from_str::<Value>(&sent).unwrap()["data"]["jam"].clone()
    };

    waits(&db, Some((3, &short("memory", "6.0 GB"))));
    assert_eq!(said(&mut db, 1), json!(false), "the jam is no alarm yet");
    alarm(&db, Some("desktop"), AFTER, at(30)).unwrap();
    assert_eq!(said(&mut db, 30), json!(true));
    waits(&db, None);
    assert_eq!(said(&mut db, 31), json!(false));
}
