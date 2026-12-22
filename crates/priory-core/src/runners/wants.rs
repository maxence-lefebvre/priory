//! Each runner's room on the log: the want it sends while it could start one more task now, and the
//! features its alive message names. Nothing answers a want yet. See `docs/design/runner-moves.md`.

use super::{Trace, send, stamped};
use crate::room::{Need, Share};
use jiff::{SignedDuration, Timestamp};
use priory_factory::factory::Factory;
use priory_intake::intake::RUNNER_WANTED as WANTED;
use priory_runtime::room::Room;
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;

/// How long after its last want a runner sends the next, and how long a reader takes one as live.
pub(crate) const LIFE: SignedDuration = SignedDuration::from_mins(2);

/// When this daemon last queued a want.
#[derive(Default)]
pub(crate) struct Wanting {
    last: Option<Timestamp>,
}

/// What the tick knows of the queue and the machine when it may want.
pub(crate) struct Now<'a> {
    /// What each room resource holds back: `None` when the pass stopped short of the queue.
    pub waiting: Option<&'a BTreeMap<&'static str, u64>>,
    pub room: &'a Result<Room, String>,
    pub share: &'a Share,
    pub promised: Need,
}

impl Wanting {
    /// Whether a want may go out at `at`: the factory has several runners and the last is `LIFE` old.
    pub(crate) fn due(&self, factory: &Factory, at: Timestamp) -> bool {
        factory.runners.len() > 1 && self.last.is_none_or(|last| at >= last + LIFE)
    }

    /// Queues a want for `me` when the queue started nothing, no task waits for room, no pause, usage
    /// cap or factory spend cap holds, the default agent fits, and the last want is `LIFE` old.
    /// Returns whether it queued one.
    pub(crate) fn tick(
        &mut self,
        db: &mut Connection,
        factory: &Factory,
        me: &str,
        home: &Path,
        at: Timestamp,
        now: Now,
    ) -> rusqlite::Result<bool> {
        if !self.due(factory, at) {
            return Ok(false);
        }
        let Some(room) = room(db, factory, me, &now)? else {
            return Ok(false);
        };
        let slot = at.as_second().div_euclid(LIFE.as_secs());
        let id = uuid::Uuid::new_v5(&super::IDS, format!("want/{me}/{slot}").as_bytes());
        let data = json!({
            "runner": me,
            "want": id.to_string(),
            "room": room,
            "full": full(db, factory)?,
            "clones": clones(home),
        });
        let tx = db.transaction()?;
        send(
            &tx,
            &stamped(WANTED, data, &format!("wanted/{me}/{slot}"))
                .subject(me)
                .time(at),
        )?;
        tx.commit()?;
        self.last = Some(at);
        Ok(true)
    }
}

/// The want's room, or `None` when a check fails.
fn room(
    db: &Connection,
    factory: &Factory,
    me: &str,
    now: &Now,
) -> rusqlite::Result<Option<Value>> {
    let Some(waiting) = now.waiting else {
        return Ok(None);
    };
    if waiting.values().any(|count| *count > 0) || crate::state::paused(db)?.is_some() {
        return Ok(None);
    }
    if crate::starts::Checks::new(db, factory, Some(me))?
        .usage_holds()
        .is_some()
    {
        return Ok(None);
    }
    let book = crate::spend::Book::new(factory);
    if crate::spend::at_cap(db, &book)?.contains(&crate::spend::Scope::Factory) {
        return Ok(None);
    }
    let Ok(measured) = now.room else {
        return Ok(None);
    };
    if crate::room::wait(measured, now.share, now.promised, crate::room::need(None)).is_some() {
        return Ok(None);
    }
    let (memory, disk, load, ceiling) = crate::room::left(measured, now.share, now.promised);
    Ok(Some(json!({
        "memory_gb": memory,
        "disk_gb": disk,
        "load": load,
        "ceiling": ceiling,
    })))
}

/// The lanes, triggers and batches this runner cannot start a new task of now.
fn full(db: &Connection, factory: &Factory) -> rusqlite::Result<Value> {
    let at = priory_intake::intake::now().unwrap_or_else(|_| Timestamp::now());
    let mut lanes = Vec::new();
    let mut review_lanes = Vec::new();
    for (name, lane) in &factory.lanes().lane {
        if lane.cap(at).is_some_and(|max| {
            crate::state::running_in(db, "lane", name).is_ok_and(|running| running >= max.into())
        }) {
            lanes.push(name.clone());
        }
        if crate::review::waits(db, factory, (Some(name), None, None))?.is_some() {
            review_lanes.push(name.clone());
        }
    }
    let mut triggers = Vec::new();
    for (name, trigger) in &factory.triggers {
        if let Some(max) = trigger.value.max_running
            && crate::state::running_in(db, "trigger", name)? >= i64::from(max)
        {
            triggers.push(name.clone());
        }
    }
    let batches: Vec<i64> = db
        .prepare(
            "SELECT DISTINCT batch FROM tasks
             WHERE batch IS NOT NULL AND state IN ('queued', 'ready') ORDER BY batch",
        )?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let mut review_batches = Vec::new();
    for batch in batches {
        if crate::review::batch_waits(db, factory, batch)?.is_some() {
            review_batches.push(batch);
        }
    }
    let (mut spend_lanes, mut spend_triggers) = (Vec::new(), Vec::new());
    for scope in crate::spend::at_cap(db, &crate::spend::Book::new(factory))? {
        match scope {
            crate::spend::Scope::Lane(lane) => spend_lanes.push(lane),
            crate::spend::Scope::Trigger(trigger) => spend_triggers.push(trigger),
            crate::spend::Scope::Factory => {}
        }
    }
    spend_lanes.sort();
    spend_triggers.sort();
    Ok(json!({
        "lanes": lanes,
        "triggers": triggers,
        "review_lanes": review_lanes,
        "review_batches": review_batches,
        "spend_lanes": spend_lanes,
        "spend_triggers": spend_triggers,
    }))
}

