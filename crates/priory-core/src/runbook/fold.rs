//! The `priory.runbook.*` messages: what each carries, and their fold into this state, on every
//! runner and view-only machine in log order (docs/reference/events.md#runbooks).

use herdr_bus::Message;
use priory_factory::factory::Factory;
use priory_intake::intake::{
    RUNBOOK_DONE, RUNBOOK_GATE, RUNBOOK_NOTE, RUNBOOK_ORDER, RUNBOOK_STEP,
};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::Value;
use std::collections::BTreeSet;

/// What an operational step is.
pub const KINDS: [&str; 6] = ["command", "apply", "migration", "flag", "deploy", "watch"];
/// What a gate holds of the step that waits: its start, or its merge.
pub const MOMENTS: [&str; 2] = ["start", "merge"];
const LONGEST_ORDER: usize = 500;

/// One runbook message, read.
#[derive(Debug, PartialEq)]
pub(super) struct Said {
    pub batch: String,
    pub by: String,
    pub write: Write,
}

#[derive(Debug, PartialEq)]
pub(super) enum Write {
    /// `step` none removes the step.
    Step {
        id: String,
        step: Option<Step>,
        place: Place,
    },
    /// `moment` none removes the gate.
    Gate {
        step: String,
        after: String,
        moment: Option<String>,
    },
    Done {
        step: String,
        version: Option<String>,
    },
    /// `text` none removes the note.
    Note {
        id: String,
        text: Option<String>,
    },
    Order(Vec<String>),
}

#[derive(Debug, PartialEq)]
pub(super) struct Step {
    pub kind: String,
    pub title: String,
    pub environment: Option<String>,
    pub command: Option<String>,
}

/// Where a step goes in the runbook's order.
#[derive(Debug, PartialEq)]
pub(super) enum Place {
    /// Where it is, or last when it is new.
    Keep,
    Top,
    After(String),
}

/// Whether `key` names a batch, such as `batch:2026-11-21-1`.
pub fn batch_key(key: &str) -> bool {
    key.len() <= 100
        && !key.chars().any(char::is_whitespace)
        && key
            .strip_prefix("batch:")
            .is_some_and(|rest| !rest.is_empty())
}

/// Whether `id` can name a step or a note: up to 64 visible characters.
pub fn step_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|char| char.is_ascii_graphic())
}

