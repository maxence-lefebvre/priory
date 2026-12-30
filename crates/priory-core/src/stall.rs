use crate::room::Short;
use jiff::{SignedDuration, Timestamp};
use priory_factory::factory::SWEEP;
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use serde_json::{Value, json};
use std::path::Path;
use std::time::Duration;

/// The trigger a sweeper task names. No trigger file has a `/` in its name, so none collides.
pub const TRIGGER: &str = "priory/sweep";
/// The key of every sweeper task, so at most one is active.
const KEY: &str = "priory:sweep";

/// Opens, updates or ends the queue's stall: its head waits for room. A stall keeps its start while
/// the same resource is short, whichever task heads the queue.
pub(crate) fn record(db: &Connection, stall: Option<(i64, &Short)>) -> rusqlite::Result<()> {
    // Each write reads first, so a pass that finds the stall as it was takes no write lock.
    let end = |resource: Option<&str>| {
        crate::state::update_any(
            db,
            "stalls",
            "ended = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')",
            "ended IS NULL AND resource IS NOT ?1",
            params![resource],
        )
    };
    let Some((task, short)) = stall else {
        end(None)?;
        return Ok(());
    };
    end(Some(short.resource))?;
    // Writing only a change keeps the state revision still while the queue stays stalled.
    crate::state::update_any(
        db,
        "stalls",
        "task = ?1, missing = ?2",
        "ended IS NULL AND (task IS NOT ?1 OR missing IS NOT ?2)",
        params![task, short.missing],
    )?;
    let open: bool = db.query_row(
        "SELECT EXISTS (SELECT 1 FROM stalls WHERE ended IS NULL)",
        [],
        |row| row.get(0),
    )?;
    if !open {
        db.execute(
            "INSERT INTO stalls (resource, missing, task) VALUES (?1, ?2, ?3)",
            params![short.resource, short.missing, task],
        )?;
    }
    Ok(())
}

/// How long the queue stays stalled before its desk row turns from a warning into an alarm.
pub(crate) const ALARM_AFTER: SignedDuration = SignedDuration::from_mins(5);

/// The time a stall's age is measured at: `PRIORY_NOW` when set, so a test can stand at any time.
pub(crate) fn clock() -> Timestamp {
    priory_intake::intake::now().unwrap_or_else(|_| priory_runtime::clock::wall())
}

/// The start a stall has when it turns an alarm at `now`, as `stalls.since` stores it.
fn alarm_since(now: Timestamp) -> String {
    (now - ALARM_AFTER)
        .strftime("%Y-%m-%dT%H:%M:%SZ")
        .to_string()
}

/// Turns each unacknowledged `stall` desk item that lasted `ALARM_AFTER` at `now`, and each
/// unacknowledged `jam` item, which the desk lists only once it is an alarm, into an alarm. An
/// acknowledged stall or jam stays a warning.
pub(crate) fn escalate(items: &mut [Value], now: Timestamp) {
    for item in items
        .iter_mut()
        .filter(|item| item["kind"] == "jam" && item["acknowledged_by"].is_null())
    {
        item["priority"] = json!("alarm");
    }
    let since = alarm_since(now);
    for item in items
        .iter_mut()
        .filter(|item| item["kind"] == "stall" && item["acknowledged_by"].is_null())
    {
        if item["since"]
            .as_str()
            .is_some_and(|start| start <= since.as_str())
        {
            item["priority"] = json!("alarm");
        }
    }
}

