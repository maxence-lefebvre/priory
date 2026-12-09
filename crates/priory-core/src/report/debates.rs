//! `priory report debates`: per workflow step, the debates that ended, how many agreed at the
//! opening, converged in a later round or went to a person, and what they cost.

use priory_factory::factory::Price;
use rusqlite::Connection;
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// One workflow step's debates that ended in the window.
#[derive(Default)]
pub struct Row {
    pub workflow: String,
    pub step: String,
    pub debates: i64,
    /// Both openings named the same verdict, and the daemon took it.
    pub opening: i64,
    /// The agents agreed after one round or more.
    pub later: i64,
    /// The debate went to a person: the agents never agreed, or their agreement was refused.
    pub person: i64,
    /// The sum of the debates' turns, each priced at its own model.
    pub cost_usd: f64,
}

/// The rows of the debates that ended at or after `start`, by workflow and step.
pub fn debates(
    db: &Connection,
    prices: &BTreeMap<String, Price>,
    start: &str,
) -> Result<Vec<Row>, String> {
    let ended = db
        .prepare(
            "SELECT debates.id, tasks.workflow, debates.step, debates.ended_as,
               coalesce((SELECT max(round) FROM positions WHERE positions.debate = debates.id), 0)
             FROM debates JOIN tasks ON tasks.id = debates.task
             WHERE debates.ended IS NOT NULL AND debates.ended >= ?1
             ORDER BY tasks.workflow, debates.step, debates.id",
        )
        .and_then(|mut statement| {
            statement
                .query_map([start], |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, Option<String>>(3)?,
                        row.get::<_, i64>(4)?,
                    ))
                })?
                .collect::<Result<Vec<_>, _>>()
        })
        .map_err(|error| error.to_string())?;
    let mut rows: Vec<Row> = Vec::new();
    for (debate, workflow, step, ended_as, rounds) in ended {
        if rows
            .last()
            .is_none_or(|row| row.workflow != workflow || row.step != step)
        {
            rows.push(Row {
                workflow,
                step,
                ..Row::default()
            });
        }
        let row = rows.last_mut().expect("pushed above");
        row.debates += 1;
        match (ended_as.as_deref(), rounds) {
            (Some("agreed"), 0) => row.opening += 1,
            (Some("agreed"), _) => row.later += 1,
            _ => row.person += 1,
        }
        row.cost_usd +=
            crate::debate::cost(db, prices, debate).map_err(|error| error.to_string())?;
    }
    Ok(rows)
}

/// `part` of `whole`, or none when `whole` is 0.
fn share(part: i64, whole: i64) -> Option<f64> {
    (whole > 0).then(|| part as f64 / whole as f64)
}

pub fn json(since: &str, rows: &[Row]) -> Value {
    json!({
        "since": since,
        "rows": rows.iter().map(|row| json!({
            "workflow": row.workflow, "step": row.step, "debates": row.debates,
            "opening": row.opening, "opening_share": share(row.opening, row.debates),
            "later": row.later, "later_share": share(row.later, row.debates),
            "person": row.person, "person_share": share(row.person, row.debates),
            "cost_usd": row.cost_usd,
        })).collect::<Vec<_>>(),
    })
}

pub fn print(rows: &[Row]) {
    let shown = |part: i64, whole: i64| {
        share(part, whole).map_or_else(|| "-".to_owned(), crate::judge::percent)
    };
    crate::state::emit(
        "workflow\tstep\tdebates\topening\tshare\tlater\tshare\tperson\tshare\tcost",
    );
    for row in rows {
        crate::state::emit(&format!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t${:.2}",
            row.workflow,
            row.step,
            row.debates,
            row.opening,
            shown(row.opening, row.debates),
            row.later,
            shown(row.later, row.debates),
            row.person,
            shown(row.person, row.debates),
            row.cost_usd
        ));
    }
}
