//! What the reports list shows of each report without reading it: who wrote it, its series and
//! its pick and thread counts, kept in `report_heads` and `remote_report_heads`.

use priory_factory::factory::Factory;
use rusqlite::types::ValueRef;
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::{Map, Value, json};

/// Which reports a list shows: those of one series, of one abbot, or both. With `abbot`, a report
/// whose writer is unknown joins when its series is that of a trigger in `owned`, the triggers the
/// abbot owns now.
#[derive(Default)]
pub struct Filter {
    pub series: Option<String>,
    pub abbot: Option<String>,
    pub owned: Vec<String>,
}

/// Every report's head on any runner, with `number`, its task's number on its runner, and
/// `read_at`, when `me` first opened it.
pub(super) const HEADS: &str =
    "SELECT reports.task AS task, heads.date AS date, heads.greeting AS greeting,
       titles.headline AS headline, titles.line AS line,
       reports.put AS put, NULL AS runner, NULL AS key, heads.writer AS writer,
       heads.abbot AS abbot, heads.series AS series, heads.picks_open AS picks_open,
       heads.picks_total AS picks_total,
       coalesce(counts.open, heads.comments_open) AS comments_open, reports.task AS number,
       (SELECT read_at FROM report_reads AS reads WHERE reads.person = 'me'
         AND reads.runner = '' AND reads.task = reports.task) AS read_at
     FROM reports JOIN report_heads AS heads ON heads.task = reports.task
       LEFT JOIN report_titles AS titles ON titles.task = reports.task
       LEFT JOIN report_comment_counts AS counts ON counts.task = reports.task
     UNION ALL SELECT reports.runner || ':' || reports.task, heads.date, heads.greeting,
       titles.headline, titles.line,
       reports.put, reports.runner, reports.key, heads.writer, heads.abbot, heads.series,
       heads.picks_open, heads.picks_total, heads.comments_open, reports.task,
       (SELECT read_at FROM report_reads AS reads WHERE reads.person = 'me'
         AND reads.runner = reports.runner AND reads.task = reports.task
         AND reads.key IS reports.key)
     FROM remote_reports AS reports JOIN remote_report_heads AS heads
       ON heads.runner = reports.runner AND heads.task = reports.task
       LEFT JOIN remote_report_titles AS titles
         ON titles.runner = reports.runner AND titles.task = reports.task";

/// Every report's head of [`HEADS`] with `began`, when its run began, or null when nothing says:
/// its task's request here, else its first generation's `created`, since a revive starts `created`
/// again, else the task's `created`; another runner's claim's request. A report revised later
/// keeps its run's start.
pub(super) const SHELF: &str = "SELECT heads.*, CASE WHEN heads.runner IS NULL THEN coalesce(
       (SELECT inbox.time FROM tasks JOIN inbox ON inbox.id = tasks.source
        WHERE tasks.id = heads.number),
       (SELECT min(created) FROM task_ends WHERE task_ends.task = heads.number),
       (SELECT created FROM tasks WHERE tasks.id = heads.number))
     ELSE (SELECT inbox.time FROM claims JOIN inbox ON inbox.id = claims.request
       WHERE claims.key = heads.key AND claims.runner = heads.runner) END AS began
     FROM (HEADS_SQL) AS heads";

/// The order of a series' reports, oldest first: by date, then by when each run began, then by
/// when each was written, a report of this machine after another runner's of the same instant.
const SHELF_ORDER: &str = "date, coalesce(julianday(began), julianday(put)), julianday(put),
     runner IS NULL, runner, number";

/// [`SHELF_ORDER`] newest first.
const SHELF_NEWEST: &str = "date DESC, coalesce(julianday(began), julianday(put)) DESC,
     julianday(put) DESC, runner IS NULL DESC, runner DESC, number DESC";

/// [`SHELF`] with [`HEADS`] in it.
pub(super) fn shelf() -> String {
    SHELF.replace("HEADS_SQL", HEADS)
}

/// The series of a task's reports: its trigger's, or for a request by hand, its workflow and its
/// key with each date as `*` when the key holds one. None for a one-off request.
pub(crate) fn series(trigger: &str, workflow: &str, key: &str) -> Option<String> {
    if trigger != "cli" {
        return Some(format!("trigger/{trigger}"));
    }
    undated(key).map(|stem| format!("cli/{workflow}/{stem}"))
}

/// `key` with each `YYYY-MM-DD` as `*`, or none when it holds no date.
fn undated(key: &str) -> Option<String> {
    let bytes = key.as_bytes();
    let date = |at: usize| dated_at(bytes, at);
    let (mut stem, mut from, mut at) = (String::new(), 0, 0);
    while at < bytes.len() {
        if date(at) {
            // A date is ASCII, so it starts and ends on a character boundary.
            stem.push_str(&key[from..at]);
            stem.push('*');
            at += 10;
            from = at;
        } else {
            at += 1;
        }
    }
    (from > 0).then(|| stem + &key[from..])
}

