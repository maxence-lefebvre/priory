//! The `priory.runbook.*` messages: what each carries, and their fold into this state, on every
//! runner and view-only machine in log order (docs/reference/events.md#runbooks).

use herdr_bus::Message;
use priory_factory::factory::Factory;
use priory_intake::intake::{
    RUNBOOK_CLOSED, RUNBOOK_DONE, RUNBOOK_GATE, RUNBOOK_NOTE, RUNBOOK_OPENED, RUNBOOK_ORDER,
    RUNBOOK_STEP,
};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::Value;
use std::collections::BTreeSet;
use uuid::Uuid;

/// What an operational step is. A `pull_request` step names one pull request, whose status the
/// inbox's events give.
pub const KINDS: [&str; 7] = [
    "command",
    "apply",
    "migration",
    "flag",
    "deploy",
    "watch",
    "pull_request",
];
/// What a gate holds of the step that waits: its start, or its merge.
pub const MOMENTS: [&str; 2] = ["start", "merge"];
const LONGEST_ORDER: usize = 500;
const TYPES: [&str; 7] = [
    RUNBOOK_STEP,
    RUNBOOK_GATE,
    RUNBOOK_DONE,
    RUNBOOK_NOTE,
    RUNBOOK_ORDER,
    RUNBOOK_OPENED,
    RUNBOOK_CLOSED,
];

/// One runbook message, read.
#[derive(Debug, PartialEq)]
pub(super) struct Said {
    /// The runbook's key: a batch's key, or a standalone runbook's `runbook:<slug>`.
    pub batch: String,
    pub by: String,
    pub write: Write,
}

#[derive(Debug, PartialEq)]
pub(super) enum Write {
    /// A new step, whose id comes from the message's id.
    Add {
        id: String,
        step: Step,
        place: Place,
    },
    /// New fields of an existing step, which keeps its place and when it was done.
    Edit {
        id: String,
        step: Step,
    },
    Remove {
        id: String,
    },
    /// `moment` none removes the gate.
    Gate {
        step: String,
        after: String,
        moment: Option<String>,
    },
    /// `undo` clears who marked it done, when, and its version.
    Done {
        step: String,
        version: Option<String>,
        undo: bool,
    },
    /// A new note, whose id comes from the message's id, or `text` none to remove one.
    Note {
        id: String,
        text: Option<String>,
    },
    /// The whole order, as the publisher saw it, and the one step it moves, if any. A move is placed
    /// in the order this machine holds when it folds, so two moves made at once both keep theirs.
    Order {
        steps: Vec<String>,
        moved: Option<(String, Spot)>,
    },
    /// Opens a new standalone runbook with its first steps, or, when `known`, retitles an open one
    /// or reopens a closed one with the steps it had.
    Open {
        known: bool,
        title: String,
        issue: Option<String>,
        task: Option<String>,
        /// The runner the message came from, none from a view-only machine.
        runner: Option<String>,
        steps: Vec<(String, Step)>,
    },
    Close {
        reason: Option<String>,
    },
}

#[derive(Debug, PartialEq)]
pub(super) struct Step {
    pub kind: String,
    /// Empty on a `pull_request` step that has none: the page shows the pull request's title.
    pub title: String,
    pub environment: Option<String>,
    pub command: Option<String>,
    /// The pull request of a `pull_request` step, such as `github:acme/shop#301`.
    pub pull_request: Option<String>,
}

/// Whether `resource` names a pull request: `github:`, `owner/name`, `#` and its number. Neither
/// part may be `.` or `..`, which would leave `repos/` in the intake's GitHub paths.
pub fn pull_request_key(resource: &str) -> bool {
    let Some((repo, number)) = resource
        .strip_prefix("github:")
        .and_then(|rest| rest.rsplit_once('#'))
    else {
        return false;
    };
    let name = |part: &str| {
        !part.is_empty()
            && part != "."
            && part != ".."
            && part.len() <= 100
            && part
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte))
    };
    repo.split_once('/')
        .is_some_and(|(owner, name_part)| name(owner) && name(name_part))
        && !number.is_empty()
        && number.len() <= 10
        && !number.starts_with('0')
        && number.bytes().all(|byte| byte.is_ascii_digit())
}

