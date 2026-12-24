//! A person's writes to a runbook from the web view, each the `priory runbook` command of the same
//! name: checked against this machine's state by the same code, then published on the log by the
//! server itself, so it needs no daemon.

use super::{Empty, Remote, decode};
use crate::runbook::write::{Fields, Move, New, Refused, Runbook, Sent};
use priory_runtime::http::Reply;
use rusqlite::{Connection, OptionalExtension};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

/// What a write under `/api/runbooks` does, with the runbook and step its path names.
pub(super) enum Act<'a> {
    New,
    Add(&'a str),
    Edit(&'a str, &'a str),
    Remove(&'a str, &'a str),
    Move(&'a str, &'a str),
    Done(&'a str, &'a str),
    Gate(&'a str),
    Note(&'a str),
    Close(&'a str),
}

impl<'a> Act<'a> {
    /// The write `path` names, or `None` for a path under `/api/runbooks` that is none.
    pub(super) fn of(path: &'a str) -> Option<Self> {
        let rest = path.strip_prefix("/api/runbooks")?;
        if rest.is_empty() {
            return Some(Act::New);
        }
        let parts: Vec<&str> = rest.strip_prefix('/')?.split('/').collect();
        match parts[..] {
            [key, "steps"] => Some(Act::Add(key)),
            [key, "gates"] => Some(Act::Gate(key)),
            [key, "notes"] => Some(Act::Note(key)),
            [key, "close"] => Some(Act::Close(key)),
            [key, "steps", step, "edit"] => Some(Act::Edit(key, step)),
            [key, "steps", step, "remove"] => Some(Act::Remove(key, step)),
            [key, "steps", step, "move"] => Some(Act::Move(key, step)),
            [key, "steps", step, "done"] => Some(Act::Done(key, step)),
            _ => None,
        }
    }
}

/// A step's fields, as `add` and `edit` take them, and for `add` its place.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct StepBody {
    kind: Option<String>,
    title: Option<String>,
    pull_request: Option<String>,
    environment: Option<String>,
    command: Option<String>,
    top: Option<bool>,
    after: Option<String>,
}

/// Where `move` puts the step: one of the three.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct MoveBody {
    top: Option<bool>,
    before: Option<String>,
    after: Option<String>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct DoneBody {
    version: Option<String>,
    #[serde(default)]
    undo: bool,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct GateBody {
    step: String,
    after: String,
    moment: Option<String>,
    #[serde(default)]
    remove: bool,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct NoteBody {
    text: Option<String>,
    remove: Option<String>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct CloseBody {
    reason: Option<String>,
}

/// Who writes from the web view.
const BY: &str = "me";

/// Applies `act` with `body`: `200` with what the CLI prints, the id of the message it published as
/// `message`, and the new id of an add or a note, `400` for a malformed body, `404` for an unknown runbook, step, gate or note, `422` for a write
/// the fold would refuse, `503` when the log cannot be reached, and `504`, with `message`, when the
/// log may hold the write. A preview of a new runbook's
/// list answers `{"steps": [...]}`, or `422` with the line it refuses.
pub(super) fn write(db: &Connection, remote: &Remote, act: &Act, body: &[u8]) -> Reply {
    // `preview` belongs to the web view alone, so it leaves the body before `New`, which the
    // agents' `runbook` tool shares, reads it.
    let mut stripped = None;
    if let Act::New = act {
        let mut new: serde_json::Map<String, serde_json::Value> = match parse(body) {
            Ok(new) => new,
            Err(reply) => return reply,
        };
        match new.remove("preview") {
            None | Some(serde_json::Value::Bool(false)) => {}
            Some(serde_json::Value::Bool(true)) => {
                return match serde_json::from_value(new.into()) {
                    Ok(new) => preview(db, &new),
                    Err(error) => Reply::error(400, &error.to_string()),
                };
            }
            Some(_) => return Reply::error(400, "preview is true or false"),
        }
        stripped = Some(serde_json::Value::from(new).to_string());
    }
    let body = stripped.as_ref().map_or(body, |body| body.as_bytes());
    let sent = Sent::default();
    match (written(db, remote, act, body, &sent), sent.get()) {
        (Ok((said, id)), message) => {
            let mut reply = json!({ "ok": said, "message": message });
            if let Some(id) = id {
                reply["id"] = json!(id);
            }
            Reply::json(200, reply.to_string())
        }
        // The page waits for this machine's fold of a write the log may hold, as of one it took.
        (Err(reply), Some(message)) if reply.status == 504 => {
            let mut answer: serde_json::Value =
                serde_json::from_slice(&reply.body).unwrap_or_default();
            answer["message"] = json!(message);
            Reply::json(504, answer.to_string())
        }
        (Err(reply), _) => reply,
    }
}

/// The message ids `GET /api/runbooks?folded=ID,ID` asks after: at most `ASKED`.
pub(super) fn asked(query: &str) -> Result<Vec<uuid::Uuid>, Reply> {
    let bad = || {
        Reply::error(
            400,
            "runbooks takes folded=ID,ID with at most 64 message ids",
        )
    };
    let Some(ids) = query.strip_prefix("folded=") else {
        return if query.is_empty() {
            Ok(Vec::new())
        } else {
            Err(bad())
        };
    };
    let ids: Vec<&str> = ids.split(',').filter(|id| !id.is_empty()).collect();
    if ids.len() > ASKED {
        return Err(bad());
    }
    ids.into_iter()
        .map(|id| uuid::Uuid::parse_str(id).map_err(|_| bad()))
        .collect()
}

const ASKED: usize = 64;

/// Every runbook, and for each id in `asked` that this machine has folded, `noted` or `refused`
/// under `folded`. A fold records its message in the inbox even when it changes nothing, so the
/// revision moves and the page reads again.
pub(super) fn listed(db: &Connection, asked: &[uuid::Uuid]) -> rusqlite::Result<Value> {
    let mut runbooks = crate::runbook::list(db)?;
    if asked.is_empty() {
        return Ok(runbooks);
    }
    let mut folded = serde_json::Map::new();
    let mut outcome =
        db.prepare("SELECT outcome FROM inbox WHERE id = ?1 AND outcome IN ('noted', 'refused')")?;
    for id in asked {
        let id = id.to_string();
        if let Some(outcome) = outcome
            .query_row([&id], |row| row.get::<_, String>(0))
            .optional()?
        {
            folded.insert(id, outcome.into());
        }
    }
    runbooks["folded"] = folded.into();
    Ok(runbooks)
}

fn preview(db: &Connection, new: &New) -> Reply {
    let steps = match crate::runbook::lines::steps(&new.lines, new.repo.as_deref()) {
        Ok(steps) => steps,
        Err(why) => return Reply::error(422, &why),
    };
    match crate::runbook::previewed(db, steps) {
        Ok(steps) => Reply::json(200, json!({ "steps": steps }).to_string()),
        Err(error) => Reply::error(500, &error.to_string()),
    }
}

type Written = Result<(String, Option<String>), Reply>;

/// Applies `act`, and puts the id of the message it published, or tried to, in `sent`.
fn written(db: &Connection, remote: &Remote, act: &Act, body: &[u8], sent: &Sent) -> Written {
    let bad = |why: &str| Reply::error(400, why);
    let runners = &remote.runners[..];
    if let Act::New = act {
        let body: New = parse(body)?;
        return said(body.open_sent((&remote.log, runners), db, BY, None, sent));
    }
    let (key, step) = match act {
        Act::New => unreachable!("opened above"),
        Act::Add(key) | Act::Gate(key) | Act::Note(key) | Act::Close(key) => (*key, ""),
        Act::Edit(key, step) | Act::Remove(key, step) | Act::Move(key, step) => (*key, *step),
        Act::Done(key, step) => (*key, *step),
    };
    let (Some(key), Some(step)) = (decode(key), decode(step)) else {
        return Err(bad("the path is not percent-encoded UTF-8"));
    };
    let runbook = Runbook::of(&remote.log, runners, db, &key, BY).map_err(refused)?;
    let done = applied(&runbook, act, &step, body);
    sent.set(runbook.sent());
    done
}

fn applied(runbook: &Runbook, act: &Act, step: &str, body: &[u8]) -> Written {
    let bad = |why: &str| Reply::error(400, why);
    match act {
        Act::New => unreachable!("opened above"),
        Act::Add(_) => {
            let body: StepBody = parse(body)?;
            let place = match (body.top, &body.after) {
                (None, None) => None,
                (Some(true), None) => Some(None),
                (None, Some(after)) => Some(Some(after.clone())),
                _ => return Err(bad("an add takes one of \"top\": true or after")),
            };
            let added = runbook.add(fields(body), place).map_err(refused)?;
            Ok((added.1, Some(added.0)))
        }
        Act::Edit(..) => {
            let body: StepBody = parse(body)?;
            if body.top.is_some() || body.after.is_some() {
                return Err(bad("an edit keeps the step's place: move moves it"));
            }
            said(runbook.edit(step, fields(body)))
        }
        Act::Remove(..) => {
            parse::<Empty>(body)?;
            said(runbook.remove(step))
        }
        Act::Move(..) => {
            let body: MoveBody = parse(body)?;
            let to = match (body.top, body.before, body.after) {
                (Some(true), None, None) => Move::Top,
                (None, Some(other), None) => Move::Before(other),
                (None, None, Some(other)) => Move::After(other),
                _ => return Err(bad("a move takes one of \"top\": true, before or after")),
            };
            said(runbook.shift(step, to))
        }
        Act::Done(..) => {
            let body: DoneBody = parse(body)?;
            match (body.undo, body.version) {
                (true, None) => said(runbook.undo(step)),
                (false, version) => said(runbook.done(step, version.as_deref())),
                (true, Some(_)) => Err(bad("an undo takes no version")),
            }
        }
        Act::Gate(_) => {
            let body: GateBody = parse(body)?;
            match (body.remove, body.moment) {
                (true, None) => said(runbook.ungate(&body.step, &body.after)),
                (false, Some(moment)) => said(runbook.gate(&body.step, &body.after, &moment)),
                _ => Err(bad("a gate takes one of moment or \"remove\": true")),
            }
        }
        Act::Note(_) => {
            let body: NoteBody = parse(body)?;
            match (body.text, body.remove) {
                (Some(text), None) => {
                    let (id, said) = runbook.note(&text).map_err(refused)?;
                    Ok((said, Some(id)))
                }
                (None, Some(note)) => said(runbook.unnote(&note)),
                _ => Err(bad("a note takes one of text or remove")),
            }
        }
        Act::Close(_) => {
            let body: CloseBody = parse(body)?;
            said(runbook.close(body.reason.as_deref()))
        }
    }
}

fn parse<T: DeserializeOwned>(body: &[u8]) -> Result<T, Reply> {
    serde_json::from_slice(body).map_err(|error| Reply::error(400, &error.to_string()))
}

fn fields(body: StepBody) -> Fields {
    Fields {
        kind: body.kind,
        title: body.title,
        environment: body.environment,
        command: body.command,
        pull_request: body.pull_request,
    }
}

fn said(done: Result<String, Refused>) -> Written {
    done.map(|said| (said, None)).map_err(refused)
}

fn refused(refused: Refused) -> Reply {
    match refused {
        Refused::Missing(why) => Reply::error(404, &why),
        Refused::Invalid(why) => Reply::error(422, &why),
        Refused::Unsent(why) => Reply::error(503, &format!("{why}. Nothing was sent: try again")),
        Refused::Unconfirmed(why) => Reply::error(504, &why),
    }
}
