//! A person's writes to a runbook, from `priory runbook`: each is checked against this machine's
//! state, then published on the log for every runner to fold.

use super::fold::{self, minted};
use herdr_bus::Message;
use priory_factory::factory::EventLog;
use priory_intake::intake::{
    RUNBOOK_CLOSED, RUNBOOK_DONE, RUNBOOK_GATE, RUNBOOK_NOTE, RUNBOOK_OPENED, RUNBOOK_ORDER,
    RUNBOOK_STEP,
};
use rusqlite::{Connection, OptionalExtension};
use serde_json::{Value, json};
use std::cell::Cell;
use uuid::Uuid;

/// The id of the message a write published, or tried to: the web view waits for this machine's
/// fold of it.
pub type Sent = Cell<Option<Uuid>>;

/// Why a write was not published: each tells the web view's answer.
#[derive(Debug)]
pub enum Refused {
    /// The runbook, or the step, gate or note it names, is not here: `404`.
    Missing(String),
    /// The fold would refuse the write: `422`.
    Invalid(String),
    /// Nothing reached the log, so a retry is safe: `503`.
    Unsent(String),
    /// The publish failed, after which the log may still hold the write: `504`.
    Unconfirmed(String),
}

impl From<Refused> for String {
    fn from(refused: Refused) -> String {
        match refused {
            Refused::Missing(why)
            | Refused::Invalid(why)
            | Refused::Unsent(why)
            | Refused::Unconfirmed(why) => why,
        }
    }
}

type Done = Result<String, Refused>;

fn invalid(why: impl Into<String>) -> Refused {
    Refused::Invalid(why.into())
}

fn unsent(error: impl ToString) -> Refused {
    Refused::Unsent(error.to_string())
}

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
    log: &'a EventLog,
    runners: &'a [String],
    db: &'a Connection,
    batch: String,
    by: String,
    sent: Sent,
}

const SENT: &str = "every runner applies it as it reads the log";

impl<'a> Runbook<'a> {
    /// The runbook `batch` names: a key such as `batch:2026-11-21-1` or `runbook:invoice-review`,
    /// a batch id here, or a standalone runbook's slug. A standalone runbook must be open here. It
    /// publishes on `log`, from one of `runners`, the factory's.
    pub fn of(
        log: &'a EventLog,
        runners: &'a [String],
        db: &'a Connection,
        batch: &str,
        by: &str,
    ) -> Result<Self, Refused> {
        let batch = key(db, batch).map_err(Refused::Missing)?;
        if fold::runbook_key(&batch) {
            let shown = super::show(db, &batch).map_err(unsent)?;
            if shown.is_null() {
                return Err(Refused::Missing(format!(
                    "there is no runbook {batch} here"
                )));
            }
            if !shown["runbook"]["closed"].is_null() {
                return Err(invalid(format!(
                    "{batch} is closed: `priory runbook new --key {}` reopens it",
                    &batch["runbook:".len()..]
                )));
            }
        }
        Ok(Self {
            log,
            runners,
            db,
            batch,
            by: by.to_owned(),
            sent: Sent::default(),
        })
    }

    /// The id of the message the last write published, or tried to once the log may hold it.
    pub fn sent(&self) -> Option<Uuid> {
        self.sent.get()
    }

    /// Adds an operational step at `place`: `None` last, `Some(None)` first, or after a step. It
    /// refuses a pull request the runbook already has. It returns the new step's id, and what the
    /// CLI prints.
    pub fn add(
        &self,
        fields: Fields,
        place: Option<Option<String>>,
    ) -> Result<(String, String), Refused> {
        if fields.title.is_none() && fields.pull_request.is_none() {
            return Err(invalid("a new step needs a title"));
        }
        let steps = self.steps()?;
        if let Some(pull) = &fields.pull_request {
            self.unlisted(&steps, pull)?;
        }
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
        let said = format!("step {id} added to {}: {SENT}", self.batch);
        Ok((id, said))
    }

