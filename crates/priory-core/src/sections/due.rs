//! What each schedule that writes reports owes: its last slot, whether that slot's report came,
//! its run started or it is late and why, and its next slot (docs/daemon/reports.md).

use jiff::Timestamp;
use priory_factory::factory::Trigger;
use priory_intake::intake::schedule;
use priory_intake::pre::DROPPED;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::collections::HashMap;

use super::heads::HEADS;
use super::missing::joined;

/// How long after its slot a run that did not start reads as late.
pub const GRACE: jiff::SignedDuration = jiff::SignedDuration::from_mins(10);

/// The outcomes of a firing's request that started no task and never will.
const ENDED: [&str; 6] = [
    "late", "skipped", "dropped", "retired", "ignored", "refused",
];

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

/// Each writer whose series holds a report on any runner, by its series' name: its `next` slot,
/// and its `last` slot at or before `now` with that slot's `state` (`written`, `started`, `late`
/// or `waiting`), `task`, `runner` and `reason`. A late slot's `reason` is null when nothing
/// recorded here says why.
pub fn due(db: &Connection, writers: &[Writer], now: Timestamp) -> rusqlite::Result<Value> {
    let newest = newest(db, writers)?;
    let ours: Option<String> = db
        .query_row("SELECT name FROM runner WHERE id = 1", [], |row| row.get(0))
        .optional()?;
    let mut due = Vec::new();
    for writer in writers {
        let series = format!("trigger/{}", writer.name);
        let Some((task, put)) = newest.get(&series) else {
            continue;
        };
        let last = match schedule::latest(&writer.trigger, now) {
            Some(slot) => Some(slot_of(
                db,
                writer,
                slot,
                (task, *put),
                ours.as_deref(),
                now,
            )?),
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

/// The newest report of each writer's series on any runner: its task and when it was put.
fn newest(
    db: &Connection,
    writers: &[Writer],
) -> rusqlite::Result<HashMap<String, (Value, Timestamp)>> {
    let names: Vec<String> = writers
        .iter()
        .map(|writer| format!("trigger/{}", writer.name))
        .collect();
    let mut statement = db.prepare(&format!(
        "SELECT series, task, max(put) FROM ({HEADS})
         WHERE series IN (SELECT value FROM json_each(?1)) GROUP BY series"
    ))?;
    let names = serde_json::to_string(&names).expect("names serialize");
    let mut rows = statement.query([names])?;
    let mut found = HashMap::new();
    while let Some(row) = rows.next()? {
        let put: Option<String> = row.get(2)?;
        let Some(put) = put.and_then(|put| put.parse().ok()) else {
            continue;
        };
        let task = match row.get_ref(1)? {
            rusqlite::types::ValueRef::Integer(number) => number.into(),
            rusqlite::types::ValueRef::Text(text) => String::from_utf8_lossy(text).into(),
            _ => Value::Null,
        };
        found.insert(row.get(0)?, (task, put));
    }
    Ok(found)
}

/// What became of `writer`'s firing at `slot`, as this machine recorded it.
fn slot_of(
    db: &Connection,
    writer: &Writer,
    slot: Timestamp,
    (newest, put): (&Value, Timestamp),
    ours: Option<&str>,
    now: Timestamp,
) -> rusqlite::Result<Value> {
    let entry = |state: &str, task: Value, runner: Option<&str>, reason: Option<String>| json!({ "at": slot.to_string(), "state": state, "task": task, "runner": runner, "reason": reason });
    if put >= slot {
        return Ok(entry("written", newest.clone(), None, None));
    }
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
        let state = if waiting { "waiting" } else { "late" };
        return Ok(entry(state, Value::Null, None, None));
    };
    if kind == DROPPED {
        let reason = joined("dropped by its pre script", dropped.as_deref());
        return Ok(entry("late", Value::Null, None, Some(reason)));
    }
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
    let reason = match routed {
        Some(routed) if routed.starts_with(outcome.as_str()) => routed,
        routed => joined(&outcome, routed.as_deref()),
    };
    Ok(entry("late", Value::Null, None, Some(reason)))
}

#[cfg(test)]
#[path = "due_tests.rs"]
mod tests;
