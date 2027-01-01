//! The queue: what waits to start and what runs.

use super::{CONDITIONS, TITLE, UNPARKED, parse_json, places, rows, up_next};
use crate::state;
use jiff::Timestamp;
use priory_factory::factory::Trigger;
use priory_factory::lanes::Lane;
use rusqlite::Connection;
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// The factory's bands highest first, its requestable and opted-out workflows (`null` without the factory), its `[request]` workflow, the waiting tasks in start order, then the held ones with
/// their hold, the live runs, and the tasks that ended in the last day, each with its title, and up next: the next three runs, with `schedules`' firings.
/// `lanes` gives each capped lane's running count, cap in force and window. Another runner's live run
/// shows only while it is in `runners`, when given, and its lease holds.
pub fn queue(
    db: &Connection,
    schedules: &[(String, Trigger)],
    offered: Option<(&[String], &[String])>,
    default_workflow: Option<&str>,
    lanes: &BTreeMap<String, Lane>,
    runners: Option<&[String]>,
    now: Timestamp,
) -> rusqlite::Result<Value> {
    let waiting = format!(
        "{} SELECT position, band_position, id, key, title, workflow, step, state, band, aged, lane,
           reason, since, conditions, stops, protected FROM (
           SELECT 0 AS part, queue.place AS position, queue.band_place AS band_position, id, key,
             {TITLE}, workflow, step, state, band, {aged} AS aged, lane, reason, changed AS since,
             NULL AS conditions,
             (SELECT json_group_array(runs.task) FROM runs
               WHERE runs.preempted_for = tasks.id AND runs.ended IS NULL) AS stops,
             coalesce(tasks.protected, '[]') AS protected,
             queue.place AS sort
           FROM tasks JOIN queue USING (id)
           UNION ALL
           SELECT 1, NULL, NULL, tasks.id, key, {TITLE}, workflow, step, state, band, NULL, lane,
             tasks.reason,
             changed, {CONDITIONS}, '[]', '[]',
             (SELECT min(id) FROM holds WHERE holds.task = tasks.id AND holds.released IS NULL)
           FROM tasks WHERE tasks.state = 'held' AND {UNPARKED}
         ) ORDER BY part, sort",
        places(),
        aged = state::AGED_BAND
    );
    let mut waiting = rows(db, &waiting, [])?;
    waiting
        .as_array_mut()
        .expect("rows are an array")
        .iter_mut()
        .for_each(parse_json);
    let up_next = up_next(db, &waiting, schedules, now)?;
    // Another runner's tasks, by the state its held messages said, after this runner's own.
    let remote = |states: &[&str], since: Option<&str>| {
        crate::runners::remote_tasks_in(db, states, since).map(Value::from)
    };
    append(&mut waiting, remote(&["queued", "ready", "held"], None)?);
    let mut asleep = asleep(db)?;
    append(&mut asleep, remote(&["asleep"], None)?);
    let mut running = rows(
        db,
        &format!(
            "SELECT runs.id AS run, runs.task, tasks.key, {TITLE}, tasks.band, runs.step,
               runs.agent, ?1 AS runner, runs.started
             FROM runs JOIN tasks ON tasks.id = runs.task WHERE runs.ended IS NULL
             ORDER BY runs.id"
        ),
        [crate::runners::me(db)?],
    )?;
    // Another runner's run takes its band from the task its held messages said runs.
    let bands = crate::runners::remote_tasks_in(db, &["running"], None)?
        .into_iter()
        .map(|task| {
            (
                format!("{}:{}", task["runner"], task["key"]),
                task["band"].clone(),
            )
        })
        .collect::<BTreeMap<_, _>>();
    let live = crate::runners::remote_runs(db, None, runners)?
        .into_iter()
        .filter(|run| run["ended"].is_null())
        .map(|run| {
            let band = bands.get(&format!("{}:{}", run["runner"], run["key"]));
            json!({ "run": run["run"], "runner": run["runner"], "task": null, "key": run["key"],
                "title": run["title"], "band": band, "step": run["step"], "agent": run["agent"],
                "started": run["started"] })
        })
        .collect::<Vec<_>>();
    append(&mut running, Value::from(live));
    // A task can run or block with no live run, at a script or gate step, so count tasks by state.
    let busy = |state: &str| -> rusqlite::Result<usize> {
        let own: i64 = db.query_row(
            "SELECT count(*) FROM tasks WHERE state = ?1",
            [state],
            |row| row.get(0),
        )?;
        Ok(own as usize + crate::runners::remote_tasks_in(db, &[state], None)?.len())
    };
    let busy = json!({ "running": busy("running")?, "blocked": busy("blocked")? });
    let mut ended = rows(
        db,
        &format!(
            "SELECT id, key, {TITLE}, workflow, step, state, reason, changed AS ended FROM tasks
             WHERE state IN ('done', 'failed', 'dropped')
               AND changed >= strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-1 day')
             ORDER BY changed DESC, id DESC"
        ),
        [],
    )?;
    // A task's change time is the database clock's, as this runner's own ended tasks are read.
    let day_ago: String = db.query_row(
        "SELECT strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-1 day')",
        [],
        |row| row.get(0),
    )?;
    let others =
        crate::runners::remote_tasks_in(db, &["done", "failed", "dropped"], Some(&day_ago))?
            .into_iter()
            .map(|mut task| {
                task["ended"] = task["since"].clone();
                task["reason"] = Value::Null;
                task
            })
            .collect::<Vec<_>>();
    append(&mut ended, Value::from(others));
    if let Some(ended) = ended.as_array_mut() {
        ended.sort_by(|a, b| {
            let at = |task: &Value| task["ended"].as_str().unwrap_or_default().to_owned();
            at(b).cmp(&at(a))
        });
    }
    // One read of the facts gives every list its turns.
    let mut lists = Vec::new();
    for (list, field, state) in [
        (&mut waiting, "id", None),
        (&mut asleep, "id", None),
        (&mut running, "task", Some("running")),
        (&mut ended, "id", None),
    ] {
        if let Some(list) = list.as_array_mut() {
            lists.push((list.as_mut_slice(), field, state));
        }
    }
    crate::turn::attach_lists(db, &mut lists)?;
    Ok(json!({
        "bands": state::band_names(db)?,
        "workflows": offered.map(|(requestable, _)| requestable),
        "opted_out": offered.map(|(_, opted_out)| opted_out),
        "default_workflow": default_workflow,
        "up_next": up_next,
        "lanes": capped_lanes(db, lanes, now)?,
        "waiting": waiting,
        "asleep": asleep,
        "running": running,
        "busy": busy,
        "ended": ended,
        "view_only": db.query_row("SELECT EXISTS (SELECT 1 FROM view_only)", [], |row| row.get::<_, bool>(0))?,
        "unheard": unheard(db, runners, now)?,
        "runner": crate::runners::me(db)?,
    }))
}

