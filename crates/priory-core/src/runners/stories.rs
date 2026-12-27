//! A runner posts the story of each of its tasks on the log, and every other machine keeps the
//! newest post, so a task's page opens on any machine (docs/daemon/runners.md).

use super::{HOLDER, send, stamped};
use crate::trace::Trace;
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
/// How many items of each list a post keeps, the newest.
const NEWEST: usize = 40;
/// The most bytes a post's task holds, and the room it keeps for the keys and `dropped`.
const POST: usize = 64 * 1024;
const MARGIN: usize = 1024;
/// The lists a post drops its oldest items from, in this order, while it is over `POST`.
const DROPS: [&str; 3] = ["results", "asks", "steps"];
/// The results a post then shrinks, in this order, as their place in the post and their name
/// under `dropped`: first their `data` goes, then their texts are cut to `SHORT` bytes.
const SHRINKS: [(&str, &str); 2] = [("/plan", "plan"), ("/brief/result", "brief.result")];
const SHORT: usize = 512;
/// How often a runner posts a task's `doing` apart from a task post, at most, in seconds.
pub(crate) const DOING_EVERY: i64 = 5 * 60;
/// What a cut text ends with.
const CUT: &str = "\n\n[cut: the rest is on its runner]";
/// The task detail's parts a post carries. Runs cross as `priory.run.posted`.
const PARTS: [&str; 19] = [
    "key",
    "workflow",
    "step",
    "stage",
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
    "doing",
];

/// What a task's page shows changed when this changes: its state, step, band, lane, progress,
/// reason and TL;DR, its results, its asks' versions, its issue's newest event and its pull
/// requests' newest event, and an active task's stage. An ended task's said leaves the stage out,
/// so an upgrade or a changed `stage` key posts each active task again once and no ended one.
/// The `+` drops the key's text affinity, which would keep `inbox_by_issue` from serving the issue.
const SAID: &str = "tasks.state || '|' || tasks.step || '|' || coalesce(tasks.changed, '') || '|'
  || coalesce(tasks.band, '') || '|' || coalesce(tasks.lane, '') || '|'
  || coalesce(tasks.progress, '') || '|'
  || coalesce(tasks.reason, '') || '|' || coalesce(tasks.tldr, '') || '|'
  || (SELECT count(*) || '.' || coalesce(max(run), 0) FROM results WHERE results.task = tasks.id)
  || '|' || (SELECT coalesce(sum(version), 0) FROM ask_versions
     WHERE ask IN (SELECT id FROM asks WHERE asks.task = tasks.id))
  || '|' || coalesce((SELECT max(seq) FROM inbox
     WHERE 'linear:' || json_extract(data, '$.issue') = +tasks.key), 0)
  || '|' || coalesce((SELECT max(seq) FROM inbox
     WHERE inbox.subject IN (
       SELECT substr(resource, 8) FROM pull_requests WHERE task = tasks.id
       UNION SELECT substr(resource, 8) FROM owns
         WHERE task = tasks.id AND resource LIKE 'github:%#%')
       AND (inbox.type LIKE 'github.pull_request%' OR inbox.type LIKE 'github.check_run%')), 0)
  || coalesce(CASE WHEN tasks.state NOT IN ('done', 'failed', 'dropped') THEN '|' ||
     (SELECT stage FROM step_stages
      WHERE step_stages.workflow = tasks.workflow AND step_stages.step = tasks.step) END, '')";

