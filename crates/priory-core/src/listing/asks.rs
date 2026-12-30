//! The asks: their query, their risks, and the ask listings.

use super::{
    ASK_ID, IRREVERSIBLE, LETS, ME, UNDOABLE, changes, parse_back_early, risk_estimates, rows,
    visit,
};
use crate::{snooze, state};
use rusqlite::{Connection, params};
use serde_json::{Value, json};

// No ask is withdrawn as `sibling-fired` any more: its label names old rows.
fn asks_query() -> String {
    let confidence = crate::audit::hidden("confidence");
    let rationale = crate::audit::hidden("rationale");
    let audit = crate::audit::ANSWERED_SAMPLE;
    // Only an open ask takes an answer, so a closed one skips the subqueries and lists false.
    let takes_text = crate::tools::takes_text();
    let schedule = schedule_title!();
    format!(
        "SELECT {ASK_ID} AS id, asks.task,
     coalesce(tasks.key, asks.key) AS key, asks.step, tasks.lane, tasks.band, tasks.repo, asks.run,
     CASE WHEN asks.withdrawn IS NOT NULL THEN 'withdrawn'
       WHEN asks.answer IS NOT NULL THEN 'answered' ELSE 'open' END AS state,
     asks.withdrawn_reason, asks.withdrawn_at,
     CASE asks.withdrawn_reason WHEN 'sibling-fired' THEN 'a wait of its run fired first'
       WHEN 'moved-on' THEN 'a later run called another tool'
       WHEN 'task-ended' THEN 'its task ended'
       WHEN 'revived' THEN 'its task was revived'
       WHEN 'predecessor-revived' THEN 'the task it waits on was revived'
       WHEN 'dismissed' THEN 'dismissed' || coalesce(' by session ' || CASE WHEN asks.answered_by LIKE 'session:%'
         THEN substr(asks.answered_by, 9) END, '')
       ELSE asks.withdrawn_reason END AS withdrawn_why,
     asks.revision, asks.question, asks.options, asks.recommendation, asks.tradeoff, asks.answer,
     asks.answered AS answered_at, asks.answered_by, asks.routed AS routed_to, asks.created AS since, asks.title, asks.text,
     coalesce((SELECT nullif(task_text.title, '') FROM task_text WHERE task_text.task = asks.task),
       {schedule}) AS task_title,
     {confidence} AS confidence, {rationale} AS rationale, {} AS autopilot_left,
     {audit} AS audit,
     (SELECT noted.why FROM autopilot_asks AS noted WHERE noted.ask = asks.id
        AND noted.revision = asks.revision AND noted.verdict = 'answered'
        AND asks.answered_by = 'autopilot' ORDER BY noted.window DESC LIMIT 1) AS autopilot_why,
     asks.what_waits, asks.next_action, asks.command, asks.coordinator, asks.run_id, asks.session,
     (SELECT json_object('state', state, 'revision', revision, 'tries', tries, 'error', error,
        'since', coalesce(ended, created), 'cleared', cleared)
      FROM deliveries WHERE deliveries.ask = asks.id ORDER BY id DESC LIMIT 1) AS delivery,
     (SELECT json_object('status', status, 'revision', revision, 'error', error, 'stdout', stdout,
        'stderr', stderr)
      FROM actions WHERE actions.ask = asks.id ORDER BY id DESC LIMIT 1) AS ran,
     (SELECT json_group_array(json_object('revision', revision, 'question', question,
        'options', json(options), 'recommendation', recommendation, 'text', text, 'at', created,
        'answer', answer, 'answered_at', answered))
      FROM (SELECT * FROM ask_revisions WHERE ask = asks.id ORDER BY revision)) AS revisions,
     (SELECT json_group_array(json_object('revision', revision, 'answer', answer, 'by', by,
        'why', why, 'at', created))
      FROM (SELECT * FROM ask_refusals WHERE ask = asks.id ORDER BY id)) AS refused,
     (SELECT json_object('call', call, 'answer', answer, 'by', by, 'due', due)
      FROM pending_answers WHERE pending_answers.ask = asks.id
        AND pending_answers.revision = asks.revision AND outcome IS NULL) AS pending,
     {IRREVERSIBLE} AS irreversible, {UNDOABLE} AS undoable, {LETS} AS lets, tasks.merge_risk,
     tasks.grade,
     asks.kind != 'step' AND NOT EXISTS (SELECT 1 FROM holds
       WHERE holds.ask = asks.id AND holds.released IS NULL) AS dismissable,
     CASE WHEN asks.answer IS NULL AND asks.withdrawn IS NULL THEN {takes_text} ELSE 0 END
       AS takes_text,
     EXISTS (SELECT 1 FROM ask_plans WHERE ask_plans.ask = asks.id)
       OR EXISTS (SELECT 1 FROM ask_attachments WHERE ask_attachments.ask = asks.id)
       AS approves_plan,
     (SELECT options FROM ask_plan_options WHERE ask_plan_options.ask = asks.id) AS plan_options,
     EXISTS (SELECT 1 FROM ask_reviews WHERE ask_reviews.ask = asks.id) AS review,
     EXISTS (SELECT 1 FROM redirects WHERE redirects.ask = asks.id) AS redirected,
     (SELECT links FROM ask_links WHERE ask_links.ask = asks.id) AS links, {}
   FROM asks LEFT JOIN tasks ON tasks.id = asks.task
   LEFT JOIN snoozes ON snoozes.kind = 'ask' AND snoozes.item = asks.id
   WHERE (?1 IS NULL OR asks.task = ?1
       OR (asks.answer IS NULL AND asks.withdrawn IS NULL
         AND asks.id IN (SELECT ask FROM gates WHERE gates.task = ?1 AND gates.state = 'grading')))
     AND (?2 IS NULL OR asks.id = ?2)
     AND (?3 IS NULL OR (asks.answer IS NULL AND asks.withdrawn IS NULL)
       OR coalesce(asks.answered, asks.withdrawn_at, asks.created) >= ?3)
   ORDER BY asks.id",
        autopilot_left!(),
        snooze::FIELDS
    )
}

