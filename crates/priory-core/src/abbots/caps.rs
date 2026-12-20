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
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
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

/// What a new task of an abbot is: a wake one of its triggers started, a worker a wake added, or a
/// wake its message trigger started.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Task {
    Wake,
    Worker,
    Message,
}

/// Each abbot's caps and what counts against them, read once per pass.
pub(crate) struct Ledger {
    /// Dollars per point of the seven-day window, when a reading priced one.
    rate: Option<f64>,
    /// When the next budget day starts, which a `day` cap waits for.
    day_ends: Timestamp,
    abbots: BTreeMap<String, Standing>,
    pub(super) projects: super::projects::Slots,
}

struct Standing {
    name: String,
    day: Option<Amount>,
    burn: Option<Amount>,
    workers: Option<u32>,
    today: f64,
    hour: f64,
    running: i64,
    working: Working,
    /// A message of the person's waits to start a wake, so no other wake starts before it.
    message: bool,
    /// When a person retired it, if one did.
    retired: Option<String>,
    /// When its open breaker releases by itself, `None` when it waits for an answer.
    breaker: Option<Option<String>>,
    /// When its open breaker tripped.
    tripped: Option<String>,
}

/// Which of an abbot's wakes work now: a run that waits on a person's ask or on a wait does not.
#[derive(Clone, Default)]
struct Working {
    wake: bool,
    message: bool,
    /// When the earliest of its working wakes' runs started.
    since: Option<String>,
}

/// An abbot's state as its panel shows it: the word, its caps' spend, and when the state started
/// and when it ends by itself, as stored moments.
pub(crate) struct Shown {
    pub state: Value,
    pub spend: Value,
    pub since: Option<String>,
    pub until: Option<String>,
}

