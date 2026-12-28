//! `/api/tasks/{id}/guide` and `/api/pulls/{owner}/{name}/{number}/guide`: the review guide of a
//! task's pull request, or of one no task holds, at its current head (`crate::guide`). A read never
//! starts a run; `POST` does, once per head.

use super::decode;
use super::pull_reviews;
use super::pulls;
use super::reviews::Owner;
use super::writes::send;
use crate::guide::{self, format, prompt};
use crate::reviews::Pull;
use crate::{diff, runners};
use priory_intake::intake::pull_body;
use priory_runtime::http::Reply;
use rusqlite::{Connection, OptionalExtension};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::{Mutex, PoisonError};

/// A guide write: `POST .../guide` starts it, `.../guide/stop` stops it, `.../guide/answers`
/// keeps a quiz answer.
#[derive(Clone, Copy, Debug, PartialEq)]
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

    /// What `path` names: a task's or a pull request's guide, and its write.
    pub(super) fn under(path: &str) -> Option<(Owner<'_>, Act)> {
        if let Some(rest) = path.strip_prefix("/api/pulls/") {
            let mut parts = rest.splitn(4, '/');
            let (owner, name, number) = (parts.next()?, parts.next()?, parts.next()?);
            let act = Act::of(parts.next()?)?;
            let named = &rest[..owner.len() + name.len() + number.len() + 2];
            return Some((Owner::Pull(named), act));
        }
        let (task, rest) = path.strip_prefix("/api/tasks/")?.split_once('/')?;
        Some((Owner::Task(task), Act::of(rest)?))
    }
}

/// What a guide is on: a local task's own pull request, or a pull request no task holds.
enum Subject {
    Task(i64),
    Pull(Pull),
}

impl Subject {
    /// The subject `owner` names, or the reply for one this machine cannot read.
    fn of(db: &Connection, repos: &[String], owner: &Owner) -> Result<Subject, Reply> {
        match owner {
            Owner::Task(task) => local(db, task).map(Subject::Task),
            Owner::Pull(rest) => pull_reviews::subject(repos, rest).map(Subject::Pull),
        }
    }

    /// The key one start at a time holds while it reads the diff.
    fn key(&self) -> String {
        match self {
            Subject::Task(id) => format!("task {id}"),
            Subject::Pull(pull) => format!("{}#{}", pull.repo, pull.number),
        }
    }
}

/// The diff of a guide's pull request, at its current head.
struct At {
    task: Option<i64>,
    repo: String,
    pr: i64,
    head: String,
    files: Value,
    located: diff::Located,
    /// A pull request no task holds: its description as GitHub gave it, and whether it is closed.
    read: Option<(String, bool)>,
}

impl At {
    /// The description, whose block may be the guide and which the run reads.
    fn description(&self) -> String {
        if let Some((body, _)) = &self.read {
            return body.clone();
        }
        match priory_intake::intake::pull_description(&self.repo, self.pr) {
            Ok(description) => description,
            Err(error) => {
                eprintln!("priory: the guide reads no description: {error}");
                String::new()
            }
        }
    }

