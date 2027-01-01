//! An abbot's projects: each project's worker slots, which hold its workers and its daily wake, and
//! what `GET /api/abbots/{id}` shows of each.

use super::caps::Ledger;
use jiff::Timestamp;
use priory_factory::abbots::projects::{self, PLAN, Project, Source};
use priory_factory::factory::Factory;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// The most plan items a project shows as next.
const NEXT_SHOWN: usize = 3;

/// Each project's `workers` cap, by abbot and key: its own, else its abbot's.
#[derive(Clone, Default)]
pub(crate) struct Caps(BTreeMap<(String, String), u32>);

impl Caps {
    pub(crate) fn of(factory: &Factory) -> Caps {
        let caps = factory.abbots.iter().flat_map(|(id, abbot)| {
            let own = abbot.value.caps.workers;
            abbot
                .value
                .projects
                .iter()
                .filter_map(move |(key, project)| {
                    Some(((id.clone(), key.clone()), project.workers.or(own)?))
                })
        });
        Caps(caps.collect())
    }
}

/// Each capped project's workers, by abbot and key: how many run or sleep between turns, how many
/// have not ended, queued and held ones too, and its cap. A worker asleep on a person's ask keeps
/// its slot, so a project never piles up open issues.
#[derive(Default)]
pub(crate) struct Slots(BTreeMap<(String, String), Slot>);

#[derive(Clone, Copy)]
struct Slot {
    live: i64,
    open: i64,
    cap: u32,
}

impl Slots {
    pub(crate) fn read(db: &Connection, caps: &Caps) -> rusqlite::Result<Slots> {
        if caps.0.is_empty() {
            return Ok(Slots::default());
        }
        let mut counts: BTreeMap<(String, String), (i64, i64)> = BTreeMap::new();
        let mut statement = db.prepare(
            "SELECT json_extract(labels, '$.abbot'), json_extract(labels, '$.project'),
               sum(state IN ('running', 'asleep')), count(*)
             FROM tasks
             WHERE state NOT IN ('done', 'failed', 'dropped') AND trigger = 'cli'
               AND json_extract(labels, '$.abbot') IS NOT NULL
               AND json_extract(labels, '$.project') IS NOT NULL
             GROUP BY 1, 2",
        )?;
        let rows = statement.query_map([], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })?;
        for row in rows {
            let (abbot, project, live, open): (String, String, i64, i64) = row?;
            counts.insert((abbot, project), (live, open));
        }
        let slots = caps.0.iter().map(|(at, cap)| {
            let (live, open) = counts.get(at).copied().unwrap_or_default();
            (
                at.clone(),
                Slot {
                    live,
                    open,
                    cap: *cap,
                },
            )
        });
        Ok(Slots(slots.collect()))
    }
}

impl Ledger {
    /// Why a new task of the abbot's project `project` waits for the project's `workers`, if it
    /// does. A worker waits while the project runs as many workers as its cap; a queued one does
    /// not count, or it would hold itself. The daily wake, which would add one, waits while the
    /// project has as many workers not ended. Its other wakes add no worker by themselves.
    pub(crate) fn project_waits(
        &self,
        abbot: &str,
        project: &str,
        trigger: &str,
    ) -> Option<String> {
        let slot = self.project_slot(abbot, project)?;
        let cap = slot.cap;
        if trigger == "cli" && slot.live >= i64::from(cap) {
            let live = slot.live;
            return Some(format!(
                "waits: project {project} of abbot {abbot} runs {live} of {cap} workers"
            ));
        }
        let open = slot.open;
        (trigger == projects::journal(abbot, project) && open >= i64::from(cap)).then(|| {
            format!("waits: project {project} of abbot {abbot} has {open} of {cap} workers")
        })
    }

    fn project_slot(&self, abbot: &str, project: &str) -> Option<Slot> {
        let found = self.projects.0.get(&(abbot.to_owned(), project.to_owned()));
        found.copied()
    }
}

