//! A person's writes to a batch's runbook, from `priory runbook`: each is checked against this
//! machine's state, then published on the log for every runner to fold.

use super::fold::{self, step_id};
use herdr_bus::Message;
use priory_factory::factory::Factory;
use priory_intake::intake::{
    RUNBOOK_DONE, RUNBOOK_GATE, RUNBOOK_NOTE, RUNBOOK_ORDER, RUNBOOK_STEP,
};
use rusqlite::{Connection, OptionalExtension};
use serde_json::{Value, json};

/// Where `priory runbook move` puts a step.
pub enum Move {
    Top,
    Before(String),
    After(String),
}

/// The fields of an operational step that `add` and `edit` set; none keeps the current one.
#[derive(Default)]
pub struct Fields {
    pub kind: Option<String>,
    pub title: Option<String>,
    pub environment: Option<String>,
    pub command: Option<String>,
}

/// Batch `batch`'s runbook as a person on this machine writes it.
pub struct Runbook<'a> {
    factory: &'a Factory,
    db: &'a Connection,
    batch: String,
    by: String,
}

const SENT: &str = "every runner applies it as it reads the log";

impl<'a> Runbook<'a> {
    /// The runbook of batch `batch`, a key such as `batch:2026-11-21-1` or a batch id here.
    pub fn of(
        factory: &'a Factory,
        db: &'a Connection,
        batch: &str,
        by: &str,
    ) -> Result<Self, String> {
        let batch = key(db, batch)?;
        Ok(Self {
            factory,
            db,
            batch,
            by: by.to_owned(),
        })
    }

    /// Adds an operational step at `place`: `None` last, `Some(None)` first, or after a step.
    pub fn add(&self, fields: Fields, place: Option<Option<String>>) -> Result<String, String> {
        if fields.title.is_none() {
            return Err("a new step needs a title".to_owned());
        }
        let steps = self.steps()?;
        let id = next_id(&steps, "s");
        let after = match place {
            None => steps
                .last()
                .map(|step| step["id"].clone())
                .unwrap_or(Value::Null),
            Some(None) => Value::Null,
            Some(Some(after)) => json!(self.find(&steps, &after)?["id"]),
        };
        let mut data = self.step_data(&id, fields.kind.as_deref().unwrap_or("command"), &fields);
        data["after"] = after;
        self.send(RUNBOOK_STEP, data)?;
        Ok(format!("step {id} added to {}: {SENT}", self.batch))
    }

    /// Changes the fields `fields` sets of operational step `step`, which keeps its place.
    pub fn edit(&self, step: &str, fields: Fields) -> Result<String, String> {
        let steps = self.steps()?;
        let current = self.operational(&steps, step)?;
        let kept = |field: Option<String>, name: &str| {
            field.or_else(|| current[name].as_str().map(str::to_owned))
        };
        let fields = Fields {
            kind: kept(fields.kind, "operation"),
            title: kept(fields.title, "title"),
            environment: kept(fields.environment, "environment"),
            command: kept(fields.command, "command"),
        };
        let data = self.step_data(step, fields.kind.as_deref().unwrap_or("command"), &fields);
        self.send(RUNBOOK_STEP, data)?;
        Ok(format!("step {step} of {} edited: {SENT}", self.batch))
    }

    /// Removes operational step `step`, with its gates.
    pub fn remove(&self, step: &str) -> Result<String, String> {
        self.operational(&self.steps()?, step)?;
        self.send(RUNBOOK_STEP, json!({ "step": step }))?;
        Ok(format!("step {step} of {} removed: {SENT}", self.batch))
    }

    /// Moves step `step`, of either kind, to `to`.
    pub fn shift(&self, step: &str, to: Move) -> Result<String, String> {
        let steps = self.steps()?;
        self.find(&steps, step)?;
        let mut order: Vec<String> = steps
            .iter()
            .filter_map(|other| other["id"].as_str())
            .filter(|other| *other != step)
            .map(str::to_owned)
            .collect();
        let at = match &to {
            Move::Top => 0,
            Move::Before(other) | Move::After(other) => {
                let at = order
                    .iter()
                    .position(|id| id == other)
                    .ok_or_else(|| self.missing(other))?;
                at + usize::from(matches!(to, Move::After(_)))
            }
        };
        order.insert(at, step.to_owned());
        self.send(RUNBOOK_ORDER, json!({ "steps": order }))?;
        Ok(format!("step {step} of {} moved: {SENT}", self.batch))
    }

    /// Makes step `step` wait on step `after`, at its `moment`: `start` or `merge`.
    pub fn gate(&self, step: &str, after: &str, moment: &str) -> Result<String, String> {
        let steps = self.steps()?;
        self.find(&steps, step)?;
        self.find(&steps, after)?;
        let gates = fold::gates(self.db, &self.batch).map_err(|error| error.to_string())?;
        if fold::loops(&gates, step, after) {
            return Err(format!(
                "step {after} already waits on step {step}: a gate cannot close a loop"
            ));
        }
        let data = json!({ "step": step, "after": after, "moment": moment });
        self.send(RUNBOOK_GATE, data)?;
        Ok(format!(
            "step {step} of {} waits on step {after}: {SENT}",
            self.batch
        ))
    }

