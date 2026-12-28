//! `GET /api/tasks/{id}/review` and `GET /api/pulls/{owner}/{name}/{number}/review`: the person's
//! drafts on the pull request, each placed on the diff as it is now, the review being held, the
//! reviews sent, and who GitHub's copy is from.

use super::place::{self, Diff};
use super::{DRAFTS, EVENT, PERSON, REVIEW, Side, Subject, TEXT, pull_of};
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::path::Path;

/// The most sent reviews the read lists, newest first.
const SENT: i64 = 10;

/// The review page's read of task `task`, or `None` when there is no such task.
pub(crate) fn read(db: &Connection, home: &Path, task: i64) -> rusqlite::Result<Option<Value>> {
    let known: bool = db.query_row(
        "SELECT EXISTS (SELECT 1 FROM tasks WHERE id = ?1)",
        [task],
        |row| row.get(0),
    )?;
    if !known {
        return Ok(None);
    }
    let Some((repo, pull)) = pull_of(db, task)? else {
        return Ok(Some(json!({
            "state": "none",
            "reason": format!("task {task} has no pull request to review yet"),
        })));
    };
    let subject = format!("{repo}#{pull}");
    let located = crate::diff::locate_pull(db, home, task, &subject)?;
    let subject = Subject {
        repo,
        pull,
        task: Some(task),
    };
    listed(db, &subject, located).map(Some)
}

/// The review page's read of pull request `pull` of `repo`, which no task holds, on the diff at
/// `located`.
pub(crate) fn read_pull(
    db: &Connection,
    repo: &str,
    pull: u64,
    located: Result<crate::diff::Located, crate::diff::Missing>,
) -> rusqlite::Result<Value> {
    let subject = Subject {
        repo: repo.to_owned(),
        pull,
        task: None,
    };
    listed(db, &subject, Some(located))
}

