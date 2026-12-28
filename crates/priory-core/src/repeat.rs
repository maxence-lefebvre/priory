//! Repeats: the daemon tells a person again about an alarm or an ask that nobody acknowledged,
//! after `[desk] repeat`. An alarm repeats until someone acknowledges or resolves it, an ask once.

use crate::{listing, quiet};
use jiff::Timestamp;
use rusqlite::{Connection, params};
use serde_json::Value;
use std::collections::HashMap;
use std::time::Duration;

/// Queues a push for each item due to repeat at `now`, and returns their titles for the desktop.
/// An item counts from when the daemon first saw this occurrence of it, so an upgrade or a
/// restart sends no burst. While quiet holds nothing is due; once it ends, each unacknowledged
/// alarm last told before its end repeats once.
pub(crate) fn tick(
    db: &Connection,
    every: Duration,
    now: Timestamp,
) -> rusqlite::Result<Vec<String>> {
    let items = listing::unseen(db, now)?;
    let mut known: HashMap<(String, String), (String, i64, Timestamp)> = HashMap::new();
    {
        let mut statement = db.prepare("SELECT kind, item, mark, count, at FROM repeats")?;
        let rows = statement.query_map([], |row| {
            let at: String = row.get(4)?;
            Ok((
                (row.get(0)?, row.get(1)?),
                (row.get(2)?, row.get(3)?, at.parse().unwrap_or(now)),
            ))
        })?;
        for row in rows {
            let (key, value) = row?;
            known.insert(key, value);
        }
    }
    let quiet = quiet::end(db)?;
    let writes = items.iter().any(|item| {
        known.get(&key(item)).is_none_or(|(seen, count, at)| {
            *seen != item["mark"].as_str().unwrap_or_default()
                || due(item["kind"] == "ask", *count, *at, every, quiet, now)
        })
    });
    let listed: std::collections::HashSet<_> = items.iter().map(key).collect();
    if !writes && known.keys().all(|known| listed.contains(known)) {
        return Ok(Vec::new());
    }
    // Immediate, so a write never fails to upgrade a read lock another process holds.
    let tx = rusqlite::Transaction::new_unchecked(db, rusqlite::TransactionBehavior::Immediate)?;
    let stamp = now.strftime("%Y-%m-%dT%H:%M:%SZ").to_string();
    let mut titles = Vec::new();
    for item in &items {
        let key = key(item);
        let (kind, id) = &key;
        let mark = item["mark"].as_str().unwrap_or_default();
        let Some((seen, count, at)) = known.remove(&key) else {
            begin(&tx, kind, id, mark, &stamp)?;
            continue;
        };
        if seen != mark {
            begin(&tx, kind, id, mark, &stamp)?;
            continue;
        }
        if !due(kind.as_str() == "ask", count, at, every, quiet, now) {
            continue;
        }
        let (row, count): (i64, i64) = tx.query_row(
            "UPDATE repeats SET count = count + 1, at = ?3 WHERE kind = ?1 AND item = ?2
             RETURNING rowid, count",
            params![kind, id, stamp],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        tx.execute(
            "INSERT INTO push_queue (kind, item, revision, state)
             SELECT ?1, ?2, ?3, ?4 WHERE EXISTS (SELECT 1 FROM push_subscriptions)",
            params![
                if kind.as_str() == "ask" {
                    "ask"
                } else {
                    "alarm"
                },
                row,
                count,
                format!("again:{}", push_kind(item)),
            ],
        )?;
        titles.push(title(item));
    }
    for (kind, item) in known.into_keys() {
        tx.execute(
            "DELETE FROM repeats WHERE kind = ?1 AND item = ?2",
            [kind, item],
        )?;
    }
    tx.commit()?;
    Ok(titles)
}

fn begin(
    tx: &rusqlite::Transaction,
    kind: &str,
    id: &str,
    mark: &str,
    stamp: &str,
) -> rusqlite::Result<()> {
    tx.execute(
        "INSERT INTO repeats (kind, item, mark, count, at) VALUES (?1, ?2, ?3, 0, ?4)
         ON CONFLICT (kind, item) DO UPDATE SET mark = ?3, count = 0, at = ?4",
        params![kind, id, mark, stamp],
    )?;
    Ok(())
}

/// Whether an item told at `at`, `count` times again already, repeats at `now`.
/// When `tick` could act again at the earliest with no write to the state after `now`: a known
/// item's repeat, the end of a quiet or of a snooze, or the time a stall turns an alarm, or a held
/// prompt or a claim wait joins the desk.
pub(crate) fn next(
    db: &Connection,
    every: Duration,
    now: Timestamp,
) -> rusqlite::Result<Option<Timestamp>> {
    let at: Option<String> = db.query_row(
        "SELECT min(at) FROM (
           SELECT strftime('%Y-%m-%dT%H:%M:%SZ', at, '+' || ?1 || ' seconds') AS at FROM repeats
             WHERE kind != 'ask' OR count = 0
           UNION ALL SELECT until FROM quiet WHERE id = 1
           UNION ALL SELECT until FROM snoozes WHERE back IS NULL AND ended IS NULL
           UNION ALL SELECT strftime('%Y-%m-%dT%H:%M:%SZ', since, '+' || ?3 || ' seconds')
             FROM stalls WHERE ended IS NULL
           UNION ALL SELECT strftime('%Y-%m-%dT%H:%M:%SZ', since, '+30 seconds') FROM run_dialogs
           UNION ALL SELECT strftime('%Y-%m-%dT%H:%M:%SZ', since, '+15 minutes') FROM claim_waits
         ) WHERE at > ?2",
        params![
            every.as_secs() as i64,
            now.strftime("%Y-%m-%dT%H:%M:%SZ").to_string(),
            crate::stall::ALARM_AFTER.as_secs()
        ],
        |row| row.get(0),
    )?;
    Ok(at.and_then(|at| at.parse().ok()))
}

fn due(
    ask: bool,
    count: i64,
    at: Timestamp,
    every: Duration,
    quiet: Option<Timestamp>,
    now: Timestamp,
) -> bool {
    if quiet.is_some_and(|until| until > now) {
        return false;
    }
    let waited = now.as_second() - at.as_second() >= every.as_secs() as i64;
    if ask {
        return count == 0 && waited;
    }
    waited || quiet.is_some_and(|until| at < until)
}

/// The title a repeat carries: the word first, so cutting a long title never drops it.
pub(crate) fn title(item: &Value) -> String {
    format!("again: {}", item["title"].as_str().unwrap_or_default())
}

/// The notification kind a browser chooses for the item's first push. A red base branch and a
/// stalled run have none, and repeat as work that stopped.
fn push_kind(item: &Value) -> &'static str {
    let what = item["what"].as_str().unwrap_or_default();
    match item["kind"].as_str().unwrap_or_default() {
        "ask" => "ask",
        "prompt" | "command" => "uncertain",
        "stall" => "stall",
        "jam" => "jam",
        "report" if what.starts_with("intake: ") => "intake",
        "report" if what.starts_with("priory: landed wrong: ") => "landed",
        _ => "stopped",
    }
}

/// An item's kind and id, as `repeats` keys it.
fn key(item: &Value) -> (String, String) {
    (
        item["kind"].as_str().unwrap_or_default().to_owned(),
        text(&item["id"]),
    )
}

/// An id as `repeats` stores it: a name without quotes.
pub(crate) fn text(id: &Value) -> String {
    id.as_str().map_or_else(|| id.to_string(), str::to_owned)
}

#[cfg(test)]
mod tests;