impl Standing {
    /// Whether a percent cap is set while no rate prices it, so it holds nothing.
    fn unpriced(&self, rate: Option<f64>) -> bool {
        rate.is_none()
            && [self.day, self.burn]
                .iter()
                .any(|amount| matches!(amount, Some(Amount::Percent(_))))
    }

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
    projects: super::projects::Caps,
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
            projects: super::projects::Caps::of(factory),
        }
    }

    /// The spend book the caps price with, which prices an abbot's tasks one by one for its panel.
    pub(crate) fn book(&self) -> &Book {
        &self.book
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
    /// Reads every abbot's spend, running workers, waiting message and breaker at `now`: five queries
    /// in all.
    pub(crate) fn read(db: &Connection, plan: &Plan, now: Timestamp) -> rusqlite::Result<Ledger> {
        if plan.abbots.is_empty() {
            return Ok(Ledger {
                rate: None,
                day_ends: now,
                abbots: BTreeMap::new(),
                projects: Default::default(),
            });
        }
        let (day, day_ends) = plan.budget_day(now, &TimeZone::system());
        let (day, hour, at) = (stamp(day), stamp(now - HOUR), stamp(now));
        let spent = crate::spend::spent_by_label(db, &plan.book, LABEL, (&day, &hour), &at)?;
        let mut running: BTreeMap<String, (i64, Working)> = BTreeMap::new();
        // A wake's run that asked a person, or waits, only ends its turn: it works no more.
        let mut statement = db.prepare(
            "SELECT json_extract(tasks.labels, '$.abbot'), tasks.trigger,
               tasks.state = 'running'
               AND NOT EXISTS (SELECT 1 FROM asks WHERE asks.run = runs.id
                 AND asks.answer IS NULL AND asks.withdrawn IS NULL)
               AND NOT EXISTS (SELECT 1 FROM waits WHERE waits.run = runs.id
                 AND waits.fired IS NULL AND waits.withdrawn IS NULL)
               AND NOT EXISTS (SELECT 1 FROM consults WHERE consults.task = tasks.id
                 AND consults.outcome IS NULL),
               runs.started
             FROM runs JOIN tasks ON tasks.id = runs.task
             WHERE runs.ended IS NULL AND json_extract(tasks.labels, '$.abbot') IS NOT NULL",
        )?;
        let rows = statement.query_map([], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })?;
        for row in rows {
            let (abbot, trigger, works, started): (String, String, bool, String) = row?;
            let message = trigger == priory_factory::abbots::messages(&abbot);
            let entry = running.entry(abbot).or_default();
            match trigger.as_str() {
                "cli" => entry.0 += 1,
                _ if !works => {}
                _ => {
                    if message {
                        entry.1.message = true;
                    } else {
                        entry.1.wake = true;
                    }
                    let since = entry.1.since.get_or_insert_with(|| started.clone());
                    if started < *since {
                        *since = started;
                    }
                }
            }
        }
        let mut breakers: BTreeMap<String, (Option<String>, String)> = BTreeMap::new();
        let mut statement = db.prepare(
            "SELECT abbot, until, tripped FROM abbot_breakers
             WHERE resumed_until IS NULL AND (until IS NULL OR until > ?1)",
        )?;
        let rows = statement.query_map([&at], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
        for row in rows {
            let (abbot, until, tripped) = row?;
            breakers.insert(abbot, (until, tripped));
        }
        let mut messages = std::collections::BTreeSet::new();
        let mut statement = db.prepare(
            "SELECT json_extract(labels, '$.abbot') FROM tasks
             WHERE state IN ('queued', 'ready') AND trigger = 'abbot-' || json_extract(labels, '$.abbot')",
        )?;
        for row in statement.query_map([], |row| row.get::<_, String>(0))? {
            messages.insert(row?);
        }
        let mut retired = BTreeMap::new();
        let mut statement = db.prepare("SELECT abbot, at FROM abbot_states WHERE retired")?;
        for row in statement.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get(1)?)))? {
            let (abbot, at): (String, String) = row?;
            retired.insert(abbot, at);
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
                let (running, working) = running.get(id).cloned().unwrap_or_default();
                let breaker = breakers.get(id);
                let standing = Standing {
                    name: name.clone(),
                    day: caps.day.map(|day| day.0),
                    burn: caps.burn.map(|burn| burn.0),
                    workers: caps.workers,
                    today,
                    hour,
                    running,
                    working,
                    message: messages.contains(id),
                    retired: retired.get(id).cloned(),
                    breaker: breaker.map(|(until, _)| until.clone()),
                    tripped: breaker.map(|(_, tripped)| tripped.clone()),
                };
                (id.clone(), standing)
            })
            .collect();
        let projects = super::projects::Slots::read(db, &plan.projects)?;
        Ok(Ledger {
            rate,
            day_ends,
            abbots,
            projects,
        })
    }

    /// Why a new task of the abbot `abbot` waits, if it does: its breaker, its `day`, for a
    /// worker its `workers`, for a message another wake that runs, and for a wake a message that
    /// waits. A message waits on the breaker only until a person answers its ask.
    pub(crate) fn waits(&self, abbot: &str, task: Task) -> Option<String> {
        let standing = self.abbots.get(abbot)?;
        let message = task == Task::Message;
        if message && let Some(None) = &standing.breaker {
            return Some(format!(
                "waits: abbot {abbot} paused by its breaker; the message starts a wake once a person answers its ask"
            ));
        }
        if let Some(until) = standing.breaker.as_ref().filter(|_| !message) {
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
        if let Some(reason) = self.overlaps(abbot, task) {
            return Some(reason);
        }
        if task == Task::Wake && standing.message {
            return Some(format!(
                "waits: abbot {abbot} has a message waiting; its wakes start after it"
            ));
        }
        if task == Task::Worker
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

    /// Why a run of the abbot's task waits for another of its wakes, if it does: a message never
    /// runs beside a working wake, nor a wake beside a working message wake. It holds a wake that an
    /// answer woke, too, which the caps of `waits` do not.
    pub(crate) fn overlaps(&self, abbot: &str, task: Task) -> Option<String> {
        let working = &self.abbots.get(abbot)?.working;
        match task {
            Task::Message if working.wake => Some(format!(
                "waits: abbot {abbot} is awake; the message waits for its wake to end"
            )),
            Task::Wake if working.message => Some(format!(
                "waits: abbot {abbot} is answering a message; its wakes start after it"
            )),
            _ => None,
        }
    }

    /// The abbot's `state` and `spend`, as `priory abbots --json` and `/api/abbots/{id}` give them,
    /// with when the state started and when it ends by itself. An abbot asleep has no start here:
    /// its panel reads it from its last wake.
    pub(crate) fn shown(&self, abbot: &str) -> Shown {
        let Some(standing) = self.abbots.get(abbot) else {
            return Shown {
                state: json!("asleep"),
                spend: Value::Null,
                since: None,
                until: None,
            };
        };
        let day = Standing::dollars(standing.day, self.rate);
        let (state, since, until) = match () {
            _ if standing.breaker.is_some() => (
                "paused",
                standing.tripped.clone(),
                standing.breaker.clone().flatten(),
            ),
            _ if day.is_some_and(|day| standing.today >= day) => {
                ("capped", None, Some(stamp(self.day_ends)))
            }
            _ if standing.working.wake || standing.working.message => {
                ("awake", standing.working.since.clone(), None)
            }
            _ if standing.retired.is_some() => ("retired", standing.retired.clone(), None),
            _ => ("asleep", None, None),
        };
        let round = |dollars: f64| (dollars * 10_000.0).round() / 10_000.0;
        let spend = json!({
            "today": round(standing.today),
            "day": day.map(round),
            "hour": round(standing.hour),
            "burn": Standing::dollars(standing.burn, self.rate).map(round),
            "rate": self.rate.map(round),
            "workers": standing.running,
            "unpriced": standing.unpriced(self.rate),
        });
        Shown {
            state: json!(state),
            spend,
            since,
            until,
        }
    }
}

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

/// The least rise, or span of readings, that prices a point when no window's start anchors them.
const LEAST_RISE: f64 = 2.0;
const LEAST_SPAN: SignedDuration = SignedDuration::from_hours(6);

/// Where the readings in `samples`, oldest first, start counting, and how many points they rose
/// from there: each step up within one window, and a new window's whole reading. The first
/// window's start counts as a reading of 0 when it is after `since`. Counting from the first
/// reading instead, they need a rise of `LEAST_RISE` or a span of `LEAST_SPAN`: a first reading
/// late in a priced step would price the point many times too cheap.
fn rise(samples: &[(String, f64, Option<String>)], since: &str) -> Option<(String, f64)> {
    let (first_at, first_used, first_resets) = samples.first()?;
    let opened = first_resets
        .as_deref()
        .and_then(|resets| resets.parse::<Timestamp>().ok())
        .map(|resets| stamp(resets - WEEK))
        .filter(|opened| opened.as_str() >= since && opened < first_at);
    let anchored = opened.is_some();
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
    let span = match (
        first_at.parse::<Timestamp>(),
        samples.last()?.0.parse::<Timestamp>(),
    ) {
        (Ok(first), Ok(last)) => last.duration_since(first),
        _ => SignedDuration::ZERO,
    };
    if !anchored && rise < LEAST_RISE && span < LEAST_SPAN {
        return None;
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
        db.execute("DELETE FROM abbot_notices", [])?;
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
    // A read that turns into a write fails at once while another connection writes.
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    ask_again(&tx)?;
    tx.execute("DELETE FROM abbot_notices", [])?;
    for (id, standing) in &ledger.abbots {
        if standing.unpriced(ledger.rate) {
            tx.execute(
                "INSERT INTO abbot_notices (abbot, line) VALUES (?1, ?2)",
                params![id, format!("abbot {id}: {UNPRICED}")],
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
            trip(&tx, &plan, id, standing, (burn, ledger.rate), now)?;
        }
    }
    tx.commit()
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
        "INSERT INTO asks (task, step, kind, name, question, options, title)
         SELECT id, step, 'agent', 'abbot-breaker-' || id, ?2, ?3, ?4 FROM tasks WHERE id = ?1",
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
            ledger.waits("lookout", Task::Worker).as_deref(),
            Some("waits: abbot lookout runs 1 workers")
        );
        assert_eq!(ledger.waits("lookout", Task::Wake), None);
    }

    #[test]
    fn a_waiting_message_holds_new_wakes_and_starts_once_the_running_wake_ends() {
        let db = crate::state::memory();
        let plan = Plan::of(&factory(json!({})));
        task(&db, 1, "alerts", "running");
        task(&db, 2, "abbot-lookout", "queued");
        db.execute(
            "INSERT INTO runs (task, step, tmux, session) VALUES (1, 's', 'priory-1', 's')",
            [],
        )
        .unwrap();
        let waits = |task| {
            Ledger::read(&db, &plan, NOW.parse().unwrap())
                .unwrap()
                .waits("lookout", task)
        };
        let held =
            Some("waits: abbot lookout has a message waiting; its wakes start after it".to_owned());

        assert_eq!(waits(Task::Wake), held);
        assert!(waits(Task::Message).is_some_and(|reason| reason.contains("is awake")));
        db.execute("UPDATE runs SET ended = 'now'", []).unwrap();
        assert_eq!((waits(Task::Message), waits(Task::Wake)), (None, held));
    }

    #[test]
    fn a_wake_whose_run_asked_a_person_is_not_awake_and_a_working_message_wake_holds_wakes() {
        let db = crate::state::memory();
        let plan = Plan::of(&factory(json!({})));
        task(&db, 1, "alerts", "running");
        db.execute_batch(
            "INSERT INTO runs (id, task, step, tmux, session) VALUES (1, 1, 's', 'priory-1', 's1');
             INSERT INTO asks (task, run, step, kind, question, options)
               VALUES (1, 1, 's', 'agent', 'Review #7?', '[\"yes\",\"no\"]');",
        )
        .unwrap();
        let read = || Ledger::read(&db, &plan, NOW.parse().unwrap()).unwrap();

        assert_eq!(read().waits("lookout", Task::Message), None);
        assert_eq!(read().shown("lookout").state, "asleep");
        task(&db, 2, "abbot-lookout", "running");
        db.execute(
            "INSERT INTO runs (id, task, step, tmux, session) VALUES (2, 2, 's', 'priory-2', 's2')",
            [],
        )
        .unwrap();
        assert_eq!(
            read().waits("lookout", Task::Wake).as_deref(),
            Some("waits: abbot lookout is answering a message; its wakes start after it")
        );
        assert_eq!(read().shown("lookout").state, "awake");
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

        let Shown { state, spend, .. } = ledger.shown("lookout");
        assert_eq!(state, "capped");
        assert_eq!(
            (spend["rate"].clone(), spend["day"].clone()),
            (json!(2.0), json!(4.0))
        );
        assert_eq!(
            ledger.waits("lookout", Task::Wake).as_deref(),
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

        let Shown { state, spend, .. } = ledger.shown("lookout");
        assert_eq!(
            (state, spend["rate"].clone(), spend["day"].clone()),
            (json!("asleep"), Value::Null, Value::Null)
        );
        assert_eq!(ledger.waits("lookout", Task::Wake), None);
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
    fn readings_no_window_start_anchors_need_a_rise_of_two_points_or_six_hours() {
        let unanchored = |rise_by: f64, hours: u32| {
            let samples = vec![
                (at(18, 0), 10.0, None),
                (at(18, hours), 10.0 + rise_by, None),
            ];
            rise(&samples, &at(11, 0))
        };
        assert_eq!(unanchored(1.0, 1), None);
        assert_eq!(unanchored(2.0, 1), Some((at(18, 0), 2.0)));
        assert_eq!(unanchored(1.0, 6), Some((at(18, 0), 1.0)));
    }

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

    /// Lookout under `burn = 1.0` spent $1.20 in the last hour, with wake 2 asleep on a daemon
    /// wait, and a tick tripped its breaker.
    fn tripped() -> (Connection, Factory) {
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
    fn a_paused_abbot_shows_when_it_tripped_and_a_retired_one_when_it_was_retired() {
        let (db, factory) = tripped();
        let plan = Plan::of(&factory);
        let read = |db: &Connection| Ledger::read(db, &plan, NOW.parse().unwrap()).unwrap();

        let paused = read(&db).shown("lookout");
        assert_eq!(paused.state, "paused");
        assert_eq!(paused.since.as_deref(), Some("2026-12-19T12:00:00.000Z"));
        assert_eq!(paused.until, None, "it waits for an answer");

        db.execute(
            "UPDATE abbot_breakers SET until = '2026-12-19T14:00:00.000Z'",
            [],
        )
        .unwrap();
        assert_eq!(
            read(&db).shown("lookout").until.as_deref(),
            Some("2026-12-19T14:00:00.000Z")
        );

        db.execute_batch(
            "DELETE FROM abbot_breakers;
             INSERT INTO abbot_states (abbot, retired, at, message)
               VALUES ('lookout', 1, '2026-12-18T22:10:00Z', 'm');",
        )
        .unwrap();
        let retired = read(&db).shown("lookout");
        assert_eq!(retired.state, "retired");
        assert_eq!(retired.since.as_deref(), Some("2026-12-18T22:10:00Z"));
        assert_eq!(retired.until, None);
    }

    #[test]
    fn a_capped_abbot_is_capped_until_the_next_budget_day() {
        let db = crate::state::memory();
        let plan = Plan::of(&factory(json!({ "day": 1.0 })));
        task(&db, 1, "alerts", "done");
        spent(&db, 1, "2026-12-19T11:00:00.000Z", 1.5);
        let now: Timestamp = NOW.parse().unwrap();

        let capped = Ledger::read(&db, &plan, now).unwrap().shown("lookout");

        let (_, next) = plan.budget_day(now, &TimeZone::system());
        assert_eq!(capped.state, "capped");
        assert_eq!(capped.until, Some(stamp(next)));
        assert!(next > now, "{next}");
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

    #[test]
    fn a_windows_start_inside_the_span_counts_as_a_reading_of_zero() {
        let samples = vec![(at(16, 0), 5.0, Some(at(22, 0)))];
        assert_eq!(rise(&samples, &at(12, 0)), Some((at(15, 0), 5.0)));
    }
}
