//! Another runner's live screen: a machine whose page shows the run wants it over the log, and its
//! runner reads it as its own server does and sends it to that machine alone
//! (docs/daemon/runners.md#another-runners-screen).

use super::{addressed, send, stamped};
use herdr_bus::Message;
use jiff::Timestamp;
use priory_factory::factory::Factory;
use priory_intake::intake::{SCREEN_SENT as SENT, SCREEN_WANTED as WANTED};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::{Value, json};

/// What a runner names in its alive message's `features` when its factory sets
/// `[log] task_screens`: it answers a want of its live runs' screens.
pub(crate) const FEATURE: &str = "run-screens";
/// Seconds between two wants of the same run's screen from one machine.
pub(crate) const AGAIN: i64 = 10;
/// Seconds a want waits for its answer: an older one, read late, gets none.
const FRESH: i64 = 60;
/// Seconds a runner keeps a want, and a machine another runner's screen.
const KEEP: i64 = 600;
/// The most bytes a screen's lines take: past that, its top rows go.
const MOST: usize = 48 * 1024;
/// The most screens one pass reads, so a pass never waits long on tmux.
const PASS: i64 = 4;
const IDS: uuid::Uuid = uuid::Uuid::from_u128(0x41a7_e3c9_0b2d_4e86_9f15_c8d2_7a60_3b1e);

/// Whether this factory's runners send and want screens.
pub(crate) fn on(factory: &Factory) -> bool {
    factory.log().task_screens
}

/// The want of runner `runner`'s run `run`'s screen by `from`, this machine's log consumer. Wants
/// within the same `AGAIN` seconds share one id, which the log holds once.
pub(crate) fn want(from: &str, runner: &str, run: i64, now: Timestamp) -> Message {
    let window = now.as_second() / AGAIN;
    let call = uuid::Uuid::new_v5(&IDS, format!("{from} {window}").as_bytes());
    let data = json!({ "run": run, "from": from });
    addressed(WANTED, runner, &format!("{runner}:{run}"), data, Some(call))
}

/// Reads a want: runner `me`, when the want names it and its factory sets the key, notes it, and
/// its next pass reads the screen and sends it. A want older than `FRESH`, read late, gets none.
pub(crate) fn wanted(
    tx: &Transaction,
    message: &Message,
    me: Option<&str>,
    factory: &Factory,
) -> rusqlite::Result<()> {
    let data = &message.data;
    let (Some(me), Some(run), Some(desk)) = (me, data["run"].as_i64(), data["from"].as_str())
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
    tx.execute(
        "INSERT INTO screen_wants (run, desk, wanted) VALUES (?1, ?2, ?3)
         ON CONFLICT (run, desk) DO UPDATE SET wanted = excluded.wanted",
        params![run, desk, now.as_second()],
    )?;
    Ok(())
}

