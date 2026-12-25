//! Planned holds: a held task whose every open condition ends without a person folds, with the
//! others of its chain, into one line that asks for nothing (docs/daemon/desk.md#planned-holds).

use jiff::Timestamp;
use rusqlite::Connection;
use serde_json::{Value, json};
use std::collections::HashMap;

/// An open condition of a held task, with what decides whether it still ends by itself.
struct Condition {
    task: i64,
    kind: String,
    until: Option<String>,
    target: Option<i64>,
    target_key: Option<String>,
    target_state: Option<String>,
    resource: Option<String>,
    asking: bool,
    key_ended: bool,
    closed_unmerged: bool,
    /// For a merge, why the intake cannot read its repository, once that is the intake's alarm.
    unreadable: Option<String>,
}

impl Condition {
    /// Whether the condition ends without a person: another task still going, a merge still
    /// possible, an issue still open, or a time still ahead.
    fn planned(&self, now: Timestamp) -> bool {
        if self.asking {
            return false;
        }
        let going = |state: &Option<String>| {
            state
                .as_deref()
                .is_some_and(|state| !["done", "failed", "dropped"].contains(&state))
        };
        match self.kind.as_str() {
            "task" if self.target.is_some() => going(&self.target_state),
            "task" => !self.key_ended,
            "merged" | "waiting" => going(&self.target_state),
            "merge" => !self.closed_unmerged && self.unreadable.is_none(),
            "issue" | "blockers" => true,
            "time" => self
                .until
                .as_deref()
                .and_then(|until| until.parse::<Timestamp>().ok())
                .is_some_and(|until| until > now),
            _ => false,
        }
    }
}

/// What a chain waits on: a task, a pull request's merge, an issue, or a time.
#[derive(Clone, PartialEq)]
enum Root {
    Task { task: Option<i64>, key: String },
    Merge(String),
    Issue(String),
    Blockers(String),
    Time,
}

/// A key as the views name it, without its source (DESIGN.md, Copy).
fn name(key: &str) -> String {
    let key = key.strip_prefix("linear:").unwrap_or(key);
    key.strip_prefix("github:").unwrap_or(key).to_owned()
}

/// The desk's `planned`: one entry per chain of planned holds, each its `root`, the root's `task`
/// when it is one, its `line`, its oldest `since` and its `tasks`. Each folded `held` item keeps its
/// place in `items` and gains `planned`, its chain's root; `rank` leaves such items out.
pub(crate) fn fold(
    db: &Connection,
    items: &mut [Value],
    now: Timestamp,
) -> rusqlite::Result<Value> {
    let conditions = open_conditions(db)?;
    let mut by_task: HashMap<i64, Vec<&Condition>> = HashMap::new();
    for condition in &conditions {
        by_task.entry(condition.task).or_default().push(condition);
    }
    let planned: HashMap<i64, &Condition> = by_task
        .iter()
        .filter(|(_, open)| open.iter().all(|condition| condition.planned(now)))
        .map(|(task, open)| (*task, open[0]))
        .collect();
    let mut chains: Vec<(Root, Vec<(i64, String)>)> = Vec::new();
    for item in items.iter_mut().filter(|item| item["kind"] == "held") {
        let Some(task) = item["task"].as_i64() else {
            continue;
        };
        let unreadable = by_task.get(&task).into_iter().flatten();
        for why in unreadable.filter_map(|condition| condition.unreadable.as_deref()) {
            let what = item["what"].as_str().unwrap_or_default();
            item["what"] = json!(format!("{what}; {why}"));
        }
        let Some(root) = root(&planned, task) else {
            continue;
        };
        let since = item["since"].as_str().unwrap_or_default().to_owned();
        item["planned"] = json!(label(&root));
        match chains.iter_mut().find(|(other, ..)| *other == root) {
            Some((_, tasks)) => tasks.push((task, since)),
            None => chains.push((root, vec![(task, since)])),
        }
    }
    let earliest = |tasks: &[(i64, String)]| {
        tasks
            .iter()
            .filter_map(|(task, _)| planned.get(task)?.until.clone())
            .min()
    };
    Ok(Value::Array(
        chains
            .into_iter()
            .map(|(root, tasks)| {
                let since = tasks.iter().map(|(_, since)| since.clone()).min();
                let line = line(&root, tasks.len(), earliest(&tasks).as_deref());
                let task = match &root {
                    Root::Task { task, .. } => *task,
                    _ => None,
                };
                let ids: Vec<i64> = tasks.iter().map(|(task, _)| *task).collect();
                json!({ "root": label(&root), "task": task, "line": line, "since": since, "tasks": ids })
            })
            .collect(),
    ))
}

/// The root of the chain the planned `task` is in, or None when its hold is not planned. A task
/// waits on its first open condition; another planned hold passes the wait on to its own root.
fn root(planned: &HashMap<i64, &Condition>, task: i64) -> Option<Root> {
    let mut at = *planned.get(&task)?;
    let mut seen = vec![task];
    loop {
        let root = match at.kind.as_str() {
            "task" | "merged" | "waiting" => match at.target {
                Some(target) => {
                    if let Some(&next) = planned.get(&target).filter(|_| !seen.contains(&target)) {
                        seen.push(target);
                        at = next;
                        continue;
                    }
                    Root::Task {
                        task: Some(target),
                        key: name(at.target_key.as_deref().unwrap_or_default()),
                    }
                }
                None => Root::Task {
                    task: None,
                    key: name(at.resource.as_deref().unwrap_or_default()),
                },
            },
            "merge" => Root::Merge(name(at.resource.as_deref().unwrap_or_default())),
            "issue" => Root::Issue(name(at.resource.as_deref().unwrap_or_default())),
            "blockers" => Root::Blockers(name(at.resource.as_deref().unwrap_or_default())),
            _ => Root::Time,
        };
        return Some(root);
    }
}

