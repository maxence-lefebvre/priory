//! Acts on another runner's task, gifts and publishing to the log.

use super::{LEASE, called, diocese, lapsed, send_to};
use herdr_bus::Message;
use jiff::Timestamp;
use priory_factory::factory::EventLog;
use priory_factory::filters::Filter;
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
    /// The say `unsay` takes back, as `<runner>:<prompt>`.
    pub say: Option<&'a str>,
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
    if let Some(say) = act.say {
        data["say"] = json!(say);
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

/// A person's give of the task of `key` to runner `to`.
pub struct Gift<'a> {
    pub key: &'a str,
    pub to: &'a str,
    /// The runner the person saw holding the task, which must still hold it.
    pub from: Option<&'a str>,
    /// Gives it while the owner's lease is live, when it may still run the task.
    pub force: bool,
    /// `to`'s filters, when the give must honour them now.
    pub filters: Option<&'a [Filter]>,
    /// A UUID the client makes once per press: a resend publishes nothing and gets the first reply.
    pub call: Option<uuid::Uuid>,
    /// `cli` or `serve`.
    pub by: &'a str,
}

/// Why a give is refused before its claim is sent.
pub enum Ungiven {
    /// No such runner, or no runner holds the key.
    Unknown(String),
    /// Another runner holds the key than the person saw, or its owner may still run it.
    Stale(String),
    /// The task may not go to that runner.
    Refused(String),
    Unsent(Unsent),
}

impl From<Ungiven> for String {
    fn from(ungiven: Ungiven) -> String {
        match ungiven {
            Ungiven::Unknown(why) | Ungiven::Stale(why) | Ungiven::Refused(why) => why,
            Ungiven::Unsent(unsent) => unsent.into(),
        }
    }
}

/// Publishes a claim that gives the task of `gift.key` to `gift.to`, from the runner that owns it,
/// and returns what a person reads. While the owner's lease is live it may be cut off and still
/// running the task, so only `force` gives it. `runners` are the factory's runner files.
pub fn give(
    log: &EventLog,
    runners: &[String],
    db: &Connection,
    gift: &Gift,
) -> Result<String, Ungiven> {
    let (key, runner) = (gift.key, gift.to);
    let failed = |error: rusqlite::Error| Ungiven::Unsent(Unsent::Nothing(error.to_string()));
    let id = gift
        .call
        .map(|call| called(call, CLAIMED, key, &json!({ "to": runner })));
    if let Some(id) = id {
        let sent = db
            .query_row(
                "SELECT json_extract(data, '$.from') FROM inbox WHERE id = ?1 AND type = ?2",
                params![id.to_string(), CLAIMED],
                |row| row.get::<_, String>(0),
            )
            .optional()
            .map_err(failed)?;
        if let Some(from) = sent {
            return Ok(given(key, runner, &from));
        }
    }
    let claimed = claim(log, runners, db, gift, id);
    // This machine may not have read the first send yet, while a claim it did read moved the key.
    match (claimed, id, gift.from) {
        (Err(Ungiven::Stale(_) | Ungiven::Refused(_)), Some(id), Some(from))
            if newest_hold(log, id) =>
        {
            Ok(given(key, runner, from))
        }
        (claimed, _, _) => claimed,
    }
}

/// Whether the newest page of the log holds message `id`.
fn newest_hold(log: &EventLog, id: uuid::Uuid) -> bool {
    priory_intake::log::open(log)
        .and_then(|log| log.messages(OUTPUT, None, 512))
        .is_ok_and(|page| page.iter().any(|stored| stored.message.id == id))
}

