//! The review limit and the rollout window: a lane's or a batch's new tasks wait to start while
//! `review_limit` of its pull requests wait for a person, and a batch's while it opened `[batch]
//! rollout` pull requests in the last day.

use priory_factory::factory::Factory;
use rusqlite::{Connection, ToSql};
use std::num::NonZeroU32;

/// The holds this module writes, each the start of a reason after `waits: `.
const HOLDS: [&str; 2] = ["review limit", "rollout window"];

/// The open pull requests of tasks whose agent works on none of them now, among the tasks `scope`
/// selects with `?1`.
fn waiting(db: &Connection, scope: &str, value: &dyn ToSql) -> rusqlite::Result<u32> {
    db.query_row(
        &format!(
            "SELECT count(DISTINCT pull_requests.resource) FROM pull_requests
             JOIN tasks ON tasks.id = pull_requests.task
             WHERE pull_requests.state = 'open'
             AND tasks.state NOT IN ('queued', 'ready', 'running', 'failed', 'dropped')
             AND {scope}"
        ),
        [value],
        |row| row.get(0),
    )
}

/// The pull requests the tasks of `batch` opened in the last day, whatever their state now.
fn opened_today(db: &Connection, batch: i64) -> rusqlite::Result<u32> {
    db.query_row(
        "SELECT count(DISTINCT pull_requests.resource) FROM pull_requests
         JOIN tasks ON tasks.id = pull_requests.task
         WHERE tasks.batch = ?1
         AND pull_requests.created > strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-1 day')",
        [batch],
        |row| row.get(0),
    )
}

/// Why the review limit or the rollout window holds a task of `lane`, `batch` and `band` whose
/// first run has not started, if one does: its batch counts first, then its lane. A task of the
/// factory's first band never waits.
pub(crate) fn waits(
    db: &Connection,
    factory: &Factory,
    (lane, batch, band): (Option<&str>, Option<i64>, Option<&str>),
) -> rusqlite::Result<Option<String>> {
    // An incident fix does not wait for unrelated reviews.
    if band.is_some() && band == factory.bands().first().copied() {
        return Ok(None);
    }
    let queue = factory.review_limit();
    if let Some(batch) = batch {
        if let Some(limit) = queue {
            let count = waiting(db, "tasks.batch = ?1", &batch)?;
            if count >= limit.get() {
                return Ok(Some(review(&format!("batch {batch} has"), count, limit)));
            }
        }
        if let Some(window) = factory.batch().and_then(|batch| batch.rollout) {
            let count = opened_today(db, batch)?;
            if count >= window.get() {
                return Ok(Some(rollout(batch, count, window)));
            }
        }
    }
    let own = lane.and_then(|lane| factory.lanes().lane.get(lane)?.review_limit);
    let Some(limit) = own.or(queue) else {
        return Ok(None);
    };
    let count = waiting(db, "tasks.lane IS ?1", &lane)?;
    if count < limit.get() {
        return Ok(None);
    }
    let scope = match lane {
        Some(lane) => format!("lane {lane} has"),
        None => "the tasks with no lane have".to_owned(),
    };
    Ok(Some(review(&scope, count, limit)))
}

fn pull_requests(count: u32) -> &'static str {
    if count == 1 {
        "pull request"
    } else {
        "pull requests"
    }
}

fn review(scope: &str, count: u32, limit: NonZeroU32) -> String {
    let requests = pull_requests(count);
    format!(
        "waits: {}: {scope} {count} {requests} waiting for a person, at the limit of {limit}",
        HOLDS[0]
    )
}

fn rollout(batch: i64, count: u32, window: NonZeroU32) -> String {
    let requests = pull_requests(count);
    format!(
        "waits: {}: batch {batch} opened {count} {requests} in the last day, at the window of {window}",
        HOLDS[1]
    )
}

/// The desk's lines for each lane and batch whose review limit or rollout window holds a queued
/// task now.
pub fn desk_lines(db: &Connection) -> rusqlite::Result<Vec<String>> {
    let mut lines = Vec::new();
    let mut statement = db.prepare(
        "SELECT DISTINCT substr(reason, length(?1) + 1) FROM tasks
         WHERE state IN ('queued', 'ready') AND substr(reason, 1, length(?1)) = ?1
         ORDER BY 1",
    )?;
    for hold in HOLDS {
        let prefix = format!("waits: {hold}: ");
        for scope in statement.query_map([&prefix], |row| row.get::<_, String>(0))? {
            lines.push(format!("{hold} reached: {}; its new runs wait", scope?));
        }
    }
    Ok(lines)
}