/// Where a new step goes in the runbook's order.
#[derive(Debug, PartialEq)]
pub(super) enum Place {
    Last,
    Top,
    After(String),
}

/// Where an order message moves its one step.
#[derive(Debug, PartialEq)]
pub(super) enum Spot {
    Top,
    Before(String),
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

/// Whether `key` names a runbook that no batch owns: `runbook:` and a slug of lowercase letters,
/// digits and hyphens that starts with a letter, at most 64 bytes.
pub fn runbook_key(key: &str) -> bool {
    key.strip_prefix("runbook:").is_some_and(|slug| {
        slug.len() <= 64
            && slug.starts_with(|char: char| char.is_ascii_lowercase())
            && slug
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
    })
}

/// Whether `id` can name a step or a note: up to 64 visible characters.
pub fn step_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|char| char.is_ascii_graphic())
}

/// The id of the step or note that message `message` adds: `prefix` and the last 6 hex digits of the
/// message's id, which a UUIDv7 draws at random. Every machine reads the same id from it.
pub(super) fn minted(prefix: &str, message: Uuid) -> String {
    let hex = message.simple().to_string();
    format!("{prefix}{}", &hex[hex.len() - 6..])
}

/// Whether `id` is shaped as an operational step's id: `s` and 6 hex digits, then for a step an
/// `opened` brought, `-` and its place. Any other id names a stack step, whose entries only the
/// machine holding the batch knows.
fn operational_id(id: &str) -> bool {
    let Some(rest) = id.strip_prefix('s') else {
        return false;
    };
    let (hex, place) = rest.split_once('-').unwrap_or((rest, "1"));
    hex.len() == 6
        && hex.bytes().all(|byte| byte.is_ascii_hexdigit())
        && !place.is_empty()
        && !place.starts_with('0')
        && place.len() <= 3
        && place.bytes().all(|byte| byte.is_ascii_digit())
}

