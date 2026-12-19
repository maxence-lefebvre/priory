//! An abbot's caps (docs/design/abbots.md#caps): what its wakes and workers spent today and in the
//! last hour, the rate that turns a percent of the week into dollars, the `workers` and `day`
//! waits, and the `burn` breaker with its one ask.

use crate::plan_usage;
use crate::spend::Book;
use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp};
use priory_factory::abbots::LABEL;
use priory_factory::abbots::caps::Amount;
use priory_factory::factory::Factory;
use priory_factory::usage::PlanWindow;
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;

/// The window `burn` counts.
const HOUR: SignedDuration = SignedDuration::from_hours(1);

/// How far back a seven-day reading's rise prices a percent.
const WEEK: SignedDuration = SignedDuration::from_hours(7 * 24);

/// The two options of a breaker's ask; the second names the time it stays paused until.
const RESUME: &str = "resume";
const STAY: &str = "stay paused until";

/// A moment as the trace stores it, so the two compare as text.
fn stamp(at: Timestamp) -> String {
    format!("{}.000Z", at.strftime("%Y-%m-%dT%H:%M:%S"))
}

/// Each abbot's caps and what counts against them, read once per pass.
pub(crate) struct Ledger {
    /// Dollars per point of the seven-day window, when a reading priced one.
    rate: Option<f64>,
    abbots: BTreeMap<String, Standing>,
}

struct Standing {
    name: String,
    day: Option<Amount>,
    burn: Option<Amount>,
    workers: Option<u32>,
    today: f64,
    hour: f64,
    running: i64,
    awake: bool,
    /// When its open breaker releases by itself, `None` when it waits for an answer.
    breaker: Option<Option<String>>,
}

impl Standing {
    fn dollars(amount: Option<Amount>, rate: Option<f64>) -> Option<f64> {
        match amount? {
            Amount::Dollars(dollars) => Some(dollars),
            Amount::Percent(percent) => rate.map(|rate| percent * rate),
        }
    }
}

/// What the caps of every abbot read, built once from the factory.
#[derive(Clone, Default)]
pub struct Plan {
    abbots: BTreeMap<String, (String, priory_factory::abbots::caps::Caps)>,
    day_starts: Option<jiff::civil::Time>,
    book: Book,
}

impl Plan {
    pub fn of(factory: &Factory) -> Plan {
        Plan {
            abbots: factory
                .abbots
                .iter()
                .map(|(id, abbot)| {
                    let value = &abbot.value;
                    (id.clone(), (value.name.clone(), value.caps.clone()))
                })
                .collect(),
            day_starts: plan_usage::caps(factory)
                .get(&PlanWindow::SevenDay)
                .and_then(|cap| cap.day_starts),
            book: Book::new(factory),
        }
    }

    /// When the budget day that holds `now` started and when the next one starts: from the
    /// seven-day usage cap's `day_starts`, else local midnight.
    fn budget_day(&self, now: Timestamp, zone: &TimeZone) -> (Timestamp, Timestamp) {
        let starts = self.day_starts.unwrap_or(jiff::civil::Time::midnight());
        let date = now.to_zoned(zone.clone()).date();
        let at = |date: jiff::civil::Date| {
            date.to_datetime(starts)
                .to_zoned(zone.clone())
                .map_or(now, |zoned| zoned.timestamp())
        };
        let today = at(date);
        if now < today {
            return (date.yesterday().map_or(now, at), today);
        }
        (today, date.tomorrow().map_or(now, at))
    }
}

