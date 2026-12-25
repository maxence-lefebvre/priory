//! The live runs.

use super::rows;
use rusqlite::Connection;
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// The fewest counted runs a step needs before it has a usual duration.
const FEWEST: usize = 5;

/// The live runs only, newest first, as `runs`, in the shape of [`recent_runs`](super::recent_runs). It skips the trace,
/// so a live run's model and tokens are null, as they are until its step ends. Another runner's
/// live run shows only while it is in `runners`, when given, and its lease holds. Each local run
/// also has `signaled`, and `usual_ms` once its step has a [`usual`] duration.
pub fn live_runs(db: &Connection, runners: Option<&[String]>) -> rusqlite::Result<Value> {
    // No run started after this time, so only the live runs pass the `since` filter.
    const NONE_SINCE: &str = "9999-12-31T00:00:00Z";
    let mut runs = rows(
        db,
        "SELECT runs.id AS run, runs.task, tasks.key, runs.step, runs.agent, runs.started,
           runs.ended, runs.ended_as AS end, NULL AS outcome, NULL AS model, NULL AS tokens,
           NULL AS usage, runs.signaled, tasks.workflow
         FROM runs JOIN tasks ON tasks.id = runs.task WHERE runs.ended IS NULL
         ORDER BY runs.id DESC",
        [],
    )?;
    let usual = usual(db)?;
    let runs = runs.as_array_mut().expect("rows are an array");
    for run in runs.iter_mut() {
        let run = run.as_object_mut().expect("a row is an object");
        let workflow = run.remove("workflow").unwrap_or_default();
        let key = (
            workflow.as_str().unwrap_or_default().to_owned(),
            run["step"].as_str().unwrap_or_default().to_owned(),
        );
        if let Some(ms) = usual.get(&key) {
            run.insert("usual_ms".to_owned(), json!(ms));
        }
    }
    let mut remote = crate::runners::remote_runs(db, Some(NONE_SINCE), runners)?;
    for run in &mut remote {
        run["signaled"] = Value::Null;
    }
    runs.extend(remote);
    runs.sort_by(|a, b| {
        let started = |run: &Value| run["started"].as_str().unwrap_or_default().to_owned();
        started(b).cmp(&started(a))
    });
    Ok(json!({ "runs": runs }))
}

