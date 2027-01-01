//! The runs of a series that wrote no report: its tasks that failed, were dropped or ended with
//! none, its schedule's firings that started no task, and another runner's tasks as far as their
//! ended holds say (docs/daemon/reports.md).

use priory_intake::pre::DROPPED;
use rusqlite::{Connection, params};
use serde_json::{Value, json};

use super::heads::{first_date, makers, series};

/// The runs of `series` on any runner that wrote no report, newest date first, each with its
/// `date`, its `task` or null, its `runner` or null for this machine, and its `reason`.
pub(super) fn missing(db: &Connection, wanted: &str) -> rusqlite::Result<Value> {
    let Some((trigger, workflow)) = makers(wanted) else {
        return Ok(json!([]));
    };
    let ours =
        |workflow: &str, key: &str| series(trigger, workflow, key).as_deref() == Some(wanted);
    let mut found = Vec::new();
    let mut statement = db.prepare(
        "SELECT tasks.id, tasks.state, tasks.reason, tasks.key, tasks.workflow, tasks.created,
           (SELECT json_extract(data, '$.due') FROM inbox
            WHERE inbox.task = tasks.id AND type = 'factory.task.requested' ORDER BY seq LIMIT 1)
         FROM tasks
         WHERE tasks.trigger = ?1 AND (?2 IS NULL OR tasks.workflow = ?2)
           AND tasks.state IN ('done', 'failed', 'dropped')
           AND NOT EXISTS (SELECT 1 FROM reports WHERE reports.task = tasks.id)",
    )?;
    let mut rows = statement.query(params![trigger, workflow])?;
    while let Some(row) = rows.next()? {
        let (key, flow): (String, String) = (row.get(3)?, row.get(4)?);
        if !ours(&flow, &key) {
            continue;
        }
        let (state, reason): (String, Option<String>) = (row.get(1)?, row.get(2)?);
        let reason = match state.as_str() {
            "done" => "no report".to_owned(),
            state => joined(state, reason.as_deref()),
        };
        let date = day(
            row.get::<_, Option<String>>(6)?.as_deref(),
            &key,
            row.get::<_, Option<String>>(5)?.as_deref(),
        );
        found.push(entry(date, row.get::<_, i64>(0)?.into(), None, reason));
    }
    if workflow.is_none() {
        firings(db, trigger, &mut found)?;
    }
    elsewhere(db, trigger, workflow, &ours, &mut found)?;
    found.sort_by(|a, b| b["date"].as_str().cmp(&a["date"].as_str()));
    Ok(Value::Array(found))
}

/// Each firing of schedule trigger `trigger` that started no task: late, skipped, dropped by its
/// `pre` script, the intake model or a person, or refused. A firing's request and a `pre`
/// script's drop of it carry its key as their subject, which is the firing's own unless the
/// trigger has a fixed `key`.
fn firings(db: &Connection, trigger: &str, found: &mut Vec<Value>) -> rusqlite::Result<()> {
    let mut statement = db.prepare(&format!(
        "SELECT json_extract(fired.data, '$.scheduled'), decided.type, decided.outcome,
           decided.task, decided.reason, json_extract(decided.data, '$.due'),
           json_extract(decided.data, '$.reason'), json_extract(decided.data, '$.failed')
         FROM inbox AS fired JOIN inbox AS decided ON decided.subject = fired.subject
         WHERE fired.type = 'schedule.fired' AND fired.subject >= ?1 AND fired.subject < ?2
           AND json_extract(fired.data, '$.trigger') = ?3
           AND json_extract(decided.data, '$.source') = fired.id
           AND (decided.type = '{DROPPED}' AND json_extract(decided.data, '$.request') IS NULL
             OR decided.type = 'factory.task.requested' AND (decided.outcome = 'late'
               OR decided.task IS NULL
                 AND decided.outcome IN ('skipped', 'dropped', 'retired', 'ignored')))"
    ))?;
    // `A` follows `@`, so the range holds each `schedule:<trigger>@<slot>` subject.
    let range = (
        format!("schedule:{trigger}@"),
        format!("schedule:{trigger}A"),
    );
    let mut rows = statement.query(params![range.0, range.1, trigger])?;
    while let Some(row) = rows.next()? {
        let text = |index| row.get::<_, Option<String>>(index);
        let (kind, outcome, task): (String, String, Option<i64>) =
            (row.get(1)?, row.get(2)?, row.get(3)?);
        let reason = match (kind == DROPPED, text(4)?) {
            (true, _) => joined(
                "dropped by its pre script",
                text(6)?.or(text(7)?).as_deref(),
            ),
            (false, Some(routed)) if routed.starts_with(outcome.as_str()) => routed,
            (false, routed) => joined(&outcome, routed.as_deref()),
        };
        let date = day(text(5)?.as_deref(), "", text(0)?.as_deref());
        found.push(entry(
            date,
            task.map_or(Value::Null, Value::from),
            None,
            reason,
        ));
    }
    Ok(())
}

