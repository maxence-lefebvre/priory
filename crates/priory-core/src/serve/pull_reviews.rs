//! The review of a pull request no task holds, beside its task twin in `reviews.rs`: its read, the
//! GraphQL gates kept 60 s, and the checks a send passes before it reaches the daemon. Each end is
//! open or says why not, from the same facts the page shows (`reviews::acts`).

use super::reviews::SendBody;
use super::{description, pulls};
use crate::reviews::{self, Event, Pull, acts};
use priory_intake::intake::pull_body::{self, Gates, PullBody};
use priory_runtime::http::Reply;
use rusqlite::Connection;
use serde_json::{Value, json};
use std::path::Path;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

/// How long a read of the gates answers again, as the description's read does.
const FRESH: Duration = Duration::from_secs(60);
const KEPT: usize = 16;

type Kept = (String, Instant, Result<Gates, String>);
static GATES: Mutex<Vec<Kept>> = Mutex::new(Vec::new());

/// The pull request `rest`, `owner/name/number`, names, in the factory's spelling.
pub(super) fn subject(repos: &[String], rest: &str) -> Result<Pull, Reply> {
    let asked = pulls::address(rest).map_err(|why| Reply::error(400, &why))?;
    let Some(repo) = pulls::named(repos, &asked.repo) else {
        let why = format!("Priory does not know {}: no factory names it.", asked.repo);
        return Err(Reply::error(404, &why));
    };
    Ok(Pull {
        repo: repo.to_owned(),
        number: asked.number,
    })
}

/// The gates of `pull`, from GitHub when `fresh` or when the kept read is older than a minute.
fn gates(pull: &Pull, fresh: bool) -> Result<Gates, String> {
    let key = format!("{}#{}", pull.repo, pull.number);
    let now = Instant::now();
    if !fresh {
        let kept = GATES.lock().unwrap_or_else(PoisonError::into_inner);
        let found = kept
            .iter()
            .find(|(kept, at, _)| *kept == key && now.duration_since(*at) < FRESH);
        if let Some((.., read)) = found {
            return read.clone();
        }
    }
    let read = pull_body::gates(&pull.repo, pull.number).inspect_err(|error| {
        eprintln!("priory: read the gates of {key}: {error}");
    });
    let mut kept = GATES.lock().unwrap_or_else(PoisonError::into_inner);
    kept.retain(|(kept, ..)| *kept != key);
    kept.push((key, now, read.clone()));
    if kept.len() > KEPT {
        drop(kept.remove(0));
    }
    read
}

/// `open`, `closed` or `merged`.
pub(super) fn state_of(pull: &PullBody) -> &'static str {
    match (pull.merged, pull.state.as_deref()) {
        (true, _) => "merged",
        (false, Some("closed")) => "closed",
        _ => "open",
    }
}

/// Each end of the review, open or with the reason it is not, and whether an approval may merge.
fn ends(pull: &Pull, github: &Result<PullBody, String>, gates: &Result<Gates, String>) -> Value {
    let login = priory_intake::intake::github_login();
    let gates = gates.as_ref().map_err(String::as_str);
    let end = |event: Event| -> Value {
        let open = match github {
            Ok(read) => acts::open(
                &acts::Facts {
                    repo: &pull.repo,
                    number: pull.number,
                    state: state_of(read),
                    author: read.user.as_ref().map(|user| user.login.as_str()),
                    login: login.as_deref(),
                    gates,
                },
                event,
            ),
            Err(_) => Err("GitHub did not answer. Read it again in a minute".to_owned()),
        };
        match open {
            Ok(()) => json!({ "open": true }),
            Err(why) => json!({ "open": false, "why": why }),
        }
    };
    json!({
        "comment": end(Event::Comment),
        "approve": end(Event::Approve),
        "request_changes": end(Event::RequestChanges),
        "merges": acts::merges(gates),
    })
}

/// `GET /api/pulls/{owner}/{name}/{number}/review`: the drafts and reviews, the login, and each
/// end with why it is shut.
pub(super) fn read(db: &Connection, home: &Path, pull: &Pull) -> Reply {
    let located = match pulls::locate(db, home, &pull.repo, pull.number) {
        Ok(located) => located,
        Err(error) => return Reply::error(500, &error.to_string()),
    };
    let mut read = match reviews::read_pull(db, &pull.repo, pull.number, located) {
        Ok(read) => read,
        Err(error) => return Reply::error(500, &error.to_string()),
    };
    let github = pulls::github(&pull.repo, pull.number);
    let gates = gates(pull, false);
    read["ends"] = ends(pull, &github, &gates);
    if let Ok(found) = &github {
        read["author"] = json!(found.user.as_ref().map(|user| &user.login));
        read["pull_state"] = json!(state_of(found));
    }
    Reply::json(200, read.to_string())
}

/// `GET /api/pulls/{owner}/{name}/{number}/review/merges`: whether an approval may merge it now,
/// read from GitHub again, as at an Approve's first tap.
pub(super) fn merges(pull: &Pull) -> Reply {
    let gates = gates(pull, true);
    let merges = acts::merges(gates.as_ref().map_err(String::as_str));
    Reply::json(200, json!({ "merges": merges }).to_string())
}

/// Whether `body` may go to the daemon as a review of `pull`: its end is open, an approval names
/// the head GitHub has now, and one that may merge carries the second tap.
pub(super) fn sendable(pull: &Pull, body: &SendBody) -> Result<(), Reply> {
    let name = format!("{}#{}", pull.repo, pull.number);
    // An approval reads the head again, outside the minute the page's reads are kept.
    let github = match body.event {
        Event::Approve => pull_body::read(&pull.repo, pull.number)
            .inspect(|read| description::keep(&pull.repo, pull.number, read)),
        _ => pulls::github(&pull.repo, pull.number),
    };
    let gates = gates(pull, false);
    let ends = ends(pull, &github, &gates);
    let key = match body.event {
        Event::Comment => "comment",
        Event::Approve => "approve",
        Event::RequestChanges => "request_changes",
    };
    if ends[key]["open"] != true {
        let why = ends[key]["why"].as_str().unwrap_or("this end is shut");
        return Err(Reply::error(409, why));
    }
    if body.event == Event::Approve {
        let head = github.as_ref().map(|read| read.head.sha.as_str());
        if let Ok(head) = head
            && head != body.head
        {
            return Err(Reply::error(409, &reviews::pushed(head)));
        }
        if let Some(reason) = ends["merges"].as_str()
            && !body.merges
        {
            let why = format!(
                "Approving {name} may merge it at once: {reason}. Tap Approve again to approve it anyway."
            );
            return Err(Reply::error(409, &why));
        }
    }
    if body.event != Event::Approve && body.drafts.is_empty() && body.summary.trim().is_empty() {
        return Err(Reply::error(
            422,
            "Comment and Request changes send a summary or a comment: write one first",
        ));
    }
    Ok(())
}