/// Reads runbook message `message`. Anyone can publish on the log, so a malformed one is refused, as is
/// one from a runner `known` says has no runner file.
pub(super) fn parse(
    kind: &str,
    data: &Value,
    message: Uuid,
    known: &dyn Fn(&str) -> bool,
) -> Result<Said, String> {
    match &data["runner"] {
        Value::Null => {}
        Value::String(runner) if known(runner) => {}
        Value::String(runner) => return Err(format!("runner {runner} has no runner file")),
        _ => return Err("runner must be a string".to_owned()),
    }
    let text = |field: &str, longest: usize| text_in(data, field, longest);
    let id = |field: &str| id_in(data, field);
    let remove = match data["remove"] {
        Value::Bool(remove) => remove,
        Value::Null => false,
        _ => return Err("remove must be a boolean".to_owned()),
    };
    let named = |field: &str| !data[field].is_null();
    let standalone = [RUNBOOK_OPENED, RUNBOOK_CLOSED].contains(&kind);
    let batch = match (&data["batch"], &data["runbook"]) {
        (Value::String(_), _) if standalone => {
            return Err(format!("{kind} names a runbook, never a batch"));
        }
        (Value::String(key), Value::Null) if batch_key(key) => key.clone(),
        (Value::Null, Value::String(key)) if runbook_key(key) => key.clone(),
        _ => return Err("no well-formed batch or runbook".to_owned()),
    };
    let by = text("by", 100)?.ok_or("no by")?;
    let write = match kind {
        RUNBOOK_STEP => {
            let step = || step_in(data);
            match (named("step"), remove) {
                (false, false) => {
                    let place = match data.get("after") {
                        None => Place::Last,
                        Some(Value::Null) => Place::Top,
                        Some(_) => Place::After(id_in(data, "after")?),
                    };
                    Write::Add {
                        id: minted("s", message),
                        step: step()?,
                        place,
                    }
                }
                (true, false) if data.get("after").is_some() => {
                    return Err("an edit keeps the step's place: an order moves it".to_owned());
                }
                (true, false) => Write::Edit {
                    id: id("step")?,
                    step: step()?,
                },
                (true, true) => Write::Remove { id: id("step")? },
                (false, true) => return Err("a removal names its step".to_owned()),
            }
        }
        RUNBOOK_GATE => {
            let (step, after) = (id("step")?, id("after")?);
            if step == after {
                return Err("a step cannot wait on itself".to_owned());
            }
            let moment = match remove {
                true => None,
                false => Some(
                    data["moment"]
                        .as_str()
                        .filter(|moment| MOMENTS.contains(moment))
                        .ok_or("moment must be start or merge")?
                        .to_owned(),
                ),
            };
            Write::Gate {
                step,
                after,
                moment,
            }
        }
        RUNBOOK_DONE => {
            let undo = match data["undo"] {
                Value::Bool(undo) => undo,
                Value::Null => false,
                _ => return Err("undo must be a boolean".to_owned()),
            };
            let version = text("version", 64)?;
            if undo && version.is_some() {
                return Err("an undo takes no version".to_owned());
            }
            Write::Done {
                step: id("step")?,
                version,
                undo,
            }
        }
        RUNBOOK_NOTE => match (named("note"), remove) {
            (false, false) => Write::Note {
                id: minted("n", message),
                text: Some(text("text", 4000)?.ok_or("a note needs a text")?),
            },
            (true, true) => Write::Note {
                id: id("note")?,
                text: None,
            },
            (true, false) => return Err("a note is never edited: remove it".to_owned()),
            (false, true) => return Err("a removal names its note".to_owned()),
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
            let spot = match (&data["top"], named("before"), named("after")) {
                (Value::Null, false, false) => None,
                (Value::Bool(true), false, false) => Some(Spot::Top),
                (Value::Null, true, false) => Some(Spot::Before(id("before")?)),
                (Value::Null, false, true) => Some(Spot::After(id("after")?)),
                _ => return Err("a move takes one of top, before or after".to_owned()),
            };
            let moved = match (named("step"), spot) {
                (false, None) => None,
                (true, Some(spot)) => Some((id("step")?, spot)),
                _ => return Err("a move names its step and one place".to_owned()),
            };
            Write::Order { steps: ids, moved }
        }
        RUNBOOK_OPENED => {
            let steps = match &data["steps"] {
                Value::Null => Vec::new(),
                Value::Array(steps) if steps.len() <= LONGEST_ORDER => steps.clone(),
                _ => return Err(format!("steps must be a list of at most {LONGEST_ORDER}")),
            };
            let first = minted("s", message);
            Write::Open {
                known: match data["known"] {
                    Value::Bool(known) => known,
                    Value::Null => false,
                    _ => return Err("known must be a boolean".to_owned()),
                },
                title: text("title", 200)?.ok_or("a runbook needs a title")?,
                issue: text("issue", 200)?,
                task: text("task", 200)?,
                runner: data["runner"].as_str().map(str::to_owned),
                steps: steps
                    .iter()
                    .enumerate()
                    .map(|(at, step)| Ok((format!("{first}-{}", at + 1), step_in(step)?)))
                    .collect::<Result<_, String>>()?,
            }
        }
        RUNBOOK_CLOSED => Write::Close {
            reason: text("reason", 4000)?,
        },
        _ => return Err(format!("{kind} is no runbook message")),
    };
    Ok(Said { batch, by, write })
}

