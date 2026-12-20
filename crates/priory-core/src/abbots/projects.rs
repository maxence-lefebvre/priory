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

/// Each capped project's workers that run or sleep between turns, by abbot and key, with its cap.
/// A worker asleep on a person's ask keeps its slot, so a project never piles up open issues.
#[derive(Default)]
pub(crate) struct Slots(BTreeMap<(String, String), (i64, u32)>);

impl Slots {
    pub(crate) fn read(db: &Connection, caps: &Caps) -> rusqlite::Result<Slots> {
        if caps.0.is_empty() {
            return Ok(Slots::default());
        }
        let mut running: BTreeMap<(String, String), i64> = BTreeMap::new();
        let mut statement = db.prepare(
            "SELECT json_extract(labels, '$.abbot'), json_extract(labels, '$.project'), count(*)
             FROM tasks
             WHERE state IN ('running', 'asleep') AND trigger = 'cli'
               AND json_extract(labels, '$.abbot') IS NOT NULL
               AND json_extract(labels, '$.project') IS NOT NULL
             GROUP BY 1, 2",
        )?;
        for row in statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))? {
            let (abbot, project, count): (String, String, i64) = row?;
            running.insert((abbot, project), count);
        }
        let slots = caps.0.iter().map(|(at, cap)| {
            let used = running.get(at).copied().unwrap_or_default();
            (at.clone(), (used, *cap))
        });
        Ok(Slots(slots.collect()))
    }
}

impl Ledger {
    /// Why a new task of the abbot's project `project` waits for the project's `workers`, if it
    /// does: a worker, and the daily wake, which would start one, wait while the project runs as
    /// many workers as its cap. Its other wakes start no worker by themselves, so they go on.
    pub(crate) fn project_waits(
        &self,
        abbot: &str,
        project: &str,
        trigger: &str,
    ) -> Option<String> {
        let starts_one = trigger == "cli" || trigger == projects::journal(abbot, project);
        let (running, cap) = self
            .projects
            .0
            .get(&(abbot.to_owned(), project.to_owned()))?;
        (starts_one && *running >= i64::from(*cap)).then(|| {
            format!("waits: project {project} of abbot {abbot} runs {running} of {cap} workers")
        })
    }

    fn project_workers(&self, abbot: &str, project: &str) -> Option<(i64, u32)> {
        let found = self.projects.0.get(&(abbot.to_owned(), project.to_owned()));
        found.copied()
    }
}

/// Each project of the abbot `id`, as `GET /api/abbots/{id}` serves it: its goal, workers, next
/// daily wake, and its plan document's progress and next items.
pub(crate) fn shown(
    db: &Connection,
    ledger: &Ledger,
    id: &str,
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
        let cap = ledger.project_workers(id, key).map(|(_, cap)| cap);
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
        let (progress, next, text) = plan_of(plan.as_deref());
        item["progress"] = progress;
        item["next"] = next;
        item["plan_text"] = text;
        shown.push(item);
    }
    Ok(Value::Array(shown))
}

/// A plan document's progress `{done, planned}`, its first issues not done, and, for a body that is
/// no issue list, its text.
fn plan_of(body: Option<&str>) -> (Value, Value, Value) {
    let Some(body) = body else {
        return (Value::Null, json!([]), Value::Null);
    };
    let parsed = serde_json::from_str::<Value>(body).unwrap_or(Value::String(body.to_owned()));
    let Some(issues) = parsed["issues"].as_array() else {
        let text = match parsed {
            Value::String(text) => text,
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

        let (progress, next, text) = plan_of(Some(&body));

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
        let (progress, _, text) = plan_of(Some("\"First the shell, then the tables.\""));
        assert_eq!(
            (progress, text),
            (Value::Null, json!("First the shell, then the tables."))
        );
    }
}