fn listed(
    db: &Connection,
    subject: &Subject,
    located: Option<Result<crate::diff::Located, crate::diff::Missing>>,
) -> rusqlite::Result<Value> {
    let (repo, pull) = (subject.repo.as_str(), subject.pull);
    let paths: Vec<String> = db
        .prepare(
            "SELECT DISTINCT path FROM review_drafts WHERE repo = ?1 AND pull = ?2 AND by = ?3
             AND review IS NULL AND path IS NOT NULL",
        )?
        .query_map(params![repo, pull as i64, PERSON], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let paths: Vec<&str> = paths.iter().map(String::as_str).collect();
    let diff = Diff::now(located, &paths);
    let mut drafts = Vec::new();
    let mut statement = db.prepare(
        "SELECT id, kind, head, path, side, first, last, quote, evidence, x, y, body, at
         FROM review_drafts WHERE repo = ?1 AND pull = ?2 AND by = ?3 AND review IS NULL ORDER BY id",
    )?;
    let mut rows = statement.query(params![repo, pull as i64, PERSON])?;
    while let Some(row) = rows.next()? {
        let mut draft = json!({
            "id": row.get::<_, i64>(0)?,
            "kind": row.get::<_, String>(1)?,
            "head": row.get::<_, String>(2)?,
            "body": row.get::<_, String>(11)?,
            "at": row.get::<_, String>(12)?,
        });
        match row.get::<_, Option<i64>>(8)? {
            Some(evidence) => {
                draft["evidence"] = json!(evidence);
                draft["x"] = json!(row.get::<_, f64>(9)?);
                draft["y"] = json!(row.get::<_, f64>(10)?);
            }
            None => {
                let path: String = row.get(3)?;
                let side: String = row.get(4)?;
                let (first, last): (i64, i64) = (row.get(5)?, row.get(6)?);
                let quote: String = row.get(7)?;
                let head = draft["head"].as_str().unwrap_or_default().to_owned();
                draft["place"] = match &diff {
                    Ok(diff) => {
                        let current = head == diff.head;
                        let side = Side::of(&side).unwrap_or(Side::Right);
                        match diff.shown(&path) {
                            Ok(shown) => {
                                let placed =
                                    place::place(side, first, last, &quote, current, shown);
                                let lines = placed.lines();
                                json!({
                                    "state": placed.name(),
                                    "first": lines.map(|lines| lines.0),
                                    "last": lines.map(|lines| lines.1),
                                })
                            }
                            Err(_) => Value::Null,
                        }
                    }
                    Err(_) => Value::Null,
                };
                draft["path"] = json!(path);
                draft["side"] = json!(side);
                draft["first"] = json!(first);
                draft["last"] = json!(last);
                draft["quote"] = json!(quote);
            }
        }
        drafts.push(draft);
    }
    let held = held(db, repo, pull)?;
    let sent = sent(db, repo, pull)?;
    let waits = match subject.task {
        None => Value::Null,
        Some(task) => db
            .query_row(
                "SELECT id, revision, question FROM asks WHERE task = ?1 AND answer IS NULL
               AND withdrawn IS NULL ORDER BY id DESC LIMIT 1",
                [task],
                |row| {
                    Ok(json!({
                        "ask": row.get::<_, i64>(0)?,
                        "revision": row.get::<_, i64>(1)?,
                        "question": row.get::<_, String>(2)?,
                        "says": "the comments go with your answer to this ask",
                    }))
                },
            )
            .unwrap_or(Value::Null),
    };
    let (head, reason) = match &diff {
        Ok(diff) => (json!(diff.head), Value::Null),
        Err(why) => (Value::Null, json!(why)),
    };
    Ok(json!({
        "state": "ready",
        "repo": repo,
        "pull_request": pull,
        "head": head,
        "diff_reason": reason,
        // A pull request's read names the login it reads itself, kept no longer than a minute.
        "login": if subject.task.is_some() { priory_intake::intake::github_login() } else { None },
        "drafts": drafts,
        "held": held,
        "sent": sent,
        "waits": waits,
        "caps": { "drafts": DRAFTS, "text": TEXT, "review": REVIEW },
    }))
}

/// The comments review `call` sent, as they were written.
fn comments(db: &Connection, call: &str) -> rusqlite::Result<Vec<Value>> {
    db.prepare(
        "SELECT id, kind, head, path, side, first, last, evidence, x, y, body
         FROM review_drafts WHERE review = ?1 ORDER BY id",
    )?
    .query_map([call], |row| {
        Ok(json!({
            "id": row.get::<_, i64>(0)?,
            "kind": row.get::<_, String>(1)?,
            "head": row.get::<_, String>(2)?,
            "path": row.get::<_, Option<String>>(3)?,
            "side": row.get::<_, Option<String>>(4)?,
            "first": row.get::<_, Option<i64>>(5)?,
            "last": row.get::<_, Option<i64>>(6)?,
            "evidence": row.get::<_, Option<i64>>(7)?,
            "x": row.get::<_, Option<f64>>(8)?,
            "y": row.get::<_, Option<f64>>(9)?,
            "body": row.get::<_, String>(10)?,
        }))
    })?
    .collect()
}

fn held(db: &Connection, repo: &str, pull: u64) -> rusqlite::Result<Value> {
    let found = db
        .query_row(
            &format!(
                "SELECT call, due, summary, ask, {EVENT} FROM reviews
                 WHERE repo = ?1 AND pull = ?2 AND by = ?3 AND outcome IS NULL"
            ),
            params![repo, pull as i64, PERSON],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, Option<i64>>(3)?,
                    row.get::<_, String>(4)?,
                ))
            },
        )
        .ok();
    let Some((call, due, summary, ask, event)) = found else {
        return Ok(Value::Null);
    };
    Ok(json!({
        "call": call, "due": due, "summary": summary, "ask": ask, "event": event,
        "comments": comments(db, &call)?,
    }))
}

fn sent(db: &Connection, repo: &str, pull: u64) -> rusqlite::Result<Value> {
    let mut statement = db.prepare(&format!(
        "SELECT call, outcome, ended, summary, ask, prompt, unheard, github, url, github_why,
           tries, next_try, why, login, {EVENT}
         FROM reviews WHERE repo = ?1 AND pull = ?2 AND by = ?3 AND outcome IS NOT NULL
         ORDER BY created DESC LIMIT {SENT}"
    ))?;
    let rows = statement.query_map(params![repo, pull as i64, PERSON], |row| {
        Ok(json!({
            "call": row.get::<_, String>(0)?,
            "outcome": row.get::<_, String>(1)?,
            "ended": row.get::<_, Option<String>>(2)?,
            "summary": row.get::<_, String>(3)?,
            "ask": row.get::<_, Option<i64>>(4)?,
            "agent": { "prompt": row.get::<_, Option<i64>>(5)?, "unheard": row.get::<_, Option<String>>(6)? },
            "github": {
                "state": row.get::<_, String>(7)?,
                "url": row.get::<_, Option<String>>(8)?,
                "why": row.get::<_, Option<String>>(9)?,
                "tries": row.get::<_, i64>(10)?,
                "next_try": row.get::<_, Option<String>>(11)?,
                "login": row.get::<_, Option<String>>(13)?,
            },
            "why": row.get::<_, Option<String>>(12)?,
            "event": row.get::<_, String>(14)?,
        }))
    })?;
    let mut sent = Vec::new();
    for review in rows {
        let mut review = review?;
        let call = review["call"].as_str().unwrap_or_default().to_owned();
        review["comments"] = json!(comments(db, &call)?);
        sent.push(review);
    }
    Ok(Value::Array(sent))
}
