//! The head of a pull request, read on GitHub just before the daemon tells a task of a red head.
//! The intake can read a pull request seconds before GitHub moves its head to a new push, so its
//! last checks still name the old head (docs/daemon/waits.md#red-checks-with-no-wait).

use crate::trace::Trace;
use herdr_bus::Message;
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use serde_json::{Value, json};

/// A pull request's head as GitHub read it, and how many of its checks still run, by name.
#[derive(Debug, PartialEq)]
pub(crate) struct Head {
    pub(crate) sha: String,
    pub(crate) running: u64,
    pub(crate) names: Vec<String>,
    /// The workflows with a run not completed at the head, when the read listed them.
    pub(crate) workflows: Option<Vec<String>>,
}

/// The inbox type of a read of a pull request's head, which names the head it read.
pub(crate) const HEAD_READ: &str = "priory.pull_request.head_read";

/// How long after a cancelled check completed its head is read: a workflow run again at the same
/// head, as for a label, cancels the old run before GitHub lists the new one's checks, and one
/// poll later they show as running.
const RERUN_WAIT_SECONDS: i64 = 90;

/// How long after a failed read of a head the daemon reads it again.
const RETRY_SECONDS: i64 = 30;

/// Reads the head `head` of `resource` again for its red check `seq`, `RETRY_SECONDS` from now,
/// since its last read failed and so decided nothing.
pub(crate) fn retry(
    tx: &Transaction,
    resource: &str,
    head: &str,
    seq: i64,
) -> rusqlite::Result<()> {
    tx.execute(
        "INSERT INTO head_reads (resource, head_sha, seq, after) VALUES (?1, ?2, ?3, unixepoch() + ?4)
         ON CONFLICT (resource, head_sha) DO NOTHING",
        params![resource, head, seq, RETRY_SECONDS],
    )
    .map(drop)
}

/// The read of the head of `resource` since its check `seq` at `head`, and after the inbox entry
/// `after`. When there is none, records a read for the daemon to start, after `RERUN_WAIT_SECONDS`
/// when the check was `cancelled`.
pub(crate) fn read(
    tx: &Transaction,
    resource: &str,
    (head, seq, after): (&str, i64, i64),
    cancelled: bool,
) -> rusqlite::Result<Option<Value>> {
    let read: Option<String> = tx
        .query_row(
            "SELECT data FROM inbox WHERE subject = ?1 AND type = ?2
               AND json_extract(data, '$.red_head') = ?3 AND seq > max(?4, ?5)
             ORDER BY seq DESC LIMIT 1",
            params![subject(resource), HEAD_READ, head, seq, after],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(read) = read {
        return Ok(Some(
            serde_json::from_str(&read).expect("inbox data is JSON"),
        ));
    }
    tx.execute(
        "INSERT INTO head_reads (resource, head_sha, seq, after) VALUES (?1, ?2, ?3,
           CASE WHEN ?4 THEN coalesce(unixepoch((SELECT json_extract(data, '$.time') FROM inbox
             WHERE seq = ?3)), 0) + ?5 ELSE 0 END)
         ON CONFLICT (resource, head_sha) DO UPDATE SET seq = max(seq, excluded.seq),
           after = max(after, excluded.after)",
        params![resource, head, seq, cancelled, RERUN_WAIT_SECONDS],
    )?;
    Ok(None)
}

/// Makes the next read of the head `head` of `resource` list its workflow runs too.
pub(crate) fn list_runs(tx: &Transaction, resource: &str, head: &str) -> rusqlite::Result<()> {
    tx.execute(
        "INSERT OR IGNORE INTO head_read_runs (resource, head_sha) VALUES (?1, ?2)",
        params![resource, head],
    )?;
    Ok(())
}

/// Whether the read of the head `head` of `resource` lists its workflow runs too.
pub(crate) fn lists_runs(db: &Connection, resource: &str, head: &str) -> rusqlite::Result<bool> {
    db.query_row(
        "SELECT EXISTS (SELECT 1 FROM head_read_runs WHERE resource = ?1 AND head_sha = ?2)",
        params![resource, head],
        |row| row.get(0),
    )
}

