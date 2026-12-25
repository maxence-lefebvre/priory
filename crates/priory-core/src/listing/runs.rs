//! The live runs.

use super::rows;
use rusqlite::Connection;
use serde_json::{Value, json};

/// The live runs only, newest first, as `runs`, in the shape of [`recent_runs`](super::recent_runs). It skips the trace,
/// so a live run's model and tokens are null, as they are until its step ends. Another runner's
/// live run shows only while it is in `runners`, when given, and its lease holds.
pub fn live_runs(db: &Connection, runners: Option<&[String]>) -> rusqlite::Result<Value> {
    // No run started after this time, so only the live runs pass the `since` filter.
    const NONE_SINCE: &str = "9999-12-31T00:00:00Z";
    let mut runs = rows(
        db,
        "SELECT runs.id AS run, runs.task, tasks.key, runs.step, runs.agent, runs.started,
           runs.ended, runs.ended_as AS end, NULL AS outcome, NULL AS model, NULL AS tokens,
           NULL AS usage
         FROM runs JOIN tasks ON tasks.id = runs.task WHERE runs.ended IS NULL
         ORDER BY runs.id DESC",
        [],
    )?;
    let runs = runs.as_array_mut().expect("rows are an array");
    runs.extend(crate::runners::remote_runs(db, Some(NONE_SINCE), runners)?);
    runs.sort_by(|a, b| {
        let started = |run: &Value| run["started"].as_str().unwrap_or_default().to_owned();
        started(b).cmp(&started(a))
    });
    Ok(json!({ "runs": runs }))
}