/// An ask's risk values in the order the Risk facet shows them; `none` picks an ask with no risk.
pub const RISKS: [&str; 8] = [
    "irreversible",
    "high",
    "medium",
    "low",
    "red",
    "yellow",
    "green",
    "none",
];

/// Refuses `risk` with `RISKS` when it is not one of them.
pub fn check_risk(risk: &str) -> Result<(), String> {
    if RISKS.contains(&risk) {
        return Ok(());
    }
    Err(format!("risk `{risk}` is not one of {}", RISKS.join(", ")))
}

/// Every ask with its state, its task's band and its risk, oldest first, or the asks of tasks in
/// one of `bands` with one of `risks`, beside the factory's bands highest first.
pub fn asks(db: &Connection, bands: &[&str], risks: &[&str]) -> rusqlite::Result<Value> {
    let asks = asks_in(db, bands, risks, None)?;
    let bands = state::band_names(db)?;
    Ok(json!({ "asks": asks, "bands": bands, "last_visit": visit(db, ME)? }))
}

/// As `asks`, with only the open asks and those closed since `since` when it is given, and the
/// number of answered and withdrawn asks left out as `older`. A withdrawn ask counts as closed
/// when it was withdrawn, or when it was asked if it was withdrawn before schema 71 kept the time.
pub fn recent_asks(
    db: &Connection,
    bands: &[&str],
    risks: &[&str],
    since: Option<&str>,
) -> rusqlite::Result<Value> {
    let (answered, withdrawn) = if risks.is_empty() {
        db.query_row(
            "SELECT count(*) FILTER (WHERE asks.withdrawn IS NULL),
               count(*) FILTER (WHERE asks.withdrawn IS NOT NULL)
             FROM asks LEFT JOIN tasks ON tasks.id = asks.task
             WHERE (asks.answer IS NOT NULL OR asks.withdrawn IS NOT NULL)
               AND coalesce(asks.answered, asks.withdrawn_at, asks.created) < ?1
               AND (?2 = '[]' OR tasks.band IN (SELECT value FROM json_each(?2)))",
            params![since, json!(bands).to_string()],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?
    } else if let Some(since) = since {
        // An ask's risk is computed per row, so the older asks of a risk are counted from the rows.
        let all = asks_in(db, bands, risks, None)?;
        let older = |state: &str| {
            all.as_array()
                .into_iter()
                .flatten()
                .filter(|ask| {
                    let closed = ask["answered_at"].as_str();
                    let closed = closed
                        .or(ask["withdrawn_at"].as_str())
                        .or(ask["since"].as_str());
                    ask["state"] == state && closed.is_some_and(|closed| closed < since)
                })
                .count() as i64
        };
        (older("answered"), older("withdrawn"))
    } else {
        (0, 0)
    };
    Ok(json!({
        "asks": asks_in(db, bands, risks, since)?,
        "bands": state::band_names(db)?,
        "older": { "answered": answered, "withdrawn": withdrawn },
        "last_visit": visit(db, ME)?,
    }))
}

/// Sets `changed` on each row whose task, named by its `key` field, changed since the visit.
pub(super) fn mark_changed(db: &Connection, rows: &mut Value, key: &str) -> rusqlite::Result<()> {
    let changes = changes(db, ME)?;
    for row in rows.as_array_mut().into_iter().flatten() {
        let time = row[key].as_i64().and_then(|task| changes.get(&task));
        row["changed"] = time.map_or(Value::Null, |time| time.as_str().into());
    }
    Ok(())
}

/// Adds `plan_file` to each open ask whose asker attached a plan, as another runner's ask carries
/// the plan it posted: a task's `plan_file` shows only its steps' plans.
fn with_attached(db: &Connection, asks: &mut Value) -> rusqlite::Result<()> {
    // An outside ask lists its name as its id.
    let attached: Vec<(i64, Value)> = db
        .prepare(
            "SELECT ask, coalesce(asks.name, ask) FROM ask_attachments
             JOIN asks ON asks.id = ask_attachments.ask
             WHERE asks.answer IS NULL AND asks.withdrawn IS NULL",
        )?
        .query_map([], |row| {
            let listed = match row.get_ref(1)? {
                rusqlite::types::ValueRef::Text(name) => {
                    Value::from(String::from_utf8_lossy(name).into_owned())
                }
                _ => Value::from(row.get::<_, i64>(0)?),
            };
            Ok((row.get(0)?, listed))
        })?
        .collect::<rusqlite::Result<_>>()?;
    for ask in asks.as_array_mut().into_iter().flatten() {
        if let Some((id, listed)) = attached.iter().find(|(_, listed)| ask["id"] == *listed) {
            ask["plan_file"] = super::ask_plan(db, *id)?;
            // The plan names its ask as the listing does, so the view matches the two.
            ask["plan_file"]["ask"] = listed.clone();
        }
    }
    Ok(())
}

/// Adds `left_ms` to a held answer: the milliseconds until it applies, by this server's clock, so a
/// page whose clock runs fast or slow counts down the same 5 s.
fn held_left(pending: &mut Value, now: jiff::Timestamp) {
    let Some(due) = pending["due"]
        .as_str()
        .and_then(|due| due.parse::<jiff::Timestamp>().ok())
    else {
        return;
    };
    let left = (due - now)
        .total(jiff::Unit::Millisecond)
        .unwrap_or_default();
    pending["left_ms"] = json!(left.max(0.0).round() as i64);
}

fn asks_in(
    db: &Connection,
    bands: &[&str],
    risks: &[&str],
    since: Option<&str>,
) -> rusqlite::Result<Value> {
    let mut asks = asks_of(db, None, None, since)?;
    // Another runner's ask names that runner's task, so only this runner's asks are marked.
    mark_changed(db, &mut asks, "task")?;
    let local = asks.as_array().map_or(0, Vec::len);
    crate::runners::with_remote_asks(db, &mut asks, since)?;
    for ask in asks.as_array_mut().into_iter().flatten().skip(local) {
        ask["changed"] = Value::Null;
    }
    if let (Some(asks), false) = (asks.as_array_mut(), bands.is_empty()) {
        asks.retain(|ask| {
            ask["band"]
                .as_str()
                .is_some_and(|band| bands.contains(&band))
        });
    }
    if let (Some(asks), false) = (asks.as_array_mut(), risks.is_empty()) {
        asks.retain(|ask| {
            let risk = ask["risk"].as_array().expect("every ask carries its risk");
            risk.iter()
                .filter_map(Value::as_str)
                .chain(risk.is_empty().then_some("none"))
                .any(|value| risks.contains(&value))
        });
    }
    Ok(asks)
}

/// Ask `id` as `asks` lists it to the person, with `changed`, if there is one.
pub fn listed_ask(db: &Connection, id: i64) -> rusqlite::Result<Option<Value>> {
    let mut asks = asks_of(db, None, Some(id), None)?;
    mark_changed(db, &mut asks, "task")?;
    Ok(asks.as_array().and_then(|asks| asks.first()).cloned())
}

/// Ask `id` as `asks` lists it, if there is one.
pub fn ask(db: &Connection, id: i64) -> rusqlite::Result<Option<Value>> {
    let asks = asks_of(db, None, Some(id), None)?;
    let Some(mut ask) = asks.as_array().and_then(|asks| asks.first()).cloned() else {
        return Ok(None);
    };
    // Another runner checks a task's carried approval against this, from the ask's post. Null
    // says the ask shows no plan, where a release before this one posts no `approval` at all.
    ask["approval"] = match crate::plan::carried::approval(db, id) {
        Ok(approval) => serde_json::to_value(approval).expect("an approval serializes"),
        Err(error) => {
            eprintln!("priory: ask {id}: its approval does not read: {error}");
            Value::Null
        }
    };
    Ok(Some(ask))
}

pub(super) fn asks_of(
    db: &Connection,
    task: Option<i64>,
    id: Option<i64>,
    since: Option<&str>,
) -> rusqlite::Result<Value> {
    let mut asks = rows(db, &asks_query(), params![task, id, since])?;
    for ask in asks.as_array_mut().into_iter().flatten() {
        if let Some(options) = ask["options"].as_str() {
            ask["options"] = serde_json::from_str(options).unwrap_or(Value::Null);
        }
        for field in [
            "delivery",
            "ran",
            "revisions",
            "refused",
            "pending",
            "merge_risk",
            "plan_options",
        ] {
            if let Some(text) = ask[field].as_str() {
                ask[field] = serde_json::from_str(text).unwrap_or(Value::Null);
            }
        }
        // An agent's command is an object; an outside ask's stays the string it sent.
        let agents = ask["task"].is_i64();
        if let Some(Ok(command)) = ask["command"]
            .as_str()
            .filter(|_| agents)
            .map(serde_json::from_str)
        {
            ask["command"] = command;
        }
        ask["links"] = crate::links::listed(ask["links"].as_str().map(str::to_owned));
        ask["undoable"] = ask["undoable"]
            .as_str()
            .and_then(|undoable| serde_json::from_str(undoable).ok())
            .unwrap_or_else(|| json!([]));
        held_left(&mut ask["pending"], priory_runtime::clock::wall());
        parse_back_early(ask);
        let object = ask.as_object_mut().expect("rows are objects");
        let irreversible = object
            .remove("irreversible")
            .and_then(|value| value.as_i64())
            == Some(1);
        let risk: Vec<Value> = irreversible
            .then(|| json!("irreversible"))
            .into_iter()
            .chain(object["merge_risk"].get("verdict").cloned())
            .chain(object.remove("grade").filter(Value::is_string))
            .collect();
        object.insert("risk".to_owned(), risk.into());
        let dismissable = object["dismissable"].as_i64() == Some(1);
        object.insert("dismissable".to_owned(), dismissable.into());
        let takes_text = object["takes_text"].as_i64() == Some(1);
        object.insert("takes_text".to_owned(), takes_text.into());
        let approves_plan = object["approves_plan"].as_i64() == Some(1);
        object.insert("approves_plan".to_owned(), approves_plan.into());
        let review = object["review"].as_i64() == Some(1);
        object.insert("review".to_owned(), review.into());
        let redirected = object["redirected"].as_i64() == Some(1);
        object.insert("redirected".to_owned(), redirected.into());
        let audit = object["audit"].as_i64() == Some(1);
        object.insert("audit".to_owned(), audit.into());
    }
    if let Some(asks) = asks.as_array_mut() {
        risk_estimates(db, asks);
    }
    with_attached(db, &mut asks)?;
    with_pictures(db, &mut asks)?;
    Ok(asks)
}

/// Adds `pictures` to each ask that names one: what `crate::pictures::listed` gives.
fn with_pictures(db: &Connection, asks: &mut Value) -> rusqlite::Result<()> {
    // An outside ask lists its name as its id.
    let named: Vec<(i64, Value)> = db
        .prepare(
            "SELECT DISTINCT ask, asks.name FROM ask_pictures JOIN asks ON asks.id = ask_pictures.ask",
        )?
        .query_map([], |row| {
            let id: i64 = row.get(0)?;
            let listed = row
                .get::<_, Option<String>>(1)?
                .map_or(Value::from(id), Value::from);
            Ok((id, listed))
        })?
        .collect::<rusqlite::Result<_>>()?;
    for ask in asks.as_array_mut().into_iter().flatten() {
        if let Some((id, _)) = named.iter().find(|(_, listed)| ask["id"] == *listed) {
            ask["pictures"] = crate::pictures::listed(db, *id)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod held_tests {
    use super::*;

    #[test]
    fn a_held_answer_says_how_long_is_left_by_the_servers_clock() {
        let now: jiff::Timestamp = "2026-12-26T10:00:00Z".parse().unwrap();
        let mut pending = json!({ "call": "c", "due": "2026-12-26T10:00:03.250Z" });
        held_left(&mut pending, now);
        assert_eq!(pending["left_ms"], 3250);
        let mut late = json!({ "call": "c", "due": "2026-12-26T09:59:59.000Z" });
        held_left(&mut late, now);
        assert_eq!(late["left_ms"], 0);
        let mut none = Value::Null;
        held_left(&mut none, now);
        assert!(none.is_null());
    }
}
