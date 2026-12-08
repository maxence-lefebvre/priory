//! `priory report asks`: per trigger and `auto_answer` level, how often a person overturned an auto
//! answer, and how often they answered an audit sample otherwise than its recommendation.

use rusqlite::Connection;
use serde_json::{Value, json};

/// One trigger at one level, over the window's answered asks.
pub struct Row {
    pub trigger: String,
    pub level: String,
    /// Asks answered by `auto`.
    pub auto_answered: i64,
    /// Of those, the ones a person overturned.
    pub overturned: i64,
    /// Audit samples a person answered.
    pub audited: i64,
    /// Of those, the ones a person answered otherwise than the recommendation.
    pub disagreed: i64,
}

/// The rows of the asks answered since `start`, by `auto` or as an audit sample.
pub fn asks(db: &Connection, start: &str) -> Result<Vec<Row>, String> {
    let mut statement = db
        .prepare(
            "WITH overturned AS (
               SELECT DISTINCT CAST(json_extract(event, '$.data.ask') AS INTEGER) AS ask
               FROM trace WHERE type = 'factory.ask.overturned')
             SELECT coalesce(tasks.trigger, '-'), coalesce(tasks.auto_answer, '-'),
               sum(asks.answered_by = 'auto'),
               sum(asks.answered_by = 'auto' AND asks.id IN (SELECT ask FROM overturned)),
               sum(audits.ask IS NOT NULL),
               sum(audits.ask IS NOT NULL AND asks.answer IS NOT asks.recommendation
                 AND asks.answer NOT LIKE asks.recommendation || ':%')
             FROM asks JOIN tasks ON tasks.id = asks.task
             LEFT JOIN audits ON audits.ask = asks.id
             WHERE asks.answer IS NOT NULL AND asks.answered >= ?1
               AND (asks.answered_by = 'auto' OR audits.ask IS NOT NULL)
             GROUP BY 1, 2 ORDER BY 1, 2",
        )
        .map_err(|error| error.to_string())?;
    statement
        .query_map([start], |row| {
            Ok(Row {
                trigger: row.get(0)?,
                level: row.get(1)?,
                auto_answered: row.get(2)?,
                overturned: row.get(3)?,
                audited: row.get(4)?,
                disagreed: row.get(5)?,
            })
        })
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
            "trigger": row.trigger, "level": row.level,
            "auto_answered": row.auto_answered, "overturned": row.overturned,
            "overturned_share": share(row.overturned, row.auto_answered),
            "audited": row.audited, "disagreed": row.disagreed,
            "disagreed_share": share(row.disagreed, row.audited),
        })).collect::<Vec<_>>(),
    })
}

pub fn print(rows: &[Row]) {
    let shown = |share: Option<f64>| share.map_or_else(|| "-".to_owned(), crate::judge::percent);
    crate::state::emit(
        "trigger\tlevel\tauto-answered\toverturned\tshare\taudited\tdisagreed\tshare",
    );
    for row in rows {
        crate::state::emit(&format!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
            row.trigger,
            row.level,
            row.auto_answered,
            row.overturned,
            shown(share(row.overturned, row.auto_answered)),
            row.audited,
            row.disagreed,
            shown(share(row.disagreed, row.audited))
        ));
    }
}
