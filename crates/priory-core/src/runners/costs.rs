//! Once a daemon runs as a runner, it sends the cost of each priced record it wrote before, so
//! every machine counts its earlier spend too.

use crate::trace::cost::{self, PRICED_TYPES};
use rusqlite::{OptionalExtension, Transaction, params};
use serde_json::Value;

/// How many records one tick sends.
const CHUNK: usize = 200;

/// Sends the cost of the next `CHUNK` priced records that runner `me` wrote before its live sends,
/// oldest first, and drops the cursor once none is left.
pub(crate) fn backfill(tx: &Transaction, me: &str) -> rusqlite::Result<()> {
    // A lone daemon sends no cost, so the records to backfill end where its first runner tick is.
    tx.execute(
        "UPDATE cost_backfill SET until = (SELECT coalesce(max(seq), 0) FROM trace)
         WHERE until IS NULL",
        [],
    )?;
    let cursor = tx
        .query_row("SELECT next, until FROM cost_backfill", [], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?))
        })
        .optional()?;
    let Some((next, until)) = cursor else {
        return Ok(());
    };
    let records = tx
        .prepare(
            "SELECT seq, id, type, time, json_extract(event, '$.data') FROM trace
             WHERE seq > ?1 AND seq <= ?2 AND type IN (?3, ?4, ?5, ?6) ORDER BY seq LIMIT ?7",
        )?
        .query_map(
            params![
                next,
                until,
                PRICED_TYPES[0],
                PRICED_TYPES[1],
                PRICED_TYPES[2],
                PRICED_TYPES[3],
                CHUNK as i64
            ],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, Option<String>>(4)?,
                ))
            },
        )?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (_, id, kind, time, data) in &records {
        let data: Value = data
            .as_deref()
            .and_then(|data| serde_json::from_str(data).ok())
            .unwrap_or_default();
        cost::send(tx, me, id, kind, time, &data)?;
    }
    match records.last() {
        Some((seq, ..)) if records.len() == CHUNK => {
            tx.execute("UPDATE cost_backfill SET next = ?1", [seq])?
        }
        _ => tx.execute("DELETE FROM cost_backfill", [])?,
    };
    Ok(())
}

#[cfg(test)]
mod tests;
