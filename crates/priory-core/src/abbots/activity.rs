//! An abbot's workers and wakes, as its panel lists them (DESIGN.md#abbot-panel): each
//! with what the spend book says it cost, and each wake with the verdict its triage left and
//! the report it wrote.

use crate::spend::Book;
use jiff::{SignedDuration, Timestamp};
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// How long an ended worker stays listed.
const ENDED_FOR: SignedDuration = SignedDuration::from_hours(24);

/// The most workers and the most wakes an abbot lists.
const SHOWN: usize = 10;

/// The states of a task that ended.
const ENDED: &str = "('done', 'failed', 'dropped')";

/// The tasks of the abbot `?1`. Only this exact path matches the index `tasks_by_abbot`.
const OF_ABBOT: &str = "json_extract(labels, '$.abbot') = ?1";

/// What an abbot's panel lists of its tasks: its workers, its wakes, and when its last wake ended.
pub(crate) struct Activity {
    pub workers: Vec<Value>,
    pub wakes: Vec<Value>,
    pub last_woke: Option<String>,
}

/// One task of the abbot, as the query reads it.
struct Row {
    id: i64,
    key: String,
    workflow: String,
    state: String,
    trigger: String,
    changed: String,
    title: Option<String>,
    started: Option<String>,
    report: bool,
}

/// The abbot `abbot`'s workers, running first then those ended in the last 24 hours, and its
/// wakes, newest first, at most 10 of each. `sources` names each trigger's source.
pub(crate) fn read(
    db: &Connection,
    book: &Book,
    abbot: &str,
    sources: &BTreeMap<String, String>,
    now: Timestamp,
) -> rusqlite::Result<Activity> {
    let since = (now - ENDED_FOR).to_string();
    let workers = rows(db, &workers(), params![abbot, since])?;
    let wakes = rows(db, WAKES, params![abbot])?;
    let last_woke = last_woke(db, abbot)?;
    let at = |row: &Row| row.started.clone().unwrap_or_else(|| row.changed.clone());
    let ids: Vec<i64> = workers.iter().chain(&wakes).map(|row| row.id).collect();
    let cost = crate::spend::spent_by_tasks(db, book, &ids)?;
    let cost = |id: i64| (cost.get(&id).copied().unwrap_or_default() * 10_000.0).round() / 10_000.0;
    let verdicts = verdicts(db, abbot, &wakes)?;
    let message = priory_factory::abbots::messages(abbot);
    Ok(Activity {
        workers: workers
            .iter()
            .map(|row| {
                json!({
                    "id": row.id,
                    "key": row.key,
                    "title": row.title,
                    "workflow": row.workflow,
                    "state": row.state,
                    "since": row.changed,
                    "cost": cost(row.id),
                })
            })
            .collect(),
        wakes: wakes
            .iter()
            .map(|row| {
                // A trigger the abbot does not own, such as one a person labelled, names no source.
                let source = match sources.get(&row.trigger) {
                    _ if row.trigger == message => Some("message"),
                    source => source.map(String::as_str),
                };
                json!({
                    "id": row.id,
                    "key": row.key,
                    "at": at(row),
                    "state": row.state,
                    "trigger": row.trigger,
                    "source": source,
                    "what": row.title,
                    "verdict": verdicts.get(&row.id),
                    "report": row.report.then_some(row.id),
                    "cost": cost(row.id),
                })
            })
            .collect(),
        last_woke,
    })
}

/// At most `SHOWN` tasks of the abbot `?1` that match `filter`, which ends with their order.
fn rows(
    db: &Connection,
    filter: &str,
    params: impl rusqlite::Params,
) -> rusqlite::Result<Vec<Row>> {
    let mut statement = db.prepare(&select(filter))?;
    let rows = statement.query_map(params, |row| {
        Ok(Row {
            id: row.get(0)?,
            key: row.get(1)?,
            workflow: row.get(2)?,
            state: row.get(3)?,
            trigger: row.get(4)?,
            changed: row.get(5)?,
            title: row.get(6)?,
            started: row.get(7)?,
            report: row.get(9)?,
        })
    })?;
    rows.collect()
}

