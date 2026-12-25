//! Dropping a request and releasing the claim of its key.

use super::{publish, unaccepted_rows};
use herdr_bus::Message;
use jiff::Timestamp;
use priory_factory::factory::Factory;
use priory_intake::intake::{self, TASK_CLAIMED as CLAIMED, TASK_DROPPED as DROPPED};
use rusqlite::{Connection, Transaction, params};
use serde_json::json;

/// Which waiting requests to drop.
pub(super) struct Dropping<'a> {
    key: &'a str,
    /// Also the keys that extend `key` with a `.` suffix.
    extended: bool,
    /// Only requests no newer than this, so a late copy of an old close drops none.
    until: Option<Timestamp>,
    /// Only requests that an issue's entry into this Linear view made.
    view: Option<&'a str>,
}

impl<'a> Dropping<'a> {
    pub(super) fn key(key: &'a str) -> Self {
        Self {
            key,
            extended: false,
            until: None,
            view: None,
        }
    }
}

/// Takes back this runner's claims of `key`, and with `extended` of the keys that extend it with a
/// `.` suffix, that are not on the log yet: their requests wait again, unless another runner won. A claim on the log
/// stays, since builds that know no drop accept it, so every build must.
pub(crate) fn unclaim(tx: &Transaction, key: &str, extended: bool) -> rusqlite::Result<()> {
    let queued = tx
        .prepare(
            "SELECT sends.id, inbox.id FROM sends
             JOIN inbox ON inbox.id = json_extract(message, '$.data.request')
             WHERE json_extract(message, '$.type') = ?3
               AND json_extract(message, '$.data.from') IS NULL
               -- A request that became a task here is adopted by its claim, which stays.
               AND inbox.outcome IN ('claiming', 'elsewhere')
               AND (inbox.subject = ?1
                 OR ?2 AND substr(inbox.subject, 1, length(?1) + 1) = ?1 || '.')",
        )?
        .query_map(params![key, extended, CLAIMED], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (send, request) in queued {
        tx.execute("DELETE FROM sends WHERE id = ?1", [send])?;
        tx.execute(
            "UPDATE inbox SET outcome = 'unaccepted' WHERE id = ?1 AND outcome = 'claiming'",
            [request],
        )?;
    }
    Ok(())
}

/// Drops the unaccepted requests of a key that no runner holds, and returns how many. It leaves a
/// request whose claim is on the log.
pub(super) fn drop_requests(tx: &Transaction, drop: &Dropping) -> rusqlite::Result<usize> {
    unclaim(tx, drop.key, drop.extended)?;
    tx.execute(
        "UPDATE inbox SET outcome = 'dropped', reason = NULL
         WHERE outcome = 'unaccepted'
           AND (subject = ?1 OR ?2 AND substr(subject, 1, length(?1) + 1) = ?1 || '.')
           AND (?3 IS NULL OR julianday(time) <= julianday(?3))
           AND (?4 IS NULL OR EXISTS (SELECT 1 FROM inbox AS source
             WHERE source.id = json_extract(inbox.data, '$.source')
               AND source.type = 'linear.issue.entered'
               AND json_extract(source.data, '$.view') = ?4))
           AND NOT EXISTS (SELECT 1 FROM claims
             WHERE claims.key = inbox.subject AND claims.hold != 'ended')",
        params![
            drop.key,
            drop.extended,
            drop.until.map(|until| until.to_string()),
            drop.view
        ],
    )
}

/// Drops the waiting requests of the issue or pull request that `message` closes, of the review it
/// withdraws, or of the Linear view its issue left.
pub(super) fn closed(tx: &Transaction, message: &Message) -> rusqlite::Result<()> {
    let review = crate::route::review(message).filter(|_| crate::route::withdraws(message));
    let view = message.data["view"]
        .as_str()
        .filter(|_| message.kind == "linear.issue.left");
    let closes = [intake::ISSUE_CLOSED, intake::PR_CLOSED].contains(&message.kind.as_str())
        || view.is_some();
    let resource = review.or_else(|| {
        crate::route::resources(message)
            .into_iter()
            .next()
            .filter(|_| closes)
    });
    let Some(resource) = resource else {
        return Ok(());
    };
    drop_requests(
        tx,
        &Dropping {
            extended: closes,
            until: Some(message.time),
            view,
            ..Dropping::key(&resource)
        },
    )
    .map(|_| ())
}

/// Publishes a person's drop of the requests of `key` that no runner claimed.
pub fn drop_request(factory: &Factory, db: &Connection, key: &str) -> Result<String, String> {
    crate::link::refuse_while_unreachable(db)?;
    let data = json!({ "key": key, "by": "cli" });
    publish(factory.log(), &Message::new(DROPPED, data).subject(key))
        .map_err(|why| why.said("task"))?;
    Ok(format!(
        "drop of {key} sent: every runner drops its request as it reads the log, unless a runner claimed it first"
    ))
}

/// Whether a request of `key` waits here that no runner claimed.
pub fn waits(db: &Connection, key: &str) -> rusqlite::Result<bool> {
    Ok(unaccepted_rows(db)?.iter().any(|row| row["key"] == key))
}
