//! Edge rates: how many tasks took each way out of a workflow's steps, and how many of them a later
//! label judged wrong. `priory draw --since` prints them, and `priory improve evidence` reads them.

use rusqlite::{Connection, params};
use std::collections::BTreeMap;

/// The labels that judge a task's work wrong.
pub const WRONG: [&str; 7] = [
    "changes-requested",
    "closed-unmerged",
    "approval-rejected",
    "red-after-merge",
    "reverted",
    crate::label::MARKED_WRONG,
    crate::label::COMMENTED_WRONG,
];

/// The tasks that took one edge, and those of them judged wrong after they took it.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct Rate {
    pub tasks: u64,
    pub wrong: u64,
}

/// The SQL test that the `factory.step.labeled` record `labeled` judges wrong, and that no clear of
/// its label came after it.
pub(crate) fn standing(labeled: &str) -> String {
    let wrong = WRONG.map(|label| format!("'{label}'")).join(", ");
    format!(
        "{labeled}.type = 'factory.step.labeled'
         AND json_extract({labeled}.event, '$.data.label') IN ({wrong})
         AND NOT EXISTS (SELECT 1 FROM trace AS cleared WHERE cleared.type = 'factory.step.unlabeled'
           AND json_extract(cleared.event, '$.data.task') = json_extract({labeled}.event, '$.data.task')
           AND json_extract(cleared.event, '$.data.label') = json_extract({labeled}.event, '$.data.label')
           AND cleared.seq > {labeled}.seq)"
    )
}

/// Each edge of `workflow` that a step end since `start` took, by step and outcome.
pub fn rates(
    db: &Connection,
    workflow: &str,
    start: &str,
) -> rusqlite::Result<BTreeMap<(String, String), Rate>> {
    let sql = format!(
        "SELECT step, outcome, count(DISTINCT task), count(DISTINCT CASE WHEN wrong THEN task END)
         FROM (SELECT json_extract(ended.event, '$.data.step') AS step,
             json_extract(ended.event, '$.data.outcome') AS outcome,
             json_extract(ended.event, '$.data.task') AS task,
             EXISTS (SELECT 1 FROM trace AS labeled WHERE {}
               AND json_extract(labeled.event, '$.data.task') = json_extract(ended.event, '$.data.task')
               AND labeled.seq > ended.seq) AS wrong
           FROM trace AS ended WHERE ended.type = 'factory.step.ended'
           AND json_extract(ended.event, '$.data.workflow') = ?1
           AND julianday(ended.time) >= julianday(?2))
         GROUP BY step, outcome",
        standing("labeled")
    );
    db.prepare(&sql)?
        .query_map(params![workflow, start], |row| {
            Ok((
                (row.get(0)?, row.get(1)?),
                Rate {
                    tasks: row.get::<_, i64>(2)? as u64,
                    wrong: row.get::<_, i64>(3)? as u64,
                },
            ))
        })?
        .collect()
}

/// An edge's label suffix: `41 tasks, 12% wrong`, or `no task`.
pub fn label(rate: Option<&Rate>) -> String {
    match rate {
        None | Some(Rate { tasks: 0, .. }) => "no task".to_owned(),
        Some(rate) => {
            let share = 100.0 * rate.wrong as f64 / rate.tasks as f64;
            let noun = if rate.tasks == 1 { "task" } else { "tasks" };
            format!("{} {noun}, {share:.0}% wrong", rate.tasks)
        }
    }
}
