//! A `stop` answer to a breaker's ask about a gate ends the task's CI watch: no run starts, and its
//! gates stay ended until a new head, a merge or a close (docs/daemon/waits.md#a-breakers-options).

use super::*;

/// The breaker asks a gate puts, each named `<reason>-<task>-<wait>`.
const GATED: [&str; 5] = [
    "ci-timeout",
    "ci-fix-exhausted",
    "ci-conflict",
    "ci-rerun-exhausted",
    "red-base-timeout",
];

/// Ends the watch of `task` when `ask` is one a gate's breaker put, keeping the gates it ended for a
/// new head to reopen. Returns false for any other ask, whose answer wakes the worker as before.
pub(super) fn stopped(tx: &Transaction, ask: i64, task: i64) -> rusqlite::Result<bool> {
    let names = json!(GATED).to_string();
    let ended: Option<String> = tx
        .query_row(
            "SELECT asked.withdrawn_at FROM asks JOIN waits AS asked ON asked.id =
               CAST(substr(asks.name, length(rtrim(asks.name, '0123456789')) + 1) AS INTEGER)
             WHERE asks.id = ?1 AND asked.task = ?2 AND asked.daemon AND asked.fired IS NULL
               AND asked.withdrawn_reason = 'asked'
               AND asks.name IN (SELECT value || '-' || asked.task || '-' || asked.id
                 FROM json_each(?3))",
            params![ask, task, names],
            |row| row.get(0),
        )
        .optional()?;
    let Some(ended) = ended else {
        return Ok(false);
    };
    tx.execute(
        "INSERT OR REPLACE INTO stopped_watches (wait, ask, mark)
         SELECT id, ?3, (SELECT coalesce(max(seq), 0) FROM inbox) FROM waits
         WHERE task = ?1 AND daemon AND withdrawn_reason = 'asked' AND withdrawn_at = ?2
           AND fired IS NULL",
        params![task, ended, ask],
    )?;
    Ok(true)
}

/// Reopens the gates of each stopped watch on `resource` once an event since the stop names a head
/// the inbox had not seen there, or closes it, with a fresh clock, and judges them while the task
/// sleeps. Returns the tmux sessions their firings end.
pub(crate) fn reopened(
    tx: &Transaction,
    factory: &Factory,
    resource: &str,
) -> rusqlite::Result<Vec<String>> {
    let stops = tx
        .prepare(
            "SELECT DISTINCT stopped_watches.ask, stopped_watches.mark, waits.task
             FROM stopped_watches JOIN waits ON waits.id = stopped_watches.wait
             JOIN tasks ON tasks.id = waits.task
             WHERE waits.resource = ?1 AND tasks.state NOT IN ('done', 'failed', 'dropped')",
        )?
        .query_map([resource], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, i64>(2)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut kill = Vec::new();
    if stops.is_empty() {
        return Ok(kill);
    }
    let seen = seen_on(tx, resource)?;
    for (ask, mark, task) in stops {
        let known = |head: &str| seen.iter().any(|old| old.seq <= mark && old.head == head);
        let news = seen.iter().any(|event| {
            event.seq > mark
                && (event.kind == CLOSED
                    || event.kind != crate::head_reads::HEAD_READ
                        && !event.head.is_empty()
                        && !known(&event.head))
        });
        if !news {
            continue;
        }
        let gates = tx
            .prepare("DELETE FROM stopped_watches WHERE ask = ?1 RETURNING wait")?
            .query_map([ask], |row| row.get::<_, i64>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let ids = json!(gates).to_string();
        tx.execute(
            "UPDATE waits SET withdrawn = NULL, withdrawn_reason = NULL, green = NULL
             WHERE id IN (SELECT value FROM json_each(?1)) AND fired IS NULL",
            [&ids],
        )?;
        tx.execute(
            &format!(
                "INSERT INTO gate_clocks (wait, since) SELECT value, {NOW} FROM json_each(?1)
                 WHERE true ON CONFLICT (wait) DO UPDATE SET since = excluded.since, spent_s = 0,
                   decided = 0"
            ),
            [&ids],
        )?;
        // The gates may ask again under the ask's name.
        tx.execute(
            "UPDATE asks SET name = name || '-stopped-' || id WHERE id = ?1",
            [ask],
        )?;
        tx.execute(
            "DELETE FROM gate_timeouts WHERE wait IN (SELECT value FROM json_each(?1))",
            [&ids],
        )?;
        // A task the event already woke, such as on a red check, hears it from that prompt.
        let state: String =
            tx.query_row("SELECT state FROM tasks WHERE id = ?1", [task], |row| {
                row.get(0)
            })?;
        if state != "asleep" {
            continue;
        }
        for gate in gates {
            let judged = judge(tx, gate, factory)?;
            kill.extend(judged.1);
            if judged.0 {
                break;
            }
        }
    }
    Ok(kill)
}
