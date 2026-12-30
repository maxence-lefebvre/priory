//! The parts of another runner's task page that its post leaves out: a machine whose page shows the
//! task wants them over the log, and its runner sends them to that machine alone
//! (docs/daemon/runners.md#a-tasks-detail-on-request).

use super::{GAP, addressed, send, stamped};
use herdr_bus::Message;
use jiff::Timestamp;
use priory_factory::factory::Factory;
use priory_intake::intake::{DETAIL_SENT as SENT, DETAIL_WANTED as WANTED};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::{Map, Value, json};

/// What a runner names in its alive message's `features` when its factory sets
/// `[log] task_details`: it answers a want of its tasks' details.
pub(crate) const FEATURE: &str = "task-details";
/// Seconds between two wants of the same task from one machine.
pub(crate) const AGAIN: i64 = 60;
/// Seconds a want waits for its answer: an older one, read late, gets none.
const FRESH: i64 = 120;
/// The longest text a detail keeps, how many items of each list, and the most bytes in all.
const TEXT: usize = 4 * 1024;
const NEWEST: usize = 40;
const MOST: usize = 64 * 1024;
const MARGIN: usize = 1024;
/// Seconds this machine keeps a detail it received: a week.
const KEPT: i64 = 7 * 24 * 3600;
/// What a detail carries of the task's page, as `listing::task` names the parts: only those the
/// web view draws, the prompts in What happened, each run's scores and compactions, and the spend.
const PARTS: [&str; 4] = ["prompts", "scores", "context", "spent_usd"];
/// The lists a detail drops its oldest items from, in this order, while it is over `MOST`: every
/// list it carries, so a detail always fits.
const DROPS: [&str; 3] = ["prompts", "scores", "context"];
/// What a withheld text says instead.
const WITHHELD: &str = "it may hold a secret";
const CUT: &str = "\n\n[cut: the rest is on its runner]";
const IDS: uuid::Uuid = uuid::Uuid::from_u128(0x9d0c_51e2_4a7b_4f13_b8c6_27e9_0f3a_6d45);

/// Whether this factory's runners send and want details.
pub(crate) fn on(factory: &Factory) -> bool {
    factory.log().task_details
}

/// The want of runner `runner`'s task `key` by `from`, this machine's log consumer. Wants within
/// the same minute share one id, which the log holds once.
pub(crate) fn want(from: &str, runner: &str, key: &str, now: Timestamp) -> Message {
    let minute = now.as_second() / AGAIN;
    let call = uuid::Uuid::new_v5(&IDS, format!("{from} {minute}").as_bytes());
    let data = json!({ "key": key, "from": from });
    addressed(WANTED, runner, &format!("{runner}:{key}"), data, Some(call))
}

/// Reads a want: runner `me`, when the want names it and its factory sets the key, sends the
/// task's detail to the desk that wants it. A want older than `FRESH`, read late, gets none.
pub(crate) fn wanted(
    tx: &Transaction,
    message: &Message,
    me: Option<&str>,
    factory: &Factory,
) -> rusqlite::Result<()> {
    let data = &message.data;
    let (Some(me), Some(key), Some(desk)) = (me, data["key"].as_str(), data["from"].as_str())
    else {
        return Ok(());
    };
    if data["runner"] != me || !on(factory) || !super::pictures::desk(desk, me, factory) {
        return Ok(());
    }
    let now = priory_intake::intake::now().unwrap_or_else(|_| priory_runtime::clock::wall());
    if now.as_second() - message.time.as_second() > FRESH {
        return Ok(());
    }
    let task = tx
        .query_row(
            "SELECT max(tasks.id) FROM tasks JOIN claims ON claims.key = tasks.key
             WHERE tasks.key = ?1 AND claims.runner = ?2",
            params![key, me],
            |row| row.get::<_, Option<i64>>(0),
        )
        .optional()?
        .flatten();
    let mut sent = json!({ "runner": me, "key": key, "to": desk, "read": now.to_string() });
    match task {
        Some(id) => sent["detail"] = detail(tx, id, factory)?,
        None => sent["reason"] = json!(format!("{me} holds no task of key {key}")),
    }
    let minute = now.as_second() / AGAIN;
    let id = format!("detail/{me}/{key}/{desk}/{minute}");
    send(tx, &stamped(SENT, sent, &id).subject(format!("{me}:{key}")))
}

