//! A runner posts its runs and its tasks' merges on the log, and every machine mirrors those of the
//! other runners, so each view counts the whole factory's work as it counts its costs.

use super::{me, request_title, send, stamped};
use herdr_bus::Message;
use priory_intake::intake::{PR_MERGED, RUN_POSTED};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::{Value, json};

/// How many runs or inbox merges one tick posts.
const CHUNK: i64 = 200;

/// Posts each run of runner `me` that started, ended or got its result since it last said it, for
/// the runs live or started in the last 8 days, oldest first.
pub(super) fn runs(tx: &Transaction, me: &str) -> rusqlite::Result<()> {
    let changed = tx
        .prepare(
            "WITH ended AS MATERIALIZED (SELECT json_extract(event, '$.data.run') AS run,
               max(seq) AS seq FROM trace WHERE type = 'factory.step.ended' GROUP BY 1)
             SELECT id, said, seq FROM (
               SELECT runs.id, ended.seq, coalesce(runs.ended, '') || '|'
                 || coalesce(runs.ended_as, '') || '|' || coalesce(results.outcome, '') || '|'
                 || coalesce(ended.seq, '') AS said, run_posts.said AS posted
               FROM runs LEFT JOIN results ON results.run = runs.id
               LEFT JOIN ended ON ended.run = CAST(runs.id AS TEXT)
               LEFT JOIN run_posts ON run_posts.run = runs.id
               WHERE runs.ended IS NULL
                 OR runs.started >= strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-8 days'))
             WHERE said IS NOT posted ORDER BY id LIMIT ?1",
        )?
        .query_map([CHUNK], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<i64>>(2)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (run, said, seq) in changed {
        let data = tx.query_row(
            &format!(
                "SELECT tasks.key, {title}, runs.step, runs.agent, runs.started, runs.ended,
                   runs.ended_as, results.outcome,
                   (SELECT json_extract(event, '$.data.model') FROM trace WHERE seq = ?2),
                   (SELECT json_extract(event, '$.data.tokens') FROM trace WHERE seq = ?2)
                 FROM runs JOIN tasks ON tasks.id = runs.task
                 LEFT JOIN results ON results.run = runs.id WHERE runs.id = ?1",
                title = crate::listing::TITLE
            ),
            params![run, seq],
            |row| {
                let tokens = row
                    .get::<_, Option<String>>(9)?
                    .and_then(|text| serde_json::from_str::<Value>(&text).ok())
                    .filter(Value::is_object)
                    .map(|tokens| {
                        json!({
                            "input": tokens["input"], "output": tokens["output"],
                            "cache_read": tokens["cache_read"], "cache_write": tokens["cache_write"],
                        })
                    });
                Ok(json!({
                    "runner": me, "run": run, "key": row.get::<_, String>(0)?,
                    "title": row.get::<_, Option<String>>(1)?,
                    "step": row.get::<_, String>(2)?,
                    "agent": row.get::<_, Option<String>>(3)?,
                    "started": row.get::<_, String>(4)?,
                    "ended": row.get::<_, Option<String>>(5)?,
                    "end": row.get::<_, Option<String>>(6)?,
                    "outcome": row.get::<_, Option<String>>(7)?,
                    "model": row.get::<_, Option<String>>(8)?,
                    "tokens": tokens,
                }))
            },
        )?;
        let key = data["key"].as_str().unwrap_or_default().to_owned();
        let message = stamped(RUN_POSTED, data, &format!("run/{me}/{run}/{said}")).subject(&key);
        send(tx, &message)?;
        tx.execute(
            "INSERT INTO run_posts (run, said) VALUES (?1, ?2)
             ON CONFLICT (run) DO UPDATE SET said = excluded.said",
            params![run, said],
        )?;
    }
    Ok(())
}

/// Says each merge of a pull request a task of runner `me` owns, in the inbox's order, from where it
/// read last, a chunk a tick.
pub(super) fn merges(tx: &Transaction, me: &str) -> rusqlite::Result<()> {
    let Some(next) = tx
        .query_row("SELECT next FROM merge_posts", [], |row| {
            row.get::<_, i64>(0)
        })
        .optional()?
    else {
        return Ok(());
    };
    let until: i64 = tx.query_row("SELECT coalesce(max(seq), 0) FROM inbox", [], |row| {
        row.get(0)
    })?;
    let merged = tx
        .prepare(
            "SELECT seq, subject, strftime('%Y-%m-%dT%H:%M:%fZ', time),
               (SELECT tasks.key FROM owns JOIN tasks ON tasks.id = owns.task
                WHERE owns.resource IN ('github:' || inbox.subject,
                  'github:' || json_extract(inbox.data, '$.repo') || '@'
                    || json_extract(inbox.data, '$.head_branch'))
                ORDER BY tasks.id DESC LIMIT 1)
             FROM inbox WHERE seq > ?1 AND seq <= ?2 AND type = 'github.pull_request.closed'
               AND json_extract(data, '$.merged') = 1
             ORDER BY seq LIMIT ?3",
        )?
        .query_map(params![next, until, CHUNK], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, Option<String>>(3)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (_, subject, time, key) in &merged {
        let (Some(subject), Some(key)) = (subject, key) else {
            continue;
        };
        let data = json!({ "runner": me, "key": key, "pull_request": subject, "time": time });
        send(
            tx,
            &stamped(PR_MERGED, data, &format!("merged/{subject}")).subject(subject),
        )?;
    }
    let read = match merged.last() {
        Some((seq, ..)) if merged.len() as i64 == CHUNK => *seq,
        _ => until,
    };
    tx.execute("UPDATE merge_posts SET next = ?1", [read])?;
    Ok(())
}

/// Keeps another runner's posted run, its newest post over the older.
pub(super) fn mirror_run(tx: &Transaction, message: &Message) -> rusqlite::Result<()> {
    let data = &message.data;
    let (Some(runner), Some(run), Some(key), Some(started)) = (
        data["runner"].as_str(),
        data["run"].as_i64(),
        data["key"].as_str(),
        data["started"].as_str(),
    ) else {
        return Ok(());
    };
    tx.execute(
        "INSERT INTO remote_runs (runner, run, key, started, ended, data)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT (runner, run) DO UPDATE SET key = excluded.key, started = excluded.started,
           ended = excluded.ended, data = excluded.data",
        params![
            runner,
            run,
            key,
            started,
            data["ended"].as_str(),
            data.to_string()
        ],
    )?;
    Ok(())
}

/// Keeps a merge a runner said, once per pull request.
pub(super) fn mirror_merge(tx: &Transaction, message: &Message) -> rusqlite::Result<()> {
    let data = &message.data;
    let (Some(runner), Some(pull_request), Some(time)) = (
        data["runner"].as_str(),
        data["pull_request"].as_str(),
        data["time"].as_str(),
    ) else {
        return Ok(());
    };
    tx.execute(
        "INSERT OR IGNORE INTO remote_merges (pull_request, runner, key, time)
         VALUES (?1, ?2, ?3, ?4)",
        params![pull_request, runner, data["key"].as_str(), time],
    )?;
    Ok(())
}

/// The runs other runners posted that are live or started since `since`, or every one without it,
/// newest first, as `/api/runs` lists a run, with its runner and no task id here.
pub(crate) fn remote_runs(db: &Connection, since: Option<&str>) -> rusqlite::Result<Vec<Value>> {
    let Some(me) = me(db)? else {
        return Ok(Vec::new());
    };
    db.prepare(
        "SELECT data FROM remote_runs WHERE runner != ?1
           AND (?2 IS NULL OR ended IS NULL OR julianday(started) >= julianday(?2))
         ORDER BY started DESC, run DESC",
    )?
    .query_map(params![me, since], |row| row.get::<_, String>(0))?
    .map(|data| {
        let posted: Value = serde_json::from_str(&data?).unwrap_or_default();
        Ok(json!({
            "run": posted["run"], "runner": posted["runner"], "task": null, "key": posted["key"],
            "title": posted["title"], "step": posted["step"], "agent": posted["agent"],
            "started": posted["started"], "ended": posted["ended"], "end": posted["end"],
            "outcome": posted["outcome"], "model": posted["model"], "tokens": posted["tokens"],
            "usage": null,
        }))
    })
    .collect()
}

/// Other runners' tasks whose state, as their held messages say it, is one of `states`, and that
/// changed since `since` when given, newest change first: each with its key, runner, hold, title,
/// workflow, band, lane, step, state, when it changed as `since`, and when its runner was last seen,
/// and no task id here.
pub(crate) fn remote_tasks_in(
    db: &Connection,
    states: &[&str],
    since: Option<&str>,
) -> rusqlite::Result<Vec<Value>> {
    let Some(me) = me(db)? else {
        return Ok(Vec::new());
    };
    let states = serde_json::to_string(states).expect("states serialize");
    db.prepare(&format!(
        "SELECT claims.key, claims.runner, said.state, said.step, said.changed,
           json_extract(request.data, '$.workflow'), json_extract(request.data, '$.band'),
           json_extract(request.data, '$.lane'), {title}, claims.hold, claims.generation
         FROM claims JOIN held_states AS said ON said.key = claims.key
           AND said.runner = claims.runner
           LEFT JOIN inbox AS request ON request.id = claims.request
         WHERE claims.runner != ?1 AND said.state IN (SELECT value FROM json_each(?2))
           AND (?3 IS NULL OR julianday(said.changed) >= julianday(?3))
         ORDER BY said.changed DESC, claims.key",
        title = request_title("request")
    ))?
    .query_map(params![me, states, since], |row| {
        Ok(json!({
            "id": null, "key": row.get::<_, String>(0)?, "runner": row.get::<_, String>(1)?,
            "state": row.get::<_, String>(2)?, "step": row.get::<_, Option<String>>(3)?,
            "since": row.get::<_, Option<String>>(4)?,
            "workflow": row.get::<_, Option<String>>(5)?,
            "band": row.get::<_, Option<String>>(6)?,
            "lane": row.get::<_, Option<String>>(7)?,
            "title": row.get::<_, Option<String>>(8)?,
            "hold": row.get::<_, String>(9)?,
            "generation": row.get::<_, Option<i64>>(10)?,
        }))
    })?
    .map(|task| {
        let mut task = task?;
        let runner = task["runner"].as_str().unwrap_or_default().to_owned();
        task["last_seen"] = json!(super::last_seen(db, &runner)?);
        Ok(task)
    })
    .collect()
}
