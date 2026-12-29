//! `POST /api/handovers`: several hand-overs in one request, each sent to the daemon and answered
//! alone, so one refusal stops none of the others.

use super::{HandedAsk, HandoverBody, HandoversBody, SnoozeId, handover_line, refusal, send};
use priory_runtime::http::Reply;
use rusqlite::Connection;
use serde_json::{Value, json};
use std::path::Path;

/// The most asks one request hands over.
const MOST: usize = 50;

pub(super) fn write(db: &Connection, home: &Path, body: &[u8]) -> Reply {
    let body: HandoversBody = match serde_json::from_slice(body) {
        Ok(body) => body,
        Err(error) => return Reply::error(400, &error.to_string()),
    };
    if body
        .person
        .as_deref()
        .is_some_and(|person| person.trim().is_empty())
    {
        return Reply::error(
            400,
            "person is blank: name who it is, or leave it out for me",
        );
    }
    if body.asks.is_empty() || body.asks.len() > MOST {
        return Reply::error(400, &format!("send 1 to {MOST} asks"));
    }
    let mut handed = Vec::new();
    let mut refused = Vec::new();
    let mut unknown = Vec::new();
    let mut unsent = Vec::new();
    for ask in body.asks {
        let id = match &ask.id {
            SnoozeId::Number(id) => Value::from(*id),
            SnoozeId::Name(name) => Value::from(name.as_str()),
        };
        // Once the daemon is gone or slow, the rest wait for the person to send them again.
        if !unknown.is_empty() || !unsent.is_empty() {
            unsent.push(id);
            continue;
        }
        let reply = match one(db, home, ask, body.person.clone(), body.hold_ms) {
            Ok(ok) => {
                handed.push(json!({ "id": id, "ok": ok }));
                continue;
            }
            Err(reply) => reply,
        };
        let error = serde_json::from_slice::<Value>(&reply.body)
            .ok()
            .and_then(|body| body["error"].as_str().map(str::to_owned))
            .unwrap_or_default();
        match reply.status {
            503 => unsent.push(id),
            504 => {
                unknown.push(json!({ "id": id, "error": format!("it may still apply: {error}") }))
            }
            status => refused.push(json!({ "id": id, "status": status, "error": error })),
        }
    }
    let reply =
        json!({ "handed": handed, "refused": refused, "unknown": unknown, "unsent": unsent });
    Reply::json(200, reply.to_string())
}

/// Hands one ask over as `POST /api/asks/{id}/handover` does, and returns its `ok`, or the reply
/// that route would refuse it with.
fn one(
    db: &Connection,
    home: &Path,
    ask: HandedAsk,
    person: Option<String>,
    hold_ms: Option<u64>,
) -> Result<String, Reply> {
    let named = match ask.id {
        SnoozeId::Number(id) => id.to_string(),
        SnoozeId::Name(name) => name,
    };
    let id = match (named.parse::<i64>(), crate::tools::ask_named(db, &named)) {
        (Ok(id), _) | (_, Ok(id)) => id,
        (_, Err(_)) if named.contains(':') => {
            return Err(Reply::error(422, &crate::handover::remote(&named)));
        }
        (_, Err(error)) => return Err(Reply::error(404, &error)),
    };
    let body = HandoverBody {
        revision: ask.revision,
        person,
        call: ask.call,
        hold_ms,
    };
    let (line, sent) = handover_line(id, body)?;
    let reply = send(home, &line)?;
    match serde_json::from_str::<Result<String, String>>(&reply) {
        Ok(Ok(ok)) => Ok(ok),
        Ok(Err(why)) => Err(refusal(db, sent, &why)),
        Err(error) => Err(Reply::error(
            500,
            &format!("unreadable reply {reply:?}: {error}"),
        )),
    }
}