/// Records the open stall as an alarm once it lasted `ALARM_AFTER` at `now` unacknowledged, and
/// queues its one push, the only stall row `push::notice` sends. The record outlives a restart, so
/// the stall's push is queued once. An acknowledged stall records and queues nothing.
pub(crate) fn alarm(db: &Connection, now: Timestamp) -> rusqlite::Result<()> {
    let due = |db: &Connection| -> rusqlite::Result<Option<i64>> {
        db.query_row(
            "SELECT id FROM stalls WHERE ended IS NULL AND since <= ?1
               AND NOT EXISTS (SELECT 1 FROM stall_alarms WHERE stall = stalls.id)
               AND NOT EXISTS (SELECT 1 FROM acks WHERE acks.kind = 'stall'
                 AND acks.item = CAST(stalls.id AS TEXT) AND acks.mark = stalls.since)",
            [alarm_since(now)],
            |row| row.get(0),
        )
        .optional()
    };
    // Read first, so a pass with no alarm due takes no write lock.
    if due(db)?.is_none() {
        return Ok(());
    }
    let tx = Transaction::new_unchecked(db, TransactionBehavior::Immediate)?;
    let Some(stall) = due(&tx)? else {
        return tx.commit();
    };
    let queued = tx.execute(
        "INSERT INTO push_queue (kind, item, state) SELECT 'alarm', ?1, 'stall'
         WHERE EXISTS (SELECT 1 FROM push_subscriptions)",
        [stall],
    )?;
    tx.execute(
        "INSERT INTO stall_alarms (stall, at, row) VALUES (?1, ?2, ?3)",
        params![
            stall,
            now.strftime("%Y-%m-%dT%H:%M:%SZ").to_string(),
            (queued > 0).then(|| tx.last_insert_rowid())
        ],
    )?;
    tx.commit()
}

/// The stall line `desk --json` keeps; `priory desk` and the web Desk show the `stall` row instead.
pub fn banner(db: &Connection) -> rusqlite::Result<Option<String>> {
    db.query_row(
        "SELECT 'stalled since ' || since || ': short of ' || resource || ' by ' || missing
           || '; task ' || task || ' waits for room'
         FROM stalls WHERE ended IS NULL",
        [],
        |row| row.get(0),
    )
    .optional()
}

/// The open stall whose scripts have not started, marking them started.
pub(crate) fn unswept(db: &Connection) -> rusqlite::Result<Option<(i64, String)>> {
    let open: bool = db.query_row(
        "SELECT EXISTS (SELECT 1 FROM stalls WHERE ended IS NULL AND scripts IS NULL)",
        [],
        |row| row.get(0),
    )?;
    if !open {
        return Ok(None);
    }
    db.query_row(
        "UPDATE stalls SET scripts = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')
         WHERE ended IS NULL AND scripts IS NULL RETURNING id, resource",
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
    .optional()
}

/// Records a script as started, for `stall` or, without one, on its schedule.
pub(crate) fn started(db: &Connection, stall: Option<i64>, script: &str) -> rusqlite::Result<i64> {
    db.execute(
        "INSERT INTO sweeps (stall, script) VALUES (?1, ?2)",
        params![stall, script],
    )?;
    Ok(db.last_insert_rowid())
}

/// Gives `stall` the run of `script` that still runs, if any, so the script never runs twice at
/// once and the stall waits for that run.
pub(crate) fn adopt(db: &Connection, stall: i64, script: &str) -> rusqlite::Result<bool> {
    Ok(db.execute(
        "UPDATE sweeps SET stall = ?1 WHERE script = ?2 AND ended IS NULL",
        params![stall, script],
    )? > 0)
}

/// Whether `script` is due on its schedule: no run of it runs, and its last run, a stall's
/// included, started `every` ago or none is on record.
pub(crate) fn due(db: &Connection, script: &str, every: Duration) -> rusqlite::Result<bool> {
    db.query_row(
        "SELECT NOT EXISTS (SELECT 1 FROM sweeps WHERE script = ?1 AND ended IS NULL)
           AND coalesce((SELECT max(started) FROM sweeps WHERE script = ?1)
             <= strftime('%Y-%m-%dT%H:%M:%SZ', 'now', ?2), 1)",
        params![script, format!("-{} seconds", every.as_secs())],
        |row| row.get(0),
    )
}

/// Records the process group of a running script and its start time, so a restarted daemon kills it
/// and never a process that reused its pid.
pub(crate) fn spawned(
    db: &Connection,
    sweep: i64,
    pid: u32,
    started: Option<i64>,
) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE sweeps SET pid = ?2, pid_started = ?3 WHERE id = ?1",
        params![sweep, pid, started],
    )?;
    Ok(())
}