/// Reads a runbook message. Anyone can publish on the log, so a malformed one is refused, as is
/// one from a runner `known` says has no runner file.
pub(super) fn parse(
    kind: &str,
    data: &Value,
    known: &dyn Fn(&str) -> bool,
) -> Result<Said, String> {
    match &data["runner"] {
        Value::Null => {}
        Value::String(runner) if known(runner) => {}
        Value::String(runner) => return Err(format!("runner {runner} has no runner file")),
        _ => return Err("runner must be a string".to_owned()),
    }
    let text = |field: &str, longest: usize| -> Result<Option<String>, String> {
        match &data[field] {
            Value::Null => Ok(None),
            Value::String(text) if !text.trim().is_empty() && text.len() <= longest => {
                Ok(Some(text.clone()))
            }
            _ => Err(format!("{field} must be text of at most {longest} bytes")),
        }
    };
    let id = |field: &str| id_in(data, field);
    let batch = data["batch"]
        .as_str()
        .filter(|key| batch_key(key))
        .ok_or("no well-formed batch")?
        .to_owned();
    let by = text("by", 100)?.ok_or("no by")?;
    let write = match kind {
        RUNBOOK_STEP => {
            let id = id("step")?;
            let place = match data.get("after") {
                None => Place::Keep,
                Some(Value::Null) => Place::Top,
                Some(_) => Place::After(id_in(data, "after")?),
            };
            if place == Place::After(id.clone()) {
                return Err("a step cannot go after itself".to_owned());
            }
            let step = match text("title", 200)? {
                None => None,
                Some(title) => Some(Step {
                    kind: data["kind"]
                        .as_str()
                        .filter(|kind| KINDS.contains(kind))
                        .ok_or_else(|| format!("kind must be one of {}", KINDS.join(", ")))?
                        .to_owned(),
                    title,
                    environment: text("environment", 32)?,
                    command: text("command", 4000)?,
                }),
            };
            Write::Step { id, step, place }
        }
        RUNBOOK_GATE => {
            let (step, after) = (id("step")?, id("after")?);
            if step == after {
                return Err("a step cannot wait on itself".to_owned());
            }
            let moment = match data["remove"] {
                Value::Bool(true) => None,
                Value::Null | Value::Bool(false) => Some(
                    data["moment"]
                        .as_str()
                        .filter(|moment| MOMENTS.contains(moment))
                        .ok_or("moment must be start or merge")?
                        .to_owned(),
                ),
                _ => return Err("remove must be a boolean".to_owned()),
            };
            Write::Gate {
                step,
                after,
                moment,
            }
        }
        RUNBOOK_DONE => Write::Done {
            step: id("step")?,
            version: text("version", 64)?,
        },
        RUNBOOK_NOTE => Write::Note {
            id: id("note")?,
            text: text("text", 4000)?,
        },
        RUNBOOK_ORDER => {
            let steps = data["steps"].as_array().ok_or("steps must be a list")?;
            let ids: Vec<String> = steps
                .iter()
                .filter_map(|id| id.as_str().filter(|id| step_id(id)).map(str::to_owned))
                .collect();
            let unique: BTreeSet<&String> = ids.iter().collect();
            if ids.len() != steps.len() || unique.len() != ids.len() || ids.len() > LONGEST_ORDER {
                return Err(format!(
                    "steps must be at most {LONGEST_ORDER} different step ids"
                ));
            }
            Write::Order(ids)
        }
        _ => return Err(format!("{kind} is no runbook message")),
    };
    Ok(Said { batch, by, write })
}

fn id_in(data: &Value, field: &str) -> Result<String, String> {
    data[field]
        .as_str()
        .filter(|id| step_id(id))
        .map(str::to_owned)
        .ok_or_else(|| format!("no well-formed {field}"))
}

/// Applies a runbook message read from the log, or records it `refused`. `None` for any other
/// message.
pub(crate) fn handle(
    tx: &Transaction,
    factory: &Factory,
    message: &Message,
) -> rusqlite::Result<Option<()>> {
    let kind = message.kind.as_str();
    if ![
        RUNBOOK_STEP,
        RUNBOOK_GATE,
        RUNBOOK_DONE,
        RUNBOOK_NOTE,
        RUNBOOK_ORDER,
    ]
    .contains(&kind)
    {
        return Ok(None);
    }
    let known = |runner: &str| factory.runners.contains_key(runner);
    let applied = match parse(kind, &message.data, &known) {
        Ok(said) => apply(tx, &said, &message.time.to_string())?,
        Err(_) => false,
    };
    let outcome = if applied { "noted" } else { "refused" };
    crate::state::record(tx, message, None, outcome, None)?;
    Ok(Some(()))
}

