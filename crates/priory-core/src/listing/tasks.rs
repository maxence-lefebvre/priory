//! The task and run listings, and the tasks that hold a pull request.

use super::{CONDITIONS, ME, STAGE, TITLE, UNPARKED, WAITS, mark_changed, places, rows};
use crate::state;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// Every task in start order but parked ones, or every task with `all`, or the tasks of one lane,
/// of one grade, or both, that carry every label of `labels`, as `tasks`, with the person's
/// `last_visit`.
pub fn tasks(
    db: &Connection,
    lane: Option<&str>,
    grade: Option<&str>,
    labels: &[(String, String)],
    all: bool,
) -> rusqlite::Result<Value> {
    let mut tasks = tasks_since(db, lane, grade, None, all, None)?;
    if let (None, None, Some(list)) = (lane, grade, tasks.as_array_mut()) {
        list.extend(crate::person_claims::task_rows(db)?);
    }
    if let Some(list) = tasks.as_array_mut() {
        list.retain(|task| {
            labels
                .iter()
                .all(|(key, value)| task["labels"][key].as_str() == Some(value))
        });
        crate::turn::attach(db, list, "id", None)?;
    }
    Ok(json!({ "tasks": tasks, "last_visit": visit(db, ME)? }))
}

/// The tasks of each value of the label `label` closed, done or dropped, since `since`: how many,
/// and the newest `shown` as `tasks` lists them, newest first. Only those shown are built.
pub fn closed_labelled(
    db: &Connection,
    label: &str,
    since: &str,
    shown: usize,
) -> rusqlite::Result<BTreeMap<String, (usize, Vec<Value>)>> {
    let mut closed: BTreeMap<String, (usize, Vec<Value>)> = BTreeMap::new();
    let mut ids = Vec::new();
    let mut newest = db.prepare_cached(&format!(
        "SELECT owner, id, n, total FROM (
           SELECT json_extract(labels, '$.{label}') AS owner, id,
             row_number() OVER (PARTITION BY json_extract(labels, '$.{label}')
               ORDER BY changed DESC, id DESC) AS n,
             count(*) OVER (PARTITION BY json_extract(labels, '$.{label}')) AS total
           FROM tasks WHERE state IN ('done', 'dropped') AND changed >= ?1
             AND json_type(labels, '$.{label}') = 'text')
         WHERE n <= ?2"
    ))?;
    let rows = newest.query_map(params![since, shown as i64], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, i64>(1)?,
            row.get::<_, i64>(2)?,
            row.get::<_, u32>(3)? as usize,
        ))
    })?;
    for row in rows {
        let (owner, id, n, total) = row?;
        ids.push(id.to_string());
        if n == 1 {
            closed.entry(owner).or_default().0 = total;
        }
    }
    let only = format!("id IN ({})", ids.join(", "));
    let mut tasks = tasks_since(db, None, None, Some(since), true, Some(&only))?;
    let Value::Array(mut list) = tasks.take() else {
        return Ok(closed);
    };
    crate::turn::attach(db, &mut list, "id", None)?;
    for task in list {
        let Some(owner) = task["labels"][label].as_str().map(str::to_owned) else {
            continue;
        };
        // Another runner's tasks come unfiltered and uncounted.
        if task["id"].is_null() {
            let ended = matches!(task["state"].as_str(), Some("done" | "dropped"));
            if !ended || task["since"].as_str().is_none_or(|at| at < since) {
                continue;
            }
            closed.entry(owner.clone()).or_default().0 += 1;
        }
        closed.entry(owner).or_default().1.push(task);
    }
    for (_, tasks) in closed.values_mut() {
        tasks.sort_by(|a, b| {
            let newest = |task: &Value| {
                (
                    task["since"].as_str().map(str::to_owned),
                    task["id"].as_i64(),
                )
            };
            newest(b).cmp(&newest(a))
        });
        tasks.truncate(shown);
    }
    Ok(closed)
}