fn text_in(data: &Value, field: &str, longest: usize) -> Result<Option<String>, String> {
    match &data[field] {
        Value::Null => Ok(None),
        Value::String(text) if !text.trim().is_empty() && text.len() <= longest => {
            Ok(Some(text.clone()))
        }
        _ => Err(format!("{field} must be text of at most {longest} bytes")),
    }
}

/// The operational step `data` describes, as a step write or an `opened` carries it.
fn step_in(data: &Value) -> Result<Step, String> {
    let kind = data["kind"]
        .as_str()
        .filter(|kind| KINDS.contains(kind))
        .ok_or_else(|| format!("kind must be one of {}", KINDS.join(", ")))?;
    let pull_request = match (kind, &data["pull_request"]) {
        ("pull_request", Value::String(pull)) if pull_request_key(pull) => Some(pull.clone()),
        ("pull_request", _) => {
            return Err("a pull_request step names one, such as github:acme/shop#301".to_owned());
        }
        (_, Value::Null) => None,
        _ => return Err("only a pull_request step names a pull request".to_owned()),
    };
    let title = text_in(data, "title", 200)?;
    Ok(Step {
        kind: kind.to_owned(),
        title: match (title, &pull_request) {
            (Some(title), _) => title,
            (None, Some(_)) => String::new(),
            (None, None) => return Err("a step needs a title".to_owned()),
        },
        environment: text_in(data, "environment", 32)?,
        command: text_in(data, "command", 4000)?,
        pull_request,
    })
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
    if !TYPES.contains(&message.kind.as_str()) {
        return Ok(None);
    }
    let outcome = fold(tx, factory, message, false)?;
    let seq = crate::state::record(tx, message, None, outcome, None)?;
    tx.execute("UPDATE runbook_backfill SET until = max(until, ?1)", [seq])?;
    Ok(Some(()))
}

/// Applies `message`, and says its outcome: `noted`, or `refused`. `was_noted` says a rebuild
/// folds a message some build once noted: its runner is not checked against today's factory, since
/// a runner file removed since would refuse every write it made.
fn fold(
    tx: &Transaction,
    factory: &Factory,
    message: &Message,
    was_noted: bool,
) -> rusqlite::Result<&'static str> {
    let known = |runner: &str| was_noted || factory.runners.contains_key(runner);
    let applied = match parse(&message.kind, &message.data, message.id, &known) {
        Ok(said) => apply(tx, &said, &message.time.to_string())?,
        Err(_) => false,
    };
    Ok(if applied { "noted" } else { "refused" })
}

/// What this build's fold applies. A change that makes the fold apply a runbook message, or a part
/// of one, that an older build refused, ignored or left out raises it, and the first start after
/// the upgrade rebuilds each runbook with a message in the inbox.
///
/// 1: standalone runbooks. 2: `pull_request` steps. 3: the holder's runner. 4: an order's one-step
/// move, and `done`'s `undo`.
const FOLD: i64 = 4;
/// Each table that holds a runbook's rows, with the column that holds the runbook's key.
const ROWS: [(&str, &str); 7] = [
    ("runbooks", "key"),
    ("runbook_holders", "key"),
    ("runbook_pull_requests", "batch"),
    ("runbook_steps", "batch"),
    ("runbook_gates", "batch"),
    ("runbook_notes", "batch"),
    ("runbook_orders", "batch"),
];

/// On a daemon's start: rebuilds each runbook with a runbook message above the mark, whatever its
/// outcome, since an older build may have noted a message and missed a part of it that it does not
/// know. A rebuild deletes the runbook's rows, then folds every message of it again in log order
/// and notes each outcome. A message once noted skips the runner check. The mark in `runbook_backfill` holds the seq of the
/// last runbook message this build folded and the `FOLD` of the build that last started. A message
/// above it is an older build's, from before the first upgrade or from a rollback since. After an
/// upgrade to a higher `FOLD`, every message counts, since the older build moved the mark past the
/// ones it folded.
pub(crate) fn replay(db: &mut Connection, factory: &Factory) -> rusqlite::Result<()> {
    let tx = db.transaction()?;
    replay_in(&tx, factory)?;
    tx.commit()
}

