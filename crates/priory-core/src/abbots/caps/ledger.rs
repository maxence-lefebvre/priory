//! The ledger: what every abbot spent and runs, read once per pass, and the waits and panel state
//! it gives.

use super::{HOUR, Ledger, Plan, Shown, Standing, Task, Working, local_time, stamp};
use crate::plan_usage;
use crate::spend::Book;
use jiff::Timestamp;
use jiff::tz::TimeZone;
use priory_factory::abbots::LABEL;
use priory_factory::factory::Factory;
use priory_factory::usage::PlanWindow;
use rusqlite::{Connection, OptionalExtension};
use serde_json::{Value, json};
use std::collections::BTreeMap;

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
            projects: crate::abbots::projects::Caps::of(factory),
        }
    }

    /// The spend book the caps price with, which prices an abbot's tasks one by one for its panel.
    pub(crate) fn book(&self) -> &Book {
        &self.book
    }

    /// When the budget day that holds `now` started and when the next one starts: from the
    /// seven-day usage cap's `day_starts`, else local midnight.
    pub(super) fn budget_day(&self, now: Timestamp, zone: &TimeZone) -> (Timestamp, Timestamp) {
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
    /// Reads every abbot's spend, running workers, waiting message and breaker at `now`: six queries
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
        // A worker whose worktree a thread makes runs as soon as it is made.
        let mut statement = db.prepare(&format!(
            "SELECT json_extract(tasks.labels, '$.abbot') FROM starts
             JOIN tasks ON tasks.id = starts.task
             WHERE tasks.trigger = 'cli' AND json_extract(tasks.labels, '$.abbot') IS NOT NULL
               AND {}",
            crate::state::LIVE_START
        ))?;
        for abbot in statement.query_map([], |row| row.get::<_, String>(0))? {
            running.entry(abbot?).or_default().0 += 1;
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
        let projects = crate::abbots::projects::Slots::read(db, &plan.projects)?;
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::abbots::caps::fixtures::*;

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
    fn a_worker_whose_worktree_is_being_made_counts_against_its_abbots_cap() {
        let db = crate::state::memory();
        let plan = Plan::of(&factory(json!({ "workers": 1 })));
        task(&db, 1, "cli", "queued");
        db.execute("INSERT INTO starts (task, agent) VALUES (1, 'a')", [])
            .unwrap();

        let ledger = Ledger::read(&db, &plan, NOW.parse().unwrap()).unwrap();

        assert_eq!(
            ledger.waits("lookout", Task::Worker).as_deref(),
            Some("waits: abbot lookout runs 1 workers")
        );
    }
}