/// Applies `said`, written at `time`. False when it names a step, gate or note that does not exist,
/// or a gate that would make a loop.
fn apply(tx: &Transaction, said: &Said, time: &str) -> rusqlite::Result<bool> {
    let batch = &said.batch;
    match &said.write {
        Write::Step {
            id,
            step: None,
            place: _,
        } => {
            let removed = tx.execute(
                "DELETE FROM runbook_steps WHERE batch = ?1 AND id = ?2",
                params![batch, id],
            )?;
            if removed == 0 {
                return Ok(false);
            }
            tx.execute(
                "DELETE FROM runbook_gates WHERE batch = ?1 AND (step = ?2 OR after = ?2)",
                params![batch, id],
            )?;
            let mut order = order(tx, batch)?;
            order.retain(|other| other != id);
            set_order(tx, batch, &order)?;
        }
        Write::Step {
            id,
            step: Some(step),
            place,
        } => {
            tx.execute(
                "INSERT INTO runbook_steps (batch, id, kind, title, environment, command, by, written)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                 ON CONFLICT (batch, id) DO UPDATE SET kind = excluded.kind, title = excluded.title,
                   environment = excluded.environment, command = excluded.command,
                   by = excluded.by, written = excluded.written",
                params![
                    batch,
                    id,
                    step.kind,
                    step.title,
                    step.environment,
                    step.command,
                    said.by,
                    time
                ],
            )?;
            let mut order = order(tx, batch)?;
            placed(&mut order, id, place);
            set_order(tx, batch, &order)?;
        }
        Write::Gate {
            step,
            after,
            moment: None,
        } => {
            let removed = tx.execute(
                "DELETE FROM runbook_gates WHERE batch = ?1 AND step = ?2 AND after = ?3",
                params![batch, step, after],
            )?;
            return Ok(removed == 1);
        }
        Write::Gate {
            step,
            after,
            moment: Some(moment),
        } => {
            if loops(&gates(tx, batch)?, step, after) {
                return Ok(false);
            }
            tx.execute(
                "INSERT INTO runbook_gates (batch, step, after, moment, by) VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT (batch, step, after) DO UPDATE SET moment = excluded.moment, by = excluded.by",
                params![batch, step, after, moment, said.by],
            )?;
        }
        Write::Done { step, version } => {
            let done = tx.execute(
                "UPDATE runbook_steps SET done_by = ?3, done_at = ?4, version = ?5
                 WHERE batch = ?1 AND id = ?2",
                params![batch, step, said.by, time, version],
            )?;
            return Ok(done == 1);
        }
        Write::Note { id, text: None } => {
            let removed = tx.execute(
                "DELETE FROM runbook_notes WHERE batch = ?1 AND id = ?2",
                params![batch, id],
            )?;
            return Ok(removed == 1);
        }
        Write::Note {
            id,
            text: Some(text),
        } => {
            tx.execute(
                "INSERT INTO runbook_notes (batch, id, text, by, written) VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT (batch, id) DO UPDATE SET text = excluded.text, by = excluded.by,
                   written = excluded.written",
                params![batch, id, text, said.by, time],
            )?;
        }
        Write::Order(steps) => set_order(tx, batch, steps)?,
    }
    Ok(true)
}

/// Moves `id` to `place` in `order`. A step placed after an id the order lacks goes last, after it.
fn placed(order: &mut Vec<String>, id: &str, place: &Place) {
    let at = order.iter().position(|other| other == id);
    match (place, at) {
        (Place::Keep, Some(_)) => return,
        (Place::Keep, None) => {
            order.push(id.to_owned());
            return;
        }
        _ => order.retain(|other| other != id),
    }
    match place {
        Place::After(after) => match order.iter().position(|other| other == after) {
            Some(at) => order.insert(at + 1, id.to_owned()),
            None => order.extend([after.clone(), id.to_owned()]),
        },
        _ => order.insert(0, id.to_owned()),
    }
}

/// Whether a gate `step` after `after` closes a loop: `after` already waits on `step`, through
/// `gates`, each `(step, after)`.
pub(super) fn loops(gates: &[(String, String)], step: &str, after: &str) -> bool {
    let mut seen = BTreeSet::new();
    let mut next = vec![after];
    while let Some(at) = next.pop() {
        if at == step {
            return true;
        }
        if seen.insert(at) {
            next.extend(
                gates
                    .iter()
                    .filter(|(waits, _)| waits == at)
                    .map(|(_, on)| on.as_str()),
            );
        }
    }
    false
}

/// The stored order of batch `batch`'s steps, which may lack its stack steps.
pub(super) fn order(db: &Connection, batch: &str) -> rusqlite::Result<Vec<String>> {
    let stored: Option<String> = db
        .query_row(
            "SELECT steps FROM runbook_orders WHERE batch = ?1",
            [batch],
            |row| row.get(0),
        )
        .optional()?;
    Ok(stored
        .and_then(|steps| serde_json::from_str(&steps).ok())
        .unwrap_or_default())
}