impl Ledger {
    /// Reads every abbot's spend, running workers and breaker at `now`: four queries in all.
    pub(crate) fn read(db: &Connection, plan: &Plan, now: Timestamp) -> rusqlite::Result<Ledger> {
        if plan.abbots.is_empty() {
            return Ok(Ledger {
                rate: None,
                abbots: BTreeMap::new(),
            });
        }
        let (day, _) = plan.budget_day(now, &TimeZone::system());
        let (day, hour, at) = (stamp(day), stamp(now - HOUR), stamp(now));
        let spent = crate::spend::spent_by_label(db, &plan.book, LABEL, (&day, &hour), &at)?;
        let mut running: BTreeMap<String, (i64, bool)> = BTreeMap::new();
        let mut statement = db.prepare(
            "SELECT json_extract(tasks.labels, '$.abbot'), tasks.trigger = 'cli' FROM runs
             JOIN tasks ON tasks.id = runs.task
             WHERE runs.ended IS NULL AND json_extract(tasks.labels, '$.abbot') IS NOT NULL",
        )?;
        for row in statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))? {
            let (abbot, worker): (String, bool) = row?;
            let entry = running.entry(abbot).or_default();
            match worker {
                true => entry.0 += 1,
                false => entry.1 = true,
            }
        }
        let mut breakers: BTreeMap<String, Option<String>> = BTreeMap::new();
        let mut statement = db.prepare(
            "SELECT abbot, until FROM abbot_breakers
             WHERE resumed_until IS NULL AND (until IS NULL OR until > ?1)",
        )?;
        for row in statement.query_map([&at], |row| Ok((row.get(0)?, row.get(1)?)))? {
            let (abbot, until) = row?;
            breakers.insert(abbot, until);
        }
        let rate = db
            .query_row(
                "SELECT usd_per_point FROM abbot_rate WHERE id = 1",
                [],
                |row| row.get(0),
            )
            .optional()?
            .flatten();
        let abbots = plan
            .abbots
            .iter()
            .map(|(id, (name, caps))| {
                let [today, hour] = spent.get(id).copied().unwrap_or_default();
                let (running, awake) = running.get(id).copied().unwrap_or_default();
                let standing = Standing {
                    name: name.clone(),
                    day: caps.day.map(|day| day.0),
                    burn: caps.burn.map(|burn| burn.0),
                    workers: caps.workers,
                    today,
                    hour,
                    running,
                    awake,
                    breaker: breakers.get(id).cloned(),
                };
                (id.clone(), standing)
            })
            .collect();
        Ok(Ledger { rate, abbots })
    }

    /// Why a new task of the abbot `abbot` waits, if it does: its breaker, its `day`, or, for a
    /// worker, its `workers`.
    pub(crate) fn waits(&self, abbot: &str, worker: bool) -> Option<String> {
        let standing = self.abbots.get(abbot)?;
        if let Some(until) = &standing.breaker {
            let until = match until {
                Some(until) => format!(" until {}", local_time(until)),
                None => ", until a person answers its ask".to_owned(),
            };
            return Some(format!("waits: abbot {abbot} paused by its breaker{until}"));
        }
        if let Some(day) = Standing::dollars(standing.day, self.rate)
            && standing.today >= day
        {
            return Some(format!(
                "waits: abbot {abbot} spent ${:.2} of its day cap of ${day:.2}; its wakes and workers wait for the next budget day",
                standing.today
            ));
        }
        if worker
            && let Some(max) = standing.workers
            && standing.running >= i64::from(max)
        {
            return Some(format!(
                "waits: abbot {abbot} runs {} workers",
                standing.running
            ));
        }
        None
    }

    /// The abbot's `state` and `spend`, as `priory abbots --json` and `/api/abbots/{id}` give them.
    pub(crate) fn shown(&self, abbot: &str) -> (Value, Value) {
        let Some(standing) = self.abbots.get(abbot) else {
            return (json!("asleep"), Value::Null);
        };
        let day = Standing::dollars(standing.day, self.rate);
        let state = match () {
            _ if standing.breaker.is_some() => "paused",
            _ if day.is_some_and(|day| standing.today >= day) => "capped",
            _ if standing.awake => "awake",
            _ => "asleep",
        };
        let round = |dollars: f64| (dollars * 10_000.0).round() / 10_000.0;
        let spend = json!({
            "today": round(standing.today),
            "day": day.map(round),
            "hour": round(standing.hour),
            "burn": Standing::dollars(standing.burn, self.rate).map(round),
            "rate": self.rate.map(round),
            "workers": standing.running,
        });
        (json!(state), spend)
    }
}

