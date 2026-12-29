use super::*;
use crate::runners::tests::{Pair, Published, TASK_REQUESTED};
use crate::runners::{cleared, flush, tick};
use priory_intake::intake::{
    RUNNER_ALIVE as ALIVE, RUNNER_WANTED as WANTED, TASK_OFFERED as OFFERED,
};
use uuid::Uuid;

/// `minutes` after ten minutes ago: a claim or a consent takes the wall clock's time, as on a
/// runner, so the test's times sit around it.
fn at(minutes: i64) -> Timestamp {
    static START: std::sync::OnceLock<Timestamp> = std::sync::OnceLock::new();
    let start = START.get_or_init(|| {
        let now = Timestamp::now().round(jiff::Unit::Second).unwrap();
        now - jiff::SignedDuration::from_mins(10)
    });
    *start + jiff::SignedDuration::from_mins(minutes)
}

const KEY: &str = "cli:7";
const WAITS: &str = "waits for room: 1 of 4 GB memory free";
const MOVES: &str = "\n[moves]\n";
const RUNNER: &str = "platform = { os = \"linux\" }\n";
const WORKFLOW: &str = "start = \"implement\"\n\n[[steps]]\nid = \"implement\"\ndecides = \"model\"\n\
    agent = \"implementer\"\nprompt = \"Implement.\"\neffect = \"reversible\"\n\
    next = { passed = \"done\", failed = \"stop\" }\n";
const AGENT: &str = "+++\ndescription = \"Implements.\"\nharness = \"claude-code\"\n+++\nWork.\n";
/// A pool that runner `a` alone picks from: its tasks are pinned there.
const POOL: &str = "[[pools]]\nname = \"ideas\"\nrunner = \"a\"\n";
const OFFERS: &[&str] = &["carried-says", "offers"];
const OLD: &[&str] = &["carried-says"];

/// Runners `a` and `b`, whose factory ends with `extra`; `b`'s copy has no workflow `implement`
/// unless `b_runs` is set.
fn pair_with(extra: &str, b_runs: bool) -> Pair {
    let factory = format!("name = \"feedback\"\n{extra}");
    let a = [
        ("factory.toml", factory.as_str()),
        ("runners/b.toml", RUNNER),
        ("keep-busy.toml", POOL),
        ("workflows/implement.toml", WORKFLOW),
        ("agents/implementer/agent.md", AGENT),
    ];
    let b = if b_runs { &a[..] } else { &a[..3] };
    let pair = Pair::split(&a, b);
    for db in &pair.dbs {
        db.execute_batch("INSERT INTO bands (name, rank) VALUES ('now', 0), ('later', 1)")
            .unwrap();
    }
    pair
}

/// A pair with `[moves]` whose runner `a` owns task `cli:7`, which waits for room there.
fn waiting() -> Pair {
    waiting_with(MOVES, true)
}

fn waiting_with(extra: &str, b_runs: bool) -> Pair {
    let mut pair = pair_with(extra, b_runs);
    let data = json!({ "workflow": "implement", "key": KEY, "trigger": "cli", "source": "" });
    pair.publish(Message::new(TASK_REQUESTED, data), 0);
    assert_eq!(pair.keyed(KEY), [1, 0]);
    pair.dbs[0]
        .execute(
            "UPDATE tasks SET state = 'queued', reason = ?1 WHERE key = ?2",
            [WAITS, KEY],
        )
        .unwrap();
    pair
}

/// Both runners' alive messages at `minute`, `b`'s with `features`.
fn alive(pair: &mut Pair, minute: i64, features: &[&str]) {
    for (runner, features) in [("a", OFFERS), ("b", features)] {
        let data = json!({ "runner": runner, "jam": false, "features": features });
        pair.publish(Message::new(ALIVE, data).time(at(minute)), 0);
    }
}

/// Runner `b`'s want at `minute`, with clones of `clones`.
fn want(pair: &mut Pair, minute: i64) -> String {
    let id = Uuid::new_v4().to_string();
    let data = json!({ "runner": "b", "want": id, "room": { "memory_gb": 8.0 }, "full": {},
        "clones": [] });
    pair.publish(Message::new(WANTED, data).time(at(minute)), 0);
    id
}

/// What runner `index` queued, taken off its queue.
fn sent(pair: &Pair, index: usize) -> Vec<Message> {
    let published = Published::default();
    flush(&pair.dbs[index], &published).unwrap();
    published.0.into_inner()
}

/// Runner `a`'s pass of moves at `minute`, and the offers it queued.
fn pass(pair: &mut Pair, minute: i64) -> Vec<Message> {
    offer(&mut pair.dbs[0], &pair.factories[0], "a", at(minute)).unwrap();
    let sent = sent(pair, 0);
    assert!(
        sent.iter().all(|message| message.kind == OFFERED),
        "{sent:?}"
    );
    sent
}