/// Task `id`'s detail as it crosses: the parts of its page the post leaves out, each text cut, the
/// newest of each list, each text that holds a secret withheld, and at most `MOST` bytes.
fn detail(db: &Connection, id: i64, factory: &Factory) -> rusqlite::Result<Value> {
    let Some(mut task) = crate::listing::task(db, id)? else {
        return Ok(json!({}));
    };
    task["spent_usd"] = crate::spend::spent_usd(db, &crate::spend::Book::new(factory), id)?.into();
    let secrets = crate::screen::secrets(&factory.secret_envs());
    let mut detail = Map::new();
    let mut dropped = Map::new();
    for part in PARTS {
        let mut value = task[part].take();
        if let Value::Array(items) = &mut value
            && items.len() > NEWEST
        {
            dropped.insert(part.to_owned(), json!(items.len() - NEWEST));
            items.drain(..items.len() - NEWEST);
        }
        withhold(&mut value, &secrets);
        detail.insert(part.to_owned(), value);
    }
    let mut detail = Value::Object(detail);
    fit(&mut detail, &mut dropped);
    if !dropped.is_empty() {
        detail["dropped"] = Value::Object(dropped);
    }
    Ok(detail)
}

/// Cuts every string of `value`, at any depth, at `TEXT` bytes, and withholds each one that holds
/// one of `secrets` or a secret's shape: it crosses as null, and its object says `withheld`.
fn withhold(value: &mut Value, secrets: &[String]) {
    match value {
        Value::Array(items) => {
            for item in items {
                if let Value::String(text) = item
                    && secret_in(text, secrets)
                {
                    *item = json!({ "withheld": WITHHELD });
                    continue;
                }
                withhold(item, secrets);
            }
        }
        Value::Object(fields) => {
            let mut held = false;
            for (_, field) in fields.iter_mut() {
                match field {
                    Value::String(text) if secret_in(text, secrets) => {
                        *field = Value::Null;
                        held = true;
                    }
                    _ => withhold(field, secrets),
                }
            }
            if held {
                fields.insert("withheld".to_owned(), json!(WITHHELD));
            }
        }
        Value::String(text) => cut(text),
        _ => {}
    }
}

/// Bytes past the cut that the scan also reads, so a secret the cut splits is still seen whole.
const OVERLAP: usize = 512;

/// Whether `text` holds a secret within the part of it that crosses. The scan reads only the first
/// `TEXT` bytes and `OVERLAP` more, since the rest is cut: a long prompt costs no more than a short
/// one, inside the transaction that sends it.
fn secret_in(text: &str, secrets: &[String]) -> bool {
    let mut end = text.len().min(TEXT + OVERLAP);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    crate::doing::holds_secret(&text[..end], secrets)
}

fn cut(text: &mut String) {
    if text.len() <= TEXT {
        return;
    }
    let mut end = TEXT;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text.truncate(end);
    text.push_str(CUT);
}

/// Drops the oldest prompts, then checks, scores and waits, until `detail` serializes to at most
/// `MOST` bytes with room for `dropped`, and counts each list's drops there.
fn fit(detail: &mut Value, dropped: &mut Map<String, Value>) {
    let size = |value: &Value| serde_json::to_vec(value).map_or(0, |bytes| bytes.len());
    let mut total = size(detail) + MARGIN;
    for part in DROPS {
        let Some(Value::Array(items)) = detail.get_mut(part) else {
            continue;
        };
        let mut gone = 0;
        while total > MOST && !items.is_empty() {
            total -= size(&items.remove(0)) + 1;
            gone += 1;
        }
        if gone > 0 {
            let before = dropped.get(part).and_then(Value::as_u64).unwrap_or(0);
            dropped.insert(part.to_owned(), json!(before + gone));
        }
    }
}

/// Keeps the detail another runner sent, when this machine, `consumer`, wanted it.
pub(crate) fn received(
    tx: &Transaction,
    data: &Value,
    me: Option<&str>,
    consumer: &str,
    factory: &Factory,
) -> rusqlite::Result<()> {
    let runner = data["runner"]
        .as_str()
        .filter(|runner| me != Some(*runner) && factory.runners.contains_key(*runner));
    let (Some(runner), Some(key), Some(read)) =
        (runner, data["key"].as_str(), data["read"].as_str())
    else {
        return Ok(());
    };
    if data["to"] != consumer || read.parse::<Timestamp>().is_err() {
        return Ok(());
    }
    let kept = match (shaped(&data["detail"]), &data["reason"]) {
        (Some(detail), _) => detail,
        (_, Value::String(reason)) => {
            json!({ "reason": reason.chars().take(200).collect::<String>() })
        }
        _ => return Ok(()),
    };
    tx.execute(
        "INSERT INTO remote_task_details (runner, key, data, read, received)
         VALUES (?1, ?2, ?3, ?4, unixepoch('now'))
         ON CONFLICT (runner, key) DO UPDATE SET data = excluded.data, read = excluded.read,
           received = excluded.received
         WHERE julianday(remote_task_details.read) IS NULL
           OR julianday(excluded.read) >= julianday(remote_task_details.read)",
        params![runner, key, kept.to_string(), read],
    )?;
    Ok(())
}

