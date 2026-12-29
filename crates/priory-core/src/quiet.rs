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

/// Ends the quiet that holds at `now`, so each unacknowledged alarm notifies again once.
pub fn off(db: &Connection, now: Timestamp) -> rusqlite::Result<String> {
    let now = now.strftime("%Y-%m-%dT%H:%M:%SZ").to_string();
    let ended = db.execute("UPDATE quiet SET until = ?1 WHERE until > ?1", [&now])?;
    Ok(match ended {
        0 => "notifications were not quiet".to_owned(),
        _ => format!(
            "notifications are on again since {now}: each unacknowledged alarm notifies again"
        ),
    })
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

/// `{"quiet": {"until": TIME}}` or `{"quiet": "off"}`: `POST /api/quiet`'s line, which does what
/// `priory quiet` does.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Line {
    pub quiet: To,
}

/// The end a quiet line sets, or `off`.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase", deny_unknown_fields)]
pub enum To {
    Until(String),
    Off,
}

/// Applies a quiet line at `now`.
pub(crate) fn apply(db: &Connection, line: &Line, now: Timestamp) -> rusqlite::Result<String> {
    match &line.quiet {
        To::Until(until) => set(db, until),
        To::Off => off(db, now),
    }
}
