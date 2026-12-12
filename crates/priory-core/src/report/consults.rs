//! `priory report consults`: per investigator, how many consults ended, the share it could not
//! answer, how long a consult took and what it cost; then how many consults each step asked.

use rusqlite::Connection;
use serde_json::{Value, json};

/// One investigator, over the consults that ended in the window. Every count but `reused`, the time
/// and the cost cover fresh consults only, the ones an investigator's run answered.
pub struct Row {
    pub investigator: String,
    /// Fresh consults that ended, whatever their outcome.
    pub consults: i64,
    /// Of those, the ones that ended with a report.
    pub reported: i64,
    /// Of those, the ones the investigator could not answer, a wait for a sign-in included.
    pub unknown: i64,
    /// Of those, the ones that got no answer: `deadline`, `cap`, `failed` or `withdrawn`.
    pub no_report: i64,
    /// The mean seconds from the question to the consult's end.
    pub seconds: f64,
    /// The summed cost in dollars, a consult with no priced tokens counted as 0.
    pub cost: f64,
    /// Consults that got a fresh report asked again within the hour, with no run.
    pub reused: i64,
}

/// The rows of the consults that ended since `start`, one per investigator.
pub fn consults(db: &Connection, start: &str) -> Result<Vec<Row>, String> {
    let mut statement = db
        .prepare(
            "SELECT investigator, count(*) - count(source), sum(source IS NULL AND outcome = 'reported'),
               sum(source IS NULL AND outcome = 'unknown'),
               sum(source IS NULL AND outcome NOT IN ('reported', 'unknown')),
               coalesce(avg(CASE WHEN source IS NULL
                 THEN (julianday(reported) - julianday(asked)) * 86400 END), 0),
               total(CASE WHEN source IS NULL THEN cost END), count(source)
             FROM consults LEFT JOIN consult_reuses ON consult_reuses.consult = consults.id
             WHERE outcome IS NOT NULL AND reported >= ?1
             GROUP BY investigator ORDER BY investigator",
        )
        .map_err(|error| error.to_string())?;
    statement
        .query_map([start], |row| {
            Ok(Row {
                investigator: row.get(0)?,
                consults: row.get(1)?,
                reported: row.get(2)?,
                unknown: row.get(3)?,
                no_report: row.get(4)?,
                seconds: row.get(5)?,
                cost: row.get(6)?,
                reused: row.get(7)?,
            })
        })
        .and_then(Iterator::collect)
        .map_err(|error| error.to_string())
}

/// One workflow step's consults that ended in the window, or a person's when both are none.
pub struct Step {
    pub workflow: Option<String>,
    pub step: Option<String>,
    pub consults: i64,
}

/// The consults that ended since `start`, counted per workflow step that asked.
pub fn steps(db: &Connection, start: &str) -> Result<Vec<Step>, String> {
    let mut statement = db
        .prepare(
            "SELECT tasks.workflow, consults.step, count(*)
             FROM consults LEFT JOIN tasks ON tasks.id = consults.task
             WHERE consults.outcome IS NOT NULL AND consults.reported >= ?1
             GROUP BY tasks.workflow, consults.step ORDER BY tasks.workflow, consults.step",
        )
        .map_err(|error| error.to_string())?;
    statement
        .query_map([start], |row| {
            Ok(Step {
                workflow: row.get(0)?,
                step: row.get(1)?,
                consults: row.get(2)?,
            })
        })
        .and_then(Iterator::collect)
        .map_err(|error| error.to_string())
}

/// The share of answered consults that were `unknown`, or none when none was answered.
fn unknown_share(row: &Row) -> Option<f64> {
    let answered = row.reported + row.unknown;
    (answered > 0).then(|| row.unknown as f64 / answered as f64)
}

pub fn json(since: &str, rows: &[Row], steps: &[Step]) -> Value {
    json!({
        "since": since,
        "rows": rows.iter().map(|row| json!({
            "investigator": row.investigator, "consults": row.consults,
            "reported": row.reported, "unknown": row.unknown,
            "unknown_share": unknown_share(row), "no_report": row.no_report,
            "seconds": row.seconds.round(), "cost_usd": (row.cost * 100.0).round() / 100.0,
            "reused": row.reused,
        })).collect::<Vec<_>>(),
        "steps": steps.iter().map(|step| json!({
            "workflow": step.workflow, "step": step.step, "consults": step.consults,
        })).collect::<Vec<_>>(),
    })
}

pub fn print(rows: &[Row], steps: &[Step]) {
    crate::state::emit(
        "investigator\tconsults\treported\tunknown\tshare\tno report\tseconds\tcost\treused",
    );
    for row in rows {
        crate::state::emit(&format!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\t${:.2}\t{}",
            row.investigator,
            row.consults,
            row.reported,
            row.unknown,
            unknown_share(row).map_or_else(|| "-".to_owned(), crate::judge::percent),
            row.no_report,
            row.seconds.round(),
            row.cost,
            row.reused
        ));
    }
    crate::state::emit("\nworkflow\tstep\tconsults");
    for step in steps {
        crate::state::emit(&format!(
            "{}\t{}\t{}",
            step.workflow.as_deref().unwrap_or("-"),
            step.step.as_deref().unwrap_or("-"),
            step.consults
        ));
    }
}
