//! The `burn` breaker: a tick trips it past the cap and puts its one ask on a task of its own, and
//! the answer releases it.

use super::price::sample;
use super::{HOUR, Ledger, Plan, RESUME, STAY, Standing, local_time, stamp};
use jiff::Timestamp;
use jiff::tz::TimeZone;
use priory_factory::abbots::LABEL;
use priory_factory::abbots::caps::Amount;
use priory_factory::factory::Factory;
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::{Value, json};
use std::path::Path;

/// The breaker's ask that waits on a person for the abbot `abbot`, as `{ask, task}`, else null.
pub(crate) fn open_breaker(db: &Connection, abbot: &str) -> rusqlite::Result<Value> {
    db.query_row(
        "SELECT asks.id, asks.task FROM abbot_breakers
         JOIN asks ON asks.id = abbot_breakers.ask
         WHERE abbot_breakers.abbot = ?1 AND abbot_breakers.until IS NULL
           AND abbot_breakers.resumed_until IS NULL
           AND asks.answer IS NULL AND asks.withdrawn IS NULL",
        [abbot],
        |row| Ok(json!({ "ask": row.get::<_, i64>(0)?, "task": row.get::<_, i64>(1)? })),
    )
    .optional()
    .map(|found| found.unwrap_or(Value::Null))
}

/// Samples the reading, then trips the breaker of each abbot past its `burn`, and releases the
/// ones whose answer said until when.
pub(crate) fn tick(
    db: &mut Connection,
    factory: &Factory,
    home: &Path,
    now: Timestamp,
) -> rusqlite::Result<()> {
    if factory.abbots.is_empty() {
        crate::state::delete_any(db, "abbot_notices", &[])?;
        return Ok(());
    }
    let plan = Plan::of(factory);
    sample(db, factory, &plan.book, home, now)?;
    let at = stamp(now);
    crate::state::delete_any(
        db,
        "abbot_breakers WHERE until <= ?1 OR resumed_until <= ?1",
        &[&at],
    )?;
    let ledger = Ledger::read(db, &plan, now)?;
    let notices: Vec<(String, String)> = ledger
        .abbots
        .iter()
        .filter(|(_, standing)| standing.unpriced(ledger.rate))
        .map(|(id, _)| (id.to_string(), format!("abbot {id}: {UNPRICED}")))
        .collect();
    // Read first, so a pass with nothing to change takes no write lock.
    crate::state::read_first(db, |tx| {
        ask_again(tx)?;
        let kept: Vec<(String, String)> = tx
            .prepare("SELECT abbot, line FROM abbot_notices ORDER BY rowid")?
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        if kept != notices {
            tx.execute("DELETE FROM abbot_notices", [])?;
            for (id, line) in &notices {
                tx.execute(
                    "INSERT INTO abbot_notices (abbot, line) VALUES (?1, ?2)",
                    params![id, line],
                )?;
            }
        }
        for (id, standing) in &ledger.abbots {
            let Some(burn) = Standing::dollars(standing.burn, ledger.rate) else {
                continue;
            };
            if standing.hour < burn {
                continue;
            }
            let known: bool = tx.query_row(
                "SELECT EXISTS (SELECT 1 FROM abbot_breakers WHERE abbot = ?1)",
                [id],
                |row| row.get(0),
            )?;
            if !known {
                trip(tx, &plan, id, standing, (burn, ledger.rate), now)?;
            }
        }
        Ok(())
    })
}

