//! `/api/tasks/{id}/guide`: the review guide of a task's pull request at its current head
//! (`crate::guide`). A read never starts a run; `POST` does, once per head.

use super::decode;
use super::writes::send;
use crate::guide::{self, format, prompt};
use crate::{diff, runners};
use priory_runtime::http::Reply;
use rusqlite::{Connection, OptionalExtension};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::{Mutex, PoisonError};

/// A guide write: `POST .../guide` starts it, `.../guide/stop` stops it, `.../guide/answers`
/// keeps a quiz answer.
#[derive(Clone, Copy)]
pub(super) enum Act {
    Start,
    Stop,
    Answer,
}

impl Act {
    pub(super) fn of(rest: &str) -> Option<Act> {
        match rest {
            "guide" => Some(Act::Start),
            "guide/stop" => Some(Act::Stop),
            "guide/answers" => Some(Act::Answer),
            _ => None,
        }
    }
}

/// The diff of a local task with a pull request, at its current head.
struct At {
    task: i64,
    repo: String,
    pr: i64,
    head: String,
    files: Value,
    located: diff::Located,
}

/// The local task `task` names, or the reply for a task this machine cannot read.
fn local(db: &Connection, task: &str) -> Result<i64, Reply> {
    match decode(task).map(|named| runners::named(db, &named)) {
        Some(Ok(Some(runners::Named::Local(id)))) => Ok(id),
        Some(Err(error)) => Err(Reply::error(500, &error.to_string())),
        _ => Err(elsewhere(task)),
    }
}

/// The refusal for a task named `<runner>:<key>`: its guide and its diff stay on its runner.
fn elsewhere(task: &str) -> Reply {
    match decode(task)
        .as_deref()
        .and_then(|named| named.split_once(':'))
    {
        Some((runner, _)) => Reply::error(
            404,
            &format!("the guide stays on runner {runner}: open the task in that runner's web view"),
        ),
        None => Reply::error(404, "no such task"),
    }
}

/// Where task `id`'s guide is, or the `none` read that says why it has none.
fn at(db: &Connection, home: &Path, id: i64) -> Result<Result<At, Value>, Reply> {
    let fail = |error: rusqlite::Error| Reply::error(500, &error.to_string());
    let located = match diff::locate(db, home, id).map_err(fail)? {
        Some(located) => located,
        None => return Err(Reply::error(404, "no such task")),
    };
    let none = |reason: &Value| json!({ "state": "none", "reason": reason });
    let files = match diff::files(located.clone(), None, None) {
        Ok(files) => files,
        Err((status, why)) => return Err(Reply::error(status, &why)),
    };
    let (Ok(located), "ready") = (located, files["state"].as_str().unwrap_or_default()) else {
        return Ok(Err(none(&files["reason"])));
    };
    let pull: Option<String> = db
        .query_row(
            "SELECT substr(resource, 8) FROM pull_requests JOIN tasks ON tasks.id = task
             WHERE task = ?1 AND pull_requests.branch = tasks.branch ORDER BY pull_requests.rowid DESC LIMIT 1",
            [id],
            |row| row.get(0),
        )
        .optional()
        .map_err(fail)?;
    let Some((repo, pr)) = pull
        .as_deref()
        .and_then(|pull| pull.rsplit_once('#'))
        .and_then(|(repo, pr)| Some((repo.to_owned(), pr.parse().ok()?)))
    else {
        return Ok(Err(none(&json!("the task has no pull request"))));
    };
    Ok(Ok(At {
        task: id,
        repo,
        pr,
        head: files["head"].as_str().unwrap_or_default().to_owned(),
        files,
        located,
    }))
}

