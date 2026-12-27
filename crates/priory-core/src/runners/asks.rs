//! Asks across runners: mirrored asks, answers, dismissals and submissions.

use super::{Unsent, publish, remote_row};
use herdr_bus::Message;
use priory_factory::factory::{EventLog, Factory};
use priory_intake::intake::{ASK_ANSWERED as ANSWERED, ASK_DISMISSED as DISMISSED};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

/// Another runner's ask `ask` as this runner's mirror holds it, listed as `asks` lists it.
pub fn mirrored(db: &Connection, runner: &str, ask: i64) -> rusqlite::Result<Option<Value>> {
    let found = db
        .query_row(
            "SELECT data FROM remote_asks WHERE runner = ?1 AND ask = ?2",
            params![runner, ask],
            |row| row.get::<_, String>(0),
        )
        .optional()?;
    let Some(data) = found else {
        return Ok(None);
    };
    let Ok(listed) = serde_json::from_str::<Value>(&data) else {
        return Ok(None);
    };
    Ok(Some(remote_row(db, runner, ask, listed)?))
}

/// Why the mirror refuses a write at `revision` to `ask`, as a local ask refuses it: closed, or
/// at another revision. Only the owner's check decides; this one catches most stale answers early.
pub fn stale(ask: &Value, revision: i64, answers: bool) -> Option<String> {
    let id = ask["id"].as_str().unwrap_or_default();
    match ask["state"].as_str() {
        Some("open") if ask["revision"] == revision => None,
        // A person's answer replaces autopilot's until the agent gets it, which its runner knows.
        Some("answered")
            if answers
                && ask["revision"] == revision
                && ask["answered_by"] == crate::tools::AUTOPILOT =>
        {
            None
        }
        Some("open") => Some(format!(
            "ask {id} is at revision {}, not {revision}",
            ask["revision"]
        )),
        Some(state) => Some(format!("ask {id} is {state}")),
        None => Some(format!("ask {id} has no state")),
    }
}

/// Publishes a person's answer to ask `answer.ask` of runner `runner`, which applies it when it
/// reads it. Returns the submission id that runner's `priory.ask.applied` names.
pub fn answer(
    factory: &Factory,
    runner: &str,
    answer: &crate::tools::Answer,
) -> Result<String, String> {
    known(factory, runner)?;
    let data = serde_json::to_value(answer).map_err(|error| error.to_string())?;
    submit(factory.log(), ANSWERED, runner, answer.ask, data, None).map_err(|why| why.said("ask"))
}

/// Publishes a person's dismiss of ask `ask` of runner `runner`, read at `revision`.
pub fn dismiss(factory: &Factory, runner: &str, ask: i64, revision: i64) -> Result<String, String> {
    known(factory, runner)?;
    let data = json!({ "ask": ask, "revision": revision });
    submit(factory.log(), DISMISSED, runner, ask, data, None).map_err(|why| why.said("ask"))
}

/// Refuses a runner the factory has no runner file for.
pub fn known(factory: &Factory, runner: &str) -> Result<(), String> {
    if factory.runners.contains_key(runner) {
        return Ok(());
    }
    Err(format!("runner {runner} has no runner file in runners/"))
}

/// Publishes a write to another runner's ask, with its own message id as its submission.
pub fn submit(
    log: &EventLog,
    kind: &str,
    runner: &str,
    ask: i64,
    data: Value,
    call: Option<uuid::Uuid>,
) -> Result<String, Unsent> {
    send_to(log, kind, runner, &format!("{runner}:{ask}"), data, call)
}

/// The id of the message that sends `data` for `call`: a resend of the same write has the same id,
/// which the log holds once.
pub(crate) fn called(call: uuid::Uuid, kind: &str, subject: &str, data: &Value) -> uuid::Uuid {
    uuid::Uuid::new_v5(&call, format!("{kind} {subject} {data}").as_bytes())
}

/// Publishes a write for runner `runner` about `subject`, with its own message id as its
/// submission.
pub(crate) fn send_to(
    log: &EventLog,
    kind: &str,
    runner: &str,
    subject: &str,
    data: Value,
    call: Option<uuid::Uuid>,
) -> Result<String, Unsent> {
    reachable()?;
    let message = addressed(kind, runner, subject, data, call);
    publish(log, &message)?;
    Ok(message.id.to_string())
}

/// Refuses a write while this machine's daemon says the log is unreachable.
pub(crate) fn reachable() -> Result<(), Unsent> {
    // A machine with no state file of its own runs no daemon to say whether it reaches the log.
    if let Ok(db) = crate::state::read_only() {
        crate::link::refuse_while_unreachable(&db).map_err(Unsent::Nothing)?;
    }
    Ok(())
}

/// A write for runner `runner` about `subject`, with its own message id as its submission.
pub(crate) fn addressed(
    kind: &str,
    runner: &str,
    subject: &str,
    mut data: Value,
    call: Option<uuid::Uuid>,
) -> Message {
    let mut message = Message::new(kind, json!({})).subject(subject);
    if let Some(call) = call {
        message.id = called(call, kind, subject, &data);
    }
    data["runner"] = json!(runner);
    data["submission"] = json!(message.id.to_string());
    message.data = data;
    message
}
