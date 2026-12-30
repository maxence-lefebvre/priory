use crate::runners::tests::{Pair, Published};
use crate::runners::{flush, tick};
use crate::trace::{Handled, Trace, handled};
use herdr_bus::Message;
use priory_factory::factory::Price;
use rusqlite::Connection;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

const RUNNERS: [&str; 2] = ["a", "b"];

/// Runners `a` and `b`, each named in its state file as its daemon names it.
fn pair() -> Pair {
    let files = [("runners/b.toml", "platform = { os = \"linux\" }\n")];
    let pair = Pair::split(&files, &files);
    for (db, runner) in pair.dbs.iter().zip(RUNNERS) {
        crate::runners::name(db, Some(runner), false).unwrap();
    }
    pair
}

/// Runner `index`'s daemon records a handler call of `input` tokens of model `m1` on a task of its
/// own, then puts what it queued on the log.
fn spend(pair: &mut Pair, index: usize, input: i64) {
    spend_as(pair, index, input, Some(RUNNERS[index]));
}

/// As `spend`, from a daemon whose trace names `runner`: `None` while its factory has one runner.
fn spend_as(pair: &mut Pair, index: usize, input: i64, runner: Option<&str>) {
    let db = &mut pair.dbs[index];
    db.execute_batch(&format!(
        "INSERT INTO tasks (key, workflow, step, state, trigger, source)
           VALUES ('cli:{input}', 'implement', 'build', 'running', 'cli', '');
         INSERT INTO runs (task, step, tmux, session)
           VALUES (last_insert_rowid(), 'build', 'priory-{input}', 's{input}');"
    ))
    .unwrap();
    let run = db.last_insert_rowid();
    let trace = Trace {
        factory: &pair.factories[index],
        revision: None,
        machine: None,
        runner: runner.map(str::to_owned),
        usage: |_, _| None,
    };
    let tx = db.transaction().unwrap();
    let call = Handled {
        run,
        action: "nudge",
        text: "go on",
        model: "m1",
        tokens: Some(json!({ "input": input, "output": 0, "cache_read": 0, "cache_write": 0 })),
        cost_usd: None,
    };
    handled(&tx, &trace, &call).unwrap();
    tx.commit().unwrap();
    for message in published(&pair.dbs[index]) {
        pair.publish(message, index);
    }
}

/// What `db` queued, now off its queue.
fn published(db: &Connection) -> Vec<Message> {
    let log = Published::default();
    flush(db, &log).unwrap();
    log.0.into_inner()
}

/// A view-only machine, `v`, that read every message on the pair's log so far.
fn view_only(pair: &Pair) -> Connection {
    let mut db = crate::state::memory();
    crate::runners::name(&db, Some("v"), true).unwrap();
    let trace = Trace {
        factory: &pair.factories[1],
        revision: None,
        machine: None,
        runner: None,
        usage: |_, _| None,
    };
    for message in &pair.log {
        crate::runners::view(&mut db, None, message, "v", &trace).unwrap();
    }
    db
}

/// `priory costs --by machine --json` on `db` this week, at $1 per million input tokens of `m1`.
fn costs(db: &Connection) -> Value {
    let price = Price {
        input: 1.0,
        output: 0.0,
        cache_read: 0.0,
        cache_write: 0.0,
        cache_write_1h: None,
    };
    let prices = BTreeMap::from([("m1".to_owned(), price)]);
    let window =
        crate::report::window(db, None, &priory_runtime::clock::wall().to_string()).unwrap();
    let runners = RUNNERS.map(str::to_owned);
    crate::report::costs(db, &prices, &runners, &window, "machine", None)
        .unwrap()
        .json()
}

/// The current window's dollars, and each machine's.
fn spent(costs: &Value) -> (f64, Vec<(String, f64)>) {
    let split = costs["split"].as_array().unwrap().iter();
    let split = split.map(|row| {
        let machine = row["machine"].as_str().unwrap().to_owned();
        (machine, row["cost_usd"].as_f64().unwrap())
    });
    (
        costs["current"]["cost_usd"].as_f64().unwrap(),
        split.collect(),
    )
}

fn cost_rows(db: &Connection) -> i64 {
    db.query_row(
        "SELECT count(*) FROM inbox WHERE type = 'priory.step.cost'",
        [],
        |row| row.get(0),
    )
    .unwrap()
}

#[test]
fn every_machine_keeps_one_row_of_each_cost_and_a_repeat_adds_none() {
    let mut pair = pair();
    spend(&mut pair, 0, 1_000_000);
    let message = pair.log.last().unwrap().clone();

    pair.publish(message, 0);
    let viewer = view_only(&pair);

    assert_eq!(
        [&pair.dbs[0], &pair.dbs[1], &viewer].map(cost_rows),
        [1, 1, 1]
    );
}