/// The tasks still going and those that ended since `since`, or every task without it, in start
/// order, as `tasks`, with the number of tasks left out as `older` and the person's `last_visit`.
pub fn recent_tasks(db: &Connection, since: Option<&str>) -> rusqlite::Result<Value> {
    let older: i64 = db.query_row(
        "SELECT count(*) FROM tasks WHERE state IN ('done', 'failed', 'dropped') AND changed < ?1",
        [since],
        |row| row.get(0),
    )?;
    let mut tasks = tasks_since(db, None, None, since, false, None)?;
    if let Some(list) = tasks.as_array_mut() {
        crate::turn::attach(db, list, "id", None)?;
    }
    Ok(json!({
        "tasks": tasks,
        "older": older,
        "last_visit": visit(db, ME)?,
    }))
}

/// When `person` last looked at the desk, if they did.
pub(super) fn visit(db: &Connection, person: &str) -> rusqlite::Result<Option<String>> {
    db.query_row(
        "SELECT seen FROM visits WHERE person = ?1",
        [person],
        |row| row.get(0),
    )
    .optional()
}

/// The time of each task's newest change since `person` last looked, and since they opened the
/// task: a new task, step or state, an event routed to it or a new ask. None without a visit.
pub(super) fn changes(db: &Connection, person: &str) -> rusqlite::Result<BTreeMap<i64, String>> {
    db.prepare_cached(
        "WITH visit AS (SELECT julianday(seen) AS at FROM visits WHERE person = ?1),
         changes (task, time) AS (
           SELECT task, touched FROM task_touches WHERE julianday(touched) >= (SELECT at FROM visit)
           UNION ALL SELECT task, time FROM inbox
             WHERE task IS NOT NULL AND outcome IS NOT 'ignored'
               AND julianday(time) >= (SELECT at FROM visit)
           UNION ALL SELECT task, created FROM asks
             WHERE task IS NOT NULL AND julianday(created) >= (SELECT at FROM visit))
         SELECT task, time, max(julianday(time)) FROM changes
         WHERE julianday(time) >= coalesce((SELECT julianday(seen) FROM task_visits
           WHERE person = ?1 AND task_visits.task = changes.task), 0)
         GROUP BY task",
    )?
    .query_map([person], |row| Ok((row.get(0)?, row.get(1)?)))?
    .collect()
}

/// The runs live or started since `since`, or every run without it, newest first, each with its
/// task, its result's outcome and the model and tokens its `factory.step.ended` event recorded,
/// as `runs`, with the number of runs left out as `older`. Another runner's live run shows only
/// while it is in `runners`, when given, and its lease holds.
pub fn recent_runs(
    db: &Connection,
    since: Option<&str>,
    runners: Option<&[String]>,
) -> rusqlite::Result<Value> {
    let older: i64 = db.query_row(
        "SELECT (SELECT count(*) FROM runs WHERE ended IS NOT NULL AND started < ?1)
           + (SELECT count(*) FROM remote_runs WHERE ended IS NOT NULL
               AND runner IS NOT (SELECT name FROM runner) AND julianday(started) < julianday(?1))",
        [since],
        |row| row.get(0),
    )?;
    let mut runs = rows(
        db,
        "WITH ended AS MATERIALIZED (SELECT json_extract(event, '$.data.run') AS run, max(seq),
           json_extract(event, '$.data.model') AS model, json_extract(event, '$.data.tokens') AS tokens
           FROM trace WHERE type = 'factory.step.ended' AND (?1 IS NULL OR time >= ?1) GROUP BY 1)
         SELECT runs.id AS run, runs.task, tasks.key, runs.step, runs.agent, runs.started,
           runs.ended, runs.ended_as AS end, results.outcome, ended.model, ended.tokens,
           json_object('cpu_usec', usage.cpu_usec, 'user_usec', usage.user_usec,
             'system_usec', usage.system_usec, 'memory_peak', usage.memory_peak,
             'io_read', usage.io_read, 'io_write', usage.io_write, 'disk', usage.disk) AS usage,
           coalesce(run_accounts.name, 'main') AS account
         FROM runs JOIN tasks ON tasks.id = runs.task
         LEFT JOIN run_accounts ON run_accounts.run = runs.id
         LEFT JOIN results ON results.run = runs.id
         LEFT JOIN run_usage AS usage ON usage.run = runs.id
         LEFT JOIN ended ON ended.run = CAST(runs.id AS TEXT)
         WHERE ?1 IS NULL OR runs.ended IS NULL OR runs.started >= ?1
         ORDER BY runs.id DESC",
        [since],
    )?;
    let runs = runs.as_array_mut().expect("rows are an array");
    for run in runs.iter_mut() {
        parse_run(run);
    }
    // Another runner's runs come from its posts, newest first among this runner's.
    runs.extend(crate::runners::remote_runs(db, since, runners)?);
    runs.sort_by(|a, b| {
        let started = |run: &Value| run["started"].as_str().unwrap_or_default().to_owned();
        started(b).cmp(&started(a))
    });
    Ok(json!({ "runs": runs, "older": older }))
}