/// The root as the `planned` field names it.
fn label(root: &Root) -> String {
    match root {
        Root::Task { key, .. } | Root::Merge(key) | Root::Issue(key) | Root::Blockers(key) => {
            key.clone()
        }
        Root::Time => "time".to_owned(),
    }
}

/// The chain's line: `4 tasks wait on cli:42`, `1 task waits on owner/name#12 to merge`.
fn line(root: &Root, count: usize, until: Option<&str>) -> String {
    let tasks = match count {
        1 => "1 task waits".to_owned(),
        n => format!("{n} tasks wait"),
    };
    match root {
        Root::Task { key, .. } | Root::Issue(key) => format!("{tasks} on {key}"),
        Root::Merge(key) => format!("{tasks} on {key} to merge"),
        Root::Blockers(key) => format!("{tasks} on the blockers of {key}"),
        Root::Time => match until {
            Some(until) if count > 1 => format!("{tasks} for a time, the first until {until}"),
            Some(until) => format!("{tasks} until {until}"),
            None => format!("{tasks} for a time"),
        },
    }
}

/// Every open condition of a held task, oldest first.
fn open_conditions(db: &Connection) -> rusqlite::Result<Vec<Condition>> {
    let live = crate::post::LIVE_SINCE;
    db.prepare(&format!(
        "SELECT holds.task, holds.kind, holds.until, holds.target, target.key, target.state,
           holds.resource,
           EXISTS (SELECT 1 FROM asks WHERE asks.id = holds.ask AND asks.answer IS NULL
             AND asks.withdrawn IS NULL),
           holds.kind = 'task' AND holds.target IS NULL AND EXISTS (SELECT 1 FROM claims
             WHERE claims.key = holds.resource AND claims.hold = 'ended'),
           holds.kind = 'merge' AND EXISTS (SELECT 1 FROM inbox
             WHERE inbox.type = 'github.pull_request.closed'
             -- Without the `+`, the plan scans all of `inbox_by_pull_nocase` once per hold.
             AND 'github:' || json_extract(inbox.data, '$.repo') || '#'
               || json_extract(inbox.data, '$.pull_request') = +holds.resource
             AND json_extract(inbox.data, '$.merged') IS NOT 1),
           CASE WHEN holds.kind = 'merge' THEN (SELECT 'the intake on ' || failing.host
               || ' cannot read ' || failing.repo || ' since ' || failing.failing_since || ': '
               || failing.error
             FROM intake_repos AS failing JOIN intake_sources AS sources
               ON sources.host = failing.host AND sources.source = 'github'
               AND sources.report IS NOT NULL
             WHERE failing.error IS NOT NULL AND failing.polled >= {live}
               AND lower(substr(holds.resource, 1, length(failing.repo) + 8))
                 = lower('github:' || failing.repo || '#')
               AND NOT EXISTS (SELECT 1 FROM intake_repos AS clean
                 WHERE lower(clean.repo) = lower(failing.repo) AND clean.error IS NULL
                 AND clean.polled >= {live})
             ORDER BY failing.failing_since LIMIT 1) END
         FROM holds JOIN tasks ON tasks.id = holds.task
         LEFT JOIN tasks AS target ON target.id = holds.target
         WHERE tasks.state = 'held' AND holds.released IS NULL AND holds.met IS NULL
         ORDER BY holds.id",
    ))?
    .query_map([], |row| {
        Ok(Condition {
            task: row.get(0)?,
            kind: row.get(1)?,
            until: row.get(2)?,
            target: row.get(3)?,
            target_key: row.get(4)?,
            target_state: row.get(5)?,
            resource: row.get(6)?,
            asking: row.get(7)?,
            key_ended: row.get(8)?,
            closed_unmerged: row.get(9)?,
            unreadable: row
                .get::<_, Option<String>>(10)?
                .map(|why| why.split_whitespace().collect::<Vec<_>>().join(" ")),
        })
    })?
    .collect()
}

/// The rows `priory desk` prints: `rows`, with one `planned` row per chain in place of its `held`
/// rows, at its oldest member's place. Its `what` is the line, then the tasks to release.
pub fn desk_rows(desk: &Value, rows: Vec<Value>) -> Vec<Value> {
    let chains = desk["planned"].as_array().map_or(&[][..], Vec::as_slice);
    let mut shown: Vec<&Value> = Vec::new();
    let mut printed = Vec::new();
    for row in rows {
        let Some(chain) = chains
            .iter()
            .find(|chain| !row["planned"].is_null() && chain["root"] == row["planned"])
        else {
            printed.push(row);
            continue;
        };
        if shown.contains(&chain) {
            continue;
        }
        shown.push(chain);
        let tasks: Vec<String> = chain["tasks"]
            .as_array()
            .into_iter()
            .flatten()
            .map(Value::to_string)
            .collect();
        let what = format!(
            "{}; release one with `priory release <task>`: {}",
            chain["line"].as_str().unwrap_or_default(),
            tasks.join(", ")
        );
        printed.push(json!({
            "since": chain["since"], "priority": "info", "kind": "planned", "id": chain["root"],
            "task": chain["task"], "lane": null, "what": what, "generation": null,
            "snoozed_until": null, "back_early": null, "acknowledged_by": null,
        }));
    }
    printed
}