/// `GET /api/tasks/{task}/guide`: the guide at the current head, else the newest, marked stale.
pub(super) fn read(db: &Connection, home: &Path, task: &str, query: &str) -> Reply {
    if !query.is_empty() {
        return Reply::error(400, "guide takes no parameter");
    }
    let id = match local(db, task) {
        Ok(id) => id,
        Err(reply) => return reply,
    };
    let at = match at(db, home, id) {
        Ok(Ok(at)) => at,
        Ok(Err(none)) => return Reply::json(200, none.to_string()),
        Err(reply) => return reply,
    };
    match guide::read(db, &at.repo, at.pr, &at.head) {
        Ok(read) => Reply::json(200, read.to_string()),
        Err(error) => Reply::error(500, &error.to_string()),
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Started {}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Stopped {
    guide: i64,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Answered {
    guide: i64,
    question: String,
    option: usize,
}

/// A guide write, sent to the daemon on its socket as the other writes are.
pub(super) fn write(db: &Connection, home: &Path, task: &str, act: Act, body: &[u8]) -> Reply {
    let bad = |error: serde_json::Error| Reply::error(400, &error.to_string());
    let id = match local(db, task) {
        Ok(id) => id,
        Err(reply) => return reply,
    };
    let verb = match act {
        Act::Start => {
            if let Err(error) = serde_json::from_slice::<Started>(body) {
                return bad(error);
            }
            return start(db, home, id);
        }
        Act::Stop => match serde_json::from_slice::<Stopped>(body) {
            Ok(stopped) => guide::Verb::Stop {
                id: stopped.guide,
                task: id,
            },
            Err(error) => return bad(error),
        },
        Act::Answer => match serde_json::from_slice::<Answered>(body) {
            Ok(answered) => guide::Verb::Answer {
                id: answered.guide,
                task: id,
                question: answered.question,
                option: answered.option,
            },
            Err(error) => return bad(error),
        },
    };
    match sent(home, verb) {
        Ok(Ok(reply)) => Reply::json(200, reply),
        Ok(Err(refused)) => Reply::error(409, &refused),
        Err(reply) => reply,
    }
}

fn sent(home: &Path, verb: guide::Verb) -> Result<Result<String, String>, Reply> {
    let line = super::lines::line(&guide::Line { guide: verb });
    let reply = send(home, &line)?;
    serde_json::from_str(&reply)
        .map_err(|error| Reply::error(500, &format!("unreadable reply {reply:?}: {error}")))
}

/// Starts the guide at the current head, unless it has one that is queued, running or ready. A
/// valid block for this head in the description is stored as it is, with no run.
fn start(db: &Connection, home: &Path, id: i64) -> Reply {
    // Before any read, which can wait on a stalled fetch: starts at once hold one write worker.
    let Some(_reading) = Reading::take(id) else {
        return Reply::json(
            202,
            json!({ "state": "starting", "reason": "another start of this task's guide reads its diff" })
                .to_string(),
        );
    };
    let at = match at(db, home, id) {
        Ok(Ok(at)) => at,
        Ok(Err(none)) => return Reply::json(409, none.to_string()),
        Err(reply) => return reply,
    };
    let reread = |db: &Connection| match guide::read(db, &at.repo, at.pr, &at.head) {
        Ok(read) => Reply::json(200, read.to_string()),
        Err(error) => Reply::error(500, &error.to_string()),
    };
    let current = match guide::read(db, &at.repo, at.pr, &at.head) {
        Ok(read) => read,
        Err(error) => return Reply::error(500, &error.to_string()),
    };
    let taken = matches!(
        current["state"].as_str(),
        Some("queued" | "running" | "ready")
    );
    if taken && current["stale"] == false {
        return Reply::json(200, current.to_string());
    }
    let read = diff_read(&at);
    let description = match priory_intake::intake::pull_description(&at.repo, at.pr) {
        Ok(description) => description,
        Err(error) => {
            eprintln!("priory: the guide reads no description: {error}");
            String::new()
        }
    };
    let pull = format::Pull {
        repo: &at.repo,
        number: at.pr,
    };
    let described = format::in_description(&description)
        .filter(|block| block_head(block).is_some_and(|head| at.head.starts_with(&head)))
        .and_then(|block| {
            let shown = block_shown(&at, &read.shown, block);
            match format::check(block, &pull, &at.head, Some(&shown), format::Writer::Block) {
                Ok(checked) => Some(guide::stored(&checked)),
                // The reason quotes the block, which its authors wrote: the log says no more.
                Err(_) => {
                    eprintln!("priory: guide: the description's block fails its checks: a run writes the guide");
                    None
                }
            }
        });
    let input = match described {
        Some(_) => None,
        // A run that reads no line of the diff could only make a guide up.
        None if !read.read_any() => {
            let first = read.shown.files.iter().find_map(|(file, seen)| match seen {
                format::Seen::Unread(why) => Some(format!("{}: {why}", read.shown.name(file))),
                _ => None,
            });
            let why = first.unwrap_or_else(|| "it changes no line of a text file".to_owned());
            let reason =
                format!("no run starts: the guide could read no text file of the diff ({why})");
            return Reply::json(
                409,
                json!({ "state": "none", "reason": reason }).to_string(),
            );
        }
        None => {
            let task = match task_text(db, at.task) {
                Ok(task) => task,
                Err(error) => return Reply::error(500, &error.to_string()),
            };
            let marker = uuid::Uuid::new_v4().simple().to_string()[..16].to_owned();
            Some(guide::Input {
                prompt: prompt::prompt(&read, &description, task.as_ref(), &marker),
                shown: read.shown,
            })
        }
    };
    let start = guide::Start {
        repo: at.repo.clone(),
        pr: at.pr,
        head: at.head.clone(),
        task: Some(at.task),
        input,
        described,
    };
    match sent(home, guide::Verb::Start(start)) {
        Ok(Ok(_)) => reread(db),
        Ok(Err(refused)) => Reply::error(409, &refused),
        Err(reply) => reply,
    }
}

/// The tasks whose guide a start reads the diff and the description of now. One start reads a
/// task's at a time, so starts at once take one write worker and not all of them.
static READING: Mutex<BTreeSet<i64>> = Mutex::new(BTreeSet::new());

/// A task whose guide one start reads, until it drops.
struct Reading(i64);

impl Reading {
    /// Takes `task`, unless another start holds it.
    fn take(task: i64) -> Option<Reading> {
        let taken = READING
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(task);
        // Built only when taken, once the lock is let go: a `Reading` that drops locks it again.
        if taken { Some(Reading(task)) } else { None }
    }
}

impl Drop for Reading {
    fn drop(&mut self) {
        let mut reading = READING.lock().unwrap_or_else(PoisonError::into_inner);
        reading.remove(&self.0);
    }
}

fn block_head(block: &str) -> Option<String> {
    let parsed: Value = serde_json::from_str(block).ok()?;
    let head = parsed["head"].as_str()?;
    (head.len() >= 7).then(|| head.to_owned())
}

/// The diff as a guide's run reads it: each readable text file's first page of hunks.
fn diff_read(at: &At) -> prompt::Read {
    let mut read = prompt::Read::of(&at.files);
    let (base, head) = (
        at.files["base"].as_str().unwrap_or_default(),
        at.files["head"].as_str().unwrap_or_default(),
    );
    for file in at.files["files"].as_array().into_iter().flatten() {
        if read.full() {
            break;
        }
        let Some(path) = file["path"].as_str() else {
            continue;
        };
        if file["readable"] != true || file["binary"] == true || !read.fits(file) {
            continue;
        }
        match file_read(at, path, base, head) {
            Ok(hunks) => read.add(&hunks),
            Err(why) => read.failed(file, &why),
        }
    }
    read.finish();
    read
}

/// One file's first page of hunks, or why the read did not answer them.
fn file_read(at: &At, path: &str, base: &str, head: &str) -> Result<Value, String> {
    let asked = diff::Asked {
        path,
        base,
        head,
        from: 0,
    };
    match diff::hunks(Ok(at.located.clone()), &asked) {
        Ok(hunks) if hunks["state"] == "ready" => Ok(hunks),
        Ok(hunks) => Err(format!(
            "{}, {}",
            hunks["state"].as_str().unwrap_or("not ready"),
            hunks["reason"].as_str().unwrap_or("with no reason")
        )),
        Err((status, why)) => Err(format!("{status}, {why}")),
    }
}

/// What the description's `block` is checked against: what the run read, with the hunks of each
/// text file the block names that the budget left out, so a block is checked whatever the budget.
fn block_shown(at: &At, shown: &format::Shown, block: &str) -> format::Shown {
    let mut shown = shown.clone();
    let (base, head) = (
        at.files["base"].as_str().unwrap_or_default(),
        at.files["head"].as_str().unwrap_or_default(),
    );
    for written in format::named_files(block) {
        let Some(name) = shown.resolve(&written, format::Writer::Block) else {
            continue;
        };
        let left_out = matches!(
            shown.files.get(&name),
            Some(format::Seen::Unread(why)) if why.starts_with(prompt::PAST_BUDGET)
        );
        let listed = at.files["files"].as_array().into_iter().flatten();
        let file = listed
            .into_iter()
            .find(|file| file["readable"] == true && prompt::key(file) == name);
        let (true, Some(file)) = (left_out, file) else {
            continue;
        };
        let path = file["path"].as_str().unwrap_or_default();
        let seen = match file_read(at, path, base, head) {
            Ok(hunks) => prompt::seen(&hunks),
            Err(why) => format::Seen::Unread(format!("its diff could not be read: {why}")),
        };
        shown.files.insert(name, seen);
    }
    shown
}

/// The task's request and its last result, which the run reads beside the diff.
fn task_text(db: &Connection, task: i64) -> rusqlite::Result<Option<prompt::Task>> {
    let request: Option<String> = db
        .query_row(
            "SELECT title || char(10) || request FROM task_text WHERE task = ?1",
            [task],
            |row| row.get(0),
        )
        .optional()?;
    let result: Option<String> = db
        .query_row(
            "SELECT summary FROM results WHERE task = ?1 ORDER BY created DESC, run DESC LIMIT 1",
            [task],
            |row| row.get(0),
        )
        .optional()?;
    Ok(request.map(|request| prompt::Task { request, result }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_start_reads_a_tasks_guide_at_a_time_and_lets_it_go_when_done() {
        let first = Reading::take(7001);
        let again = Reading::take(7001);
        let other = Reading::take(7002);
        drop(first);
        let after = Reading::take(7001);

        assert!(again.is_none(), "a second start of the task reads nothing");
        assert!(other.is_some(), "another task reads at the same time");
        assert!(after.is_some(), "the task is free once its start ends");
    }
}