/// Turns a run's `tokens` and `usage` from their JSON text into values.
pub(super) fn parse_run(run: &mut Value) {
    for key in ["tokens", "usage"] {
        if let Some(text) = run[key].as_str() {
            run[key] = serde_json::from_str(text).unwrap_or(Value::Null);
        }
    }
}

/// What a task's runs used in all: CPU and IO summed, the highest memory peak, and the disk of the
/// last run that measured it, since every run of a task shares its worktree. A value no run
/// measured is null.
pub(super) fn usage_total(runs: &Value) -> Value {
    let runs = runs.as_array().map(Vec::as_slice).unwrap_or_default();
    let values = |key: &'static str| {
        runs.iter()
            .filter_map(move |run| run["usage"][key].as_u64())
    };
    let sum = |key: &'static str| values(key).reduce(u64::saturating_add);
    json!({
        "cpu_usec": sum("cpu_usec"),
        "user_usec": sum("user_usec"),
        "system_usec": sum("system_usec"),
        "memory_peak": values("memory_peak").max(),
        "io_read": sum("io_read"),
        "io_write": sum("io_write"),
        "disk": values("disk").next_back(),
    })
}

fn tasks_since(
    db: &Connection,
    lane: Option<&str>,
    grade: Option<&str>,
    since: Option<&str>,
    all: bool,
    only: Option<&str>,
) -> rusqlite::Result<Value> {
    let query = format!(
        "{} SELECT id, key, workflow, step, state, band, lane, reason, queue.place AS position,
           generation, retired, tldr, changed AS since, grade, grade_reason, progress, {CONDITIONS}, {WAITS},
           {TITLE}, batch, added_by, coalesce(labels, '{{}}') AS labels, {STAGE},
           (SELECT json_object('text', doings.text, 'source', doings.source, 'time', doings.time)
              FROM doings WHERE doings.task = tasks.id) AS doing
         FROM tasks LEFT JOIN queue USING (id)
         WHERE (?1 IS NULL OR lane = ?1) AND (?2 IS NULL OR grade = ?2)
           AND (?3 IS NULL OR state NOT IN ('done', 'failed', 'dropped') OR changed >= ?3)
           AND (?4 OR {UNPARKED}) AND ({})
         ORDER BY {}",
        places(),
        only.unwrap_or("1"),
        state::START_ORDER
    );
    let mut tasks = rows(db, &query, params![lane, grade, since, all])?;
    let list = tasks.as_array_mut().expect("rows are an array");
    let ids: Vec<i64> = list
        .iter()
        .map(|task| task["id"].as_i64().expect("a task has an id"))
        .collect();
    let mut stacks = crate::stack::of_tasks(db, &ids)?;
    let mut relations = crate::relate::of_tasks(db, &ids)?;
    for (task, id) in list.iter_mut().zip(ids) {
        parse_json(task);
        let stack = stacks.remove(&id).unwrap_or_default();
        task["stack"] = stack.iter().map(crate::stack::Pull::json).collect();
        task["relations"] = Value::Array(relations.remove(&id).unwrap_or_default());
    }
    // Another runner's task carries no lane or grade of its own, so a filter keeps this runner's.
    if lane.is_none() && grade.is_none() {
        crate::runners::with_remote_tasks(db, &mut tasks, since)?;
    }
    // Another runner's task has no id here, so it gets a null `changed`.
    mark_changed(db, &mut tasks, "id")?;
    Ok(tasks)
}