    /// Removes the gate that makes step `step` wait on step `after`.
    pub fn ungate(&self, step: &str, after: &str) -> Result<String, String> {
        let gates = fold::gates(self.db, &self.batch).map_err(|error| error.to_string())?;
        if !gates.contains(&(step.to_owned(), after.to_owned())) {
            return Err(format!(
                "step {step} of {} does not wait on step {after}",
                self.batch
            ));
        }
        let data = json!({ "step": step, "after": after, "remove": true });
        self.send(RUNBOOK_GATE, data)?;
        Ok(format!(
            "step {step} of {} no longer waits on step {after}: {SENT}",
            self.batch
        ))
    }

    /// Marks operational step `step` done, with the version a deploy shipped.
    pub fn done(&self, step: &str, version: Option<&str>) -> Result<String, String> {
        let steps = self.steps()?;
        if self.operational(&steps, step)?["status"] == "done" {
            return Err(format!("step {step} of {} is done already", self.batch));
        }
        self.send(RUNBOOK_DONE, json!({ "step": step, "version": version }))?;
        Ok(format!("step {step} of {} done: {SENT}", self.batch))
    }

    /// Writes a new note.
    pub fn note(&self, text: &str) -> Result<String, String> {
        let notes = self.show()?["notes"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        let id = next_id(&notes, "n");
        self.send(RUNBOOK_NOTE, json!({ "note": id, "text": text }))?;
        Ok(format!("note {id} added to {}: {SENT}", self.batch))
    }

    /// Removes note `note`.
    pub fn unnote(&self, note: &str) -> Result<String, String> {
        let notes = self.show()?["notes"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        if !notes.iter().any(|other| other["id"] == note) {
            return Err(format!("{} has no note {note}", self.batch));
        }
        self.send(RUNBOOK_NOTE, json!({ "note": note }))?;
        Ok(format!("note {note} of {} removed: {SENT}", self.batch))
    }

    fn show(&self) -> Result<Value, String> {
        super::show(self.db, &self.batch).map_err(|error| error.to_string())
    }

    fn steps(&self) -> Result<Vec<Value>, String> {
        Ok(self.show()?["steps"]
            .as_array()
            .cloned()
            .unwrap_or_default())
    }

    fn find<'s>(&self, steps: &'s [Value], id: &str) -> Result<&'s Value, String> {
        steps
            .iter()
            .find(|step| step["id"] == id)
            .ok_or_else(|| self.missing(id))
    }

    fn missing(&self, id: &str) -> String {
        format!(
            "{} has no step {id} here: `priory runbook show {}` lists its steps",
            self.batch, self.batch
        )
    }

    fn operational<'s>(&self, steps: &'s [Value], id: &str) -> Result<&'s Value, String> {
        let step = self.find(steps, id)?;
        if step["kind"] == "stack" {
            return Err(format!(
                "step {id} of {} is a stack step: its pull requests say how it stands",
                self.batch
            ));
        }
        Ok(step)
    }

    fn step_data(&self, id: &str, kind: &str, fields: &Fields) -> Value {
        json!({
            "step": id,
            "kind": kind,
            "title": fields.title,
            "environment": fields.environment,
            "command": fields.command,
        })
    }

    /// Publishes `data` as a message of `kind`, once the fold would apply it.
    fn send(&self, kind: &str, mut data: Value) -> Result<(), String> {
        data["batch"] = json!(self.batch);
        data["by"] = json!(self.by);
        data["runner"] = json!(publisher(self.db).map_err(|error| error.to_string())?);
        let known = |runner: &str| self.factory.runners.contains_key(runner);
        fold::parse(kind, &data, &known)?;
        crate::link::refuse_while_unreachable(self.db)?;
        let message = Message::new(kind, data).subject(self.batch.clone());
        crate::runners::publish(self.factory.log(), &message).map_err(|why| why.said("runbook"))
    }
}

/// The batch key `batch` names: itself, or the key of batch id `batch` here.
pub fn key(db: &Connection, batch: &str) -> Result<String, String> {
    if let Ok(id) = batch.parse::<i64>() {
        return db
            .query_row("SELECT key FROM batches WHERE id = ?1", [id], |row| {
                row.get(0)
            })
            .optional()
            .map_err(|error| error.to_string())?
            .ok_or_else(|| format!("there is no batch {id} here"));
    }
    if fold::batch_key(batch) {
        return Ok(batch.to_owned());
    }
    Err(format!(
        "{batch} is not a batch key such as batch:2026-11-21-1, nor a batch id here"
    ))
}

/// The runner that publishes from this state file: none on a view-only machine or a lone runner.
fn publisher(db: &Connection) -> rusqlite::Result<Option<String>> {
    let viewing = db
        .query_row("SELECT 1 FROM view_only", [], |_| Ok(()))
        .optional()?
        .is_some();
    Ok(crate::runners::me(db)?.filter(|_| !viewing))
}

/// The next free id `<prefix><n>` after every such id of `items`.
fn next_id(items: &[Value], prefix: &str) -> String {
    let highest = items
        .iter()
        .filter_map(|item| {
            item["id"]
                .as_str()?
                .strip_prefix(prefix)?
                .parse::<u64>()
                .ok()
        })
        .max()
        .unwrap_or(0);
    let id = format!("{prefix}{}", highest + 1);
    debug_assert!(step_id(&id));
    id
}
