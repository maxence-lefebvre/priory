//! The review limit and the rollout window: a lane's or a batch's new tasks wait to start while
//! `review_limit` of its pull requests wait for a person, and a batch's while it opened `[batch]
//! rollout` pull requests in the last day.

use jiff::{SignedDuration, Timestamp};
use priory_factory::factory::Factory;
use rusqlite::{Connection, ToSql, Transaction, TransactionBehavior, params};
use std::collections::BTreeMap;
use std::num::NonZeroU32;

/// The holds this module writes, each the start of a reason after `waits: `.
const HOLDS: [&str; 2] = ["review limit", "rollout window"];

/// The open pull requests of tasks whose agent works on none of them now.
const WAITING: &str = "FROM pull_requests JOIN tasks ON tasks.id = pull_requests.task
     WHERE pull_requests.state = 'open'
     AND tasks.state NOT IN ('queued', 'ready', 'running', 'failed', 'dropped')";

/// The `WAITING` pull requests among the tasks `scope` selects with `?1`.
fn waiting(db: &Connection, scope: &str, value: &dyn ToSql) -> rusqlite::Result<u32> {
    db.query_row(
        &format!("SELECT count(DISTINCT pull_requests.resource) {WAITING} AND {scope}"),
        [value],
        |row| row.get(0),
    )
}

/// The review limit of `lane`: its own in `lanes.toml`, else the queue's.
fn lane_limit(factory: &Factory, lane: Option<&str>) -> Option<NonZeroU32> {
    lane.and_then(|lane| factory.lanes().lane.get(lane)?.review_limit)
        .or(factory.review_limit())
}

/// How a reason and the desk name `lane`.
fn lane_scope(lane: Option<&str>) -> String {
    match lane {
        Some(lane) => format!("lane {lane}"),
        None => "the tasks with no lane".to_owned(),
    }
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
    if let Some(batch) = batch
        && let Some(reason) = batch_waits(db, factory, batch)?
    {
        return Ok(Some(reason));
    }
    let Some(limit) = lane_limit(factory, lane) else {
        return Ok(None);
    };
    let count = waiting(db, "tasks.lane IS ?1", &lane)?;
    if count < limit.get() {
        return Ok(None);
    }
    let verb = if lane.is_some() { "has" } else { "have" };
    Ok(Some(review(
        &format!("{} {verb}", lane_scope(lane)),
        count,
        limit,
    )))
}

/// Why the review limit or the rollout window holds the new tasks of `batch`, if one does.
pub(crate) fn batch_waits(
    db: &Connection,
    factory: &Factory,
    batch: i64,
) -> rusqlite::Result<Option<String>> {
    if let Some(limit) = factory.review_limit() {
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
    Ok(None)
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

/// Where a lane's or a batch's count stands at its review limit: the lane or the batch it names.
type Scopes = BTreeMap<String, (Option<String>, Option<i64>)>;

/// Whether the factory sets any review limit, on the queue or on a lane.
fn limited(factory: &Factory) -> bool {
    factory.review_limit().is_some()
        || factory
            .lanes()
            .lane
            .values()
            .any(|lane| lane.review_limit.is_some())
}

/// Each lane and batch whose count is at its review limit now, by how the desk names it.
fn at_limit(db: &Connection, factory: &Factory) -> rusqlite::Result<Scopes> {
    let mut at = Scopes::new();
    if !limited(factory) {
        return Ok(at);
    }
    if let Some(limit) = factory.review_limit() {
        let mut batches = db.prepare(&format!(
            "SELECT tasks.batch, count(DISTINCT pull_requests.resource) {WAITING}
             AND tasks.batch IS NOT NULL GROUP BY 1"
        ))?;
        for row in
            batches.query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, u32>(1)?)))?
        {
            let (batch, count) = row?;
            if count >= limit.get() {
                at.insert(format!("batch {batch}"), (None, Some(batch)));
            }
        }
    }
    let mut lanes = db.prepare(&format!(
        "SELECT tasks.lane, count(DISTINCT pull_requests.resource) {WAITING} GROUP BY 1"
    ))?;
    for row in lanes.query_map([], |row| {
        Ok((row.get::<_, Option<String>>(0)?, row.get::<_, u32>(1)?))
    })? {
        let (lane, count) = row?;
        if lane_limit(factory, lane.as_deref()).is_some_and(|limit| count >= limit.get()) {
            at.insert(lane_scope(lane.as_deref()), (lane, None));
        }
    }
    Ok(at)
}

/// An open record: its id, its scope and whether the desk shows it yet.
struct Open {
    id: i64,
    scope: String,
    reached: String,
    noticed: bool,
}

