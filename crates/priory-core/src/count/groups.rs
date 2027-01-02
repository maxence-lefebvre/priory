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
pub(crate) fn joined(db: &Connection, repo: &str, groups: &[Group]) -> rusqlite::Result<Value> {
    let tasks = tasks(db, groups)?;
    let open = open(db, repo)?;
    let mut shown = Vec::new();
    for group in groups {
        let stacks = stacks(db, &open, group)?;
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

/// Whether a task in `state` still works.
fn active(state: &str) -> bool {
    !matches!(state, "done" | "failed" | "dropped")
}

/// The state of `group`: Done once nothing is left to port, Stopped when a task failed or the
/// lowest pull request of a stack fails its checks, Your turn when one is ready to review or to
/// merge, Running while a task works or CI runs, else Next.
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
    let task = |pick: &dyn Fn(&str) -> bool| {
        tasks
            .iter()
            .any(|task| task["state"].as_str().is_some_and(pick))
    };
    if task(&|state| state == "failed") || status("failing") {
        "stopped"
    } else if status("ready to review") || status("ready to merge") {
        "yours"
    } else if task(&active) || status("CI running") {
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
    Ok(found
        .into_iter()
        .map(|(group, tasks)| {
            let mut tasks: Vec<Value> = tasks.into_values().collect();
            // Stable: those that work first, then the newest change.
            tasks.sort_by(|one, other| other["since"].as_str().cmp(&one["since"].as_str()));
            tasks.sort_by_key(|task| !task["state"].as_str().is_some_and(active));
            (group, tasks)
        })
        .collect())
}

/// An open pull request of the repository, as the inbox holds it.
struct Open {
    number: i64,
    base: Option<String>,
    head: Option<String>,
}

/// The repository's open pull requests, as the count's script gets them.
fn open(db: &Connection, repo: &str) -> rusqlite::Result<Vec<Open>> {
    Ok(super::run::open_pulls(db, repo)?
        .into_iter()
        .filter_map(|pull| {
            Some(Open {
                number: pull["number"].as_i64()?,
                base: pull["base_branch"].as_str().map(str::to_owned),
                head: pull["head_branch"].as_str().map(str::to_owned),
            })
        })
        .collect())
}

/// The stacks of `group`'s pull requests, bottom first. A pull request stacks on another open one
/// when its base branch is that one's head. A stack's top is the one that no open pull request
/// stacks on, and its status is its lowest open pull request's, as a stack step's is.
fn stacks(db: &Connection, open: &[Open], group: &Group) -> rusqlite::Result<Vec<Value>> {
    let subject =
        |pull: &super::check::Pull| pull.pull_request.trim_start_matches("github:").to_owned();
    let Some((repo, _)) = group.pull_requests.first().map(subject).and_then(|pull| {
        pull.rsplit_once('#')
            .map(|(repo, number)| (repo.to_owned(), number.to_owned()))
    }) else {
        return Ok(Vec::new());
    };
    let on = |pull: &Open| -> Option<i64> {
        let base = pull.base.as_deref()?;
        open.iter()
            .find(|other| other.head.as_deref() == Some(base))
            .map(|other| other.number)
    };
    let above = |number: i64| -> Option<i64> {
        open.iter()
            .filter(|pull| on(pull) == Some(number))
            .map(|pull| pull.number)
            .min()
    };
    let numbers: BTreeSet<i64> = group
        .pull_requests
        .iter()
        .filter_map(|pull| subject(pull).rsplit_once('#')?.1.parse().ok())
        .collect();
    let mut seen = BTreeSet::new();
    let mut stacks = Vec::new();
    for &number in &numbers {
        if seen.contains(&number) {
            continue;
        }
        // Down to the lowest open pull request, then up from this one to the top.
        let mut chain = vec![number];
        while let Some(below) = open
            .iter()
            .find(|pull| pull.number == chain[0])
            .and_then(on)
            .filter(|below| !chain.contains(below))
        {
            chain.insert(0, below);
        }
        while let Some(next) = above(*chain.last().expect("a chain holds this one"))
            .filter(|next| !chain.contains(next))
        {
            chain.push(next);
        }
        seen.extend(chain.iter().copied());
        stacks.push(stack(db, &repo, &chain)?);
    }
    Ok(stacks)
}

/// One stack of `repo`'s pull requests `chain`, bottom first, with its top's link and its lowest
/// one's status.
fn stack(db: &Connection, repo: &str, chain: &[i64]) -> rusqlite::Result<Value> {
    let subject = |number: i64| format!("{repo}#{number}");
    let lowest = crate::listing::pull_request_at(db, &subject(chain[0]))?.unwrap_or(Value::Null);
    let status = match lowest["state"].as_str() {
        Some("open") => crate::runbook::pull_status(
            lowest["draft"] == true,
            lowest["review"].as_str(),
            lowest["checks"].as_array().map_or(&[][..], Vec::as_slice),
        ),
        Some(ended) => ended.to_owned(),
        None => "not seen yet".to_owned(),
    };
    let top = *chain.last().expect("a stack has a pull request");
    Ok(json!({
        "pull_requests": chain.iter().map(|&number| subject(number)).collect::<Vec<_>>(),
        "top": subject(top),
        "url": format!("https://github.com/{repo}/pull/{top}"),
        "status": status,
        "draft": lowest["draft"] == true,
    }))
}
