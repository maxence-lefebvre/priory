//! The requests a server stores when it takes a webhook delivery for a trigger with a `pre`
//! script, and the pool that runs their scripts after the reply: one trigger's in the order
//! stored, and several triggers' at once.

use crate::{post, state};
use priory_factory::factory::Factory;
use priory_factory::factory::{EventLog, Trigger};
use priory_intake::beside::Pool;
use priory_intake::intake::OUTPUT;
use priory_intake::log;
use priory_intake::pre::{self, Pending};
use rusqlite::{Connection, params};
use std::collections::{BTreeMap, HashSet};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// How long the queue waits for a new request before it looks at the state again.
const IDLE: Duration = Duration::from_secs(5);

/// Makes this process store each webhook request whose trigger has a `pre` script, and starts the
/// thread that runs them. Requests a stopped server left are run first, even when no trigger has a
/// `pre` script any more.
pub fn start(factory: &Factory) {
    if factory
        .triggers
        .values()
        .filter(|trigger| trigger.value.source != "cli")
        .all(|trigger| trigger.value.pre.is_none())
        && !stored()
    {
        return;
    }
    let (wake, woken) = channel::<()>();
    pre::configure(pre::Context {
        dir: factory.dir.clone(),
        bands: factory.bands().into_iter().map(str::to_owned).collect(),
        report: Box::new(report),
        store: Some(Box::new(move |pending: &Pending| {
            let db = state::open()?;
            store(&db, pending).map_err(|error| format!("store a pending request: {error}"))?;
            let _ = wake.send(());
            Ok(())
        })),
        beside: None,
    });
    let queue = Queue {
        triggers: factory
            .triggers
            .iter()
            .map(|(name, trigger)| (name.clone(), trigger.value.clone()))
            .collect(),
        event_log: factory.log().clone(),
        pool: Pool::new(factory.pre_scripts()),
        running: Arc::default(),
    };
    std::thread::spawn(move || drain(&queue, &woken));
}

/// Records a `pre` script's outcome on the desk.
fn report(trigger: &str, failure: Option<&str>) {
    let recorded = state::open().and_then(|mut db| post::pre_ran(&mut db, trigger, failure));
    if let Err(error) = recorded {
        eprintln!("priory: report the pre script of trigger {trigger}: {error}");
    }
}

/// Stores `pending` once, under its request's id.
pub fn store(db: &Connection, pending: &Pending) -> rusqlite::Result<()> {
    let text = serde_json::to_string(pending).expect("a pending request serializes");
    db.execute(
        "INSERT OR IGNORE INTO pending_requests (id, pending) VALUES (?1, ?2)",
        params![pending.request.id.to_string(), text],
    )?;
    Ok(())
}

/// Whether the state file holds a request a stopped server left. An error counts as one, so the
/// thread that runs them starts and reports it.
fn stored() -> bool {
    state::open()
        .and_then(|db| {
            db.query_row(
                "SELECT EXISTS (SELECT 1 FROM pending_requests)",
                [],
                |row| row.get(0),
            )
            .map_err(|error| error.to_string())
        })
        .unwrap_or(true)
}

/// Every stored request, oldest first, each with why its row does not parse, if it does not.
fn all(db: &Connection) -> rusqlite::Result<Vec<(i64, Result<Pending, String>)>> {
    let mut statement = db.prepare("SELECT seq, pending FROM pending_requests ORDER BY seq")?;
    let rows = statement.query_map([], |row| {
        Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
    })?;
    rows.map(|row| {
        row.map(|(seq, text)| {
            let pending = serde_json::from_str(&text).map_err(|error| error.to_string());
            (seq, pending)
        })
    })
    .collect()
}

/// What the pool's jobs share.
struct Queue {
    triggers: BTreeMap<String, Trigger>,
    event_log: EventLog,
    pool: Pool,
    /// The rows a job holds, so a drain does not queue them again.
    running: Arc<Mutex<HashSet<i64>>>,
}

fn drain(queue: &Queue, woken: &Receiver<()>) {
    loop {
        if let Err(error) = run_all(queue) {
            eprintln!("priory: pending requests: {error}");
        }
        for error in queue.pool.take_errors() {
            eprintln!("priory: pending requests: {error}");
        }
        if woken.recv_timeout(IDLE) == Err(RecvTimeoutError::Disconnected) {
            return;
        }
    }
}

/// Queues each stored request no job holds yet, by its trigger: the job runs the script,
/// publishes what it decided and forgets the request. A row that does not parse is deleted.
fn run_all(queue: &Queue) -> Result<(), String> {
    let db = state::open()?;
    for (seq, pending) in all(&db).map_err(|error| error.to_string())? {
        if !lock(&queue.running).insert(seq) {
            continue;
        }
        // A row an older Priory wrote, or a broken one, would hold every later request behind it.
        let pending = match pending {
            Ok(pending) => pending,
            Err(error) => {
                lock(&queue.running).remove(&seq);
                post::report(
                    &db,
                    "priory",
                    &format!("dropped a stored webhook request that does not parse: {error}"),
                )?;
                db.execute("DELETE FROM pending_requests WHERE seq = ?1", [seq])
                    .map_err(|error| error.to_string())?;
                continue;
            }
        };
        // A trigger removed since: its request as the server built it.
        let trigger = queue.triggers.get(&pending.trigger).cloned();
        let (event_log, running) = (queue.event_log.clone(), Arc::clone(&queue.running));
        let key = pending.trigger.clone();
        queue.pool.submit(
            &key,
            Box::new(move || {
                let _held = Held { running, seq };
                decide(&pending, trigger.as_ref(), &event_log, seq)
            }),
        );
    }
    Ok(())
}

/// Runs one stored request's script, publishes what it decided and deletes its row.
fn decide(
    pending: &Pending,
    trigger: Option<&Trigger>,
    event_log: &EventLog,
    seq: i64,
) -> Result<(), String> {
    let decided = match trigger {
        Some(trigger) => pre::run_pending(pending, trigger)?,
        None => pending.request.clone(),
    };
    let bus = log::open(event_log).map_err(|error| error.to_string())?;
    bus.publish(OUTPUT, &decided)
        .map_err(|error| format!("publish on {OUTPUT}: {error}"))?;
    state::open()?
        .execute("DELETE FROM pending_requests WHERE seq = ?1", [seq])
        .map_err(|error| error.to_string())?;
    Ok(())
}

/// A row a job holds: dropping it, even in a panic, lets the next drain queue the row again.
struct Held {
    running: Arc<Mutex<HashSet<i64>>>,
    seq: i64,
}

impl Drop for Held {
    fn drop(&mut self) {
        lock(&self.running).remove(&self.seq);
    }
}

fn lock(running: &Mutex<HashSet<i64>>) -> std::sync::MutexGuard<'_, HashSet<i64>> {
    running
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_job_that_panics_releases_its_row_for_the_next_drain() {
        let pool = Pool::new(1);
        let running: Arc<Mutex<HashSet<i64>>> = Arc::default();
        lock(&running).insert(7);
        let held = Held {
            running: Arc::clone(&running),
            seq: 7,
        };
        pool.submit(
            "sentry-errors",
            Box::new(move || {
                let _held = held;
                panic!("the script runner panicked")
            }),
        );
        pool.wait();
        assert_eq!(pool.take_errors(), ["a job of sentry-errors panicked"]);
        assert!(lock(&running).is_empty());
    }
}