/// `at`, a stored moment, as a local `HH:MM`.
fn local_time(at: &str) -> String {
    at.parse::<Timestamp>()
        .map(|at| {
            at.to_zoned(TimeZone::system())
                .strftime("%H:%M")
                .to_string()
        })
        .unwrap_or_else(|_| at.to_owned())
}

/// Keeps the seven-day reading when it is fresh and new, then prices a point of the week.
fn sample(
    db: &Connection,
    factory: &Factory,
    book: &Book,
    home: &Path,
    now: Timestamp,
) -> rusqlite::Result<()> {
    let caps: BTreeMap<_, _> = plan_usage::caps(factory)
        .into_iter()
        .filter(|(window, _)| *window == PlanWindow::SevenDay)
        .collect();
    for status in plan_usage::statuses(&caps, home, now, &TimeZone::system()) {
        if let Ok((at, reading)) = status.reading {
            db.execute(
                "INSERT INTO usage_samples (at, used, resets_at) VALUES (?1, ?2, ?3)
                 ON CONFLICT (at) DO NOTHING",
                params![stamp(at), reading.used, reading.resets_at.map(stamp)],
            )?;
        }
    }
    db.execute(
        "DELETE FROM usage_samples WHERE at < ?1",
        [stamp(now - WEEK - SignedDuration::from_hours(24))],
    )?;
    price(db, book)
}

/// Prices a point of the week from the readings of the seven days up to the newest one, unless
/// that one priced it already. With no reading left, no rate.
fn price(db: &Connection, book: &Book) -> rusqlite::Result<()> {
    let newest: Option<String> =
        db.query_row("SELECT max(at) FROM usage_samples", [], |row| row.get(0))?;
    let Some(newest) = newest else {
        db.execute("DELETE FROM abbot_rate", [])?;
        return Ok(());
    };
    let priced: bool = db.query_row(
        "SELECT EXISTS (SELECT 1 FROM abbot_rate WHERE id = 1 AND sample = ?1)",
        [&newest],
        |row| row.get(0),
    )?;
    if priced {
        return Ok(());
    }
    let since = newest
        .parse::<Timestamp>()
        .map(|at| stamp(at - WEEK))
        .unwrap_or_default();
    let samples: Vec<(String, f64, Option<String>)> = db
        .prepare("SELECT at, used, resets_at FROM usage_samples WHERE at >= ?1 ORDER BY at")?
        .query_map([&since], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let rate = match rise(&samples, &since) {
        Some((from, rise)) if rise > 0.0 => {
            let spent = crate::spend::spent_between(db, book, &from, &newest)?;
            (spent > 0.0).then(|| spent / rise)
        }
        _ => None,
    };
    db.execute(
        "INSERT INTO abbot_rate (id, sample, usd_per_point) VALUES (1, ?1, ?2)
         ON CONFLICT (id) DO UPDATE SET sample = excluded.sample, usd_per_point = excluded.usd_per_point",
        params![newest, rate],
    )?;
    Ok(())
}

/// Where the readings in `samples`, oldest first, start counting, and how many points they rose
/// from there: each step up within one window, and a new window's whole reading. The first
/// window's start counts as a reading of 0 when it is after `since`.
fn rise(samples: &[(String, f64, Option<String>)], since: &str) -> Option<(String, f64)> {
    let (first_at, first_used, first_resets) = samples.first()?;
    let opened = first_resets
        .as_deref()
        .and_then(|resets| resets.parse::<Timestamp>().ok())
        .map(|resets| stamp(resets - WEEK))
        .filter(|opened| opened.as_str() >= since && opened < first_at);
    let (from, mut rise) = match opened {
        Some(opened) => (opened, *first_used),
        None => (first_at.clone(), 0.0),
    };
    for pair in samples.windows(2) {
        let [(_, before, resets_before), (_, after, resets_after)] = pair else {
            continue;
        };
        rise += match resets_before == resets_after {
            true => (after - before).max(0.0),
            false => *after,
        };
    }
    Some((from, rise))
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
        return Ok(());
    }
    let plan = Plan::of(factory);
    sample(db, factory, &plan.book, home, now)?;
    let at = stamp(now);
    db.execute(
        "DELETE FROM abbot_breakers WHERE until <= ?1 OR resumed_until <= ?1",
        [&at],
    )?;
    let ledger = Ledger::read(db, &plan, now)?;
    let tx = db.transaction()?;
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
            trip(&tx, &plan, id, standing, (burn, ledger.rate), now)?;
        }
    }
    tx.commit()
}