/// Both runners read `message`, and neither sends what that queued.
fn read(pair: &mut Pair, message: &Message) {
    pair.log.push(message.clone());
    for (db, (factory, runner)) in pair
        .dbs
        .iter_mut()
        .zip(pair.factories.iter().zip(["a", "b"]))
    {
        let trace = Trace {
            factory,
            revision: None,
            machine: None,
            runner: Some(runner.to_owned()),
            usage: |_, _| None,
        };
        crate::state::handle(db, message, &trace, None).unwrap();
    }
}

/// Alive messages, then a want of `b` at 10 minutes, and `a`'s offer of the task to it.
fn offered_at_ten(pair: &mut Pair) -> Message {
    alive(pair, 0, OFFERS);
    assert!(pass(pair, 0).is_empty());
    alive(pair, 10, OFFERS);
    let want = want(pair, 10);
    let mut offers = pass(pair, 10);
    assert_eq!(offers.len(), 1);
    let offer = offers.remove(0);
    assert_eq!(offer.data["to"], "b");
    assert_eq!(offer.data["want"], want.as_str());
    assert_eq!(offer.data["waited"], 600);
    assert_eq!(offer.data["reason"], "1 of 4 GB memory free");
    offer
}

fn task(db: &Connection) -> (i64, String, Option<String>) {
    db.query_row(
        "SELECT id, state, reason FROM tasks WHERE key = ?1 ORDER BY id DESC LIMIT 1",
        [KEY],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )
    .unwrap()
}

