//! Orders of the log that raced a move: a hold, a second offer, a takeover or a gift beside the
//! consent, an older build asleep, and a person's decisions that must travel or keep the task.

use super::*;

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

/// A person tells the queued task of `cli:7` on this runner `words`.
fn say(db: &Connection, words: &str) {
    db.execute_batch(&format!(
        "INSERT INTO outbox (task, text, state)
           SELECT id, 'A person says: {words}', 'held' FROM tasks
           WHERE key = 'cli:7' AND state = 'queued';
         INSERT INTO says (outbox, said) SELECT id, text FROM outbox
           WHERE id NOT IN (SELECT outbox FROM says);
         INSERT INTO say_speakers (outbox, task) SELECT id, NULL FROM outbox
           WHERE id NOT IN (SELECT outbox FROM say_speakers);"
    ))
    .unwrap();
}

/// How many tasks of `cli:7` are active here.
fn active(db: &Connection) -> i64 {
    db.query_row(
        "SELECT count(*) FROM tasks WHERE key = 'cli:7' AND state NOT IN ('done', 'failed', 'dropped')",
        [],
        |row| row.get(0),
    )
    .unwrap()
}

/// The says an active task here keeps for its next run.
fn kept_says(db: &Connection) -> Vec<String> {
    db.prepare(
        "SELECT outbox.text FROM outbox JOIN tasks ON tasks.id = outbox.task
         WHERE outbox.state = 'held' AND tasks.state NOT IN ('done', 'failed', 'dropped')",
    )
    .unwrap()
    .query_map([], |row| row.get(0))
    .unwrap()
    .collect::<rusqlite::Result<_>>()
    .unwrap()
}