    fn closed(&self) -> bool {
        self.read.as_ref().is_some_and(|(_, closed)| *closed)
    }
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

/// Where the subject's guide is, or the `none` read that says why it has none. A start reads a
/// pull request no task holds from GitHub afresh, so it writes the guide of the newest head.
fn at(
    db: &Connection,
    home: &Path,
    subject: &Subject,
    fresh: bool,
) -> Result<Result<At, Value>, Reply> {
    let fail = |error: rusqlite::Error| Reply::error(500, &error.to_string());
    let none = |reason: &Value| json!({ "state": "none", "reason": reason });
    let (task, pull, located, read) = match subject {
        Subject::Task(id) => {
            let Some(located) = diff::locate(db, home, *id).map_err(fail)? else {
                return Err(Reply::error(404, "no such task"));
            };
            (Some(*id), own_pull(db, *id).map_err(fail)?, located, None)
        }
        Subject::Pull(pull) => {
            // A start reads GitHub afresh, for the newest head, description and state. With no
            // answer, it would spend a run on an older head and an empty description.
            if fresh {
                match pull_body::read(&pull.repo, pull.number) {
                    Ok(read) => super::description::keep(&pull.repo, pull.number, &read),
                    Err(error) => {
                        let why = match pull_body::unread(&error) {
                            pull_body::Unread::Away => AWAY.to_owned(),
                            _ => pulls::why_unread(&pull.repo, pull.number, &error),
                        };
                        return Err(Reply::json(
                            503,
                            json!({ "state": "none", "reason": why }).to_string(),
                        ));
                    }
                }
            }
            let located = pulls::locate(db, home, &pull.repo, pull.number).map_err(fail)?;
            let read = pulls::github(&pull.repo, pull.number).ok().map(|read| {
                let closed = pull_reviews::state_of(&read) != "open";
                (read.body.unwrap_or_default(), closed)
            });
            let named = (pull.repo.clone(), pull.number as i64);
            (None, Some(named), located, read)
        }
    };
    let files = match diff::files(located.clone(), None, None) {
        Ok(files) => files,
        Err((status, why)) => return Err(Reply::error(status, &why)),
    };
    let (Ok(located), "ready") = (located, files["state"].as_str().unwrap_or_default()) else {
        return Ok(Err(none(&files["reason"])));
    };
    let Some((repo, pr)) = pull else {
        return Ok(Err(none(&json!("the task has no pull request"))));
    };
    Ok(Ok(At {
        task,
        repo,
        pr,
        head: files["head"].as_str().unwrap_or_default().to_owned(),
        files,
        located,
        read,
    }))
}

/// The repository and number of task `id`'s own pull request, the one its branch opened.
fn own_pull(db: &Connection, id: i64) -> rusqlite::Result<Option<(String, i64)>> {
    let pull: Option<String> = db
        .query_row(
            "SELECT substr(resource, 8) FROM pull_requests JOIN tasks ON tasks.id = task
             WHERE task = ?1 AND pull_requests.branch = tasks.branch ORDER BY pull_requests.rowid DESC LIMIT 1",
            [id],
            |row| row.get(0),
        )
        .optional()?;
    Ok(pull
        .as_deref()
        .and_then(|pull| pull.rsplit_once('#'))
        .and_then(|(repo, pr)| Some((repo.to_owned(), pr.parse().ok()?))))
}

/// Why a start found GitHub away, which leaves the guide as it was.
const AWAY: &str = "GitHub did not answer. Try again in a minute.";

/// Why a closed pull request no task holds starts no guide.
const CLOSED: &str = "the pull request is closed, so no guide starts";

/// `GET .../guide`: the guide at the current head, else the newest, marked stale. A read with no
/// guide names the model a run would use.
pub(super) fn read(
    db: &Connection,
    home: &Path,
    repos: &[String],
    owner: &Owner,
    query: &str,
    model: &str,
) -> Reply {
    if !query.is_empty() {
        return Reply::error(400, "guide takes no parameter");
    }
    let subject = match Subject::of(db, repos, owner) {
        Ok(subject) => subject,
        Err(reply) => return reply,
    };
    let at = match at(db, home, &subject, false) {
        Ok(Ok(at)) => at,
        Ok(Err(none)) => return Reply::json(200, none.to_string()),
        Err(reply) => return reply,
    };
    match guide::read(db, &at.repo, at.pr, &at.head) {
        Ok(mut read) if read["state"] == "none" => {
            read["model"] = json!(model);
            // A closed pull request no task holds has no head to start a guide at.
            if at.closed()
                && let Value::Object(fields) = &mut read
            {
                fields.remove("head");
                fields.insert("reason".to_owned(), json!(CLOSED));
            }
            Reply::json(200, read.to_string())
        }
        Ok(read) => Reply::json(200, read.to_string()),
        Err(error) => Reply::error(500, &error.to_string()),
    }
}

/// `POST .../guide`'s body: `{"only": "block"}` stores the description's block for this head and
/// starts no run.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Started {
    #[serde(default)]
    only: Option<Only>,
}

