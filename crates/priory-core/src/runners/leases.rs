//! Leases and heartbeats: renewing a runner, the diocese heartbeat and pruning old beats.

use super::{Diocese, GAP, Hold, stamped};
use jiff::{SignedDuration, Timestamp};
use priory_intake::intake::{
    DIOCESE_ALIVE, OUTPUT, RUNNER_ALIVE as ALIVE, RUNNER_WANTED as WANTED, TASK_POSTED,
};
use priory_intake::log::Log;
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::json;

pub(super) fn renew(tx: &Transaction, runner: &str, time: Timestamp) -> rusqlite::Result<()> {
    tx.execute(
        "INSERT INTO leases (runner, alive) VALUES (?1, ?2)
         ON CONFLICT (runner) DO UPDATE SET alive = max(alive, excluded.alive)",
        // Rounded up, so a lease stored in whole seconds never ends before its full length.
        params![
            runner,
            time.as_second() + i64::from(time.subsec_nanosecond() > 0)
        ],
    )?;
    Ok(())
}

/// Notes a diocese heartbeat at `time`: one after a pause longer than `GAP` starts the log's uptime.
/// The first one ever read changes no lease, so runners that started reading at different times agree.
pub(super) fn beat(
    tx: &Transaction,
    time: Timestamp,
    pushes: bool,
    notes: bool,
    jams: bool,
) -> rusqlite::Result<()> {
    tx.execute(
        "INSERT INTO diocese (id, last, back) VALUES (1, ?1, 0)
         ON CONFLICT (id) DO UPDATE SET
           back = CASE WHEN excluded.last - last > ?2 THEN excluded.last ELSE back END,
           last = max(last, excluded.last),
           silent = NULL",
        params![time.as_second(), GAP.as_secs()],
    )?;
    if pushes {
        tx.execute(
            "INSERT INTO diocese_pushes (id, last) VALUES (1, ?1)
             ON CONFLICT (id) DO UPDATE SET last = max(last, excluded.last)",
            [time.as_second()],
        )?;
    }
    if pushes && notes {
        tx.execute(
            "INSERT INTO diocese_notes (id, last) VALUES (1, ?1)
             ON CONFLICT (id) DO UPDATE SET last = max(last, excluded.last)",
            [time.as_second()],
        )?;
    }
    if pushes && jams {
        tx.execute(
            "INSERT INTO diocese_jams (id, last) VALUES (1, ?1)
             ON CONFLICT (id) DO UPDATE SET last = max(last, excluded.last)",
            [time.as_second()],
        )?;
    }
    Ok(())
}

/// Notes a runner's alive message at `time` that the log took while the diocese was silent: from
/// the first, the log is up without it, and the diocese counts as gone `GONE` later.
pub(super) fn silence(tx: &Transaction, time: Timestamp) -> rusqlite::Result<()> {
    tx.execute(
        "UPDATE diocese SET silent = ?1 WHERE silent IS NULL AND ?1 - last > ?2",
        params![time.as_second(), GAP.as_secs()],
    )?;
    Ok(())
}

/// The diocese's heartbeats as read from the log so far, if any.
pub(super) fn diocese(db: &Connection) -> rusqlite::Result<Option<Diocese>> {
    let row = db
        .query_row("SELECT last, back, silent FROM diocese", [], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, Option<i64>>(2)?,
            ))
        })
        .optional()?;
    Ok(row.and_then(|(last, back, silent)| {
        Some(Diocese {
            last: Timestamp::from_second(last).ok()?,
            back: Timestamp::from_second(back).ok()?,
            silent: silent.and_then(|silent| Timestamp::from_second(silent).ok()),
        })
    }))
}

/// Publishes the diocese's heartbeat once a minute. A failed one is not retried: it leaves the gap
/// that tells the runners the log was down. `pushes` tells them the diocese sends the notifications
/// of asks, of notes and of jams, which it mirrors.
pub(crate) fn heartbeat(
    log: &dyn Log,
    me: &str,
    now: Timestamp,
    pushes: bool,
    said: &mut Option<i64>,
) {
    let minute = now.as_second().div_euclid(60);
    if *said == Some(minute) {
        return;
    }
    *said = Some(minute);
    let name = format!("diocese/{me}/{minute}");
    let beat = stamped(
        DIOCESE_ALIVE,
        json!({ "diocese": me, "pushes": pushes, "pushes_notes": pushes, "pushes_jams": pushes }),
        &name,
    )
    .subject(me);
    if let Err(error) = log.publish(OUTPUT, &beat.time(now)) {
        eprintln!("priory: the diocese heartbeat did not reach the log: {error}");
    }
}