/// The notes this runner posted for a person that hold `words`.
fn noted(db: &Connection, words: &str) -> Vec<String> {
    db.prepare("SELECT data FROM inbox WHERE outcome = 'report' AND data LIKE '%' || ?1 || '%'")
        .unwrap()
        .query_map([words], |row| row.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
}

/// A tick of runner `index` at `minute`, and the held messages it queued.
fn helds(pair: &mut Pair, index: usize, minute: i64) -> Vec<Message> {
    let me = ["a", "b"][index];
    tick(
        &mut pair.dbs[index],
        me,
        &pair.factories[index],
        at(minute),
        &mut None,
    )
    .unwrap();
    sent(pair, index)
        .into_iter()
        .filter(|message| message.kind == HELD)
        .collect()
}

/// `a`'s hold of the task, read by both.
fn held_at_start(pair: &mut Pair) {
    for held in helds(pair, 0, 0) {
        read(pair, &held);
    }
}

const SAID: &str = "A person says: Use the new API.";

#[test]
fn a_hold_in_flight_as_the_owner_consents_still_moves_the_task_after_a_prune() {
    for words in [None, Some("Use the new API.")] {
        let mut pair = waiting();
        held_at_start(&mut pair);
        let offer = offered_at_ten(&mut pair);
        read(&mut pair, &offer);
        let claim = sent(&pair, 1).remove(0);
        // `a` read the log to its end before the claim landed, then flushes a held message.
        if let Some(words) = words {
            say(&pair.dbs[0], words);
        }
        let in_flight = helds(&mut pair, 0, 10);
        assert_eq!(in_flight.len(), usize::from(words.is_some()));
        // The log: offer, claim, held, consent.
        read(&mut pair, &claim);
        let consent = sent(&pair, 0);
        assert_eq!(consent.len(), 1, "{consent:?}");
        for db in &pair.dbs {
            crate::runners::leases::prune(db, 1000).unwrap();
        }
        for message in in_flight.iter().chain(&consent) {
            read(&mut pair, message);
        }
        let b = ("b".to_owned(), "waiting".to_owned());
        assert_eq!(owners(&pair), [b.clone(), b], "{words:?}");
        assert_eq!(pair.dbs.each_ref().map(active), [0, 1], "{words:?}");
        let says: Vec<String> = words.iter().map(|_| SAID.to_owned()).collect();
        assert_eq!(kept_says(&pair.dbs[1]), says);
    }
}

#[test]
fn a_second_offer_in_flight_as_the_owner_consents_leaves_the_move_whole() {
    let mut pair = waiting();
    let offer = offered_at_ten(&mut pair);
    read(&mut pair, &offer);
    let claim = sent(&pair, 1).remove(0);
    // `b` answers after 180 s, as `a`, which has not read the claim, offers the task again.
    alive(&mut pair, 12, OFFERS);
    let id = Uuid::new_v4().to_string();
    let wanted = json!({ "runner": "b", "want": id, "room": {}, "full": {}, "clones": [] });
    read_on(&mut pair, 0, &Message::new(WANTED, wanted).time(at(13)));
    let again = pass(&mut pair, 14);
    assert_eq!(again.len(), 1);
    // The first offer's want is still `b`'s newest on `a`, as when a third runner made the second.
    let first = offer.data["want"].as_str().unwrap().to_owned();
    pair.dbs[0]
        .execute(
            "UPDATE runner_wants SET want = ?1, time = ?2",
            [first, at(12).to_string()],
        )
        .unwrap();
    read(&mut pair, &claim);
    let consent = sent(&pair, 0);
    assert_eq!(consent.len(), 1);
    for message in again.iter().chain(&consent) {
        read(&mut pair, message);
    }
    let b = ("b".to_owned(), "waiting".to_owned());
    assert_eq!(owners(&pair), [b.clone(), b]);
    assert_eq!(pair.dbs.each_ref().map(active), [0, 1]);
}

#[test]
fn a_say_a_takeover_or_a_gift_overtakes_the_consent_with_reaches_the_person_or_the_task() {
    for gift in [false, true] {
        let mut pair = waiting();
        held_at_start(&mut pair);
        let offer = offered_at_ten(&mut pair);
        read(&mut pair, &offer);
        let claim = sent(&pair, 1).remove(0);
        // `a` is cut off before the claim; a person tells its task something there.
        say(&pair.dbs[0], "Use the new API.");
        read_on(&mut pair, 1, &claim);
        let mut log = vec![claim];
        let overtakes = match gift {
            true => {
                let data = json!({ "key": KEY, "runner": "b", "request": offer.data["request"],
                    "from": "a", "given": true });
                Message::new(CLAIMED, data).subject(KEY).time(at(11))
            }
            false => {
                let data = json!({ "runner": "b", "jam": false, "features": OFFERS });
                let alive = Message::new(ALIVE, data).time(at(45));
                read_on(&mut pair, 1, &alive);
                log.push(alive);
                let mut takeover = sent(&pair, 1);
                assert_eq!(takeover.len(), 1, "{takeover:?}");
                takeover.remove(0)
            }
        };
        read_on(&mut pair, 1, &overtakes);
        log.push(overtakes);
        // `a` is back: it consents as it reads the claim, then reads what overtook it.
        let mut consent = Vec::new();
        for message in &log {
            read_on(&mut pair, 0, message);
            consent.extend(sent(&pair, 0).into_iter().filter(|sent| sent.kind == HELD));
        }
        assert_eq!(consent.len(), 1, "gift {gift}: {consent:?}");
        read(&mut pair, &consent[0]);
        assert_eq!(owners(&pair)[0].0, "b", "gift {gift}");
        assert_eq!(pair.dbs.each_ref().map(active), [0, 1], "gift {gift}");
        let told = noted(&pair.dbs[0], "Use the new API.");
        assert_eq!(
            kept_says(&pair.dbs[1]).len() + told.len(),
            1,
            "gift {gift}: {told:?}"
        );
        assert_eq!(
            told.len(),
            1,
            "gift {gift}: the claim carries no say a never published"
        );
        let moves: i64 = pair.dbs[0]
            .query_row("SELECT count(*) FROM task_moves", [], |row| row.get(0))
            .unwrap();
        assert_eq!(moves, 0, "gift {gift}: the desk says no move");
    }
}

#[test]
fn a_want_a_move_used_is_offered_no_second_task_and_blocks_none() {
    let mut pair = waiting();
    let data = json!({ "workflow": "implement", "key": "cli:8", "trigger": "cli", "source": "" });
    pair.publish(Message::new(TASK_REQUESTED, data), 0);
    pair.dbs[0]
        .execute("UPDATE tasks SET state = 'queued', reason = ?1", [WAITS])
        .unwrap();
    let offer = offered_at_ten(&mut pair);
    pair.publish(offer, 1);
    assert!(pass(&mut pair, 10).is_empty());
    alive(&mut pair, 13, OFFERS);
    want(&mut pair, 13);
    let next = pass(&mut pair, 13);
    assert_eq!(next.len(), 1);
    assert_eq!(next[0].data["key"], "cli:8");
}

#[test]
fn a_decline_because_another_offer_took_the_want_blocks_nothing() {
    let mut pair = waiting();
    offered_at_ten(&mut pair);
    let decline = json!({ "key": KEY, "runner": "b", "from": "a", "offer": "x",
        "reason": "want taken" });
    read(&mut pair, &Message::new(DECLINED, decline).subject(KEY));
    let declines: i64 = pair.dbs[0]
        .query_row("SELECT count(*) FROM offer_declines", [], |row| row.get(0))
        .unwrap();
    assert_eq!(declines, 0);
}

#[test]
fn a_stacked_task_or_one_with_an_ask_stays() {
    for case in ["stacked", "asked"] {
        let mut pair = waiting();
        let change = match case {
            "stacked" => {
                "INSERT INTO tasks (id, key, workflow, step, state, trigger, source)
                   VALUES (90, 'cli:6', 'implement', 'implement', 'asleep', 'cli', 'x');
                 UPDATE tasks SET base_task = 90, parent_head = 'abc' WHERE key = 'cli:7'"
            }
            _ => {
                "INSERT INTO asks (task, step, kind, question, options, answer, answered)
                   SELECT id, 'implement', 'step', 'Start this one?', '[]', 'release', 'now'
                   FROM tasks WHERE key = 'cli:7'"
            }
        };
        pair.dbs[0].execute_batch(change).unwrap();
        alive(&mut pair, 0, OFFERS);
        pass(&mut pair, 0);
        alive(&mut pair, 10, OFFERS);
        want(&mut pair, 10);
        assert!(pass(&mut pair, 10).is_empty(), "{case}");
    }
}

#[test]
fn an_answered_pre_question_keeps_its_task_on_its_runner() {
    let mut pair = pair_with(MOVES, true);
    let data = json!({ "workflow": "implement", "key": KEY, "trigger": "cli", "source": "",
        "pre": { "script": "scripts/pre", "asked": "Start this one?" } });
    pair.publish(Message::new(TASK_REQUESTED, data), 0);
    assert_eq!(task(&pair.dbs[0]).1, "held");
    let (ask, revision): (i64, i64) = pair.dbs[0]
        .query_row("SELECT id, revision FROM asks", [], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .unwrap();
    let answer: crate::tools::Answer =
        serde_json::from_value(json!({ "ask": ask, "text": "release", "revision": revision }))
            .unwrap();
    let trace = Trace {
        factory: &pair.factories[0],
        revision: None,
        machine: None,
        runner: Some("a".to_owned()),
        usage: |_, _| None,
    };
    let tx = pair.dbs[0].transaction().unwrap();
    crate::tools::answer_in_tx(&tx, &answer, &trace, &|_, _| None)
        .unwrap()
        .unwrap();
    tx.commit().unwrap();
    pair.dbs[0]
        .execute("UPDATE tasks SET state = 'queued', reason = ?1", [WAITS])
        .unwrap();
    held_at_start(&mut pair);
    alive(&mut pair, 0, OFFERS);
    pass(&mut pair, 0);
    alive(&mut pair, 10, OFFERS);
    want(&mut pair, 10);
    assert!(pass(&mut pair, 10).is_empty());
}

#[test]
fn a_band_a_person_sets_after_the_offer_travels_with_the_consent() {
    let mut pair = waiting();
    pair.dbs[0]
        .execute("UPDATE tasks SET band = 'later'", [])
        .unwrap();
    let offer = offered_at_ten(&mut pair);
    read(&mut pair, &offer);
    let claim = sent(&pair, 1).remove(0);
    let tx = pair.dbs[0].transaction().unwrap();
    crate::state::moved(&tx, 1, Some("now"), None).unwrap();
    tx.commit().unwrap();
    // The move's held went out before the claim landed, and reaches the log after it.
    let in_flight = helds(&mut pair, 0, 10);
    read(&mut pair, &claim);
    let consent = sent(&pair, 0);
    assert_eq!(consent.len(), 1);
    assert_eq!(consent[0].data["band"], "now");
    for message in in_flight.iter().chain(&consent) {
        read(&mut pair, message);
    }
    let band: String = pair.dbs[1]
        .query_row("SELECT band FROM tasks WHERE key = 'cli:7'", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(band, "now");
    assert_eq!(pair.dbs.each_ref().map(active), [0, 1]);
}

#[test]
fn an_older_build_whose_lease_ended_still_holds_moves_off() {
    let factory = format!("name = \"feedback\"\n{MOVES}");
    let files = [
        ("factory.toml", factory.as_str()),
        ("runners/b.toml", RUNNER),
        ("runners/c.toml", RUNNER),
        ("workflows/implement.toml", WORKFLOW),
        ("agents/implementer/agent.md", AGENT),
    ];
    let mut pair = Pair::split(&files, &files);
    let request = json!({ "workflow": "implement", "key": KEY, "trigger": "cli", "source": "" });
    pair.publish(Message::new(TASK_REQUESTED, request), 0);
    pair.dbs[0]
        .execute("UPDATE tasks SET state = 'queued', reason = ?1", [WAITS])
        .unwrap();
    // `b` is the older build: alive at 0, then asleep. `c` wants work at 45.
    alive(&mut pair, 0, OLD);
    pass(&mut pair, 0);
    for runner in ["a", "c"] {
        let data = json!({ "runner": runner, "jam": false, "features": OFFERS });
        read_on(&mut pair, 0, &Message::new(ALIVE, data).time(at(45)));
    }
    let wanted = json!({ "runner": "c", "want": "w", "room": {}, "full": {}, "clones": [] });
    read_on(&mut pair, 0, &Message::new(WANTED, wanted).time(at(45)));
    assert!(pass(&mut pair, 45).is_empty());
    assert_eq!(
        off_lines(&pair.dbs[0]).unwrap(),
        ["moves are off: runner b does not read offers"]
    );
}

#[test]
fn a_taker_that_goes_silent_before_its_first_hold_gives_back_the_says_it_took() {
    let mut pair = waiting();
    say(&pair.dbs[0], "Use the new API.");
    held_at_start(&mut pair);
    let offer = offered_at_ten(&mut pair);
    pair.publish(offer, 1);
    assert_eq!(kept_says(&pair.dbs[1]), [SAID]);
    // `b` says nothing more; `a`'s alive 45 minutes on takes the key back.
    let alive = Message::new(
        ALIVE,
        json!({ "runner": "a", "jam": false, "features": OFFERS }),
    );
    read_on(&mut pair, 0, &alive.time(at(55)));
    let takeover = sent(&pair, 0);
    assert_eq!(takeover.len(), 1, "{takeover:?}");
    read_on(&mut pair, 0, &takeover[0]);
    assert_eq!(owners(&pair)[0].0, "a");
    assert_eq!(kept_says(&pair.dbs[0]), [SAID]);
}

#[test]
fn a_request_the_intake_model_kept_is_not_decided_again_where_it_moves() {
    let factory = format!(
        "name = \"feedback\"\n{MOVES}\n[decisions.intake]\nrun = \"decision\"\n\
         key_env = \"INTAKE_KEY\"\nevaluation = \"intake.eval.toml\"\n"
    );
    let trigger = crate::runners::tests::feedback("").replacen(
        "workflow",
        "decision = \"intake\"\nworkflow",
        1,
    );
    let files = [
        ("factory.toml", factory.as_str()),
        ("runners/b.toml", RUNNER),
        ("workflows/implement.toml", WORKFLOW),
        ("agents/implementer/agent.md", AGENT),
        ("triggers/feedback.toml", trigger.as_str()),
    ];
    let mut pair = Pair::split(&files, &files);
    let request = Message::new(
        TASK_REQUESTED,
        json!({ "workflow": "implement", "key": KEY, "trigger": "feedback", "source": "" }),
    );
    let id = request.id.to_string();
    pair.publish(request, 0);
    assert_eq!(pair.keyed(KEY), [0, 0]);
    let decided = json!({ "request": id });
    pair.publish(Message::new(crate::decision::intake::DECIDED, decided), 0);
    assert_eq!(pair.keyed(KEY), [1, 0]);
    pair.dbs[0]
        .execute("UPDATE tasks SET state = 'queued', reason = ?1", [WAITS])
        .unwrap();
    say(&pair.dbs[0], "Use the new API.");
    held_at_start(&mut pair);
    let offer = offered_at_ten(&mut pair);
    pair.publish(offer, 1);
    let outcome: String = pair.dbs[1]
        .query_row("SELECT outcome FROM inbox WHERE id = ?1", [&id], |row| {
            row.get(0)
        })
        .unwrap();
    assert_ne!(outcome, crate::decision::intake::DECIDING);
    assert_eq!(pair.dbs.each_ref().map(active), [0, 1]);
    assert_eq!(kept_says(&pair.dbs[1]), [SAID]);
}

#[test]
fn a_pick_of_a_shared_pool_moves_and_stays_on_its_new_runner() {
    for picked in [false, true] {
        let mut pair = pair_with(MOVES, true);
        let mut data = json!({ "workflow": "implement", "key": KEY, "trigger": "cli",
            "source": "", "labels": { "pool": "free" } });
        if picked {
            data["picked"] = json!(true);
            data["runner"] = json!("a");
        }
        pair.publish(Message::new(TASK_REQUESTED, data), 0);
        assert_eq!(pair.keyed(KEY), [1, 0]);
        pair.dbs[0]
            .execute("UPDATE tasks SET state = 'queued', reason = ?1", [WAITS])
            .unwrap();
        let offer = offered_at_ten(&mut pair);
        pair.publish(offer, 1);
        for minute in 11..15 {
            alive(&mut pair, minute, OFFERS);
            for who in [0, 1] {
                for held in helds(&mut pair, who, minute) {
                    read(&mut pair, &held);
                }
            }
        }
        assert_eq!(owners(&pair)[0].0, "b", "picked {picked}");
        assert_eq!(pair.dbs.each_ref().map(active), [0, 1], "picked {picked}");
    }
}

#[test]
fn a_runner_paused_since_its_want_declines_the_offer() {
    let mut pair = waiting();
    let offer = offered_at_ten(&mut pair);
    crate::state::pause(&pair.dbs[1], None, None).unwrap();
    read(&mut pair, &offer);
    let answer = sent(&pair, 1);
    assert_eq!(answer.len(), 1);
    assert_eq!(answer[0].kind, DECLINED);
    assert_eq!(answer[0].data["reason"], "runner b is paused");
}

#[test]
fn exactly_offer_after_of_waiting_moves_the_task() {
    // Times with a fraction of a second: 600 s apart in whole seconds is 600, not 599.999.
    let mut pair = waiting();
    let since = at(0) + jiff::SignedDuration::from_millis(999);
    alive(&mut pair, 0, OFFERS);
    pass(&mut pair, 0);
    pair.dbs[0]
        .execute("UPDATE room_waits SET since = ?1", [since.to_string()])
        .unwrap();
    alive(&mut pair, 10, OFFERS);
    want(&mut pair, 10);
    let late = at(10) + jiff::SignedDuration::from_millis(1);
    offer(&mut pair.dbs[0], &pair.factories[0], "a", late).unwrap();
    assert_eq!(sent(&pair, 0).len(), 1);
}

/// A person's `act` on runner `a`, as the web view or a tool sends it.
fn act_on_a(pair: &mut Pair, act: Value) {
    let trace = Trace {
        factory: &pair.factories[0],
        revision: None,
        machine: None,
        runner: Some("a".to_owned()),
        usage: |_, _| None,
    };
    let act: crate::tools::Act = serde_json::from_value(act).unwrap();
    let tx = pair.dbs[0].transaction().unwrap();
    crate::tools::act_in_tx(&tx, &act, &trace)
        .unwrap()
        .0
        .unwrap();
    tx.commit().unwrap();
}

/// A new request of the key, read by both.
fn requested_again(pair: &mut Pair) {
    let request = json!({ "workflow": "implement", "key": KEY, "trigger": "cli", "source": "" });
    read(pair, &Message::new(TASK_REQUESTED, request).time(at(10)));
}

#[test]
fn an_ended_hold_in_flight_as_the_owner_reads_the_claim_keeps_a_task_that_came_back() {
    for again in [false, true] {
        let mut pair = waiting();
        held_at_start(&mut pair);
        let offer = offered_at_ten(&mut pair);
        read(&mut pair, &offer);
        let claim = sent(&pair, 1).remove(0);
        let id = task(&pair.dbs[0]).0;
        // a cancels and queues `ended`, which lands after b's claim.
        act_on_a(&mut pair, json!({ "act": "cancel", "task": id }));
        let ended = helds(&mut pair, 0, 10);
        assert_eq!(ended[0].data["hold"], "ended");
        match again {
            true => requested_again(&mut pair),
            false => act_on_a(&mut pair, json!({ "act": "revive", "task": id })),
        }
        read(&mut pair, &claim);
        let consent = sent(&pair, 0);
        assert!(
            consent.iter().all(|message| message.data["to"].is_null()),
            "again {again}"
        );
        for message in ended.iter().chain(&consent) {
            read(&mut pair, message);
        }
        for minute in 11..14 {
            for who in [0, 1] {
                for held in helds(&mut pair, who, minute) {
                    read(&mut pair, &held);
                }
            }
        }
        assert_eq!(pair.dbs.each_ref().map(active), [1, 0], "again {again}");
    }
}

#[test]
fn a_say_to_a_task_that_came_back_before_the_consent_is_read_reaches_the_person() {
    for again in [false, true] {
        let mut pair = waiting();
        held_at_start(&mut pair);
        let offer = offered_at_ten(&mut pair);
        read(&mut pair, &offer);
        let claim = sent(&pair, 1).remove(0);
        read(&mut pair, &claim);
        let consent = sent(&pair, 0);
        assert_eq!(consent.len(), 1);
        let dropped = task(&pair.dbs[0]).0;
        match again {
            true => requested_again(&mut pair),
            false => act_on_a(&mut pair, json!({ "act": "revive", "task": dropped })),
        }
        let id = task(&pair.dbs[0]).0;
        act_on_a(
            &mut pair,
            json!({ "act": "say", "task": id, "text": "Use the new API." }),
        );
        let after = helds(&mut pair, 0, 11);
        for message in consent.iter().chain(&after) {
            read(&mut pair, message);
        }
        assert_eq!(pair.dbs.each_ref().map(active), [0, 1], "again {again}");
        assert!(kept_says(&pair.dbs[1]).is_empty(), "again {again}");
        assert_eq!(
            noted(&pair.dbs[0], "Use the new API.").len(),
            1,
            "again {again}"
        );
    }
}

#[test]
fn a_say_a_takeover_carries_past_a_consent_gets_no_note() {
    let mut pair = waiting();
    say(&pair.dbs[0], "Use the new API.");
    held_at_start(&mut pair);
    let offer = offered_at_ten(&mut pair);
    read(&mut pair, &offer);
    let claim = sent(&pair, 1).remove(0);
    read_on(&mut pair, 1, &claim);
    let data = json!({ "runner": "b", "jam": false, "features": OFFERS });
    let alive = Message::new(ALIVE, data).time(at(45));
    read_on(&mut pair, 1, &alive);
    let takeover = sent(&pair, 1).remove(0);
    read_on(&mut pair, 1, &takeover);
    read_on(&mut pair, 0, &claim);
    let consent = sent(&pair, 0);
    read_on(&mut pair, 0, &alive);
    read_on(&mut pair, 0, &takeover);
    for message in &consent {
        read(&mut pair, message);
    }
    assert_eq!(kept_says(&pair.dbs[1]), [SAID]);
    assert!(noted(&pair.dbs[0], "Use the new API.").is_empty());
}

#[test]
fn a_takeover_of_a_pick_without_moves_runs_on_its_taker() {
    let mut pair = pair_with("", true);
    let data = json!({ "workflow": "implement", "key": KEY, "trigger": "cli", "source": "",
        "labels": { "pool": "free" }, "picked": true, "runner": "a" });
    pair.publish(Message::new(TASK_REQUESTED, data), 0);
    assert_eq!(pair.keyed(KEY), [1, 0]);
    pair.dbs[0]
        .execute("UPDATE tasks SET state = 'queued', reason = ?1", [WAITS])
        .unwrap();
    held_at_start(&mut pair);
    let data = json!({ "runner": "b", "jam": false, "features": OLD });
    read(&mut pair, &Message::new(ALIVE, data).time(at(45)));
    for message in sent(&pair, 1) {
        read(&mut pair, &message);
    }
    assert_eq!(owners(&pair)[0].0, "b");
    assert_eq!(pair.dbs.each_ref().map(active), [0, 1]);
}

#[test]
fn without_moves_a_runner_forgets_its_waits_and_the_desk_line() {
    let mut pair = waiting();
    alive(&mut pair, 0, OFFERS);
    pass(&mut pair, 0);
    pair.dbs[0]
        .execute("INSERT INTO moves_off (id, runner) VALUES (1, 'b')", [])
        .unwrap();
    let rows = |db: &Connection| -> i64 {
        db.query_row(
            "SELECT (SELECT count(*) FROM room_waits) + (SELECT count(*) FROM moves_off)",
            [],
            |row| row.get(0),
        )
        .unwrap()
    };
    assert_eq!(rows(&pair.dbs[0]), 2);
    let off = pair_with("", true);
    offer(&mut pair.dbs[0], &off.factories[0], "a", at(1)).unwrap();
    assert_eq!(rows(&pair.dbs[0]), 0);
}
