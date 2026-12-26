//! `GET /api/tasks/{id}/description`: the description of the task's pull request, from the body
//! the intake stored when it closed, else from GitHub. The page draws it as untrusted Markdown.

use super::decode;
use crate::{listing, runners};
use priory_intake::intake::pull_body;
use priory_runtime::http::Reply;
use rusqlite::{Connection, OptionalExtension};
use serde_json::{Value, json};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

/// The most of a body the page receives, in bytes: GitHub allows 65,536 characters.
pub(crate) const BODY: usize = 64 * 1024;
/// How long a GitHub read answers again, and a failed one.
const FRESH: Duration = Duration::from_secs(60);
const FAILED: Duration = Duration::from_secs(30);
/// GitHub reads kept, by pull request and head.
const KEPT: usize = 16;

type Read = (String, Instant, Result<Value, String>);
static READS: Mutex<Vec<Read>> = Mutex::new(Vec::new());

/// The reply to the read of task `task`'s description.
pub(super) fn read(db: &Connection, task: &str, query: &str) -> Reply {
    if !query.is_empty() {
        return Reply::error(400, "this read takes no parameter");
    }
    let id = match decode(task).map(|named| runners::named(db, &named)) {
        Some(Ok(Some(runners::Named::Local(id)))) => id,
        Some(Err(error)) => return Reply::error(500, &error.to_string()),
        Some(Ok(Some(runners::Named::Remote(_)))) => {
            let runner = decode(task).and_then(|named| Some(named.split_once(':')?.0.to_owned()));
            return Reply::error(
                404,
                &format!(
                    "the description stays on runner {}: open the task in that runner's web view",
                    runner.unwrap_or_default()
                ),
            );
        }
        _ => return Reply::error(404, "no such task"),
    };
    let known = db
        .query_row("SELECT 1 FROM tasks WHERE id = ?1", [id], |_| Ok(()))
        .optional();
    match known {
        Ok(Some(())) => {}
        Ok(None) => return Reply::error(404, "no such task"),
        Err(error) => return Reply::error(500, &error.to_string()),
    }
    let pull = match listing::pull_requests(db, id) {
        Ok(pulls) => pulls.into_iter().next(),
        Err(error) => return Reply::error(500, &error.to_string()),
    };
    let Some(pull) = pull else {
        return Reply::json(
            200,
            json!({"state": "none", "reason": "the task has no pull request"}).to_string(),
        );
    };
    let (Some(repo), Some(number)) = (pull["repo"].as_str(), pull["number"].as_u64()) else {
        return Reply::json(
            200,
            json!({"state": "none", "reason": "the task has no pull request"}).to_string(),
        );
    };
    let shown = json!({"repo": repo, "number": number, "title": pull["title"], "url": pull["url"]});
    let stored = match stored(db, &format!("{repo}#{number}"), &pull) {
        Ok(stored) => stored,
        Err(error) => return Reply::error(500, &error.to_string()),
    };
    let found = match stored {
        Some(found) => Ok(found),
        None => github(repo, number, pull["head_sha"].as_str().unwrap_or_default()),
    };
    let mut shown = shown;
    match found {
        Ok(found) => {
            for (key, value) in found.as_object().into_iter().flatten() {
                shown[key] = value.clone();
            }
            shown["state"] = json!("ready");
        }
        Err(reason) => {
            shown["state"] = json!("failed");
            shown["reason"] = json!(reason);
        }
    }
    Reply::json(200, shown.to_string())
}

/// The body the intake stored with the pull request's last close, while it stays closed.
fn stored(db: &Connection, subject: &str, pull: &Value) -> rusqlite::Result<Option<Value>> {
    if pull["state"] == "open" {
        return Ok(None);
    }
    let found = db
        .query_row(
            "SELECT time, json_extract(data, '$.body') FROM inbox
             WHERE subject = ?1 AND type = 'github.pull_request.closed'
               AND json_type(data, '$.body') = 'text'
             ORDER BY seq DESC LIMIT 1",
            [subject],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
        )
        .optional()?;
    Ok(found.map(|(at, body)| shown("stored", &body, pull["head_sha"].clone(), &at)))
}

/// The body GitHub holds now, read again at most once a minute for one head.
fn github(repo: &str, number: u64, head: &str) -> Result<Value, String> {
    let key = format!("{repo}#{number}@{head}");
    let lock = || READS.lock().unwrap_or_else(PoisonError::into_inner);
    let now = Instant::now();
    if let Some((_, _, read)) = lock().iter().find(|(kept, at, read)| {
        *kept == key && now.duration_since(*at) < if read.is_ok() { FRESH } else { FAILED }
    }) {
        return read.clone();
    }
    let read = pull_body::read(repo, number).map(|pull| {
        shown(
            "github",
            pull.body.as_deref().unwrap_or_default(),
            json!(pull.head.sha),
            &pull.updated_at,
        )
    });
    let read = read.map_err(|error| {
        eprintln!("priory: read the description of {repo}#{number}: {error}");
        "GitHub did not answer with the description".to_owned()
    });
    let mut reads = lock();
    reads.retain(|(kept, _, _)| *kept != key);
    reads.push((key, now, read.clone()));
    if reads.len() > KEPT {
        drop(reads.remove(0));
    }
    read
}

/// A body cut at [`BODY`] bytes, on a character's edge, with where it came from and its time.
fn shown(source: &str, body: &str, head: Value, at: &str) -> Value {
    let mut end = body.len().min(BODY);
    while !body.is_char_boundary(end) {
        end -= 1;
    }
    json!({"source": source, "body": &body[..end], "cut": end < body.len(), "head": head, "at": at})
}
