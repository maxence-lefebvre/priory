//! The limits a journal write must keep: an entry's or a document's size, the journal's total, and
//! which journal a task's message may reach.

use super::{DOCUMENT_LIMIT, ENTRY_LIMIT, JOURNAL_LIMIT, PENDING};
use rusqlite::{Connection, params};

/// Why an entry of `kind`, or a document of `name`, with a body of `bytes` is refused, if it is.
pub(super) fn refused(entry: bool, label: &str, bytes: usize) -> Option<String> {
    let what = if entry {
        "an entry's kind"
    } else {
        "a document's name"
    };
    if label.trim().is_empty() || label.len() > 200 || label.chars().any(char::is_control) {
        return Some(format!("{what} is one line of at most 200 bytes"));
    }
    let (limit, shape) = if entry {
        (ENTRY_LIMIT, "an entry")
    } else {
        (DOCUMENT_LIMIT, "a document")
    };
    (bytes > limit).then(|| {
        format!(
            "{shape} holds at most {} KB: this one is {bytes} bytes, so nothing was written",
            limit / 1024
        )
    })
}

/// The bytes trigger `trigger`'s journal holds apart from the document `name`, which a put
/// replaces. With `confirmed`, only what every runner applied from the log; else also this
/// runner's writes on their way, each pending put in place of the document it replaces.
pub(super) fn used(
    db: &Connection,
    trigger: &str,
    name: Option<&str>,
    confirmed: bool,
) -> rusqlite::Result<usize> {
    let sql = if confirmed {
        "SELECT coalesce((SELECT sum(length(CAST(body AS BLOB))) FROM journal_entries
                          WHERE trigger = ?1 AND seq IS NOT NULL), 0)
              + coalesce((SELECT sum(length(CAST(body AS BLOB))) FROM journal_documents
                          WHERE trigger = ?1 AND name IS NOT ?2), 0)"
            .to_owned()
    } else {
        format!(
            "WITH pending AS ({PENDING})
             SELECT coalesce((SELECT sum(length(CAST(body AS BLOB))) FROM journal_entries
                              WHERE trigger = ?1), 0)
                  + coalesce((SELECT sum(length(CAST(body AS BLOB))) FROM journal_documents
                              WHERE trigger = ?1 AND name IS NOT ?2
                                AND name NOT IN (SELECT name FROM pending)), 0)
                  + coalesce((SELECT sum(length(CAST(body AS BLOB))) FROM pending
                              WHERE name IS NOT ?2), 0)"
        )
    };
    db.query_row(&sql, params![trigger, name], |row| row.get::<_, i64>(0))
        .map(|bytes| usize::try_from(bytes).unwrap_or(usize::MAX))
}

pub(super) fn full(trigger: &str, bytes: usize) -> String {
    format!(
        "the journal of {trigger} holds at most {} MB: this write would take it to {bytes} bytes, so nothing was written",
        JOURNAL_LIMIT / 1024 / 1024
    )
}

/// Whether the log held, before inbox position `before` when given, a request of task `key` by
/// trigger `trigger`. Every runner records every request, so every runner answers alike, and a
/// message that names a task no trigger requested reaches no journal.
pub(super) fn requested(
    db: &Connection,
    key: &str,
    trigger: &str,
    before: Option<i64>,
) -> rusqlite::Result<bool> {
    db.query_row(
        "SELECT EXISTS (SELECT 1 FROM inbox
           WHERE type = 'factory.task.requested' AND json_extract(data, '$.key') = ?1
             AND json_extract(data, '$.trigger') = ?2 AND (?3 IS NULL OR seq < ?3))",
        params![key, trigger, before],
        |row| row.get(0),
    )
}

/// Whether journal `journal` is trigger `trigger`'s own, or the journal of the abbot whose label
/// the log's request of task `key` by that trigger, before inbox position `before`, carried.
pub(super) fn kept_in(
    db: &Connection,
    key: &str,
    trigger: &str,
    journal: &str,
    before: Option<i64>,
) -> rusqlite::Result<bool> {
    let abbot = journal.strip_prefix("abbot-");
    if journal == trigger && abbot.is_none() {
        return Ok(true);
    }
    let Some(abbot) = abbot else {
        return Ok(false);
    };
    // `abbot-<id>.<key>` is the project `key`'s journal: no abbot id holds a dot.
    let (abbot, project) = match abbot.split_once('.') {
        Some((abbot, project)) => (abbot, Some(project)),
        None => (abbot, None),
    };
    db.query_row(
        "SELECT EXISTS (SELECT 1 FROM inbox
           WHERE type = 'factory.task.requested' AND json_extract(data, '$.key') = ?1
             AND json_extract(data, '$.trigger') = ?2 AND json_extract(data, '$.labels.abbot') = ?3
             AND json_extract(data, '$.labels.project') IS ?5
             AND (?4 IS NULL OR seq < ?4))",
        params![key, trigger, abbot, before, project],
        |row| row.get(0),
    )
}
