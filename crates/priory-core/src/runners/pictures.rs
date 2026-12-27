//! Another runner's ask pictures: its post names each picture's hash and no bytes. A machine whose
//! page shows one wants its bytes over the log, the owner sends them in parts, and that machine
//! keeps a copy once the bytes match the post (docs/daemon/asks.md#another-runners-pictures).

use super::{GAP, Unsent, send, send_to, stamped};
use base64ct::{Base64, Encoding};
use jiff::Timestamp;
use priory_factory::factory::{EventLog, Factory};
use priory_intake::intake::{PICTURE_SENT as SENT, PICTURE_WANTED as WANTED};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

/// The key of a mirrored ask that holds the pictures its post named.
pub(super) const POSTED: &str = "posted_pictures";
/// The most base64 one part holds, which keeps the message under 64 KB like the log's posts.
const PART: usize = 60 * 1024;
/// The longest base64 of one picture: 10 MB, the limit of a file.
const ENCODED: usize = (crate::evidence::MOST_BYTES as usize).div_ceil(3) * 4;
/// The most parts one picture takes.
const PARTS: i64 = ENCODED.div_ceil(PART) as i64;
/// Seconds that parts and wants wait for the rest before they go.
const STALE: i64 = 3600;
/// Seconds before a runner sends the same picture again.
const RESEND: i64 = 600;
/// Seconds between two wants of the same picture from one machine.
const AGAIN: i64 = 60;
const IDS: uuid::Uuid = uuid::Uuid::from_u128(0x3c51_9a0e_77d2_4b8f_a6e4_1d0b_5f2c_8e91);

/// The pictures of a local ask's listing as its post carries them: each with its place `n` and the
/// hash of its bytes in place of the address that serves them.
pub(super) fn posted(listed: &Value) -> Option<Value> {
    let pictures = listed["pictures"].as_array()?;
    let posted = pictures.iter().enumerate().map(|(at, picture)| {
        let mut picture = picture.clone();
        let url = picture
            .as_object_mut()
            .and_then(|fields| fields.remove("url"));
        let (n, sha256) = url
            .as_ref()
            .and_then(Value::as_str)
            .and_then(|url| url.split_once("/pictures/"))
            .and_then(|(_, rest)| rest.split_once("?v="))
            .map_or((at as i64, None), |(n, sha256)| {
                (n.parse().unwrap_or(at as i64), Some(sha256.to_owned()))
            });
        picture["n"] = json!(n);
        picture["sha256"] = json!(sha256);
        picture
    });
    Some(Value::Array(posted.collect()))
}

/// The pictures runner `runner`'s ask `ask` posted, as this machine lists them: each with the
/// address that serves this machine's copy, or why it shows none.
pub(super) fn shown(runner: &str, ask: i64, posted: &Value) -> Value {
    let shown = posted.as_array().into_iter().flatten().map(|picture| {
        let mut picture = picture.clone();
        let Some(fields) = picture.as_object_mut() else {
            return picture;
        };
        let n = fields.remove("n").and_then(|n| n.as_i64());
        let sha256 = fields.remove("sha256");
        let url = match (n, sha256.as_ref().and_then(Value::as_str)) {
            (Some(n), Some(sha256)) if fields.get("reason").is_none_or(Value::is_null) => {
                json!(format!("/api/asks/{runner}:{ask}/pictures/{n}?v={sha256}"))
            }
            _ => Value::Null,
        };
        fields.insert("url".to_owned(), url);
        picture
    });
    Value::Array(shown.collect())
}

/// The pictures runner `runner`'s ask `ask` posted, as `shown` lists them, or null when its post
/// named none, as an older runner's does.
pub(super) fn mirrored(db: &Connection, runner: &str, ask: i64) -> rusqlite::Result<Value> {
    Ok(posted_of(db, runner, ask)?.map_or(Value::Null, |posted| shown(runner, ask, &posted)))
}

