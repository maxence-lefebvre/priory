//! What each schedule that writes reports owes: its last slot, whether that slot's report came,
//! its run started, it was not run on purpose or it is late and why, and its next slot
//! (docs/daemon/reports.md).

use jiff::Timestamp;
use priory_factory::factory::Trigger;
use priory_intake::intake::schedule;
use priory_intake::pre::DROPPED;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::collections::HashSet;

use super::heads::HEADS;
use super::missing::joined;

/// How long after its slot a run that did not start reads as late.
pub const GRACE: jiff::SignedDuration = jiff::SignedDuration::from_mins(10);

/// The outcomes of a firing's request that started no task and never will.
const ENDED: [&str; 6] = [
    "late", "skipped", "dropped", "retired", "ignored", "refused",
];

/// The outcomes of [`ENDED`] that the factory decided on purpose, so no run is owed: the key's
/// holder skipped it, it was first read past its trigger's `late`, or its abbot was retired.
const DECIDED: [&str; 3] = ["skipped", "late", "retired"];

/// A schedule trigger of the factory, with the abbot that owns it, by id and name.
pub struct Writer {
    pub name: String,
    pub trigger: Trigger,
    pub abbot: Option<(String, String)>,
}

/// Each schedule trigger of `factory` and its owner, the writers `due` reads.
pub fn writers(factory: &priory_factory::factory::Factory) -> Vec<Writer> {
    factory
        .triggers
        .iter()
        .filter(|(_, trigger)| trigger.value.source == "schedule")
        .map(|(name, trigger)| Writer {
            name: name.clone(),
            trigger: trigger.value.clone(),
            abbot: priory_factory::abbots::owner(factory, name).map(|id| {
                let abbot = &factory.abbots[id].value;
                (id.to_owned(), abbot.name.clone())
            }),
        })
        .collect()
}

/// Each writer whose series holds a report on any runner, by its series' name, but those of a
/// retired abbot: its `next` slot, and its `last` slot at or before `now` with that slot's `state`
/// (`written`, `started`, `waiting`, `skipped` or `late`), `task`, `runner` and `reason`. A late
/// slot's `reason` is null when nothing recorded here says why.
pub fn due(db: &Connection, writers: &[Writer], now: Timestamp) -> rusqlite::Result<Value> {
    let retired = retired(db)?;
    let writers: Vec<&Writer> = writers
        .iter()
        .filter(|writer| {
            writer
                .abbot
                .as_ref()
                .is_none_or(|(id, _)| !retired.contains(id))
        })
        .collect();
    let newest = newest(db, &writers)?;
    let ours: Option<String> = db
        .query_row("SELECT name FROM runner WHERE id = 1", [], |row| row.get(0))
        .optional()?;
    let mut due = Vec::new();
    for writer in writers {
        let series = format!("trigger/{}", writer.name);
        if !newest.contains(&series) {
            continue;
        }
        let last = match schedule::latest(&writer.trigger, now) {
            Some(slot) => Some(slot_of(db, writer, &series, slot, ours.as_deref(), now)?),
            None => None,
        };
        due.push(json!({
            "series": series,
            "trigger": writer.name,
            "workflow": writer.trigger.workflow,
            "abbot": writer.abbot.as_ref().map(|(id, name)| json!({ "id": id, "name": name })),
            "next": schedule::next(&writer.trigger, now).map(|next| next.to_string()),
            "last": last,
        }));
    }
    Ok(json!({
        "due": due,
        "paused": crate::state::pause_banner(db)?.is_some(),
        "now": now.to_string(),
    }))
}

/// The abbots that `abbot_states` marks retired now.
fn retired(db: &Connection) -> rusqlite::Result<HashSet<String>> {
    let mut statement = db.prepare("SELECT abbot FROM abbot_states WHERE retired")?;
    let rows = statement.query_map([], |row| row.get(0))?;
    rows.collect()
}