pub(super) fn lease(tx: &Transaction, runner: &str) -> rusqlite::Result<Option<Timestamp>> {
    Ok(tx
        .query_row(
            "SELECT alive FROM leases WHERE runner = ?1",
            [runner],
            |row| row.get::<_, i64>(0),
        )
        .optional()?
        .and_then(|second| Timestamp::from_second(second).ok()))
}

pub(super) struct Owned {
    pub(super) runner: String,
    pub(super) hold: Hold,
    /// Where in the log the claim that made it the owner sits.
    pub(super) won: Option<i64>,
}

pub(super) fn owner(tx: &Transaction, key: &str) -> rusqlite::Result<Option<Owned>> {
    tx.query_row(
        "SELECT runner, hold, won FROM claims WHERE key = ?1",
        [key],
        |row| {
            Ok(Owned {
                runner: row.get(0)?,
                hold: Hold::parse(&row.get::<_, String>(1)?),
                won: row.get(2)?,
            })
        },
    )
    .optional()
}

/// How long the inbox keeps a heartbeat, as dedup for a log read again: liveness reads the
/// `leases` and `diocese` tables.
const BEATS_KEPT: SignedDuration = SignedDuration::from_hours(24);

/// The inbox rows `prune` may delete: none that a foreign key references.
const UNREFERENCED: &str = "NOT EXISTS (SELECT 1 FROM results WHERE results.inbox = inbox.seq)
           AND NOT EXISTS (SELECT 1 FROM actions WHERE actions.inbox = inbox.seq)
           AND NOT EXISTS (SELECT 1 FROM waits WHERE waits.inbox = inbox.seq)
           AND NOT EXISTS (
             SELECT 1 FROM subscription_deliveries WHERE subscription_deliveries.seq = inbox.seq)";

/// Deletes at most `limit` of the noted alive and diocese heartbeats older than `BEATS_KEPT`
/// before the newest one the tables hold, so every machine deletes the same rows, then of the task
/// posts an older release noted. Keeps a row that a foreign key references. Returns how many it
/// deleted: fewer than `limit` once none is left.
pub(crate) fn prune(db: &Connection, limit: usize) -> rusqlite::Result<usize> {
    let [beats, posts] = pruning();
    let limit = i64::try_from(limit).unwrap_or(i64::MAX);
    let deleted = db.execute(&beats, params![BEATS_KEPT.as_secs(), limit])?;
    let left = limit - i64::try_from(deleted).unwrap_or(i64::MAX);
    if left == 0 {
        return Ok(deleted);
    }
    Ok(deleted + db.execute(&posts, params![left])?)
}