/// A sent detail as this machine keeps it, or none when it is not one a runner sends: an object
/// under `MOST` bytes, with each list part a list of objects, the spend a number, and the drops
/// whole numbers. A part of another shape is left out.
fn shaped(detail: &Value) -> Option<Value> {
    let parts = detail.as_object()?;
    if detail.to_string().len() > MOST + MARGIN {
        return None;
    }
    let mut kept = Map::new();
    for part in DROPS {
        if let Some(Value::Array(items)) = parts.get(part)
            && items.iter().all(Value::is_object)
        {
            kept.insert(part.to_owned(), json!(items));
        }
    }
    if let Some(spent) = parts.get("spent_usd").filter(|spent| spent.is_number()) {
        kept.insert("spent_usd".to_owned(), spent.clone());
    }
    if let Some(Value::Object(dropped)) = parts.get("dropped") {
        let counts = dropped.iter().filter(|(_, count)| count.is_u64());
        let counts: Map<String, Value> = counts
            .map(|(part, count)| (part.clone(), count.clone()))
            .collect();
        kept.insert("dropped".to_owned(), Value::Object(counts));
    }
    Some(Value::Object(kept))
}

/// Deletes the details this machine kept of tasks no runner posts any more, and those it received
/// more than `KEPT` ago, in the hourly prune.
pub(crate) fn prune(db: &Connection) -> rusqlite::Result<usize> {
    db.execute(
        "DELETE FROM remote_task_details WHERE received < unixepoch('now') - ?1
           OR NOT EXISTS (SELECT 1 FROM remote_task_posts AS posts
                          WHERE posts.runner = remote_task_details.runner
                            AND posts.key = remote_task_details.key)",
        [KEPT],
    )
}

/// What this machine can show of runner `runner`'s task `key` past its post, and whether a page
/// read should want it again.
#[derive(Debug)]
pub(crate) struct Kept {
    /// The detail it keeps, with `read`, when the runner read it, or null.
    pub(crate) detail: Value,
    /// What the page says of it: `off`, `older` (the runner's release sends none), `away`,
    /// `fetching` or `kept`.
    pub(crate) state: &'static str,
    /// Whether a want should go now.
    pub(crate) due: bool,
}

/// What this machine keeps of runner `runner`'s task `key`'s detail, at `now`, when its factory
/// sets the key, `on`.
pub(crate) fn kept(
    db: &Connection,
    on: bool,
    runner: &str,
    key: &str,
    now: Timestamp,
) -> rusqlite::Result<Kept> {
    let found = db
        .query_row(
            "SELECT data, read, received FROM remote_task_details WHERE runner = ?1 AND key = ?2",
            params![runner, key],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)?,
                ))
            },
        )
        .optional()?;
    let (mut detail, received) = match found {
        Some((data, read, received)) => {
            let mut detail: Value = serde_json::from_str(&data).unwrap_or_else(|_| json!({}));
            detail["read"] = json!(read);
            (detail, Some(received))
        }
        None => (Value::Null, None),
    };
    let state = if !on {
        detail = Value::Null;
        "off"
    } else if !super::wants::has(db, runner, FEATURE)? {
        // A runner that turned its key off, or runs an older release, sends no more: what it
        // sent before is not shown as if it were current.
        detail = Value::Null;
        "older"
    } else if quiet(db, runner, now)? {
        "away"
    } else if received.is_some() {
        "kept"
    } else {
        "fetching"
    };
    // `received` is this machine's clock, not the log's.
    let wall = priory_runtime::clock::wall().as_second();
    let due = matches!(state, "kept" | "fetching")
        && received.is_none_or(|received| wall - received >= AGAIN);
    Ok(Kept { detail, state, due })
}

/// Whether runner `runner` was last alive more than `GAP` before `now`, or never: a want would go
/// unanswered.
pub(crate) fn quiet(db: &Connection, runner: &str, now: Timestamp) -> rusqlite::Result<bool> {
    let alive = db
        .query_row(
            "SELECT alive FROM leases WHERE runner = ?1",
            [runner],
            |row| row.get::<_, i64>(0),
        )
        .optional()?
        .and_then(|second| Timestamp::from_second(second).ok());
    Ok(alive.is_none_or(|alive| now.duration_since(alive) > GAP))
}

/// Puts a detail this machine keeps on `task`, another runner's task as its post shows it: each
/// part over the post's, and `detail` with its state and `read`.
pub(crate) fn attach(task: &mut Value, kept: Kept) {
    let Kept { detail, state, .. } = kept;
    if let Value::Object(parts) = &detail
        && parts.get("reason").is_none()
    {
        for part in PARTS {
            if let Some(value) = parts.get(part) {
                task[part] = value.clone();
            }
        }
    }
    task["detail"] = json!({
        "state": state,
        "read": detail["read"],
        "reason": detail["reason"],
        "dropped": detail["dropped"],
    });
}

#[cfg(test)]
mod tests;
