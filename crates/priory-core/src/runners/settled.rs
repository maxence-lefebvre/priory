//! A task request that a runner serves itself, with no claim, says so on the log: else every other
//! runner whose filters refuse it lists it as waiting for a claim that never comes.

use super::{send, stamped};
use herdr_bus::Message;
use priory_intake::intake::REQUEST_SETTLED as SETTLED;
use rusqlite::Transaction;
use serde_json::{Value, json};

/// How many request ids one backfill message names, so each stays near 8 KB.
const CHUNK: usize = 200;

/// Says on the log that runner `me` served `request` itself.
pub(crate) fn served(tx: &Transaction, me: &str, request: &Message) -> rusqlite::Result<()> {
    let id = request.id.to_string();
    let data = json!({ "runner": me, "requests": [id] });
    let key = crate::route::resources(request).into_iter().next();
    let settled = stamped(SETTLED, data, &format!("settled/{id}/{me}"));
    send(tx, &settled.subject(key.as_deref().unwrap_or(me)))
}

/// Applies another runner's settle, its message `data`: its requests that wait here go to it. A
/// request this machine claimed or dropped meanwhile keeps that outcome, so applying it again
/// changes nothing.
pub(crate) fn apply(tx: &Transaction, data: &Value, me: &str) -> rusqlite::Result<()> {
    if data["runner"].as_str() == Some(me) {
        return Ok(());
    }
    let requests = data["requests"].as_array().into_iter().flatten();
    for id in requests.filter_map(Value::as_str) {
        tx.execute(
            "UPDATE inbox SET outcome = 'elsewhere', reason = NULL
             WHERE id = ?1 AND outcome = 'unaccepted'",
            [id],
        )?;
    }
    Ok(())
}

/// Once, after the upgrade that brought settles: says on the log which requests runner `me` served
/// itself before, so the other runners stop listing them as waiting. Then applies every settle
/// this inbox already holds, which a build before settles recorded as `ignored`: a runner that
/// upgraded first sent its own then, and they clear what waits here whatever the upgrade order.
pub(crate) fn backfill(tx: &Transaction, me: &str) -> rusqlite::Result<()> {
    if tx.execute("DELETE FROM settle_backfill", [])? == 0 {
        return Ok(());
    }
    let read = tx
        .prepare("SELECT seq, data FROM inbox WHERE type = ?1 ORDER BY seq")?
        .query_map([SETTLED], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<Vec<(i64, String)>>>()?;
    for (seq, data) in read {
        apply(tx, &serde_json::from_str(&data).unwrap_or_default(), me)?;
        tx.execute("UPDATE inbox SET outcome = 'noted' WHERE seq = ?1", [seq])?;
    }
    let served = tx
        .prepare(
            "SELECT id FROM inbox WHERE type = ?1 AND outcome NOT IN
               ('unaccepted', 'claiming', 'elsewhere', 'pooled elsewhere', 'dropped', 'refused',
                'created', 'outsider')
             ORDER BY seq",
        )?
        .query_map([crate::route::TASK_REQUESTED], |row| row.get(0))?
        .collect::<rusqlite::Result<Vec<String>>>()?;
    for (index, requests) in served.chunks(CHUNK).enumerate() {
        let data = json!({ "runner": me, "requests": requests });
        let name = format!("settled/backfill/{me}/{index}");
        send(tx, &stamped(SETTLED, data, &name).subject(me))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
