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

/// Forgets that `call` is taken, when nothing applied it, so its next arrival applies it.
pub(crate) fn untake(db: &Connection, call: &str) -> rusqlite::Result<()> {
    db.execute("DELETE FROM replies WHERE call = ?1", [call])?;
    Ok(())
}

/// How long after its take a call id may still arrive: far past a client's 30 seconds of retries
/// and a hook's write to its spool, which ends within a minute.
const KEEP: &str = "-3600 seconds";

/// The time a daemon start notes before it replays the spools.
pub(crate) fn now(db: &Connection) -> rusqlite::Result<String> {
    db.query_row("SELECT strftime('%Y-%m-%dT%H:%M:%SZ', 'now')", [], |row| {
        row.get(0)
    })
}

/// Forgets the calls taken `KEEP` before `started`, once a replay that began at `started` ended.
/// No client sends them again by then, and the replay applied every spooled line that carried one.
pub(crate) fn forget(db: &Connection, started: &str) -> rusqlite::Result<()> {
    db.execute(
        "DELETE FROM replies WHERE taken < strftime('%Y-%m-%dT%H:%M:%SZ', ?1, ?2)",
        params![started, KEEP],
    )?;
    Ok(())
}

/// Forgets the calls taken over `KEEP` ago, except those a spooled line still carries: a running
/// daemon's spools are replayed only at the next start.
pub(crate) fn forget_unspooled(db: &Connection, spooled: &[String]) -> rusqlite::Result<()> {
    let kept: Vec<String> = spooled.iter().filter_map(|line| parts(line).0).collect();
    db.execute(
        "DELETE FROM replies WHERE taken < strftime('%Y-%m-%dT%H:%M:%SZ', 'now', ?1)
         AND call NOT IN (SELECT value FROM json_each(?2))",
        params![KEEP, serde_json::to_string(&kept).expect("strings encode")],
    )?;
    Ok(())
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

    fn taken_ago(db: &Connection, call: &str, ago: &str) {
        take(db, call).unwrap();
        db.execute(
            "UPDATE replies SET taken = strftime('%Y-%m-%dT%H:%M:%SZ', 'now', ?2) WHERE call = ?1",
            params![call, ago],
        )
        .unwrap();
    }

    #[test]
    fn starts_within_the_hour_after_a_call_keep_it_however_many() {
        let db = crate::state::memory();
        taken_ago(&db, "recent", "-59 minutes");

        for _ in 0..3 {
            forget(&db, &now(&db).unwrap()).unwrap();
        }

        assert_eq!(stored(&db, "recent").unwrap(), Some(None));
    }

    #[test]
    fn a_start_over_an_hour_after_a_call_forgets_it_after_its_replay() {
        let db = crate::state::memory();
        taken_ago(&db, "old", "-61 minutes");
        taken_ago(&db, "recent", "-1 minute");

        forget(&db, &now(&db).unwrap()).unwrap();

        assert_eq!(stored(&db, "old").unwrap(), None);
        assert_eq!(stored(&db, "recent").unwrap(), Some(None));
    }

    #[test]
    fn a_running_daemon_keeps_an_old_call_a_spool_still_carries() {
        let db = crate::state::memory();
        taken_ago(&db, "old", "-61 minutes");
        taken_ago(&db, "spooled", "-61 minutes");
        taken_ago(&db, "recent", "-1 minute");
        let spool = [
            r#"{"call":"spooled","line":"{}"}"#.to_owned(),
            "a plain line".to_owned(),
        ];

        forget_unspooled(&db, &spool).unwrap();

        assert_eq!(stored(&db, "old").unwrap(), None);
        assert_eq!(stored(&db, "spooled").unwrap(), Some(None));
        assert_eq!(stored(&db, "recent").unwrap(), Some(None));
    }
}
