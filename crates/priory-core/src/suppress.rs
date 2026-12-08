//! Suppression by a known cause: the desk folds the items a cause explains under that cause, so one
//! situation shows as one line (docs/design/desk-alerts.md#suppression-by-a-known-cause).

use rusqlite::Connection;
use serde_json::{Value, json};
use std::collections::HashSet;

/// The reason a queued task stores while the pause holds it, before its optional end and reason.
const PAUSED: &str = "waits: priory is paused";

/// The desk's `pause`: null unless a pause holds, else its `line`, its `until` and the `queue`
/// items it folds, which leave `items`. A task folds by its stored reason, never by the row's text.
pub(crate) fn pause(db: &Connection, items: &mut Vec<Value>) -> rusqlite::Result<Value> {
    let Some((line, until)) = crate::state::pause_banner(db)? else {
        return Ok(Value::Null);
    };
    let held = db
        .prepare(
            "SELECT id FROM tasks
             WHERE state IN ('queued', 'ready') AND substr(reason, 1, length(?1)) = ?1",
        )?
        .query_map([PAUSED], |row| row.get(0))?
        .collect::<rusqlite::Result<HashSet<i64>>>()?;
    let (folded, kept): (Vec<Value>, Vec<Value>) =
        std::mem::take(items).into_iter().partition(|item| {
            item["kind"] == "queue"
                && item["task"]
                    .as_i64()
                    .is_some_and(|task| held.contains(&task))
        });
    *items = kept;
    Ok(json!({ "line": line, "until": until, "folded": folded }))
}
