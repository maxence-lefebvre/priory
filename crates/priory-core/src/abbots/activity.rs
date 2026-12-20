//! An abbot's workers and wakes, as its panel lists them (docs/design/abbots.md#its-panel): each
//! with what the spend book says it cost, and each wake with the verdict its triage left.

use crate::spend::Book;
use jiff::{SignedDuration, Timestamp};
use priory_factory::abbots::LABEL;
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// How long an ended worker stays listed.
const ENDED_FOR: SignedDuration = SignedDuration::from_hours(24);

/// The most workers and the most wakes an abbot lists.
const SHOWN: usize = 10;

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
    ended: Option<String>,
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
    let mut statement = db.prepare(&format!(
        "SELECT id, key, workflow, state, trigger, coalesce(changed, entered), {},
           (SELECT min(started) FROM runs WHERE runs.task = tasks.id),
           (SELECT max(ended) FROM runs WHERE runs.task = tasks.id)
         FROM tasks WHERE json_extract(labels, ?1) = ?2",
        crate::listing::TITLE
    ))?;
    let rows = statement.query_map(params![format!("$.{LABEL}"), abbot], |row| {
        Ok(Row {
            id: row.get(0)?,
            key: row.get(1)?,
            workflow: row.get(2)?,
            state: row.get(3)?,
            trigger: row.get(4)?,
            changed: row.get(5)?,
            title: row.get(6)?,
            started: row.get(7)?,
            ended: row.get(8)?,
        })
    })?;
    let (mut workers, mut wakes): (Vec<Row>, Vec<Row>) = rows
        .collect::<rusqlite::Result<Vec<Row>>>()?
        .into_iter()
        .partition(|row| row.trigger == "cli");
    let ended = |row: &Row| matches!(row.state.as_str(), "done" | "failed" | "dropped");
    let since = (now - ENDED_FOR).to_string();
    workers.retain(|row| !ended(row) || row.changed >= since);
    workers.sort_by(|a, b| {
        ended(a)
            .cmp(&ended(b))
            .then_with(|| b.changed.cmp(&a.changed))
    });
    workers.truncate(SHOWN);
    let last_woke = wakes
        .iter()
        .filter(|row| row.state != "running")
        .filter_map(|row| row.ended.clone())
        .max();
    let at = |row: &Row| row.started.clone().unwrap_or_else(|| row.changed.clone());
    wakes.sort_by_key(|row| std::cmp::Reverse(at(row)));
    wakes.truncate(SHOWN);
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
                    "cost": cost(row.id),
                })
            })
            .collect(),
        last_woke,
    })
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
