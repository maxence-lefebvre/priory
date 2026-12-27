//! A project's plan as `GET /api/abbots/{id}` serves it: each issue with its state and the tasks
//! given out for it, on this machine and on other runners.

use crate::turn::clip;
use rusqlite::{Connection, params};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

/// The most issues a project serves, in plan order.
const ISSUES_SHOWN: usize = 300;

/// The most tasks an issue serves, newest first.
const TASKS_SHOWN: usize = 5;

/// The task states that ended.
const ENDED: [&str; 3] = ["done", "failed", "dropped"];

/// Where an issue of the plan stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum State {
    Done,
    Stopped,
    YourTurn,
    Running,
    Waiting,
    Next,
}

/// One issue as the plan document writes it.
#[derive(Debug, PartialEq)]
pub(crate) struct Issue {
    id: Option<String>,
    title: Option<String>,
    waits: Option<String>,
    done: bool,
}

/// A task given out for an issue: this machine's, or another runner's.
#[derive(Clone, Debug, Serialize)]
pub(crate) struct Worker {
    id: Value,
    key: String,
    title: Option<String>,
    workflow: Option<String>,
    state: String,
    since: Option<String>,
    runner: Option<String>,
    #[serde(skip)]
    asks: bool,
    #[serde(skip)]
    subjects: Vec<String>,
}

/// The issues of a parsed plan document and how many entries were no issue, or none for a plan
/// that is no issue list.
pub(crate) fn issues_of(plan: &Value) -> Option<(Vec<Issue>, usize)> {
    let entries = plan["issues"].as_array()?;
    let text = |value: &Value| match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        _ => None,
    };
    let issues: Vec<Issue> = entries
        .iter()
        .filter(|entry| entry.is_object())
        .map(|entry| Issue {
            id: text(&entry["id"]),
            title: entry["title"].as_str().map(clip),
            waits: match &entry["waits"] {
                Value::Array(names) => {
                    Some(names.iter().filter_map(text).collect::<Vec<_>>().join(", "))
                }
                other => text(other),
            }
            .filter(|waits| !waits.trim().is_empty()),
            done: entry["done"] == true,
        })
        .collect();
    let skipped = entries.len() - issues.len();
    Some((issues, skipped))
}

/// The issue's state and the plan issues not done that it waits on. `done` holds each plan
/// issue's id and whether it is done; `tasks` are the issue's tasks, newest first.
pub(crate) fn state(
    issue: &Issue,
    done: &BTreeMap<&str, bool>,
    tasks: &[Worker],
) -> (State, Vec<String>) {
    if issue.done {
        return (State::Done, Vec::new());
    }
    let active: Vec<&Worker> = tasks
        .iter()
        .filter(|task| !ENDED.contains(&task.state.as_str()))
        .collect();
    let failed_last = active.is_empty() && tasks.first().is_some_and(|task| task.state == "failed");
    if failed_last || active.iter().any(|task| task.state == "blocked") {
        return (State::Stopped, Vec::new());
    }
    if active.iter().any(|task| task.asks) {
        return (State::YourTurn, Vec::new());
    }
    if !active.is_empty() {
        return (State::Running, Vec::new());
    }
    let Some(waits) = &issue.waits else {
        return (State::Next, Vec::new());
    };
    let named: Vec<&str> = named(waits)
        .filter(|name| done.contains_key(name))
        .collect();
    let open: Vec<String> = named
        .iter()
        .filter(|name| done.get(*name) == Some(&false))
        .map(|name| (*name).to_owned())
        .collect();
    // Waits that name no issue of the plan cannot be seen done, so the issue is not next.
    match named.is_empty() || !open.is_empty() {
        true => (State::Waiting, open),
        false => (State::Next, Vec::new()),
    }
}

/// The words of a `waits` text that could be issue ids, each once.
fn named(waits: &str) -> impl Iterator<Item = &str> {
    let mut seen = BTreeSet::new();
    waits
        .split(|c: char| !(c.is_alphanumeric() || "-_:#/".contains(c)))
        .map(|word| word.trim_end_matches([':', '#', '/', '-']))
        .filter(move |word| !word.is_empty() && seen.insert(*word))
}

/// The issue ids a task's key or subjects may name: each as given, and without `cli:` or
/// `linear:`.
fn names_of(task: &Worker) -> impl Iterator<Item = &str> {
    std::iter::once(task.key.as_str())
        .chain(task.subjects.iter().map(String::as_str))
        .flat_map(|name| {
            let bare = name
                .strip_prefix("cli:")
                .or_else(|| name.strip_prefix("linear:"));
            std::iter::once(name).chain(bare)
        })
}