pub(crate) fn replay_in(tx: &Transaction, factory: &Factory) -> rusqlite::Result<()> {
    let (until, folded): (i64, i64) =
        tx.query_row("SELECT until, fold FROM runbook_backfill", [], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })?;
    let from = if folded < FOLD { 0 } else { until };
    let messages = |filter: &str| -> rusqlite::Result<Vec<Row>> {
        tx.prepare(&format!(
            "SELECT seq, id, type, time, data, outcome FROM inbox
             WHERE type IN (?1, ?2, ?3, ?4, ?5, ?6, ?7) {filter} ORDER BY seq"
        ))?
        .query_map(TYPES, |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
            ))
        })?
        .collect()
    };
    let left = messages(&format!("AND seq > {from}"))?;
    let keys: BTreeSet<String> = left.iter().filter_map(|row| key_of(&row.4)).collect();
    for (seq, ..) in left.iter().filter(|row| key_of(&row.4).is_none()) {
        tx.execute("UPDATE inbox SET outcome = 'refused' WHERE seq = ?1", [seq])?;
    }
    if !keys.is_empty() {
        for key in &keys {
            for (table, column) in ROWS {
                tx.execute(&format!("DELETE FROM {table} WHERE {column} = ?1"), [key])?;
            }
        }
        for (seq, id, kind, time, data, was) in messages("")? {
            if !key_of(&data).is_some_and(|key| keys.contains(&key)) {
                continue;
            }
            let mut message = Message::new(kind, serde_json::from_str(&data).unwrap_or_default());
            let outcome = match (id.parse(), time.parse()) {
                (Ok(id), Ok(time)) => {
                    (message.id, message.time) = (id, time);
                    fold(tx, factory, &message, was == "noted")?
                }
                _ => "refused",
            };
            tx.execute(
                "UPDATE inbox SET outcome = ?2 WHERE seq = ?1",
                params![seq, outcome],
            )?;
        }
    }
    tx.execute(
        "UPDATE runbook_backfill
         SET until = max(until, (SELECT coalesce(max(seq), 0) FROM inbox)), fold = ?1",
        [FOLD],
    )?;
    Ok(())
}

/// An inbox row: its seq, id, type, time, data and outcome.
type Row = (i64, String, String, String, String, String);

/// The runbook key the runbook message `data` names, when it names one as text.
fn key_of(data: &str) -> Option<String> {
    let data: Value = serde_json::from_str(data).ok()?;
    [&data["runbook"], &data["batch"]]
        .into_iter()
        .find_map(|key| key.as_str().map(str::to_owned))
}