/// Forgets the ended scheduled runs nothing reads: those before the script's latest, and a failed
/// one of a script no longer in `scheduled`, so it leaves the desk.
pub(crate) fn prune<'a>(
    db: &Connection,
    scheduled: impl Iterator<Item = &'a str>,
) -> rusqlite::Result<()> {
    let scheduled = serde_json::json!(scheduled.collect::<Vec<_>>()).to_string();
    const FORGOTTEN: &str = "FROM sweeps WHERE stall IS NULL AND ended IS NOT NULL
           AND (EXISTS (SELECT 1 FROM sweeps AS later
               WHERE later.script = sweeps.script AND later.id > sweeps.id)
             OR (status != 'exit 0' AND script NOT IN (SELECT value FROM json_each(?1))))";
    let any: bool = db.query_row(
        &format!("SELECT EXISTS (SELECT 1 {FORGOTTEN})"),
        [&scheduled],
        |row| row.get(0),
    )?;
    if any {
        db.execute(&format!("DELETE {FORGOTTEN}"), [scheduled])?;
    }
    Ok(())
}

/// Records how a script ended. Once every script of its stall ended, the stall is swept.
pub(crate) fn ended(
    db: &Connection,
    sweep: i64,
    status: &str,
    output: &str,
) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE sweeps SET ended = strftime('%Y-%m-%dT%H:%M:%SZ', 'now'), status = ?2, output = ?3
         WHERE id = ?1",
        params![sweep, status, output],
    )?;
    swept(db)
}

/// Marks the open stall swept once its scripts started and none still runs.
pub(crate) fn swept(db: &Connection) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE stalls SET swept = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')
         WHERE ended IS NULL AND scripts IS NOT NULL AND swept IS NULL
           AND NOT EXISTS (SELECT 1 FROM sweeps WHERE stall = stalls.id AND ended IS NULL)",
        [],
    )?;
    Ok(())
}

/// A script's process group and its start time, which tells it from a process that reused its pid.
pub(crate) type Group = (u32, i64);

/// The scripts a stopped daemon left running, each with its process group and that group's start
/// time when both were recorded.
pub(crate) fn orphans(db: &Connection) -> rusqlite::Result<Vec<(i64, Option<Group>)>> {
    let mut statement =
        db.prepare("SELECT id, pid, pid_started FROM sweeps WHERE ended IS NULL")?;
    statement
        .query_map([], |row| {
            let pid: Option<u32> = row.get(1)?;
            Ok((row.get(0)?, pid.zip(row.get(2)?)))
        })?
        .collect()
}

