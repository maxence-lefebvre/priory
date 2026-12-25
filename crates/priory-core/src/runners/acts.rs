//! Acts on another runner's task, gifts and publishing to the log.

use super::{LEASE, diocese, lapsed, send_to};
use herdr_bus::Message;
use jiff::Timestamp;
use priory_factory::factory::{EventLog, Factory};
use priory_intake::intake::{self, OUTPUT, TASK_ACTED as ACTED, TASK_CLAIMED as CLAIMED};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::json;

/// Why a write to another runner's task is refused before it is sent.
pub enum Refused {
    /// This runner knows no such task, or not enough of it.
    Unknown(String),
    /// This runner's copy shows the task held elsewhere or at another generation.
    Stale(String),
}

/// What a person sends to another runner's task.
pub struct TaskAct<'a> {
    pub act: &'a str,
    pub runner: &'a str,
    pub key: &'a str,
    pub generation: i64,
    pub text: Option<&'a str>,
    pub step: Option<&'a str>,
    /// `cli` or `serve`.
    pub by: &'a str,
}

/// Publishes a person's action on runner `act.runner`'s task of `act.key`, which that runner
/// applies when it reads it. Returns the submission id its `priory.task.applied` names.
pub fn act(log: &EventLog, act: &TaskAct) -> Result<String, Unsent> {
    let mut data = json!({
        "key": act.key, "generation": act.generation, "act": act.act, "by": act.by,
    });
    if let Some(text) = act.text {
        data["text"] = json!(text);
    }
    if let Some(step) = act.step {
        data["step"] = json!(step);
    }
    send_to(
        log,
        ACTED,
        act.runner,
        &format!("{}:{}", act.runner, act.key),
        data,
        None,
    )
}

/// Publishes a claim that gives the task of `key` to `runner`, from the runner that owns it. While
/// the owner's lease is live it may be cut off and still running the task, so only `force` gives it.
pub fn give(
    factory: &Factory,
    db: &Connection,
    key: &str,
    runner: &str,
    force: bool,
) -> Result<String, String> {
    if !factory.runners.contains_key(runner) {
        return Err(format!("runner {runner} has no runner file in runners/"));
    }
    crate::link::refuse_while_unreachable(db)?;
    let local = db
        .query_row(
            "SELECT trigger FROM tasks WHERE key = ?1 AND trigger IN (?2, ?3) LIMIT 1",
            params![key, crate::tools::LEAD_TRIGGER, crate::consult::TRIGGER],
            |row| row.get::<_, String>(0),
        )
        .optional()
        .map_err(|error| error.to_string())?;
    match local.as_deref() {
        Some(crate::tools::LEAD_TRIGGER) => {
            return Err(format!(
                "{key} is a lead task, which stays on the runner of the ask it answers"
            ));
        }
        Some(_) => {
            return Err(format!(
                "{key} is a consult task, which stays on the runner of the consult it answers"
            ));
        }
        None => {}
    }
    let owned = db
        .query_row(
            "SELECT runner, request, hold FROM claims WHERE key = ?1",
            [key],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            },
        )
        .optional()
        .map_err(|error| error.to_string())?;
    let Some((from, request, _)) = owned.filter(|(_, _, held)| held != "ended") else {
        return Err(format!("no runner holds {key}"));
    };
    if from == runner {
        return Err(format!("runner {runner} holds {key} already"));
    }
    let alive = db
        .query_row(
            "SELECT alive FROM leases WHERE runner = ?1",
            [&from],
            |row| row.get::<_, i64>(0),
        )
        .optional()
        .map_err(|error| error.to_string())?
        .and_then(|second| Timestamp::from_second(second).ok());
    let now = intake::now()?;
    let diocese = diocese(db).map_err(|error| error.to_string())?;
    if let Some(alive) = alive.filter(|alive| !force && !lapsed(Some(*alive), diocese, now)) {
        let diocese = diocese.filter(|diocese| diocese.counts(now));
        if let Some(diocese) = diocese.filter(|diocese| diocese.frozen(now)) {
            return Err(format!(
                "runner {from}'s lease is frozen: no diocese heartbeat since {}, so the log may have been down. Pass --force to give {key} now",
                diocese.last
            ));
        }
        let start = diocese.map_or(alive, |diocese| alive.max(diocese.back));
        return Err(format!(
            "runner {from}'s lease lasts until {}, and {from} may still run {key}: give it then, or pass --force",
            start + LEASE
        ));
    }
    let claim =
        json!({ "key": key, "runner": runner, "request": request, "from": from, "given": true });
    publish(factory.log(), &Message::new(CLAIMED, claim).subject(key))?;
    Ok(format!(
        "{key} given to runner {runner}: {runner} takes it and {from} drops it as each reads the log"
    ))
}

pub(crate) fn publish(log: &EventLog, message: &Message) -> Result<(), Unsent> {
    publish_all(log, std::slice::from_ref(message)).map_err(|(_, unsent)| unsent)
}

/// Publishes `messages` in order on one connection, or says how many it published before one failed.
pub(crate) fn publish_all(log: &EventLog, messages: &[Message]) -> Result<(), (usize, Unsent)> {
    let log =
        priory_intake::log::open(log).map_err(|error| (0, Unsent::Nothing(error.to_string())))?;
    log.declare(&intake::output())
        .map_err(|error| (0, Unsent::Nothing(error.to_string())))?;
    for (sent, message) in messages.iter().enumerate() {
        let mut message = message.clone();
        // An autopilot setting is ordered by when the person made it, not when the log took it.
        if message.kind != priory_intake::intake::AUTOPILOT_SET {
            message = message.time(intake::now().map_err(|why| (sent, Unsent::Nothing(why)))?);
        }
        // The publish may have reached the log before it failed, such as a commit whose answer the
        // connection lost.
        log.publish(OUTPUT, &message).map_err(|error| {
            if priory_intake::log::unreachable(&*error) {
                return (
                    sent,
                    Unsent::Unconfirmed(format!("{error}: try again when it is back")),
                );
            }
            (
                sent,
                Unsent::Unconfirmed(format!("publish on {OUTPUT}: {error}")),
            )
        })?;
    }
    Ok(())
}

/// Why a message for the log may not be on it.
#[derive(Debug)]
pub enum Unsent {
    /// It failed before the publish, so the log does not hold it.
    Nothing(String),
    /// The publish itself failed, after which the log may still hold it.
    Unconfirmed(String),
}

impl Unsent {
    /// What a person reads: a retry is safe after `Nothing`, and after `Unconfirmed` they first
    /// read `what` to see whether the log took it.
    pub fn said(self, what: &str) -> String {
        match self {
            Unsent::Nothing(why) => why,
            Unsent::Unconfirmed(why) => {
                format!("{why}. The log may hold it: read the {what} before you retry")
            }
        }
    }
}

impl From<Unsent> for String {
    fn from(unsent: Unsent) -> String {
        match unsent {
            Unsent::Nothing(why) | Unsent::Unconfirmed(why) => why,
        }
    }
}
