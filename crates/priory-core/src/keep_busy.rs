//! Keep busy: triggers with `pool` fill pools instead of requesting tasks, and the picker requests
//! one item's task while the queue is idle and the factory has headroom. See
//! `docs/daemon/runs.md#keep-busy`.

use crate::route::TASK_REQUESTED;
use crate::starts::{Checks, Start, Who};
use herdr_bus::Message;
use priory_factory::factory::{Agent, Factory};
use priory_factory::filters::Labels;
use priory_factory::keep_busy::{Pool, Run, Trust, Zone, ZoneFrom, Zones};
use priory_factory::lanes::Subject;
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::{Value, json};

/// The outcome the inbox records for a request a pool keeps.
pub(crate) const POOLED: &str = "pooled";

/// The outcome on a runner other than the one a pool names, which keeps the item.
const POOLED_ELSEWHERE: &str = "pooled elsewhere";

/// How long a found open pull request, or a failed look for one, keeps an item out.
const RECHECK: &str = "-1 hours";

/// Keeps a trigger's task request as an item of its pool, if its trigger fills one. A request the
/// picker published, or a trial, routes as any other. With several runners, only the runner a
/// pinned pool names keeps the item, and the others record the request as pooled elsewhere. Every
/// runner keeps the item of a shared pool.
pub(crate) fn fill(
    tx: &Transaction,
    factory: &Factory,
    runner: Option<&str>,
    message: &Message,
) -> rusqlite::Result<bool> {
    if message.kind != TASK_REQUESTED
        || message.data["picked"] == true
        || message.data["staged"] == true
    {
        return Ok(false);
    }
    let Some(pool) = pool_of(
        factory,
        message.data["trigger"].as_str().unwrap_or_default(),
    ) else {
        return Ok(false);
    };
    let Some(key) = message.data["key"].as_str() else {
        return Ok(false);
    };
    let Some(keep_busy) = &factory.keep_busy else {
        return Ok(false);
    };
    if factory.runners.len() > 1
        && let Some(pinned) = pool.runner.as_deref()
        && Some(pinned) != runner
    {
        crate::state::record(tx, message, None, POOLED_ELSEWHERE, None)?;
        return Ok(true);
    }
    // A request routed again, as on a replay, does not bring back an item the picker took.
    let seen: bool = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM inbox WHERE id = ?1)",
        [message.id.to_string()],
        |row| row.get(0),
    )?;
    if !seen {
        keep(tx, &keep_busy.value.zones, &pool.name, key, message, true)?;
    }
    crate::state::record(tx, message, None, POOLED, None)?;
    Ok(true)
}

/// Puts the item of the trigger's request `message` in `pool`, with its title, URL and zone from
/// the source event it names. With `replace`, a newer request of the key replaces the item.
fn keep(
    tx: &Transaction,
    zones: &Zones,
    pool: &str,
    key: &str,
    message: &Message,
    replace: bool,
) -> rusqlite::Result<()> {
    let source: Option<String> = tx
        .query_row(
            "SELECT data FROM inbox WHERE id = ?1",
            [message.data["source"].as_str().unwrap_or_default()],
            |row| row.get(0),
        )
        .optional()?;
    let source: Value = source
        .and_then(|data| serde_json::from_str(&data).ok())
        .unwrap_or_default();
    let labels = source["labels"].as_array().into_iter().flatten();
    let zone = zones.of(labels.filter_map(Value::as_str), |field| {
        source[field].as_str()
    });
    tx.execute(
        &format!(
            "INSERT OR {} INTO pool_items (pool, key, id, request, title, url, zone)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            if replace { "REPLACE" } else { "IGNORE" }
        ),
        params![
            pool,
            key,
            message.id.to_string(),
            message.data.to_string(),
            source["title"].as_str(),
            source["url"].as_str(),
            zone.as_str()
        ],
    )
    .map(drop)
}

/// The pool a trigger fills, when `keep-busy.toml` has it.
fn pool_of<'f>(factory: &'f Factory, trigger: &str) -> Option<&'f Pool> {
    named(
        factory,
        factory.triggers.get(trigger)?.value.pool.as_deref()?,
    )
}

/// Whether this runner fills and picks `pool`: the one runner of a factory, the one a pinned pool
/// names, or any runner of a shared pool.
fn mine(factory: &Factory, pool: &Pool, runner: Option<&str>) -> bool {
    factory.runners.len() < 2
        || runner.is_some()
            && pool
                .runner
                .as_deref()
                .is_none_or(|pinned| Some(pinned) == runner)
}

/// Whether every runner of the factory fills and picks `pool`: it names no runner, and the factory
/// has several.
fn shared(factory: &Factory, pool: &Pool) -> bool {
    factory.runners.len() > 1 && pool.runner.is_none()
}

/// The pool named `name`, when `keep-busy.toml` has it.
fn named<'f>(factory: &'f Factory, name: &str) -> Option<&'f Pool> {
    let keep_busy = &factory.keep_busy.as_ref()?.value;
    keep_busy.pools.iter().find(|pool| pool.name == name)
}