#[derive(serde::Deserialize, Clone, Copy, PartialEq)]
#[serde(rename_all = "snake_case")]
enum Only {
    Block,
}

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
pub(super) fn write(
    db: &Connection,
    home: &Path,
    repos: &[String],
    owner: &Owner,
    act: Act,
    body: &[u8],
) -> Reply {
    let bad = |error: serde_json::Error| Reply::error(400, &error.to_string());
    let subject = match Subject::of(db, repos, owner) {
        Ok(subject) => subject,
        Err(reply) => return reply,
    };
    let (task, pull) = match &subject {
        Subject::Task(id) => match own_pull(db, *id) {
            Ok(own) => (
                *id,
                own.map(|(repo, number)| Pull {
                    repo,
                    number: number as u64,
                }),
            ),
            Err(error) => return Reply::error(500, &error.to_string()),
        },
        Subject::Pull(pull) => (0, Some(pull.clone())),
    };
    let verb = match act {
        Act::Start => {
            return match serde_json::from_slice::<Started>(body) {
                Ok(started) => start(db, home, &subject, started.only),
                Err(error) => bad(error),
            };
        }
        Act::Stop => match serde_json::from_slice::<Stopped>(body) {
            Ok(stopped) => guide::Verb::Stop {
                id: stopped.guide,
                task,
                pull,
            },
            Err(error) => return bad(error),
        },
        Act::Answer => match serde_json::from_slice::<Answered>(body) {
            Ok(answered) => guide::Verb::Answer {
                id: answered.guide,
                task,
                pull,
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
/// valid block for this head in the description is stored as it is, with no run. With `only`
/// set, nothing but that block is stored.
fn start(db: &Connection, home: &Path, subject: &Subject, only: Option<Only>) -> Reply {
    // Before any read, which can wait on a stalled fetch: starts at once hold one write worker.
    let Some(_reading) = Reading::take(subject.key()) else {
        return Reply::json(
            202,
            json!({ "state": "starting", "reason": "another start of this guide reads its diff" })
                .to_string(),
        );
    };
    let at = match at(db, home, subject, true) {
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
    let description = at.description();
    let written = format::in_description(&description);
    let block =
        written.filter(|block| block_head(block).is_some_and(|head| at.head.starts_with(&head)));
    // A block-only start that stores nothing says why the block does not show.
    let unshown = |why: &str| {
        let mut current = current.clone();
        current["block"] = json!(why);
        Reply::json(200, current.to_string())
    };
    // No block for this head: a block-only start stores nothing and reads no diff.
    if only == Some(Only::Block) && block.is_none() {
        return match written {
            Some(_) => unshown("another_head"),
            None => Reply::json(200, current.to_string()),
        };
    }
    let read = diff_read(&at);
    let pull = format::Pull {
        repo: &at.repo,
        number: at.pr,
    };
    let described = block.and_then(|block| {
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
        None if only == Some(Only::Block) => return unshown("refused"),
        None if at.closed() => {
            return Reply::json(
                409,
                json!({ "state": "none", "reason": CLOSED }).to_string(),
            );
        }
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
            let task = match at.task.map(|task| task_text(db, task)).transpose() {
                Ok(task) => task.flatten(),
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
        task: at.task,
        input,
        described,
    };
    match sent(home, guide::Verb::Start(start)) {
        Ok(Ok(_)) => reread(db),
        Ok(Err(refused)) => Reply::error(409, &refused),
        Err(reply) => reply,
    }
}

/// The subjects whose guide a start reads the diff and the description of now. One start reads a
/// subject's at a time, so starts at once take one write worker and not all of them.
static READING: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

/// A subject whose guide one start reads, until it drops.
struct Reading(String);

impl Reading {
    /// Takes `key`, unless another start holds it.
    fn take(key: String) -> Option<Reading> {
        let taken = READING
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(key.clone());
        // Built only when taken, once the lock is let go: a `Reading` that drops locks it again.
        if taken { Some(Reading(key)) } else { None }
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
        let first = Reading::take("task 7001".to_owned());
        let again = Reading::take("task 7001".to_owned());
        let other = Reading::take("owner/repo#7001".to_owned());
        drop(first);
        let after = Reading::take("task 7001".to_owned());

        assert!(again.is_none(), "a second start of the task reads nothing");
        assert!(other.is_some(), "another task reads at the same time");
        assert!(after.is_some(), "the task is free once its start ends");
    }
}
