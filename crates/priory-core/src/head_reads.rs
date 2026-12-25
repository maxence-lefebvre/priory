//! The head of a pull request, read on GitHub just before the daemon tells a task of a red head.
//! The intake can read a pull request seconds before GitHub moves its head to a new push, so its
//! last checks still name the old head (docs/daemon/waits.md#red-checks-with-no-wait).

use crate::trace::Trace;
use herdr_bus::Message;
use rusqlite::{Connection, Transaction, TransactionBehavior, params};
use serde_json::{Value, json};

/// The inbox type of a read of a pull request's head, which names the head it read.
pub(crate) const HEAD_READ: &str = "priory.pull_request.head_read";

/// Whether the head of `resource` was read since its check `seq` at `head`. When not, records a
/// read for the daemon to start.
pub(crate) fn read(
    tx: &Transaction,
    resource: &str,
    head: &str,
    seq: i64,
) -> rusqlite::Result<bool> {
    let read: bool = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM inbox WHERE subject = ?1 AND type = ?2
           AND json_extract(data, '$.red_head') = ?3 AND seq > ?4)",
        params![subject(resource), HEAD_READ, head, seq],
        |row| row.get(0),
    )?;
    if !read {
        tx.execute(
            "INSERT INTO head_reads (resource, head_sha, seq) VALUES (?1, ?2, ?3)
             ON CONFLICT (resource, head_sha) DO UPDATE SET seq = max(seq, excluded.seq)",
            params![resource, head, seq],
        )?;
    }
    Ok(read)
}

/// The reads to start: each pull request, the red head and its check's inbox entry.
pub(crate) fn due(db: &Connection) -> rusqlite::Result<Vec<(String, String, i64)>> {
    db.prepare("SELECT resource, head_sha, seq FROM head_reads ORDER BY seq")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect()
}

/// Records `found`, the head of `resource` read for its red check `seq` at `head`, and judges that
/// check again: a newer head is the newest event of the pull request, so it wakes nobody. A failed
/// read names no head, so the red head is told as before.
pub(crate) fn found(
    db: &mut Connection,
    trace: &Trace,
    (resource, head, seq): (&str, &str, i64),
    found: Result<String, String>,
) -> rusqlite::Result<()> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    // A newer red check of the same head asked for a read of its own.
    let asked = tx.execute(
        "DELETE FROM head_reads WHERE resource = ?1 AND head_sha = ?2 AND seq = ?3",
        params![resource, head, seq],
    )?;
    let Some((repo, number)) = subject(resource)
        .rsplit_once('#')
        .and_then(|(repo, number)| Some((repo.to_owned(), number.parse::<u64>().ok()?)))
    else {
        return tx.commit();
    };
    if asked == 0 {
        return tx.commit();
    }
    let mut data = json!({ "repo": repo, "pull_request": number, "red_head": head, "red": seq });
    match found {
        Ok(sha) => data["head_sha"] = json!(sha),
        Err(error) => data["error"] = json!(crate::judge::cut(&error, 500)),
    }
    let id = uuid::Uuid::new_v5(
        &uuid::Uuid::NAMESPACE_OID,
        format!("priory head read {resource} {seq}").as_bytes(),
    );
    let message = Message::new(HEAD_READ, data)
        .id(id)
        .subject(subject(resource));
    crate::state::record(&tx, &message, None, "ignored", None)?;
    let checked: String = tx.query_row("SELECT data FROM inbox WHERE seq = ?1", [seq], |row| {
        row.get(0)
    })?;
    let checked: Value = serde_json::from_str(&checked).expect("inbox data is JSON");
    if let Some(task) = crate::red::again(&tx, trace, seq, &checked)? {
        tx.execute(
            "UPDATE inbox SET task = ?2, outcome = 'reopened' WHERE seq = ?1",
            params![seq, task],
        )?;
    }
    tx.commit()
}

/// The inbox subject of `resource`: `owner/name#7` for `github:owner/name#7`.
fn subject(resource: &str) -> &str {
    resource.strip_prefix("github:").unwrap_or(resource)
}