/// The series of `writers` that hold a report on any runner.
fn newest(db: &Connection, writers: &[&Writer]) -> rusqlite::Result<HashSet<String>> {
    let names: Vec<String> = writers
        .iter()
        .map(|writer| format!("trigger/{}", writer.name))
        .collect();
    let mut statement = db.prepare(&format!(
        "SELECT DISTINCT series FROM ({HEADS})
         WHERE series IN (SELECT value FROM json_each(?1))"
    ))?;
    let names = serde_json::to_string(&names).expect("names serialize");
    let rows = statement.query_map([names], |row| row.get(0))?;
    rows.collect()
}

/// The report of `series` that `slot` owes, if one came: the newest put at or after `slot` whose
/// run is the slot's own, the local task `own` or another runner's claim `claim` (runner, key),
/// or began at or after `slot`. A run began when its request came: its task's source here, or
/// its first generation's `created`, since a revive starts `created` again, and its claim's
/// request on another runner. A report revised later keeps its old run, so it never counts.
fn written(
    db: &Connection,
    series: &str,
    slot: Timestamp,
    own: Option<i64>,
    claim: Option<(&str, &str)>,
) -> rusqlite::Result<Option<Value>> {
    let mut statement = db.prepare(
        "SELECT task, runner, key, began FROM (
           SELECT reports.task AS task, NULL AS runner, NULL AS key, reports.put AS put,
             coalesce((SELECT time FROM inbox WHERE inbox.id = tasks.source),
               (SELECT min(created) FROM task_ends WHERE task_ends.task = reports.task),
               tasks.created) AS began
           FROM reports JOIN report_heads AS heads ON heads.task = reports.task
             LEFT JOIN tasks ON tasks.id = reports.task
           WHERE heads.series = ?1
           UNION ALL SELECT reports.runner || ':' || reports.task, reports.runner, reports.key,
             reports.put,
             (SELECT inbox.time FROM claims JOIN inbox ON inbox.id = claims.request
              WHERE claims.key = reports.key AND claims.runner = reports.runner)
           FROM remote_reports AS reports JOIN remote_report_heads AS heads
             ON heads.runner = reports.runner AND heads.task = reports.task
           WHERE heads.series = ?1)
         WHERE julianday(put) >= julianday(?2) ORDER BY julianday(put) DESC",
    )?;
    let mut rows = statement.query(params![series, slot.to_string()])?;
    while let Some(row) = rows.next()? {
        let runner: Option<String> = row.get(1)?;
        let key: Option<String> = row.get(2)?;
        let began: Option<String> = row.get(3)?;
        let task = match row.get_ref(0)? {
            rusqlite::types::ValueRef::Integer(number) => {
                if own == Some(number) {
                    return Ok(Some(number.into()));
                }
                Value::from(number)
            }
            rusqlite::types::ValueRef::Text(text) => String::from_utf8_lossy(text).into(),
            _ => continue,
        };
        let theirs = runner.as_deref().zip(key.as_deref());
        let later = began
            .and_then(|began| began.parse::<Timestamp>().ok())
            .is_some_and(|began| began >= slot);
        if later || (theirs.is_some() && theirs == claim) {
            return Ok(Some(task));
        }
    }
    Ok(None)
}