fn claim(
    log: &EventLog,
    runners: &[String],
    db: &Connection,
    gift: &Gift,
    id: Option<uuid::Uuid>,
) -> Result<String, Ungiven> {
    let (key, runner) = (gift.key, gift.to);
    let failed = |error: rusqlite::Error| Ungiven::Unsent(Unsent::Nothing(error.to_string()));
    if !runners.iter().any(|known| known == runner) {
        let seen = db
            .query_row("SELECT 1 FROM leases WHERE runner = ?1", [runner], |_| {
                Ok(())
            })
            .optional()
            .map_err(failed)?;
        if seen.is_some() {
            return Err(Ungiven::Refused(format!(
                "runner {runner} left the factory: its runner file is gone"
            )));
        }
        return Err(Ungiven::Unknown(format!(
            "runner {runner} has no runner file in runners/"
        )));
    }
    crate::link::refuse_while_unreachable(db)
        .map_err(|why| Ungiven::Unsent(Unsent::Nothing(why)))?;
    let local = db
        .query_row(
            "SELECT trigger FROM tasks WHERE key = ?1 AND trigger IN (?2, ?3) LIMIT 1",
            params![key, crate::tools::LEAD_TRIGGER, crate::consult::TRIGGER],
            |row| row.get::<_, String>(0),
        )
        .optional()
        .map_err(failed)?;
    match local.as_deref() {
        Some(crate::tools::LEAD_TRIGGER) => {
            return Err(Ungiven::Refused(format!(
                "{key} is a lead task, which stays on the runner of the ask it answers"
            )));
        }
        Some(_) => {
            return Err(Ungiven::Refused(format!(
                "{key} is a consult task, which stays on the runner of the consult it answers"
            )));
        }
        None => {}
    }
    let owned = db
        .query_row(
            "SELECT claims.runner, claims.request, claims.hold, request.data
             FROM claims LEFT JOIN inbox AS request ON request.id = claims.request
             WHERE claims.key = ?1",
            [key],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, Option<String>>(3)?,
                ))
            },
        )
        .optional()
        .map_err(failed)?;
    let Some((from, request, _, data)) = owned.filter(|(_, _, held, _)| held != "ended") else {
        return Err(Ungiven::Unknown(format!("no runner holds {key}")));
    };
    if let Some(seen) = gift.from.filter(|seen| *seen != from) {
        return Err(Ungiven::Stale(format!(
            "runner {from} holds {key} now, not runner {seen}"
        )));
    }
    if from == runner {
        return Err(Ungiven::Refused(format!(
            "runner {runner} holds {key} already"
        )));
    }
    let now = intake::now().map_err(|why| Ungiven::Unsent(Unsent::Nothing(why)))?;
    if let Some(filters) = gift.filters {
        let data = data.and_then(|data| serde_json::from_str(&data).ok());
        let labels = super::labels(&data.unwrap_or_default());
        if let Some(refused) = super::refused_by(runner, filters, &labels, now) {
            return Err(Ungiven::Refused(refused));
        }
    }
    let alive = db
        .query_row(
            "SELECT alive FROM leases WHERE runner = ?1",
            [&from],
            |row| row.get::<_, i64>(0),
        )
        .optional()
        .map_err(failed)?
        .and_then(|second| Timestamp::from_second(second).ok());
    let diocese = diocese(db).map_err(failed)?;
    if let Some(alive) = alive.filter(|alive| !gift.force && !lapsed(Some(*alive), diocese, now)) {
        let diocese = diocese.filter(|diocese| diocese.counts(now));
        if let Some(diocese) = diocese.filter(|diocese| diocese.frozen(now)) {
            return Err(Ungiven::Stale(format!(
                "runner {from}'s lease is frozen: no diocese heartbeat since {}, so the log may have been down. Pass --force to give {key} now",
                diocese.last
            )));
        }
        let start = diocese.map_or(alive, |diocese| alive.max(diocese.back));
        return Err(Ungiven::Stale(format!(
            "runner {from}'s lease lasts until {}, and {from} may still run {key}: give it then, or pass --force",
            start + LEASE
        )));
    }
    let claim = json!({
        "key": key, "runner": runner, "request": request, "from": from, "given": true,
        "by": gift.by,
    });
    let mut message = Message::new(CLAIMED, claim).subject(key);
    if let Some(id) = id {
        message.id = id;
    }
    publish(log, &message).map_err(Ungiven::Unsent)?;
    Ok(given(key, runner, &from))
}

fn given(key: &str, runner: &str, from: &str) -> String {
    format!(
        "{key} given to runner {runner}: {runner} takes it and {from} drops it as each reads the log"
    )
}

pub(crate) fn publish(log: &EventLog, message: &Message) -> Result<(), Unsent> {
    publish_all(log, std::slice::from_ref(message)).map_err(|(_, unsent)| unsent)
}

/// Publishes `messages` in order on one connection, or says how many it published before one failed.
pub(crate) fn publish_all(log: &EventLog, messages: &[Message]) -> Result<(), (usize, Unsent)> {
    let log = opened(log).map_err(|unsent| (0, unsent))?;
    for (sent, message) in messages.iter().enumerate() {
        let mut message = message.clone();
        // An autopilot setting is ordered by when the person made it, not when the log took it.
        if message.kind != priory_intake::intake::AUTOPILOT_SET {
            message = message.time(intake::now().map_err(|why| (sent, Unsent::Nothing(why)))?);
        }
        log.publish(OUTPUT, &message)
            .map_err(|error| (sent, unconfirmed(&*error)))?;
    }
    Ok(())
}

/// Publishes `messages` together in one statement, which costs the round trips of one publish.
pub(crate) fn publish_together(log: &EventLog, messages: &[Message]) -> Result<(), Unsent> {
    let log = opened(log)?;
    let now = intake::now().map_err(Unsent::Nothing)?;
    let stamped: Vec<Message> = messages
        .iter()
        .map(|message| message.clone().time(now))
        .collect();
    log.publish_all(OUTPUT, &stamped)
        .map_err(|error| unconfirmed(&*error))
}

/// The log, with its output declared.
fn opened(log: &EventLog) -> Result<Box<dyn priory_intake::log::Log>, Unsent> {
    let log = priory_intake::log::open(log).map_err(|error| Unsent::Nothing(error.to_string()))?;
    log.declare(&intake::output())
        .map_err(|error| Unsent::Nothing(error.to_string()))?;
    Ok(log)
}

/// Why a publish failed. It may have reached the log before it failed, such as a commit whose
/// answer the connection lost.
fn unconfirmed(error: &(dyn std::error::Error + 'static)) -> Unsent {
    if priory_intake::log::unreachable(error) {
        return Unsent::Unconfirmed(format!("{error}: try again when it is back"));
    }
    Unsent::Unconfirmed(format!("publish on {OUTPUT}: {error}"))
}

/// Why a message for the log may not be on it.
#[derive(Debug, Clone)]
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
