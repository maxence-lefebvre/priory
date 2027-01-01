//! What `priory abbots` prints and `GET /api/abbots/{id}` serves: each abbot's state and spend,
//! its items that need a person, its workers and wakes, its items closed in the last 7 days, and
//! its automations.

mod activity;
pub(crate) mod caps;
pub mod order;
mod plan;
pub(crate) mod projects;
pub use caps::UNPRICED;
pub(crate) mod states;
pub(crate) mod wakes;

use jiff::civil::Weekday;
use jiff::{SignedDuration, Timestamp};
use priory_factory::abbots::{LABEL, read_avatar};
use priory_factory::factory::{Factory, Trigger};
use rusqlite::Connection;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// How far back an item counts as closed.
const CLOSED_FOR: SignedDuration = SignedDuration::from_hours(7 * 24);

/// The most closed items an abbot lists.
const CLOSED_SHOWN: usize = 5;

/// The desk items that need a person: open asks and stopped tasks.
const NEEDS: [&str; 4] = ["ask", "blocked", "failed", "prompt"];

/// What every abbot's panel reads from the state: one desk, one ledger, each labelled task's
/// abbot, and the labelled tasks closed in `CLOSED_FOR`.
struct Read {
    desk: Value,
    ledger: caps::Ledger,
    owners: BTreeMap<i64, String>,
    closed: BTreeMap<String, (usize, Vec<Value>)>,
}

impl Read {
    fn of(
        db: &Connection,
        home: &Path,
        plan: &caps::Plan,
        now: Timestamp,
    ) -> rusqlite::Result<Read> {
        let since = (now - CLOSED_FOR).to_string();
        Ok(Read {
            desk: crate::listing::desk(db, home, false, now)?,
            ledger: caps::Ledger::read(db, plan, now)?,
            owners: owners(db)?,
            closed: crate::listing::closed_labelled(db, LABEL, &since, CLOSED_SHOWN)?,
        })
    }
}

/// The abbot of each task that carries the abbot label.
fn owners(db: &Connection) -> rusqlite::Result<BTreeMap<i64, String>> {
    db.prepare_cached(&format!(
        "SELECT id, json_extract(labels, '$.{LABEL}') FROM tasks
         WHERE json_extract(labels, '$.{LABEL}') IS NOT NULL"
    ))?
    .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
    .collect()
}

/// One abbot as its file names it, with its triggers.
pub struct Abbot {
    name: String,
    description: Option<String>,
    lane: String,
    agent: String,
    /// The avatar's path in the factory folder, when it is set and was valid at load.
    avatar: Option<PathBuf>,
    triggers: Vec<(String, Trigger)>,
    projects: BTreeMap<String, priory_factory::abbots::projects::Project>,
}

/// Every abbot of a factory, by id, and the factory folder their avatars sit in.
#[derive(Default)]
pub struct Abbots(BTreeMap<String, Abbot>, PathBuf, caps::Plan);

impl Abbots {
    pub fn of(factory: &Factory) -> Abbots {
        let abbots = factory.abbots.iter().map(|(id, abbot)| {
            let abbot = &abbot.value;
            let triggers = abbot
                .triggers
                .iter()
                .filter_map(|name| {
                    let trigger = factory.triggers.get(name)?;
                    Some((name.clone(), trigger.value.clone()))
                })
                .collect();
            let avatar = abbot
                .avatar
                .as_ref()
                .filter(|avatar| read_avatar(&factory.dir, avatar).is_ok())
                .cloned();
            let shown = Abbot {
                name: abbot.name.clone(),
                description: abbot.description.clone(),
                lane: abbot.lane.clone(),
                agent: abbot.agent.clone(),
                avatar,
                triggers,
                projects: abbot.projects.clone(),
            };
            (id.clone(), shown)
        });
        Abbots(
            abbots.collect(),
            factory.dir.clone(),
            caps::Plan::of(factory),
        )
    }

    /// Each abbot with its counts and automations, as `priory abbots --json` prints them.
    pub fn list(&self, db: &Connection, home: &Path, now: Timestamp) -> rusqlite::Result<Value> {
        let mut listed = self.panels(db, home, now)?;
        for abbot in &mut listed {
            abbot["needs"] = json!(abbot["needs"].as_array().map_or(0, Vec::len));
        }
        Ok(json!({ "abbots": listed }))
    }

    /// How many items of `desk` wait on the person for each abbot, by id, as its panel's `needs`
    /// counts them: what the rail shows, read with the desk and not with every panel.
    pub fn waiting(&self, db: &Connection, desk: &Value) -> rusqlite::Result<Value> {
        let owners = owners(db)?;
        let mut counts: BTreeMap<&str, u64> = self.0.keys().map(|id| (id.as_str(), 0)).collect();
        for item in desk["items"].as_array().into_iter().flatten() {
            if !NEEDS.contains(&item["kind"].as_str().unwrap_or_default()) {
                continue;
            }
            let owner = item["task"].as_i64().and_then(|task| owners.get(&task));
            if let Some(count) = owner.and_then(|id| counts.get_mut(id.as_str())) {
                *count += 1;
            }
        }
        Ok(json!(counts))
    }