/// Opens the breaker of the abbot `id`, which spent past `burn` in the last hour, and puts its one
/// ask on a task of its own.
fn trip(
    tx: &Transaction,
    plan: &Plan,
    id: &str,
    standing: &Standing,
    (burn, rate): (f64, Option<f64>),
    now: Timestamp,
) -> rusqlite::Result<()> {
    let label = format!("$.{LABEL}");
    let newest: Option<i64> = tx.query_row(
        "SELECT max(id) FROM tasks WHERE json_extract(labels, ?1) = ?2 AND source IS NOT ?3",
        params![label, id, HOST],
        |row| row.get(0),
    )?;
    let Some(newest) = newest else {
        return Ok(());
    };
    let waiting: i64 = tx.query_row(
        "SELECT count(*) FROM tasks WHERE json_extract(labels, ?1) = ?2
         AND state IN ('queued', 'ready') AND trigger != 'cli'",
        params![label, id],
        |row| row.get(0),
    )?;
    let (_, next_day) = plan.budget_day(now, &TimeZone::system());
    let offer = next_day
        .to_zoned(TimeZone::system())
        .strftime("%H:%M")
        .to_string();
    let spent = match (standing.burn, rate) {
        (Some(Amount::Percent(percent)), Some(rate)) => format!(
            "spent {}% of the week in the last hour, over its {percent}% an hour",
            percent_of(standing.hour / rate)
        ),
        _ => format!(
            "spent ${:.2} in the last hour, over its ${burn:.2} an hour",
            standing.hour
        ),
    };
    let wakes = match waiting {
        1 => "1 wake waits".to_owned(),
        waiting => format!("{waiting} wakes wait"),
    };
    let question = format!(
        "{} {spent}. {wakes}. Resume, or stay paused until {offer}? {RELEASE}",
        standing.name
    );
    let options = json!([RESUME, format!("{STAY} {offer}")]).to_string();
    let title = format!("{} paused by its breaker", standing.name);
    let ask = host(tx, newest, &question, &options, &title)?;
    tx.execute(
        "INSERT INTO abbot_breakers (abbot, tripped, ask, offer) VALUES (?1, ?2, ?3, ?4)",
        params![id, stamp(now), ask, stamp(next_day)],
    )?;
    Ok(())
}

/// The `source` of a task that hosts a breaker's ask, and its step, which no workflow has.
pub(crate) const HOST: &str = "abbot-breaker";

/// What the breaker's ask and a cancel of its host say releases it.
pub const RELEASE: &str = "Answer to release; dismiss and cancel do not.";

/// The abbot whose breaker ask task `task` hosts, if it hosts one.
pub(crate) fn host_of(db: &Connection, task: i64) -> rusqlite::Result<Option<String>> {
    db.query_row(
        "SELECT coalesce(json_extract(labels, ?2), '') FROM tasks WHERE id = ?1 AND source = ?3",
        params![task, format!("$.{LABEL}"), HOST],
        |row| row.get(0),
    )
    .optional()
}

/// Why a person's act other than an answer is refused on task `task`, if it hosts a breaker's ask.
pub(crate) fn refused(db: &Connection, task: i64) -> rusqlite::Result<Option<String>> {
    Ok(host_of(db, task)?.map(|abbot| {
        format!("task {task} holds abbot {abbot}'s breaker ask, and never runs. {RELEASE}")
    }))
}

/// Whether a task that hosts a breaker's ask has `key`, so no runner may claim it.
pub(crate) fn hosts_key(db: &Connection, key: &str) -> rusqlite::Result<bool> {
    db.query_row(
        "SELECT EXISTS (SELECT 1 FROM tasks WHERE key = ?1 AND source = ?2)",
        params![key, HOST],
        |row| row.get(0),
    )
}

/// What a desk line and `priory abbots` say of an abbot whose percent caps no rate prices.
pub const UNPRICED: &str = "no rate, percent caps hold nothing";

/// Puts a breaker's ask on a new task of its own, in the workflow and lane of task `like`, and
/// returns the ask. The task sits at the `HOST` step, which no workflow has, so it never runs; it
/// ends once the ask is answered, so no other task's end withdraws the ask and the ask withdraws
/// no other task's waits.
fn host(
    tx: &Transaction,
    like: i64,
    question: &str,
    options: &str,
    title: &str,
) -> rusqlite::Result<i64> {
    tx.execute(
        "INSERT INTO tasks (key, workflow, step, state, band, lane, lane_derived, trigger, source,
           entered, labels)
         SELECT 'cli:' || ?2 || '-' || (SELECT coalesce(max(id), 0) + 1 FROM tasks), workflow, ?2,
           'asleep', band, lane, lane_derived, 'cli', ?2,
           strftime('%Y-%m-%dT%H:%M:%SZ', 'now'), json_object(?3, json_extract(labels, ?4))
         FROM tasks WHERE id = ?1",
        params![like, HOST, LABEL, format!("$.{LABEL}")],
    )?;
    let task = tx.last_insert_rowid();
    tx.execute(
        "INSERT INTO asks (task, step, kind, name, question, options, title, recommendation)
         SELECT id, step, 'agent', 'abbot-breaker-' || id, ?2, ?3, ?4, json_extract(?3, '$[1]')
         FROM tasks WHERE id = ?1",
        params![task, question, options, title],
    )?;
    Ok(tx.last_insert_rowid())
}