/// Posts each task runner `me` holds whose page changed since it last said it: an active task, or
/// one it posted before, so a task that ends posts its end. A task that ended before this runner
/// first posted stays unposted.
pub(super) fn tasks(tx: &Transaction, me: &str, now: Timestamp) -> rusqlite::Result<()> {
    let changed = tx
        .prepare(&changed())?
        .query_map(params![me, CHUNK], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (id, said) in changed {
        let Some(task) = crate::listing::posted(tx, id)? else {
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
        if task["doing"].is_object() {
            said_doing(tx, id, &task["doing"], now)?;
        }
    }
    Ok(())
}

/// Posts the `doing` of each active task runner `me` holds and has posted, when its sentence or its
/// time changed since the runner last said it and that was `DOING_EVERY` ago or more. The post carries no `task`, so
/// a runner that reads it without knowing `doing` skips it.
pub(super) fn doings(tx: &Transaction, me: &str, now: Timestamp) -> rusqlite::Result<()> {
    let before = Timestamp::from_second(now.as_second() - DOING_EVERY)
        .map_or_else(|_| String::new(), |time| time.to_string());
    let due = tx
        .prepare(
            "SELECT tasks.id, tasks.key, task_posts.version, doings.source, doings.text, doings.time
             FROM claims JOIN tasks ON tasks.id =
               (SELECT max(id) FROM tasks WHERE tasks.key = claims.key)
             JOIN task_posts ON task_posts.task = tasks.id
             JOIN doings ON doings.task = tasks.id
             LEFT JOIN doing_posts ON doing_posts.task = tasks.id
             WHERE claims.runner = ?1 AND tasks.state NOT IN ('done', 'failed', 'dropped')
               AND doing_posts.said IS NOT doings.source || '|' || doings.text || '|' || doings.time
               AND (doing_posts.posted IS NULL OR doing_posts.posted <= ?2)
             ORDER BY tasks.id LIMIT ?3",
        )?
        .query_map(params![me, before, CHUNK], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
                json!({ "text": row.get::<_, String>(4)?, "source": row.get::<_, String>(3)?,
                        "time": row.get::<_, String>(5)? }),
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (id, key, version, doing) in due {
        let data = json!({ "runner": me, "key": key, "version": version, "doing": doing });
        let message = stamped(
            TASK_POSTED,
            data,
            &format!("doing/{me}/{id}/{}", now.as_second()),
        )
        .subject(&key);
        send(tx, &message.time(now))?;
        said_doing(tx, id, &doing, now)?;
    }
    Ok(())
}

/// Records that the runner said `doing` of task `id` at `now`.
fn said_doing(tx: &Transaction, id: i64, doing: &Value, now: Timestamp) -> rusqlite::Result<()> {
    let said = format!(
        "{}|{}|{}",
        doing["source"].as_str().unwrap_or_default(),
        doing["text"].as_str().unwrap_or_default(),
        doing["time"].as_str().unwrap_or_default()
    );
    let now = Timestamp::from_second(now.as_second()).unwrap_or(now);
    tx.execute(
        "INSERT INTO doing_posts (task, said, posted) VALUES (?1, ?2, ?3)
         ON CONFLICT (task) DO UPDATE SET said = excluded.said, posted = excluded.posted",
        params![id, said, now.to_string()],
    )?;
    Ok(())
}

/// The tasks of runner `?1` whose page changed since it last said it, at most `?2`, with what it
/// says now.
fn changed() -> String {
    format!(
        "SELECT id, said FROM (
           SELECT tasks.id, tasks.state, {SAID} AS said, task_posts.said AS posted
           FROM claims JOIN tasks ON tasks.id = {HOLDER}
           LEFT JOIN task_posts ON task_posts.task = tasks.id
           WHERE claims.runner = ?1)
         WHERE said IS NOT posted
           AND (posted IS NOT NULL OR state NOT IN ('done', 'failed', 'dropped'))
         ORDER BY id LIMIT ?2"
    )
}

/// The parts of a task detail a post carries: each text cut, the newest of each list, each
/// result's attachments as their kind and caption, and at most `POST` bytes in all.
fn story(task: &Value) -> Value {
    let mut story = Map::new();
    let mut dropped = Map::new();
    for part in PARTS {
        // No source, no `doing`: the reader writes its own line.
        if part == "doing" && task[part].is_null() {
            continue;
        }
        let mut value = task[part].clone();
        if let Value::Array(items) = &value
            && items.len() > NEWEST
        {
            dropped.insert(part.to_owned(), json!(items.len() - NEWEST));
            if part == "results" {
                let links = items[..items.len() - NEWEST].iter().map(links_of).sum();
                count(&mut dropped, "links", links);
            }
        }
        let mut briefs = Vec::new();
        if part == "brief"
            && let Value::Object(fields) = &mut value
        {
            for long in ["request", "description"] {
                if let Some(mut text) = fields.remove(long) {
                    cut(&mut text, BRIEF);
                    briefs.push((long, text));
                }
            }
        }
        match part {
            "results" => value.as_array_mut().into_iter().flatten().for_each(named),
            "plan" => named(&mut value),
            "brief" => value.get_mut("result").into_iter().for_each(named),
            // An ask's pictures stay on this runner: their addresses name this server's ask.
            "asks" => value
                .as_array_mut()
                .into_iter()
                .flatten()
                .filter_map(Value::as_object_mut)
                .for_each(|ask| drop(ask.remove("pictures"))),
            _ => {}
        }
        cut(&mut value, TEXT);
        for (long, text) in briefs {
            value[long] = text;
        }
        story.insert(part.to_owned(), value);
    }
    let mut story = Value::Object(story);
    fit(&mut story, &mut dropped);
    if !dropped.is_empty() {
        story["dropped"] = Value::Object(dropped);
    }
    story
}

/// Keeps only the kind and caption of each of `result`'s attachments: their ids and hashes mean
/// nothing on another machine.
fn named(result: &mut Value) {
    if let Some(Value::Array(items)) = result.get_mut("attachments") {
        for item in items {
            *item = json!({ "kind": item["kind"], "caption": item["caption"] });
        }
    }
}

/// Drops the oldest results, then asks, then steps, then the plan's and the brief result's
/// `data`, then cuts their texts, until `story` serializes to at most `POST` bytes with room for
/// `dropped`. Counts each list's drops there, and the links of the results it drops, and names
/// what each result lost.
fn fit(story: &mut Value, dropped: &mut Map<String, Value>) {
    let size = |value: &Value| serde_json::to_vec(value).map_or(0, |bytes| bytes.len());
    let mut total = size(story) + MARGIN;
    for part in DROPS {
        let Some(Value::Array(items)) = story.get_mut(part) else {
            continue;
        };
        let (mut gone, mut links) = (0, 0);
        while total > POST && !items.is_empty() {
            let item = items.remove(0);
            total -= size(&item) + 1;
            gone += 1;
            links += if part == "results" {
                links_of(&item)
            } else {
                0
            };
        }
        count(dropped, part, gone);
        count(dropped, "links", links);
    }
    for lost in ["data", "texts"] {
        for (place, name) in SHRINKS {
            if size(story) + MARGIN <= POST {
                return;
            }
            let Some(result) = story.pointer_mut(place).filter(|result| result.is_object()) else {
                continue;
            };
            let before = size(result);
            if lost == "data" {
                result
                    .as_object_mut()
                    .and_then(|fields| fields.remove("data"));
            } else {
                // A URL is never cut: a link stays whole or goes with its result.
                let links = result
                    .as_object_mut()
                    .and_then(|fields| fields.remove("links"));
                cut(result, SHORT);
                if let Some(links) = links {
                    result["links"] = links;
                }
            }
            if size(result) < before {
                let losses = dropped.entry(name).or_insert_with(|| json!([]));
                losses
                    .as_array_mut()
                    .into_iter()
                    .for_each(|losses| losses.push(json!(lost)));
            }
        }
    }
}

/// How many links `result` carries.
fn links_of(result: &Value) -> u64 {
    result["links"]
        .as_array()
        .map_or(0, |links| links.len() as u64)
}

/// Adds `more` to the count of `part` under `dropped`, when it is more than none.
fn count(dropped: &mut Map<String, Value>, part: &str, more: u64) {
    if more > 0 {
        let before = dropped.get(part).and_then(Value::as_u64).unwrap_or(0);
        dropped.insert(part.to_owned(), json!(before + more));
    }
}

/// Cuts every text in `value` longer than `limit` bytes, at a character, and marks the cut. Keeps
/// the newest `NEWEST` items of every list.
fn cut(value: &mut Value, limit: usize) {
    match value {
        Value::String(text) if text.len() > limit => {
            let mut end = limit;
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            text.truncate(end);
            text.push_str(CUT);
        }
        Value::Array(items) => {
            let extra = items.len().saturating_sub(NEWEST);
            items.drain(..extra);
            items.iter_mut().for_each(|item| cut(item, limit));
        }
        Value::Object(fields) => fields.values_mut().for_each(|field| cut(field, limit)),
        _ => {}
    }
}

/// Keeps another runner's task post, its newest over the older. The inbox keeps no task post:
/// nothing reads one there, and the version makes a post read again change nothing.
pub(crate) fn mirror(tx: &Transaction, message: &Message, trace: &Trace) -> rusqlite::Result<()> {
    let data = &message.data;
    let runner = data["runner"].as_str().filter(|runner| {
        trace.runner.as_deref() != Some(*runner) && trace.factory.runners.contains_key(*runner)
    });
    let (Some(runner), Some(key), Some(version)) =
        (runner, data["key"].as_str(), data["version"].as_i64())
    else {
        return Ok(());
    };
    let servers = crate::doing::servers(trace.factory);
    let doing = |data: &Value| {
        data.get("doing")
            .and_then(|doing| crate::doing::received(doing, message.time, &servers))
    };
    // A post of `doing` alone goes on the task post of its own version only.
    if !data["task"].is_object() {
        if let Some(doing) = doing(data) {
            tx.execute(
                "UPDATE remote_task_posts SET data = json_set(data, '$.doing', json(?3))
                 WHERE runner = ?1 AND key = ?2 AND version = ?5
                   AND coalesce(json_extract(data, '$.doing.time'), '') <= ?4",
                params![
                    runner,
                    key,
                    doing.to_string(),
                    doing["time"].as_str(),
                    version
                ],
            )?;
        }
        return Ok(());
    }
    let mut task = data["task"].clone();
    task["posted"] = json!(message.time.to_string());
    // A task post's `doing` is the task's as it is, absent too: a new task starts with none.
    match doing(&task) {
        Some(doing) => task["doing"] = doing,
        None => drop(task.as_object_mut().and_then(|task| task.remove("doing"))),
    }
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

#[cfg(test)]
mod tests;

#[cfg(test)]
mod doing_tests;
