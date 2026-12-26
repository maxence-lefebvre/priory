//! The copy of a sent review on GitHub: one review of plain comments, posted with the `gh` login
//! of this runner. A post that may have reached GitHub is found by its mark before any new try,
//! so a review is never posted twice and never lost.

use super::place::{self, Diff, Placed};
use super::send::{Sent, sent_with};
use super::{Anchor, NOW_MS, refused};
use priory_runtime::runtime::{self, PostFailed, REVIEW_MARK};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::{Value, json};
use std::path::Path;

/// How long a review keeps trying to reach GitHub before the desk says it did not.
const TRYING: &str = "-30 minutes";
/// The most reviews one tick posts or looks for.
const PER_TICK: usize = 3;

/// The line that marks the copy of review `call`.
pub(crate) fn mark(call: &str) -> String {
    format!("{REVIEW_MARK}{call} -->")
}

/// Posts, or looks for, each review whose copy is due on GitHub.
pub(crate) fn tick(db: &mut Connection, home: &Path) -> rusqlite::Result<()> {
    let due = db
        .prepare(&format!(
            "SELECT call FROM reviews WHERE github IN ('due', 'posting', 'unsure')
             AND next_try <= {NOW_MS} ORDER BY next_try LIMIT {PER_TICK}"
        ))?
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for call in due {
        copy(db, home, &call)?;
    }
    Ok(())
}

struct Due {
    repo: String,
    pull: u64,
    task: Option<i64>,
    summary: String,
    github: String,
    login: Option<String>,
    flat: bool,
    late: bool,
    why: Option<String>,
}

fn copy(db: &mut Connection, home: &Path, call: &str) -> rusqlite::Result<()> {
    let due = db.query_row(
        &format!(
            "SELECT repo, pull, task, summary, github, login, flat,
               first_try IS NOT NULL AND first_try < strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '{TRYING}'),
               github_why
             FROM reviews WHERE call = ?1"
        ),
        [call],
        |row| {
            Ok(Due {
                repo: row.get(0)?,
                pull: row.get::<_, i64>(1)? as u64,
                task: row.get(2)?,
                summary: row.get(3)?,
                github: row.get(4)?,
                login: row.get(5)?,
                flat: row.get(6)?,
                late: row.get(7)?,
                why: row.get(8)?,
            })
        },
    )?;
    if due.late {
        let why = due.why.as_deref().unwrap_or("GitHub did not answer");
        return failed(db, call, &due, &format!("for 30 minutes: {why}"));
    }
    let Some(login) = due
        .login
        .clone()
        .or_else(|| priory_intake::intake::github_login().map(str::to_owned))
    else {
        return later(db, call, "gh names no login to post as");
    };
    let mark = mark(call);
    // A post that may have reached GitHub posts nothing new until a read of every page says no.
    if due.github != "due" {
        match priory_intake::intake::review_with(&due.repo, due.pull, &mark, &login) {
            Ok(Some((_, url))) => return posted(db, call, &url),
            Ok(None) => {}
            Err(why) => return later(db, call, &format!("reading the reviews failed: {why}")),
        }
    }
    let Some(task) = due.task else {
        return failed(
            db,
            call,
            &due,
            "it names no task, whose diff places its comments",
        );
    };
    let comments = sent_with(db, call)?;
    let paths: Vec<&str> = comments
        .iter()
        .filter_map(|comment| match &comment.anchor {
            Anchor::Line { path, .. } => Some(path.as_str()),
            Anchor::Shot { .. } => None,
        })
        .collect();
    let diff = match Diff::now(db, home, task, &paths)? {
        Ok(diff) => diff,
        Err(why) => return later(db, call, &format!("the diff is not ready: {why}")),
    };
    let review = match payload(&diff, &due, &comments, &mark) {
        Ok(review) => review,
        Err(why) => return later(db, call, &format!("the diff is not ready: {why}")),
    };
    db.execute(
        &format!(
            "UPDATE reviews SET github = 'posting', tries = tries + 1, login = ?2,
               first_try = coalesce(first_try, {NOW_MS}) WHERE call = ?1"
        ),
        params![call, login],
    )?;
    let body = serde_json::to_vec(&review).expect("a review serializes");
    match runtime::post_review(&due.repo, due.pull, &body) {
        Ok(reply) => {
            let reply: Value = serde_json::from_str(&reply).unwrap_or(Value::Null);
            match reply["html_url"].as_str() {
                Some(url) => posted(db, call, url),
                None => unsure(db, call, "GitHub's answer named no review"),
            }
        }
        Err(PostFailed::Unsure(why)) => unsure(db, call, &why),
        // Nothing was posted: the next try puts every comment in the review's body.
        Err(PostFailed::Refused { why, lines: true }) if !due.flat => {
            db.execute(
                &format!(
                    "UPDATE reviews SET github = 'due', flat = 1, next_try = {NOW_MS}, github_why = ?2
                     WHERE call = ?1"
                ),
                params![call, why],
            )?;
            Ok(())
        }
        Err(PostFailed::Refused { why, .. }) => failed(db, call, &due, &why),
    }
}

