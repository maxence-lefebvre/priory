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
/// the run ended or this machine cannot have it, with `unshared` when a key or a release keeps the
/// screen on its runner. `503` while it waits for the first one, or with `refused` and the runner's
/// reason while that runner sends no screen.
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
        return Reply::error(
            404,
            "[serve] terminal = \"off\" on this machine serves no screen",
        );
    }
    if !served.task_screens {
        let why = format!("the screen of run {run} stays on {runner}: [log] task_screens is unset");
        return unshared(&why);
    }
    match read(db, served, runner, run, query) {
        Ok(reply) => reply,
        Err(error) => Reply::error(500, &error.to_string()),
    }
}

/// A `404` for a screen a key or a release keeps on its runner.
fn unshared(why: &str) -> Reply {
    Reply::json(404, json!({ "error": why, "unshared": true }).to_string())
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
        let why = format!("{runner} sends no screen: its release or its [log] task_screens");
        return Ok(unshared(&why));
    }
    let now = priory_intake::intake::now().unwrap_or_else(|_| priory_runtime::clock::wall());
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
    if let Some(kept) = kept.as_ref()
        && let Some(reason) = kept["reason"].as_str()
    {
        let body = json!({ "error": reason, "refused": true, "taken": kept["taken"] });
        return Ok(Reply::json(503, body.to_string()));
    }
    let Some(kept) = kept else {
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

#[cfg(test)]
mod tests {
    use super::*;

    /// A machine that holds runner `a`'s live run 3, with the feature, alive now.
    fn db_with_run() -> Connection {
        let db = crate::state::memory();
        let now = priory_runtime::clock::wall();
        db.execute(
            "INSERT INTO remote_runs (runner, run, key, started, data)
             VALUES ('a', 3, 'k', '2026-12-28T10:00:00Z', '{}')",
            [],
        )
        .unwrap();
        db.execute(
            "INSERT INTO runner_features (runner, features) VALUES ('a', ?1)",
            [json!([screens::FEATURE]).to_string()],
        )
        .unwrap();
        db.execute(
            "INSERT INTO leases (runner, alive) VALUES ('a', ?1)",
            [now.as_second()],
        )
        .unwrap();
        db
    }

    fn served(task_screens: bool) -> Served {
        let factory = priory_factory::factory::Factory::default();
        let tails = super::super::Tails::new(Default::default());
        let mut served = Served::of(&factory, Terminal::Watch, Default::default(), tails);
        served.task_screens = task_screens;
        served
    }

    #[test]
    fn a_screen_the_runner_refuses_answers_its_reason() {
        let db = db_with_run();
        let now = priory_runtime::clock::wall();
        let reason = "a secret on this screen stays visible after redaction, so it is not shown";
        db.execute(
            "INSERT INTO remote_screens (runner, run, data, taken, received)
             VALUES ('a', 3, ?1, ?2, ?3)",
            params![
                json!({ "reason": reason }).to_string(),
                now.to_string(),
                now.as_second()
            ],
        )
        .unwrap();
        let reply = remote(&db, &served(true), "a", "3", "");
        let body: serde_json::Value = serde_json::from_slice(&reply.body).unwrap();
        assert_eq!(reply.status, 503, "{body}");
        assert_eq!(body["error"], reason);
        assert_eq!(body["refused"], true);
    }

    #[test]
    fn only_a_key_or_a_release_answers_unshared() {
        let db = db_with_run();
        let unset = remote(&db, &served(false), "a", "3", "");
        let body: serde_json::Value = serde_json::from_slice(&unset.body).unwrap();
        assert_eq!(
            (unset.status, &body["unshared"]),
            (404, &json!(true)),
            "{body}"
        );
        db.execute("UPDATE remote_runs SET ended = '2026-12-28T11:00:00Z'", [])
            .unwrap();
        let ended = remote(&db, &served(true), "a", "3", "");
        let body: serde_json::Value = serde_json::from_slice(&ended.body).unwrap();
        assert_eq!(ended.status, 404, "{body}");
        assert_eq!(body["unshared"], serde_json::Value::Null, "{body}");
    }
}