    /// Changes the fields `fields` sets of operational step `step`, which keeps its place.
    pub fn edit(&self, step: &str, fields: Fields) -> Done {
        let steps = self.steps()?;
        let current = self.operational(&steps, step)?;
        // A field left out keeps its value, and one sent empty clears it.
        let kept = |field: Option<String>, name: &str| match field {
            Some(text) if text.trim().is_empty() => None,
            Some(text) => Some(text),
            None => current[name].as_str().map(str::to_owned),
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
            .map_err(unsent)?;
        let kind = kept(fields.kind, "operation");
        // A step that stops naming a pull request drops the one it named.
        let pull_request = match kind.as_deref() {
            Some("pull_request") => kept(fields.pull_request, "pull_request"),
            _ => fields.pull_request,
        };
        let fields = Fields {
            kind,
            title: fields.title.or(stored).filter(|title| !title.is_empty()),
            environment: kept(fields.environment, "environment"),
            command: kept(fields.command, "command"),
            pull_request,
        };
        let mut data = self.step_data(fields.kind.as_deref().unwrap_or("command"), &fields);
        data["step"] = json!(step);
        self.send(RUNBOOK_STEP, data)?;
        Ok(format!("step {step} of {} edited: {SENT}", self.batch))
    }

    /// Removes operational step `step`, with its gates.
    pub fn remove(&self, step: &str) -> Done {
        self.operational(&self.steps()?, step)?;
        self.send(RUNBOOK_STEP, json!({ "step": step, "remove": true }))?;
        Ok(format!("step {step} of {} removed: {SENT}", self.batch))
    }

    /// Moves step `step`, of either kind, to `to`. The message names the one move, which the fold
    /// places in the order it holds, so a move made at the same time elsewhere keeps its place too.
    /// It carries the order this machine sees, with the move made, for a release that reads only that.
    pub fn shift(&self, step: &str, to: Move) -> Done {
        let steps = self.steps()?;
        self.find(&steps, step)?;
        let mut order: Vec<String> = steps
            .iter()
            .filter_map(|other| other["id"].as_str())
            .filter(|other| *other != step)
            .map(str::to_owned)
            .collect();
        let (at, mut data) = match &to {
            Move::Top => (0, json!({ "top": true })),
            Move::Before(other) | Move::After(other) => {
                if other == step {
                    return Err(invalid(format!("step {step} cannot move beside itself")));
                }
                let at = order
                    .iter()
                    .position(|id| id == other)
                    .ok_or_else(|| self.missing(other))?;
                let after = matches!(to, Move::After(_));
                let field = if after { "after" } else { "before" };
                (at + usize::from(after), json!({ field: other }))
            }
        };
        order.insert(at, step.to_owned());
        data["step"] = json!(step);
        data["steps"] = json!(order);
        self.send(RUNBOOK_ORDER, data)?;
        Ok(format!("step {step} of {} moved: {SENT}", self.batch))
    }

    /// Makes step `step` wait on step `after`, at its `moment`: `start` or `merge`.
    pub fn gate(&self, step: &str, after: &str, moment: &str) -> Done {
        let steps = self.steps()?;
        self.find(&steps, step)?;
        self.find(&steps, after)?;
        let gates = fold::gates(self.db, &self.batch).map_err(unsent)?;
        if fold::loops(&gates, step, after) {
            return Err(invalid(format!(
                "step {after} already waits on step {step}: a gate cannot close a loop"
            )));
        }
        let data = json!({ "step": step, "after": after, "moment": moment });
        self.send(RUNBOOK_GATE, data)?;
        Ok(format!(
            "step {step} of {} waits on step {after}: {SENT}",
            self.batch
        ))
    }

    /// Removes the gate that makes step `step` wait on step `after`.
    pub fn ungate(&self, step: &str, after: &str) -> Done {
        let gates = fold::gates(self.db, &self.batch).map_err(unsent)?;
        if !gates.contains(&(step.to_owned(), after.to_owned())) {
            return Err(Refused::Missing(format!(
                "step {step} of {} does not wait on step {after}",
                self.batch
            )));
        }
        let data = json!({ "step": step, "after": after, "remove": true });
        self.send(RUNBOOK_GATE, data)?;
        Ok(format!(
            "step {step} of {} no longer waits on step {after}: {SENT}",
            self.batch
        ))
    }

    /// Marks operational step `step` done, with the version a deploy shipped.
    pub fn done(&self, step: &str, version: Option<&str>) -> Done {
        if self.marked(step)? {
            return Err(invalid(format!(
                "step {step} of {} is done already",
                self.batch
            )));
        }
        self.send(RUNBOOK_DONE, json!({ "step": step, "version": version }))?;
        Ok(format!("step {step} of {} done: {SENT}", self.batch))
    }

    /// Unmarks operational step `step`, which a person marked done by mistake.
    pub fn undo(&self, step: &str) -> Done {
        if !self.marked(step)? {
            return Err(invalid(format!(
                "step {step} of {} is not marked done",
                self.batch
            )));
        }
        self.send(RUNBOOK_DONE, json!({ "step": step, "undo": true }))?;
        Ok(format!(
            "step {step} of {} is to do again: {SENT}",
            self.batch
        ))
    }

    /// Whether a person marked operational step `step` done.
    fn marked(&self, step: &str) -> Result<bool, Refused> {
        Ok(!self.operational(&self.steps()?, step)?["done_at"].is_null())
    }

    /// Writes a new note, and returns its id and what the CLI prints.
    pub fn note(&self, text: &str) -> Result<(String, String), Refused> {
        let id = minted("n", self.send(RUNBOOK_NOTE, json!({ "text": text }))?);
        let said = format!("note {id} added to {}: {SENT}", self.batch);
        Ok((id, said))
    }

    /// Removes note `note`.
    pub fn unnote(&self, note: &str) -> Done {
        let notes = self.show()?["notes"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        if !notes.iter().any(|other| other["id"] == note) {
            return Err(Refused::Missing(format!(
                "{} has no note {note}",
                self.batch
            )));
        }
        self.send(RUNBOOK_NOTE, json!({ "note": note, "remove": true }))?;
        Ok(format!("note {note} of {} removed: {SENT}", self.batch))
    }

    /// Closes this standalone runbook, with why.
    pub fn close(&self, reason: Option<&str>) -> Done {
        if !fold::runbook_key(&self.batch) {
            return Err(invalid(format!(
                "{} is a batch's runbook: it ends with its batch",
                self.batch
            )));
        }
        self.send(RUNBOOK_CLOSED, json!({ "reason": reason }))?;
        Ok(format!("{} closed: {SENT}", self.batch))
    }

    fn show(&self) -> Result<Value, Refused> {
        super::show(self.db, &self.batch).map_err(unsent)
    }

    fn steps(&self) -> Result<Vec<Value>, Refused> {
        Ok(self.show()?["steps"]
            .as_array()
            .cloned()
            .unwrap_or_default())
    }

    fn find<'s>(&self, steps: &'s [Value], id: &str) -> Result<&'s Value, Refused> {
        steps
            .iter()
            .find(|step| step["id"] == id)
            .ok_or_else(|| self.missing(id))
    }