fn posted_of(db: &Connection, runner: &str, ask: i64) -> rusqlite::Result<Option<Value>> {
    let found = db
        .query_row(
            "SELECT json_extract(data, '$.posted_pictures') FROM remote_asks
             WHERE runner = ?1 AND ask = ?2",
            params![runner, ask],
            |row| row.get::<_, Option<String>>(0),
        )
        .optional()?
        .flatten();
    Ok(found.and_then(|text| serde_json::from_str(&text).ok()))
}

/// Picture `n` of ask `ask`, as its post names it, when its hash is `sha256` and it shows.
fn named(
    db: &Connection,
    runner: &str,
    ask: i64,
    n: i64,
    sha256: &str,
) -> rusqlite::Result<Option<Value>> {
    Ok(posted_of(db, runner, ask)?.and_then(|posted| {
        posted
            .as_array()?
            .iter()
            .find(|picture| {
                picture["n"] == n && picture["sha256"] == sha256 && picture["reason"].is_null()
            })
            .cloned()
    }))
}

/// What this machine has of a picture another runner's ask shows.
#[derive(Debug, PartialEq)]
pub enum Copy {
    /// The copy's type and bytes.
    Kept(String, Vec<u8>),
    /// Why the bytes that runner sent show none here.
    Refused(String),
    /// That runner was last seen at this time, or never, more than 3 minutes ago: nobody can
    /// fetch the bytes now.
    Away(String),
    /// Nothing yet: a want fetches it.
    Missing,
}

/// What this machine has of picture `n` of runner `runner`'s ask `ask`, when the post names it with
/// hash `sha256`. None when the post does not name it, or names other bytes.
pub fn copy(
    db: &Connection,
    runner: &str,
    ask: i64,
    n: i64,
    sha256: &str,
    now: Timestamp,
) -> rusqlite::Result<Option<Copy>> {
    if named(db, runner, ask, n, sha256)?.is_none() {
        return Ok(None);
    }
    let kept = db
        .query_row(
            "SELECT media, bytes, reason FROM remote_pictures WHERE runner = ?1 AND sha256 = ?2",
            params![runner, sha256],
            |row| {
                Ok((
                    row.get::<_, Option<String>>(0)?,
                    row.get::<_, Option<Vec<u8>>>(1)?,
                    row.get::<_, Option<String>>(2)?,
                ))
            },
        )
        .optional()?;
    match kept {
        Some((Some(media), Some(bytes), None)) => return Ok(Some(Copy::Kept(media, bytes))),
        Some((_, _, Some(reason))) => return Ok(Some(Copy::Refused(reason))),
        _ => {}
    }
    let alive = db
        .query_row(
            "SELECT alive FROM leases WHERE runner = ?1",
            [runner],
            |row| row.get::<_, i64>(0),
        )
        .optional()?
        .and_then(|second| Timestamp::from_second(second).ok());
    Ok(Some(match alive {
        Some(alive) if now.duration_since(alive) <= GAP => Copy::Missing,
        Some(alive) => Copy::Away(alive.to_string()),
        None => Copy::Away("never".to_owned()),
    }))
}

/// Publishes that `from`, this machine's log consumer, wants the bytes of picture `n` of runner
/// `runner`'s ask `ask`. Wants within the same minute share one message id, which the log holds
/// once.
pub fn want(
    log: &EventLog,
    from: &str,
    runner: &str,
    ask: i64,
    n: i64,
    sha256: &str,
    now: Timestamp,
) -> Result<(), Unsent> {
    let minute = now.as_second() / AGAIN;
    let call = uuid::Uuid::new_v5(&IDS, format!("{from} {minute}").as_bytes());
    let data = json!({ "ask": ask, "n": n, "sha256": sha256, "from": from });
    send_to(
        log,
        WANTED,
        runner,
        &format!("{runner}:{ask}"),
        data,
        Some(call),
    )
    .map(drop)
}

