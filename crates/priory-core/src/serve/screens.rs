//! `GET /api/runs/<runner>:<run>/screen`: another runner's live screen, as this machine last
//! received it, with its age (docs/daemon/runners.md#another-runners-screen).

use super::routes::Served;
use crate::runners::{details, screens};
use priory_factory::factory::Terminal;
use priory_runtime::http::Reply;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::json;
use std::time::Duration;

/// The screen of run `run` of runner `runner`, as `screen::reply` gives a local one, with `taken`,
/// when that runner read it. It wants a newer one once this one is `AGAIN` seconds old. `404` when
/// the run ended or this machine cannot have it, `503` while it waits for the first one.
pub(super) fn remote(
    db: &Connection,
    served: &Served,
    runner: &str,
    run: &str,
    query: &str,
) -> Reply {
    let Ok(run) = run.parse::<i64>() else {
        return Reply::error(404, "no such path");
    };
    if served.terminal == Terminal::Off {
        return Reply::error(404, "[serve] terminal = \"off\" serves no screen");
    }
    if !served.task_screens {
        let why = format!("the screen of run {run} stays on {runner}: [log] task_screens is unset");
        return Reply::error(404, &why);
    }
    match read(db, served, runner, run, query) {
        Ok(reply) => reply,
        Err(error) => Reply::error(500, &error.to_string()),
    }
}

fn read(
    db: &Connection,
    served: &Served,
    runner: &str,
    run: i64,
    query: &str,
) -> rusqlite::Result<Reply> {
    let ended = db
        .query_row(
            "SELECT ended IS NOT NULL FROM remote_runs WHERE runner = ?1 AND run = ?2",
            params![runner, run],
            |row| row.get::<_, bool>(0),
        )
        .optional()?;
    match ended {
        None => return Ok(Reply::error(404, &format!("{runner} posted no run {run}"))),
        Some(true) => return Ok(Reply::error(404, &format!("run {run} ended on {runner}"))),
        Some(false) => {}
    }
    if !crate::runners::wants::has(db, runner, screens::FEATURE)? {
        let why = format!("{runner}'s release sends no screen: it shows on {runner}");
        return Ok(Reply::error(404, &why));
    }
    let now = priory_intake::intake::now().unwrap_or_else(|_| jiff::Timestamp::now());
    let away = details::quiet(db, runner, now)?;
    let (kept, due) = screens::kept(db, runner, run)?;
    if due && !away {
        let (from, _) = crate::runners::local_consumer(db)?;
        let wanting = super::wants::Wanting {
            log: served.remote.log.clone(),
            key: format!("screen {runner} {run}"),
            again: Duration::from_secs(screens::AGAIN as u64),
            message: screens::want(&from, runner, run, now),
        };
        if let Err(why) = wanting.start() {
            return Ok(super::remote::unsent(why, "screen"));
        }
    }
    let Some(kept) = kept.filter(|kept| kept["reason"].is_null()) else {
        let why = match away {
            true => format!("{runner} is away, so its screen cannot be read now"),
            false => format!("Fetching the screen from {runner}"),
        };
        return Ok(Reply::json(
            503,
            json!({ "error": why, "fetching": !away }).to_string(),
        ));
    };
    let have = query.split('&').find_map(|pair| pair.strip_prefix("have="));
    let taken = kept["taken"].clone();
    let mut reply = crate::screen::reply(kept, have);
    reply["taken"] = taken;
    reply["runner"] = json!(runner);
    Ok(Reply::json(200, reply.to_string()))
}
