//! Keep busy: triggers with `pool` fill pools instead of requesting tasks, and the picker requests
//! one item's task while the queue is idle and the factory has headroom. See
//! `docs/daemon/runs.md#keep-busy`.

use crate::route::TASK_REQUESTED;
use crate::starts::{Checks, Start, Who};
use herdr_bus::Message;
use priory_factory::factory::{Agent, Factory};
use priory_factory::filters::Labels;
use priory_factory::keep_busy::{Pool, Run, Zone, ZoneFrom, Zones};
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

/// Why the picker passes over `item` of `pool`, if it does.
fn skipped(
    db: &Connection,
    zones: &Zones,
    pool: &Pool,
    item: &Item,
) -> rusqlite::Result<Option<String>> {
    if zones.run(Zone::named(Some(&item.zone))).is_none() {
        return Ok(Some(format!("zone {}: never picked", item.zone)));
    }
    if item.read_failed {
        return Ok(Some(
            "the read of who set its zone failed: it is tried again within the hour".into(),
        ));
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
        return Ok(Some(format!("task {task} has its key")));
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
        return Ok(Some(format!("pull request {open} is open")));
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
        Some(Some(open)) => return Ok(Some(format!("pull request {open} is open"))),
        Some(None) => {
            return Ok(Some(
                "the look for an open pull request failed: it is tried again within the hour"
                    .into(),
            ));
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
        return Ok(Some(format!(
            "task {task} failed: it waits out its cooldown until {until}"
        )));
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
        Some((task, _)) => Ok(Some(format!(
            "a person dropped task {task}: `priory pools unskip {}` or a zone change puts it back",
            item.key
        ))),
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

/// The zone the picker takes `item` in. Only a person makes an item green: a green label that the
/// factory's own login set, or whose setter cannot be read, counts as yellow. None when the read
/// failed, which keeps the item out for an hour.
fn picked_zone(db: &Connection, zones: &Zones, item: &Item) -> rusqlite::Result<Option<Zone>> {
    let zone = Zone::named(Some(&item.zone));
    if zone != Zone::Green {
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

/// Requests one picked task while the queue is idle, if the factory has headroom for it. `room`
/// says why an agent would wait for the machine's room. With several runners, each runner picks
/// only from the pools that name it.
pub(crate) fn pick(
    db: &mut Connection,
    factory: &Factory,
    runner: Option<&str>,
    room: &dyn Fn(Option<&Agent>) -> Option<String>,
) -> Result<Option<String>, Box<dyn std::error::Error>> {
    let Some(keep_busy) = &factory.keep_busy else {
        return Ok(None);
    };
    if unstarted(db)? >= keep_busy.value.depth.get() {
        return Ok(None);
    }
    let checks = Checks::new(db, factory, runner)?;
    if checks.usage_holds().is_some() {
        return Ok(None);
    }
    let zones = &keep_busy.value.zones;
    for pool in walk(db, factory, runner, &keep_busy.value.pools)? {
        for item in items(db, &pool.name)? {
            if skipped(db, zones, pool, &item)?.is_some() {
                continue;
            }
            let Some(zone) = picked_zone(db, zones, &item)? else {
                return Ok(None);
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
                Some(wait) if wait.own => continue,
                Some(_) => return Ok(None),
                None if room(agent).is_some() => return Ok(None),
                None => {}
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
                    Err(_) => return Ok(None),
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
            return Ok(Some(item.key));
        }
    }
    Ok(None)
}

const IDS: uuid::Uuid = uuid::Uuid::from_u128(0x5e0d_8a1c_37f2_4b9e_a6c4_19d2_7f30_b8e5);

/// How many of the latest picks a pool's `share` counts.
const SHARE_OF: usize = 20;

/// The pools this runner picks, in the order the picker walks them: first each pool whose percent
/// of the last 20 picks is below its `share`, then every pool in the order of `keep-busy.toml`. A
/// pool's window holds only the picks of that pool and of the pools above it that this runner picks.
fn walk<'f>(
    db: &Connection,
    factory: &Factory,
    runner: Option<&str>,
    pools: &'f [Pool],
) -> rusqlite::Result<Vec<&'f Pool>> {
    let here: Vec<&Pool> = pools
        .iter()
        .filter(|pool| mine(factory, pool, runner))
        .collect();
    let mut behind = Vec::with_capacity(here.len());
    for (at, pool) in here.iter().enumerate() {
        let Some(share) = pool.share else {
            behind.push(false);
            continue;
        };
        let counted: Vec<&str> = here[..=at].iter().map(|pool| pool.name.as_str()).collect();
        let window: Vec<String> = db
            .prepare(&format!(
                "SELECT pool FROM pool_claims WHERE pool IN ({}) ORDER BY rowid DESC LIMIT {SHARE_OF}",
                vec!["?"; counted.len()].join(", ")
            ))?
            .query_map(rusqlite::params_from_iter(&counted), |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        let taken = window.iter().filter(|name| **name == pool.name).count();
        // An empty window puts no pool ahead, so a fresh start walks the file's order.
        behind.push(!window.is_empty() && taken * 100 < share as usize * window.len());
    }
    let ahead = here.iter().zip(&behind).filter(|(_, behind)| **behind);
    let rest = here.iter().zip(&behind).filter(|(_, behind)| !**behind);
    Ok(ahead.chain(rest).map(|(pool, _)| *pool).collect())
}

/// `priory pools`: each pool's items in pick order, each one's skip reason, and the next pick.
pub fn listing(db: &Connection, factory: &Factory) -> rusqlite::Result<Value> {
    let Some(keep_busy) = &factory.keep_busy else {
        return Ok(json!({ "pools": [], "next": null }));
    };
    let mut next = None;
    let mut pools = Vec::new();
    for pool in &keep_busy.value.pools {
        let mut rows = Vec::new();
        for item in items(db, &pool.name)? {
            let skip = skipped(db, &keep_busy.value.zones, pool, &item)?;
            if skip.is_none() && next.is_none() {
                next = Some(json!({ "pool": pool.name, "key": item.key }));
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
            "share": pool.share,
            "items": rows,
        }));
    }
    Ok(json!({
        "depth": keep_busy.value.depth.get(),
        "unstarted": unstarted(db)?,
        "pools": pools,
        "next": next,
    }))
}

/// `priory pools unskip KEY`: lets the picker take an item whose task a person dropped.
pub fn unskip(db: &Connection, key: &str) -> rusqlite::Result<String> {
    let task: Option<i64> = db.query_row(
        "SELECT max(id) FROM tasks WHERE key = ?1 AND state = 'dropped'",
        [key],
        |row| row.get(0),
    )?;
    let Some(task) = task else {
        return Ok(format!("no dropped task has key {key}: nothing to unskip"));
    };
    db.execute(
        "INSERT INTO pool_unskips (key, task) VALUES (?1, ?2)",
        params![key, task],
    )?;
    Ok(format!(
        "{key} unskipped: the picker may take it again once it is in a pool"
    ))
}
