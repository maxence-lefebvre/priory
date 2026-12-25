//! The factory's views, links, flows and schedules.

use super::{TITLE, last_firing};
use jiff::Timestamp;
use priory_factory::explain;
use priory_factory::factory::{Factory, KitFiles, Trigger};
use priory_factory::skills::Known;
use priory_intake::intake::schedule;
use rusqlite::{Connection, OptionalExtension};
use serde_json::{Value, json};
use std::path::Path;

/// The factory's resolved views, as `serve` and `priory views --json` show them.
pub fn views(factory: &Factory) -> Value {
    let abbots: Vec<Value> = factory
        .abbots
        .iter()
        .map(|(id, abbot)| {
            let avatar = abbot
                .value
                .avatar
                .as_ref()
                .map(|_| format!("/api/abbots/{id}/avatar"));
            json!({ "id": id, "name": abbot.value.name, "avatar": avatar })
        })
        .collect();
    json!({ "factory": factory.name, "views": factory.views(), "abbots": abbots })
}

/// The factory's links, as `serve` and `priory links --json` show them.
pub fn links(factory: &Factory) -> Value {
    json!({ "links": factory.links() })
}

/// Gives each irreversible step of `flows` its `risk_estimate` from `risk`, or null when no state
/// was read.
pub fn with_risk_estimates(flows: &mut Value, risk: Option<&crate::risk::Risk>) {
    for step in flows["irreversible"].as_array_mut().into_iter().flatten() {
        step["risk_estimate"] = match (risk, step["workflow"].as_str(), step["step"].as_str()) {
            (Some(risk), Some(workflow), Some(id)) => risk.step_history(workflow, id),
            _ => Value::Null,
        };
    }
}

/// What `priory check --explain --json` prints and `GET /api/flows` serves, before
/// `with_risk_estimates`: the irreversible steps with their gates, the paths to one with no human
/// decision, the tools reached, and, for the drawing, each workflow's steps and edges, with the
/// skills each step's runs get. `kit` is the folder of a kit checkout and its files, whose skills
/// the listing then includes.
pub fn flows(factory: &Factory, kit: Option<(&Path, &KitFiles)>) -> Value {
    let known = Known::new(factory, kit.map(|(_, files)| files));
    let mut irreversible = Vec::new();
    let mut paths = Vec::new();
    let mut proofs = Vec::new();
    let mut workflows = Vec::new();
    for (name, workflow) in &factory.workflows {
        let workflow = &workflow.value;
        let gates = explain::gates(workflow);
        for gate in &gates {
            irreversible.push(json!({
                "workflow": name,
                "step": gate.step,
                "approved_by": gate.approved_by,
                "autonomous": gate.autonomous,
            }));
        }
        for path in explain::unattended_paths(workflow) {
            paths.push(json!({ "workflow": name, "path": path }));
        }
        for (step, outcome, proof) in explain::proofs(workflow) {
            proofs.push(json!({
                "workflow": name, "step": step, "outcome": outcome, "proof": proof.name(),
            }));
        }
        let steps: Vec<_> = workflow
            .steps
            .iter()
            .map(|step| {
                let edges: Vec<_> = step
                    .next
                    .iter()
                    .map(|(outcome, to)| {
                        json!({ "outcome": outcome, "to": to, "by": step.by(outcome) })
                    })
                    .collect();
                let mut value = json!({
                    "id": step.id,
                    "decides": step.decides.name(),
                    "effect": step.effect.name(),
                    "kind": explain::kind(step),
                    "edges": edges,
                });
                let optional = [
                    ("agent", step.agent.as_ref().map(|agent| json!(agent))),
                    (
                        "options",
                        (!step.options.is_empty()).then(|| json!(step.options)),
                    ),
                    (
                        "approves",
                        (!step.approves.is_empty()).then(|| json!(step.approves)),
                    ),
                    (
                        "autonomous",
                        step.autonomous.as_ref().map(|reason| json!(reason)),
                    ),
                ];
                for (key, field) in optional {
                    if let Some(field) = field {
                        value[key] = field;
                    }
                }
                if let Some(gate) = gates.iter().find(|gate| gate.step == step.id) {
                    value["approved_by"] = json!(gate.approved_by);
                }
                let agent = step
                    .agent
                    .as_ref()
                    .and_then(|name| factory.agents.get(name));
                if let Some(agent) = agent {
                    let skills: Vec<_> = known
                        .gets(step.named_skills(&agent.value))
                        .into_iter()
                        .map(|(name, source)| json!({ "name": name, "source": source }))
                        .collect();
                    value["skills"] = json!(skills);
                }
                value
            })
            .collect();
        workflows.push(json!({ "name": name, "start": workflow.start, "steps": steps }));
    }
    let tools: Vec<_> = explain::tools(factory)
        .iter()
        .map(|reach| {
            json!({
                "agent": reach.agent,
                "guard": reach.guard,
                "workflow": reach.workflow,
                "why": reach.why,
            })
        })
        .collect();
    json!({
        "irreversible": irreversible,
        "paths": paths,
        "tools": tools,
        "proofs": proofs,
        "workflows": workflows,
        "kit": kit.map(|(dir, _)| dir.display().to_string()),
    })
}

/// The factory's schedule triggers by name.
pub fn schedule_triggers(factory: &Factory) -> Vec<(String, Trigger)> {
    factory
        .triggers
        .iter()
        .filter(|(_, trigger)| trigger.value.source == "schedule")
        .map(|(name, trigger)| (name.clone(), trigger.value.clone()))
        .collect()
}