    /// Each abbot as `show` gives it but without its plans' issues, by id, read against one desk
    /// and one ledger.
    pub fn panels(
        &self,
        db: &Connection,
        home: &Path,
        now: Timestamp,
    ) -> rusqlite::Result<Vec<Value>> {
        let read = Read::of(db, home, &self.2, now)?;
        let mut listed = Vec::new();
        for id in self.0.keys() {
            listed.push(
                self.read(db, &read, (id, false), now)?
                    .expect("the id is listed"),
            );
        }
        Ok(listed)
    }

    /// The abbot `id` with its lists and its plans' issues, or none without such an abbot.
    pub fn show(
        &self,
        db: &Connection,
        home: &Path,
        id: &str,
        now: Timestamp,
    ) -> rusqlite::Result<Option<Value>> {
        if !self.0.contains_key(id) {
            return Ok(None);
        }
        let read = Read::of(db, home, &self.2, now)?;
        self.read(db, &read, (id, true), now)
    }

    /// The abbot `id`'s name, state and when that state ends, as its panel shows them, or null
    /// fields for an abbot the factory lacks.
    pub fn state(&self, db: &Connection, id: &str, now: Timestamp) -> rusqlite::Result<Value> {
        let Some(abbot) = self.0.get(id) else {
            return Ok(json!({ "name": null, "state": null, "until": null }));
        };
        let status = match crate::runners::local_consumer(db)?.1 {
            true => None,
            false => {
                let ledger = caps::Ledger::read(db, &self.2, now)?;
                Some(self.local(db, &ledger, id, now)?)
            }
        };
        let status = crate::runners::abbots::chosen(db, id, status)?;
        Ok(json!({ "name": abbot.name, "state": status["state"], "until": status["state_until"] }))
    }

    /// Each abbot's id and name.
    pub fn names(&self) -> impl Iterator<Item = (&str, &str)> {
        self.0
            .iter()
            .map(|(id, abbot)| (id.as_str(), abbot.name.as_str()))
    }

    /// The abbot `id`'s avatar bytes and content type, checked again on this read, or none without
    /// an avatar, or why the file no longer passes.
    /// Whether the factory has an abbot `id`.
    pub fn knows(&self, id: &str) -> bool {
        self.0.contains_key(id)
    }

    /// The names of the triggers abbot `id` owns now, none for an abbot the factory lacks.
    pub fn owned(&self, id: &str) -> Vec<String> {
        let triggers = self.0.get(id).map(|abbot| &abbot.triggers[..]);
        let names = triggers.unwrap_or_default().iter();
        names.map(|(name, _)| name.clone()).collect()
    }

    pub fn avatar(&self, id: &str) -> Option<Result<(Vec<u8>, &'static str), String>> {
        let avatar = self.0.get(id)?.avatar.as_ref()?;
        Some(read_avatar(&self.1, avatar))
    }

    fn read(
        &self,
        db: &Connection,
        read: &Read,
        (id, issues): (&str, bool),
        now: Timestamp,
    ) -> rusqlite::Result<Option<Value>> {
        let Some(abbot) = self.0.get(id) else {
            return Ok(None);
        };
        let ledger = &read.ledger;
        let ids: std::collections::BTreeSet<i64> = read
            .owners
            .iter()
            .filter(|(_, owner)| owner.as_str() == id)
            .map(|(task, _)| *task)
            .collect();
        let mut needs: Vec<Value> = read.desk["items"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|item| NEEDS.contains(&item["kind"].as_str().unwrap_or_default()))
            .filter(|item| {
                item["task"]
                    .as_i64()
                    .is_some_and(|task| ids.contains(&task))
            })
            .cloned()
            .collect();
        needs.sort_by(|a, b| a["since"].as_str().cmp(&b["since"].as_str()));
        let (closed_count, closed) = read.closed.get(id).cloned().unwrap_or_default();
        let paused = crate::state::pause_banner(db)?.is_some();
        let mut automations = Vec::new();
        for (name, trigger) in &abbot.triggers {
            automations.push(json!({
                "trigger": name,
                "source": trigger.source,
                "on": trigger.on,
                "workflow": trigger.workflow,
                "when": when(trigger),
                "next": (trigger.source == "schedule")
                    .then(|| priory_intake::intake::schedule::next(trigger, now))
                    .flatten()
                    .map(|next| next.to_string()),
                "held": trigger.hold.is_some(),
                "paused": paused,
                "journal": journal(db, &priory_factory::abbots::journal(id))?,
            }));
        }
        let viewing = crate::runners::local_consumer(db)?.1;
        let mut projects = projects::shown(db, ledger, (id, issues), &abbot.projects, now)?;
        // A project's running workers count from this machine's tasks, which a view-only one lacks.
        if viewing {
            for project in projects.as_array_mut().into_iter().flatten() {
                project["workers"]["running"] = Value::Null;
            }
        }
        let status = match viewing {
            true => None,
            false => Some(self.local(db, ledger, id, now)?),
        };
        let status = crate::runners::abbots::chosen(db, id, status)?;
        Ok(Some(json!({
            "id": id,
            "name": abbot.name,
            "state": status["state"],
            "state_since": status["state_since"],
            "state_until": status["state_until"],
            "spend": status["spend"],
            "breaker": status["breaker"],
            "workers": status["workers"],
            "wakes": status["wakes"],
            "from": status["from"],
            "journal": priory_factory::abbots::journal(id),
            "avatar": abbot.avatar.as_ref().map(|_| format!("/api/abbots/{id}/avatar")),
            "description": abbot.description,
            "lane": abbot.lane,
            "agent": abbot.agent,
            "needs": needs,
            "closed": closed,
            "closed_count": closed_count,
            "automations": automations,
            "projects": projects,
        })))
    }