/// `progress`, `conditions` and `waits` as the JSON they are stored or read as.
/// The active tasks that hold pull request `number` of `repo`, each with how it holds it: `key`,
/// `stack`, `wait`, `subscription`, `review`, or else `owns`, the ownership routing reads. Those
/// that own its branch, by key or stack, come first, then by id. With none, the done tasks that
/// hold it and that `say` reopens, newest first. `repo` matches in any case, as GitHub's owner and
/// repository names do.
pub fn holding(db: &Connection, repo: &str, number: u64) -> rusqlite::Result<Value> {
    let mut tasks = rows(
        db,
        &holders(
            "state NOT IN ('done', 'failed', 'dropped')",
            "min(rank) > 1, id",
        ),
        params![
            format!("github:{repo}#{number}"),
            format!("github:{repo}:pulls/{number}:review:*")
        ],
    )?;
    if tasks.as_array().is_some_and(Vec::is_empty) {
        tasks = done_holding(db, repo, number)?;
    }
    for task in tasks.as_array_mut().expect("rows are an array") {
        let holds = task["holds"].as_str().unwrap_or("[]");
        task["holds"] = serde_json::from_str(holds).unwrap_or(Value::Null);
    }
    Ok(tasks)
}

/// The active task whose own branch opened pull request `number` of `repo`, which takes its review
/// page over: a task that reviews it, waits on it or subscribes to it, or a stack's task that moved
/// on, does not.
pub fn owning(db: &Connection, repo: &str, number: u64) -> rusqlite::Result<Option<Value>> {
    let wanted = format!("{repo}#{number}");
    let held = holding(db, repo, number)?;
    for task in held.as_array().into_iter().flatten() {
        let Some(id) = task["id"].as_i64().filter(|_| task["state"] != "done") else {
            continue;
        };
        if super::own_pull_request(db, id)?.is_some_and(|own| own.eq_ignore_ascii_case(&wanted)) {
            return Ok(Some(task.clone()));
        }
    }
    Ok(None)
}

/// The done tasks that hold the open pull request `number` of `repo` and that `say` reopens.
fn done_holding(db: &Connection, repo: &str, number: u64) -> rusqlite::Result<Value> {
    let resource = format!("github:{repo}#{number}");
    let done = rows(
        db,
        &holders(
            "state = 'done' AND held.task NOT IN (SELECT task FROM named WHERE how = 'review')",
            "min(rank) > 1, id DESC",
        ),
        params![resource, format!("github:{repo}:pulls/{number}:review:*")],
    )?;
    let done = done.as_array().cloned().unwrap_or_default();
    let mut reopen = Vec::new();
    for task in done {
        let id = task["id"].as_i64().expect("a task has an id");
        if crate::tools::says_reopens(db, id, None, Some(&resource))?.is_ok() {
            reopen.push(task);
        }
    }
    Ok(Value::Array(reopen))
}

/// The query of the tasks in `state` that hold a pull request, in `order`.
fn holders(state: &str, order: &str) -> String {
    format!(
        "WITH named (task, how, rank) AS (
           SELECT id, 'key', 0 FROM tasks WHERE key = ?1 COLLATE NOCASE
           UNION ALL SELECT task, 'stack', 1 FROM pull_requests WHERE resource = ?1 COLLATE NOCASE
           UNION ALL SELECT DISTINCT task, 'wait', 2 FROM waits WHERE resource = ?1 COLLATE NOCASE
           UNION ALL SELECT task, 'subscription', 3 FROM subscriptions
             WHERE resource = ?1 COLLATE NOCASE
           UNION ALL SELECT id, 'review', 4 FROM tasks WHERE lower(key) GLOB lower(?2)
         ),
         held (task, how, rank) AS (
           SELECT * FROM named
           UNION ALL SELECT task, 'owns', 5 FROM owns
             WHERE resource = ?1 COLLATE NOCASE AND task NOT IN (SELECT task FROM named)
         )
         SELECT id, key, workflow, step, state, json_group_array(how) AS holds
         FROM (SELECT * FROM held ORDER BY rank) AS held JOIN tasks ON tasks.id = held.task
         WHERE {state}
         GROUP BY id ORDER BY {order}"
    )
}