/// Whether a `YYYY-MM-DD` starts at byte `at` of `bytes`.
fn dated_at(bytes: &[u8], at: usize) -> bool {
    bytes.get(at..at + 10).is_some_and(|day| {
        day.iter().enumerate().all(|(index, byte)| match index {
            4 | 7 => *byte == b'-',
            _ => byte.is_ascii_digit(),
        })
    })
}

/// The first `YYYY-MM-DD` in `key`, if any.
pub(super) fn first_date(key: &str) -> Option<&str> {
    // A date is ASCII, so it starts and ends on a character boundary.
    (0..key.len())
        .find(|at| dated_at(key.as_bytes(), *at))
        .map(|at| &key[at..at + 10])
}

/// Sets `task`'s writer and series, as the factory names them now, unless a write set them before.
pub(super) fn stamp(
    tx: &Transaction,
    factory: Option<&Factory>,
    task: i64,
) -> rusqlite::Result<()> {
    let (trigger, workflow, key, label): (String, String, String, Option<String>) = tx.query_row(
        "SELECT trigger, workflow, key, json_extract(labels, '$.abbot') FROM tasks WHERE id = ?1",
        [task],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
    )?;
    let owner = || factory.and_then(|factory| priory_factory::abbots::owner(factory, &trigger));
    let abbot = label.or_else(|| owner().map(str::to_owned));
    let name = abbot.as_ref().and_then(|id| {
        let abbot = factory?.abbots.get(id)?;
        Some(abbot.value.name.clone())
    });
    let source = match factory.and_then(|factory| factory.triggers.get(&trigger)) {
        Some(loaded) => Some(loaded.value.source.clone()),
        None => (trigger == "cli").then(|| "cli".to_owned()),
    };
    let writer = json!({
        "abbot": abbot.as_ref().map(|id| json!({ "id": id, "name": name })),
        "trigger": trigger,
        "source": source,
        "workflow": workflow,
    });
    tx.execute(
        "UPDATE report_heads SET writer = ?2, abbot = ?3, series = ?4
         WHERE task = ?1 AND writer IS NULL",
        params![
            task,
            writer.to_string(),
            abbot,
            series(&trigger, &workflow, &key)
        ],
    )?;
    Ok(())
}

/// `report` with the head of its report on `runner`, or on this machine for none: its `writer`,
/// `series`, `picks` and `comments_open`.
pub(super) fn headed(
    db: &Connection,
    runner: Option<&str>,
    task: i64,
    mut report: Value,
) -> rusqlite::Result<Value> {
    let query = match runner {
        None => {
            "SELECT writer, series, picks_open, picks_total,
               coalesce((SELECT open FROM report_comment_counts AS counts
                 WHERE counts.task = heads.task), comments_open)
             FROM report_heads AS heads WHERE ?1 IS NULL AND task = ?2"
        }
        Some(_) => {
            "SELECT writer, series, picks_open, picks_total, comments_open
             FROM remote_report_heads WHERE runner = ?1 AND task = ?2"
        }
    };
    let head = db
        .query_row(query, params![runner, task], |row| {
            Ok(json!({
                "writer": parsed(row.get_ref(0)?),
                "series": row.get::<_, Option<String>>(1)?,
                "picks": { "open": row.get::<_, i64>(2)?, "total": row.get::<_, i64>(3)? },
                "comments_open": row.get::<_, i64>(4)?,
            }))
        })
        .optional()?;
    for (field, value) in head.into_iter().flat_map(|head| match head {
        Value::Object(fields) => fields,
        _ => Map::new(),
    }) {
        report[field] = value;
    }
    Ok(report)
}

/// `report` with `older` and `newer`, the tasks of the reports before and after it in its series,
/// in [`SHELF_ORDER`], or null.
pub(super) fn neighbours(db: &Connection, mut report: Value) -> rusqlite::Result<Value> {
    let (mut older, mut newer) = (Value::Null, Value::Null);
    let number = match &report["task"] {
        Value::String(task) => task
            .rsplit_once(':')
            .and_then(|(_, n)| n.parse::<i64>().ok()),
        task => task.as_i64(),
    };
    if let (Some(series), Some(number)) = (report["series"].as_str(), number) {
        let found = db
            .query_row(
                &format!(
                    "SELECT older, newer FROM (
                       SELECT runner, number, lag(task) OVER shelf AS older,
                         lead(task) OVER shelf AS newer
                       FROM ({}) WHERE series = ?1
                       WINDOW shelf AS (ORDER BY {SHELF_ORDER}))
                     WHERE runner IS ?2 AND number = ?3",
                    shelf()
                ),
                params![series, report["runner"].as_str(), number],
                |row| Ok((cell(row.get_ref(0)?), cell(row.get_ref(1)?))),
            )
            .optional()?;
        (older, newer) = found.unwrap_or_default();
    }
    report["older"] = older;
    report["newer"] = newer;
    Ok(report)
}