    /// What the panel of each abbot of `ids` shows of its wakes on this machine, as its runner
    /// posts it.
    pub(crate) fn statuses(
        &self,
        db: &Connection,
        ids: &[String],
        now: Timestamp,
    ) -> rusqlite::Result<Vec<(String, Value)>> {
        let ledger = caps::Ledger::read(db, &self.2, now)?;
        let mut statuses = Vec::new();
        for id in ids.iter().filter(|id| self.0.contains_key(*id)) {
            statuses.push((id.clone(), self.local(db, &ledger, id, now)?));
        }
        Ok(statuses)
    }

    /// The abbot `id`'s state, spend, breaker, workers and wakes, from this machine's state.
    fn local(
        &self,
        db: &Connection,
        ledger: &caps::Ledger,
        id: &str,
        now: Timestamp,
    ) -> rusqlite::Result<Value> {
        let sources = self.0[id]
            .triggers
            .iter()
            .map(|(name, trigger)| (name.clone(), trigger.source.clone()))
            .collect();
        let mut shown = ledger.shown(id);
        let activity = activity::read(db, self.2.book(), id, &sources, now)?;
        if shown.state == "asleep" {
            shown.since = activity.last_woke;
        }
        Ok(json!({
            "state": shown.state,
            "state_since": shown.since,
            "state_until": shown.until,
            "breaker": caps::open_breaker(db, id)?,
            "spend": shown.spend,
            "workers": activity.workers,
            "wakes": activity.wakes,
        }))
    }
}

/// Whether the journal `name` keeps an entry or a document.
fn journal(db: &Connection, name: &str) -> rusqlite::Result<bool> {
    db.query_row(
        "SELECT EXISTS (SELECT 1 FROM journal_entries WHERE trigger = ?1)
             OR EXISTS (SELECT 1 FROM journal_documents WHERE trigger = ?1)",
        [name],
        |row| row.get(0),
    )
}

/// When a trigger fires, in words: "Weekdays at 07:00", or what it waits for.
fn when(trigger: &Trigger) -> String {
    if trigger.source != "schedule" {
        return match trigger.on.as_str() {
            "" => format!("on {}", trigger.source),
            on => format!("on {} {on}", trigger.source),
        };
    }
    let at = trigger
        .at
        .map(|at| format!(" at {}", at.strftime("%H:%M")))
        .unwrap_or_default();
    const WEEKDAYS: [Weekday; 5] = [
        Weekday::Monday,
        Weekday::Tuesday,
        Weekday::Wednesday,
        Weekday::Thursday,
        Weekday::Friday,
    ];
    let days = match trigger.days.as_deref() {
        None => "Every day".to_owned(),
        Some(days) if days.len() == 7 => "Every day".to_owned(),
        Some(days) if days.len() == 5 && WEEKDAYS.iter().all(|day| days.contains(day)) => {
            "Weekdays".to_owned()
        }
        Some(days) => days
            .iter()
            .map(|day| match day {
                Weekday::Monday => "Mon",
                Weekday::Tuesday => "Tue",
                Weekday::Wednesday => "Wed",
                Weekday::Thursday => "Thu",
                Weekday::Friday => "Fri",
                Weekday::Saturday => "Sat",
                Weekday::Sunday => "Sun",
            })
            .collect::<Vec<_>>()
            .join(", "),
    };
    format!("{days}{at}")
}