#[test]
fn a_view_only_machine_counts_every_runner_and_a_runner_its_own_records_once() {
    let mut pair = pair();
    spend(&mut pair, 0, 1_000_000);
    spend(&mut pair, 1, 2_000_000);
    let viewer = view_only(&pair);

    let every = (3.0, vec![("a".to_owned(), 1.0), ("b".to_owned(), 2.0)]);
    assert_eq!(spent(&costs(&viewer)), every);
    assert_eq!(spent(&costs(&pair.dbs[0])), every);
    assert_eq!(spent(&costs(&pair.dbs[1])), every);
}

#[test]
fn a_receiver_that_upgrades_last_counts_the_costs_its_older_build_ignored() {
    let mut pair = pair();
    spend(&mut pair, 0, 1_000_000);
    let viewer = view_only(&pair);
    // As a build before cost messages left them.
    for db in [&pair.dbs[1], &viewer] {
        db.execute(
            "UPDATE inbox SET outcome = 'ignored' WHERE type = 'priory.step.cost'",
            [],
        )
        .unwrap();
    }

    let a = (1.0, vec![("a".to_owned(), 1.0)]);
    assert_eq!(spent(&costs(&pair.dbs[1])), a);
    assert_eq!(spent(&costs(&viewer)), a);
}

#[test]
fn costs_name_when_each_runner_last_sent_one() {
    let mut pair = pair();
    spend(&mut pair, 0, 1_000_000);
    let time: String = pair.dbs[0]
        .query_row("SELECT time FROM trace", [], |row| row.get(0))
        .unwrap();
    let viewer = view_only(&pair);

    for db in [&pair.dbs[0], &pair.dbs[1], &viewer] {
        let runners = &costs(db)["runners"];
        assert_eq!(runners[0]["runner"], "a");
        assert_eq!(runners[0]["last_cost"], time.as_str());
        assert_eq!(runners[1]["last_cost"], Value::Null);
    }
}

/// Appends `count` priced records to `db`'s trace as a build before cost messages did, and
/// returns their ids.
fn older_records(db: &Connection, count: usize) -> Vec<String> {
    (0..count)
        .map(|_| {
            let id = uuid::Uuid::new_v4().to_string();
            let event = json!({ "data": { "task": "1", "model": "m1",
                "tokens": { "input": 1, "output": 0, "cache_read": 0, "cache_write": 0 } } });
            db.execute(
                "INSERT INTO trace (id, type, time, event)
                 VALUES (?1, 'factory.handler.called', '2026-11-02T10:00:00.000Z', ?2)",
                [&id, &event.to_string()],
            )
            .unwrap();
            id
        })
        .collect()
}

/// Runs runner `a`'s daemon tick and returns the ids of the costs it sent.
fn tick_a(pair: &mut Pair) -> Vec<String> {
    tick(
        &mut pair.dbs[0],
        "a",
        &pair.factories[0],
        priory_runtime::clock::wall(),
        &mut None,
    )
    .unwrap();
    published(&pair.dbs[0])
        .into_iter()
        .filter(|message| message.kind == "priory.step.cost")
        .map(|message| message.id.to_string())
        .collect()
}

#[test]
fn an_upgraded_runner_sends_each_earlier_record_once_across_a_restart() {
    let mut pair = pair();
    let older = older_records(&pair.dbs[0], 450);
    // As the first runner tick left the file: every record so far predates the live sends.
    pair.dbs[0]
        .execute_batch(
            "DELETE FROM cost_backfill;
             INSERT INTO cost_backfill (next, until) SELECT 0, max(seq) FROM trace;",
        )
        .unwrap();
    spend(&mut pair, 0, 1_000_000);
    let live: String = pair.dbs[0]
        .query_row(
            "SELECT id FROM trace ORDER BY seq DESC LIMIT 1",
            [],
            |row| row.get(0),
        )
        .unwrap();

    let first = tick_a(&mut pair);
    // A restart reads the cursor from the file: each tick starts from nothing else.
    let rest: Vec<Vec<String>> = (0..3).map(|_| tick_a(&mut pair)).collect();

    let counts: Vec<usize> = std::iter::once(&first).chain(&rest).map(Vec::len).collect();
    assert_eq!(counts, [200, 200, 50, 0]);
    let sent: BTreeSet<String> = std::iter::once(first).chain(rest).flatten().collect();
    assert_eq!(sent, older.into_iter().collect());
    assert!(!sent.contains(&live));
}

#[test]
fn records_a_lone_runner_wrote_after_the_upgrade_reach_the_runner_that_joins_later() {
    let mut pair = pair();
    // One runner: its daemon names no runner, so it sends nothing live.
    for input in [1_000_000, 2_000_000, 3_000_000] {
        spend_as(&mut pair, 0, input, None);
    }
    assert_eq!(cost_rows(&pair.dbs[1]), 0);

    // A second runner joins, and `a`'s daemon ticks as a runner.
    tick(
        &mut pair.dbs[0],
        "a",
        &pair.factories[0],
        priory_runtime::clock::wall(),
        &mut None,
    )
    .unwrap();
    for message in published(&pair.dbs[0]) {
        pair.publish(message, 0);
    }

    assert_eq!(
        spent(&costs(&pair.dbs[1])),
        (6.0, vec![("a".to_owned(), 6.0)])
    );
}
