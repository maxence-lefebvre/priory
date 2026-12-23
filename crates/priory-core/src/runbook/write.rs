//! A person's writes to a runbook, from `priory runbook`: each is checked against this machine's
//! state, then published on the log for every runner to fold.

use super::fold::{self, minted};
use herdr_bus::Message;
use priory_factory::factory::Factory;
use priory_intake::intake::{
    RUNBOOK_CLOSED, RUNBOOK_DONE, RUNBOOK_GATE, RUNBOOK_NOTE, RUNBOOK_OPENED, RUNBOOK_ORDER,
    RUNBOOK_STEP,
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
    /// The pull request of a `pull_request` step, such as `github:acme/shop#301`.
    pub pull_request: Option<String>,
}

/// Runbook `batch`, a batch's or a standalone one, as a person on this machine writes it.
pub struct Runbook<'a> {
    factory: &'a Factory,
    db: &'a Connection,
    batch: String,
    by: String,
}

const SENT: &str = "every runner applies it as it reads the log";

impl<'a> Runbook<'a> {
    /// The runbook `batch` names: a key such as `batch:2026-11-21-1` or `runbook:invoice-review`,
    /// a batch id here, or a standalone runbook's slug. A standalone runbook must be open here.
    pub fn of(
        factory: &'a Factory,
        db: &'a Connection,
        batch: &str,
        by: &str,
    ) -> Result<Self, String> {
        let batch = key(db, batch)?;
        if fold::runbook_key(&batch) {
            let shown = super::show(db, &batch).map_err(|error| error.to_string())?;
            if shown.is_null() {
                return Err(format!("there is no runbook {batch} here"));
            }
            if !shown["runbook"]["closed"].is_null() {
                return Err(format!(
                    "{batch} is closed: `priory runbook new --key {}` reopens it",
                    &batch["runbook:".len()..]
                ));
            }
        }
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
        // Last after an operational step goes without `after`, so adds that race land in log order.
        let after = match place {
            None => steps
                .last()
                .filter(|step| step["kind"] == "stack")
                .map(|step| step["id"].clone()),
            Some(None) => Some(Value::Null),
            Some(Some(after)) => Some(json!(self.find(&steps, &after)?["id"])),
        };
        let mut data = self.step_data(fields.kind.as_deref().unwrap_or("command"), &fields);
        if let Some(after) = after {
            data["after"] = after;
        }
        let id = minted("s", self.send(RUNBOOK_STEP, data)?);
        Ok(format!("step {id} added to {}: {SENT}", self.batch))
    }

    /// Changes the fields `fields` sets of operational step `step`, which keeps its place.
    pub fn edit(&self, step: &str, fields: Fields) -> Result<String, String> {
        let steps = self.steps()?;
        let current = self.operational(&steps, step)?;
        let kept = |field: Option<String>, name: &str| {
            field.or_else(|| current[name].as_str().map(str::to_owned))
        };
        // The title shown may be the pull request's: keep the one the step holds, if any.
        let stored: Option<String> = self
            .db
            .query_row(
                "SELECT title FROM runbook_steps WHERE batch = ?1 AND id = ?2",
                [&self.batch, step],
                |row| row.get(0),
            )
            .optional()
            .map_err(|error| error.to_string())?;
        let fields = Fields {
            kind: kept(fields.kind, "operation"),
            title: fields.title.or(stored).filter(|title| !title.is_empty()),
            environment: kept(fields.environment, "environment"),
            command: kept(fields.command, "command"),
            pull_request: kept(fields.pull_request, "pull_request"),
        };
        let mut data = self.step_data(fields.kind.as_deref().unwrap_or("command"), &fields);
        data["step"] = json!(step);
        self.send(RUNBOOK_STEP, data)?;
        Ok(format!("step {step} of {} edited: {SENT}", self.batch))
    }

    /// Removes operational step `step`, with its gates.
    pub fn remove(&self, step: &str) -> Result<String, String> {
        self.operational(&self.steps()?, step)?;
        self.send(RUNBOOK_STEP, json!({ "step": step, "remove": true }))?;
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
        let id = minted("n", self.send(RUNBOOK_NOTE, json!({ "text": text }))?);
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
        self.send(RUNBOOK_NOTE, json!({ "note": note, "remove": true }))?;
        Ok(format!("note {note} of {} removed: {SENT}", self.batch))
    }

