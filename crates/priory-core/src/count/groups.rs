//! A count's groups as the Runbooks page shows them: each joined to the tasks that work on it, here
//! and on other runners, with its pull requests worked into stacks, and its state in the ladder's
//! words (docs/design/migration-progress.md, How work joins a group).

use super::check::Group;
use rusqlite::Connection;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

/// The state words in the order the page lists the groups, stuck ones first. No group comes last.
const ORDER: [&str; 6] = ["stopped", "yours", "running", "next", "done", "unknown"];

/// `groups` with each group's `state`, `tasks` and `stacks`, in the page's order. A group's state
/// comes from its tasks and pull requests now, not from the count, so it stays live when the
/// newest count failed.
pub(crate) fn joined(db: &Connection, groups: &[Group]) -> rusqlite::Result<Value> {
    let tasks = tasks(db, groups)?;
    let pulls = pulls(db, groups)?;
    let mut shown = Vec::new();
    for group in groups {
        let stacks = stacks(db, &pulls, group)?;
        let tasks = tasks.get(&group.key).cloned().unwrap_or_default();
        let state = state(group, &tasks, &stacks);
        let mut value = serde_json::to_value(group).expect("a count serializes");
        value["state"] = json!(state);
        value["tasks"] = json!(tasks);
        value["stacks"] = json!(stacks);
        shown.push(value);
    }
    let rank = |group: &Value| ORDER.iter().position(|state| group["state"] == *state);
    shown.sort_by_key(rank);
    Ok(Value::Array(shown))
}

/// What task `task` means for its group, as the ladder reads a task's state: `stopped` when it
/// failed or is blocked, `held`, `yours` when it waits on the person's answer, `running`, `waiting` when it
/// is queued or asleep, and `done` or `dropped` once it ended.
fn role(task: &Value) -> &'static str {
    match task["state"].as_str().unwrap_or_default() {
        "failed" | "blocked" => "stopped",
        "done" => "done",
        "dropped" => "dropped",
        "held" => "held",
        // Only an ask: a lapsed lease or a wait on nothing also reads as the person's turn.
        _ if task["turn"]["party"] == "you" && task["turn"]["on"]["kind"] == "ask" => "yours",
        "running" => "running",
        _ => "waiting",
    }
}

/// Whether a task that `role` calls stopped no longer stops its group: another task of the group
/// works, or a newer one ended done. A failed task never runs again, and a newer one replaces it.
fn replaced(task: &Value, tasks: &[Value]) -> bool {
    let since = task["since"].as_str().unwrap_or_default();
    tasks.iter().any(|other| match other["role"].as_str() {
        Some("yours" | "running" | "waiting" | "held") => true,
        Some("done") => other["since"].as_str().unwrap_or_default() > since,
        _ => false,
    })
}

/// The state of `group`: Done once nothing is left to port; Stopped when the lowest pull request of
/// a stack fails its checks, or a task failed or is blocked and no other work replaced it; Your
/// turn when a pull request is ready to review or to merge, or a task waits on the person; Running
/// while a task runs or CI runs; else Next.
fn state(group: &Group, tasks: &[Value], stacks: &[Value]) -> &'static str {
    if group.key == "unknown" {
        return "unknown";
    }
    if group.left == 0 && group.in_pull_request == 0 {
        return "done";
    }
    let status = |word: &str| {
        stacks.iter().any(|stack| {
            stack["status"]
                .as_str()
                .is_some_and(|it| it.ends_with(word))
        })
    };
    let role = |role: &str| tasks.iter().any(|task| task["role"] == role);
    if status("failing") || tasks.iter().any(|task| task["stops"] == true) {
        "stopped"
    } else if status("ready to review") || status("ready to merge") || role("yours") {
        "yours"
    } else if role("running") || status("CI running") {
        "running"
    } else {
        "next"
    }
}

/// The resources that join a task to each group: its issue, and each pull request the script put
/// in it, which a noted count holds as `github:owner/name#7`.
fn wanted(groups: &[Group]) -> Value {
    let mut pairs = Vec::new();
    for group in groups {
        if let Some(issue) = &group.issue {
            pairs.push(json!([issue, group.key]));
        }
        for pull in &group.pull_requests {
            pairs.push(json!([pull.pull_request, group.key]));
        }
    }
    Value::Array(pairs)
}