fn set_order(tx: &Transaction, batch: &str, steps: &[String]) -> rusqlite::Result<()> {
    tx.execute(
        "INSERT INTO runbook_orders (batch, steps) VALUES (?1, ?2)
         ON CONFLICT (batch) DO UPDATE SET steps = excluded.steps",
        params![batch, serde_json::to_string(steps).expect("ids serialize")],
    )?;
    Ok(())
}

/// Every gate of batch `batch`, as `(step, after)`.
pub(super) fn gates(db: &Connection, batch: &str) -> rusqlite::Result<Vec<(String, String)>> {
    db.prepare("SELECT step, after FROM runbook_gates WHERE batch = ?1 ORDER BY step, after")?
        .query_map([batch], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use serde_json::json;

    fn value() -> impl Strategy<Value = Value> {
        let leaf = prop_oneof![
            Just(Value::Null),
            any::<bool>().prop_map(Value::from),
            any::<i64>().prop_map(Value::from),
            "(batch:1|s[0-9]|e[0-9]|start|merge|migration|a|b| |[a-z: #/-]{0,10})"
                .prop_map(Value::from),
        ];
        leaf.prop_recursive(3, 32, 6, |inner| {
            prop_oneof![
                proptest::collection::vec(inner.clone(), 0..4).prop_map(Value::from),
                proptest::collection::btree_map(
                    "(batch|by|runner|step|after|kind|title|environment|command|moment|remove|version|note|text|steps)",
                    inner,
                    0..8
                )
                .prop_map(|map| Value::Object(map.into_iter().collect())),
            ]
        })
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(512))]

        #[test]
        fn a_runbook_message_of_any_shape_is_read_or_refused_without_panicking(data in value()) {
            let known = |runner: &str| runner == "a";
            for kind in [RUNBOOK_STEP, RUNBOOK_GATE, RUNBOOK_DONE, RUNBOOK_NOTE, RUNBOOK_ORDER] {
                let _ = parse(kind, &data, &known);
            }
        }
    }

    #[test]
    fn a_gate_that_closes_a_loop_is_refused_and_one_beside_it_is_not() {
        let gates =
            [("s3", "s2"), ("s2", "e1")].map(|(step, after)| (step.to_owned(), after.to_owned()));

        assert!(loops(&gates, "e1", "s3"), "e1 after s3 closes s3, s2, e1");
        assert!(loops(&gates, "s2", "s3"));
        assert!(!loops(&gates, "s4", "s3"));
        assert!(!loops(&gates, "s3", "e1"), "a second path to e1 is no loop");
    }

    #[test]
    fn a_gate_from_a_runner_without_a_file_or_on_itself_is_refused() {
        let known = |runner: &str| runner == "a";
        let gate = |runner: &str, after: &str| {
            json!({ "batch": "batch:1", "by": "ana", "runner": runner, "step": "s2",
                    "after": after, "moment": "start" })
        };

        assert!(parse(RUNBOOK_GATE, &gate("a", "s1"), &known).is_ok());
        assert_eq!(
            parse(RUNBOOK_GATE, &gate("c", "s1"), &known),
            Err("runner c has no runner file".to_owned())
        );
        assert!(parse(RUNBOOK_GATE, &gate("a", "s2"), &known).is_err());
    }

    #[test]
    fn a_step_placed_after_another_lands_after_it_and_keeps_its_place_when_edited() {
        let mut order = vec!["e1".to_owned(), "e2".to_owned()];

        placed(&mut order, "s1", &Place::After("e1".to_owned()));
        placed(&mut order, "s2", &Place::Top);
        placed(&mut order, "s1", &Place::Keep);
        placed(&mut order, "s3", &Place::After("e9".to_owned()));

        assert_eq!(order, ["s2", "e1", "s1", "e2", "e9", "s3"]);
    }
}