/// Applies `said`, written at `time`. False when it names a standalone runbook that is not open,
/// a step, gate or note that does not exist, or a gate that would make a loop.
fn apply(tx: &Transaction, said: &Said, time: &str) -> rusqlite::Result<bool> {
    let batch = &said.batch;
    if !matches!(said.write, Write::Open { .. }) && runbook_key(batch) && !open(tx, batch)? {
        return Ok(false);
    }
    match &said.write {
        Write::Remove { id } => {
            let removed = tx.execute(
                "DELETE FROM runbook_steps WHERE batch = ?1 AND id = ?2",
                params![batch, id],
            )?;
            if removed == 0 {
                return Ok(false);
            }
            set_pull(tx, batch, id, None)?;
            tx.execute(
                "DELETE FROM runbook_gates WHERE batch = ?1 AND (step = ?2 OR after = ?2)",
                params![batch, id],
            )?;
            let mut order = order(tx, batch)?;
            order.retain(|other| other != id);
            set_order(tx, batch, &order)?;
        }
        Write::Add { id, step, place } => {
            let added = tx.execute(
                "INSERT INTO runbook_steps (batch, id, kind, title, environment, command, by, written)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                 ON CONFLICT (batch, id) DO NOTHING",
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
            if added == 0 {
                return Ok(false);
            }
            set_pull(tx, batch, id, step.pull_request.as_deref())?;
            let mut order = order(tx, batch)?;
            placed(&mut order, id, place, runbook_key(batch));
            set_order(tx, batch, &order)?;
        }
        Write::Edit { id, step } => {
            let edited = tx.execute(
                "UPDATE runbook_steps SET kind = ?3, title = ?4, environment = ?5, command = ?6,
                   by = ?7, written = ?8
                 WHERE batch = ?1 AND id = ?2",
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
            if edited == 1 {
                set_pull(tx, batch, id, step.pull_request.as_deref())?;
            }
            return Ok(edited == 1);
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
            for id in [step, after] {
                if (operational_id(id) || runbook_key(batch)) && !stored(tx, batch, id)? {
                    return Ok(false);
                }
            }
            if loops(&gates(tx, batch)?, step, after) {
                return Ok(false);
            }
            tx.execute(
                "INSERT INTO runbook_gates (batch, step, after, moment, by) VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT (batch, step, after) DO UPDATE SET moment = excluded.moment, by = excluded.by",
                params![batch, step, after, moment, said.by],
            )?;
        }
        Write::Done {
            step,
            version,
            undo,
        } => {
            let (by, at) = if *undo {
                (None, None)
            } else {
                (Some(&said.by), Some(time))
            };
            let done = tx.execute(
                "UPDATE runbook_steps SET done_by = ?3, done_at = ?4, version = ?5
                 WHERE batch = ?1 AND id = ?2",
                params![batch, step, by, at, version],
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
            let added = tx.execute(
                "INSERT INTO runbook_notes (batch, id, text, by, written) VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT (batch, id) DO NOTHING",
                params![batch, id, text, said.by, time],
            )?;
            return Ok(added == 1);
        }
        Write::Order { steps, moved: None } => set_order(tx, batch, steps)?,
        Write::Order {
            steps,
            moved: Some((step, spot)),
        } => {
            // The order held here, with each stack step it lacks that the publisher saw, after the
            // step the publisher saw before it. An operational step it lacks was removed.
            let mut order = order(tx, batch)?;
            for (at, id) in steps.iter().enumerate() {
                if operational_id(id) || order.contains(id) {
                    continue;
                }
                let before = steps[..at]
                    .iter()
                    .rev()
                    .find_map(|seen| order.iter().position(|id| id == seen));
                order.insert(before.map_or(0, |at| at + 1), id.clone());
            }
            if !order.contains(step) {
                return Ok(false);
            }
            order.retain(|other| other != step);
            let at = match spot {
                Spot::Top => 0,
                Spot::Before(other) | Spot::After(other) => {
                    let Some(at) = order.iter().position(|id| id == other) else {
                        return Ok(false);
                    };
                    at + usize::from(matches!(spot, Spot::After(_)))
                }
            };
            order.insert(at, step.clone());
            set_order(tx, batch, &order)?;
        }
        Write::Open {
            known,
            title,
            issue,
            task,
            runner,
            steps,
        } => {
            let reopened = tx.execute(
                "UPDATE runbooks SET title = ?2, closed = NULL, closed_by = NULL, reason = NULL
                 WHERE key = ?1 AND ?3",
                params![batch, title, known],
            )?;
            if *known || exists(tx, batch)? {
                return Ok(reopened == 1);
            }
            tx.execute(
                "INSERT INTO runbooks (key, title, issue, task, by, opened)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![batch, title, issue, task, said.by, time],
            )?;
            tx.execute(
                "INSERT INTO runbook_holders (key, runner) VALUES (?1, ?2)
                 ON CONFLICT (key) DO UPDATE SET runner = excluded.runner",
                params![batch, runner],
            )?;
            // An agent's first steps are its task's act: only the runbook names the person.
            let wrote = task.as_deref().unwrap_or(&said.by);
            for (id, step) in steps {
                tx.execute(
                    "INSERT INTO runbook_steps (batch, id, kind, title, environment, command, by,
                       written)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                    params![
                        batch,
                        id,
                        step.kind,
                        step.title,
                        step.environment,
                        step.command,
                        wrote,
                        time
                    ],
                )?;
                set_pull(tx, batch, id, step.pull_request.as_deref())?;
            }
            let ids: Vec<String> = steps.iter().map(|(id, _)| id.clone()).collect();
            set_order(tx, batch, &ids)?;
        }
        Write::Close { reason } => {
            tx.execute(
                "UPDATE runbooks SET closed = ?2, closed_by = ?3, reason = ?4 WHERE key = ?1",
                params![batch, time, said.by, reason],
            )?;
        }
    }
    Ok(true)
}

/// Stores the pull request that step `id` of runbook `batch` names, or removes it on `None`.
fn set_pull(tx: &Transaction, batch: &str, id: &str, pull: Option<&str>) -> rusqlite::Result<()> {
    match pull {
        Some(pull) => tx.execute(
            "INSERT INTO runbook_pull_requests (batch, id, pull_request) VALUES (?1, ?2, ?3)
             ON CONFLICT (batch, id) DO UPDATE SET pull_request = excluded.pull_request",
            params![batch, id, pull],
        )?,
        None => tx.execute(
            "DELETE FROM runbook_pull_requests WHERE batch = ?1 AND id = ?2",
            params![batch, id],
        )?,
    };
    Ok(())
}

/// Whether standalone runbook `key` exists here, open or closed.
fn exists(tx: &Transaction, key: &str) -> rusqlite::Result<bool> {
    Ok(tx
        .query_row("SELECT 1 FROM runbooks WHERE key = ?1", [key], |_| Ok(()))
        .optional()?
        .is_some())
}

/// Whether standalone runbook `key` is open here.
fn open(tx: &Transaction, key: &str) -> rusqlite::Result<bool> {
    Ok(tx
        .query_row(
            "SELECT 1 FROM runbooks WHERE key = ?1 AND closed IS NULL",
            [key],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
}

/// Puts new step `id` at `place` in `order`. A step placed after a stack step the order lacks goes
/// last, after it; one placed after an operational step the order lacks goes last, as does one in a
/// `standalone` runbook, which has no stack steps.
fn placed(order: &mut Vec<String>, id: &str, place: &Place, standalone: bool) {
    order.retain(|other| other != id);
    match place {
        Place::Last => order.push(id.to_owned()),
        Place::Top => order.insert(0, id.to_owned()),
        Place::After(after) => match order.iter().position(|other| other == after) {
            Some(at) => order.insert(at + 1, id.to_owned()),
            None if standalone || operational_id(after) => order.push(id.to_owned()),
            None => order.extend([after.clone(), id.to_owned()]),
        },
    }
}

/// Whether batch `batch` has operational step `id`.
fn stored(tx: &Transaction, batch: &str, id: &str) -> rusqlite::Result<bool> {
    Ok(tx
        .query_row(
            "SELECT 1 FROM runbook_steps WHERE batch = ?1 AND id = ?2",
            params![batch, id],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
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
            "(batch:1|runbook:a|s[0-9]|sa00001-2|e[0-9]|start|merge|migration|a|b| |[a-z: #/-]{0,10})"
                .prop_map(Value::from),
        ];
        leaf.prop_recursive(3, 32, 6, |inner| {
            prop_oneof![
                proptest::collection::vec(inner.clone(), 0..4).prop_map(Value::from),
                proptest::collection::btree_map(
                    "(batch|runbook|by|runner|step|after|kind|title|environment|command|moment|remove|version|note|text|steps|issue|task|reason|top|before|undo)",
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
            for kind in TYPES {
                let _ = parse(kind, &data, Uuid::now_v7(), &known);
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

        let id = Uuid::now_v7();
        assert!(parse(RUNBOOK_GATE, &gate("a", "s1"), id, &known).is_ok());
        assert_eq!(
            parse(RUNBOOK_GATE, &gate("c", "s1"), id, &known),
            Err("runner c has no runner file".to_owned())
        );
        assert!(parse(RUNBOOK_GATE, &gate("a", "s2"), id, &known).is_err());
    }

    #[test]
    fn a_new_step_lands_after_a_step_the_order_holds_or_last_after_an_unknown_one() {
        let mut order = vec!["e1".to_owned(), "e2".to_owned()];

        placed(&mut order, "sa00001", &Place::After("e1".to_owned()), false);
        placed(&mut order, "sa00002", &Place::Top, false);
        placed(&mut order, "sa00003", &Place::Last, false);
        placed(&mut order, "sa00004", &Place::After("e9".to_owned()), false);
        placed(
            &mut order,
            "sa00005",
            &Place::After("sdead00".to_owned()),
            false,
        );

        assert_eq!(
            order,
            [
                "sa00002", "e1", "sa00001", "e2", "sa00003", "e9", "sa00004", "sa00005"
            ],
            "a stack step the order lacks is kept, a removed operational step is not"
        );
    }

    #[test]
    fn a_pull_request_step_names_one_pull_request_and_may_leave_its_title_out() {
        let known = |_: &str| true;
        let step = |extra: Value| {
            let mut data = json!({ "batch": "batch:1", "by": "ana", "runner": null });
            data.as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            parse(RUNBOOK_STEP, &data, Uuid::now_v7(), &known).map(|said| match said.write {
                Write::Add { step, .. } => (step.title, step.pull_request),
                other => panic!("{other:?}"),
            })
        };

        assert_eq!(
            step(json!({ "kind": "pull_request", "pull_request": "github:acme/shop#301" })),
            Ok((String::new(), Some("github:acme/shop#301".to_owned())))
        );
        for pull in [
            json!(null),
            json!("acme/shop#301"),
            json!("github:acme#3"),
            json!("github:a/b#03"),
            json!("github:../..#9"),
            json!("github:./b#9"),
            json!("github:a/..#9"),
        ] {
            assert!(
                step(json!({ "kind": "pull_request", "title": "Review", "pull_request": pull }))
                    .is_err(),
                "{pull}"
            );
        }
        assert_eq!(
            step(json!({ "kind": "command", "title": "Run", "pull_request": "github:a/b#1" })),
            Err("only a pull_request step names a pull request".to_owned())
        );
    }

    #[test]
    fn a_step_write_reads_as_an_add_an_edit_or_a_removal_only_when_it_says_so() {
        let known = |_: &str| true;
        let id = Uuid::now_v7();
        let step = |extra: Value| {
            let mut data = json!({ "batch": "batch:1", "by": "ana", "runner": null });
            data.as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            parse(RUNBOOK_STEP, &data, id, &known).map(|said| said.write)
        };

        assert_eq!(
            step(json!({ "kind": "apply", "title": "Apply" })),
            Ok(Write::Add {
                id: minted("s", id),
                step: Step {
                    kind: "apply".to_owned(),
                    title: "Apply".to_owned(),
                    environment: None,
                    command: None,
                    pull_request: None,
                },
                place: Place::Last,
            })
        );
        assert_eq!(
            step(json!({ "step": "sa00001", "kind": "apply" })),
            Err("a step needs a title".to_owned()),
            "a kind with no title is no removal"
        );
        assert_eq!(
            step(json!({ "step": "sa00001", "remove": true })),
            Ok(Write::Remove {
                id: "sa00001".to_owned()
            })
        );
        assert!(
            step(json!({ "step": "sa00001", "kind": "apply", "title": "A", "after": null }))
                .is_err()
        );
        assert!(step(json!({ "remove": true })).is_err());
    }
}