/// Asks again for each open breaker whose ask no longer waits on the desk: withdrawn, gone, or on
/// a task that ended, such as one a person cancelled.
fn ask_again(tx: &Transaction) -> rusqlite::Result<()> {
    let lost: Vec<(String, i64, String, Option<i64>)> = tx
        .prepare(
            "SELECT abbot_breakers.abbot, abbot_breakers.ask, abbot_breakers.offer, asks.task
             FROM abbot_breakers
             LEFT JOIN asks ON asks.id = abbot_breakers.ask
             LEFT JOIN tasks ON tasks.id = asks.task
             WHERE abbot_breakers.until IS NULL AND abbot_breakers.resumed_until IS NULL
             AND (asks.id IS NULL OR (asks.answer IS NULL AND (asks.withdrawn IS NOT NULL
               OR tasks.state IS NULL OR tasks.state IN ('done', 'failed', 'dropped'))))",
        )?
        .query_map([], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let label = format!("$.{LABEL}");
    for (abbot, ask, offer, task) in lost {
        let like: Option<i64> = match task {
            Some(task)
                if tx.query_row(
                    "SELECT EXISTS (SELECT 1 FROM tasks WHERE id = ?1)",
                    [task],
                    |row| row.get(0),
                )? =>
            {
                Some(task)
            }
            _ => tx.query_row(
                "SELECT max(id) FROM tasks WHERE json_extract(labels, ?1) = ?2",
                params![label, abbot],
                |row| row.get(0),
            )?,
        };
        let Some(like) = like else {
            continue;
        };
        let (question, options, title): (String, String, Option<String>) = tx
            .query_row(
                "SELECT question, options, title FROM asks WHERE id = ?1",
                [ask],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?
            .unwrap_or_else(|| {
                let offer = local_time(&offer);
                (
                    format!("Abbot {abbot} is paused by its breaker. Resume, or stay paused until {offer}? {RELEASE}"),
                    json!([RESUME, format!("{STAY} {offer}")]).to_string(),
                    None,
                )
            });
        let title = title.unwrap_or_else(|| format!("{abbot} paused by its breaker"));
        let ask = host(tx, like, &question, &options, &title)?;
        tx.execute(
            "UPDATE abbot_breakers SET ask = ?2 WHERE abbot = ?1",
            params![abbot, ask],
        )?;
    }
    Ok(())
}

/// The desk's line for each abbot whose percent caps hold nothing for want of a rate.
pub(crate) fn desk_lines(db: &Connection) -> rusqlite::Result<Vec<String>> {
    db.prepare("SELECT line FROM abbot_notices ORDER BY abbot")?
        .query_map([], |row| row.get(0))?
        .collect()
}

/// A percent as the ask shows it: two decimals at most, with no trailing zeros.
fn percent_of(points: f64) -> String {
    let shown = format!("{points:.2}");
    shown.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// Applies a person's answer to a breaker's ask, if `ask` is one: `resume` releases the abbot for
/// the next hour, and `stay paused until` keeps it held until the time it names.
pub(crate) fn answered(
    tx: &Transaction,
    ask: i64,
    chosen: &str,
    by: &str,
) -> rusqlite::Result<Option<Result<String, String>>> {
    let breaker: Option<(String, String)> = tx
        .query_row(
            "SELECT abbot, offer FROM abbot_breakers WHERE ask = ?1 AND resumed_until IS NULL AND until IS NULL",
            [ask],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((abbot, offer)) = breaker else {
        return Ok(None);
    };
    let now = priory_intake::intake::now().unwrap_or_else(|_| priory_runtime::clock::wall());
    let reply = if chosen == RESUME {
        tx.execute(
            "UPDATE abbot_breakers SET resumed_until = ?2 WHERE abbot = ?1",
            params![abbot, stamp(now + HOUR)],
        )?;
        format!("ask {ask} answered: abbot {abbot} resumes for the next hour")
    } else if chosen.starts_with(STAY) {
        tx.execute(
            "UPDATE abbot_breakers SET until = ?2 WHERE abbot = ?1",
            params![abbot, offer],
        )?;
        format!(
            "ask {ask} answered: abbot {abbot} stays paused until {}",
            local_time(&offer)
        )
    } else {
        return Ok(Some(Err(format!(
            "ask {ask} takes one of: {RESUME}, {STAY} {}",
            local_time(&offer)
        ))));
    };
    tx.execute(
        "UPDATE asks SET answer = ?2, answered = strftime('%Y-%m-%dT%H:%M:%SZ', 'now'),
           answered_by = ?3 WHERE id = ?1",
        params![ask, chosen, by],
    )?;
    tx.execute(
        "UPDATE tasks SET state = 'done', reason = ?2
         WHERE id = (SELECT task FROM asks WHERE id = ?1) AND source = ?3",
        params![ask, reply, HOST],
    )?;
    Ok(Some(Ok(reply)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::abbots::caps::Task;
    use crate::abbots::caps::fixtures::*;

    /// The open asks: their task, and whether that task hosts a breaker's ask.
    fn open_asks(db: &Connection) -> Vec<(i64, bool)> {
        db.prepare(
            "SELECT asks.task, tasks.source = 'abbot-breaker' FROM asks JOIN tasks ON tasks.id = asks.task
             WHERE answer IS NULL AND withdrawn IS NULL ORDER BY asks.id",
        )
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
    }

    #[test]
    fn a_breakers_ask_waits_on_a_task_of_its_own_that_no_other_tasks_end_withdraws() {
        let (db, _) = tripped();
        let asks = open_asks(&db);
        assert!(matches!(asks[..], [(host, true)] if host > 2), "{asks:?}");

        db.execute("UPDATE tasks SET state = 'done' WHERE id = 2", [])
            .unwrap();

        assert_eq!(open_asks(&db), asks);
        let open: i64 = db
            .query_row(
                "SELECT count(*) FROM waits WHERE task = 2 AND withdrawn IS NULL",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(open, 1, "the trip withdrew wake 2's wait");
    }

    #[test]
    fn a_held_breaker_whose_host_was_cancelled_asks_again() {
        let (mut db, factory) = tripped();
        let [(host, true)] = open_asks(&db)[..] else {
            panic!("no breaker ask");
        };

        db.execute("UPDATE tasks SET state = 'dropped' WHERE id = ?1", [host])
            .unwrap();
        assert_eq!(open_asks(&db), []);
        tick(
            &mut db,
            &factory,
            Path::new("/nonexistent"),
            NOW.parse().unwrap(),
        )
        .unwrap();

        let asks = open_asks(&db);
        assert!(
            matches!(asks[..], [(again, true)] if again != host),
            "{asks:?}"
        );
        let ledger = Ledger::read(&db, &Plan::of(&factory), NOW.parse().unwrap()).unwrap();
        assert_eq!(
            ledger.waits("lookout", Task::Wake).as_deref(),
            Some("waits: abbot lookout paused by its breaker, until a person answers its ask")
        );
    }

    #[test]
    fn a_sleeping_steps_tokens_from_hours_ago_trip_no_burn_and_ones_from_minutes_ago_do() {
        let home = Path::new("/nonexistent");
        let mut db = crate::state::memory();
        let factory = factory(json!({ "burn": 1.0 }));
        task(&db, 1, "alerts", "asleep");
        open(&db, 1, "2026-12-19T08:00:00.000Z", 1.2);

        tick(&mut db, &factory, home, NOW.parse().unwrap()).unwrap();

        assert_eq!(open_asks(&db), []);
        let ledger = Ledger::read(&db, &Plan::of(&factory), NOW.parse().unwrap()).unwrap();
        assert_eq!(ledger.waits("lookout", Task::Wake), None);

        open(&db, 1, "2026-12-19T11:50:00.000Z", 1.2);
        tick(&mut db, &factory, home, NOW.parse().unwrap()).unwrap();

        assert!(
            matches!(open_asks(&db)[..], [(_, true)]),
            "{:?}",
            open_asks(&db)
        );
    }

    #[test]
    fn the_desk_names_an_abbot_whose_percent_caps_no_rate_prices_until_one_does() {
        let mut db = crate::state::memory();
        let factory = factory(json!({ "day": "2%" }));
        task(&db, 1, "alerts", "done");
        let home = Path::new("/nonexistent");
        tick(&mut db, &factory, home, NOW.parse().unwrap()).unwrap();
        assert_eq!(
            desk_lines(&db).unwrap(),
            ["abbot lookout: no rate, percent caps hold nothing"]
        );

        sampled(
            &db,
            "2026-12-13T12:00:00.000Z",
            10.0,
            "2026-12-20T00:00:00.000Z",
        );
        sampled(
            &db,
            "2026-12-19T11:00:00.000Z",
            20.0,
            "2026-12-20T00:00:00.000Z",
        );
        spent(&db, 1, "2026-12-15T10:00:00.000Z", 32.0);
        tick(&mut db, &factory, home, NOW.parse().unwrap()).unwrap();

        assert!(desk_lines(&db).unwrap().is_empty());
    }
}
