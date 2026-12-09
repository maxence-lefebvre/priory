//! `priory quiet`: no notification and no repeat goes out until a time, and nothing is
//! acknowledged.

use jiff::Timestamp;
use rusqlite::{Connection, OptionalExtension};

/// Silences every notification and repeat until `until`, an RFC 3339 UTC time to the second. A
/// second quiet keeps the first one's start while it holds, and takes the new end.
pub fn set(db: &Connection, until: &str) -> rusqlite::Result<String> {
    db.execute(
        "INSERT INTO quiet (id, since, until)
           VALUES (1, strftime('%Y-%m-%dT%H:%M:%SZ', 'now'), ?1)
         ON CONFLICT (id) DO UPDATE SET until = ?1,
           since = CASE WHEN quiet.until > strftime('%Y-%m-%dT%H:%M:%SZ', 'now')
             THEN quiet.since ELSE excluded.since END",
        [until],
    )?;
    Ok(format!(
        "notifications are quiet until {until}: nothing is acknowledged, and each unacknowledged \
         alarm notifies again then"
    ))
}

/// The end of the quiet, held at `now` or already passed.
pub(crate) fn end(db: &Connection) -> rusqlite::Result<Option<Timestamp>> {
    let until: Option<String> = db
        .query_row("SELECT until FROM quiet WHERE id = 1", [], |row| row.get(0))
        .optional()?;
    Ok(until.and_then(|until| until.parse().ok()))
}

/// The end of the quiet while it holds at `now`.
pub(crate) fn until(db: &Connection, now: Timestamp) -> rusqlite::Result<Option<Timestamp>> {
    Ok(end(db)?.filter(|until| *until > now))
}