/// The DELETEs of `prune`: heartbeats, then task posts and the wants an older build recorded as
/// ignored, which no reader reads back. The types are literals, so the partial indexes
/// `inbox_beats` and `inbox_posts` of schema 226 match.
fn pruning() -> [String; 2] {
    [
        format!(
            "DELETE FROM inbox WHERE seq IN (SELECT seq FROM inbox
           WHERE type IN ('{ALIVE}', '{DIOCESE_ALIVE}') AND outcome = 'noted'
           AND julianday(time) < julianday(
             max(coalesce((SELECT max(alive) FROM leases), 0), coalesce((SELECT last FROM diocese), 0))
               - ?1, 'unixepoch')
           AND {UNREFERENCED} LIMIT ?2)"
        ),
        format!(
            "DELETE FROM inbox WHERE seq IN (SELECT seq FROM inbox
           WHERE type IN ('{TASK_POSTED}', '{WANTED}') AND {UNREFERENCED} LIMIT ?1)"
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::trace::Trace;
    use herdr_bus::Message;
    use jiff::{SignedDuration, Timestamp};
    use priory_factory::factory::Factory;

    use priory_intake::intake::{DIOCESE_ALIVE, RUNNER_ALIVE as ALIVE, TASK_CLAIMED as CLAIMED};
    use rusqlite::{Connection, OptionalExtension};
    use serde_json::{Value, json};

    use crate::runners::handle;
    use crate::runners::tests::{Published, at};
    use uuid::Uuid;

    #[test]
    fn a_runner_keeps_the_newest_diocese_heartbeat_that_said_it_sends_asks() {
        let mut b = Reader::new(0);
        let pushes = |b: &Reader| -> Option<i64> {
            b.db.query_row("SELECT last FROM diocese_pushes", [], |row| row.get(0))
                .optional()
                .unwrap()
        };
        b.read(DIOCESE_ALIVE, json!({ "diocese": "d" }), at(0));
        assert_eq!(pushes(&b), None);
        b.read(
            DIOCESE_ALIVE,
            json!({ "diocese": "d", "pushes": true }),
            at(1),
        );
        assert_eq!(pushes(&b), Some(at(1).as_second()));
        b.read(
            DIOCESE_ALIVE,
            json!({ "diocese": "d", "pushes": false }),
            at(2),
        );
        assert_eq!(pushes(&b), Some(at(1).as_second()));
    }

    #[test]
    fn a_runner_keeps_the_newest_diocese_heartbeat_that_said_it_sends_notes() {
        let mut b = Reader::new(0);
        let notes = |b: &Reader| -> Option<i64> {
            b.db.query_row("SELECT last FROM diocese_notes", [], |row| row.get(0))
                .optional()
                .unwrap()
        };
        // An older diocese says it pushes asks but drops notes.
        b.read(
            DIOCESE_ALIVE,
            json!({ "diocese": "d", "pushes": true }),
            at(0),
        );
        assert_eq!(notes(&b), None);
        b.read(
            DIOCESE_ALIVE,
            json!({ "diocese": "d", "pushes": true, "pushes_notes": true }),
            at(1),
        );
        assert_eq!(notes(&b), Some(at(1).as_second()));
        b.read(
            DIOCESE_ALIVE,
            json!({ "diocese": "d", "pushes": false, "pushes_notes": true }),
            at(2),
        );
        assert_eq!(notes(&b), Some(at(1).as_second()));
    }

    #[test]
    fn a_runner_keeps_the_newest_diocese_heartbeat_that_said_it_sends_jams() {
        let mut b = Reader::new(0);
        let jams = |b: &Reader| -> Option<i64> {
            b.db.query_row("SELECT last FROM diocese_jams", [], |row| row.get(0))
                .optional()
                .unwrap()
        };
        // A diocese before jams says it pushes asks and notes, and drops jams.
        b.read(
            DIOCESE_ALIVE,
            json!({ "diocese": "d", "pushes": true, "pushes_notes": true }),
            at(0),
        );
        assert_eq!(jams(&b), None);
        b.read(
            DIOCESE_ALIVE,
            json!({ "diocese": "d", "pushes": true, "pushes_notes": true, "pushes_jams": true }),
            at(1),
        );
        assert_eq!(jams(&b), Some(at(1).as_second()));
    }

    #[test]
    fn the_diocese_publishes_one_heartbeat_a_minute_named_by_its_host() {
        let log = Published::default();
        let mut said = None;
        let seconds = |second| at(0) + SignedDuration::from_secs(second);
        for second in [0, 30, 59, 60] {
            heartbeat(&log, "d", seconds(second), false, &mut said);
        }
        let published = log.0.into_inner();
        assert_eq!(
            published[0].data,
            json!({ "diocese": "d", "pushes": false, "pushes_notes": false, "pushes_jams": false })
        );
        let beats: Vec<_> = published
            .iter()
            .map(|beat| (beat.kind.as_str(), beat.data["diocese"].clone(), beat.time))
            .collect();
        assert_eq!(
            beats,
            [
                (DIOCESE_ALIVE, json!("d"), at(0)),
                (DIOCESE_ALIVE, json!("d"), at(1))
            ]
        );
    }

    /// Runner `b` of a factory of `a` and `b`, reading the log.
    struct Reader {
        db: Connection,
        factory: Factory,
        dir: std::path::PathBuf,
    }

    impl Reader {
        /// `b`, holding none of `a`'s `keys` waiting tasks yet.
        fn new(keys: usize) -> Reader {
            let dir = std::env::temp_dir().join(format!("priory-leases-{}", Uuid::new_v4()));
            for (path, text) in [
                ("factory.toml", "name = \"leases\"\n"),
                ("runners/a.toml", "platform = { os = \"linux\" }\n"),
                ("runners/b.toml", "platform = { os = \"linux\" }\n"),
            ] {
                let file = dir.join(path);
                std::fs::create_dir_all(file.parent().unwrap()).unwrap();
                std::fs::write(file, text).unwrap();
            }
            let factory = priory_factory::factory::load(&dir).0;
            let db = crate::state::memory();
            for key in 0..keys {
                db.execute(
                    "INSERT INTO claims (key, runner, request, hold) VALUES (?1, 'a', ?1, 'waiting')",
                    [format!("cli:{key}")],
                )
                .unwrap();
            }
            Reader { db, factory, dir }
        }

        fn read(&mut self, kind: &str, data: Value, time: Timestamp) {
            let trace = Trace {
                factory: &self.factory,
                revision: None,
                machine: None,
                runner: Some("b".to_owned()),
                usage: |_, _| None,
            };
            let tx = self.db.transaction().unwrap();
            let message = Message::new(kind, data).time(time);
            handle(&tx, &message, "b", &trace, None).unwrap();
            tx.commit().unwrap();
        }

        fn alive(&mut self, runner: &str, minute: i64) {
            self.read(ALIVE, json!({ "runner": runner }), at(minute));
        }

        fn beat(&mut self, minute: i64) {
            self.read(DIOCESE_ALIVE, json!({ "diocese": "d" }), at(minute));
        }

        /// How many of `a`'s keys `b` claimed.
        fn taken(&self) -> usize {
            self.db
                .query_row(
                    "SELECT count(DISTINCT json_extract(message, '$.subject')) FROM sends
                     WHERE json_extract(message, '$.type') = ?1",
                    [CLAIMED],
                    |row| row.get::<_, i64>(0),
                )
                .unwrap() as usize
        }
    }

    impl Drop for Reader {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    #[test]
    fn prune_keeps_the_last_day_of_heartbeats_and_what_liveness_reads() {
        let mut b = Reader::new(0);
        for minute in 0..2880 {
            b.alive("a", minute);
            b.beat(minute);
        }
        let last = at(2879) + SignedDuration::from_secs(30);
        b.read(ALIVE, json!({ "runner": "a" }), last);
        let beats = |db: &Connection| {
            db.query_row(
                "SELECT count(*) FROM inbox WHERE type IN (?1, ?2)",
                [ALIVE, DIOCESE_ALIVE],
                |row| row.get::<_, i64>(0),
            )
            .unwrap()
        };
        let liveness = |db: &mut Connection| {
            let tx = db.transaction().unwrap();
            let lease = lease(&tx, "a").unwrap();
            drop(tx);
            (lease, diocese(db).unwrap())
        };
        let read = liveness(&mut b.db);
        assert_eq!(beats(&b.db), 5761);

        assert_eq!(prune(&b.db, usize::MAX), Ok(2880));

        assert_eq!(beats(&b.db), 2881);
        assert_eq!(liveness(&mut b.db), read);
        assert_eq!(prune(&b.db, usize::MAX), Ok(0));
    }

    #[test]
    fn prune_keeps_an_old_heartbeat_a_result_or_an_action_references() {
        let mut b = Reader::new(0);
        b.db.pragma_update(None, "foreign_keys", true).unwrap();
        for minute in [0, 1, 2, 3000] {
            b.alive("a", minute);
        }
        let seq = |minute: i64| {
            b.db.query_row(
                "SELECT seq FROM inbox WHERE time = ?1",
                [at(minute).to_string()],
                |row| row.get::<_, i64>(0),
            )
            .unwrap()
        };
        let (result, action) = (seq(0), seq(1));
        b.db.execute_batch(
            "INSERT INTO tasks (key, workflow, step, state, trigger, source)
               VALUES ('cli:1', 'default', 'implement', 'running', 'cli', 'cli');
             INSERT INTO runs (task, step, agent, tmux, session)
               VALUES (1, 'implement', 'implementer', 'priory-1', 's1');",
        )
        .unwrap();
        b.db.execute(
            "INSERT INTO results (run, task, step, outcome, summary, inbox)
               VALUES (1, 1, 'implement', 'done', 'done', ?1)",
            [result],
        )
        .unwrap();
        b.db.execute(
            "INSERT INTO actions (task, step, action, status, inbox)
               VALUES (1, 'implement', 'open-pr', 'done', ?1)",
            [action],
        )
        .unwrap();

        assert_eq!(prune(&b.db, usize::MAX), Ok(1));

        let left =
            b.db.prepare("SELECT seq FROM inbox WHERE type = ?1 ORDER BY seq")
                .unwrap()
                .query_map([ALIVE], |row| row.get::<_, i64>(0))
                .unwrap()
                .collect::<rusqlite::Result<Vec<_>>>()
                .unwrap();
        assert_eq!(left, vec![result, action, seq(3000)]);
    }

    #[test]
    fn a_bounded_prune_deletes_every_free_row_over_several_calls_and_none_referenced() {
        let mut b = Reader::new(0);
        for minute in (0..27).chain([3000]) {
            b.alive("a", minute);
        }
        for n in 0..3 {
            b.db.execute(
                "INSERT INTO inbox (id, type, time, data, links, outcome)
                   VALUES (?1, ?2, '2026-01-01T00:00:00Z', '{}', '[]', 'noted')",
                params![format!("post-{n}"), TASK_POSTED],
            )
            .unwrap();
        }
        let seq = |minute: i64| {
            b.db.query_row(
                "SELECT seq FROM inbox WHERE time = ?1",
                [at(minute).to_string()],
                |row| row.get::<_, i64>(0),
            )
            .unwrap()
        };
        let (result, action) = (seq(25), seq(26));
        b.db.execute_batch(
            "INSERT INTO tasks (key, workflow, step, state, trigger, source)
               VALUES ('cli:1', 'default', 'implement', 'running', 'cli', 'cli');
             INSERT INTO runs (task, step, agent, tmux, session)
               VALUES (1, 'implement', 'implementer', 'priory-1', 's1');",
        )
        .unwrap();
        b.db.execute(
            "INSERT INTO results (run, task, step, outcome, summary, inbox)
               VALUES (1, 1, 'implement', 'done', 'done', ?1)",
            [result],
        )
        .unwrap();
        b.db.execute(
            "INSERT INTO actions (task, step, action, status, inbox)
               VALUES (1, 'implement', 'open-pr', 'done', ?1)",
            [action],
        )
        .unwrap();
        let newest = seq(3000);

        let mut calls = Vec::new();
        loop {
            let deleted = prune(&b.db, 10).unwrap();
            calls.push(deleted);
            if deleted < 10 {
                break;
            }
        }

        assert_eq!(calls, [10, 10, 8]);
        let left =
            b.db.prepare("SELECT seq FROM inbox WHERE type IN (?1, ?2) ORDER BY seq")
                .unwrap()
                .query_map([ALIVE, TASK_POSTED], |row| row.get::<_, i64>(0))
                .unwrap()
                .collect::<rusqlite::Result<Vec<_>>>()
                .unwrap();
        assert_eq!(left, vec![result, action, newest]);
    }

    #[test]
    fn prune_checks_every_foreign_key_into_the_inbox() {
        let db = crate::state::memory();
        let keys = db
            .prepare(
                "SELECT m.name || '.' || f.\"from\" FROM sqlite_master m,
                   pragma_foreign_key_list(m.name) f
                 WHERE m.type = 'table' AND f.\"table\" = 'inbox' ORDER BY 1",
            )
            .unwrap()
            .query_map([], |row| row.get::<_, String>(0))
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap();
        assert_eq!(
            keys,
            [
                "actions.inbox",
                "results.inbox",
                "subscription_deliveries.seq",
                "waits.inbox"
            ],
            "add a NOT EXISTS for the new key to `prune`"
        );
    }

    #[test]
    fn prune_reads_only_indexes() {
        let db = crate::state::memory();
        let plans = pruning().map(|sql| {
            let mut plan = db.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
            let nulls = vec![rusqlite::types::Null; plan.parameter_count()];
            plan.query_map(rusqlite::params_from_iter(nulls), |row| {
                row.get::<_, String>(3)
            })
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap()
        });
        for plan in &plans {
            let scans: Vec<_> = plan
                .iter()
                .filter(|line| line.starts_with("SCAN"))
                // The one-row `diocese`, and the partial index of the posts only.
                .filter(|line| {
                    !["SCAN diocese", "SCAN inbox USING INDEX inbox_posts"].contains(&line.as_str())
                })
                .collect();
            assert!(scans.is_empty(), "{plan:#?}");
        }
        assert!(plans[0].contains(&"SEARCH inbox USING INDEX inbox_beats (<expr><?)".to_owned()));
        assert!(plans[1].contains(&"SCAN inbox USING INDEX inbox_posts".to_owned()));
    }

    #[test]
    fn a_heartbeat_after_a_pause_over_three_minutes_marks_the_log_back() {
        let mut b = Reader::new(0);
        b.beat(0);
        b.beat(3);
        assert_eq!(diocese(&b.db).unwrap().unwrap().back, Timestamp::UNIX_EPOCH);
        let late = at(6) + SignedDuration::from_secs(1);
        b.read(DIOCESE_ALIVE, json!({ "diocese": "d" }), late);
        let read = diocese(&b.db).unwrap().unwrap();
        assert_eq!((read.last, read.back), (late, late));
    }

    #[test]
    fn a_log_outage_over_a_day_still_moves_no_waiting_task() {
        let mut b = Reader::new(2);
        for minute in 0..10 {
            b.beat(minute);
            b.alive("a", minute);
            b.alive("b", minute);
        }
        b.alive("b", 24 * 60 + 10);
        assert_eq!(b.taken(), 0);
    }

    #[test]
    fn a_diocese_that_stops_while_runners_reach_the_log_counts_as_gone_an_hour_later() {
        let mut b = Reader::new(2);
        for minute in 0..10 {
            b.beat(minute);
            b.alive("a", minute);
        }
        // The first alive message more than 3 minutes after the last heartbeat, at 9, is at 13.
        for minute in 0..73 {
            b.alive("b", minute);
        }
        assert_eq!(b.taken(), 0);
        b.alive("b", 73);
        assert_eq!(b.taken(), 2);
    }

    #[test]
    fn a_runner_that_first_reads_heartbeats_late_ends_a_lease_as_one_that_read_none() {
        let mut b = Reader::new(2);
        b.alive("a", 0);
        for minute in 0..30 {
            if minute >= 20 {
                b.beat(minute);
            }
            b.alive("b", minute);
        }
        assert_eq!(b.taken(), 0);
        b.beat(30);
        b.alive("b", 30);
        assert_eq!(b.taken(), 2);
    }

    use proptest::prelude::*;

    proptest! {
        // Each case migrates a state file, so few cases keep the debug build to seconds.
        #![proptest_config(ProptestConfig::with_cases(12))]

        /// The log ran `up` minutes with the diocese beating, `a` last alive `quiet` minutes before
        /// it went down for `gap` minutes. `b` comes back first.
        #[test]
        fn after_a_log_gap_the_first_runner_back_claims_none_of_the_others_waiting_tasks(
            up in 1i64..30,
            quiet in 0i64..30,
            gap in 31i64..=600,
            beat_first: bool,
            keys in 1usize..4,
        ) {
            let mut b = Reader::new(keys);
            for minute in 0..up {
                b.beat(minute);
                if minute <= (up - 1 - quiet).max(0) {
                    b.alive("a", minute);
                }
                b.alive("b", minute);
            }
            prop_assert_eq!(b.taken(), 0);
            let back = up - 1 + gap;
            if beat_first {
                b.beat(back);
            }
            b.alive("b", back);
            prop_assert_eq!(b.taken(), 0);
        }

        /// The diocese beats on while `a` sleeps `asleep` minutes from minute `up`.
        #[test]
        fn with_heartbeats_going_on_a_runner_asleep_for_its_lease_loses_its_waiting_tasks(
            up in 0i64..10,
            asleep in 30i64..40,
            keys in 1usize..4,
        ) {
            let mut b = Reader::new(keys);
            for minute in 0..=up + asleep {
                b.beat(minute);
                if minute <= up {
                    b.alive("a", minute);
                }
                b.alive("b", minute);
            }
            prop_assert_eq!(b.taken(), keys);
        }

        /// With no diocese, `b` takes `a`'s keys exactly when today's rule says so.
        #[test]
        fn with_no_heartbeat_leases_end_as_they_did_before_the_diocese(
            a in proptest::collection::btree_set(0i64..120, 0..10),
            b_alive in proptest::collection::btree_set(0i64..120, 1..10),
        ) {
            let mut b = Reader::new(2);
            let mut last = None;
            let mut expected = 0;
            for minute in 0..120 {
                if a.contains(&minute) {
                    b.alive("a", minute);
                    last = Some(minute);
                }
                if b_alive.contains(&minute) {
                    b.alive("b", minute);
                    if last.is_none_or(|last| minute - last >= 30) {
                        expected = 2;
                    }
                }
            }
            prop_assert_eq!(b.taken(), expected);
        }
    }
}
