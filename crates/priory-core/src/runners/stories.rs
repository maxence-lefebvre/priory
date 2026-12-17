//! A runner posts the story of each of its tasks on the log, and every other machine keeps the
//! newest post, so a task's page opens on any machine (docs/daemon/runners.md).

use super::{send, stamped};
use herdr_bus::Message;
use jiff::Timestamp;
use priory_intake::intake::TASK_POSTED;
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::{Map, Value, json};

/// How many tasks one tick posts.
const CHUNK: i64 = 20;
/// The longest text a post keeps, and the longest request or issue description, in bytes.
const TEXT: usize = 4 * 1024;
const BRIEF: usize = 20 * 1024;
/// How many results, steps and asks a post keeps, the newest.
const NEWEST: usize = 40;
/// The task detail's parts a post carries. Runs cross as `priory.run.posted`.
const PARTS: [&str; 17] = [
    "key",
    "workflow",
    "step",
    "state",
    "band",
    "lane",
    "reason",
    "tldr",
    "since",
    "generation",
    "progress",
    "brief",
    "plan",
    "results",
    "asks",
    "steps",
    "pull_request",
];

/// What a task's page shows changed when this changes: its state, step, reason and TL;DR, its
/// results, its asks' versions and its issue's newest event.
const SAID: &str = "tasks.state || '|' || tasks.step || '|' || coalesce(tasks.changed, '') || '|'
  || coalesce(tasks.reason, '') || '|' || coalesce(tasks.tldr, '') || '|'
  || (SELECT count(*) || '.' || coalesce(max(run), 0) FROM results WHERE results.task = tasks.id)
  || '|' || (SELECT coalesce(sum(version), 0) FROM ask_versions
     WHERE ask IN (SELECT id FROM asks WHERE asks.task = tasks.id))
  || '|' || coalesce((SELECT max(seq) FROM inbox
     WHERE 'linear:' || json_extract(data, '$.issue') = tasks.key), 0)";

/// Posts each task runner `me` holds whose page changed since it last said it: an active task, or
/// one it posted before, so a task that ends posts its end. A task that ended before this runner
/// first posted stays unposted.
pub(super) fn tasks(tx: &Transaction, me: &str, now: Timestamp) -> rusqlite::Result<()> {
    let changed = tx
        .prepare(&format!(
            "SELECT id, said FROM (
               SELECT tasks.id, tasks.state, {SAID} AS said, task_posts.said AS posted
               FROM claims JOIN tasks ON tasks.id =
                 (SELECT max(id) FROM tasks WHERE tasks.key = claims.key)
               LEFT JOIN task_posts ON task_posts.task = tasks.id
               WHERE claims.runner = ?1)
             WHERE said IS NOT posted
               AND (posted IS NOT NULL OR state NOT IN ('done', 'failed', 'dropped'))
             ORDER BY id LIMIT ?2"
        ))?
        .query_map(params![me, CHUNK], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (id, said) in changed {
        let Some(task) = crate::listing::task(tx, id)? else {
            continue;
        };
        let key = task["key"].as_str().unwrap_or_default().to_owned();
        // One count for every task, so a later task of the same key posts over an earlier one.
        let version: i64 = tx.query_row(
            "SELECT coalesce(max(version), 0) + 1 FROM task_posts",
            [],
            |row| row.get(0),
        )?;
        let data = json!({ "runner": me, "key": key, "version": version, "task": story(&task) });
        let message =
            stamped(TASK_POSTED, data, &format!("task/{me}/{id}/{version}")).subject(&key);
        send(tx, &message.time(now))?;
        tx.execute(
            "INSERT INTO task_posts (task, said, version) VALUES (?1, ?2, ?3)
             ON CONFLICT (task) DO UPDATE SET said = excluded.said, version = excluded.version",
            params![id, said, version],
        )?;
    }
    Ok(())
}

/// The parts of a task detail a post carries, each text cut, and the newest of each list.
fn story(task: &Value) -> Value {
    let mut story = Map::new();
    for part in PARTS {
        let mut value = task[part].clone();
        if let Value::Array(items) = &mut value {
            let extra = items.len().saturating_sub(NEWEST);
            items.drain(..extra);
        }
        if part == "brief" {
            for long in ["request", "description"] {
                cut(&mut value[long], BRIEF);
            }
        }
        cut(&mut value, TEXT);
        story.insert(part.to_owned(), value);
    }
    Value::Object(story)
}

/// Cuts every text in `value` longer than `limit` bytes, at a character, and marks the cut.
fn cut(value: &mut Value, limit: usize) {
    match value {
        Value::String(text) if text.len() > limit => {
            let mut end = limit;
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            text.truncate(end);
            text.push_str("\n\n[cut: the rest is on its runner]");
        }
        Value::Array(items) => items.iter_mut().for_each(|item| cut(item, limit)),
        Value::Object(fields) => fields.values_mut().for_each(|field| cut(field, limit)),
        _ => {}
    }
}

/// Keeps another runner's task post, its newest over the older.
pub(super) fn mirror(tx: &Transaction, message: &Message) -> rusqlite::Result<()> {
    let data = &message.data;
    let (Some(runner), Some(key), Some(version)) = (
        data["runner"].as_str(),
        data["key"].as_str(),
        data["version"].as_i64(),
    ) else {
        return Ok(());
    };
    if !data["task"].is_object() {
        return Ok(());
    }
    let mut task = data["task"].clone();
    task["posted"] = json!(message.time.to_string());
    tx.execute(
        "INSERT INTO remote_task_posts (runner, key, version, data) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT (runner, key) DO UPDATE SET version = excluded.version, data = excluded.data
         WHERE excluded.version > remote_task_posts.version",
        params![runner, key, version, task.to_string()],
    )?;
    Ok(())
}

/// The newest post of `runner`'s task `key`, with `posted`, when it was posted, or None.
pub(super) fn posted(db: &Connection, runner: &str, key: &str) -> rusqlite::Result<Option<Value>> {
    let data = db
        .query_row(
            "SELECT data FROM remote_task_posts WHERE runner = ?1 AND key = ?2",
            params![runner, key],
            |row| row.get::<_, String>(0),
        )
        .optional()?;
    Ok(data.and_then(|text| serde_json::from_str(&text).ok()))
}