/// Records a picked request read from the log, on every runner. On a shared pool it is the claim of
/// its item: the first pick of an item in the log wins, so every other runner takes the item out of
/// its pool. The picker's own copy already left when it picked.
pub(crate) fn read_pick(
    tx: &Transaction,
    factory: &Factory,
    runner: Option<&str>,
    message: &Message,
) -> rusqlite::Result<()> {
    if message.kind != TASK_REQUESTED || message.data["picked"] != true {
        return Ok(());
    }
    let (Some(pool), Some(key)) = (
        message.data["labels"]["pool"].as_str(),
        message.data["key"].as_str(),
    ) else {
        return Ok(());
    };
    let picker = message.data["runner"].as_str();
    tx.execute(
        "INSERT OR IGNORE INTO pool_claims (id, pool, key, item, runner, at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            message.id.to_string(),
            pool,
            key,
            message.data["pool_item"].as_str(),
            picker,
            message.time.as_second()
        ],
    )?;
    if picker != runner && named(factory, pool).is_some_and(|pool| shared(factory, pool)) {
        for table in ["pool_items", "pool_reads"] {
            tx.execute(
                &format!("DELETE FROM {table} WHERE pool = ?1 AND key = ?2"),
                params![pool, key],
            )?;
        }
    }
    Ok(())
}