    fn missing(&self, id: &str) -> Refused {
        Refused::Missing(format!(
            "{} has no step {id} here: `priory runbook show {}` lists its steps",
            self.batch, self.batch
        ))
    }

    /// Refuses pull request `pull` when a step of `steps` already names it, in any case, as the
    /// paste refuses a list that names one twice.
    fn unlisted(&self, steps: &[Value], pull: &str) -> Result<(), Refused> {
        let named = |step: &&Value| {
            step["pull_requests"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|named| named["pull_request"].as_str())
                .any(|named| named.eq_ignore_ascii_case(pull))
        };
        match steps.iter().find(named) {
            Some(step) => Err(invalid(format!(
                "{} already has {}, at step {}",
                self.batch,
                pull.trim_start_matches("github:"),
                step["position"]
            ))),
            None => Ok(()),
        }
    }

    fn operational<'s>(&self, steps: &'s [Value], id: &str) -> Result<&'s Value, Refused> {
        let step = self.find(steps, id)?;
        if step["kind"] == "stack" {
            return Err(invalid(format!(
                "step {id} of {} is a stack step: its pull requests say how it stands",
                self.batch
            )));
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
    fn send(&self, kind: &str, mut data: Value) -> Result<uuid::Uuid, Refused> {
        let field = if fold::runbook_key(&self.batch) {
            "runbook"
        } else {
            "batch"
        };
        data[field] = json!(self.batch);
        data["by"] = json!(self.by);
        data["runner"] = json!(publisher(self.db).map_err(unsent)?);
        let message = Message::new(kind, data).subject(self.batch.clone());
        let known = |runner: &str| self.runners.iter().any(|known| known == runner);
        fold::parse(kind, &message.data, message.id, &known).map_err(Refused::Invalid)?;
        crate::link::refuse_while_unreachable(self.db).map_err(Refused::Unsent)?;
        self.sent.set(Some(message.id));
        crate::runners::publish(self.log, &message).map_err(|unsent| match unsent {
            crate::runners::Unsent::Nothing(why) => Refused::Unsent(why),
            unconfirmed => Refused::Unconfirmed(unconfirmed.said("runbook")),
        })?;
        Ok(message.id)
    }
}

/// What `priory runbook new` names of a runbook: its title, its slug, the issue it works on, and
/// the key of the agent's task that opens it.
pub struct Opening<'a> {
    pub title: &'a str,
    pub slug: Option<&'a str>,
    pub issue: Option<&'a str>,
    pub task: Option<&'a str>,
}

/// A new runbook, as `POST /api/runbooks` and the agents' `runbook` tool take it: the flags and
/// lines of `priory runbook new`.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct New {
    pub title: String,
    pub key: Option<String>,
    pub issue: Option<String>,
    pub repo: Option<String>,
    #[serde(default)]
    pub lines: Vec<String>,
}