/// The abbot's workers that run, or ended since `?2`, running first then newest first.
fn workers() -> String {
    format!(
        "trigger = 'cli' AND (state NOT IN {ENDED} OR coalesce(changed, entered) >= ?2)
         ORDER BY state IN {ENDED}, coalesce(changed, entered) DESC, id DESC"
    )
}

/// The abbot's wakes, newest first.
const WAKES: &str =
    "trigger <> 'cli' ORDER BY coalesce(started, coalesce(changed, entered)) DESC, id DESC";

/// The query `rows` runs with `filter`.
fn select(filter: &str) -> String {
    format!(
        "SELECT id, key, workflow, state, trigger, coalesce(changed, entered), {},
           (SELECT min(started) FROM runs WHERE runs.task = tasks.id) AS started,
           (SELECT max(ended) FROM runs WHERE runs.task = tasks.id),
           EXISTS (SELECT 1 FROM reports WHERE reports.task = tasks.id)
         FROM tasks WHERE {OF_ABBOT} AND {filter} LIMIT {SHOWN}",
        crate::listing::TITLE
    )
}

/// When the abbot's last wake ended, or none while a wake has not ended: it is awake or waits.
fn last_woke(db: &Connection, abbot: &str) -> rusqlite::Result<Option<String>> {
    db.query_row(
        &format!(
            "SELECT CASE WHEN EXISTS (SELECT 1 FROM tasks
                 WHERE {OF_ABBOT} AND trigger <> 'cli' AND state NOT IN {ENDED})
               THEN NULL
               ELSE (SELECT max(runs.ended) FROM tasks JOIN runs ON runs.task = tasks.id
                 WHERE {OF_ABBOT} AND trigger <> 'cli') END"
        ),
        [abbot],
        |row| row.get(0),
    )
}

