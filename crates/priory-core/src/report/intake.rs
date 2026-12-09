//! `priory report intake`: per trigger, the events it matched, and how many of their requests a
//! `pre` script dropped, changed, or failed on.

use rusqlite::{Connection, params};
use serde_json::{Value, json};

/// One trigger, over the window's task requests and dropped requests.
pub struct Row {
    pub trigger: String,
    /// Events the trigger matched: one request or one drop each.
    pub matched: i64,
    /// Requests withheld, by an exit 1 or by `on_error = "drop"`.
    pub dropped: i64,
    /// Requests published with a field the script changed.
    pub changed: i64,
    /// Runs where the script failed, whether `on_error` passed or dropped the request.
    pub failed: i64,
}

/// The rows of the requests and drops logged since `start`, one per trigger.
pub fn intake(db: &Connection, start: &str) -> Result<Vec<Row>, String> {
    let mut statement = db
        .prepare(
            "SELECT json_extract(data, '$.trigger'), count(*),
               sum(type = ?2),
               sum(type = ?1 AND coalesce(json_array_length(data, '$.pre.changed'), 0) > 0),
               sum(CASE type WHEN ?1 THEN json_extract(data, '$.pre.failed')
                 ELSE json_extract(data, '$.failed') END IS NOT NULL)
             FROM inbox
             WHERE type IN (?1, ?2) AND json_extract(data, '$.trigger') IS NOT NULL
               AND julianday(time) >= julianday(?3)
             GROUP BY 1 ORDER BY 1",
        )
        .map_err(|error| error.to_string())?;
    statement
        .query_map(
            params![
                crate::route::TASK_REQUESTED,
                priory_intake::pre::DROPPED,
                start
            ],
            |row| {
                Ok(Row {
                    trigger: row.get(0)?,
                    matched: row.get(1)?,
                    dropped: row.get(2)?,
                    changed: row.get(3)?,
                    failed: row.get(4)?,
                })
            },
        )
        .and_then(Iterator::collect)
        .map_err(|error| error.to_string())
}

/// `part` of `whole`, or none when `whole` is 0.
fn share(part: i64, whole: i64) -> Option<f64> {
    (whole > 0).then(|| part as f64 / whole as f64)
}

pub fn json(since: &str, rows: &[Row]) -> Value {
    json!({
        "since": since,
        "rows": rows.iter().map(|row| json!({
            "trigger": row.trigger, "matched": row.matched,
            "dropped": row.dropped, "dropped_share": share(row.dropped, row.matched),
            "changed": row.changed, "changed_share": share(row.changed, row.matched),
            "failed": row.failed, "failed_share": share(row.failed, row.matched),
        })).collect::<Vec<_>>(),
    })
}

pub fn print(rows: &[Row]) {
    let shown = |part: i64, whole: i64| {
        share(part, whole).map_or_else(|| "-".to_owned(), crate::judge::percent)
    };
    crate::state::emit("trigger\tmatched\tdropped\tshare\tchanged\tshare\tfailed\tshare");
    for row in rows {
        crate::state::emit(&format!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
            row.trigger,
            row.matched,
            row.dropped,
            shown(row.dropped, row.matched),
            row.changed,
            shown(row.changed, row.matched),
            row.failed,
            shown(row.failed, row.matched),
        ));
    }
}