/// The repositories cloned under `home`'s `repos` folder, as `owner/name`.
fn clones(home: &Path) -> Vec<String> {
    let folders = |dir: &Path| -> Vec<(String, std::path::PathBuf)> {
        let mut found: Vec<_> = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
            .map(|entry| {
                (
                    entry.file_name().to_string_lossy().into_owned(),
                    entry.path(),
                )
            })
            .collect();
        found.sort();
        found
    };
    let mut clones = Vec::new();
    for (owner, dir) in folders(&home.join("repos")) {
        for (name, clone) in folders(&dir) {
            if clone.join(".git").exists() {
                clones.push(format!("{owner}/{name}"));
            }
        }
    }
    clones
}

/// Keeps a runner's want as its newest, with one write and no inbox row: a log read again writes
/// the same row. A want of a runner the factory lacks, or in a factory of one runner, writes
/// nothing.
pub(crate) fn read(
    tx: &Transaction,
    message: &herdr_bus::Message,
    trace: &Trace,
) -> rusqlite::Result<()> {
    let Some(runner) = message.data["runner"].as_str().filter(|runner| {
        trace.factory.runners.len() > 1 && trace.factory.runners.contains_key(*runner)
    }) else {
        return Ok(());
    };
    tx.execute(
        "INSERT INTO runner_wants (runner, want, time, data) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT (runner) DO UPDATE SET want = excluded.want, time = excluded.time,
           data = excluded.data
         WHERE julianday(excluded.time) > julianday(runner_wants.time)",
        params![
            runner,
            message.data["want"].as_str().unwrap_or_default(),
            message.time.to_string(),
            message.data.to_string()
        ],
    )
    .map(drop)
}

/// Keeps the features of `runner`'s newest alive message; one without the field names none.
pub(crate) fn features(tx: &Transaction, runner: &str, data: &Value) -> rusqlite::Result<()> {
    let features: Vec<&str> = data["features"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    if features.is_empty() {
        return tx
            .execute("DELETE FROM runner_features WHERE runner = ?1", [runner])
            .map(drop);
    }
    tx.execute(
        "INSERT INTO runner_features (runner, features) VALUES (?1, ?2)
         ON CONFLICT (runner) DO UPDATE SET features = excluded.features
         WHERE runner_features.features IS NOT excluded.features",
        params![runner, json!(features).to_string()],
    )
    .map(drop)
}

/// Every runner file's lease, features and newest want, for `priory runners`. Log time is the
/// newest alive message this machine read: a want older than `LIFE` before it reads as no room.
pub fn listing(db: &Connection, factory: &Factory) -> rusqlite::Result<Value> {
    let log: Option<i64> = db.query_row("SELECT max(alive) FROM leases", [], |row| row.get(0))?;
    let mut runners = Vec::new();
    for name in factory.runners.keys() {
        let alive: Option<i64> = db
            .query_row(
                "SELECT alive FROM leases WHERE runner = ?1",
                [name],
                |row| row.get(0),
            )
            .optional()?;
        let features: Vec<String> = db
            .query_row(
                "SELECT features FROM runner_features WHERE runner = ?1",
                [name],
                |row| row.get::<_, String>(0),
            )
            .optional()?
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        let want: Option<(String, String)> = db
            .query_row(
                "SELECT time, data FROM runner_wants WHERE runner = ?1",
                [name],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let want = want.and_then(|(time, data)| {
            let time: Timestamp = time.parse().ok()?;
            let data: Value = serde_json::from_str(&data).ok()?;
            let age = log.map_or(0, |log| (log - time.as_second()).max(0));
            Some(json!({
                "want": data["want"],
                "time": time.to_string(),
                "age_seconds": age,
                "live": age < LIFE.as_secs(),
                "room": data["room"],
                "full": data["full"],
                "clones": data["clones"],
            }))
        });
        let alive = alive.and_then(|alive| Timestamp::from_second(alive).ok());
        runners.push(json!({
            "runner": name,
            "alive": alive.map(|alive| alive.to_string()),
            "alive_age_seconds": alive.zip(log).map(|(alive, log)| (log - alive.as_second()).max(0)),
            "features": features,
            "room": want.as_ref().is_some_and(|want| want["live"] == true),
            "want": want,
        }));
    }
    Ok(json!({ "runners": runners }))
}

#[cfg(test)]
mod tests;