/// Records at `now` each lane and batch that reached its review limit or dropped below it, and
/// marks noticed each one that stayed at it for `[queue] review_limit_notice`: the desk shows it
/// once. It writes only a change, in a write transaction it takes only then, so a factory without
/// a limit, or whose counts stay put, competes with no other writer.
pub(crate) fn record(db: &Connection, factory: &Factory, now: Timestamp) -> rusqlite::Result<()> {
    let open: Vec<Open> = db
        .prepare("SELECT id, scope, reached, noticed IS NOT NULL FROM review_limits WHERE dropped IS NULL")?
        .query_map([], |row| {
            Ok(Open { id: row.get(0)?, scope: row.get(1)?, reached: row.get(2)?, noticed: row.get(3)? })
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut at = at_limit(db, factory)?;
    let format = |at: Timestamp| at.strftime("%Y-%m-%dT%H:%M:%SZ").to_string();
    let notice =
        SignedDuration::try_from(factory.review_limit_notice()).unwrap_or(SignedDuration::MAX);
    let due = now
        .checked_sub(notice)
        .map_or_else(|_| String::new(), format);
    let (held, dropped): (Vec<Open>, Vec<Open>) = open
        .into_iter()
        .partition(|open| at.remove(&open.scope).is_some());
    let noticed: Vec<&Open> = held
        .iter()
        .filter(|open| !open.noticed && open.reached <= due)
        .collect();
    if dropped.is_empty() && at.is_empty() && noticed.is_empty() {
        return Ok(());
    }
    let now = format(now);
    let tx = Transaction::new_unchecked(db, TransactionBehavior::Immediate)?;
    for open in &dropped {
        tx.execute(
            "UPDATE review_limits SET dropped = ?1 WHERE id = ?2",
            params![now, open.id],
        )?;
    }
    for open in noticed {
        tx.execute(
            "UPDATE review_limits SET noticed = ?1 WHERE id = ?2",
            params![now, open.id],
        )?;
    }
    for (scope, (lane, batch)) in at {
        tx.execute(
            "INSERT INTO review_limits (scope, lane, batch, reached) VALUES (?1, ?2, ?3, ?4)",
            params![scope, lane, batch, now],
        )?;
    }
    tx.commit()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    const REACHED: &str = "2026-12-01T10:00:00Z";

    fn at(hours: i64) -> Timestamp {
        REACHED.parse::<Timestamp>().unwrap() + SignedDuration::from_hours(hours)
    }

    /// A factory whose `factory.toml` holds `settings` after its name.
    fn factory(name: &str, settings: &str) -> Factory {
        let dir = std::env::temp_dir().join(format!("priory-review-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("factory.toml"),
            format!("name = \"demo\"\n{settings}"),
        )
        .unwrap();
        priory_factory::factory::load(&dir).0
    }

    /// Task 1 of lane core/x and batch 9, done with pull request 7 open.
    fn waiting_review() -> Connection {
        let db = crate::state::memory();
        db.execute_batch(
            "INSERT INTO tasks (id, key, workflow, step, state, trigger, source, lane, batch)
               VALUES (1, 'cli:a', 'build', 'code', 'done', 'cli', 'a', 'core/x', 9);
             INSERT INTO pull_requests (task, resource, branch, base)
               VALUES (1, 'github:owner/repo#7', 'priory/1', 'main');",
        )
        .unwrap();
        db
    }

    fn reviews(db: &Connection, now: Timestamp) -> Vec<Value> {
        let home = std::env::temp_dir().join(format!("priory-review-desk-{}", std::process::id()));
        let desk = crate::listing::desk(db, &home, true, now).unwrap();
        desk["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|item| item["kind"] == "review")
            .cloned()
            .collect()
    }

    /// Whose limit each item names: its text up to `stayed`.
    fn scopes(items: &[Value]) -> Vec<&str> {
        items
            .iter()
            .map(|item| {
                item["what"]
                    .as_str()
                    .unwrap()
                    .split(" stayed")
                    .next()
                    .unwrap()
            })
            .collect()
    }

    #[test]
    fn a_lane_and_a_batch_held_at_their_limit_show_one_notice_each_after_the_duration() {
        let db = waiting_review();
        let factory = factory("held", "\n[queue]\nreview_limit = 1\n");

        record(&db, &factory, at(0)).unwrap();
        let open: Vec<(String, String)> = db
            .prepare("SELECT scope, reached FROM review_limits WHERE dropped IS NULL ORDER BY 1")
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(
            open,
            [
                ("batch 9".into(), REACHED.into()),
                ("lane core/x".into(), REACHED.into())
            ]
        );
        record(&db, &factory, at(23)).unwrap();
        assert!(reviews(&db, at(23)).is_empty(), "no notice before a day");

        record(&db, &factory, at(24)).unwrap();
        let revision = crate::state::revision(&db).unwrap();
        for hour in 25..75 {
            record(&db, &factory, at(hour)).unwrap();
        }

        assert_eq!(
            crate::state::revision(&db).unwrap(),
            revision,
            "ticks change nothing"
        );
        let items = reviews(&db, at(75));
        assert_eq!(scopes(&items), ["batch 9", "lane core/x"]);
        assert_eq!(items[1]["priority"], "warning");
        assert_eq!(
            items[0]["what"],
            "batch 9 stayed at its review limit since 2026-12-01T10:00:00Z: its pull requests \
             wait for a person",
            "a finished batch starts no new task"
        );
        assert_eq!(
            items[1]["what"],
            "lane core/x stayed at its review limit since 2026-12-01T10:00:00Z: its pull requests \
             wait for a person and its new tasks wait to start"
        );
    }

    #[test]
    fn a_merge_clears_the_notice_and_a_new_reach_counts_from_its_own_time() {
        let db = waiting_review();
        let factory = factory(
            "cleared",
            "\n[queue]\nreview_limit = 1\nreview_limit_notice = \"2h\"\n",
        );
        record(&db, &factory, at(0)).unwrap();
        record(&db, &factory, at(2)).unwrap();
        assert_eq!(reviews(&db, at(2)).len(), 2);

        db.execute("UPDATE pull_requests SET state = 'merged'", [])
            .unwrap();
        record(&db, &factory, at(3)).unwrap();

        assert!(reviews(&db, at(3)).is_empty());
        db.execute("UPDATE pull_requests SET state = 'open'", [])
            .unwrap();
        record(&db, &factory, at(4)).unwrap();
        assert!(
            reviews(&db, at(5)).is_empty(),
            "the new reach is an hour old"
        );
        record(&db, &factory, at(6)).unwrap();
        assert_eq!(reviews(&db, at(6)).len(), 2);
    }

    #[test]
    fn a_lanes_own_limit_counts_alone() {
        let db = waiting_review();
        let own = factory("own", "");
        std::fs::write(
            own.dir.join("lanes.toml"),
            "[lane.\"core/x\"]\nreview_limit = 1\n",
        )
        .unwrap();
        let own = priory_factory::factory::load(&own.dir).0;

        record(&db, &own, at(0)).unwrap();
        record(&db, &own, at(24)).unwrap();

        assert_eq!(scopes(&reviews(&db, at(24))), ["lane core/x"]);
    }

    #[test]
    fn the_tasks_with_no_lane_read_as_many_on_the_desk_and_its_next_card() {
        let db = waiting_review();
        db.execute("UPDATE tasks SET lane = NULL, batch = NULL", [])
            .unwrap();
        let factory = factory("no-lane", "\n[queue]\nreview_limit = 1\n");
        record(&db, &factory, at(0)).unwrap();

        record(&db, &factory, at(24)).unwrap();

        let items = reviews(&db, at(24));
        assert_eq!(
            items[0]["what"],
            "the tasks with no lane stayed at their review limit since 2026-12-01T10:00:00Z: \
             their pull requests wait for a person and their new tasks wait to start"
        );
        let home = std::env::temp_dir().join(format!("priory-review-next-{}", std::process::id()));
        let desk = crate::listing::desk(&db, &home, true, at(24)).unwrap();
        assert_eq!(
            desk["next"]["title"],
            "the tasks with no lane stay at their review limit"
        );
    }

    #[test]
    fn a_tick_that_changes_nothing_takes_no_write_lock() {
        let dir = std::env::temp_dir().join(format!("priory-review-lock-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("priory.db");
        let _ = std::fs::remove_file(&path);
        let db = crate::state::open_at(&path).unwrap();
        db.execute_batch(
            "INSERT INTO tasks (id, key, workflow, step, state, trigger, source, lane)
               VALUES (1, 'cli:a', 'build', 'code', 'done', 'cli', 'a', 'core/x');
             INSERT INTO pull_requests (task, resource, branch, base)
               VALUES (1, 'github:owner/repo#7', 'priory/1', 'main');",
        )
        .unwrap();
        let limited = factory("lock", "\n[queue]\nreview_limit = 1\n");
        record(&db, &limited, at(0)).unwrap();
        let writer = crate::state::open_at(&path).unwrap();
        writer.execute_batch("BEGIN IMMEDIATE").unwrap();
        db.busy_timeout(std::time::Duration::ZERO).unwrap();

        let unchanged = record(&db, &limited, at(1));
        let unlimited = record(&db, &factory("lock-none", ""), at(1));

        assert!(unchanged.is_ok(), "{unchanged:?}");
        assert!(unlimited.is_err(), "a dropped limit closes the open record");
        writer.execute_batch("ROLLBACK").unwrap();
        db.execute("UPDATE review_limits SET dropped = 'x'", [])
            .unwrap();
        writer.execute_batch("BEGIN IMMEDIATE").unwrap();
        let none = record(&db, &factory("lock-none", ""), at(2));
        assert!(none.is_ok(), "{none:?}");
        writer.execute_batch("ROLLBACK").unwrap();
    }
}