/// The usual duration in milliseconds of each live run's workflow and step: the median of its runs
/// that ended in the last 30 days as `done`, `moved`, `asleep` or `debated` and asked nothing, once
/// there are 5 of them. A killed or lost run stopped early or late for a reason outside the step,
/// and a run that asked holds a person's wait, so neither counts.
fn usual(db: &Connection) -> rusqlite::Result<BTreeMap<(String, String), i64>> {
    let mut statement = db.prepare(
        "WITH pairs AS (SELECT DISTINCT tasks.workflow, runs.step FROM runs
           JOIN tasks ON tasks.id = runs.task WHERE runs.ended IS NULL)
         SELECT tasks.workflow, runs.step,
           CAST(round((julianday(runs.ended) - julianday(runs.started)) * 86400000) AS INTEGER)
         FROM runs JOIN tasks ON tasks.id = runs.task
         JOIN pairs ON pairs.workflow = tasks.workflow AND pairs.step = runs.step
         WHERE runs.ended >= strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-30 days')
         AND runs.ended_as IN ('done', 'moved', 'asleep', 'debated')
         AND runs.id NOT IN (SELECT run FROM asks WHERE run IS NOT NULL)
         ORDER BY 1, 2, 3",
    )?;
    let mut durations: BTreeMap<(String, String), Vec<i64>> = BTreeMap::new();
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        durations
            .entry((row.get(0)?, row.get(1)?))
            .or_default()
            .push(row.get::<_, i64>(2)?.max(0));
    }
    Ok(durations
        .into_iter()
        .filter(|(_, ms)| ms.len() >= FEWEST)
        .map(|(pair, ms)| {
            let middle = ms.len() / 2;
            let median = match ms.len() % 2 {
                1 => ms[middle],
                _ => (ms[middle - 1] + ms[middle]) / 2,
            };
            (pair, median)
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state;

    /// A state with a live run of `build` in workflow `w`, signaled at a fixed time.
    fn live() -> Connection {
        let db = state::memory();
        db.execute_batch(
            "INSERT INTO tasks (id, key, workflow, step, state, trigger, source)
               VALUES (1, 'k', 'w', 'build', 'running', 't', 'e'),
                      (2, 'o', 'other', 'build', 'done', 't', 'e');
             INSERT INTO runs (id, task, step, tmux, session, started, signaled)
               VALUES (100, 1, 'build', 't', 's', '2026-12-26T10:00:00Z', '2026-12-26T10:05:00Z');",
        )
        .unwrap();
        db
    }

    /// Ends a run of `task`'s `build` as `end`, `minutes` long, `days` ago.
    fn ended(db: &Connection, task: i64, minutes: i64, end: &str, days: i64) -> i64 {
        db.execute(
            "INSERT INTO runs (task, step, tmux, session, started, ended, ended_as)
             VALUES (?1, 'build', 't', 's',
               strftime('%Y-%m-%dT%H:%M:%SZ', 'now', ?3, ?4),
               strftime('%Y-%m-%dT%H:%M:%SZ', 'now', ?3), ?2)",
            rusqlite::params![
                task,
                end,
                format!("-{days} days"),
                format!("-{minutes} minutes")
            ],
        )
        .unwrap();
        db.last_insert_rowid()
    }

    fn first(db: &Connection) -> Value {
        live_runs(db, None).unwrap()["runs"][0].clone()
    }

    #[test]
    fn a_live_run_has_its_signaled_time_and_no_usual_duration_under_five_counted_runs() {
        let db = live();
        for minutes in [1, 2, 3, 4] {
            ended(&db, 1, minutes, "done", 1);
        }

        let run = first(&db);

        assert_eq!(run["signaled"], "2026-12-26T10:05:00Z");
        assert!(run.get("usual_ms").is_none(), "{run}");
        assert!(run.get("workflow").is_none(), "{run}");
        ended(&db, 1, 5, "asleep", 1);
        assert_eq!(first(&db)["usual_ms"], 180_000);
    }

    #[test]
    fn the_usual_duration_is_the_median_of_normal_ends_and_an_even_count_takes_the_middle_mean() {
        let db = live();
        for (minutes, end) in [(1, "done"), (2, "moved"), (3, "asleep"), (10, "debated")] {
            ended(&db, 1, minutes, end, 2);
        }
        ended(&db, 1, 4, "done", 29);

        assert_eq!(first(&db)["usual_ms"], 180_000);
        ended(&db, 1, 20, "done", 3);
        assert_eq!(first(&db)["usual_ms"], 210_000);
    }

    #[test]
    fn killed_lost_asked_old_and_other_workflow_runs_never_bend_the_median() {
        let db = live();
        for minutes in [1, 2, 3, 4, 5] {
            ended(&db, 1, minutes, "done", 1);
        }
        for end in [
            "cancelled",
            "held",
            "preempted",
            "capped",
            "budget",
            "timeout",
            "restarted",
            "compacted",
            "lost",
            "dropped",
            "exited",
            "unresumed",
            "blocked",
        ] {
            ended(&db, 1, 600, end, 1);
        }
        for _ in 0..6 {
            let asked = ended(&db, 1, 600, "asleep", 1);
            db.execute(
                "INSERT INTO asks (task, run, step, kind, question, options) VALUES (1, ?1, 'build', 'agent', 'q', '[]')",
                [asked],
            )
            .unwrap();
            ended(&db, 1, 600, "done", 31);
            ended(&db, 2, 600, "done", 1);
        }

        assert_eq!(first(&db)["usual_ms"], 180_000);
    }
}
