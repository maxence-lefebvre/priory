//! Call ids: a line sent again after its reply was lost gets the reply it had, and is applied once.

use rusqlite::{Connection, OptionalExtension, params};

/// `{"call": id, "line": text}`: a line with the id its client gave it.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Envelope {
    pub call: String,
    pub line: String,
}

/// The line `text` carries, with or without its call id: for a reply that changes nothing.
pub(crate) fn inner(text: &str) -> String {
    parts(text).1
}

/// The call id `text` carries, if any, and its line.
pub(crate) fn parts(text: &str) -> (Option<String>, String) {
    serde_json::from_str::<Envelope>(text).map_or_else(
        |_| (None, text.to_owned()),
        |envelope| (Some(envelope.call), envelope.line),
    )
}

/// What a line sent again gets when the daemon took it and stopped before it answered.
pub(crate) const UNANSWERED: &str =
    "the daemon may have applied this call before it stopped: read the state before you retry";

/// The reply stored for `call`, `Some(None)` when it was taken and never answered.
pub(crate) fn stored(db: &Connection, call: &str) -> rusqlite::Result<Option<Option<String>>> {
    db.query_row("SELECT reply FROM replies WHERE call = ?1", [call], |row| {
        row.get(0)
    })
    .optional()
}

/// Notes that `call` is taken, before it is applied.
pub(crate) fn take(db: &Connection, call: &str) -> rusqlite::Result<()> {
    db.execute("INSERT INTO replies (call) VALUES (?1)", [call])?;
    Ok(())
}

/// Forgets the calls a start before this one already replayed the spools for, and marks the rest.
/// A hook spools its line once its reply is lost, so its call may outlive the daemon that took it,
/// but never the start after that daemon's next one.
pub(crate) fn replayed(db: &Connection) -> rusqlite::Result<()> {
    db.execute_batch(
        "DELETE FROM replies WHERE replayed = 1;
         UPDATE replies SET replayed = 1;",
    )
}

pub(crate) fn answered(db: &Connection, call: &str, reply: &str) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE replies SET reply = ?2 WHERE call = ?1",
        params![call, reply],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_call_older_than_an_hour_is_still_known_to_the_spool_it_waits_in() {
        let db = crate::state::memory();
        take(&db, "spooled").unwrap();
        answered(&db, "spooled", "ok").unwrap();
        db.execute(
            "UPDATE replies SET taken = strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-1 day')",
            [],
        )
        .unwrap();

        take(&db, "later").unwrap();
        replayed(&db).unwrap();

        assert!(stored(&db, "spooled").unwrap().is_some());
        replayed(&db).unwrap();
        assert_eq!(stored(&db, "spooled").unwrap(), None);
    }
}