/// The tasks of each group, by its key: a task here whose key is the group's issue, or that owns
/// the issue or a pull request of the group, and another runner's task that claims the issue or
/// whose post names such a pull request. One per key and runner, the newest, those that work
/// first.
fn tasks(db: &Connection, groups: &[Group]) -> rusqlite::Result<BTreeMap<String, Vec<Value>>> {
    let me = crate::runners::me(db)?;
    let mut found: BTreeMap<String, BTreeMap<(String, String), Value>> = BTreeMap::new();
    let mut read = db.prepare(
        "WITH wanted AS MATERIALIZED (SELECT json_extract(value, '$[0]') AS resource,
             json_extract(value, '$[1]') AS grp FROM json_each(?1)),
           joined AS (SELECT wanted.grp, tasks.id AS task FROM wanted
               JOIN tasks ON tasks.key = wanted.resource
             UNION SELECT wanted.grp, owns.task FROM wanted
               JOIN owns ON owns.resource = wanted.resource
             UNION SELECT wanted.grp, pull_requests.task FROM wanted
               JOIN pull_requests ON pull_requests.resource = wanted.resource)
         SELECT joined.grp, tasks.id, tasks.key, tasks.state, tasks.step, tasks.changed,
           (SELECT substr(resource, 8) FROM pull_requests
            WHERE rowid = (SELECT max(rowid) FROM pull_requests WHERE task = tasks.id))
         FROM joined JOIN tasks ON tasks.id = joined.task ORDER BY tasks.id",
    )?;
    let mut rows = read.query([wanted(groups).to_string()])?;
    while let Some(row) = rows.next()? {
        let (group, key): (String, String) = (row.get(0)?, row.get(2)?);
        let task = json!({
            "id": row.get::<_, i64>(1)?, "key": &key, "runner": null,
            "state": row.get::<_, String>(3)?, "step": row.get::<_, String>(4)?,
            "since": row.get::<_, Option<String>>(5)?,
            "pull_request": row.get::<_, Option<String>>(6)?,
        });
        found
            .entry(group)
            .or_default()
            .insert((String::new(), key), task);
    }
    if let Some(me) = me {
        let mut read = db.prepare(
            "WITH wanted AS MATERIALIZED (SELECT json_extract(value, '$[0]') AS resource,
                 json_extract(value, '$[1]') AS grp FROM json_each(?1)),
               posted AS MATERIALIZED (SELECT runner, key,
                   'github:' || json_extract(data, '$.pull_request.repo') || '#'
                     || json_extract(data, '$.pull_request.number') AS resource
                 FROM remote_task_posts WHERE runner != ?2
                   AND json_extract(data, '$.pull_request.number') IS NOT NULL),
               joined AS (SELECT wanted.grp, claims.key, claims.runner FROM wanted
                   JOIN claims ON claims.key = wanted.resource AND claims.runner != ?2
                 UNION SELECT wanted.grp, posted.key, posted.runner FROM wanted
                   JOIN posted ON posted.resource = wanted.resource)
             SELECT joined.grp, joined.key, joined.runner, said.state, said.step, said.changed,
               (SELECT substr(resource, 8) FROM posted
                WHERE posted.key = joined.key AND posted.runner = joined.runner)
             FROM joined JOIN held_states AS said ON said.key = joined.key
               AND said.runner = joined.runner
             ORDER BY said.changed",
        )?;
        let mut rows = read.query(rusqlite::params![wanted(groups).to_string(), me])?;
        while let Some(row) = rows.next()? {
            let (group, key, runner): (String, String, String) =
                (row.get(0)?, row.get(1)?, row.get(2)?);
            let task = json!({
                "id": null, "key": &key, "runner": &runner,
                "state": row.get::<_, String>(3)?, "step": row.get::<_, Option<String>>(4)?,
                "since": row.get::<_, Option<String>>(5)?,
                "pull_request": row.get::<_, Option<String>>(6)?,
            });
            found.entry(group).or_default().insert((runner, key), task);
        }
    }
    // Each task's turn, read once for every group.
    let mut all: Vec<Value> = found
        .values()
        .flat_map(|tasks| tasks.values().cloned())
        .collect();
    crate::turn::attach_unplaced(db, &mut all, "id")?;
    let mut turns = all.into_iter();
    Ok(found
        .into_iter()
        .map(|(group, tasks)| {
            let mut tasks: Vec<Value> = tasks
                .into_values()
                .map(|mut task| {
                    let turn = turns.next().map(|turned| turned["turn"].clone());
                    task["turn"] = turn.unwrap_or_default();
                    task["role"] = json!(role(&task));
                    task
                })
                .collect();
            let stops: Vec<bool> = tasks
                .iter()
                .map(|task| task["role"] == "stopped" && !replaced(task, &tasks))
                .collect();
            for (task, stops) in tasks.iter_mut().zip(stops) {
                task["stops"] = json!(stops);
            }
            // Stable: those that work first, then the newest change.
            tasks.sort_by(|one, other| other["since"].as_str().cmp(&one["since"].as_str()));
            tasks.sort_by_key(|task| {
                !matches!(
                    task["role"].as_str(),
                    Some("yours" | "running" | "waiting" | "held")
                )
            });
            (group, tasks)
        })
        .collect())
}