/// Why the wake `wake` of the abbot's project `project` adds no more workers, if it does not: a
/// wake adds at most as many as the project had free slots when its first run started.
pub(crate) fn adds_refused(
    db: &Connection,
    factory: &Factory,
    (abbot, project): (&str, &str),
    wake: i64,
) -> rusqlite::Result<Option<String>> {
    let Some(loaded) = factory.abbots.get(abbot) else {
        return Ok(None);
    };
    let own = loaded.value.caps.workers;
    let Some(cap) = loaded
        .value
        .projects
        .get(project)
        .and_then(|p| p.workers.or(own))
    else {
        return Ok(None);
    };
    let (open, added): (i64, i64) = db.query_row(
        "WITH wake AS (SELECT min(started) AS started FROM runs WHERE task = ?1),
           workers AS (SELECT * FROM tasks WHERE trigger = 'cli'
             AND json_extract(labels, '$.abbot') = ?2 AND json_extract(labels, '$.project') = ?3)
         SELECT
           (SELECT count(*) FROM workers, wake WHERE workers.created < wake.started
             AND (workers.state NOT IN ('done', 'failed', 'dropped') OR EXISTS (SELECT 1 FROM task_ends
               WHERE task_ends.task = workers.id AND task_ends.ended >= wake.started))),
           (SELECT count(*) FROM workers, wake WHERE workers.created >= wake.started
             AND EXISTS (SELECT 1 FROM relations WHERE relations.task = workers.id
               AND relations.kind = 'relates' AND relations.other = ?1))",
        params![wake, abbot, project],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let free = (i64::from(cap) - open).max(0);
    Ok((added >= free).then(|| {
        format!(
            "project {project} of abbot {abbot} had {free} free worker slots when this wake started, and this wake added {added}"
        )
    }))
}

/// Each project of the abbot `id`, as `GET /api/abbots/{id}` serves it: its goal, workers, next
/// daily wake, its plan document's progress and next items, and with `issues` every issue's state.
pub(crate) fn shown(
    db: &Connection,
    ledger: &Ledger,
    (id, issues): (&str, bool),
    projects: &BTreeMap<String, Project>,
    now: Timestamp,
) -> rusqlite::Result<Value> {
    let mut shown = Vec::new();
    for (key, project) in projects {
        let journal = projects::journal(id, key);
        let plan: Option<String> = db
            .query_row(
                "SELECT body FROM journal_documents WHERE trigger = ?1 AND name = ?2",
                params![journal, PLAN],
                |row| row.get(0),
            )
            .optional()?;
        let running: i64 = db.query_row(
            "SELECT count(*) FROM tasks
             WHERE state IN ('running', 'asleep') AND trigger = 'cli'
               AND json_extract(labels, '$.abbot') = ?1 AND json_extract(labels, '$.project') = ?2",
            params![id, key],
            |row| row.get(0),
        )?;
        let cap = ledger.project_slot(id, key).map(|slot| slot.cap);
        let source = match project.source() {
            Ok(Source::Linear(project)) => json!({ "linear": project }),
            Ok(Source::Label(key, value)) => json!({ "label": format!("{key}={value}") }),
            Err(_) => Value::Null,
        };
        let next_wake = project
            .wake_at()
            .to_datetime(now.to_zoned(jiff::tz::TimeZone::system()).date())
            .to_zoned(jiff::tz::TimeZone::system())
            .ok()
            .map(|today| match today.timestamp() > now {
                true => today,
                false => today.tomorrow().unwrap_or(today),
            })
            .map(|at| at.timestamp().to_string());
        let mut item = json!({
            "key": key,
            "name": project.name,
            "goal": project.goal,
            "source": source,
            "workers": { "running": running, "max": cap },
            "next_wake": next_wake,
            "journal": journal,
        });
        let plan = plan.map(|body| serde_json::from_str(&body).unwrap_or(Value::String(body)));
        let (progress, next, text) = plan_of(plan.as_ref());
        item["progress"] = progress;
        item["next"] = next;
        item["plan_text"] = text;
        if issues {
            let plan = plan.unwrap_or_default();
            let (issues, left_out) = super::plan::shown(db, (id, key), &plan)?;
            item["issues"] = issues;
            item["issues_left_out"] = left_out;
        }
        shown.push(item);
    }
    Ok(Value::Array(shown))
}

/// A plan document's progress `{done, planned}`, its first issues not done, and, for a body that is
/// no issue list, its text.
fn plan_of(parsed: Option<&Value>) -> (Value, Value, Value) {
    let Some(parsed) = parsed else {
        return (Value::Null, json!([]), Value::Null);
    };
    let Some(issues) = parsed["issues"].as_array() else {
        let text = match parsed {
            Value::String(text) => text.clone(),
            other => other.to_string(),
        };
        return (Value::Null, json!([]), json!(text));
    };
    let done = |issue: &Value| issue["done"] == true;
    let progress = json!({
        "done": issues.iter().filter(|issue| done(issue)).count(),
        "planned": issues.len(),
    });
    let next: Vec<Value> = issues
        .iter()
        .filter(|issue| !done(issue))
        .take(NEXT_SHOWN)
        .map(|issue| {
            json!({
                "id": issue["id"].as_str(),
                "title": issue["title"].as_str(),
                "waits": issue["waits"].as_str(),
            })
        })
        .collect();
    (progress, json!(next), Value::Null)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::abbots::caps::Plan;
    use priory_factory::abbots::Abbot;
    use priory_factory::factory::Loaded;

    #[test]
    fn a_queued_worker_holds_the_daily_wake_but_not_its_own_start() {
        let abbot: Abbot = serde_json::from_value(json!({
            "name": "Lookout", "agent": "a", "lane": "me/lookout", "caps": { "workers": 2 },
            "projects": { "admin": { "name": "Admin", "source": { "label": "team=admin" },
                "goal": "Ship it.", "workers": 1 } },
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
        let db = crate::state::memory();
        db.execute(
            "INSERT INTO tasks (id, key, workflow, step, state, band, lane, lane_derived, trigger, source, entered, labels)
             VALUES (1, 'k1', 'w', 's', 'queued', 'now', 'me/lookout', 0, 'cli', 's', 'now',
               '{\"abbot\":\"lookout\",\"project\":\"admin\"}')",
            [],
        )
        .unwrap();
        let ledger = Ledger::read(&db, &Plan::of(&factory), priory_runtime::clock::wall()).unwrap();

        assert_eq!(
            ledger
                .project_waits("lookout", "admin", "abbot-lookout.admin")
                .as_deref(),
            Some("waits: project admin of abbot lookout has 1 of 1 workers")
        );
        assert_eq!(ledger.project_waits("lookout", "admin", "cli"), None);
    }

    #[test]
    fn a_plans_progress_counts_its_done_issues_and_its_next_are_the_first_open_ones() {
        let body = json!({ "issues": [
            { "id": "ENG-1", "title": "One", "done": true },
            { "id": "ENG-2", "title": "Two", "waits": "ENG-1 merges" },
            { "id": "ENG-3", "title": "Three" },
            { "id": "ENG-4", "title": "Four" },
            { "id": "ENG-5", "title": "Five" },
        ]})
        .to_string();

        let (progress, next, text) = plan_of(Some(&serde_json::from_str(&body).unwrap()));

        assert_eq!(progress, json!({ "done": 1, "planned": 5 }));
        let ids: Vec<&str> = next
            .as_array()
            .unwrap()
            .iter()
            .map(|issue| issue["id"].as_str().unwrap())
            .collect();
        assert_eq!(ids, ["ENG-2", "ENG-3", "ENG-4"]);
        assert_eq!(next[0]["waits"], "ENG-1 merges");
        assert_eq!(text, Value::Null);
        let (progress, _, text) = plan_of(Some(&json!("First the shell, then the tables.")));
        assert_eq!(
            (progress, text),
            (Value::Null, json!("First the shell, then the tables."))
        );
    }
}
