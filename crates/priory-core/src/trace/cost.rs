//! A runner says on the log what each priced record of its trace spent, so every machine counts it.

use super::{DEBATE_TURN, SUBAGENT, Trace};
use herdr_bus::Message;
use jiff::Timestamp;
use priory_intake::intake::{self, STEP_COST};
use rusqlite::{OptionalExtension, Transaction};
use serde_json::{Value, json};
use uuid::Uuid;

const STEP_ENDED: &str = "factory.step.ended";
const HANDLER: &str = "factory.handler.called";
const SUMMARIZER: &str = "factory.summarizer.called";
const GUIDE: &str = "factory.guide.called";

/// The record types a cost message can carry.
pub(crate) const PRICED_TYPES: [&str; 6] = [
    STEP_ENDED,
    DEBATE_TURN,
    HANDLER,
    SUMMARIZER,
    GUIDE,
    SUBAGENT,
];

/// Whether `priory costs` prices a record of `kind` with `data`: a model step that is no debate, a
/// debate turn, or a handler, summarizer, guide or subagent call.
fn priced(kind: &str, data: &Value) -> bool {
    match kind {
        STEP_ENDED => data["decider"] == "model" && data.get("debate").is_none(),
        _ => PRICED_TYPES.contains(&kind),
    }
}

/// Queues the cost message of trace record `id` when this daemon is a runner.
pub(super) fn publish(
    tx: &Transaction,
    trace: &Trace,
    id: &str,
    kind: &str,
    time: &str,
    data: &Value,
) -> rusqlite::Result<()> {
    match trace.runner.as_deref() {
        Some(runner) => send(tx, runner, id, kind, time, data),
        None => Ok(()),
    }
}

/// Queues the cost message of trace record `id`, of `kind` at `time` with `data`, from `runner`,
/// when the record is priced. Its id is the record's, so sending it again adds nothing.
pub(crate) fn send(
    tx: &Transaction,
    runner: &str,
    id: &str,
    kind: &str,
    time: &str,
    data: &Value,
) -> rusqlite::Result<()> {
    if !priced(kind, data) {
        return Ok(());
    }
    let Ok(id) = Uuid::parse_str(id) else {
        return Ok(());
    };
    let number = |field: &str| {
        data[field]
            .as_str()
            .and_then(|text| text.parse::<i64>().ok())
    };
    let (repo, lane) = tx
        .query_row(
            "SELECT repo, lane FROM tasks WHERE id = ?1",
            [number("task")],
            |row| {
                Ok((
                    row.get::<_, Option<String>>(0)?,
                    row.get::<_, Option<String>>(1)?,
                ))
            },
        )
        .optional()?
        .unwrap_or_default();
    let agent = match kind {
        HANDLER => Some("handler".to_owned()),
        SUMMARIZER => Some("summarizer".to_owned()),
        GUIDE => Some("guide".to_owned()),
        _ => tx
            .query_row(
                "SELECT agent FROM runs WHERE id = ?1",
                [number("run")],
                |row| row.get::<_, Option<String>>(0),
            )
            .optional()?
            .flatten()
            .or_else(|| data["agent"].as_str().map(str::to_owned)),
    };
    let tokens = &data["tokens"];
    let key = data["key"].as_str();
    let cost = json!({
        "runner": runner,
        "type": kind,
        "time": time,
        "key": key,
        "workflow": data["workflow"],
        "step": data["step"],
        "agent": agent,
        "model": data["model"],
        "machine": data["machine"],
        "repo": repo.or_else(|| data["repo"].as_str().map(str::to_owned)),
        "lane": data["lane"].as_str().map(str::to_owned).or(lane),
        "tokens": tokens.is_object().then(|| {
            let mut counts = json!({
                "input": tokens["input"], "output": tokens["output"],
                "cache_read": tokens["cache_read"], "cache_write": tokens["cache_write"],
            });
            if tokens.get("cache_write_1h").is_some() {
                counts["cache_write_1h"] = tokens["cache_write_1h"].clone();
            }
            counts
        }),
    });
    let message = Message::new(STEP_COST, cost)
        .id(id)
        .time(intake::now().unwrap_or_else(|_| Timestamp::now()))
        .subject(key.unwrap_or(runner));
    crate::runners::send(tx, &message)
}

#[cfg(test)]
mod tests;