/// Another runner's tasks of `trigger` that ended with no report, as their ended holds say.
fn elsewhere(
    db: &Connection,
    trigger: &str,
    workflow: Option<&str>,
    ours: &dyn Fn(&str, &str) -> bool,
    found: &mut Vec<Value>,
) -> rusqlite::Result<()> {
    let mut statement = db.prepare(
        "SELECT claims.key, claims.runner, ends.outcome, ends.ended,
           json_extract(request.data, '$.workflow'), json_extract(request.data, '$.due')
         FROM claim_ends AS ends JOIN claims ON claims.key = ends.key
           JOIN inbox AS request ON request.id = claims.request
         WHERE claims.runner IS NOT (SELECT name FROM runner) AND ends.outcome != 'moved'
           AND json_extract(request.data, '$.trigger') = ?1
           AND (?2 IS NULL OR json_extract(request.data, '$.workflow') = ?2)
           AND (ends.outcome != 'done' OR NOT EXISTS (SELECT 1 FROM remote_reports AS reports
             WHERE reports.runner = claims.runner AND reports.key = claims.key))",
    )?;
    let mut rows = statement.query(params![trigger, workflow])?;
    while let Some(row) = rows.next()? {
        let (key, runner, outcome): (String, String, String) =
            (row.get(0)?, row.get(1)?, row.get(2)?);
        if !ours(&row.get::<_, Option<String>>(4)?.unwrap_or_default(), &key) {
            continue;
        }
        let reason = match outcome.as_str() {
            "done" => "no report",
            "workflow" => "dropped by its workflow",
            "person" => "dropped by a person",
            outcome => outcome,
        };
        let date = day(
            row.get::<_, Option<String>>(5)?.as_deref(),
            &key,
            row.get::<_, Option<String>>(3)?.as_deref(),
        );
        let task = format!("{runner}:{key}");
        found.push(entry(date, task.into(), Some(runner), reason.to_owned()));
    }
    Ok(())
}

/// The day a run was for: its request's `due`, in its trigger's zone, else the first date of its
/// key, else the day of `fallback`, an instant in UTC.
fn day(due: Option<&str>, key: &str, fallback: Option<&str>) -> Option<String> {
    due.or_else(|| first_date(key))
        .or(fallback)
        .and_then(|text| text.get(..10))
        .map(str::to_owned)
}

pub(super) fn joined(what: &str, why: Option<&str>) -> String {
    match why.filter(|why| !why.is_empty()) {
        Some(why) => format!("{what}: {why}"),
        None => what.to_owned(),
    }
}

fn entry(date: Option<String>, task: Value, runner: Option<String>, reason: String) -> Value {
    json!({ "date": date, "task": task, "runner": runner, "reason": reason })
}

#[cfg(test)]
#[path = "missing_tests.rs"]
mod tests;