/// The factory's other runners whose lease lapsed at `now`: this machine does not know their
/// runs or queue. None without `runners` or without a name of its own.
fn unheard(
    db: &Connection,
    runners: Option<&[String]>,
    now: Timestamp,
) -> rusqlite::Result<Vec<String>> {
    let (Some(runners), Some(me)) = (runners, crate::runners::me(db)?) else {
        return Ok(Vec::new());
    };
    let mut unheard = Vec::new();
    for runner in runners.iter().filter(|runner| **runner != me) {
        if crate::runners::lost(db, runner, now)? {
            unheard.push(runner.clone());
        }
    }
    Ok(unheard)
}

/// Adds the rows of `more` after those of `list`, both JSON arrays.
fn append(list: &mut Value, more: Value) {
    if let (Some(list), Value::Array(more)) = (list.as_array_mut(), more) {
        list.extend(more);
    }
}

/// Each lane with a `max_running`: its live runs, the cap in force at `now`, and the cap's
/// window.
fn capped_lanes(
    db: &Connection,
    lanes: &BTreeMap<String, Lane>,
    now: Timestamp,
) -> rusqlite::Result<Value> {
    lanes
        .iter()
        .filter(|(_, lane)| lane.max_running.is_some())
        .map(|(name, lane)| {
            Ok(json!({
                "lane": name,
                "running": state::running_in(db, "lane", name)?,
                "cap": lane.cap(now),
                "max_running": lane.max_running,
                "window": lane.when.as_ref().map(ToString::to_string),
                "max_running_outside": lane.max_running_outside,
            }))
        })
        .collect()
}