fn owners(pair: &Pair) -> [(String, String); 2] {
    pair.dbs.each_ref().map(|db| {
        db.query_row(
            "SELECT runner, hold FROM claims WHERE key = ?1",
            [KEY],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap()
    })
}

fn open_offers(db: &Connection) -> i64 {
    db.query_row("SELECT count(*) FROM task_offers", [], |row| row.get(0))
        .unwrap()
}

/// Whether runner `a` queued its consent to a move.
fn consented(pair: &Pair) -> bool {
    sent(pair, 0)
        .iter()
        .any(|message| message.kind == HELD && message.data["outcome"] == MOVED)
}

fn generation(db: &Connection) -> i64 {
    db.query_row(
        "SELECT generation FROM tasks WHERE key = ?1",
        [KEY],
        |row| row.get(0),
    )
    .unwrap()
}

#[test]
fn a_task_that_waited_ten_minutes_for_room_moves_once_and_starts_on_the_runner_with_room() {
    let mut pair = waiting();
    alive(&mut pair, 0, OFFERS);
    assert!(pass(&mut pair, 0).is_empty());
    alive(&mut pair, 9, OFFERS);
    want(&mut pair, 9);
    assert!(
        pass(&mut pair, 9).is_empty(),
        "9 minutes is under offer_after"
    );

    let offer = offered_at_ten(&mut pair);
    pair.publish(offer, 1);

    assert_eq!(pair.keyed(KEY), [1, 1]);
    let (_, state, reason) = task(&pair.dbs[0]);
    assert_eq!(state, "dropped");
    assert_eq!(
        reason.as_deref(),
        Some("moved to runner b: no room on a for 10 minutes")
    );
    let owner = ("b".to_owned(), "waiting".to_owned());
    assert_eq!(owners(&pair), [owner.clone(), owner]);
    let (moved, state, _) = task(&pair.dbs[1]);
    assert!(["queued", "ready"].contains(&state.as_str()), "{state}");
    assert_eq!(
        of_task(&pair.dbs[1], moved).unwrap().as_deref(),
        Some("moved from runner a: no room there for 10 minutes")
    );
    assert_eq!(
        desk_lines(&pair.dbs[0]).unwrap(),
        ["moved cli:7 to b after 10 minutes waiting for room on a"]
    );

    // `b` starts it once it reads back its `kept`.
    let mut said = None;
    let mut starts = Vec::new();
    for _ in 0..3 {
        starts.push(cleared(&mut pair.dbs[1], "b", moved).unwrap());
        tick(&mut pair.dbs[1], "b", &pair.factories[1], at(11), &mut said).unwrap();
        for message in sent(&pair, 1) {
            pair.publish(message, 1);
        }
    }
    assert_eq!(starts.last(), Some(&Some(true)), "{starts:?}");
    assert_eq!(task(&pair.dbs[0]).1, "dropped");

    // The task moved once: `a` owns no copy of it to offer again.
    alive(&mut pair, 20, OFFERS);
    want(&mut pair, 20);
    assert!(pass(&mut pair, 20).is_empty());
    assert_eq!(pair.keyed(KEY), [1, 1]);
}

#[test]
fn a_kept_the_owner_says_before_the_claim_keeps_the_task() {
    let mut pair = waiting();
    let offer = offered_at_ten(&mut pair);
    read(&mut pair, &offer);
    let claims = sent(&pair, 1);
    assert_eq!(claims.len(), 1);
    assert_eq!(claims[0].data["offer"], offer.id.to_string());

    let data = json!({ "key": KEY, "runner": "a", "hold": "kept",
        "generation": generation(&pair.dbs[0]), "spec": null });
    read(
        &mut pair,
        &Message::new(HELD, data).subject(KEY).time(at(10)),
    );
    read(&mut pair, &claims[0]);

    assert!(!consented(&pair));
    assert_eq!(pair.keyed(KEY), [1, 0]);
    assert_eq!(task(&pair.dbs[0]).1, "queued");
    assert_eq!(owners(&pair).map(|(runner, _)| runner), ["a", "a"]);
}

#[test]
fn the_runner_with_room_creates_no_task_before_it_reads_the_owners_consent() {
    let mut pair = waiting();
    let offer = offered_at_ten(&mut pair);
    read(&mut pair, &offer);
    for claim in sent(&pair, 1) {
        read(&mut pair, &claim);
    }

    assert_eq!(pair.keyed(KEY), [1, 0]);
    assert_eq!(owners(&pair).map(|(runner, _)| runner), ["a", "a"]);

    let consent = sent(&pair, 0);
    assert_eq!(consent.len(), 1);
    assert_eq!(consent[0].data["to"], "b");
    pair.publish(consent[0].clone(), 0);
    // A copy of the consent delivered twice moves nothing more.
    read(&mut pair, &consent[0]);
    assert_eq!(pair.keyed(KEY), [1, 1]);
    assert_eq!(owners(&pair).map(|(runner, _)| runner), ["b", "b"]);
}

#[test]
fn a_hold_of_the_owner_voids_its_offer_and_a_new_request_does_not() {
    let mut pair = waiting();
    let offer = offered_at_ten(&mut pair);
    read(&mut pair, &offer);
    let claims = sent(&pair, 1);

    let request = json!({ "workflow": "implement", "key": KEY, "trigger": "cli", "source": "" });
    read(
        &mut pair,
        &Message::new(TASK_REQUESTED, request).time(at(10)),
    );
    assert_eq!(pair.dbs.each_ref().map(open_offers), [1, 1]);

    let data = json!({ "key": KEY, "runner": "a", "hold": "waiting",
        "generation": generation(&pair.dbs[0]), "spec": [{ "reason": "a person holds it" }] });
    read(
        &mut pair,
        &Message::new(HELD, data).subject(KEY).time(at(10)),
    );
    assert_eq!(pair.dbs.each_ref().map(open_offers), [0, 0]);

    read(&mut pair, &claims[0]);
    assert!(!consented(&pair));
    assert_eq!(pair.keyed(KEY), [1, 0]);
}

#[test]
fn a_runner_that_cannot_run_the_task_declines_it_for_an_hour() {
    let mut pair = waiting_with(MOVES, false);
    let offer = offered_at_ten(&mut pair);
    pair.publish(offer, 1);

    let reason: String = pair.dbs[0]
        .query_row(
            "SELECT reason FROM offer_declines WHERE key = ?1 AND runner = 'b'",
            [KEY],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(reason, "runner b has no workflow implement");
    assert_eq!(pair.keyed(KEY), [1, 0]);
    assert_eq!(task(&pair.dbs[0]).1, "queued");

    alive(&mut pair, 40, OFFERS);
    want(&mut pair, 40);
    assert!(pass(&mut pair, 40).is_empty());
    alive(&mut pair, 71, OFFERS);
    want(&mut pair, 71);
    assert_eq!(pass(&mut pair, 71).len(), 1);
}

#[test]
fn a_live_runner_of_an_older_release_holds_moves_off_until_its_lease_ends() {
    let mut pair = waiting();
    alive(&mut pair, 0, OLD);
    pass(&mut pair, 0);
    alive(&mut pair, 10, OLD);
    want(&mut pair, 10);

    assert!(pass(&mut pair, 10).is_empty());
    assert_eq!(
        off_lines(&pair.dbs[0]).unwrap(),
        ["moves are off: runner b runs a build without offers"]
    );

    let data = json!({ "runner": "a", "jam": false, "features": OFFERS });
    pair.publish(Message::new(ALIVE, data).time(at(45)), 0);
    pass(&mut pair, 45);
    assert!(off_lines(&pair.dbs[0]).unwrap().is_empty());
}

#[test]
fn a_given_started_lead_or_pinned_task_stays_on_its_runner() {
    let cases = [
        "UPDATE inbox SET data = json_set(data, '$.given', json('true'))
           WHERE seq = (SELECT won FROM claims WHERE key = 'cli:7')",
        "INSERT INTO runs (task, step, tmux, session, started, ended)
           SELECT id, 'implement', 't', 's', '2026-11-21T09:00:00Z',
             '2026-11-21T09:30:00Z' FROM tasks WHERE key = 'cli:7'",
        "UPDATE tasks SET trigger = 'priory/lead'",
        "UPDATE tasks SET labels = '{\"pool\":\"ideas\"}'",
    ];
    for case in cases {
        let mut pair = waiting_with(MOVES, true);
        pair.dbs[0].execute_batch(case).unwrap();
        alive(&mut pair, 0, OFFERS);
        pass(&mut pair, 0);
        alive(&mut pair, 10, OFFERS);
        want(&mut pair, 10);
        assert!(pass(&mut pair, 10).is_empty(), "{case}");
    }
}

#[test]
fn the_moved_task_keeps_its_band_place_age_and_says() {
    let mut pair = waiting();
    let queued = "2026-11-21T09:00:00Z";
    pair.dbs[0]
        .execute_batch(&format!(
            "UPDATE tasks SET band = 'later', position = 1, changed = '{queued}';
             INSERT INTO outbox (task, text, state)
               SELECT id, 'A person says: Read the design note first.', 'held' FROM tasks;
             INSERT INTO says (outbox, said) SELECT id, text FROM outbox;
             INSERT INTO say_speakers (outbox, task) SELECT id, NULL FROM outbox;"
        ))
        .unwrap();
    // A task `b` queued after this one entered `a`'s queue.
    pair.dbs[1]
        .execute_batch(
            "INSERT INTO tasks (key, workflow, step, state, band, lane, lane_derived, trigger,
               source, entered, changed)
             VALUES ('cli:8', 'implement', 'implement', 'queued', 'later', 'cli', 0, 'cli', 'x',
               '2026-11-21T09:30:00Z', '2026-11-21T09:30:00Z')",
        )
        .unwrap();
    let offer = offered_at_ten(&mut pair);
    assert_eq!(offer.data["band"], "later");
    assert_eq!(offer.data["placed"], true);
    pair.publish(offer, 1);

    let (band, position, slot, changed): (String, Option<i64>, Option<i64>, String) = pair.dbs[1]
        .query_row(
            "SELECT band, position, slot, changed FROM tasks WHERE key = ?1",
            [KEY],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .unwrap();
    assert_eq!((band.as_str(), position), ("later", Some(1)));
    assert_eq!(slot, None, "a placed task needs no slot");
    assert_eq!(changed, queued);
    let says: Vec<String> = pair.dbs[1]
        .prepare(
            "SELECT outbox.text FROM outbox JOIN tasks ON tasks.id = outbox.task
             WHERE tasks.key = ?1 AND outbox.state = 'held'",
        )
        .unwrap()
        .query_map([KEY], |row| row.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(says.len(), 1, "{says:?}");
    assert!(says[0].contains("Read the design note first."), "{says:?}");
}

#[test]
fn a_moved_task_no_person_placed_starts_before_the_tasks_that_queued_after_it() {
    let mut pair = waiting();
    pair.dbs[0]
        .execute(
            "UPDATE tasks SET band = 'now', changed = '2026-11-21T09:00:00Z'",
            [],
        )
        .unwrap();
    pair.dbs[1]
        .execute_batch(
            "INSERT INTO tasks (id, key, workflow, step, state, band, lane, lane_derived, trigger,
               source, entered, changed)
             VALUES (40, 'cli:8', 'implement', 'implement', 'queued', 'now', 'cli', 0, 'cli', 'x',
               '2026-11-21T09:30:00Z', '2026-11-21T09:30:00Z')",
        )
        .unwrap();
    let offer = offered_at_ten(&mut pair);
    pair.publish(offer, 1);

    let slot: Option<i64> = pair.dbs[1]
        .query_row("SELECT slot FROM tasks WHERE key = ?1", [KEY], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(slot, Some(39));
}

#[test]
fn without_moves_a_runner_offers_nothing_and_says_no_new_feature() {
    let mut pair = waiting_with("", true);
    alive(&mut pair, 0, OFFERS);
    assert!(pass(&mut pair, 0).is_empty());
    alive(&mut pair, 10, OFFERS);
    want(&mut pair, 10);
    assert!(pass(&mut pair, 10).is_empty());
    let waits: i64 = pair.dbs[0]
        .query_row("SELECT count(*) FROM room_waits", [], |row| row.get(0))
        .unwrap();
    assert_eq!(waits, 0);

    tick(&mut pair.dbs[0], "a", &pair.factories[0], at(11), &mut None).unwrap();
    let alive = sent(&pair, 0)
        .into_iter()
        .find(|message| message.kind == ALIVE)
        .unwrap();
    assert_eq!(alive.data["features"], json!(["carried-says"]));
}

// ---- review probes ----

/// Runner `index` alone reads `message`.
fn read_on(pair: &mut Pair, index: usize, message: &Message) {
    let trace = Trace {
        factory: &pair.factories[index],
        revision: None,
        machine: None,
        runner: Some(["a", "b"][index].to_owned()),
        usage: |_, _| None,
    };
    crate::state::handle(&mut pair.dbs[index], message, &trace, None).unwrap();
}

fn say(db: &Connection, words: &str) {
    db.execute_batch(&format!(
        "INSERT INTO outbox (task, text, state)
           SELECT id, 'A person says: {words}', 'held' FROM tasks WHERE key = 'cli:7' AND state = 'queued';
         INSERT INTO says (outbox, said) SELECT id, text FROM outbox
           WHERE id NOT IN (SELECT outbox FROM says);
         INSERT INTO say_speakers (outbox, task) SELECT id, NULL FROM outbox
           WHERE id NOT IN (SELECT outbox FROM say_speakers);"
    ))
    .unwrap();
}

fn active(db: &Connection) -> i64 {
    db.query_row(
        "SELECT count(*) FROM tasks WHERE key = 'cli:7' AND state NOT IN ('done','failed','dropped')",
        [],
        |row| row.get(0),
    )
    .unwrap()
}

fn kept_says(db: &Connection) -> Vec<String> {
    db.prepare("SELECT outbox.text FROM outbox JOIN tasks ON tasks.id = outbox.task WHERE outbox.state = 'held' AND tasks.state NOT IN ('done','failed','dropped')")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
}

/// Every text of every table of `db` that is not the log or the outbox and holds `words`.
fn told(db: &Connection, words: &str) -> Vec<String> {
    let tables: Vec<String> = db
        .prepare("SELECT name FROM sqlite_schema WHERE type = 'table' AND name NOT IN ('inbox','outbox','says','sends','claim_says') AND name NOT LIKE 'sqlite_%' AND name NOT LIKE '%fts%'")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    let mut found = Vec::new();
    for table in tables {
        let Ok(mut statement) = db.prepare(&format!("SELECT * FROM \"{table}\"")) else { continue };
        let columns = statement.column_count();
        let mut rows = statement.query([]).unwrap();
        while let Ok(Some(row)) = rows.next() {
            for at in 0..columns {
                if let Ok(text) = row.get::<_, String>(at)
                    && text.contains(words)
                {
                    found.push(format!("{table}: {text}"));
                }
            }
        }
    }
    found
}

/// A tick of `a`, and only the held messages it queued.
fn helds(pair: &mut Pair, index: usize, minute: i64) -> Vec<Message> {
    let me = ["a", "b"][index];
    tick(&mut pair.dbs[index], me, &pair.factories[index], at(minute), &mut None).unwrap();
    sent(pair, index).into_iter().filter(|message| message.kind == HELD).collect()
}

#[test]
fn probe1_a_hold_in_flight_as_the_owner_consents_loses_the_task() {
    for words in [None, Some("Use the new API.")] {
        let mut pair = waiting();
        for held in helds(&mut pair, 0, 0) {
            read(&mut pair, &held);
        }
        let offer = offered_at_ten(&mut pair);
        read(&mut pair, &offer);
        let claim = sent(&pair, 1).remove(0);
        // `a` read the log to its end before the claim landed, ticks and flushes a held message.
        if let Some(words) = words {
            say(&pair.dbs[0], words);
        }
        let in_flight = helds(&mut pair, 0, 10);
        assert_eq!(in_flight.len(), usize::from(words.is_some()));
        // The log: offer, claim, held, consent.
        read(&mut pair, &claim);
        let consent: Vec<_> = sent(&pair, 0);
        eprintln!("P1 {words:?} consent: {:?}", consent.iter().map(|m| m.data.to_string()).collect::<Vec<_>>());
        for message in in_flight.iter().chain(&consent) {
            read(&mut pair, message);
        }
        eprintln!("P1 {words:?} owners {:?} active {:?} task a {:?}", owners(&pair), pair.dbs.each_ref().map(active), task(&pair.dbs[0]));
    }
}

#[test]
fn probe2_a_say_of_a_cut_owner_a_takeover_overtakes() {
    for offers in [false, true] {
        let mut pair = waiting();
        for held in helds(&mut pair, 0, 0) {
            read(&mut pair, &held);
        }
        let offer = offered_at_ten(&mut pair);
        let mut log = Vec::new();
        if offers {
            read(&mut pair, &offer);
            log.extend(sent(&pair, 1));
        }
        // `a` is cut off; a person tells its task something there.
        say(&pair.dbs[0], "Use the new API.");
        for message in &log {
            read_on(&mut pair, 1, message);
        }
        let alive = Message::new(ALIVE, json!({ "runner": "b", "jam": false, "features": OFFERS })).time(at(45));
        read_on(&mut pair, 1, &alive);
        log.push(alive);
        let takeover = sent(&pair, 1);
        assert_eq!(takeover.len(), 1, "{takeover:?}");
        read_on(&mut pair, 1, &takeover[0]);
        log.extend(takeover);
        // `a` is back.
        for message in &log {
            read_on(&mut pair, 0, message);
        }
        let consent = sent(&pair, 0);
        for message in &consent {
            read(&mut pair, message);
        }
        eprintln!(
            "P2 offers {offers} owners {:?} active {:?} b keeps {:?} a told {:?} b told {:?} consent {}",
            owners(&pair), pair.dbs.each_ref().map(active), kept_says(&pair.dbs[1]),
            consent.iter().filter(|m| m.kind.contains("notify")).map(|m| m.data["text"].to_string()).collect::<Vec<_>>(), told(&pair.dbs[1], "new API"),
            consent.iter().map(|m| m.kind.clone()).collect::<Vec<_>>().join(",")
        );
    }
}

#[test]
fn probe3_a_second_task_is_offered_the_want_a_move_used() {
    let mut pair = waiting();
    let data = json!({ "workflow": "implement", "key": "cli:8", "trigger": "cli", "source": "" });
    pair.publish(Message::new(TASK_REQUESTED, data), 0);
    pair.dbs[0]
        .execute("UPDATE tasks SET state = 'queued', reason = ?1", [WAITS])
        .unwrap();
    let offer = offered_at_ten(&mut pair);
    pair.publish(offer, 1);
    let again = pass(&mut pair, 10);
    eprintln!("P3 second pass offers {:?}", again.iter().map(|m| m.data.to_string()).collect::<Vec<_>>());
    for offer in again {
        pair.publish(offer, 1);
    }
    let declines: Vec<String> = pair.dbs[0]
        .prepare("SELECT key || ' ' || runner || ' ' || reason FROM offer_declines")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    alive(&mut pair, 13, OFFERS);
    want(&mut pair, 13);
    eprintln!("P3 declines {declines:?}; offers on b's next want {}", pass(&mut pair, 13).len());
}

#[test]
fn probe4_a_stacked_task_moves_without_its_base() {
    let mut pair = waiting();
    pair.dbs[0]
        .execute_batch(
            "INSERT INTO tasks (id, key, workflow, step, state, trigger, source)
               VALUES (90, 'cli:6', 'implement', 'implement', 'asleep', 'cli', 'x');
             UPDATE tasks SET base_task = 90, parent_head = 'abc' WHERE key = 'cli:7'",
        )
        .unwrap();
    let offer = offered_at_ten(&mut pair);
    pair.publish(offer, 1);
    let base: Option<i64> = pair.dbs[1]
        .query_row("SELECT base_task FROM tasks WHERE key = 'cli:7'", [], |row| row.get(0))
        .unwrap();
    eprintln!("P4 active {:?} base on b {base:?} state {:?}", pair.dbs.each_ref().map(active), task(&pair.dbs[1]));
}

#[test]
fn probe5_an_answered_pre_question_is_asked_again() {
    let mut pair = pair_with(MOVES, true);
    let data = json!({ "workflow": "implement", "key": KEY, "trigger": "cli", "source": "",
        "pre": { "script": "scripts/pre", "asked": "Start this one?" } });
    pair.publish(Message::new(TASK_REQUESTED, data), 0);
    eprintln!("P5 at first {:?}", task(&pair.dbs[0]));
    let ask: i64 = pair.dbs[0].query_row("SELECT id FROM asks", [], |row| row.get(0)).unwrap();
    let revision: i64 = pair.dbs[0].query_row("SELECT revision FROM asks", [], |row| row.get(0)).unwrap();
    let answer: crate::tools::Answer =
        serde_json::from_value(json!({ "ask": ask, "text": "release", "revision": revision })).unwrap();
    let trace = Trace {
        factory: &pair.factories[0], revision: None, machine: None,
        runner: Some("a".to_owned()), usage: |_, _| None,
    };
    let tx = pair.dbs[0].transaction().unwrap();
    let said = crate::tools::answer_in_tx(&tx, &answer, &trace, &|_, _| None).unwrap();
    tx.commit().unwrap();
    eprintln!("P5 answered {:?} {said:?} then {:?}", said.is_ok(), task(&pair.dbs[0]));
    pair.dbs[0]
        .execute("UPDATE tasks SET state = 'queued', reason = ?1", [WAITS])
        .unwrap();
    for held in helds(&mut pair, 0, 0) {
        read(&mut pair, &held);
    }
    let offer = offered_at_ten(&mut pair);
    pair.publish(offer, 1);
    let open: i64 = pair.dbs[1].query_row("SELECT count(*) FROM asks WHERE answer IS NULL", [], |row| row.get(0)).unwrap();
    eprintln!("P5 on b {:?} open asks {open}", task(&pair.dbs[1]));
}

#[test]
fn probe6_a_band_a_person_sets_after_the_offer() {
    let mut pair = waiting();
    pair.dbs[0].execute("UPDATE tasks SET band = 'later'", []).unwrap();
    let offer = offered_at_ten(&mut pair);
    read(&mut pair, &offer);
    let claim = sent(&pair, 1).remove(0);
    let tx = pair.dbs[0].transaction().unwrap();
    crate::state::moved(&tx, 1, Some("now"), None).unwrap();
    tx.commit().unwrap();
    let again = helds(&mut pair, 0, 10).len();
    pair.publish(claim, 0);
    let bands = pair.dbs.each_ref().map(|db| db.query_row("SELECT band FROM tasks WHERE key = 'cli:7'", [], |row| row.get::<_, String>(0)).unwrap());
    eprintln!("P6 helds queued by the move {again}; band on a, b {bands:?}; active {:?}", pair.dbs.each_ref().map(active));
}

#[test]
fn probe7_a_sleeping_older_build_starts_the_key_again() {
    let extra = MOVES;
    let factory = format!("name = \"feedback\"\n{extra}");
    let files = [
        ("factory.toml", factory.as_str()),
        ("runners/b.toml", RUNNER),
        ("runners/c.toml", RUNNER),
        ("workflows/implement.toml", WORKFLOW),
        ("agents/implementer/agent.md", AGENT),
    ];
    let mut pair = Pair::split(&files, &files);
    let request = || json!({ "workflow": "implement", "key": KEY, "trigger": "cli", "source": "" });
    pair.publish(Message::new(TASK_REQUESTED, request()), 0);
    pair.dbs[0].execute("UPDATE tasks SET state = 'queued', reason = ?1", [WAITS]).unwrap();
    // `b` is the older build: alive at 0, then asleep. `c`'s messages are played.
    alive(&mut pair, 0, OLD);
    pass(&mut pair, 0);
    let mut log = Vec::new();
    for runner in ["a", "c"] {
        log.push(Message::new(ALIVE, json!({ "runner": runner, "jam": false, "features": OFFERS })).time(at(45)));
    }
    log.push(Message::new(WANTED, json!({ "runner": "c", "want": "w", "room": {}, "full": {}, "clones": [] })).time(at(45)));
    for message in &log {
        read_on(&mut pair, 0, message);
    }
    let offers = pass(&mut pair, 45);
    assert_eq!(offers.len(), 1, "a offers while b's lease is over");
    let offer = offers[0].clone();
    read_on(&mut pair, 0, &offer);
    let claim = Message::new(CLAIMED, json!({ "key": KEY, "runner": "c", "request": offer.data["request"],
        "from": "a", "offer": offer.id.to_string() })).subject(KEY).time(at(45));
    read_on(&mut pair, 0, &claim);
    let consent = sent(&pair, 0);
    read_on(&mut pair, 0, &consent[0]);
    let kept = Message::new(HELD, json!({ "key": KEY, "runner": "c", "hold": "kept", "generation": 1 })).subject(KEY).time(at(45));
    read_on(&mut pair, 0, &kept);
    // `b` wakes: an older build knows no offer, so it never reads one.
    log.extend([claim, consent[0].clone(), kept]);
    for message in &log {
        read_on(&mut pair, 1, message);
    }
    eprintln!("P7 owners on a, b {:?}", owners(&pair));
    let _ = sent(&pair, 1);
    // A later request of the key, while `c` runs it.
    let later = Message::new(TASK_REQUESTED, request()).time(at(46));
    read(&mut pair, &later);
    for index in [0, 1] {
        for message in sent(&pair, index) {
            read(&mut pair, &message);
        }
    }
    eprintln!("P7 after a later request owners {:?} active {:?}", owners(&pair), pair.dbs.each_ref().map(active));
    let mut starts = Vec::new();
    for _ in 0..3 {
        let id = task(&pair.dbs[1]).0;
        starts.push(cleared(&mut pair.dbs[1], "b", id).unwrap());
        for message in sent(&pair, 1) {
            read(&mut pair, &message);
        }
    }
    eprintln!("P7 b may start: {starts:?}");
}

#[test]
fn probe8_a_taker_that_goes_silent_before_its_first_hold() {
    let mut pair = waiting();
    say(&pair.dbs[0], "Use the new API.");
    for held in helds(&mut pair, 0, 0) {
        read(&mut pair, &held);
    }
    let offer = offered_at_ten(&mut pair);
    pair.publish(offer, 1);
    let before = kept_says(&pair.dbs[1]);
    // `b` says nothing more; `a`'s alive 45 minutes on takes the key back.
    let alive = Message::new(ALIVE, json!({ "runner": "a", "jam": false, "features": OFFERS })).time(at(55));
    read_on(&mut pair, 0, &alive);
    for message in sent(&pair, 0) {
        read_on(&mut pair, 0, &message);
    }
    eprintln!("P8 b had {before:?}; owners {:?}; a keeps {:?}; a sends {:?}", owners(&pair), kept_says(&pair.dbs[0]), sent(&pair, 0).iter().map(|m| m.kind.clone()).collect::<Vec<_>>());
}

#[test]
fn probe9_a_task_the_intake_model_kept_is_decided_again() {
    let factory = format!("name = \"feedback\"\n{MOVES}\n[decisions.intake]\nrun = \"decision\"\nkey_env = \"INTAKE_KEY\"\nevaluation = \"intake.eval.toml\"\n");
    let trigger = crate::runners::tests::feedback("").replacen("workflow", "decision = \"intake\"\nworkflow", 1);
    let files = [
        ("factory.toml", factory.as_str()),
        ("runners/b.toml", RUNNER),
        ("workflows/implement.toml", WORKFLOW),
        ("agents/implementer/agent.md", AGENT),
        ("triggers/feedback.toml", trigger.as_str()),
    ];
    let mut pair = Pair::split(&files, &files);
    let request = Message::new(TASK_REQUESTED, json!({ "workflow": "implement", "key": KEY, "trigger": "feedback", "source": "" }));
    let id = request.id.to_string();
    pair.publish(request, 0);
    assert_eq!(pair.keyed(KEY), [0, 0]);
    pair.publish(Message::new(crate::decision::intake::DECIDED, json!({ "request": id })), 0);
    eprintln!("P9 after the decision {:?}", pair.keyed(KEY));
    pair.dbs[0].execute("UPDATE tasks SET state = 'queued', reason = ?1", [WAITS]).unwrap();
    say(&pair.dbs[0], "Use the new API.");
    for held in helds(&mut pair, 0, 0) {
        read(&mut pair, &held);
    }
    let offer = offered_at_ten(&mut pair);
    pair.publish(offer, 1);
    let outcome: String = pair.dbs[1].query_row("SELECT outcome FROM inbox WHERE id = ?1", [&id], |row| row.get(0)).unwrap();
    eprintln!("P9 owners {:?} active {:?}; the request on b is {outcome}; b keeps {:?}; a told {:?}", owners(&pair), pair.dbs.each_ref().map(active), kept_says(&pair.dbs[1]), pair.log.iter().filter(|m| m.kind.contains("notify")).count());
}

#[test]
fn probe10_a_second_offer_in_flight_as_the_owner_consents() {
    let mut pair = waiting();
    let offer = offered_at_ten(&mut pair);
    read(&mut pair, &offer);
    let claim = sent(&pair, 1).remove(0);
    // `b` answers after 180 s, as `a`, which has not read the claim, offers the task again.
    alive(&mut pair, 12, OFFERS);
    let id = Uuid::new_v4().to_string();
    read_on(&mut pair, 0, &Message::new(WANTED, json!({ "runner": "b", "want": id, "room": {}, "full": {}, "clones": [] })).time(at(13)));
    let again = pass(&mut pair, 14);
    eprintln!("P10 second offer {}", again.len());
    // The want of the first offer is still the newest `a` read when a third runner sent the second.
    pair.dbs[0].execute("UPDATE runner_wants SET want = ?1, time = ?2", [offer.data["want"].as_str().unwrap().to_owned(), at(12).to_string()]).unwrap();
    read(&mut pair, &claim);
    let consent = sent(&pair, 0);
    for message in again.iter().chain(&consent) {
        read(&mut pair, message);
    }
    eprintln!("P10 consent {} owners {:?} active {:?}", consent.len(), owners(&pair), pair.dbs.each_ref().map(active));
}

#[test]
fn probe11_a_pick_of_a_pool_with_no_runner() {
    for picked in [false, true] {
        let mut pair = pair_with(MOVES, true);
        let mut data = json!({ "workflow": "implement", "key": KEY, "trigger": "cli", "source": "",
            "labels": { "pool": "free" } });
        if picked {
            data["picked"] = json!(true);
            data["runner"] = json!("a");
        }
        pair.publish(Message::new(TASK_REQUESTED, data), 0);
        eprintln!("P11 picked {picked}: tasks {:?} owners {:?}", pair.keyed(KEY), owners(&pair));
        pair.dbs[0].execute("UPDATE tasks SET state = 'queued', reason = ?1", [WAITS]).unwrap();
        let offer = offered_at_ten(&mut pair);
        pair.publish(offer, 1);
        eprintln!("P11 picked {picked}: owners {:?} active {:?} a {:?}", owners(&pair), pair.dbs.each_ref().map(active), task(&pair.dbs[0]));
        for minute in 11..15 {
            alive(&mut pair, minute, OFFERS);
            for who in [0, 1] {
                for held in helds(&mut pair, who, minute) {
                    read(&mut pair, &held);
                }
            }
        }
        eprintln!("P11 picked {picked}, 4 minutes on: owners {:?} active {:?}", owners(&pair), pair.dbs.each_ref().map(active));
    }
}