/// The project `project` of the abbot `abbot`'s plan issues, as `GET /api/abbots/{id}` serves
/// them, and how many it left out: past the first 300, or no issue.
pub(crate) fn shown(
    db: &Connection,
    (abbot, project): (&str, &str),
    plan: &Value,
) -> rusqlite::Result<(Value, Value)> {
    let Some((issues, skipped)) = issues_of(plan) else {
        return Ok((json!([]), json!(0)));
    };
    let left_out = skipped + issues.len().saturating_sub(ISSUES_SHOWN);
    let done: BTreeMap<&str, bool> = issues
        .iter()
        .filter_map(|issue| Some((issue.id.as_deref()?, issue.done)))
        .collect();
    let ids: Vec<&str> = issues
        .iter()
        .take(ISSUES_SHOWN)
        .filter_map(|issue| issue.id.as_deref())
        .collect();
    let mut tasks = given_out(db, (abbot, project), &ids)?;
    let mut shown = Vec::new();
    for issue in issues.iter().take(ISSUES_SHOWN) {
        let mut own = issue
            .id
            .as_deref()
            .and_then(|id| tasks.remove(id))
            .unwrap_or_default();
        let order = |task: &Worker| (task.since.clone(), task.id.as_i64(), task.id.to_string());
        own.sort_by_key(|task| std::cmp::Reverse(order(task)));
        let (state, on) = state(issue, &done, &own);
        let more = own.len().saturating_sub(TASKS_SHOWN);
        own.truncate(TASKS_SHOWN);
        shown.push(json!({
            "id": issue.id,
            "title": issue.title,
            "waits": issue.waits.as_deref().map(clip),
            "done": issue.done,
            "state": state,
            "on": on,
            "tasks": own,
            "tasks_left_out": more,
        }));
    }
    Ok((Value::Array(shown), json!(left_out)))
}

/// The tasks of the abbot's project on this machine and every other runner's posted task, by
/// each id of `ids` its key or subjects name.
fn given_out(
    db: &Connection,
    (abbot, project): (&str, &str),
    ids: &[&str],
) -> rusqlite::Result<BTreeMap<String, Vec<Worker>>> {
    let mut workers = Vec::new();
    let mut local = db.prepare(&format!(
        "SELECT id, key, {}, workflow, state, coalesce(changed, entered),
           EXISTS (SELECT 1 FROM asks WHERE asks.task = tasks.id
             AND asks.answer IS NULL AND asks.withdrawn IS NULL),
           (SELECT json_group_array(subject) FROM task_subjects WHERE task_subjects.task = tasks.id)
         FROM tasks
         WHERE json_extract(labels, '$.abbot') = ?1 AND json_extract(labels, '$.project') = ?2",
        crate::listing::TITLE
    ))?;
    let rows = local.query_map(params![abbot, project], |row| {
        Ok(Worker {
            id: json!(row.get::<_, i64>(0)?),
            key: row.get(1)?,
            title: row.get::<_, Option<String>>(2)?.as_deref().map(clip),
            workflow: row.get(3)?,
            state: row.get(4)?,
            since: row.get(5)?,
            runner: None,
            asks: row.get(6)?,
            subjects: list(row.get(7)?),
        })
    })?;
    for row in rows {
        workers.push(row?);
    }
    let keys: Vec<String> = ids
        .iter()
        .flat_map(|id| {
            [
                (*id).to_owned(),
                format!("cli:{id}"),
                format!("linear:{id}"),
            ]
        })
        .collect();
    let subjects: Vec<String> = ids
        .iter()
        .flat_map(|id| [(*id).to_owned(), format!("linear:{id}")])
        .collect();
    let mut remote = db.prepare(
        "SELECT runner, key, data,
           (SELECT json_group_array(subject) FROM claim_subjects
             WHERE claim_subjects.key = remote_task_posts.key)
         FROM remote_task_posts
         WHERE key IN (SELECT value FROM json_each(?1))
           OR key IN (SELECT key FROM claim_subjects WHERE subject IN (SELECT value FROM json_each(?2)))",
    )?;
    let rows = remote.query_map(
        params![json!(keys).to_string(), json!(subjects).to_string()],
        |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, Option<String>>(3)?,
            ))
        },
    )?;
    for row in rows {
        let (runner, key, data, subjects) = row?;
        let task: Value = serde_json::from_str(&data).unwrap_or_default();
        let open = |ask: &Value| ask["state"] == "open";
        workers.push(Worker {
            id: json!(format!("{runner}:{key}")),
            title: task["tldr"].as_str().map(clip),
            workflow: task["workflow"].as_str().map(str::to_owned),
            state: task["state"].as_str().unwrap_or("unknown").to_owned(),
            since: task["since"].as_str().map(str::to_owned),
            asks: task["asks"]
                .as_array()
                .is_some_and(|asks| asks.iter().any(open)),
            subjects: list(subjects),
            runner: Some(runner),
            key,
        });
    }
    let wanted: BTreeSet<&str> = ids.iter().copied().collect();
    let mut by_issue: BTreeMap<String, Vec<Worker>> = BTreeMap::new();
    for worker in workers {
        let named: BTreeSet<&str> = names_of(&worker)
            .filter(|name| wanted.contains(name))
            .collect();
        for id in named {
            by_issue
                .entry(id.to_owned())
                .or_default()
                .push(worker.clone());
        }
    }
    Ok(by_issue)
}

/// A JSON list of strings, as `json_group_array` writes it.
fn list(text: Option<String>) -> Vec<String> {
    text.and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests;