/// Reads the screen of each run a desk wants and sends it, at most `PASS` a pass: as its hash
/// alone when that desk has it, or why there is none. It hides the secrets its own server hides.
pub(crate) fn answer(
    db: &mut Connection,
    me: &str,
    factory: &Factory,
    now: Timestamp,
) -> rusqlite::Result<()> {
    if !on(factory) {
        return Ok(());
    }
    db.execute(
        "DELETE FROM screen_wants WHERE wanted < ?1",
        [now.as_second() - KEEP],
    )?;
    let due = db
        .prepare(
            "SELECT run, desk, hash FROM screen_wants WHERE sent IS NULL OR sent < wanted
             ORDER BY wanted LIMIT ?1",
        )?
        .query_map([PASS], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<String>>(2)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    if due.is_empty() {
        return Ok(());
    }
    let secrets = crate::screen::secrets(&factory.secret_envs());
    for (run, desk, had) in due {
        // The read waits on tmux, so it runs outside the transaction that sends it.
        let read = crate::screen::read(db, &crate::state::Attach::Run(run), &secrets, 0);
        let taken = priory_runtime::clock::wall();
        let mut sent = json!({ "runner": me, "run": run, "to": desk, "taken": taken.to_string() });
        // Redaction joins only rows the pane wrapped: a secret an application broke across rows
        // itself shows whole once the rows are joined, so such a screen goes as its reason alone.
        let read = read.and_then(|screen| match split_secret(&screen, &secrets) {
            true => Err(crate::screen::Unread::Unreadable(SPLIT.to_owned())),
            false => Ok(screen),
        });
        let hash = match read {
            Ok(screen) => {
                let hash = screen["hash"].as_str().map(str::to_owned);
                sent["hash"] = json!(hash);
                match had == hash {
                    true => sent["same"] = json!(true),
                    false => sent["screen"] = fit(screen),
                }
                hash
            }
            Err(unread) => {
                sent["reason"] = json!(String::from(unread));
                None
            }
        };
        let tx = db.transaction()?;
        let id = format!("screen/{me}/{run}/{desk}/{}", taken.as_millisecond());
        send(
            &tx,
            &stamped(SENT, sent, &id).subject(format!("{me}:{run}")),
        )?;
        tx.execute(
            "UPDATE screen_wants SET sent = ?3, hash = ?4 WHERE run = ?1 AND desk = ?2",
            params![run, desk, now.as_second(), hash],
        )?;
        tx.commit()?;
    }
    Ok(())
}

/// Why a screen whose joined rows hold a secret does not cross.
const SPLIT: &str = "a secret on this screen spans its rows, so it is not shown";

/// Whether `screen`'s rows may hold a secret an application broke across them. Each row loses its
/// colours and, at both ends, its box borders and the spaces beside them. The rows then join and
/// are checked as the detail's texts are. A row that ends in `[redacted]` before a row that starts
/// with a token's characters counts too: redaction hid a token's first half, so the join no longer
/// shows the whole token.
fn split_secret(screen: &Value, secrets: &[String]) -> bool {
    let lines = screen["lines"].as_array().into_iter().flatten();
    let rows: Vec<String> = lines
        .filter_map(Value::as_str)
        .map(|line| crate::screen::plain(line).trim_matches(border).to_owned())
        .collect();
    let cut = rows.windows(2).any(|pair| {
        pair[0].ends_with(HIDDEN)
            && pair[1].starts_with(|c: char| c.is_alphanumeric() || "-_./+=".contains(c))
    });
    cut || crate::doing::holds_secret(&rows.join("\n"), secrets)
}

/// What redaction leaves in place of a secret.
const HIDDEN: &str = "[redacted]";

/// Whether `c` frames a row: a space, a box-drawing character or an ASCII border.
fn border(c: char) -> bool {
    c.is_whitespace() || ('\u{2500}'..='\u{259F}').contains(&c) || "|+".contains(c)
}

/// The parts of `screen` that cross: its size, cursor and lines, with its top rows cut to keep the
/// lines under `MOST`, and how many rows were cut and redacted.
fn fit(screen: Value) -> Value {
    let mut lines: Vec<Value> = screen["lines"].as_array().cloned().unwrap_or_default();
    let mut weight: usize = lines.iter().map(|line| line.to_string().len() + 1).sum();
    let mut cut = screen["cut"].as_u64().unwrap_or(0);
    while weight > MOST && !lines.is_empty() {
        weight -= lines.remove(0).to_string().len() + 1;
        cut += 1;
    }
    json!({
        "width": screen["width"], "height": screen["height"], "cursor": screen["cursor"],
        "lines": lines, "cut": cut, "redacted": screen["redacted"],
    })
}

/// Keeps the screen another runner sent, when this machine, `consumer`, wanted it. A `same` reply
/// moves the time of the screen it keeps.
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
    let (Some(runner), Some(run), Some(taken)) =
        (runner, data["run"].as_i64(), data["taken"].as_str())
    else {
        return Ok(());
    };
    if data["to"] != consumer || taken.parse::<Timestamp>().is_err() {
        return Ok(());
    }
    tx.execute(
        "DELETE FROM remote_screens WHERE received < unixepoch('now') - ?1",
        [KEEP],
    )?;
    if data["same"] == true {
        tx.execute(
            "UPDATE remote_screens SET taken = ?3, received = unixepoch('now')
             WHERE runner = ?1 AND run = ?2 AND json_extract(data, '$.hash') = ?4
               AND julianday(?3) > julianday(taken)",
            params![runner, run, taken, data["hash"].as_str()],
        )?;
        return Ok(());
    }
    let kept = match (shaped(&data["screen"]), &data["reason"]) {
        (Some(mut screen), _) => {
            screen["hash"] = json!(data["hash"].as_str());
            screen
        }
        (_, Value::String(reason)) => {
            json!({ "reason": reason.chars().take(200).collect::<String>() })
        }
        _ => return Ok(()),
    };
    tx.execute(
        "INSERT INTO remote_screens (runner, run, data, taken, received)
         VALUES (?1, ?2, ?3, ?4, unixepoch('now'))
         ON CONFLICT (runner, run) DO UPDATE SET data = excluded.data, taken = excluded.taken,
           received = excluded.received
         WHERE julianday(excluded.taken) > julianday(remote_screens.taken)",
        params![runner, run, kept.to_string(), taken],
    )?;
    Ok(())
}

/// A sent screen as this machine keeps it, or none when its shape is not one a runner sends: rows
/// that are strings, under `MOST` in all, with whole numbers for its size, cut and redactions.
fn shaped(screen: &Value) -> Option<Value> {
    let lines = screen["lines"].as_array()?;
    if !lines.iter().all(Value::is_string) || screen.to_string().len() > MOST + 1024 {
        return None;
    }
    let number = |name: &str| screen[name].as_u64().map_or(Value::Null, |n| json!(n));
    let cursor = match &screen["cursor"] {
        Value::Object(at) if at["x"].is_u64() && at["y"].is_u64() => {
            json!({ "x": at["x"], "y": at["y"] })
        }
        _ => Value::Null,
    };
    Some(json!({
        "width": number("width"), "height": number("height"), "cursor": cursor, "lines": lines,
        "cut": number("cut"), "redacted": number("redacted"),
    }))
}

/// Deletes the screens this machine kept longer than `KEEP`, in the hourly prune, since one goes
/// only when another arrives.
pub(crate) fn prune(db: &Connection) -> rusqlite::Result<usize> {
    db.execute(
        "DELETE FROM remote_screens WHERE received < unixepoch('now') - ?1",
        [KEEP],
    )
}

/// The screen this machine keeps of runner `runner`'s run `run`, with `taken`, when that runner
/// read it, and whether a page read should want it again.
pub(crate) fn kept(
    db: &Connection,
    runner: &str,
    run: i64,
) -> rusqlite::Result<(Option<Value>, bool)> {
    // `received` is this machine's clock, not the log's.
    let now = priory_runtime::clock::wall();
    let found = db
        .query_row(
            "SELECT data, taken, received FROM remote_screens WHERE runner = ?1 AND run = ?2
             AND received >= ?3 - ?4",
            params![runner, run, now.as_second(), KEEP],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)?,
                ))
            },
        )
        .optional()?;
    let Some((data, taken, received)) = found else {
        return Ok((None, true));
    };
    let mut screen: Value = serde_json::from_str(&data).unwrap_or_else(|_| json!({}));
    screen["taken"] = json!(taken);
    Ok((Some(screen), now.as_second() - received >= AGAIN))
}

#[cfg(test)]
mod tests;
