//! Helpers the tests of every file of this module share.

use super::tick;
use priory_factory::abbots::Abbot;
use priory_factory::factory::{Factory, Loaded, Price};
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::path::Path;

pub(super) const NOW: &str = "2026-12-19T12:00:00Z";

/// A factory with the abbot Lookout under `caps`, and tokens priced at $1 per million in and out.
pub(super) fn factory(caps: Value) -> Factory {
    let abbot: Abbot = serde_json::from_value(json!({
        "name": "Lookout", "agent": "a", "lane": "me/lookout", "caps": caps,
    }))
    .unwrap();
    let mut factory = Factory::default();
    factory.abbots.insert(
        "lookout".into(),
        Loaded {
            file: "abbots/lookout.toml".into(),
            value: abbot,
            lines: Default::default(),
        },
    );
    let price = Price {
        input: 1.0,
        output: 1.0,
        cache_read: 0.0,
        cache_write: 0.0,
        cache_write_1h: None,
    };
    factory.prices.insert("m1".into(), price);
    factory
}

/// Task `id` of Lookout: a wake, or a worker with trigger `cli`, in `state`.
pub(super) fn task(db: &Connection, id: i64, trigger: &str, state: &str) {
    db.execute(
        "INSERT INTO tasks (id, key, workflow, step, state, band, lane, lane_derived, trigger, source, entered, labels)
         VALUES (?1, 'k' || ?1, 'w', 's', ?3, 'now', 'me/lookout', 0, ?2, 's', 'now', '{\"abbot\":\"lookout\"}')",
        params![id, trigger, state],
    )
    .unwrap();
}

/// A model step of task `task` at `time` that spent `dollars`.
pub(super) fn spent(db: &Connection, task: i64, time: &str, dollars: f64) {
    let data = json!({ "task": task.to_string(), "decider": "model", "model": "m1",
        "tokens": { "input": (dollars * 1_000_000.0) as i64 } });
    db.execute(
        "INSERT INTO trace (id, type, time, event)
         VALUES (lower(hex(randomblob(16))), 'factory.step.ended', ?1, json_object('data', json(?2)))",
        params![time, data.to_string()],
    )
    .unwrap();
}

/// Adds `dollars` to the open step of task `task`, as a read of its transcript does, read at `time`.
pub(super) fn open(db: &Connection, task: i64, time: &str, dollars: f64) {
    db.execute(
        "UPDATE tasks SET model = 'm1', tokens = json_object(
           'input', coalesce(json_extract(tokens, '$.input'), 0) + ?2) WHERE id = ?1",
        params![task, (dollars * 1_000_000.0) as i64],
    )
    .unwrap();
    db.execute(
        "UPDATE step_tokens SET time = ?2
         WHERE rowid = (SELECT max(rowid) FROM step_tokens WHERE task = ?1)",
        params![task, time],
    )
    .unwrap();
}

pub(super) fn sampled(db: &Connection, at: &str, used: f64, resets_at: &str) {
    db.execute(
        "INSERT INTO usage_samples (at, used, resets_at) VALUES (?1, ?2, ?3)",
        params![at, used, resets_at],
    )
    .unwrap();
}

/// Lookout under `burn = 1.0` spent $1.20 in the last hour, with wake 2 asleep on a daemon
/// wait, and a tick tripped its breaker.
pub(super) fn tripped() -> (Connection, Factory) {
    let mut db = crate::state::memory();
    let factory = factory(json!({ "burn": 1.0 }));
    task(&db, 1, "alerts", "done");
    spent(&db, 1, "2026-12-19T11:50:00.000Z", 1.2);
    task(&db, 2, "alerts", "asleep");
    db.execute_batch(
        "INSERT INTO runs (id, task, step, tmux, session, ended) VALUES (1, 2, 's', 'priory-2', 's', 'now');
         INSERT INTO waits (task, run, kind, resource, daemon) VALUES (2, 1, 'checks', 'github:o/r#1', 1);",
    )
    .unwrap();
    tick(
        &mut db,
        &factory,
        Path::new("/nonexistent"),
        NOW.parse().unwrap(),
    )
    .unwrap();
    (db, factory)
}
