//! The runner that runs an abbot's wakes posts what its panel shows of them on the log, and every
//! other machine keeps the newest post, so a view-only machine shows the abbot's state, spend,
//! workers and wakes too (docs/daemon/runners.md).

use super::{send, stamped};
use crate::abbots::Abbots;
use jiff::Timestamp;
use priory_factory::factory::Factory;
use priory_intake::intake::ABBOT_STATUS;
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::{Value, json};

/// How often, in seconds, a runner reads an abbot again to see whether its status changed.
const EVERY: i64 = 30;
/// The most workers a post carries.
const WORKERS: usize = 20;
/// The most wakes a post carries.
const WAKES: usize = 10;
/// The most bytes of post a machine keeps, as the log's other posts.
const POST: usize = 64 * 1024;
/// What a post carries of the panel, which every other machine serves as it came.
const FIELDS: [&str; 7] = [
    "state",
    "state_since",
    "state_until",
    "breaker",
    "spend",
    "workers",
    "wakes",
];

/// Posts the status of each abbot with a task on runner `me` that changed since it last posted
/// it, reading each abbot at most once every 30 seconds. `start` posts each one even unchanged.
pub(super) fn post(
    tx: &Transaction,
    me: &str,
    factory: &Factory,
    now: Timestamp,
    start: bool,
) -> rusqlite::Result<()> {
    if tx.execute("DELETE FROM abbot_status_replay", [])? > 0 {
        replay(tx, Some(me), factory)?;
    }
    let due = due(tx, factory, start)?;
    if due.is_empty() {
        return Ok(());
    }
    for (abbot, status) in Abbots::of(factory).statuses(tx, &due, now)? {
        let status = for_others(tx, me, status)?;
        let said = status.to_string();
        let last: Option<(i64, String)> = tx
            .query_row(
                "SELECT version, said FROM abbot_status_posts WHERE abbot = ?1",
                [&abbot],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        if !start && last.as_ref().is_some_and(|(_, last)| *last == said) {
            tx.execute(
                "UPDATE abbot_status_posts SET checked = unixepoch('now') WHERE abbot = ?1",
                [&abbot],
            )?;
            continue;
        }
        let version = last.map_or(1, |(version, _)| version + 1);
        let mut data = status;
        data["runner"] = json!(me);
        data["abbot"] = json!(abbot);
        data["version"] = json!(version);
        data["at"] = json!(now.to_string());
        let message = stamped(ABBOT_STATUS, data, &format!("abbot/{me}/{abbot}/{version}"));
        send(tx, &message.subject(format!("abbot:{abbot}")))?;
        tx.execute(
            "INSERT INTO abbot_status_posts (abbot, version, checked, said)
             VALUES (?1, ?2, unixepoch('now'), ?3)
             ON CONFLICT (abbot) DO UPDATE SET version = excluded.version,
               checked = excluded.checked, said = excluded.said",
            params![abbot, version, said],
        )?;
    }
    Ok(())
}

/// The factory's abbots that have a task here and that this runner last read 30 seconds ago or
/// more, or every one of them at `start`.
fn due(tx: &Transaction, factory: &Factory, start: bool) -> rusqlite::Result<Vec<String>> {
    if factory.abbots.is_empty() {
        return Ok(Vec::new());
    }
    let ids = tx
        .prepare(
            "SELECT abbot FROM (SELECT DISTINCT json_extract(labels, '$.abbot') AS abbot FROM tasks)
             WHERE abbot IS NOT NULL AND (?1 OR abbot NOT IN
               (SELECT abbot FROM abbot_status_posts WHERE checked > unixepoch('now') - ?2))
             ORDER BY abbot",
        )?
        .query_map(params![start, EVERY], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(ids
        .into_iter()
        .filter(|id| factory.abbots.contains_key(id))
        .collect())
}

/// `status` as another machine reads it: each task as `<me>:<key>` and the breaker's ask as
/// `<me>:<ask>`.
fn for_others(tx: &Transaction, me: &str, mut status: Value) -> rusqlite::Result<Value> {
    for (list, most) in [("workers", WORKERS), ("wakes", WAKES)] {
        let Some(rows) = status[list].as_array_mut() else {
            continue;
        };
        rows.truncate(most);
        for row in rows {
            row["id"] = json!(format!("{me}:{}", row["key"].as_str().unwrap_or_default()));
        }
    }
    if let (Some(ask), Some(task)) = (
        status["breaker"]["ask"].as_i64(),
        status["breaker"]["task"].as_i64(),
    ) {
        let key: Option<String> = tx
            .query_row("SELECT key FROM tasks WHERE id = ?1", [task], |row| {
                row.get(0)
            })
            .optional()?;
        status["breaker"] = json!({
            "ask": format!("{me}:{ask}"),
            "task": key.map(|key| format!("{me}:{key}")),
        });
    }
    Ok(status)
}

/// Keeps another runner's status post of an abbot, its highest version over the lower. The inbox
/// keeps none, so a post read again changes nothing.
pub(crate) fn mirror(
    tx: &Transaction,
    data: &Value,
    me: Option<&str>,
    factory: &Factory,
) -> rusqlite::Result<()> {
    let runner = data["runner"]
        .as_str()
        .filter(|runner| me != Some(*runner) && factory.runners.contains_key(*runner));
    let abbot = data["abbot"]
        .as_str()
        .filter(|abbot| factory.abbots.contains_key(*abbot));
    let (Some(runner), Some(abbot), Some(version), Some(at)) =
        (runner, abbot, data["version"].as_i64(), data["at"].as_str())
    else {
        return Ok(());
    };
    if data.to_string().len() > POST {
        return Ok(());
    }
    let status: serde_json::Map<String, Value> = FIELDS
        .iter()
        .map(|field| (field.to_string(), data[*field].clone()))
        .collect();
    tx.execute(
        "INSERT INTO remote_abbot_status (runner, abbot, version, at, newest, status)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT (runner, abbot) DO UPDATE SET version = excluded.version,
           at = excluded.at, newest = excluded.newest, status = excluded.status
         WHERE excluded.version > remote_abbot_status.version",
        params![
            runner,
            abbot,
            version,
            at,
            data["wakes"][0]["at"].as_str(),
            Value::Object(status).to_string()
        ],
    )?;
    Ok(())
}

/// Mirrors every status post that a build before them recorded as `ignored`, in log order, and
/// removes it from the inbox, which keeps none.
pub(crate) fn replay(
    tx: &Transaction,
    me: Option<&str>,
    factory: &Factory,
) -> rusqlite::Result<()> {
    let read = tx
        .prepare(
            "SELECT seq, data FROM inbox WHERE type = ?1 AND outcome = 'ignored' ORDER BY seq",
        )?
        .query_map([ABBOT_STATUS], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<Vec<(i64, String)>>>()?;
    for (seq, data) in read {
        let data = serde_json::from_str(&data).unwrap_or_default();
        mirror(tx, &data, me, factory)?;
        tx.execute("DELETE FROM inbox WHERE seq = ?1", [seq])?;
    }
    Ok(())
}

/// What the abbot `abbot`'s panel serves of its wakes: `local`, this machine's own, unless a
/// runner posted newer wakes, then that runner's post with `from` naming it and when it read it.
/// With neither, every field is null, as on a view-only machine no runner posted to yet.
pub(crate) fn chosen(
    db: &Connection,
    abbot: &str,
    local: Option<Value>,
) -> rusqlite::Result<Value> {
    let posted: Option<(String, String, Option<String>, String)> = db
        .query_row(
            "SELECT runner, at, newest, status FROM remote_abbot_status WHERE abbot = ?1
             ORDER BY newest IS NULL, newest DESC, at DESC, runner LIMIT 1",
            [abbot],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .optional()?;
    let newest = |status: &Value| status["wakes"][0]["at"].as_str().map(str::to_owned);
    match (local, posted) {
        (Some(mut local), posted)
            if posted
                .as_ref()
                .is_none_or(|(_, _, theirs, _)| newest(&local) >= *theirs) =>
        {
            local["from"] = Value::Null;
            Ok(local)
        }
        (_, Some((runner, at, _, status))) => {
            let mut status: Value = serde_json::from_str(&status).unwrap_or_else(|_| json!({}));
            status["from"] = json!({ "runner": runner, "at": at });
            Ok(status)
        }
        _ => Ok(json!({
            "state": null, "state_since": null, "state_until": null, "breaker": null,
            "spend": null, "workers": null, "wakes": null, "from": null,
        })),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use priory_factory::abbots::Abbot;
    use priory_factory::factory::Loaded;

    const NOW: &str = "2026-12-19T12:00:00Z";

    fn factory() -> Factory {
        let abbot: Abbot = serde_json::from_value(json!({
            "name": "Lookout", "agent": "a", "lane": "me/lookout",
        }))
        .unwrap();
        let mut factory = Factory::default();
        let loaded = Loaded {
            file: "abbots/lookout.toml".into(),
            value: abbot,
            lines: Default::default(),
        };
        factory.abbots.insert("lookout".into(), loaded);
        factory
    }

    /// Each status post queued for the log, as `(version, state of its newest wake)`.
    fn posted(tx: &Transaction) -> Vec<(i64, String)> {
        tx.prepare(
            "SELECT json_extract(message, '$.data.version'),
               json_extract(message, '$.data.wakes[0].state')
             FROM sends WHERE json_extract(message, '$.type') = ?1 ORDER BY rowid",
        )
        .unwrap()
        .query_map([ABBOT_STATUS], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
    }

    fn tick(tx: &Transaction, start: bool) {
        post(tx, "a", &factory(), NOW.parse().unwrap(), start).unwrap();
    }

    #[test]
    fn a_burst_of_changes_posts_once_then_once_more_30_seconds_later_and_a_start_posts_unchanged() {
        let mut db = crate::state::memory();
        let tx = db.transaction().unwrap();
        tx.execute(
            "INSERT INTO tasks (id, key, workflow, step, state, band, lane, lane_derived, trigger, source, entered, labels)
             VALUES (1, 'k1', 'w', 's', 'queued', 'now', 'me/lookout', 0, 'watch', 's', 'now', '{\"abbot\":\"lookout\"}')",
            [],
        )
        .unwrap();

        tick(&tx, false);
        for state in ["running", "waiting", "running", "waiting", "running"] {
            tx.execute("UPDATE tasks SET state = ?1 WHERE id = 1", [state])
                .unwrap();
            tick(&tx, false);
        }
        let burst = posted(&tx);
        tx.execute("UPDATE abbot_status_posts SET checked = checked - 30", [])
            .unwrap();
        tick(&tx, false);
        tick(&tx, false);
        let later = posted(&tx);
        tick(&tx, true);

        assert_eq!(burst, [(1, "queued".to_owned())]);
        assert_eq!(later[1..], [(2, "running".to_owned())]);
        assert_eq!(posted(&tx)[2..], [(3, "running".to_owned())]);
    }

    #[test]
    fn a_post_carries_each_task_as_its_runner_and_key() {
        let mut db = crate::state::memory();
        let tx = db.transaction().unwrap();
        tx.execute(
            "INSERT INTO tasks (id, key, workflow, step, state, band, lane, lane_derived, trigger, source, entered, labels)
             VALUES (7, 'linear:ENG-7', 'w', 's', 'done', 'now', 'me/lookout', 0, 'watch', 's', 'now', '{\"abbot\":\"lookout\"}')",
            [],
        )
        .unwrap();

        tick(&tx, true);

        let wake: Value = tx
            .query_row(
                "SELECT json_extract(message, '$.data.wakes[0]') FROM sends",
                [],
                |row| row.get::<_, String>(0),
            )
            .map(|text| serde_json::from_str(&text).unwrap())
            .unwrap();
        assert_eq!(
            [&wake["id"], &wake["key"]],
            ["a:linear:ENG-7", "linear:ENG-7"]
        );
    }
}
