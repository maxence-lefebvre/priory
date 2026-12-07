//! The `--lane` forms of `priory move`, `hold` and `release`, which act on every waiting task of a
//! lane at once.

use crate::state::{self, Place, START_ORDER};
use priory_factory::factory::{Factory, Hold};
use rusqlite::{Connection, Transaction, TransactionBehavior};

/// The socket line of `priory hold --lane` and `priory release --lane`: `{"lane_act": {...}}`.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LaneLine {
    pub lane_act: LaneAct,
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LaneAct {
    /// `hold` or `release`.
    pub act: String,
    pub lane: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hold: Option<Hold>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected: Option<i64>,
}

/// The lane's tasks that match `filter`, in the order the queue starts them.
fn tasks_of(tx: &Transaction, lane: &str, filter: &str) -> rusqlite::Result<Vec<i64>> {
    tx.prepare(&format!(
        "SELECT id FROM tasks WHERE lane = ?1 AND {filter} ORDER BY {START_ORDER}"
    ))?
    .query_map([lane], |row| row.get(0))?
    .collect()
}

/// Whether the task in scope is held by `priory hold --lane` alone: it has an open hold row, and
/// each one is in `lane_holds`.
const LANE_HELD: &str = "EXISTS (SELECT 1 FROM holds JOIN lane_holds ON lane_holds.hold = holds.id
    WHERE holds.task = tasks.id AND holds.released IS NULL)
  AND NOT EXISTS (SELECT 1 FROM holds WHERE holds.task = tasks.id AND holds.released IS NULL
    AND holds.id NOT IN (SELECT hold FROM lane_holds))";

/// Holds every queued or ready task of the lane, or releases every task that a lane hold alone
/// holds, in one transaction: a refusal of one task applies to none. A task held another way,
/// such as until a pull request merges, stays held.
pub(crate) fn apply(
    db: &mut Connection,
    line: &LaneAct,
    factory: &Factory,
) -> rusqlite::Result<Result<String, String>> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if let Err(stale) = state::expect_revision(&tx, line.expected) {
        return Ok(Err(stale));
    }
    let lane = &line.lane;
    let tasks = match (line.act.as_str(), &line.hold) {
        ("hold", Some(_)) => tasks_of(&tx, lane, "state IN ('queued', 'ready')")?,
        ("release", None) => tasks_of(&tx, lane, &format!("state = 'held' AND {LANE_HELD}"))?,
        _ => {
            return Ok(Err(format!(
                "a lane takes hold with a reason, or release, not {}",
                line.act
            )));
        }
    };
    if tasks.is_empty() {
        return Ok(Err(match line.hold {
            Some(_) => format!("lane {lane} has no queued task"),
            None => format!("lane {lane} has no task held by priory hold --lane"),
        }));
    }
    for task in &tasks {
        let done = match &line.hold {
            Some(hold) => crate::hold::hold(&tx, *task, hold, factory)?,
            None => crate::hold::release_task(&tx, *task)?,
        };
        if let Err(refused) = done {
            return Ok(Err(refused));
        }
        if line.hold.is_some() {
            // `hold` closed the task's earlier rows, so its open rows are the ones it just wrote.
            tx.execute(
                "INSERT INTO lane_holds (hold, lane)
                 SELECT id, ?2 FROM holds WHERE task = ?1 AND released IS NULL",
                rusqlite::params![task, lane],
            )?;
        }
    }
    tx.commit()?;
    let verb = if line.hold.is_some() {
        "held"
    } else {
        "released"
    };
    Ok(Ok(format!("{} of lane {lane}: {verb}", listed(&tasks))))
}

/// Moves every queued or ready task of the lane to `band`, or to the top of its band, keeping
/// their order, in one transaction.
pub fn move_lane(
    db: &mut Connection,
    lane: &str,
    band: Option<&str>,
    top: bool,
    expected: Option<i64>,
) -> Result<String, String> {
    let error = |error: rusqlite::Error| error.to_string();
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(error)?;
    state::expect_revision(&tx, expected)?;
    let mut tasks = tasks_of(&tx, lane, "state IN ('queued', 'ready')").map_err(error)?;
    if tasks.is_empty() {
        return Err(format!("lane {lane} has no queued task"));
    }
    if top {
        // Each move to the top goes above the last, so the last task moves first.
        tasks.reverse();
    }
    for task in &tasks {
        state::moved(&tx, *task, band, top.then_some(Place::Top))?;
    }
    if top {
        tasks.reverse();
    }
    tx.commit().map_err(error)?;
    Ok(format!("{} of lane {lane}: moved", listed(&tasks)))
}

fn listed(tasks: &[i64]) -> String {
    let ids: Vec<_> = tasks.iter().map(i64::to_string).collect();
    match ids.len() {
        1 => format!("task {}", ids[0]),
        _ => format!("tasks {}", ids.join(", ")),
    }
}