/// Reads a want: this machine notes its own, so it keeps the parts that follow, and the owner, when
/// this is runner `me`, sends the bytes unless it sent them in the last 10 minutes.
pub(crate) fn wanted(
    tx: &Transaction,
    data: &Value,
    me: Option<&str>,
    consumer: &str,
    factory: &Factory,
) -> rusqlite::Result<()> {
    let (Some(runner), Some(ask), Some(n), Some(sha256)) = (
        data["runner"].as_str(),
        data["ask"].as_i64(),
        data["n"].as_i64(),
        data["sha256"].as_str(),
    ) else {
        return Ok(());
    };
    if !factory.runners.contains_key(runner) {
        return Ok(());
    }
    if me == Some(runner) {
        return sent(tx, runner, ask, n, sha256);
    }
    if data["from"] == consumer {
        tx.execute(
            "INSERT INTO remote_picture_wants (runner, sha256, wanted)
             VALUES (?1, ?2, unixepoch('now'))
             ON CONFLICT (runner, sha256) DO UPDATE SET wanted = excluded.wanted",
            params![runner, sha256],
        )?;
    }
    Ok(())
}

/// Queues the bytes of picture `n` of ask `ask` of runner `me` in parts, when it still keeps
/// those bytes and did not send them in the last `RESEND` seconds.
fn sent(tx: &Transaction, me: &str, ask: i64, n: i64, sha256: &str) -> rusqlite::Result<()> {
    let recent = tx
        .query_row(
            "SELECT 1 FROM picture_sends WHERE sha256 = ?1 AND sent > unixepoch('now') - ?2",
            params![sha256, RESEND],
            |_| Ok(()),
        )
        .optional()?;
    if recent.is_some() {
        return Ok(());
    }
    let bytes = tx
        .query_row(
            "SELECT picture_bytes.bytes FROM ask_pictures
             JOIN picture_bytes ON picture_bytes.sha256 = ask_pictures.sha256
             WHERE ask_pictures.ask = ?1 AND ask_pictures.n = ?2 AND ask_pictures.sha256 = ?3
               AND ask_pictures.reason IS NULL",
            params![ask, n, sha256],
            |row| row.get::<_, Vec<u8>>(0),
        )
        .optional()?;
    let Some(bytes) = bytes else {
        return Ok(());
    };
    let now: i64 = tx.query_row("SELECT unixepoch('now')", [], |row| row.get(0))?;
    let encoded = Base64::encode_string(&bytes);
    let pieces: Vec<&str> = encoded
        .as_bytes()
        .chunks(PART)
        .map(|piece| std::str::from_utf8(piece).expect("base64 is ASCII"))
        .collect();
    for (part, body) in pieces.iter().enumerate() {
        let data = json!({
            "runner": me, "ask": ask, "n": n, "sha256": sha256, "part": part,
            "parts": pieces.len(), "body": body,
        });
        let message = stamped(SENT, data, &format!("picture/{me}/{sha256}/{now}/{part}"));
        send(tx, &message.subject(format!("{me}:{ask}")))?;
    }
    tx.execute(
        "INSERT INTO picture_sends (sha256, sent) VALUES (?1, ?2)
         ON CONFLICT (sha256) DO UPDATE SET sent = excluded.sent",
        params![sha256, now],
    )?;
    Ok(())
}