/// A pull request of a group, as its own events in the inbox tell it.
struct Pull {
    subject: String,
    head: Option<String>,
    base: Option<String>,
    open: bool,
}

/// The branches and whether it is open of each pull request the groups name, read by its subject
/// alone, so the read never scans the inbox. Each is `owner/name#7`.
fn pulls(db: &Connection, groups: &[Group]) -> rusqlite::Result<BTreeMap<String, Pull>> {
    let subjects: Vec<String> = groups
        .iter()
        .flat_map(|group| &group.pull_requests)
        .map(|pull| pull.pull_request.trim_start_matches("github:").to_owned())
        .collect();
    let mut read = db.prepare(
        "SELECT wanted.value,
           (SELECT json_extract(data, '$.head_branch') FROM inbox WHERE inbox.subject = wanted.value
              AND inbox.type LIKE 'github.pull_request%'
              AND json_extract(data, '$.head_branch') IS NOT NULL ORDER BY seq DESC LIMIT 1),
           (SELECT json_extract(data, '$.base_branch') FROM inbox WHERE inbox.subject = wanted.value
              AND inbox.type LIKE 'github.pull_request%'
              AND json_extract(data, '$.base_branch') IS NOT NULL ORDER BY seq DESC LIMIT 1),
           NOT EXISTS (SELECT 1 FROM inbox WHERE inbox.subject = wanted.value
              AND inbox.type = 'github.pull_request.closed')
         FROM json_each(?1) AS wanted",
    )?;
    let found = read
        .query_map([json!(subjects).to_string()], |row| {
            Ok(Pull {
                subject: row.get(0)?,
                head: row.get(1)?,
                base: row.get(2)?,
                open: row.get(3)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(found
        .into_iter()
        .map(|pull| (pull.subject.clone(), pull))
        .collect())
}

/// The stacks of `group`'s pull requests, each bottom first. An open one stacks on another open one
/// of the group when its base branch is that one's head. A stack's top is the one that none stacks
/// on, and its status is its lowest open pull request's, as a stack step's is.
fn stacks(
    db: &Connection,
    pulls: &BTreeMap<String, Pull>,
    group: &Group,
) -> rusqlite::Result<Vec<Value>> {
    let mine: Vec<&Pull> = group
        .pull_requests
        .iter()
        .filter_map(|pull| pulls.get(pull.pull_request.trim_start_matches("github:")))
        .collect();
    // The one of `mine` that `at` stacks on, by their places in it.
    let on = |at: usize| -> Option<usize> {
        let pull = mine[at];
        let base = pull.base.as_deref().filter(|_| pull.open)?;
        mine.iter().position(|other| {
            other.open && other.head.as_deref() == Some(base) && other.subject != pull.subject
        })
    };
    let above = |at: usize| (0..mine.len()).find(|&other| on(other) == Some(at));
    let mut seen = BTreeSet::new();
    let mut stacks = Vec::new();
    for at in 0..mine.len() {
        if seen.contains(&at) {
            continue;
        }
        // Down to the lowest, then up from this one to the top.
        let mut chain = vec![at];
        while let Some(below) = on(chain[0]).filter(|below| !chain.contains(below)) {
            chain.insert(0, below);
        }
        while let Some(next) = above(*chain.last().expect("a chain holds this one"))
            .filter(|next| !chain.contains(next))
        {
            chain.push(next);
        }
        seen.extend(chain.iter().copied());
        let chain: Vec<&Pull> = chain.into_iter().map(|at| mine[at]).collect();
        stacks.push(stack(db, &chain)?);
    }
    Ok(stacks)
}

/// One stack of pull requests `chain`, bottom first, with its top's link and its lowest one's
/// status.
fn stack(db: &Connection, chain: &[&Pull]) -> rusqlite::Result<Value> {
    let lowest = crate::listing::pull_request_at(db, &chain[0].subject)?.unwrap_or(Value::Null);
    let status = match lowest["state"].as_str() {
        Some("open") => crate::runbook::pull_status(
            lowest["draft"] == true,
            lowest["review"].as_str(),
            lowest["checks"].as_array().map_or(&[][..], Vec::as_slice),
        ),
        Some(ended) => ended.to_owned(),
        None => "not seen yet".to_owned(),
    };
    let top = &chain.last().expect("a stack has a pull request").subject;
    let (repo, number) = top.rsplit_once('#').unwrap_or((top, ""));
    Ok(json!({
        "pull_requests": chain.iter().map(|pull| &pull.subject).collect::<Vec<_>>(),
        "top": top,
        "url": format!("https://github.com/{repo}/pull/{number}"),
        "status": status,
        "draft": lowest["draft"] == true,
    }))
}
