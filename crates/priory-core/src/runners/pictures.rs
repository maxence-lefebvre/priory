//! Another runner's ask pictures: its post names each picture's hash and no bytes. A machine whose
//! page shows one wants its bytes over the log, the owner sends them in parts, and that machine
//! keeps a copy once the bytes match the post (docs/daemon/asks.md#another-runners-pictures).

use super::{GAP, addressed, send, stamped};
use base64ct::{Base64, Encoding};
use jiff::Timestamp;
use priory_factory::factory::Factory;
use priory_intake::intake::{PICTURE_SENT as SENT, PICTURE_WANTED as WANTED};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

/// The key of a mirrored ask that holds the pictures its post named.
pub(super) const POSTED: &str = "posted_pictures";
/// The most base64 one part holds. A release that reads 100 messages a pass then reads at most
/// 1.7 MB in one, which a 4 Mbit/s link carries within the log's 10 second timeout.
const PART: usize = 16 * 1024;
/// The bytes one part carries: base64 makes 3 bytes 4 characters.
const RAW: usize = PART / 4 * 3;
/// The most parts one picture takes: 10 MB, the limit of a file.
const PARTS: i64 = (crate::evidence::MOST_BYTES as usize).div_ceil(RAW) as i64;
/// The most parts a runner queues in a second, after every other message it sends: 128 KB, so a
/// reader meets at most a few parts before an answer or a say.
const BATCH: i64 = 8;
/// Seconds that parts, wants and sends wait for the rest before they go.
const STALE: i64 = 3600;
/// Seconds after a send to one desk ends before that desk gets the same picture again.
const RESEND: i64 = 120;
/// Seconds a refusal shows before a page fetches the picture again.
const REFUSED: i64 = 600;
/// Seconds between two wants of the same picture from one machine.
pub(crate) const AGAIN: i64 = 60;
/// The most bytes of one ask's images a view wants before a page reads them: about 21 seconds of
/// the owner's pace, so ten such asks in a minute still reach it within 4 minutes.
const EARLY: i64 = 2 * 1024 * 1024;
/// The longest reason an owner gives for sending no bytes.
const REASON: usize = 200;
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
    let shown = listed(posted).map(|picture| {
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

/// The pictures a post names, at most the 20 a task holds: a longer list is one no runner posts.
fn listed(posted: &Value) -> impl Iterator<Item = &Value> {
    posted
        .as_array()
        .into_iter()
        .flatten()
        .take(crate::pictures::MOST)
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
        listed(&posted)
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
    /// Nothing yet: a want fetches it. This machine holds `held` of its `parts`, 0 of 0 before
    /// the first part.
    Missing { held: i64, parts: i64 },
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
    // A refusal older than `REFUSED` shows no more, so a page fetches the picture again.
    let kept = db
        .query_row(
            "SELECT media, bytes, reason FROM remote_pictures WHERE runner = ?1 AND sha256 = ?2
             AND (bytes IS NOT NULL OR fetched > ?3 - ?4)",
            params![runner, sha256, now.as_second(), REFUSED],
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
    let (held, parts) = db.query_row(
        "SELECT count(*), coalesce(max(parts), 0) FROM remote_picture_parts
         WHERE runner = ?1 AND sha256 = ?2",
        params![runner, sha256],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    Ok(Some(match alive {
        Some(alive) if now.duration_since(alive) <= GAP => Copy::Missing { held, parts },
        Some(alive) => Copy::Away(alive.to_string()),
        None => Copy::Away("never".to_owned()),
    }))
}

/// Picture `n` of runner `runner`'s ask `ask`, whose bytes hash to `sha256`.
#[derive(Debug, Clone)]
pub struct Want {
    pub runner: String,
    pub ask: i64,
    pub n: i64,
    pub sha256: String,
}

/// The want of `want`'s bytes by `from`, this machine's log consumer. Wants within the same minute
/// share one call, so the log holds each once.
pub fn wanted_message(from: &str, want: &Want, now: Timestamp) -> herdr_bus::Message {
    let minute = now.as_second() / AGAIN;
    let call = uuid::Uuid::new_v5(&IDS, format!("{from} {minute}").as_bytes());
    let data = json!({ "ask": want.ask, "n": want.n, "sha256": want.sha256, "from": from });
    let subject = format!("{}:{}", want.runner, want.ask);
    addressed(WANTED, &want.runner, &subject, data, Some(call))
}

/// Reads a want: this machine notes its own, so it keeps the parts that follow, and the owner, when
/// this is runner `me`, starts a send to the desk that wants it.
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
        return match data["from"]
            .as_str()
            .filter(|from| desk(from, runner, factory))
        {
            Some(desk) => start(tx, runner, ask, n, sha256, desk),
            None => Ok(()),
        };
    }
    if data["from"] == consumer {
        note(tx, runner, sha256)?;
    }
    Ok(())
}

/// Notes that this machine wanted runner `runner`'s picture `sha256`, so it keeps the parts that
/// follow.
fn note(db: &Connection, runner: &str, sha256: &str) -> rusqlite::Result<()> {
    db.execute(
        "INSERT INTO remote_picture_wants (runner, sha256, wanted)
         VALUES (?1, ?2, unixepoch('now'))
         ON CONFLICT (runner, sha256) DO UPDATE SET wanted = excluded.wanted",
        params![runner, sha256],
    )?;
    Ok(())
}

/// The images a view wants as soon as it reads their ask's post, so a person who opens the ask
/// finds them here: for each open ask, the first images up to `EARLY` bytes that this machine has
/// no copy or showing refusal of, did not want in the last `AGAIN` seconds, and whose runner is
/// alive. A video waits for Play video, and the rest for a page.
pub(crate) fn early(db: &Connection, now: Timestamp) -> rusqlite::Result<Vec<Want>> {
    let mut statement = db.prepare(
        "SELECT runner, ask FROM remote_asks WHERE json_extract(data, '$.state') = 'open'
         AND json_extract(data, '$.posted_pictures') IS NOT NULL ORDER BY runner, ask",
    )?;
    let asks = statement
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut wants = Vec::new();
    for (runner, ask) in asks {
        let Some(posted) = posted_of(db, &runner, ask)? else {
            continue;
        };
        let mut left = EARLY;
        for picture in listed(&posted).filter(|picture| picture["kind"] == "image") {
            left -= picture["bytes"].as_i64().unwrap_or(EARLY + 1);
            if left < 0 {
                break;
            }
            let (Some(n), Some(sha256)) = (picture["n"].as_i64(), picture["sha256"].as_str())
            else {
                continue;
            };
            if wanted_lately(db, &runner, sha256)? {
                continue;
            }
            if let Some(Copy::Missing { .. }) = copy(db, &runner, ask, n, sha256, now)? {
                let sha256 = sha256.to_owned();
                wants.push(Want {
                    runner: runner.clone(),
                    ask,
                    n,
                    sha256,
                });
            }
        }
    }
    Ok(wants)
}

/// Notes that this machine wanted `wants`, as `early` gave them.
pub(crate) fn noted(db: &Connection, wants: &[Want]) -> rusqlite::Result<()> {
    for want in wants {
        note(db, &want.runner, &want.sha256)?;
    }
    Ok(())
}

fn wanted_lately(db: &Connection, runner: &str, sha256: &str) -> rusqlite::Result<bool> {
    Ok(db
        .query_row(
            "SELECT 1 FROM remote_picture_wants WHERE runner = ?1 AND sha256 = ?2
             AND wanted > unixepoch('now') - ?3",
            params![runner, sha256, AGAIN],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
}

/// Whether `from` is a desk runner `me` sends pictures, details and screens to: another runner's
/// daemon, or a view-only machine's.
pub(super) fn desk(from: &str, me: &str, factory: &Factory) -> bool {
    if let Some(viewer) = from.strip_prefix("priory.view.") {
        return !viewer.is_empty();
    }
    from.strip_prefix("priory.")
        .is_some_and(|runner| runner != me && factory.runners.contains_key(runner))
}

/// Starts a send of picture `n` of ask `ask` of runner `me` to `desk`, unless one is under way or
/// ended in the last `RESEND` seconds. When `me` no longer keeps those bytes, says why instead.
fn start(
    tx: &Transaction,
    me: &str,
    ask: i64,
    n: i64,
    sha256: &str,
    desk: &str,
) -> rusqlite::Result<()> {
    let now: i64 = tx.query_row("SELECT unixepoch('now')", [], |row| row.get(0))?;
    let under_way = tx
        .query_row(
            "SELECT 1 FROM picture_sends WHERE sha256 = ?1 AND desk = ?2
             AND (done IS NULL OR done > ?3 - ?4) AND started > ?3 - ?5",
            params![sha256, desk, now, RESEND, STALE],
            |_| Ok(()),
        )
        .optional()?;
    if under_way.is_some() {
        return Ok(());
    }
    let Some(len) = kept(tx, ask, n, sha256)? else {
        let reason = format!("{me} no longer keeps this picture");
        let data = json!({ "runner": me, "ask": ask, "n": n, "sha256": sha256, "reason": reason });
        let minute = now / AGAIN;
        let id = format!("picture/{me}/{sha256}/{desk}/gone/{minute}");
        return send(tx, &stamped(SENT, data, &id).subject(format!("{me}:{ask}")));
    };
    let parts = (len as usize).div_ceil(RAW).max(1) as i64;
    tx.execute(
        "INSERT OR REPLACE INTO picture_sends (sha256, desk, ask, n, parts, next, started, last, done)
         VALUES (?1, ?2, ?3, ?4, ?5, 0, ?6, 0, NULL)",
        params![sha256, desk, ask, n, parts, now],
    )?;
    Ok(())
}

/// The size of the bytes runner `me` keeps for picture `n` of its ask `ask`, when they hash to
/// `sha256` and show.
fn kept(tx: &Connection, ask: i64, n: i64, sha256: &str) -> rusqlite::Result<Option<i64>> {
    tx.query_row(
        "SELECT length(picture_bytes.bytes) FROM ask_pictures
         JOIN picture_bytes ON picture_bytes.sha256 = ask_pictures.sha256
         WHERE ask_pictures.ask = ?1 AND ask_pictures.n = ?2 AND ask_pictures.sha256 = ?3
           AND ask_pictures.reason IS NULL",
        params![ask, n, sha256],
        |row| row.get(0),
    )
    .optional()
}

/// Queues the next parts of runner `me`'s sends, the one with the fewest parts left first, so a
/// small picture does not wait behind a large ask's, but at least one of the oldest send, so small
/// ones that keep coming do not hold it past `STALE`: at most `BATCH` in a second,
/// and none while parts it queued before still wait for the log, so every other message it queues
/// goes first and a lost log does not pile parts up. `now` is the time it paces by.
pub(crate) fn pace(tx: &Transaction, me: &str, now: Timestamp) -> rusqlite::Result<()> {
    let now = now.as_second();
    let waiting = tx
        .query_row(
            "SELECT 1 FROM sends WHERE json_extract(message, '$.type') = ?1
             UNION ALL SELECT 1 FROM picture_sends WHERE last = ?2 LIMIT 1",
            params![SENT, now],
            |_| Ok(()),
        )
        .optional()?;
    if waiting.is_some() {
        return Ok(());
    }
    let sends = tx
        .prepare(
            "SELECT sha256, desk, ask, n, parts, next, started FROM picture_sends
             WHERE done IS NULL ORDER BY parts - next, started, desk",
        )?
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, i64>(3)?,
                row.get::<_, i64>(4)?,
                row.get::<_, i64>(5)?,
                row.get::<_, i64>(6)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let oldest = (0..sends.len()).min_by_key(|&at| (sends[at].6, &sends[at].1));
    let mut left = BATCH;
    for (at, (sha256, desk, ask, n, parts, mut next, started)) in sends.into_iter().enumerate() {
        let held = i64::from(oldest.is_some_and(|oldest| at < oldest));
        if left == 0 {
            break;
        }
        if left == held {
            continue;
        }
        if kept(tx, ask, n, &sha256)?.is_none() {
            tx.execute(
                "UPDATE picture_sends SET done = ?3, last = ?3 WHERE sha256 = ?1 AND desk = ?2",
                params![sha256, desk, now],
            )?;
            continue;
        }
        // One read of this tick's parts: each read of a blob loads it whole.
        let count = (left - held).min(parts - next);
        let pieces: Vec<u8> = tx.query_row(
            "SELECT substr(bytes, ?2, ?3) FROM picture_bytes WHERE sha256 = ?1",
            params![sha256, next * RAW as i64 + 1, count * RAW as i64],
            |row| row.get(0),
        )?;
        // An empty file still takes its one, empty part.
        let chunks: Vec<&[u8]> = match pieces.is_empty() {
            true => vec![&[]],
            false => pieces.chunks(RAW).collect(),
        };
        for piece in chunks {
            let data = json!({
                "runner": me, "ask": ask, "n": n, "sha256": sha256, "part": next,
                "parts": parts, "body": Base64::encode_string(piece),
            });
            let id = format!("picture/{me}/{sha256}/{desk}/{started}/{next}");
            send(tx, &stamped(SENT, data, &id).subject(format!("{me}:{ask}")))?;
            next += 1;
            left -= 1;
        }
        // Bytes shorter than the post said end the send at what they hold.
        if pieces.len() < (count as usize) * RAW {
            next = parts;
        }
        tx.execute(
            "UPDATE picture_sends SET next = ?3, last = ?4,
               done = CASE WHEN ?3 >= parts THEN ?4 END
             WHERE sha256 = ?1 AND desk = ?2",
            params![sha256, desk, next, now],
        )?;
    }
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
    if let (Some(runner), Some(sha256), Some(reason)) =
        (runner, data["sha256"].as_str(), data["reason"].as_str())
    {
        prune(tx)?;
        if !wants(tx, runner, sha256)? {
            return Ok(());
        }
        let reason: String = reason.chars().take(REASON).collect();
        return refuse(tx, runner, sha256, &reason);
    }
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
    if !wants(tx, runner, sha256)? {
        return Ok(());
    }
    // Each part holds at most `PART`, so `PARTS` bounds the whole; the decoded file is checked too.
    if parts > PARTS {
        let reason = format!("the file {runner} sent is over the limit of 10 MB");
        return refuse(tx, runner, sha256, &reason);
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

/// Whether this machine wants runner `runner`'s picture `sha256`: it asked, and holds neither a
/// copy nor a refusal that still shows.
fn wants(tx: &Connection, runner: &str, sha256: &str) -> rusqlite::Result<bool> {
    Ok(tx
        .query_row(
            "SELECT 1 FROM remote_picture_wants WHERE runner = ?1 AND sha256 = ?2
             AND NOT EXISTS (SELECT 1 FROM remote_pictures WHERE runner = ?1 AND sha256 = ?2
               AND (bytes IS NOT NULL OR fetched > unixepoch('now') - ?3))",
            params![runner, sha256, REFUSED],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
}

/// Keeps why runner `runner`'s picture `sha256` shows none here, for `REFUSED` seconds.
fn refuse(tx: &Transaction, runner: &str, sha256: &str, reason: &str) -> rusqlite::Result<()> {
    tx.execute(
        "INSERT OR REPLACE INTO remote_pictures (runner, sha256, reason, fetched)
         VALUES (?1, ?2, ?3, unixepoch('now'))",
        params![runner, sha256, reason],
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

/// Drops the parts and wants that waited longer than `STALE`, the sends that ended `RESEND`
/// seconds ago or began `STALE` seconds ago, and the refusals older than `REFUSED`.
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
        "DELETE FROM picture_sends
         WHERE done < unixepoch('now') - ?1 OR started < unixepoch('now') - ?2",
        params![RESEND, STALE],
    )?;
    db.execute(
        "DELETE FROM remote_pictures WHERE bytes IS NULL AND fetched < unixepoch('now') - ?1",
        [REFUSED],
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
        for picture in listed(&posted) {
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
        for picture in self::listed(&listed[POSTED]) {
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
