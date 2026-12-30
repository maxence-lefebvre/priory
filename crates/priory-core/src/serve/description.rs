//! `GET /api/tasks/{id}/description`: the description of the task's pull request, from the body
//! the intake stored when it closed, else from GitHub. `GET /api/pulls/{owner}/{name}/{number}/description`
//! answers the same for a pull request no task holds, from the read of GitHub its page made. The
//! page draws it as untrusted Markdown.

use super::decode;
use crate::{listing, runners};
use priory_intake::intake::pull_body::{self, PullBody};
use priory_runtime::http::Reply;
use rusqlite::{Connection, OptionalExtension};
use serde_json::{Value, json};
use std::sync::{Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// The most of a body the page receives, in bytes: GitHub allows 65,536 characters.
pub(crate) const BODY: usize = 64 * 1024;
/// How long a GitHub read answers again, and a failed one.
const FRESH: Duration = Duration::from_secs(60);
const FAILED: Duration = Duration::from_secs(30);
/// GitHub reads kept, by pull request and head.
const KEPT: usize = 16;

type Read = (String, Instant, Result<PullBody, String>);
static READS: Mutex<Vec<Read>> = Mutex::new(Vec::new());
/// The keys GitHub is being read for. A second read of one key makes no call of its own: it waits
/// for the first, inside the lane, so it holds a worker of the lane for up to the read's 10 s and 2 s
/// more. A hung GitHub then makes one call per key, never one per request.
static READING: (Mutex<Vec<String>>, Condvar) = (Mutex::new(Vec::new()), Condvar::new());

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
    // The pull request of the task's own branch, which the diff and the page read too. Without one,
    // there is no description: another pull request's would sit over this diff.
    let pull = match listing::own_pull_request(db, id).and_then(|own| match own {
        Some(subject) => listing::pull_request_at(db, &subject),
        None => Ok(None),
    }) {
        Ok(pull) => pull,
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
    let stored = match stored(db, &format!("{repo}#{number}"), &pull) {
        Ok(stored) => stored,
        Err(error) => return Reply::error(500, &error.to_string()),
    };
    let found = match stored {
        Some(found) => Ok(found),
        None => {
            let head = pull["head_sha"].as_str().unwrap_or_default();
            body_of(read_github(repo, number, &format!("@{head}")))
        }
    };
    answer(repo, number, &pull["title"], &pull["url"], found)
}

/// The description of a pull request no task holds, from `read`, the page's read of GitHub.
pub(super) fn of_pull(repo: &str, number: u64, read: Result<PullBody, String>) -> Reply {
    let title = read
        .as_ref()
        .ok()
        .map(|pull| json!(pull.title))
        .unwrap_or_default();
    let url = json!(format!("https://github.com/{repo}/pull/{number}"));
    answer(repo, number, &title, &url, body_of(read))
}

/// The body of a read of GitHub, as the page shows it.
fn body_of(read: Result<PullBody, String>) -> Result<Value, String> {
    read.map(|pull| {
        let body = pull.body.as_deref().unwrap_or_default();
        shown("github", body, json!(pull.head.sha), &pull.updated_at)
    })
    .map_err(|_| "GitHub did not answer with the description".to_owned())
}

fn answer(
    repo: &str,
    number: u64,
    title: &Value,
    url: &Value,
    found: Result<Value, String>,
) -> Reply {
    let mut shown = json!({"repo": repo, "number": number, "title": title, "url": url});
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

/// Pull request `number` of `repo` as GitHub holds it now, read again at most once a minute for
/// one `key`, one read at a time. A task's reads key it by the head the intake read, `@<sha>`; a
/// pull request no task holds by nothing more. A failure is `gh`'s own words.
pub(super) fn read_github(repo: &str, number: u64, key: &str) -> Result<PullBody, String> {
    let key = format!("{repo}#{number}{key}");
    let kept = || {
        let now = priory_runtime::clock::stopwatch();
        READS
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .find(|(kept, at, read)| {
                *kept == key && now.duration_since(*at) < if read.is_ok() { FRESH } else { FAILED }
            })
            .map(|(_, _, read)| read.clone())
    };
    let (reading, done) = &READING;
    let mut busy = reading.lock().unwrap_or_else(PoisonError::into_inner);
    loop {
        if let Some(read) = kept() {
            return read;
        }
        if !busy.contains(&key) {
            break;
        }
        // The read in flight ends within its own deadline, and answers this one too.
        busy = done
            .wait_timeout(busy, pull_body::WITHIN + Duration::from_secs(2))
            .unwrap_or_else(PoisonError::into_inner)
            .0;
    }
    busy.push(key.clone());
    drop(busy);
    let read = fetch(repo, number, &key);
    reading
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .retain(|one| *one != key);
    done.notify_all();
    read
}

/// Stores `read`, a read of GitHub made outside the cache, such as an approval's head check, so the
/// page's next read shows what it found.
pub(super) fn keep(repo: &str, number: u64, read: &PullBody) {
    let key = format!("{repo}#{number}");
    let mut reads = READS.lock().unwrap_or_else(PoisonError::into_inner);
    reads.retain(|(kept, _, _)| *kept != key);
    reads.push((key, priory_runtime::clock::stopwatch(), Ok(read.clone())));
    if reads.len() > KEPT {
        drop(reads.remove(0));
    }
}

/// One read of GitHub for `key`, kept for the reads after it.
fn fetch(repo: &str, number: u64, key: &str) -> Result<PullBody, String> {
    let now = priory_runtime::clock::stopwatch();
    let read = pull_body::read(repo, number).inspect_err(|error| {
        eprintln!("priory: read pull request {repo}#{number}: {error}");
    });
    let mut reads = READS.lock().unwrap_or_else(PoisonError::into_inner);
    reads.retain(|(kept, _, _)| kept != key);
    reads.push((key.to_owned(), now, read.clone()));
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