impl New {
    /// Opens this runbook by `by` on `log`, for `task` when an agent's task opens it.
    pub fn open(
        &self,
        log: (&EventLog, &[String]),
        db: &Connection,
        by: &str,
        task: Option<&str>,
    ) -> Done {
        self.open_sent(log, db, by, task, &Sent::default())
    }

    /// `open`, and the id of the message it published, or tried to, in `sent`.
    pub fn open_sent(
        &self,
        log: (&EventLog, &[String]),
        db: &Connection,
        by: &str,
        task: Option<&str>,
        sent: &Sent,
    ) -> Done {
        let opening = Opening {
            title: &self.title,
            slug: self.key.as_deref(),
            issue: self.issue.as_deref(),
            task,
        };
        let steps = || super::lines::steps(&self.lines, self.repo.as_deref());
        open(log, db, by, opening, !self.lines.is_empty(), steps, sent)
    }
}

/// Opens a standalone runbook titled `title`, keyed `runbook:<slug>`, and returns its key. Without
/// `slug`, the slug comes from the title, with `-2`, `-3` and on when it is taken here. A `slug`
/// open here takes the new title; one closed here reopens with its steps. A new runbook starts with
/// the steps `steps` reads, which it calls for a new runbook only. `lines` says whether the person
/// gave lines, which a known runbook refuses. `sent` gets the id of the message it published, or
/// tried to.
pub fn open(
    (log, runners): (&EventLog, &[String]),
    db: &Connection,
    by: &str,
    Opening {
        title,
        slug,
        issue,
        task,
    }: Opening,
    lines: bool,
    steps: impl FnOnce() -> Result<Vec<Value>, String>,
    sent: &Sent,
) -> Done {
    let key = match slug {
        Some(slug) => format!("runbook:{}", slug.strip_prefix("runbook:").unwrap_or(slug)),
        None => free(db, log, &slugged(title)).map_err(Refused::Unsent)?,
    };
    if !fold::runbook_key(&key) {
        return Err(invalid(format!(
            "{key} is no runbook key: a slug of lowercase letters, digits and hyphens that starts \
             with a letter, at most 64 bytes"
        )));
    }
    let runbook = Runbook {
        log,
        runners,
        db,
        batch: key.clone(),
        by: by.to_owned(),
        sent: Sent::default(),
    };
    // A key this machine knows retitles or reopens; any other opens a new runbook, which the fold
    // refuses if another open took the key first.
    let known = !super::show(db, &key).map_err(unsent)?.is_null();
    let mut data = json!({ "title": title, "issue": issue, "task": task });
    if known {
        if lines {
            return Err(invalid(format!(
                "{key} exists, and a reopen keeps its steps: `priory runbook add` adds one"
            )));
        }
        if issue.is_some() {
            return Err(invalid(format!(
                "{key} exists, and a retitle or a reopen keeps its issue: leave the issue out"
            )));
        }
        data["known"] = json!(true);
    } else {
        if slug.is_some()
            && openings(log)
                .map_err(unsent)?
                .iter()
                .any(|sent| sent["runbook"] == key)
        {
            return Err(invalid(format!(
                "{key} is being opened by a message on the log that is not read yet: pick another \
                 key, or retitle it once it shows"
            )));
        }
        let steps = steps().map_err(Refused::Invalid)?;
        if !steps.is_empty() {
            data["steps"] = json!(steps);
        }
    }
    let opened = runbook.send(RUNBOOK_OPENED, data);
    sent.set(runbook.sent());
    opened?;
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
fn free(db: &Connection, log: &EventLog, slug: &str) -> Result<String, String> {
    // An open the daemon has not folded yet holds its key too, such as a second `new` of one title.
    let opening: Vec<Value> = openings(log)?
        .into_iter()
        .map(|data| data["runbook"].clone())
        .collect();
    let taken = |key: &str| {
        db.query_row("SELECT 1 FROM runbooks WHERE key = ?1", [key], |_| Ok(()))
            .optional()
            .map(|row| row.is_some() || opening.contains(&json!(key)))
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

/// How many of the log's newest messages `free` reads for an open not folded yet.
const OPENING: usize = 500;

/// The data of each `opened` among the last `OPENING` messages on `log`, folded or not.
pub(crate) fn openings(log: &EventLog) -> Result<Vec<Value>, String> {
    Ok(priory_intake::log::open(log)
        .and_then(|log| log.messages(priory_intake::intake::OUTPUT, None, OPENING))
        .map_err(|error| error.to_string())?
        .into_iter()
        .filter(|stored| stored.message.kind == RUNBOOK_OPENED)
        .map(|stored| stored.message.data)
        .collect())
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