    /// Closes this standalone runbook, with why.
    pub fn close(&self, reason: Option<&str>) -> Result<String, String> {
        if !fold::runbook_key(&self.batch) {
            return Err(format!(
                "{} is a batch's runbook: it ends with its batch",
                self.batch
            ));
        }
        self.send(RUNBOOK_CLOSED, json!({ "reason": reason }))?;
        Ok(format!("{} closed: {SENT}", self.batch))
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

    fn step_data(&self, kind: &str, fields: &Fields) -> Value {
        let mut data = json!({
            "kind": kind,
            "title": fields.title,
            "environment": fields.environment,
            "command": fields.command,
        });
        if let Some(pull) = &fields.pull_request {
            data["pull_request"] = json!(pull);
        }
        data
    }

    /// Publishes `data` as a message of `kind`, once the fold would apply it, and returns its id.
    fn send(&self, kind: &str, mut data: Value) -> Result<uuid::Uuid, String> {
        let field = if fold::runbook_key(&self.batch) {
            "runbook"
        } else {
            "batch"
        };
        data[field] = json!(self.batch);
        data["by"] = json!(self.by);
        data["runner"] = json!(publisher(self.db).map_err(|error| error.to_string())?);
        let message = Message::new(kind, data).subject(self.batch.clone());
        let known = |runner: &str| self.factory.runners.contains_key(runner);
        fold::parse(kind, &message.data, message.id, &known)?;
        crate::link::refuse_while_unreachable(self.db)?;
        crate::runners::publish(self.factory.log(), &message).map_err(|why| why.said("runbook"))?;
        Ok(message.id)
    }
}

/// What `priory runbook new` names of a runbook: its title, its slug, and the issue it works on.
pub struct Opening<'a> {
    pub title: &'a str,
    pub slug: Option<&'a str>,
    pub issue: Option<&'a str>,
}

/// Opens a standalone runbook titled `title`, keyed `runbook:<slug>`, and returns its key. Without
/// `slug`, the slug comes from the title, with `-2`, `-3` and on when it is taken here. A `slug`
/// open here takes the new title; one closed here reopens with its steps. A new runbook starts with
/// the steps `steps` reads, which it calls for a new runbook only. `lines` says whether the person
/// gave lines, which a known runbook refuses.
pub fn open(
    factory: &Factory,
    db: &Connection,
    by: &str,
    Opening { title, slug, issue }: Opening,
    lines: bool,
    steps: impl FnOnce() -> Result<Vec<Value>, String>,
) -> Result<String, String> {
    let key = match slug {
        Some(slug) => format!("runbook:{slug}"),
        None => free(db, &slugged(title))?,
    };
    if !fold::runbook_key(&key) {
        return Err(format!(
            "{key} is no runbook key: a slug of lowercase letters, digits and hyphens that starts \
             with a letter, at most 64 bytes"
        ));
    }
    let runbook = Runbook {
        factory,
        db,
        batch: key.clone(),
        by: by.to_owned(),
    };
    // A key this machine knows retitles or reopens; any other opens a new runbook, which the fold
    // refuses if another open took the key first.
    let known = !super::show(db, &key)
        .map_err(|error| error.to_string())?
        .is_null();
    let mut data = json!({ "title": title, "issue": issue });
    if known {
        if lines {
            return Err(format!(
                "{key} exists, and a reopen keeps its steps: `priory runbook add` adds one"
            ));
        }
        data["known"] = json!(true);
    } else {
        let steps = steps()?;
        if !steps.is_empty() {
            data["steps"] = json!(steps);
        }
    }
    runbook.send(RUNBOOK_OPENED, data)?;
    Ok(key)
}

/// A slug of `title`: its lowercase letters and digits, each other run a hyphen, from its first
/// letter, at most 60 bytes so a `-2` still fits.
fn slugged(title: &str) -> String {
    let mut slug = String::new();
    for char in title.chars().map(|char| char.to_ascii_lowercase()) {
        if char.is_ascii_lowercase() || (char.is_ascii_digit() && !slug.is_empty()) {
            slug.push(char);
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    slug.truncate(60);
    let slug = slug.trim_end_matches('-');
    if slug.is_empty() {
        "runbook".to_owned()
    } else {
        slug.to_owned()
    }
}

/// `runbook:<slug>`, or with the first suffix from `-2` that no runbook here has.
fn free(db: &Connection, slug: &str) -> Result<String, String> {
    let taken = |key: &str| {
        db.query_row("SELECT 1 FROM runbooks WHERE key = ?1", [key], |_| Ok(()))
            .optional()
            .map(|row| row.is_some())
            .map_err(|error| error.to_string())
    };
    let key = format!("runbook:{slug}");
    if !taken(&key)? {
        return Ok(key);
    }
    for at in 2.. {
        let key = format!("runbook:{slug}-{at}");
        if !taken(&key)? {
            return Ok(key);
        }
    }
    unreachable!("some suffix is free")
}

/// The runbook key `batch` names: itself, the key of batch id `batch` here, or `runbook:<slug>` for
/// a slug.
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
    if fold::batch_key(batch) || fold::runbook_key(batch) {
        return Ok(batch.to_owned());
    }
    let slug = format!("runbook:{batch}");
    if fold::runbook_key(&slug) {
        return Ok(slug);
    }
    Err(format!(
        "{batch} is not a batch key such as batch:2026-11-21-1, a runbook key such as \
         runbook:invoice-review, nor a batch id here"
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
