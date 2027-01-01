//! The reports a person opened in the reader, kept per person on this machine, so every device
//! that reads this server shows the same marks (docs/daemon/reports.md#read-and-unread).

use rusqlite::{Connection, OptionalExtension, params};

/// The socket line of `POST /api/reports/read`: `{"report_read": {"person": ..., "report": ...}}`.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Line {
    pub report_read: Read,
}

/// `report` names a task of this machine by its number, or another runner's as `<runner>:<number>`.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Read {
    pub person: String,
    pub report: String,
}

/// The report `report` names, as its runner (`""` for this machine), its task's number and, for
/// another runner's, its task's key; none when no report is stored under that name.
fn found(db: &Connection, report: &str) -> rusqlite::Result<Option<(String, i64, Option<String>)>> {
    let Some((runner, number)) = report.split_once(':') else {
        let Ok(task) = report.parse::<i64>() else {
            return Ok(None);
        };
        let local = db
            .query_row("SELECT 1 FROM reports WHERE task = ?1", [task], |_| Ok(()))
            .optional()?;
        return Ok(local.map(|()| (String::new(), task, None)));
    };
    let Ok(task) = number.parse::<i64>() else {
        return Ok(None);
    };
    let key = db
        .query_row(
            "SELECT key FROM remote_reports WHERE runner = ?1 AND task = ?2",
            params![runner, task],
            |row| row.get::<_, String>(0),
        )
        .optional()?;
    Ok(key.map(|key| (runner.to_owned(), task, Some(key))))
}

/// Whether a report is stored under `report`.
pub fn exists(db: &Connection, report: &str) -> rusqlite::Result<bool> {
    Ok(found(db, report)?.is_some())
}

/// Records that `read.person` opened the report. A second read keeps the first one's time, and
/// a later write of the report leaves it read. Another runner's task number that now holds
/// another key counts as a new report.
pub fn put(db: &Connection, read: &Read) -> rusqlite::Result<Result<String, String>> {
    let Some((runner, task, key)) = found(db, &read.report)? else {
        return Ok(Err(format!("no report of task {}", read.report)));
    };
    let now = priory_runtime::clock::wall()
        .strftime("%Y-%m-%dT%H:%M:%SZ")
        .to_string();
    db.execute(
        "INSERT INTO report_reads (person, runner, task, key, read_at) VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT (person, runner, task) DO UPDATE SET key = excluded.key,
           read_at = excluded.read_at WHERE key IS NOT excluded.key",
        params![read.person, runner, task, key, now],
    )?;
    Ok(Ok(format!(
        "{} read the report of task {}",
        read.person, read.report
    )))
}

/// When `person` first opened the report `report` names, or none while it is unread.
pub fn read_at(db: &Connection, person: &str, report: &str) -> rusqlite::Result<Option<String>> {
    let Some((runner, task, key)) = found(db, report)? else {
        return Ok(None);
    };
    db.query_row(
        "SELECT read_at FROM report_reads
         WHERE person = ?1 AND runner = ?2 AND task = ?3 AND key IS ?4",
        params![person, runner, task, key],
        |row| row.get(0),
    )
    .optional()
}

/// Whether any report the list shows is unread by `me`.
pub fn any_unread(db: &Connection) -> rusqlite::Result<bool> {
    db.query_row(
        &format!(
            "SELECT EXISTS (SELECT 1 FROM ({}) WHERE read_at IS NULL)",
            super::heads::HEADS
        ),
        [],
        |row| row.get(0),
    )
}