/// Opens the breaker of the abbot `id`, which spent past `burn` in the last hour, and puts its one
/// ask on its newest task.
fn trip(
    tx: &Transaction,
    plan: &Plan,
    id: &str,
    standing: &Standing,
    (burn, rate): (f64, Option<f64>),
    now: Timestamp,
) -> rusqlite::Result<()> {
    let label = format!("$.{LABEL}");
    let host: Option<i64> = tx.query_row(
        "SELECT max(id) FROM tasks WHERE json_extract(labels, ?1) = ?2",
        params![label, id],
        |row| row.get(0),
    )?;
    let Some(host) = host else {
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
        "{} {spent}. {wakes}. Resume, or stay paused until {offer}?",
        standing.name
    );
    let name = format!("abbot-{id}-burn-{}", now.as_second());
    let options = [RESUME.to_owned(), format!("{STAY} {offer}")];
    let title = format!("{} paused by its breaker", standing.name);
    crate::tools::ask_person(tx, host, &name, &question, &options, Some(&title))?;
    let ask: i64 = tx.query_row("SELECT id FROM asks WHERE name = ?1", [&name], |row| {
        row.get(0)
    })?;
    tx.execute(
        "INSERT INTO abbot_breakers (abbot, tripped, ask, offer) VALUES (?1, ?2, ?3, ?4)",
        params![id, stamp(now), ask, stamp(next_day)],
    )?;
    Ok(())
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
    let now = priory_intake::intake::now().unwrap_or_else(|_| Timestamp::now());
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
    Ok(Some(Ok(reply)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use priory_factory::abbots::Abbot;
    use priory_factory::factory::{Loaded, Price};

    const NOW: &str = "2026-12-19T12:00:00Z";

    /// A factory with the abbot Lookout under `caps`, and tokens priced at $1 per million in and out.
    fn factory(caps: Value) -> Factory {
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
        };
        factory.prices.insert("m1".into(), price);
        factory
    }

    /// Task `id` of Lookout: a wake, or a worker with trigger `cli`, in `state`.
    fn task(db: &Connection, id: i64, trigger: &str, state: &str) {
        db.execute(
            "INSERT INTO tasks (id, key, workflow, step, state, band, lane, lane_derived, trigger, source, entered, labels)
             VALUES (?1, 'k' || ?1, 'w', 's', ?3, 'now', 'me/lookout', 0, ?2, 's', 'now', '{\"abbot\":\"lookout\"}')",
            params![id, trigger, state],
        )
        .unwrap();
    }

    /// A model step of task `task` at `time` that spent `dollars`.
    fn spent(db: &Connection, task: i64, time: &str, dollars: f64) {
        let data = json!({ "task": task.to_string(), "decider": "model", "model": "m1",
            "tokens": { "input": (dollars * 1_000_000.0) as i64 } });
        db.execute(
            "INSERT INTO trace (id, type, time, event)
             VALUES (lower(hex(randomblob(16))), 'factory.step.ended', ?1, json_object('data', json(?2)))",
            params![time, data.to_string()],
        )
        .unwrap();
    }

    fn sampled(db: &Connection, at: &str, used: f64, resets_at: &str) {
        db.execute(
            "INSERT INTO usage_samples (at, used, resets_at) VALUES (?1, ?2, ?3)",
            params![at, used, resets_at],
        )
        .unwrap();
    }

    #[test]
    fn a_worker_waits_while_its_abbot_runs_as_many_workers_as_its_cap() {
        let db = crate::state::memory();
        let plan = Plan::of(&factory(json!({ "workers": 1 })));
        task(&db, 1, "cli", "running");
        db.execute(
            "INSERT INTO runs (task, step, tmux, session) VALUES (1, 's', 'priory-1', 's')",
            [],
        )
        .unwrap();
        let ledger = Ledger::read(&db, &plan, NOW.parse().unwrap()).unwrap();

        assert_eq!(
            ledger.waits("lookout", true).as_deref(),
            Some("waits: abbot lookout runs 1 workers")
        );
        assert_eq!(ledger.waits("lookout", false), None);
    }

    #[test]
    fn a_percent_day_cap_is_priced_from_the_weeks_spend_over_the_readings_rise() {
        let db = crate::state::memory();
        let factory = factory(json!({ "day": "2%" }));
        let plan = Plan::of(&factory);
        task(&db, 1, "alerts", "done");
        // The window opened on the 13th at 0%, so $40 rose it by 20 points: a point is $2, 2% is $4.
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
        spent(&db, 1, "2026-12-19T10:00:00.000Z", 8.0);
        price(&db, &plan.book).unwrap();
        let ledger = Ledger::read(&db, &plan, NOW.parse().unwrap()).unwrap();

        let (state, spend) = ledger.shown("lookout");
        assert_eq!(state, "capped");
        assert_eq!(
            (spend["rate"].clone(), spend["day"].clone()),
            (json!(2.0), json!(4.0))
        );
        assert_eq!(
            ledger.waits("lookout", false).as_deref(),
            Some(
                "waits: abbot lookout spent $8.00 of its day cap of $4.00; its wakes and workers wait for the next budget day"
            )
        );
    }

    #[test]
    fn a_reading_that_did_not_rise_prices_nothing_and_holds_nothing() {
        let db = crate::state::memory();
        let plan = Plan::of(&factory(json!({ "day": "2%" })));
        task(&db, 1, "alerts", "done");
        sampled(
            &db,
            "2026-12-13T12:00:00.000Z",
            0.0,
            "2026-12-20T00:00:00.000Z",
        );
        sampled(
            &db,
            "2026-12-19T11:00:00.000Z",
            0.0,
            "2026-12-20T00:00:00.000Z",
        );
        spent(&db, 1, "2026-12-19T10:00:00.000Z", 8.0);
        price(&db, &plan.book).unwrap();
        let ledger = Ledger::read(&db, &plan, NOW.parse().unwrap()).unwrap();

        let (state, spend) = ledger.shown("lookout");
        assert_eq!(
            (state, spend["rate"].clone(), spend["day"].clone()),
            (json!("asleep"), Value::Null, Value::Null)
        );
        assert_eq!(ledger.waits("lookout", false), None);
    }

    fn at(day: u32, hour: u32) -> String {
        format!("2026-12-{day:02}T{hour:02}:00:00.000Z")
    }

    #[test]
    fn a_rise_counts_steps_up_and_a_new_windows_whole_reading() {
        let old = Some(at(15, 0));
        let new = Some(at(22, 0));
        let samples = vec![
            (at(12, 0), 10.0, old.clone()),
            (at(13, 0), 14.0, old.clone()),
            (at(14, 0), 13.0, old),
            (at(15, 1), 3.0, new),
        ];
        assert_eq!(rise(&samples, &at(11, 0)), Some((at(12, 0), 7.0)));
    }

    #[test]
    fn a_windows_start_inside_the_span_counts_as_a_reading_of_zero() {
        let samples = vec![(at(16, 0), 5.0, Some(at(22, 0)))];
        assert_eq!(rise(&samples, &at(12, 0)), Some((at(15, 0), 5.0)));
    }
}