/// Which report of a series `--series` and `--date` name.
#[derive(Debug, PartialEq)]
pub enum Dated {
    /// The report written last of its date, by its task as `show` takes it, and how many
    /// reports of the series share that date.
    Found { task: String, on_date: i64 },
    /// No report of that date: the nearest dates of the series before and after it.
    Gap {
        before: Option<String>,
        after: Option<String>,
    },
    /// The series has no report.
    Empty,
}

/// The report of `series` dated `date`, or the newest by date with none, on any runner: the
/// last of that date in the order `older` and `newer` follow.
pub(super) fn dated(db: &Connection, series: &str, date: Option<&str>) -> rusqlite::Result<Dated> {
    let found = db
        .query_row(
            &format!(
                "SELECT task, count(*) OVER (PARTITION BY date) FROM ({})
                 WHERE series = ?1 AND (?2 IS NULL OR date = ?2)
                 ORDER BY {} LIMIT 1",
                shelf(),
                SHELF_NEWEST
            ),
            params![series, date],
            |row| Ok((cell(row.get_ref(0)?), row.get::<_, i64>(1)?)),
        )
        .optional()?;
    if let Some((task, on_date)) = found {
        let task = match task {
            Value::String(task) => task,
            task => task.to_string(),
        };
        return Ok(Dated::Found { task, on_date });
    }
    let Some(date) = date else {
        return Ok(Dated::Empty);
    };
    let (before, after) = db.query_row(
        &format!(
            "SELECT max(iif(date < ?2, date, NULL)), min(iif(date > ?2, date, NULL))
             FROM ({HEADS}) WHERE series = ?1"
        ),
        params![series, date],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    Ok(match (before, after) {
        (None, None) => Dated::Empty,
        (before, after) => Dated::Gap { before, after },
    })
}

/// Every report's head on any runner that `filter` keeps, newest first in the order `show` picks
/// the latest.
pub(super) fn list(db: &Connection, filter: &Filter) -> rusqlite::Result<Value> {
    let mut statement = db.prepare(&format!(
        "SELECT task, date, greeting, put, runner, key, writer, series, picks_open, picks_total,
           comments_open, coalesce(headline, greeting), line, abbot IS ?2, read_at
         FROM ({HEADS}) WHERE (?1 IS NULL OR series = ?1) AND (?2 IS NULL OR abbot = ?2
           OR (writer IS NULL AND series IN (SELECT 'trigger/' || value FROM json_each(?3))))
         ORDER BY {}",
        super::remote::NEWEST
    ))?;
    let owned = serde_json::to_string(&filter.owned).expect("names serialize");
    let rows = statement
        .query_map(params![filter.series, filter.abbot, owned], |row| {
            let text = |index| row.get::<_, Option<String>>(index);
            let mut head = json!({
                "task": cell(row.get_ref(0)?),
                "date": text(1)?,
                "greeting": text(2)?,
                "put": text(3)?,
                "runner": text(4)?,
                "key": text(5)?,
                "writer": parsed(row.get_ref(6)?),
                "series": text(7)?,
                "picks": { "open": row.get::<_, i64>(8)?, "total": row.get::<_, i64>(9)? },
                "comments_open": row.get::<_, i64>(10)?,
                "headline": text(11)?,
                "line": text(12)?,
                "read_at": text(14)?,
            });
            if filter.abbot.is_some() {
                let by_writer = row.get::<_, bool>(13)?;
                head["matched"] = if by_writer { "writer" } else { "series" }.into();
            }
            Ok(head)
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(Value::Array(rows))
}

/// The trigger, and for a request by hand the workflow, whose tasks make up `series`; none for a
/// name no series has.
pub(super) fn makers(series: &str) -> Option<(&str, Option<&str>)> {
    if let Some(trigger) = series.strip_prefix("trigger/") {
        return Some((trigger, None));
    }
    let (workflow, _) = series.strip_prefix("cli/")?.split_once('/')?;
    Some(("cli", Some(workflow)))
}

/// A task column: a number of this machine or `<runner>:<number>`.
fn cell(value: ValueRef) -> Value {
    match value {
        ValueRef::Integer(number) => number.into(),
        ValueRef::Text(text) => String::from_utf8_lossy(text).into(),
        _ => Value::Null,
    }
}

/// A writer kept as JSON text, or null.
fn parsed(value: ValueRef) -> Value {
    match value {
        ValueRef::Text(text) => serde_json::from_slice(text).unwrap_or(Value::Null),
        _ => Value::Null,
    }
}

#[cfg(test)]
#[path = "heads_tests.rs"]
mod tests;