/// GitHub's body for the review: one comment per line it can take, every other comment in the
/// body with its file and line, and the mark on the body and on each comment.
fn payload(diff: &Diff, due: &Due, comments: &[Sent], mark: &str) -> Result<Value, String> {
    let mut inline = Vec::new();
    let mut outside = Vec::new();
    for comment in comments {
        let Anchor::Line {
            path,
            side,
            first,
            last,
            quote,
        } = &comment.anchor
        else {
            continue;
        };
        let placed = match due.flat {
            true => Placed::Outside,
            false => place::place(
                *side,
                *first,
                *last,
                quote,
                comment.head == diff.head,
                diff.shown(path)?,
            ),
        };
        let Some((start, line)) = placed.lines() else {
            let why = match placed {
                Placed::Older => "on an older commit",
                _ => "outside the diff",
            };
            let lines = match first == last {
                true => format!("line {first}"),
                false => format!("lines {first} to {last}"),
            };
            let quoted: String = quote.lines().map(|line| format!("> {line}\n")).collect();
            outside.push(format!(
                "`{path}` {lines}, {why}:\n\n{quoted}\n{}",
                comment.body
            ));
            continue;
        };
        let mut posted = json!({
            "path": path,
            "line": line,
            "side": side.name(),
            "body": format!("{}\n\n{mark}", comment.body),
        });
        if start != line {
            posted["start_line"] = json!(start);
            posted["start_side"] = json!(side.name());
        }
        inline.push(posted);
    }
    let mut body: Vec<String> = Vec::new();
    if !due.summary.trim().is_empty() {
        body.push(due.summary.clone());
    }
    body.extend(outside);
    body.push(mark.to_owned());
    Ok(json!({
        "commit_id": diff.head,
        "event": "COMMENT",
        "body": body.join("\n\n"),
        "comments": inline,
    }))
}

fn posted(db: &Connection, call: &str, url: &str) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE reviews SET github = 'posted', url = ?2, github_why = NULL, next_try = NULL
         WHERE call = ?1",
        params![call, url],
    )?;
    Ok(())
}

/// The post may have reached GitHub: the next try reads first, after a wait that doubles from 5 s
/// up to 10 minutes.
fn unsure(db: &Connection, call: &str, why: &str) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE reviews SET github = 'unsure', github_why = ?2,
           next_try = strftime('%Y-%m-%dT%H:%M:%fZ', 'now',
             '+' || min(600, 5 << max(0, min(tries, 8) - 1)) || ' seconds')
         WHERE call = ?1",
        params![call, why],
    )?;
    Ok(())
}

/// Nothing reached GitHub yet: the same state tries again after the same wait.
fn later(db: &Connection, call: &str, why: &str) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE reviews SET github_why = ?2, first_try = coalesce(first_try,
             strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
           next_try = strftime('%Y-%m-%dT%H:%M:%fZ', 'now',
             '+' || min(600, 5 << max(0, min(tries, 8) - 1)) || ' seconds'),
           tries = tries + 1
         WHERE call = ?1",
        params![call, why],
    )?;
    Ok(())
}

/// The copy did not reach GitHub: the desk says so, and the comments stay with their review.
fn failed(db: &Connection, call: &str, due: &Due, why: &str) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE reviews SET github = 'failed', github_why = ?2, next_try = NULL WHERE call = ?1",
        params![call, why],
    )?;
    let line = format!(
        "the review of {}#{} did not reach GitHub: {why}. Its comments reached the agent; retry it from the review page",
        due.repo, due.pull
    );
    crate::post::report(db, "priory", &line)
        .map_err(|why| rusqlite::Error::ToSqlConversionFailure(why.into()))
}

/// `POST /api/tasks/{id}/review/{call}/retry`: tries a failed copy again, reading GitHub first.
pub(super) fn retry(
    tx: &Transaction,
    task: i64,
    call: uuid::Uuid,
) -> rusqlite::Result<Result<String, String>> {
    let call = call.to_string();
    let github: Option<(Option<i64>, String)> = tx
        .query_row(
            "SELECT task, github FROM reviews WHERE call = ?1",
            [&call],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    match github {
        Some((Some(of), github)) if of == task && github == "failed" => {
            tx.execute(
                &format!(
                    "UPDATE reviews SET github = 'unsure', first_try = NULL, tries = 0,
                       next_try = {NOW_MS} WHERE call = ?1"
                ),
                [&call],
            )?;
            Ok(Ok(format!("review {call} tries GitHub again")))
        }
        Some((Some(of), github)) if of == task => Ok(Err(refused(
            409,
            format!("review {call} is {github} on GitHub, not failed"),
        ))),
        _ => Ok(Err(refused(
            404,
            format!("task {task} sent no review {call}"),
        ))),
    }
}