pub(super) fn parse_json(task: &mut Value) {
    for field in [
        "progress",
        "conditions",
        "waits",
        "stops",
        "protected",
        "labels",
        "doing",
    ] {
        if let Some(text) = task[field].as_str() {
            task[field] = serde_json::from_str(text).unwrap_or(Value::Null);
        }
    }
    // No source, no `doing`, as the task in detail.
    if task["doing"].is_null() {
        task.as_object_mut().map(|fields| fields.remove("doing"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::listing::task;

    #[test]
    fn runs_show_what_they_used_and_a_task_its_total_with_null_for_unmeasured() {
        let db = state::memory();
        db.execute_batch(
            "INSERT INTO tasks (key, workflow, step, state, trigger, source)
               VALUES ('k', 'w', 'review', 'running', 't', 'e');
             INSERT INTO runs (task, step, tmux, session, ended)
               VALUES (1, 'plan', 't', 's', '2026-11-26T10:00:00Z'),
                      (1, 'build', 't', 's', '2026-11-26T11:00:00Z'),
                      (1, 'review', 't', 's', NULL);
             INSERT INTO run_usage (run, cpu_usec, user_usec, system_usec, memory_peak, disk)
               VALUES (1, 100, 60, 40, 500, 7000), (2, 300, 200, 100, 900, 9000);",
        )
        .unwrap();

        let task = task(&db, 1).unwrap().unwrap();
        let runs = recent_runs(&db, None, None).unwrap();

        assert_eq!(
            task["runs"][1]["usage"],
            json!({ "cpu_usec": 300, "user_usec": 200, "system_usec": 100, "memory_peak": 900,
                    "io_read": null, "io_write": null, "disk": 9000 })
        );
        // The live run outside a scope has no row: every value is null, never 0.
        assert!(
            task["runs"][2]["usage"]
                .as_object()
                .unwrap()
                .values()
                .all(Value::is_null)
        );
        assert_eq!(
            task["usage"],
            json!({ "cpu_usec": 400, "user_usec": 260, "system_usec": 140, "memory_peak": 900,
                    "io_read": null, "io_write": null, "disk": 9000 })
        );
        assert_eq!(runs["runs"][1]["usage"], task["runs"][1]["usage"]);
    }

    #[test]
    fn a_held_task_names_each_condition_by_id_a_deploy_as_deploy_and_an_asleep_task_its_open_waits()
    {
        let db = state::memory();
        db.execute_batch(
            "INSERT INTO tasks (key, workflow, step, state, trigger, source) VALUES
               ('held', 'w', 's', 'held', 't', 'e'), ('asleep', 'w', 's', 'asleep', 't', 'e'),
               ('queued', 'w', 's', 'queued', 't', 'e');
             INSERT INTO runs (task, step, tmux, session) VALUES (2, 's', 't', 's');
             INSERT INTO holds (id, task, reason, kind, until, resource, resume) VALUES
               (4, 1, 'r', 'time', NULL, 'github:acme/shop@deploy:production', 'queued'),
               (5, 1, 'r', 'merge', NULL, 'github:acme/shop#7', 'queued');
             INSERT INTO deploy_holds (hold, repo, environment, sha, give_up_days, give_up)
               VALUES (4, 'acme/shop', 'production', '18e5f79', 14, '2027-01-13T00:00:00.000Z');
             INSERT INTO waits (task, run, kind, resource, until, fired) VALUES
               (2, 1, 'checks', 'github:acme/shop#9', NULL, NULL),
               (2, 1, 'time', NULL, '2027-01-02T00:00:00Z', NULL),
               (2, 1, 'pull_request', 'github:acme/shop#8', NULL, '2026-12-30T00:00:00Z');",
        )
        .unwrap();

        let listed = tasks(&db, None, None, &[], false).unwrap();
        let of = |key: &str| {
            listed["tasks"]
                .as_array()
                .unwrap()
                .iter()
                .find(|task| task["key"] == key)
                .unwrap()
                .clone()
        };

        let held = of("held");
        let kinds: Vec<_> = held["conditions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|condition| (condition["id"].clone(), condition["kind"].clone()))
            .collect();
        assert_eq!(
            kinds,
            [(json!(4), json!("deploy")), (json!(5), json!("merge"))]
        );
        assert_eq!(held["waits"], Value::Null);
        assert_eq!(
            of("asleep")["waits"],
            json!([
                { "id": 1, "kind": "checks", "resource": "github:acme/shop#9", "until": null, "task": null },
                { "id": 2, "kind": "time", "resource": null, "until": "2027-01-02T00:00:00Z", "task": null },
            ])
        );
        assert_eq!(of("queued")["waits"], Value::Null);
    }
}
