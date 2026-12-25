//! Keep busy: triggers with `pool` fill pools instead of requesting tasks, and the picker requests
//! one item's task while the queue is idle and the factory has headroom. See
//! `docs/daemon/runs.md#keep-busy`.

use crate::route::TASK_REQUESTED;
use crate::starts::{Checks, Start, Who};
use crate::subjects::Standing;
use herdr_bus::Message;
use priory_factory::factory::{Agent, Factory};
use priory_factory::filters::Labels;
use priory_factory::keep_busy::{Pool, Run, Trust, Zone, ZoneFrom, Zones};
use priory_factory::lanes::Subject;
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::{Value, json};

mod controls;
mod pass;
mod recheck;
mod views;

pub(crate) use controls::reloaded;
pub use controls::{skip, switch, unskip};
use pass::walk;
#[cfg(test)]
pub(crate) use pass::window;
pub(crate) use recheck::recheck;
pub use views::{desk, listing};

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
        // Every runner keeps the item of a shared pool, but only this one that of its pinned pool.
        if let Some(me) = runner.filter(|_| factory.runners.len() > 1 && pool.runner.is_some()) {
            crate::runners::served(tx, me, message)?;
        }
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

/// The first claim, not ended, of another key and another runner about one of the subjects in
/// `?1`, a JSON array, beside key `?2` and this runner `?3`. It starts from the subject index, so
/// its cost does not grow with the claims ever won.
pub(crate) const ELSEWHERE: &str =
    "SELECT claim_subjects.subject, claims.key, claims.runner, claim_subjects.workflow
     FROM claim_subjects JOIN claims ON claims.key = claim_subjects.key
     WHERE claim_subjects.subject IN (SELECT value FROM json_each(?1))
       AND claims.key != ?2 AND claims.hold != 'ended' AND claims.runner != ?3
     ORDER BY claims.won, claim_subjects.subject LIMIT 1";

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
    if let Some(held) = crate::person_claims::holds(db, &item.key)? {
        return Ok(Some(Skip::Other(held)));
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
    // The zone known without a read: the picker reads a green item's zone only as it picks it.
    let zone = Zone::named(Some(item.read_zone.as_deref().unwrap_or(&item.zone)));
    if let Some(skip) = subject_skip(db, item, zones.run(zone))? {
        return Ok(Some(skip));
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

/// Why the picker passes over `item` picked as `run`: an active task or claim of one of its subjects
/// in the workflow its request would name, then another workflow's active task on one, as
/// `standing` orders them; else, in any workflow, an active task here of one of its subjects or
/// another runner's claim, not ended, of another key about one. A claim of the item's own key
/// needs no skip: the log joins the pick to that claim's task.
fn subject_skip(db: &Connection, item: &Item, run: Option<Run>) -> rusqlite::Result<Option<Skip>> {
    let subjects = subjects(item);
    let workflow = workflow(item, run);
    let why = match crate::subjects::standing(db, &item.key, &subjects, workflow, false)? {
        Standing::Active { task, subject, key } => here(task, &subject, &key, workflow),
        Standing::Claimed {
            key,
            runner,
            subject,
        } => elsewhere(&subject, &key, Some(workflow), &runner),
        Standing::Held(holder) => match (holder.task, &holder.runner) {
            (None, Some(runner)) => {
                elsewhere(&holder.subject, &holder.key, Some(&holder.workflow), runner)
            }
            (Some(task), _) => here(task, &holder.subject, &holder.key, &holder.workflow),
            (None, None) => format!(
                "{} is active as {} in {}",
                holder.subject, holder.key, holder.workflow
            ),
        },
        Standing::Free => return any_workflow(db, item, &subjects),
    };
    Ok(Some(Skip::Other(why)))
}

/// The skip reason of an active task here about `subject`.
fn here(task: i64, subject: &str, key: &str, workflow: &str) -> String {
    format!("task {task} has its subject: {subject} is active as {key} in {workflow}")
}

/// The skip reason of `runner`'s claim of `key` about `subject`, which names its workflow if known.
fn elsewhere(subject: &str, key: &str, workflow: Option<&str>, runner: &str) -> String {
    let workflow = workflow
        .map(|name| format!(" in {name}"))
        .unwrap_or_default();
    format!("{subject} is active as {key}{workflow} on runner {runner}")
}

/// What `standing` leaves out, read from the subject index: an active task here of any workflow
/// about one of `subjects`, as when its claim ended, or another runner's claim of another key with
/// no workflow, from a build before claims named one.
fn any_workflow(
    db: &Connection,
    item: &Item,
    subjects: &[String],
) -> rusqlite::Result<Option<Skip>> {
    let subjects = serde_json::to_string(subjects).expect("subjects serialize");
    let local: Option<(i64, String, String, String)> = db
        .query_row(
            "SELECT tasks.id, task_subjects.subject, tasks.key, tasks.workflow FROM task_subjects
             JOIN tasks ON tasks.id = task_subjects.task
             WHERE task_subjects.subject IN (SELECT value FROM json_each(?1))
               AND tasks.state NOT IN ('done', 'failed', 'dropped')
             ORDER BY tasks.id LIMIT 1",
            [&subjects],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .optional()?;
    if let Some((task, subject, key, workflow)) = local {
        return Ok(Some(Skip::Other(here(task, &subject, &key, &workflow))));
    }
    let Some(me) = crate::runners::me(db)? else {
        return Ok(None);
    };
    let remote: Option<(String, String, String, Option<String>)> = db
        .query_row(ELSEWHERE, params![subjects, item.key, me], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })
        .optional()?;
    Ok(remote.map(|(subject, key, runner, workflow)| {
        Skip::Other(elsewhere(&subject, &key, workflow.as_deref(), &runner))
    }))
}

/// The workflow the picker's request for `item` picked as `run` names, as `request` sets it.
fn workflow<'a>(item: &'a Item, run: Option<Run<'a>>) -> &'a str {
    run.and_then(|run| run.workflow)
        .unwrap_or_else(|| crate::subjects::workflow(&item.request))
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
    let subjects = subjects(item);
    if !subjects.is_empty() {
        data["subjects"] = json!(subjects);
    }
    data
}

/// The tracker items an item is about: its request's, else the item's own key, for an item a
/// build before subjects filled.
fn subjects(item: &Item) -> Vec<String> {
    let given = item.request["subjects"].as_array().into_iter().flatten();
    let mut subjects: Vec<String> = given.filter_map(Value::as_str).map(str::to_owned).collect();
    if subjects.is_empty() {
        subjects.extend(priory_intake::subjects::of_key(&item.key));
    }
    subjects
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

/// Whether the picker could request work once no usage cap holds: nothing is paused, and a pool
/// that is on and whose tracker is up holds an item.
pub(crate) fn could_pick(db: &Connection, factory: &Factory) -> rusqlite::Result<bool> {
    let Some(keep_busy) = &factory.keep_busy else {
        return Ok(false);
    };
    if crate::state::paused(db)?.is_some() {
        return Ok(false);
    }
    let (off, down) = (off(db)?, down(db, factory)?);
    for pool in &keep_busy.value.pools {
        let held: bool = db.query_row(
            "SELECT EXISTS (SELECT 1 FROM pool_items WHERE pool = ?1)",
            [&pool.name],
            |row| row.get(0),
        )?;
        if held && out(&pool.name, &off, &down).is_none() {
            return Ok(true);
        }
    }
    Ok(false)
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
/// the walk, why it requested nothing, the pools a person turned off or whose tracker is down, and
/// how many items wait in each pool, in the walk or not. Without `keep-busy.toml`, it clears the record.
fn record(
    db: &Connection,
    factory: &Factory,
    runner: Option<&str>,
    pass: Option<&Pass>,
) -> rusqlite::Result<()> {
    let Some(keep_busy) = &factory.keep_busy else {
        return crate::state::delete_any(db, "pool_status", &[]).map(drop);
    };
    let (off, down) = (off(db)?, down(db, factory)?);
    let (mut items, mut pools, mut skipped, mut waiting) = (0, 0, Vec::new(), Vec::new());
    for pool in keep_busy
        .value
        .pools
        .iter()
        .filter(|pool| mine(factory, pool, runner))
    {
        let count: i64 = db.query_row(
            "SELECT count(*) FROM pool_items WHERE pool = ?1",
            [&pool.name],
            |row| row.get(0),
        )?;
        if count > 0 {
            waiting.push(json!({ "pool": pool.name, "items": count }));
        }
        if let Some(reason) = out(&pool.name, &off, &down) {
            skipped.push(json!({ "name": pool.name, "reason": reason }));
            continue;
        }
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
        "waiting": waiting,
        "green": keep_busy.value.zones.green_trust().map(Trust::as_str),
    });
    let data = data.to_string();
    // The desk reads the record for 5 minutes, so an unchanged one is written once a minute, not
    // on every pass.
    let fresh: bool = db.query_row(
        "SELECT EXISTS (SELECT 1 FROM pool_status WHERE data = ?1
           AND at > strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-1 minutes'))",
        [&data],
        |row| row.get(0),
    )?;
    if fresh {
        return Ok(());
    }
    db.execute(
        "INSERT INTO pool_status (id, data) VALUES (1, ?1)
         ON CONFLICT (id) DO UPDATE SET data = excluded.data, at = excluded.at",
        [data],
    )
    .map(drop)
}
