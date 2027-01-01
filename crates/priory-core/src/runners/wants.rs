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

/// How long after its last want a runner sends the next.
pub(crate) const RENEW: SignedDuration = SignedDuration::from_mins(2);
/// How long a reader takes a want as live: longer than `RENEW`, so steady room never lapses.
pub(crate) const LIFE: SignedDuration = SignedDuration::from_mins(3);
/// How long a runner whose checks failed waits before it checks again.
const RETRY: SignedDuration = SignedDuration::from_secs(30);

/// When this daemon last queued a want, and when its checks last failed since.
#[derive(Default)]
pub(crate) struct Wanting {
    last: Option<Timestamp>,
    failed: Option<Timestamp>,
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
    /// Whether a want may go out at `at`: the factory has several runners, the last want is `RENEW`
    /// old, and the checks did not fail in the last `RETRY`. A time later than `at` means the clock
    /// stepped back, so it holds nothing back.
    pub(crate) fn due(&self, factory: &Factory, at: Timestamp) -> bool {
        let past = |since: Timestamp, wait: SignedDuration| since > at || at >= since + wait;
        factory.runners.len() > 1
            && self.last.is_none_or(|last| past(last, RENEW))
            && self.failed.is_none_or(|failed| past(failed, RETRY))
    }

    /// Queues a want for `me` when the queue started nothing, no task waits for room, the default
    /// agent fits, no pause, usage cap or factory spend cap holds, and `due` holds. Returns whether
    /// it queued one.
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
        let Some(room) = room(db, factory, &now)? else {
            self.failed = Some(at);
            return Ok(false);
        };
        // Named by the second, so a daemon that restarts sends a want the log keeps.
        let second = at.as_second();
        let id = uuid::Uuid::new_v5(&super::IDS, format!("want/{me}/{second}").as_bytes());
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
            &stamped(WANTED, data, &format!("wanted/{me}/{second}"))
                .subject(me)
                .time(at),
        )?;
        tx.commit()?;
        (self.last, self.failed) = (Some(at), None);
        Ok(true)
    }
}