/// The outcome each of `wakes` left in the abbot's journal with its triage entry.
fn verdicts(
    db: &Connection,
    abbot: &str,
    wakes: &[Row],
) -> rusqlite::Result<BTreeMap<i64, String>> {
    let ids = json!(wakes.iter().map(|row| row.id).collect::<Vec<_>>()).to_string();
    let mut statement = db.prepare(
        "SELECT json_extract(body, '$.wake'), json_extract(body, '$.outcome') FROM journal_entries
         WHERE trigger = ?1 AND kind = 'triage'
           AND json_extract(body, '$.wake') IN (SELECT value FROM json_each(?2))",
    )?;
    let rows = statement.query_map(
        params![priory_factory::abbots::journal(abbot), ids],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    rows.collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use priory_factory::factory::{Factory, Price};

    const NOW: &str = "2026-12-19T12:00:00Z";

    /// A book that prices `m1` at $1 per million input tokens.
    fn book() -> Book {
        let mut factory = Factory::default();
        let price = Price {
            input: 1.0,
            output: 1.0,
            cache_read: 0.0,
            cache_write: 0.0,
            cache_write_1h: None,
        };
        factory.prices.insert("m1".into(), price);
        Book::new(&factory)
    }

    /// Wake `id` of Lookout in `state`, with a run that started at `started` and ended at `ended`.
    fn wake(db: &Connection, id: i64, state: &str, started: &str, ended: Option<&str>) {
        db.execute(
            "INSERT INTO tasks (id, key, workflow, step, state, band, lane, lane_derived, trigger, source, entered, labels)
             VALUES (?1, 'k' || ?1, 'w', 's', ?2, 'now', 'me/lookout', 0, 'alerts', 's', ?3, '{\"abbot\":\"lookout\"}')",
            params![id, state, started],
        )
        .unwrap();
        db.execute(
            "INSERT INTO runs (task, step, tmux, session, started, ended) VALUES (?1, 's', 't' || ?1, 's' || ?1, ?2, ?3)",
            params![id, started, ended],
        )
        .unwrap();
    }

    #[test]
    fn a_panel_reads_the_ten_newest_of_5000_wakes_and_prices_them_by_index() {
        let db = crate::state::memory();
        db.execute_batch(&format!(
            "WITH RECURSIVE n (n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM n WHERE n < 5000)
             INSERT INTO tasks (id, key, workflow, step, state, band, lane, lane_derived, trigger, source, entered, labels)
               SELECT n, 'k' || n, 'w', 's', 'done', 'now', 'me/lookout', 0, 'alerts', 's',
                 strftime('%Y-%m-%dT%H:%M:%SZ', '2026-01-01', '+' || n || ' minutes'), '{{\"{LABEL}\":\"lookout\"}}' FROM n;
             INSERT INTO runs (task, step, tmux, session, started, ended)
               SELECT id, 's', 't' || id, 's' || id, entered, entered FROM tasks;
             WITH RECURSIVE n (n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM n WHERE n < 50000)
             INSERT INTO trace (id, type, time, event)
               SELECT 't' || n, 'factory.step.ended', '2026-01-01T00:00:00Z',
                 json_object('data', json_object('task', CAST(n % 5000 + 1 AS TEXT), 'decider', 'model',
                   'model', 'm1', 'tokens', json_object('input', 1000))) FROM n;",
            LABEL = priory_factory::abbots::LABEL,
        ))
        .unwrap();

        let activity = read(
            &db,
            &book(),
            "lookout",
            &BTreeMap::new(),
            NOW.parse().unwrap(),
        )
        .unwrap();

        let ids: Vec<Value> = activity
            .wakes
            .iter()
            .map(|wake| wake["id"].clone())
            .collect();
        let newest: Vec<Value> = (4991..=5000).rev().map(|id| json!(id)).collect();
        assert_eq!(ids, newest);
        // Each wake has 10 records of 1,000 input tokens at $1 per million.
        assert_eq!(activity.wakes[0]["cost"], json!(0.01));
        let plan = crate::state::query_plan(&db, &crate::spend::by_task());
        assert!(plan.contains("USING INDEX trace_by_task"), "{plan}");
        assert!(!plan.contains("SCAN trace"), "{plan}");
        for filter in [WAKES.to_owned(), workers()] {
            let plan = crate::state::query_plan(&db, &select(&filter));
            assert!(plan.contains("USING INDEX tasks_by_abbot"), "{plan}");
            assert!(!plan.contains("SCAN tasks"), "{plan}");
        }
    }

    #[test]
    fn an_abbot_with_a_wake_parked_on_an_ask_is_not_asleep_since_its_earlier_wake() {
        let db = crate::state::memory();
        wake(
            &db,
            1,
            "done",
            "2026-12-19T09:00:00Z",
            Some("2026-12-19T09:05:00Z"),
        );
        // Wake 2 ran a step, then parked on an ask: its run ended, the task did not.
        wake(
            &db,
            2,
            "blocked",
            "2026-12-19T10:00:00Z",
            Some("2026-12-19T10:02:00Z"),
        );
        let now = NOW.parse().unwrap();

        let read = || read(&db, &book(), "lookout", &BTreeMap::new(), now).unwrap();

        assert_eq!(read().last_woke, None);
        db.execute("UPDATE tasks SET state = 'done' WHERE id = 2", [])
            .unwrap();
        assert_eq!(read().last_woke.as_deref(), Some("2026-12-19T10:02:00Z"));
    }

    #[test]
    fn a_wake_names_the_report_of_its_own_task_and_a_wake_that_wrote_none_names_null() {
        let db = crate::state::memory();
        wake(
            &db,
            1,
            "done",
            "2026-12-19T07:00:00Z",
            Some("2026-12-19T07:02:00Z"),
        );
        wake(
            &db,
            2,
            "done",
            "2026-12-19T08:00:00Z",
            Some("2026-12-19T08:01:00Z"),
        );
        // Written at 08:00, during wake 2, but by wake 1's task: a report belongs to its task.
        db.execute(
            "INSERT INTO reports (task, revision, report, put) VALUES (1, 1, '{}', '2026-12-19T08:00:30Z')",
            [],
        )
        .unwrap();

        let activity = read(
            &db,
            &book(),
            "lookout",
            &BTreeMap::new(),
            NOW.parse().unwrap(),
        )
        .unwrap();

        let reports: Vec<(Value, Value)> = activity
            .wakes
            .iter()
            .map(|wake| (wake["id"].clone(), wake["report"].clone()))
            .collect();
        assert_eq!(reports, [(json!(2), Value::Null), (json!(1), json!(1))]);
    }
}
