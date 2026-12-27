//! What each consumer of the log handled since its last acknowledgement. A pass acknowledges once
//! for a whole read, so a crash before that hands the read again: this keeps each message of it a
//! no-op the second time, whatever its kind.

use herdr_bus::Message;
use rusqlite::{Connection, OptionalExtension, Transaction, params};

/// The rows kept, newest first: far more than the messages of one read.
const KEPT: i64 = 5_000;

/// Whether `consumer` handled `message` already.
pub(crate) fn drained(
    db: &Connection,
    consumer: &str,
    message: &Message,
) -> rusqlite::Result<bool> {
    db.query_row(
        "SELECT 1 FROM drained WHERE consumer = ?1 AND id = ?2",
        params![consumer, message.id.to_string()],
        |_| Ok(()),
    )
    .optional()
    .map(|seen| seen.is_some())
}

/// Notes in `tx` that `consumer` handles `message`, and returns false when it handled it already.
pub(crate) fn drains(
    tx: &Transaction,
    consumer: &str,
    message: &Message,
) -> rusqlite::Result<bool> {
    let fresh = tx.execute(
        "INSERT OR IGNORE INTO drained (consumer, id) VALUES (?1, ?2)",
        params![consumer, message.id.to_string()],
    )? == 1;
    if fresh {
        tx.execute(
            "DELETE FROM drained WHERE at <= last_insert_rowid() - ?1",
            [KEPT],
        )?;
    }
    Ok(fresh)
}