/// The want's room, or `None` when a check fails. The cheapest checks go first.
fn room(db: &Connection, factory: &Factory, now: &Now) -> rusqlite::Result<Option<Value>> {
    let (Some(waiting), Ok(measured)) = (now.waiting, now.room) else {
        return Ok(None);
    };
    if waiting.values().any(|count| *count > 0)
        || crate::room::wait(measured, now.share, now.promised, crate::room::need(None)).is_some()
        || held_back(db, factory)?.is_some()
    {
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

/// What holds every new task back on this runner, if anything: a pause, a usage cap or the
/// factory's spend cap, as words after the runner's name.
pub(super) fn held_back(db: &Connection, factory: &Factory) -> rusqlite::Result<Option<String>> {
    if crate::state::paused(db)?.is_some() {
        return Ok(Some("is paused".to_owned()));
    }
    let usage = crate::plan_usage::verdicts(factory);
    if usage
        .iter()
        .any(|(_, verdict)| matches!(verdict, crate::plan_usage::Verdict::Holds { .. }))
    {
        return Ok(Some("meets a usage cap".to_owned()));
    }
    let book = crate::spend::Book::new(factory);
    if crate::spend::at_cap(db, &book)?.contains(&crate::spend::Scope::Factory) {
        return Ok(Some("meets the factory's spend cap".to_owned()));
    }
    Ok(None)
}

/// The lanes, triggers and batches this runner cannot start a new task of now.
fn full(db: &Connection, factory: &Factory) -> rusqlite::Result<Value> {
    let at = priory_intake::intake::now().unwrap_or_else(|_| priory_runtime::clock::wall());
    let mut lanes = Vec::new();
    let mut review_lanes = Vec::new();
    for (name, lane) in &factory.lanes().lane {
        if let Some(max) = lane.cap(at)
            && crate::state::running_in(db, "lane", name)? >= i64::from(max)
        {
            lanes.push(name.clone());
        }
    }
    // The review limit holds a lane only while some of its pull requests are open, so these are
    // every lane it can hold, a lane `lanes.toml` lacks and the tasks with no lane included.
    let reviewed: Vec<Option<String>> = db
        .prepare(
            "SELECT DISTINCT tasks.lane FROM pull_requests JOIN tasks ON tasks.id = pull_requests.task
             WHERE pull_requests.state = 'open' ORDER BY tasks.lane",
        )?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let mut review_no_lane = false;
    for lane in reviewed {
        if crate::review::waits(db, factory, (lane.as_deref(), None, None))?.is_some() {
            match lane {
                Some(lane) => review_lanes.push(lane),
                None => review_no_lane = true,
            }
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
    // A batch's id is this machine's own row, so the want names it by its key.
    let batches: Vec<(i64, String)> = db
        .prepare(
            "SELECT DISTINCT batches.id, batches.key FROM tasks
             JOIN batches ON batches.id = tasks.batch
             WHERE tasks.state IN ('queued', 'ready') ORDER BY batches.key",
        )?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut review_batches = Vec::new();
    for (batch, key) in batches {
        if crate::review::batch_waits(db, factory, batch)?.is_some() {
            review_batches.push(key);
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
        "review_no_lane": review_no_lane,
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

/// Whether the newest alive message of `runner` this machine read names `feature`.
pub(crate) fn has(tx: &Connection, runner: &str, feature: &str) -> rusqlite::Result<bool> {
    tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM runner_features, json_each(features)
           WHERE runner = ?1 AND json_each.value = ?2)",
        [runner, feature],
        |row| row.get(0),
    )
}

/// Where `priory runners` runs: this machine's runner, if it has a runner file, whether its daemon
/// runs, and the time now.
pub struct Here<'a> {
    pub runner: Option<&'a str>,
    pub daemon: bool,
    pub now: Timestamp,
}

/// Why this machine cannot tell any runner's room, if it cannot: it keeps no wants.
fn unknown(factory: &Factory, here: &Here) -> Option<&'static str> {
    if factory.runners.len() < 2 {
        Some("a factory of one runner sends no wants")
    } else if here
        .runner
        .is_none_or(|me| !factory.runners.contains_key(me))
    {
        Some("a view-only machine keeps no wants")
    } else {
        None
    }
}

/// Every runner file's lease, features and newest want, for `priory runners`. Ages count from log
/// time, the newest alive message this machine read, while its daemon runs and reaches the log, and
/// from now otherwise: log time stops while the log is cut. A want `LIFE` old or older reads as no room. `room` is null where this machine cannot
/// tell, with the reason in `unknown`.
pub fn listing(db: &Connection, factory: &Factory, here: &Here) -> rusqlite::Result<Value> {
    let log: Option<i64> = db.query_row("SELECT max(alive) FROM leases", [], |row| row.get(0))?;
    let cut: bool = db.query_row("SELECT EXISTS (SELECT 1 FROM log_link)", [], |row| {
        row.get(0)
    })?;
    let now = match here.daemon && !cut {
        true => log,
        false => Some(here.now.as_second()),
    };
    let unknown = unknown(factory, here);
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
        let want = want.filter(|_| unknown.is_none()).and_then(|(time, data)| {
            let time: Timestamp = time.parse().ok()?;
            let data: Value = serde_json::from_str(&data).ok()?;
            let age = now.map_or(0, |now| (now - time.as_second()).max(0));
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
        let room = match unknown {
            Some(_) => Value::Null,
            None => json!(want.as_ref().is_some_and(|want| want["live"] == true)),
        };
        let alive = alive.and_then(|alive| Timestamp::from_second(alive).ok());
        runners.push(json!({
            "runner": name,
            "alive": alive.map(|alive| alive.to_string()),
            "alive_age_seconds": alive.zip(now).map(|(alive, now)| (now - alive.as_second()).max(0)),
            "features": features,
            "room": room,
            "want": want,
        }));
    }
    Ok(json!({ "runners": runners, "unknown": unknown }))
}

#[cfg(test)]
mod tests;