/// Starts a sweeper task at `start` of the `sweep` workflow once the open stall has outlasted its
/// scripts by `after`, unless the stall has one. While a sweeper of an earlier stall is active, the
/// stall waits for it to end, then gets its own. Its source event carries the stall and each script's output, so its first prompt names them.
pub(crate) fn call_sweeper(
    db: &mut Connection,
    after: Duration,
    band: Option<&str>,
    start: &str,
    home: &Path,
) -> rusqlite::Result<()> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let due: Option<i64> = tx
        .query_row(
            "SELECT id FROM stalls WHERE ended IS NULL AND sweeper IS NULL
               AND swept <= strftime('%Y-%m-%dT%H:%M:%SZ', 'now', ?1)",
            [format!("-{} seconds", after.as_secs())],
            |row| row.get(0),
        )
        .optional()?;
    let Some(stall) = due else {
        return Ok(());
    };
    let active = tx
        .query_row(
            "SELECT 1 FROM tasks WHERE key = ?1 AND state NOT IN ('done', 'failed', 'dropped')",
            [KEY],
            |_| Ok(()),
        )
        .optional()?;
    if active.is_some() {
        return Ok(());
    }
    let source = uuid::Uuid::new_v4().to_string();
    tx.execute(
        "INSERT INTO tasks
           (key, workflow, step, state, band, lane, lane_derived, trigger, source, entered)
         VALUES (?1, ?2, ?3, 'queued', ?4, 'priory/sweep', 0, ?5, ?6,
           strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))",
        params![KEY, SWEEP, start, band, TRIGGER, source],
    )?;
    let task = tx.last_insert_rowid();
    tx.execute(
        "INSERT INTO owns (task, resource) VALUES (?1, ?2)",
        params![task, KEY],
    )?;
    tx.execute(
        "INSERT INTO inbox (id, type, time, data, links, task, outcome)
         SELECT ?2, 'priory.queue.stalled', strftime('%Y-%m-%dT%H:%M:%SZ', 'now'),
           json_object('resource', resource, 'missing', missing, 'since', since,
             'task', task, 'home', ?4, 'scripts', json((
               SELECT json_group_array(json_object('script', script, 'status', status,
                 'output', output))
               FROM (SELECT * FROM sweeps WHERE stall = ?1 ORDER BY id)))),
           '[]', ?3, 'created'
         FROM stalls WHERE id = ?1",
        params![stall, source, task, home.to_string_lossy()],
    )?;
    tx.execute(
        "UPDATE stalls SET sweeper = ?2 WHERE id = ?1",
        params![stall, task],
    )?;
    tx.commit()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SINCE: &str = "2026-11-17T10:00:00Z";

    fn at(offset: SignedDuration) -> Timestamp {
        SINCE.parse::<Timestamp>().unwrap() + offset
    }

    /// A task that waits for room, an open stall since `SINCE`, and a push subscription.
    fn stalled(db: &Connection) {
        db.execute_batch(&format!(
            "INSERT INTO tasks (id, key, workflow, step, state, trigger, source)
               VALUES (1, 'cli:a', 'build', 'code', 'queued', 'cli', 'a');
             INSERT INTO stalls (resource, missing, task, since) VALUES ('disk', '3 GB', 1, '{SINCE}');
             INSERT INTO push_subscriptions (endpoint, p256dh, auth) VALUES ('https://e', 'k', 'a');"
        ))
        .unwrap();
    }

    fn row(db: &Connection, now: Timestamp) -> Option<Value> {
        let home = std::env::temp_dir().join(format!("priory-stall-row-{}", std::process::id()));
        let desk = crate::listing::desk(db, &home, true, now).unwrap();
        desk["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["kind"] == "stall")
            .cloned()
    }

    /// The stall pushes queued by the alarm: `push_a_stall` also queues one at the stall's start,
    /// which sends nothing.
    fn pushes(db: &Connection) -> i64 {
        db.query_row(
            "SELECT count(*) FROM push_queue JOIN stall_alarms ON stall_alarms.row = push_queue.id",
            [],
            |row| row.get(0),
        )
        .unwrap()
    }

    #[test]
    fn a_stall_waits_on_a_person_unless_its_sweeper_is_still_at_work() {
        let db = crate::state::memory();
        stalled(&db);
        let party = |db: &Connection| row(db, at(ALARM_AFTER)).unwrap()["turn"]["party"].clone();
        assert_eq!(party(&db), "you", "no sweeper acts on it");

        db.execute_batch(
            "INSERT INTO tasks (id, key, workflow, step, state, trigger, source)
               VALUES (2, 'priory:sweep', 'sweep', 'sweep', 'running', 'priory/sweep', 's');
             UPDATE stalls SET sweeper = 2;",
        )
        .unwrap();
        assert_eq!(party(&db), "room");

        db.execute("UPDATE tasks SET state = 'failed' WHERE id = 2", [])
            .unwrap();
        assert_eq!(party(&db), "you", "its sweeper gave up");
    }

    #[test]
    fn a_stall_row_is_a_warning_then_an_alarm_after_5_minutes_and_ends_with_the_stall() {
        let db = crate::state::memory();
        stalled(&db);

        let early = row(&db, at(SignedDuration::from_secs(299))).unwrap();
        assert_eq!(
            (&early["priority"], &early["what"]),
            (
                &json!("warning"),
                &json!("short of disk by 3 GB; task 1 waits for room")
            )
        );
        let late = row(&db, at(ALARM_AFTER)).unwrap();
        assert_eq!(late["priority"], "alarm");
        let next = crate::listing::next(&db, at(ALARM_AFTER)).unwrap().unwrap();
        assert_eq!(
            (&next["kind"], &next["title"]),
            (
                &json!("stall"),
                &json!("the queue is stalled: short of disk")
            )
        );

        record(&db, None).unwrap();
        assert_eq!(row(&db, at(ALARM_AFTER)), None);
    }

    /// Acknowledges the open stall as `priory ack stall <id>` records it: its mark is its `since`.
    fn acknowledge(db: &Connection) {
        db.execute(
            "INSERT INTO acks (kind, item, mark, by, at) SELECT 'stall', CAST(id AS TEXT), since,
               'ana', since FROM stalls WHERE ended IS NULL",
            [],
        )
        .unwrap();
    }

    #[test]
    fn an_acknowledged_stall_stays_a_warning_and_queues_no_push() {
        let db = crate::state::memory();
        stalled(&db);
        acknowledge(&db);

        for minutes in [5, 6] {
            let now = at(SignedDuration::from_mins(minutes));
            alarm(&db, now).unwrap();
            let row = row(&db, now).unwrap();
            assert_eq!(
                (&row["priority"], &row["acknowledged_by"]),
                (&json!("warning"), &json!("ana")),
                "{minutes} minutes"
            );
        }
        assert_eq!(pushes(&db), 0);
        let alarms: i64 = db
            .query_row("SELECT count(*) FROM stall_alarms", [], |row| row.get(0))
            .unwrap();
        assert_eq!(alarms, 0, "an acknowledged stall records no alarm");
    }

    #[test]
    fn a_new_stall_after_an_acknowledged_one_escalates_and_pushes_once() {
        let db = crate::state::memory();
        stalled(&db);
        acknowledge(&db);
        db.execute_batch(
            "UPDATE stalls SET ended = '2026-11-17T10:01:00Z';
             INSERT INTO stalls (resource, missing, task, since)
               VALUES ('disk', '3 GB', 1, '2026-11-17T10:02:00Z');",
        )
        .unwrap();

        let now = at(SignedDuration::from_mins(7));
        alarm(&db, now).unwrap();
        alarm(&db, at(SignedDuration::from_mins(8))).unwrap();
        let row = row(&db, now).unwrap();
        assert_eq!(
            (&row["priority"], &row["acknowledged_by"]),
            (&json!("alarm"), &Value::Null)
        );
        assert_eq!(pushes(&db), 1);
    }

    #[test]
    fn a_stall_queues_one_push_once_it_is_an_alarm_across_a_restart() {
        let path =
            std::env::temp_dir().join(format!("priory-stall-push-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let db = crate::state::open_at(&path).unwrap();
        stalled(&db);

        alarm(&db, at(SignedDuration::from_secs(299))).unwrap();
        assert_eq!(pushes(&db), 0, "a warning sends nothing");
        alarm(&db, at(ALARM_AFTER)).unwrap();
        alarm(&db, at(SignedDuration::from_mins(6))).unwrap();
        assert_eq!(pushes(&db), 1);

        drop(db);
        let db = crate::state::open_at(&path).unwrap();
        alarm(&db, at(SignedDuration::from_mins(7))).unwrap();
        assert_eq!(pushes(&db), 1, "a restart queues no second push");
        drop(db);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_stall_that_turned_an_alarm_while_the_daemon_was_down_queues_its_push_once() {
        let path =
            std::env::temp_dir().join(format!("priory-stall-down-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let db = crate::state::open_at(&path).unwrap();
        stalled(&db);
        drop(db);

        let db = crate::state::open_at(&path).unwrap();
        alarm(&db, at(SignedDuration::from_mins(30))).unwrap();
        alarm(&db, at(SignedDuration::from_mins(31))).unwrap();
        assert_eq!(pushes(&db), 1);
        drop(db);
        let _ = std::fs::remove_file(&path);
    }
}