/// Notes that a claim of the key of picked request `request` reached the log: the pick is no
/// longer released when its picker's lease ends. A pick released before its claim landed put its
/// item back, so the item leaves its pool again.
pub(crate) fn landed(tx: &Transaction, request: &str) -> rusqlite::Result<()> {
    tx.execute("UPDATE pool_claims SET landed = 1 WHERE id = ?1", [request])?;
    let released: Option<(String, String)> = tx
        .query_row(
            "SELECT pool, key FROM pool_claims WHERE id = ?1 AND released = 1",
            [request],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    if let Some((pool, key)) = released {
        for table in ["pool_items", "pool_reads"] {
            tx.execute(
                &format!("DELETE FROM {table} WHERE pool = ?1 AND key = ?2"),
                params![pool, key],
            )?;
        }
    }
    Ok(())
}

/// The picks of shared pools that another runner made and whose key claim has not reached the
/// log: the pick's id, key, picker and time in seconds.
pub(crate) fn unlanded(
    tx: &Transaction,
    factory: &Factory,
    me: &str,
) -> rusqlite::Result<Vec<(String, String, String, i64)>> {
    let rows = tx
        .prepare(
            "SELECT id, pool, key, runner, at FROM pool_claims
             WHERE landed = 0 AND released = 0 AND runner IS NOT NULL AND runner != ?1
             ORDER BY rowid",
        )?
        .query_map([me], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, i64>(4)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows
        .into_iter()
        .filter(|(_, pool, ..)| named(factory, pool).is_some_and(|pool| shared(factory, pool)))
        .map(|(id, _, key, runner, at)| (id, key, runner, at))
        .collect())
}

/// Applies a release read from the log: the pick no longer holds its item, and the item goes back
/// to its pool from the request that filled it, unless the pool has the key again.
pub(crate) fn released(
    tx: &Transaction,
    factory: &Factory,
    message: &Message,
) -> rusqlite::Result<()> {
    let pick = message.data["pick"].as_str().unwrap_or_default();
    let changed = tx.execute(
        "UPDATE pool_claims SET released = 1 WHERE id = ?1 AND released = 0 AND landed = 0",
        [pick],
    )?;
    if changed == 0 {
        return Ok(());
    }
    let (pool, key, item): (String, String, Option<String>) = tx.query_row(
        "SELECT pool, key, item FROM pool_claims WHERE id = ?1",
        [pick],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )?;
    let (Some(keep_busy), Some(item)) = (&factory.keep_busy, item) else {
        return Ok(());
    };
    if named(factory, &pool).is_none() {
        return Ok(());
    }
    let request: Option<(String, String)> = tx
        .query_row(
            "SELECT type, data FROM inbox WHERE id = ?1",
            [&item],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((kind, data)) = request else {
        return Ok(());
    };
    let Ok(id) = item.parse() else {
        return Ok(());
    };
    let request = Message::new(kind, serde_json::from_str(&data).unwrap_or_default()).id(id);
    keep(tx, &keep_busy.value.zones, &pool, &key, &request, false)
}

/// Takes the item of `resource` out of every pool: its issue left the view, so no release puts it
/// back either.
pub(crate) fn left(tx: &Transaction, resource: &str) -> rusqlite::Result<()> {
    tx.execute("DELETE FROM pool_reads WHERE key = ?1", [resource])?;
    tx.execute(
        "UPDATE pool_claims SET released = 1 WHERE key = ?1 AND landed = 0",
        [resource],
    )?;
    tx.execute("DELETE FROM pool_items WHERE key = ?1", [resource])
        .map(drop)
}

/// Gives each pool item of the issue that `message`, a `linear.issue.updated`, edits the zone of
/// the labels it carries now. A changed zone drops the item's read of who set it, so a green item
/// is read again before its pick. A picked item has left its pool, so its task keeps its zone.
pub(crate) fn updated(
    tx: &Transaction,
    factory: &Factory,
    message: &Message,
) -> rusqlite::Result<()> {
    let Some(keep_busy) = &factory.keep_busy else {
        return Ok(());
    };
    let zones = &keep_busy.value.zones;
    // An update carries no custom field, so a zone from a field keeps the one it entered with.
    if message.kind != "linear.issue.updated" || zones.from != ZoneFrom::Label {
        return Ok(());
    }
    let (Some(issue), Some(labels)) = (
        message.data["issue"].as_str(),
        message.data["labels"].as_array(),
    ) else {
        return Ok(());
    };
    let key = format!("linear:{issue}");
    let zone = zones.of(labels.iter().filter_map(Value::as_str), |_| None);
    tx.execute(
        "DELETE FROM pool_reads WHERE key = ?1 AND pool IN
           (SELECT pool FROM pool_items WHERE key = ?1 AND zone != ?2)",
        params![key, zone.as_str()],
    )?;
    tx.execute(
        "UPDATE pool_items SET zone = ?2 WHERE key = ?1 AND zone != ?2",
        params![key, zone.as_str()],
    )
    .map(drop)
}

/// Marks the pick a picked request came from as routed, with the task it created, if any.
pub(crate) fn routed(
    tx: &Transaction,
    message: &Message,
    task: Option<i64>,
) -> rusqlite::Result<()> {
    if message.kind != TASK_REQUESTED || message.data["picked"] != true {
        return Ok(());
    }
    tx.execute(
        "UPDATE pool_picks SET routed = 1, task = ?2 WHERE id = ?1",
        params![message.id.to_string(), task],
    )
    .map(drop)
}

/// One item of a pool.
struct Item {
    pool: String,
    key: String,
    /// The id of the request that filled it.
    id: String,
    request: Value,
    title: Option<String>,
    zone: String,
    /// The zone a green item is picked in, once the picker read who set its label.
    read_zone: Option<String>,
    /// Whether that read failed within the hour.
    read_failed: bool,
}

fn items(db: &Connection, pool: &str) -> rusqlite::Result<Vec<Item>> {
    db.prepare(&format!(
        "SELECT items.pool, items.key, items.id, request, title, items.zone, reads.zone,
           coalesce(reads.failed > strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '{RECHECK}'), 0)
         FROM pool_items AS items LEFT JOIN pool_reads AS reads
           ON reads.pool = items.pool AND reads.key = items.key AND reads.id = items.id
         WHERE items.pool = ?1 ORDER BY items.rowid"
    ))?
    .query_map([pool], |row| {
        Ok(Item {
            pool: row.get(0)?,
            key: row.get(1)?,
            id: row.get(2)?,
            request: serde_json::from_str(&row.get::<_, String>(3)?).unwrap_or_default(),
            title: row.get(4)?,
            zone: row.get(5)?,
            read_zone: row.get(6)?,
            read_failed: row.get(7)?,
        })
    })?
    .collect()
}

/// Why the picker passes over an item.
enum Skip {
    /// A failed task of its key waits out the pool's cooldown, which ends by itself.
    Cooldown(String),
    Other(String),
}

impl Skip {
    fn reason(self) -> String {
        match self {
            Skip::Cooldown(reason) | Skip::Other(reason) => reason,
        }
    }
}

/// Why the picker passes over `item` of `pool`, if it does.
fn skipped(
    db: &Connection,
    zones: &Zones,
    pool: &Pool,
    item: &Item,
) -> rusqlite::Result<Option<Skip>> {
    if zones.run(Zone::named(Some(&item.zone))).is_none() {
        return Ok(Some(Skip::Other(format!(
            "zone {}: never picked",
            item.zone
        ))));
    }
    let skip: Option<Option<String>> = db
        .query_row(
            "SELECT until FROM pool_skips WHERE key = ?1
               AND (until IS NULL OR until > strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))",
            [&item.key],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(until) = skip {
        let until = until
            .map(|until| format!(" until {until}"))
            .unwrap_or_default();
        return Ok(Some(Skip::Other(format!(
            "a person skipped it{until}: `priory pools unskip {}` puts it back",
            item.key
        ))));
    }
    if item.read_failed {
        return Ok(Some(Skip::Other(
            "the read of who set its zone failed: it is tried again within the hour".into(),
        )));
    }
    let active: Option<i64> = db
        .query_row(
            "SELECT id FROM tasks WHERE key = ?1 AND state NOT IN ('done', 'failed', 'dropped')
             ORDER BY id LIMIT 1",
            [&item.key],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(task) = active {
        return Ok(Some(Skip::Other(format!("task {task} has its key"))));
    }
    let open: Option<String> = db
        .query_row(
            "SELECT pull_requests.resource FROM pull_requests
             JOIN tasks ON tasks.id = pull_requests.task
             WHERE pull_requests.state = 'open' AND tasks.key = ?1 LIMIT 1",
            [&item.key],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(open) = open {
        return Ok(Some(Skip::Other(format!("pull request {open} is open"))));
    }
    let checked: Option<Option<String>> = db
        .query_row(
            &format!(
                "SELECT pull_request FROM pool_items WHERE pool = ?1 AND key = ?2
                 AND checked > strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '{RECHECK}')"
            ),
            params![item.pool, item.key],
            |row| row.get(0),
        )
        .optional()?;
    match checked {
        Some(Some(open)) => return Ok(Some(Skip::Other(format!("pull request {open} is open")))),
        Some(None) => {
            return Ok(Some(Skip::Other(
                "the look for an open pull request failed: it is tried again within the hour"
                    .into(),
            )));
        }
        None => {}
    }
    let failed: Option<(i64, String)> = db
        .query_row(
            "SELECT id, strftime('%Y-%m-%dT%H:%M:%SZ', changed, ?2) FROM tasks
             WHERE key = ?1 AND state = 'failed'
               AND changed > strftime('%Y-%m-%dT%H:%M:%SZ', 'now', ?3)
             ORDER BY changed DESC, id DESC LIMIT 1",
            params![
                item.key,
                format!("+{} seconds", pool.cooldown().as_secs()),
                format!("-{} seconds", pool.cooldown().as_secs())
            ],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    if let Some((task, until)) = failed {
        return Ok(Some(Skip::Cooldown(format!(
            "task {task} failed: it waits out its cooldown until {until}"
        ))));
    }
    // A drop holds while the item keeps the zone it was picked in: a person who moves the issue to
    // another zone has reconsidered it. A drop with no recorded zone, made before picks kept their
    // zone, holds until unskip: the task's `zone` label is the zone it was picked as, not the
    // item's.
    let dropped: Option<(i64, Option<String>)> = db
        .query_row(
            "SELECT tasks.id, zones.zone
             FROM tasks LEFT JOIN pool_picks ON pool_picks.task = tasks.id
               LEFT JOIN pool_pick_zones AS zones ON zones.pick = pool_picks.id
             WHERE tasks.key = ?1 AND tasks.state = 'dropped'
               AND (tasks.reason LIKE 'cancelled from the desk%'
                 OR tasks.reason LIKE 'dropped by a person%')
               AND tasks.id > coalesce((SELECT max(task) FROM pool_unskips WHERE key = ?1), 0)
             ORDER BY tasks.id DESC LIMIT 1",
            [&item.key],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    match dropped {
        Some((_, Some(zone))) if zone != item.zone => Ok(None),
        Some((task, _)) => Ok(Some(Skip::Other(format!(
            "a person dropped task {task}: `priory pools unskip {}` or a zone change puts it back",
            item.key
        )))),
        None => Ok(None),
    }
}

/// Picked tasks that have not started: picks the log has not routed yet, and the active tasks
/// they created that never ran, such as a held one. A pick whose key another runner holds never
/// routes here.
fn unstarted(db: &Connection) -> rusqlite::Result<u32> {
    db.query_row(
        "SELECT count(*) FROM pool_picks LEFT JOIN tasks ON tasks.id = pool_picks.task
         WHERE (pool_picks.routed = 0 AND NOT EXISTS (SELECT 1 FROM inbox
             WHERE inbox.id = pool_picks.id AND inbox.outcome = 'elsewhere'))
           OR (tasks.state NOT IN ('done', 'failed', 'dropped')
             AND NOT EXISTS (SELECT 1 FROM runs WHERE runs.task = tasks.id))",
        [],
        |row| row.get(0),
    )
}

/// The zone the picker takes `item` in. Unless green trusts any setter, only a person makes an
/// item green: a green label that the factory's own login set, or whose setter cannot be read,
/// counts as yellow. None when the read failed, which keeps the item out for an hour.
fn picked_zone(db: &Connection, zones: &Zones, item: &Item) -> rusqlite::Result<Option<Zone>> {
    let zone = Zone::named(Some(&item.zone));
    if zone != Zone::Green || zones.green_trust() == Some(Trust::Any) {
        return Ok(Some(zone));
    }
    if let Some(read) = &item.read_zone {
        return Ok(Some(Zone::named(Some(read))));
    }
    let read = match (zones.from, item.key.strip_prefix("linear:")) {
        (ZoneFrom::Label, Some(issue)) => priory_intake::intake::linear_zone_set_by_a_person(
            issue,
            &format!("{}{}", zones.prefix(), Zone::Green.as_str()),
        ),
        _ => None,
    };
    let zone = match read {
        Some(Ok(true)) => Zone::Green,
        Some(Ok(false)) | None => Zone::Yellow,
        Some(Err(error)) => {
            eprintln!("priory daemon: keep busy: {}: {error}", item.key);
            record_read(db, item, None)?;
            return Ok(None);
        }
    };
    record_read(db, item, Some(zone))?;
    Ok(Some(zone))
}

/// Records the zone the read of who set `item`'s label gave, or its failure without one.
fn record_read(db: &Connection, item: &Item, zone: Option<Zone>) -> rusqlite::Result<()> {
    db.execute(
        "INSERT INTO pool_reads (pool, key, id, zone, failed)
         VALUES (?1, ?2, ?3, ?4, CASE WHEN ?4 IS NULL THEN strftime('%Y-%m-%dT%H:%M:%SZ', 'now') END)
         ON CONFLICT (pool, key) DO UPDATE SET id = excluded.id, zone = excluded.zone,
           failed = excluded.failed",
        params![item.pool, item.key, item.id, zone.map(Zone::as_str)],
    )
    .map(drop)
}

/// What the picker would request for `item` of a pool whose band is `band`, picked in `zone`.
fn request(factory: &Factory, item: &Item, band: &str, zone: Zone, run: Run) -> Value {
    let mut data = item.request.clone();
    if data["lane"].is_null() {
        let lane = factory.lanes().lane(&Subject {
            key: &item.key,
            team: data["team"].as_str(),
            project: data["project"].as_str(),
            branch: None,
        });
        data["lane"] = json!(lane);
    }
    let mut labels: Labels = serde_json::from_value(data["labels"].clone()).unwrap_or_default();
    labels.insert("pool".into(), item.pool.clone());
    labels.insert("zone".into(), zone.as_str().into());
    data["labels"] = json!(labels);
    data["band"] = json!(band);
    data["intervention"] = json!(run.intervention.as_str());
    if let Some(workflow) = run.workflow {
        data["workflow"] = json!(workflow);
    }
    data["picked"] = json!(true);
    data
}

/// The agent a request's workflow starts with.
fn agent<'f>(factory: &'f Factory, request: &Value) -> Option<&'f Agent> {
    let workflow = &factory.workflows.get(request["workflow"].as_str()?)?.value;
    let name = workflow.step(&workflow.start)?.agent.as_ref()?;
    Some(&factory.agents.get(name)?.value)
}

/// What one pass of the picker did.
#[derive(Debug, PartialEq)]
pub(crate) enum Pass {
    /// It requested the task of this item's key.
    Picked(String),
    /// It requested nothing, for this reason.
    Idle(String),
}

/// Requests one picked task while the queue is idle, if the factory has headroom for it, and
/// records the pass for the desk's `keep_busy` line. `room` says why an agent would wait for the
/// machine's room. With several runners, each runner picks only from the pools that name it.
pub(crate) fn pick(
    db: &mut Connection,
    factory: &Factory,
    runner: Option<&str>,
    room: &dyn Fn(Option<&Agent>) -> Option<String>,
) -> Result<Option<Pass>, Box<dyn std::error::Error>> {
    let pass = walk(db, factory, runner, room)?;
    record(db, factory, runner, pass.as_ref())?;
    Ok(pass)
}

/// The pools off since a person ran `priory pools off`.
fn off(db: &Connection) -> rusqlite::Result<Vec<String>> {
    db.prepare("SELECT name FROM pool_off ORDER BY name")?
        .query_map([], |row| row.get(0))?
        .collect()
}

/// The pools whose tracker cannot be read, each with its reason: a trigger that fills it has a
/// source that a live intake has failed to poll for `[intake] alarm_after`, which the intake's
/// report marks. The pool may hold closed issues, so the picker skips it until a poll succeeds.
fn down(db: &Connection, factory: &Factory) -> rusqlite::Result<Vec<(String, String)>> {
    let Some(keep_busy) = &factory.keep_busy else {
        return Ok(Vec::new());
    };
    let mut down = Vec::new();
    for pool in &keep_busy.value.pools {
        let mut sources: Vec<&str> = factory
            .triggers
            .values()
            .filter(|trigger| trigger.value.pool.as_deref() == Some(pool.name.as_str()))
            .filter_map(|trigger| trigger.value.source.split('.').next())
            .collect();
        sources.sort_unstable();
        sources.dedup();
        for source in sources {
            let since: Option<String> = db
                .query_row(
                    &format!(
                        "SELECT min(failing_since) FROM intake_sources
                         WHERE source = ?1 AND error IS NOT NULL AND report IS NOT NULL
                           AND polled >= {}",
                        crate::post::LIVE_SINCE
                    ),
                    [source],
                    |row| row.get(0),
                )
                .optional()?
                .flatten();
            if let Some(since) = since {
                down.push((
                    pool.name.clone(),
                    format!(
                        "down: the intake fails to poll {source} since {since}, \
                         so its items may be closed"
                    ),
                ));
                break;
            }
        }
    }
    Ok(down)
}

/// Why `pool` is out of the walk, if a person turned it off or its tracker is down.
fn out(pool: &str, off: &[String], down: &[(String, String)]) -> Option<String> {
    if off.iter().any(|name| name == pool) {
        return Some(format!("off: `priory pools on {pool}` restarts it"));
    }
    down.iter()
        .find(|(name, _)| name == pool)
        .map(|(_, reason)| reason.clone())
}

/// Records the picker's pass for the desk: the items that wait in this runner's pools that are in
/// the walk, why it requested nothing, and the pools a person turned off or whose tracker is down.
/// Without `keep-busy.toml`, it clears the record.
fn record(
    db: &Connection,
    factory: &Factory,
    runner: Option<&str>,
    pass: Option<&Pass>,
) -> rusqlite::Result<()> {
    let Some(keep_busy) = &factory.keep_busy else {
        return db.execute("DELETE FROM pool_status", []).map(drop);
    };
    let (off, down) = (off(db)?, down(db, factory)?);
    let (mut items, mut pools, mut skipped) = (0, 0, Vec::new());
    for pool in keep_busy
        .value
        .pools
        .iter()
        .filter(|pool| mine(factory, pool, runner))
    {
        if let Some(reason) = out(&pool.name, &off, &down) {
            skipped.push(json!({ "name": pool.name, "reason": reason }));
            continue;
        }
        let count: i64 = db.query_row(
            "SELECT count(*) FROM pool_items WHERE pool = ?1",
            [&pool.name],
            |row| row.get(0),
        )?;
        items += count;
        pools += i64::from(count > 0);
    }
    let idle = match pass {
        Some(Pass::Idle(reason)) if items > 0 => Some(reason.as_str()),
        _ => None,
    };
    let data = json!({
        "items": items,
        "pools": pools,
        "idle": idle,
        "skipped_pools": skipped,
        "green": keep_busy.value.zones.green_trust().map(Trust::as_str),
    });
    db.execute(
        "INSERT INTO pool_status (id, data) VALUES (1, ?1)
         ON CONFLICT (id) DO UPDATE SET data = excluded.data, at = excluded.at",
        [data.to_string()],
    )
    .map(drop)
}

/// How long the desk shows the picker's last pass: past it, the daemon is not picking.
const STATUS_FOR: &str = "-5 minutes";

/// The desk's `keep_busy` field: the picker's last pass, its lines and who green trusts, or null
/// when the factory has no pools, the daemon has not picked within 5 minutes, or nothing waits, no
/// pool is off and green does not trust any setter.
pub fn desk(db: &Connection) -> rusqlite::Result<Value> {
    let data: Option<String> = db
        .query_row(
            &format!(
                "SELECT data FROM pool_status
                 WHERE at > strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '{STATUS_FOR}')"
            ),
            [],
            |row| row.get(0),
        )
        .optional()?;
    let Some(mut data) = data.and_then(|data| serde_json::from_str::<Value>(&data).ok()) else {
        return Ok(Value::Null);
    };
    let mut lines = Vec::new();
    let items = data["items"].as_i64().unwrap_or_default();
    if let Some(idle) = data["idle"].as_str() {
        let pools = data["pools"].as_i64().unwrap_or_default();
        let (items_wait, in_pools) = (
            if items == 1 {
                "item waits"
            } else {
                "items wait"
            },
            if pools == 1 { "pool" } else { "pools" },
        );
        lines.push(format!(
            "keep busy: {items} {items_wait} in {pools} {in_pools}; idle: {idle}"
        ));
    }
    for pool in data["skipped_pools"].as_array().into_iter().flatten() {
        lines.push(format!(
            "keep busy: pool {} is {}",
            pool["name"].as_str().unwrap_or_default(),
            pool["reason"].as_str().unwrap_or_default()
        ));
    }
    if lines.is_empty() && data["green"] != Trust::Any.as_str() {
        return Ok(Value::Null);
    }
    data["lines"] = json!(lines);
    Ok(data)
}

/// One pass of the picker, or None without `keep-busy.toml`.
fn walk(
    db: &mut Connection,
    factory: &Factory,
    runner: Option<&str>,
    room: &dyn Fn(Option<&Agent>) -> Option<String>,
) -> Result<Option<Pass>, Box<dyn std::error::Error>> {
    let Some(keep_busy) = &factory.keep_busy else {
        return Ok(None);
    };
    type Walked = Result<Option<Pass>, Box<dyn std::error::Error>>;
    // The start checks' reasons open with "waits: ", which the line's "idle: " already says.
    let idle = |reason: String| -> Walked {
        let reason = reason
            .strip_prefix("waits: ")
            .map_or(reason.clone(), str::to_owned);
        Ok(Some(Pass::Idle(reason)))
    };
    let depth = keep_busy.value.depth.get();
    if unstarted(db)? >= depth {
        return idle(format!(
            "the picked tasks that have not started reach the depth of {depth}"
        ));
    }
    let checks = Checks::new(db, factory, runner)?;
    if let Some(reason) = checks.usage_holds() {
        return idle(reason);
    }
    let zones = &keep_busy.value.zones;
    let mut off = off(db)?;
    off.extend(down(db, factory)?.into_iter().map(|(name, _)| name));
    // The first reason of an item's own, which the line names when every item waits.
    let mut first = None;
    // The first cooldown, which the line names when no item has a reason of its own.
    let mut cooldown = None;
    for pool in in_order(db, factory, runner, &off, &keep_busy.value.pools)? {
        for item in items(db, &pool.name)? {
            match skipped(db, zones, pool, &item)? {
                Some(Skip::Cooldown(reason)) => {
                    cooldown.get_or_insert(reason);
                    continue;
                }
                Some(Skip::Other(_)) => continue,
                None => {}
            }
            let Some(zone) = picked_zone(db, zones, &item)? else {
                return idle(format!("the read of who set {}'s zone failed", item.key));
            };
            let Some(run) = zones.run(zone) else {
                continue;
            };
            let mut data = request(factory, &item, pool.band(), zone, run);
            // Only the runner that picked it claims it, so its own checks are the ones that held.
            if factory.runners.len() > 1 {
                data["runner"] = json!(pool.runner.as_deref().or(runner));
            }
            data["pool_item"] = json!(item.id);
            let labels: Labels = serde_json::from_value(data["labels"].clone()).unwrap_or_default();
            let agent = agent(factory, &data);
            let trigger = data["trigger"].as_str().unwrap_or_default();
            let start = Start {
                who: Who::Picked(&labels),
                trigger,
                lane: data["lane"].as_str(),
                band: Some(pool.band()),
                batch: None,
                harness: agent.map(|agent| &agent.harness),
                new_work: true,
                restarted: false,
                helper: false,
            };
            // A reason of the item's own, such as its full lane, passes to the next item. One that
            // holds every task stops the walk.
            match checks.waits(db, &start, || None)? {
                Some(wait) if wait.own => {
                    first.get_or_insert(wait.reason);
                    continue;
                }
                Some(wait) => return idle(wait.reason),
                None => {}
            }
            if let Some(reason) = room(agent) {
                return idle(reason);
            }
            let repo = data["repo"].as_str().or_else(|| {
                factory
                    .triggers
                    .get(trigger)
                    .and_then(|trigger| trigger.value.repo.as_deref())
            });
            if let Some(repo) = repo {
                let term = item.key.rsplit(':').next().unwrap_or(&item.key);
                let found = priory_runtime::runtime::pull_request_naming(repo, term);
                if let Err(error) = &found {
                    eprintln!("priory daemon: keep busy: {}: {error}", item.key);
                }
                if !matches!(found, Ok(None)) {
                    db.execute(
                        "UPDATE pool_items SET pull_request = ?3,
                           checked = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')
                         WHERE pool = ?1 AND key = ?2",
                        params![
                            item.pool,
                            item.key,
                            found.as_ref().ok().and_then(Option::as_deref)
                        ],
                    )?;
                }
                match found {
                    Ok(None) => {}
                    Ok(Some(_)) => continue,
                    Err(error) => {
                        return idle(format!(
                            "the look for a pull request naming {} failed: {error}",
                            item.key
                        ));
                    }
                }
            }
            // One pick per filling request and release: a restart or a retry publishes the same id
            // again, and so does every runner of a shared pool, so the log keeps the first.
            let releases: i64 = db.query_row(
                "SELECT count(*) FROM pool_claims
                 WHERE pool = ?1 AND key = ?2 AND item = ?3 AND released = 1",
                params![item.pool, item.key, item.id],
                |row| row.get(0),
            )?;
            let mut name = format!("keep-busy:{}:{}", item.pool, item.id);
            if releases > 0 {
                name = format!("{name}:{releases}");
            }
            let id = uuid::Uuid::new_v5(&IDS, name.as_bytes());
            let message = Message::new(TASK_REQUESTED, data)
                .id(id)
                .subject(item.key.clone());
            let tx = db.transaction()?;
            tx.execute(
                "INSERT OR IGNORE INTO pool_picks (id, pool, key) VALUES (?1, ?2, ?3)",
                params![id.to_string(), item.pool, item.key],
            )?;
            tx.execute(
                "INSERT OR IGNORE INTO pool_pick_zones (pick, zone) VALUES (?1, ?2)",
                params![id.to_string(), item.zone],
            )?;
            for table in ["pool_items", "pool_reads"] {
                tx.execute(
                    &format!("DELETE FROM {table} WHERE pool = ?1 AND key = ?2"),
                    params![item.pool, item.key],
                )?;
            }
            crate::runners::send(&tx, &message)?;
            tx.commit()?;
            return Ok(Some(Pass::Picked(item.key)));
        }
    }
    idle(
        first
            .or(cooldown)
            .unwrap_or_else(|| "every item is skipped: `priory pools` says why".into()),
    )
}

const IDS: uuid::Uuid = uuid::Uuid::from_u128(0x5e0d_8a1c_37f2_4b9e_a6c4_19d2_7f30_b8e5);

/// The latest picks of `pools` pools, newest first, which the weighted pools' order reads.
pub(crate) fn window(pools: usize) -> String {
    format!(
        "SELECT pool FROM pool_claims WHERE pool IN ({}) ORDER BY rowid DESC LIMIT {}",
        vec!["?"; pools].join(", "),
        crate::pool_weights::WINDOW
    )
}

/// The pools this runner picks and that are not `off` or down, in the order the picker walks them:
/// the weighted pools by how far each is behind its part of the last 20 picks of the weighted
/// pools this runner walks, by every runner, and the pools without weight in the file's order
/// around them.
fn in_order<'f>(
    db: &Connection,
    factory: &Factory,
    runner: Option<&str>,
    off: &[String],
    pools: &'f [Pool],
) -> rusqlite::Result<Vec<&'f Pool>> {
    let here: Vec<&Pool> = pools
        .iter()
        .filter(|pool| mine(factory, pool, runner) && !off.contains(&pool.name))
        .collect();
    let weighted: Vec<&str> = here
        .iter()
        .filter(|pool| pool.weight.is_some())
        .map(|pool| pool.name.as_str())
        .collect();
    let recent: Vec<usize> = if weighted.is_empty() {
        Vec::new()
    } else {
        db.prepare(&window(weighted.len()))?
            .query_map(rusqlite::params_from_iter(&weighted), |row| {
                row.get::<_, String>(0)
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?
            .iter()
            .filter_map(|name| here.iter().position(|pool| pool.name == *name))
            .collect()
    };
    let weights: Vec<Option<u32>> = here.iter().map(|pool| pool.weight).collect();
    Ok(crate::pool_weights::order(&weights, &recent)
        .into_iter()
        .map(|at| here[at])
        .collect())
}

/// `priory pools`: each pool's items in pick order, each one's skip reason, and the next pick.
pub fn listing(db: &Connection, factory: &Factory) -> rusqlite::Result<Value> {
    let Some(keep_busy) = &factory.keep_busy else {
        return Ok(json!({ "pools": [], "next": null }));
    };
    let mut first = std::collections::BTreeMap::new();
    let mut pools = Vec::new();
    let (off, down) = (off(db)?, down(db, factory)?);
    for pool in &keep_busy.value.pools {
        let mut rows = Vec::new();
        let out = out(&pool.name, &off, &down);
        for item in items(db, &pool.name)? {
            let skip = match &out {
                Some(reason) => Some(format!("pool {} is {reason}", pool.name)),
                None => skipped(db, &keep_busy.value.zones, pool, &item)?.map(Skip::reason),
            };
            if skip.is_none() {
                first.entry(pool.name.as_str()).or_insert(item.key.clone());
            }
            rows.push(json!({
                "key": item.key,
                "title": item.title,
                "zone": item.zone,
                "picked_as": item.read_zone,
                "skipped": skip,
            }));
        }
        pools.push(json!({
            "name": pool.name,
            "band": pool.band(),
            "runner": pool.runner,
            "weight": pool.weight,
            "off": off.contains(&pool.name),
            "down": down.iter().find(|(name, _)| *name == pool.name).map(|(_, reason)| reason),
            "items": rows,
        }));
    }
    // The next pick follows the picker's walk on this machine's runner.
    let runner = crate::runners::runner(factory, priory_runtime::room::hostname().as_deref())
        .unwrap_or(None);
    let mut out = off.clone();
    out.extend(down.into_iter().map(|(name, _)| name));
    let next = in_order(db, factory, runner.as_deref(), &out, &keep_busy.value.pools)?
        .into_iter()
        .find_map(|pool| {
            let key = first.get(pool.name.as_str())?;
            Some(json!({ "pool": pool.name, "key": key }))
        });
    Ok(json!({
        "depth": keep_busy.value.depth.get(),
        "green": keep_busy.value.zones.green_trust().map(Trust::as_str),
        "unstarted": unstarted(db)?,
        "pools": pools,
        "next": next,
    }))
}

/// The source of the report a refused reload posts for a bad `keep-busy.toml`.
const SOURCE: &str = "keep-busy";

/// Records a reload of the factory's files for the person: with `problems` that name a
/// `keep-busy` file, posts one report from `keep-busy`, unless its unread report already says the
/// same. A reload that loads, or one whose problems do not name the file, marks that report read.
pub(crate) fn reloaded(db: &mut Connection, problems: &[String]) -> Result<(), String> {
    let problem = problems
        .iter()
        .find(|problem| problem.contains("keep-busy."))
        .map(|problem| {
            let line = format!("kept the last good factory: {problem}");
            line.replace(['\n', '\r'], " ")
        });
    let tx = db
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(|error| error.to_string())?;
    let unread: Option<String> = tx
        .query_row(
            "SELECT json_extract(data, '$.line') FROM inbox
             WHERE type = ?1 AND subject = ?2 AND read IS NULL ORDER BY seq DESC LIMIT 1",
            params![crate::post::REPORT, SOURCE],
            |row| row.get(0),
        )
        .optional()
        .map_err(|error| error.to_string())?;
    // A report is cut to its first 500 characters, so compare the stored prefix.
    let said = |line: &String| {
        unread
            .as_ref()
            .is_some_and(|said| line.starts_with(said.as_str()))
    };
    if problem.as_ref().is_some_and(said) {
        return Ok(());
    }
    tx.execute(
        "UPDATE inbox SET read = coalesce(read, strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
         WHERE type = ?1 AND subject = ?2 AND read IS NULL",
        params![crate::post::REPORT, SOURCE],
    )
    .map_err(|error| error.to_string())?;
    if let Some(line) = &problem {
        crate::post::report(&tx, SOURCE, line)?;
    }
    tx.commit().map_err(|error| error.to_string())
}

/// `priory pools skip KEY [--until TIME]`: keeps the item of `KEY` out of the picker's walk, for
/// good or until `until`, an RFC 3339 time. Skipping it again replaces the time.
pub fn skip(db: &Connection, key: &str, until: Option<&str>) -> rusqlite::Result<String> {
    db.execute(
        "INSERT INTO pool_skips (key, until) VALUES (?1, ?2)
         ON CONFLICT (key) DO UPDATE SET until = excluded.until",
        params![key, until],
    )?;
    Ok(match until {
        Some(until) => format!("{key} skipped until {until}"),
        None => format!("{key} skipped: `priory pools unskip {key}` puts it back"),
    })
}

/// `priory pools unskip KEY`: lets the picker take an item a person skipped, or whose task a
/// person dropped.
pub fn unskip(db: &Connection, key: &str) -> rusqlite::Result<String> {
    let skipped = db.execute("DELETE FROM pool_skips WHERE key = ?1", [key])? > 0;
    let task: Option<i64> = db.query_row(
        "SELECT max(id) FROM tasks WHERE key = ?1 AND state = 'dropped'",
        [key],
        |row| row.get(0),
    )?;
    if let Some(task) = task {
        db.execute(
            "INSERT INTO pool_unskips (key, task) VALUES (?1, ?2)",
            params![key, task],
        )?;
    }
    if task.is_none() && !skipped {
        return Ok(format!(
            "no skipped item or dropped task has key {key}: nothing to unskip"
        ));
    }
    Ok(format!(
        "{key} unskipped: the picker may take it again once it is in a pool"
    ))
}

/// `priory pools off NAME` and `on NAME`: stops or restarts the picker's walk of one pool. The
/// pool keeps filling while it is off.
pub fn switch(db: &Connection, factory: &Factory, name: &str, on: bool) -> Result<String, String> {
    let pool = factory
        .keep_busy
        .as_ref()
        .and_then(|keep_busy| keep_busy.value.pools.iter().find(|pool| pool.name == name));
    let Some(pool) = pool else {
        return Err(format!("keep-busy.toml has no pool named {name}"));
    };
    // Each runner keeps its own state, so only a runner that picks the pool can switch it.
    let here = priory_runtime::room::hostname()
        .filter(|me| factory.runners.len() < 2 || factory.runners.contains_key(me));
    if !mine(factory, pool, here.as_deref()) {
        return Err(match &pool.runner {
            Some(runner) => format!("pool {name} is picked on runner {runner}: run this there"),
            None => format!("pool {name} is shared: run this on a runner of the factory"),
        });
    }
    let changed = match on {
        true => db.execute("DELETE FROM pool_off WHERE name = ?1", [name]),
        false => db.execute("INSERT OR IGNORE INTO pool_off (name) VALUES (?1)", [name]),
    }
    .map_err(|error| error.to_string())?;
    // A shared pool is off only on the runner that ran this: the others still pick its items.
    let (scope, others) = match here.as_deref().filter(|_| shared(factory, pool)) {
        Some(me) => (
            format!(" for runner {me}"),
            ", and the other runners still pick them",
        ),
        None => (String::new(), ""),
    };
    Ok(match (on, changed > 0) {
        (true, true) => format!("pool {name} is on{scope}: the picker walks it again"),
        (true, false) => format!("pool {name} was already on{scope}"),
        (false, true) => {
            format!("pool {name} is off{scope}: the picker passes over its items{others}")
        }
        (false, false) => format!("pool {name} was already off{scope}"),
    })
}