/// The reads to start now: each pull request, the red head and its check's inbox entry.
pub(crate) fn due(db: &Connection) -> rusqlite::Result<Vec<(String, String, i64)>> {
    db.prepare(
        "SELECT resource, head_sha, seq FROM head_reads WHERE after <= unixepoch() ORDER BY seq",
    )?
    .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
    .collect()
}

/// Records `found`, the head of `resource` read for its red check `seq` at `head`, and judges that
/// check again: a newer head is the newest event of the pull request, so it wakes nobody. A failed
/// read names no head, so the red head is told as before. A read names the checks that still run
/// at the head too. Then each open gate on the pull request judges again, and the tmux sessions
/// their firings end come back to kill.
pub(crate) fn found(
    db: &mut Connection,
    trace: &Trace,
    (resource, head, seq): (&str, &str, i64),
    found: Result<Head, String>,
) -> rusqlite::Result<Vec<String>> {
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
        tx.commit()?;
        return Ok(Vec::new());
    };
    if asked == 0 {
        tx.commit()?;
        return Ok(Vec::new());
    }
    tx.execute(
        "DELETE FROM head_read_runs WHERE resource = ?1 AND head_sha = ?2",
        params![resource, head],
    )?;
    let mut data = json!({ "repo": repo, "pull_request": number, "red_head": head, "red": seq });
    match found {
        Ok(Head {
            sha,
            running,
            names,
            workflows,
        }) => {
            data["head_sha"] = json!(sha);
            data["running"] = json!(running);
            data["running_names"] = json!(names);
            if let Some(workflows) = workflows {
                data["running_workflows"] = json!(workflows);
            }
        }
        Err(error) => data["error"] = json!(crate::judge::cut(&error, 500)),
    }
    // Each read is news of its own: a later read at the same check may name another head.
    let id = uuid::Uuid::new_v4();
    let message = Message::new(HEAD_READ, data.clone())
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
    // A gate of a live task on the pull request, which waited for this read, judges again.
    let gates = tx
        .prepare(
            "SELECT waits.id FROM waits JOIN tasks ON tasks.id = waits.task
             WHERE waits.resource = ?1 AND waits.kind = 'checks' AND waits.daemon
               AND waits.fired IS NULL AND waits.withdrawn IS NULL
               AND tasks.state NOT IN ('done', 'failed', 'dropped')
             ORDER BY waits.id",
        )?
        .query_map([resource], |row| row.get::<_, i64>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut kill = Vec::new();
    for gate in gates {
        kill.extend(crate::tools::judge(&tx, gate, trace.factory)?.1);
    }
    // A read that came after its timeout asked still ends that ask when it names a moved head.
    kill.extend(crate::tools::timeouts_ended(
        &tx,
        trace.factory,
        resource,
        Some(&data),
    )?);
    tx.commit()?;
    Ok(kill)
}

/// The inbox subject of `resource`: `owner/name#7` for `github:owner/name#7`.
fn subject(resource: &str) -> &str {
    resource.strip_prefix("github:").unwrap_or(resource)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cancelled_checks_read_waits_a_poll_after_the_check_and_a_red_ones_starts_at_once() {
        let mut db = crate::state::memory();
        let checked = |seq: i64, time: &str| {
            format!(
                "INSERT INTO inbox (seq, id, type, subject, time, data, links, outcome)
                 VALUES ({seq}, 'm{seq}', 'github.check_run.completed', 'o/r#7', '{time}',
                   json_object('time', '{time}'), '[]', 'ignored');"
            )
        };
        let now = priory_runtime::clock::wall();
        let just = now.to_string();
        let earlier = (now - jiff::SignedDuration::from_secs(120)).to_string();
        db.execute_batch(&[checked(1, &just), checked(2, &earlier), checked(3, &just)].concat())
            .unwrap();
        let tx = db.transaction().unwrap();
        for (resource, seq, cancelled) in [
            ("github:o/r#7", 1, true),
            ("github:o/r#8", 2, true),
            ("github:o/r#9", 3, false),
        ] {
            assert_eq!(
                read(&tx, resource, ("abc", seq, 0), cancelled).unwrap(),
                None
            );
        }
        tx.commit().unwrap();

        let due: Vec<i64> = due(&db)
            .unwrap()
            .into_iter()
            .map(|(_, _, seq)| seq)
            .collect();
        assert_eq!(due, [2, 3]);
    }
}
