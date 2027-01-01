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
        let now = priory_runtime::clock::wall()
            .round(jiff::Unit::Second)
            .unwrap();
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
    // The decline took the wall clock's time: put it at the test's own.
    pair.dbs[0]
        .execute("UPDATE offer_declines SET at = ?1", [at(10).to_string()])
        .unwrap();

    alive(&mut pair, 40, OFFERS);
    want(&mut pair, 40);
    assert!(pass(&mut pair, 40).is_empty());
    alive(&mut pair, 71, OFFERS);
    want(&mut pair, 71);
    assert_eq!(pass(&mut pair, 71).len(), 1);
}

#[test]
fn a_runner_of_an_older_release_holds_moves_off_even_asleep_until_it_says_offers() {
    let mut pair = waiting();
    alive(&mut pair, 0, OLD);
    pass(&mut pair, 0);
    alive(&mut pair, 10, OLD);
    want(&mut pair, 10);

    assert!(pass(&mut pair, 10).is_empty());
    let off = ["moves are off: runner b does not read offers"];
    assert_eq!(off_lines(&pair.dbs[0]).unwrap(), off);

    // Its lease ends: it may wake with that build and read the log since.
    let data = json!({ "runner": "a", "jam": false, "features": OFFERS });
    pair.publish(Message::new(ALIVE, data).time(at(45)), 0);
    pass(&mut pair, 45);
    assert_eq!(off_lines(&pair.dbs[0]).unwrap(), off);

    alive(&mut pair, 46, OFFERS);
    pass(&mut pair, 46);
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
    assert_eq!(
        alive.data["features"],
        json!(["carried-says", "report-abbot-comments"])
    );
}

mod races;