/// Keeps one part of a picture this machine wants from another runner, and once every part is
/// there, keeps the copy when its bytes match the post, or why they show none. A part this machine
/// did not want, of a picture it already holds, or past the limits, is dropped.
pub(crate) fn received(
    tx: &Transaction,
    data: &Value,
    me: Option<&str>,
    factory: &Factory,
) -> rusqlite::Result<()> {
    let runner = data["runner"]
        .as_str()
        .filter(|runner| me != Some(*runner) && factory.runners.contains_key(*runner));
    let (Some(runner), Some(ask), Some(n), Some(sha256), Some(part), Some(parts), Some(body)) = (
        runner,
        data["ask"].as_i64(),
        data["n"].as_i64(),
        data["sha256"].as_str(),
        data["part"].as_i64(),
        data["parts"].as_i64(),
        data["body"].as_str(),
    ) else {
        return Ok(());
    };
    if !(0..parts).contains(&part) || body.len() > PART {
        return Ok(());
    }
    prune(tx)?;
    let wanted = tx
        .query_row(
            "SELECT 1 FROM remote_picture_wants WHERE runner = ?1 AND sha256 = ?2
             AND NOT EXISTS (SELECT 1 FROM remote_pictures WHERE runner = ?1 AND sha256 = ?2)",
            params![runner, sha256],
            |_| Ok(()),
        )
        .optional()?;
    if wanted.is_none() {
        return Ok(());
    }
    // Each part holds at most `PART`, so `PARTS` bounds the whole; the decoded file is checked too.
    if parts > PARTS {
        let reason = format!("the file {runner} sent is over the limit of 10 MB");
        tx.execute(
            "INSERT OR REPLACE INTO remote_pictures (runner, sha256, reason, fetched)
             VALUES (?1, ?2, ?3, unixepoch('now'))",
            params![runner, sha256, reason],
        )?;
        return forget(tx, runner, sha256);
    }
    tx.execute(
        "INSERT OR IGNORE INTO remote_picture_parts (runner, sha256, part, parts, body, received)
         VALUES (?1, ?2, ?3, ?4, ?5, unixepoch('now'))",
        params![runner, sha256, part, parts, body],
    )?;
    let held: i64 = tx.query_row(
        "SELECT count(*) FROM remote_picture_parts
         WHERE runner = ?1 AND sha256 = ?2 AND parts = ?3",
        params![runner, sha256, parts],
        |row| row.get(0),
    )?;
    if held != parts {
        return Ok(());
    }
    let bodies = tx
        .prepare(
            "SELECT body FROM remote_picture_parts
             WHERE runner = ?1 AND sha256 = ?2 AND parts = ?3 ORDER BY part",
        )?
        .query_map(params![runner, sha256, parts], |row| {
            row.get::<_, String>(0)
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    if bodies.len() as i64 != parts {
        return Ok(());
    }
    let Some(posted) = named(tx, runner, ask, n, sha256)? else {
        return forget(tx, runner, sha256);
    };
    let checked = match Base64::decode_vec(&bodies.concat()) {
        Ok(bytes) => {
            let task = task_of(tx, runner, ask)?;
            let held = room(tx, runner, ask, task, sha256)?;
            crate::pictures::copied(
                &bytes,
                runner,
                (sha256, posted["media"].as_str()),
                held,
                task.is_some(),
            )
            .map(|media| (media, bytes))
        }
        Err(_) => Err(format!("the bytes {runner} sent are not base64")),
    };
    let (media, bytes, reason) = match checked {
        Ok((media, bytes)) => (Some(media), Some(bytes), None),
        Err(reason) => (None, None, Some(reason)),
    };
    tx.execute(
        "INSERT OR REPLACE INTO remote_pictures (runner, sha256, media, bytes, reason, fetched)
         VALUES (?1, ?2, ?3, ?4, ?5, unixepoch('now'))",
        params![runner, sha256, media, bytes, reason],
    )?;
    forget(tx, runner, sha256)
}

/// Drops the parts and the want of a picture.
fn forget(tx: &Transaction, runner: &str, sha256: &str) -> rusqlite::Result<()> {
    for table in ["remote_picture_parts", "remote_picture_wants"] {
        tx.execute(
            &format!("DELETE FROM {table} WHERE runner = ?1 AND sha256 = ?2"),
            params![runner, sha256],
        )?;
    }
    Ok(())
}

/// Drops the parts and wants that waited longer than `STALE`, and the sends older than `RESEND`.
fn prune(db: &Connection) -> rusqlite::Result<()> {
    db.execute(
        "DELETE FROM remote_picture_parts WHERE received < unixepoch('now') - ?1",
        [STALE],
    )?;
    db.execute(
        "DELETE FROM remote_picture_wants WHERE wanted < unixepoch('now') - ?1",
        [STALE],
    )?;
    db.execute(
        "DELETE FROM picture_sends WHERE sent < unixepoch('now') - ?1",
        [RESEND],
    )?;
    Ok(())
}

/// The task of runner `runner`'s ask `ask`, by its number on that runner, or None outside a task.
fn task_of(db: &Connection, runner: &str, ask: i64) -> rusqlite::Result<Option<i64>> {
    Ok(db
        .query_row(
            "SELECT json_extract(data, '$.task') FROM remote_asks WHERE runner = ?1 AND ask = ?2",
            params![runner, ask],
            |row| row.get::<_, Option<i64>>(0),
        )
        .optional()?
        .flatten())
}

/// What the copies of the other pictures of `task`, or of the outside ask `ask`, take: each file
/// once, by its hash, with its size.
fn room(
    db: &Connection,
    runner: &str,
    ask: i64,
    task: Option<i64>,
    sha256: &str,
) -> rusqlite::Result<HashMap<String, u64>> {
    let asks = db
        .prepare(
            "SELECT json_extract(data, '$.posted_pictures') FROM remote_asks
             WHERE runner = ?1 AND (ask = ?2 OR json_extract(data, '$.task') = ?3)",
        )?
        .query_map(params![runner, ask, task], |row| {
            row.get::<_, Option<String>>(0)
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut hashes = HashSet::new();
    for posted in asks.into_iter().flatten() {
        let posted: Value = serde_json::from_str(&posted).unwrap_or_default();
        for picture in posted.as_array().into_iter().flatten() {
            if let Some(other) = picture["sha256"].as_str()
                && other != sha256
            {
                hashes.insert(other.to_owned());
            }
        }
    }
    let mut held = HashMap::new();
    for hash in hashes {
        let len = db
            .query_row(
                "SELECT length(bytes) FROM remote_pictures
                 WHERE runner = ?1 AND sha256 = ?2 AND bytes IS NOT NULL",
                params![runner, hash],
                |row| row.get::<_, i64>(0),
            )
            .optional()?;
        if let Some(len) = len {
            held.insert(hash, len as u64);
        }
    }
    Ok(held)
}

/// Drops each copy no mirrored ask still keeps, by the times its post says: an ask closed 30 days
/// ago, and an outside ask still open after 90 days, as the owner drops its own bytes.
pub(crate) fn sweep(db: &Connection, now: Timestamp) -> rusqlite::Result<()> {
    prune(db)?;
    let asks = db
        .prepare("SELECT runner, data FROM remote_asks")?
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut kept = HashSet::new();
    let days = |days: u32| jiff::SignedDuration::from_hours(24 * i64::from(days));
    let older = |time: &Value, limit: jiff::SignedDuration| {
        time.as_str()
            .and_then(|time| time.parse::<Timestamp>().ok())
            .is_some_and(|time| now.duration_since(time) > limit)
    };
    for (runner, data) in asks {
        let listed: Value = serde_json::from_str(&data).unwrap_or_default();
        let gone = match listed["state"].as_str() {
            Some("open") => {
                listed["task"].is_null()
                    && older(&listed["since"], days(crate::pictures::OPEN_DAYS))
            }
            _ => {
                let closed = [
                    &listed["answered_at"],
                    &listed["withdrawn_at"],
                    &listed["since"],
                ]
                .into_iter()
                .find(|time| time.is_string())
                .unwrap_or(&Value::Null);
                older(closed, days(crate::evidence::KEPT_DAYS))
            }
        };
        if gone {
            continue;
        }
        for picture in listed[POSTED].as_array().into_iter().flatten() {
            if let Some(sha256) = picture["sha256"].as_str() {
                kept.insert((runner.clone(), sha256.to_owned()));
            }
        }
    }
    let copies = db
        .prepare("SELECT runner, sha256 FROM remote_pictures")?
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for copy in copies {
        if !kept.contains(&copy) {
            db.execute(
                "DELETE FROM remote_pictures WHERE runner = ?1 AND sha256 = ?2",
                params![copy.0, copy.1],
            )?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