/// What became of `writer`'s firing at `slot`, as this machine recorded it.
fn slot_of(
    db: &Connection,
    writer: &Writer,
    series: &str,
    slot: Timestamp,
    ours: Option<&str>,
    now: Timestamp,
) -> rusqlite::Result<Value> {
    let entry = |state: &str, task: Value, runner: Option<&str>, reason: Option<String>| json!({ "at": slot.to_string(), "state": state, "task": task, "runner": runner, "reason": reason });
    let subject = format!("schedule:{}@{slot}", writer.name);
    let keyed = writer
        .trigger
        .key
        .as_ref()
        .map_or_else(|| subject.clone(), |key| format!("schedule:{key}"));
    let decided = db
        .query_row(
            &format!(
                "SELECT decided.id, decided.type, decided.outcome, decided.task, decided.reason,
                   json_extract(decided.data, '$.reason'), json_extract(decided.data, '$.failed')
                 FROM inbox AS fired JOIN inbox AS decided ON decided.subject IN (fired.subject, ?2)
                   AND json_extract(decided.data, '$.source') = fired.id
                   AND decided.type IN ('factory.task.requested', '{DROPPED}')
                 WHERE fired.type = 'schedule.fired' AND fired.subject = ?1
                 ORDER BY decided.seq DESC LIMIT 1"
            ),
            params![subject, keyed],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, Option<i64>>(3)?,
                    row.get::<_, Option<String>>(4)?,
                    row.get::<_, Option<String>>(5)?.or(row.get(6)?),
                ))
            },
        )
        .optional()?;
    let waiting = now < slot.checked_add(GRACE).unwrap_or(slot);
    let Some((request, kind, outcome, task, routed, dropped)) = decided else {
        if let Some(task) = written(db, series, slot, None, None)? {
            return Ok(entry("written", task, None, None));
        }
        let state = if waiting { "waiting" } else { "late" };
        return Ok(entry(state, Value::Null, None, None));
    };
    let claimed = db
        .query_row(
            "SELECT claims.key, claims.runner, ends.outcome FROM claims
               LEFT JOIN claim_ends AS ends ON ends.key = claims.key
             WHERE claims.request = ?1 AND claims.runner IS NOT ?2",
            params![request, ours],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<String>>(2)?,
                ))
            },
        )
        .optional()?;
    let claim = claimed
        .as_ref()
        .map(|(key, runner, _)| (runner.as_str(), key.as_str()));
    if let Some(task) = written(db, series, slot, task, claim)? {
        return Ok(entry("written", task, None, None));
    }
    if kind == DROPPED {
        let reason = joined("dropped by its pre script", dropped.as_deref());
        return Ok(entry("skipped", Value::Null, None, Some(reason)));
    }
    if let Some((key, runner, ended)) = claimed {
        let task = Value::from(format!("{runner}:{key}"));
        let reason = match ended.as_deref() {
            None | Some("moved") => return Ok(entry("started", task, Some(&runner), None)),
            Some("done") => "no report",
            Some("workflow") => "dropped by its workflow",
            Some("person") => "dropped by a person",
            Some(outcome) => outcome,
        };
        return Ok(entry("late", task, Some(&runner), Some(reason.to_owned())));
    }
    if let Some(task) = task {
        let (state, reason): (String, Option<String>) = db.query_row(
            "SELECT state, reason FROM tasks WHERE id = ?1",
            [task],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        let reason = match state.as_str() {
            "done" => "no report".to_owned(),
            "failed" | "dropped" => joined(&state, reason.as_deref()),
            _ => return Ok(entry("started", task.into(), None, None)),
        };
        return Ok(entry("late", task.into(), None, Some(reason)));
    }
    if !ENDED.contains(&outcome.as_str()) {
        let (state, reason) = match waiting {
            true => ("waiting", None),
            // Another runner's request whose claim did not reach this machine: nothing says why.
            false if outcome == "elsewhere" => ("late", None),
            false => ("late", Some(format!("its request is still {outcome}"))),
        };
        return Ok(entry(state, Value::Null, None, reason));
    }
    let reason = match (outcome.as_str(), routed) {
        ("late", None) => "first read past its trigger's late limit".to_owned(),
        ("retired", None) => "its abbot was retired".to_owned(),
        (_, Some(routed)) if routed.starts_with(outcome.as_str()) => routed,
        (_, routed) => joined(&outcome, routed.as_deref()),
    };
    let state = if DECIDED.contains(&outcome.as_str()) {
        "skipped"
    } else {
        "late"
    };
    Ok(entry(state, Value::Null, None, Some(reason)))
}

#[cfg(test)]
#[path = "due_tests.rs"]
mod tests;