/// The next three runs, soonest first: queued tasks now in start order, tasks held until a time,
/// and schedule firings that start or wake a task.
pub(super) fn up_next(
    db: &Connection,
    waiting: &Value,
    schedules: &[(String, Trigger)],
    now: Timestamp,
) -> rusqlite::Result<Value> {
    let entry = |at: String, kind, row: &Value, trigger: &Value, why: String| json!({ "at": at, "kind": kind, "task": row["id"], "key": row["key"], "title": row["title"], "trigger": trigger, "why": why });
    let mut next: Vec<(Timestamp, Value)> = Vec::new();
    for row in waiting.as_array().into_iter().flatten() {
        if let Some(position) = row["position"].as_i64() {
            // A queued task's reason, such as waiting for room or its claim, says why it has not started.
            let why = match (
                row["reason"].as_str(),
                position,
                row["band_position"].as_i64(),
            ) {
                (Some(reason), _, _) => reason.to_owned(),
                (None, 1, _) => "first in the queue".to_owned(),
                (None, _, Some(1)) => "a band above it".to_owned(),
                _ => format!("queue position {position}"),
            };
            next.push((
                now,
                entry(now.to_string(), "queued", row, &Value::Null, why),
            ));
            continue;
        }
        // A held task comes up once its time passes, when time is all it still waits for.
        let unmet: Vec<&Value> = row["conditions"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|condition| condition["met"].is_null())
            .collect();
        let times: Option<Vec<Timestamp>> = unmet
            .iter()
            .map(|condition| condition["until"].as_str()?.parse().ok())
            .collect();
        if let Some(until) = times.and_then(|times| times.into_iter().max()) {
            let at = Timestamp::max(until, now);
            let why = format!("held until {until}");
            next.push((at, entry(at.to_string(), "held", row, &Value::Null, why)));
        }
    }
    for firing in firings(db, schedules, now)? {
        // A held task waits for its release, and a live task that is not asleep coalesces the
        // firing, so neither starts a run then.
        if firing.trigger.hold.is_some()
            || firing
                .task
                .as_ref()
                .is_some_and(|(_, state)| state != "asleep")
        {
            continue;
        }
        // Each firing of a keyless schedule is its own task; a fixed key's later ones coalesce.
        let count = if firing.key.is_none() { 3 } else { 1 };
        let row = json!({
            "id": firing.task.map(|(id, _)| id), "key": firing.key, "title": firing.title,
        });
        let slots = std::iter::successors(firing.next, |at| schedule::next(firing.trigger, *at));
        for at in slots.take(count) {
            let why = format!("schedule {} fires", firing.name);
            next.push((
                at,
                entry(at.to_string(), "scheduled", &row, &json!(firing.name), why),
            ));
        }
    }
    next.sort_by_key(|(at, _)| *at);
    Ok(next.into_iter().take(3).map(|(_, entry)| entry).collect())
}

/// Each schedule trigger by name with its next firing after `now`, its fixed key, the live task
/// that key names, which a firing wakes or coalesces into, and its last firing.
pub fn schedules(
    db: &Connection,
    schedules: &[(String, Trigger)],
    now: Timestamp,
) -> rusqlite::Result<Value> {
    let listed = firings(db, schedules, now)?.into_iter().map(|firing| {
        let (task, task_state) = firing.task.unzip();
        let mut entry = json!({
            "trigger": firing.name,
            "workflow": firing.trigger.workflow,
            "next": firing.next.map(|next| next.to_string()),
            "key": firing.key,
            "task": task,
            "task_state": task_state,
        });
        let last = last_firing::of(db, firing.name)?;
        for (field, value) in last.as_object().into_iter().flatten() {
            entry[field] = value.clone();
        }
        Ok(entry)
    });
    listed
        .collect::<rusqlite::Result<Vec<Value>>>()
        .map(Value::from)
}

struct Firing<'a> {
    name: &'a str,
    trigger: &'a Trigger,
    next: Option<Timestamp>,
    key: Option<String>,
    /// The live task the fixed key names, and its state.
    task: Option<(i64, String)>,
    /// That task's title.
    title: Option<String>,
}

fn firings<'a>(
    db: &Connection,
    schedules: &'a [(String, Trigger)],
    now: Timestamp,
) -> rusqlite::Result<Vec<Firing<'a>>> {
    let mut live = db.prepare(&format!(
        "SELECT id, state, {TITLE} FROM tasks
         WHERE key = ?1 AND state NOT IN ('done', 'failed', 'dropped') ORDER BY id DESC LIMIT 1"
    ))?;
    let mut firings = Vec::new();
    for (name, trigger) in schedules {
        let key = trigger.key.as_ref().map(|key| format!("schedule:{key}"));
        let (task, title) = match &key {
            Some(key) => live
                .query_row([key], |row| {
                    Ok((Some((row.get(0)?, row.get(1)?)), row.get(2)?))
                })
                .optional()?
                .unwrap_or_default(),
            None => (None, None),
        };
        firings.push(Firing {
            name,
            trigger,
            next: schedule::next(trigger, now),
            key,
            task,
            title,
        });
    }
    Ok(firings)
}

/// `back_early` as the object it is stored as.
pub(super) fn parse_back_early(item: &mut Value) {
    if let Some(back) = item["back_early"].as_str() {
        item["back_early"] = serde_json::from_str(back).unwrap_or(Value::Null);
    }
}