/// The asleep tasks, longest asleep first, each with its open waits: what each waits on, as
/// `priory waits` shows it, and since when.
fn asleep(db: &Connection) -> rusqlite::Result<Value> {
    let mut asleep = rows(
        db,
        &format!(
            "SELECT id, key, {TITLE}, workflow, step, band, lane, changed AS since, retired,
               (SELECT json_group_array(json_object('kind', kind, 'on', coalesce(resource, until,
                  'task ' || target, printf('%.1f GB free', bytes / 1073741824.0)),
                  'since', created))
                FROM (SELECT * FROM waits WHERE waits.task = tasks.id AND fired IS NULL
                  AND withdrawn IS NULL ORDER BY id)) AS waits
             FROM tasks WHERE state = 'asleep' ORDER BY changed, id"
        ),
        [],
    )?;
    asleep
        .as_array_mut()
        .expect("rows are an array")
        .iter_mut()
        .for_each(parse_json);
    Ok(asleep)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_queue_names_each_live_runs_band_and_runner() {
        let db = state::memory();
        db.execute_batch(
            "INSERT INTO tasks (key, workflow, step, state, trigger, source, band)
               VALUES ('k', 'w', 'build', 'running', 't', 'e', 'today');
             INSERT INTO runs (task, step, tmux, session) VALUES (1, 'build', 't', 's');",
        )
        .unwrap();
        let running = |db: &Connection| {
            queue(
                db,
                &[],
                None,
                None,
                &BTreeMap::new(),
                None,
                priory_runtime::clock::wall(),
            )
            .unwrap()["running"][0]
                .clone()
        };

        assert_eq!(running(&db)["band"], "today");
        assert_eq!(running(&db)["runner"], Value::Null);
        db.execute("INSERT INTO runner (id, name) VALUES (1, 'desk')", [])
            .unwrap();
        assert_eq!(running(&db)["runner"], "desk");
    }

    /// A view-only machine `viewer` that heard runner `desk` claim task `k` in band `today`, say it
    /// runs, and post its live run 4; `desk` was last alive `alive` seconds ago.
    fn viewing_a_desk_run(alive: i64) -> Connection {
        let db = state::memory();
        let now = priory_runtime::clock::wall().as_second();
        db.execute_batch(&format!(
            "INSERT INTO runner (id, name) VALUES (1, 'viewer');
             INSERT INTO view_only (id) VALUES (1);
             INSERT INTO inbox (id, type, time, data, links, outcome)
               VALUES ('r1', 'priory.task.requested', '2026-12-16T10:00:00Z',
                 '{{\"workflow\":\"w\",\"band\":\"today\",\"text\":\"Fix the queue\"}}', '[]', 'ok');
             INSERT INTO claims (key, runner, request) VALUES ('k', 'desk', 'r1');
             INSERT INTO held_states (key, runner, state, step, changed)
               VALUES ('k', 'desk', 'running', 'build', '2026-12-16T10:00:00Z');
             INSERT INTO remote_runs (runner, run, key, started, data) VALUES ('desk', 4, 'k',
               '2026-12-16T10:00:00Z', '{{\"runner\":\"desk\",\"run\":4,\"key\":\"k\",
               \"title\":\"Fix the queue\",\"step\":\"build\",\"agent\":\"claude\",
               \"started\":\"2026-12-16T10:00:00Z\"}}');
             INSERT INTO leases (runner, alive) VALUES ('desk', {});",
            now - alive
        ))
        .unwrap();
        db
    }

    fn queue_of(db: &Connection) -> Value {
        let runners = ["desk".to_owned(), "viewer".to_owned()];
        queue(
            db,
            &[],
            None,
            None,
            &BTreeMap::new(),
            Some(&runners),
            priory_runtime::clock::wall(),
        )
        .unwrap()
    }

    #[test]
    fn a_view_only_machine_runs_list_another_runners_live_run_with_its_band() {
        let mut queue = queue_of(&viewing_a_desk_run(10));

        assert_eq!(queue["view_only"], true);
        assert_eq!(queue["unheard"], json!([]));
        assert_eq!(queue["runner"], "viewer", "a give may offer this machine");
        let turn = queue["running"][0].as_object_mut().unwrap().remove("turn");
        assert_eq!(turn.unwrap()["why"], "running on desk");
        assert_eq!(
            queue["running"],
            json!([{ "run": 4, "runner": "desk", "task": null, "key": "k", "title": "Fix the queue",
                "band": "today", "step": "build", "agent": "claude",
                "started": "2026-12-16T10:00:00Z" }])
        );
    }

    #[test]
    fn the_queue_counts_running_and_blocked_tasks_that_have_no_live_run() {
        let db = viewing_a_desk_run(10);
        db.execute_batch(
            "DELETE FROM remote_runs;
             INSERT INTO tasks (key, workflow, step, state, trigger, source)
               VALUES ('gate', 'w', 'checks', 'running', 'manual', 'cli'),
                      ('stuck', 'w', 'build', 'blocked', 'manual', 'cli');",
        )
        .unwrap();
        let queue = queue_of(&db);

        assert_eq!(queue["running"], json!([]));
        assert_eq!(queue["busy"], json!({ "running": 2, "blocked": 1 }));
    }

    #[test]
    fn a_view_only_machine_hides_a_lost_runners_run_and_names_the_runner_unheard() {
        let queue = queue_of(&viewing_a_desk_run(3600));

        assert_eq!(queue["running"], json!([]));
        assert_eq!(queue["unheard"], json!(["desk"]));
    }
}
