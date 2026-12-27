//! The review endpoints under `/api/tasks/{id}/review` (docs/daemon/reviews.md). Each write goes
//! to the daemon as one `review` line. Another runner's task keeps its drafts and its diff there.

use super::{decode, line, send};
use crate::reviews::{self, Draft, Line, Write};
use crate::{runners, tools::Called};
use priory_runtime::http::Reply;
use rusqlite::Connection;
use std::path::Path;

/// A review write, by its path under the task.
#[derive(Debug, PartialEq)]
pub(super) enum Act<'a> {
    Send,
    Draft,
    Undraft(&'a str),
    /// `DELETE`: the undo of the review sent with this call id.
    Withdraw(&'a str),
    Retry(&'a str),
}

impl<'a> Act<'a> {
    /// The task and the write of `path`, if it is one.
    pub(super) fn of(path: &'a str) -> Option<(&'a str, Act<'a>)> {
        let rest = path.strip_prefix("/api/tasks/")?;
        let (task, rest) = rest.split_once("/review")?;
        let act = match rest {
            "" => Act::Send,
            "/drafts" => Act::Draft,
            rest => {
                let rest = rest.strip_prefix('/')?;
                if let Some(draft) = rest
                    .strip_prefix("drafts/")
                    .and_then(|rest| rest.strip_suffix("/delete"))
                {
                    Act::Undraft(draft)
                } else if let Some(call) = rest.strip_suffix("/retry") {
                    Act::Retry(call)
                } else if !rest.contains('/') {
                    Act::Withdraw(rest)
                } else {
                    return None;
                }
            }
        };
        Some((task, act))
    }
}

/// `POST /api/tasks/{id}/review`'s body.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct SendBody {
    #[serde(default)]
    drafts: Vec<i64>,
    #[serde(default)]
    summary: String,
    head: String,
    answer: Option<AnswerBody>,
    hold_ms: Option<u64>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct AnswerBody {
    ask: i64,
    revision: i64,
    option: Option<String>,
    text: Option<String>,
    #[serde(default)]
    run: bool,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Empty {}

/// The task's id here, or the reply for a task that is not here.
fn local(db: &Connection, task: &str) -> Result<i64, Reply> {
    let named = decode(task).map(|named| runners::named(db, &named));
    match named {
        Some(Ok(Some(runners::Named::Local(id)))) => Ok(id),
        Some(Err(error)) => Err(Reply::error(500, &error.to_string())),
        _ => Err(elsewhere(task)),
    }
}

/// The refusal for a task named `<runner>:<key>`: its drafts and its diff stay on its runner.
fn elsewhere(task: &str) -> Reply {
    match decode(task)
        .as_deref()
        .and_then(|named| named.split_once(':'))
    {
        Some((runner, _)) => Reply::error(
            404,
            &format!(
                "the review stays on runner {runner}: open the task in that runner's web view"
            ),
        ),
        None => Reply::error(404, "no such task"),
    }
}

/// `GET /api/tasks/{id}/review`.
pub(super) fn read(db: &Connection, home: &Path, task: &str, query: &str) -> Reply {
    if !query.is_empty() {
        return Reply::error(400, "review takes no parameter");
    }
    let id = match local(db, task) {
        Ok(id) => id,
        Err(reply) => return reply,
    };
    match reviews::read(db, home, id) {
        Ok(Some(read)) => Reply::json(200, read.to_string()),
        Ok(None) => Reply::error(404, "no such task"),
        Err(error) => Reply::error(500, &error.to_string()),
    }
}

/// Sends a review write to the daemon, and answers with its reply.
pub(super) fn write(db: &Connection, home: &Path, task: &str, act: &Act, body: &[u8]) -> Reply {
    let task = match local(db, task) {
        Ok(id) => id,
        Err(reply) => return reply,
    };
    let review = match written(task, act, body) {
        Ok(review) => review,
        Err(reply) => return reply,
    };
    let reply = match send(home, &line(&review)) {
        Ok(reply) => reply,
        Err(reply) => return reply,
    };
    match serde_json::from_str::<Result<String, String>>(&reply) {
        Ok(Ok(done)) => Reply::json(200, serde_json::json!({ "ok": done }).to_string()),
        Ok(Err(refused)) => {
            let (status, why) = reviews::status(&refused);
            Reply::error(status, why)
        }
        Err(error) => Reply::error(500, &format!("unreadable reply {reply:?}: {error}")),
    }
}

/// The socket line of a review write to `task`.
fn written(task: i64, act: &Act, body: &[u8]) -> Result<Called<Line>, Reply> {
    let bad = |error: serde_json::Error| Reply::error(400, &error.to_string());
    let call = |call: &str| {
        uuid::Uuid::parse_str(call)
            .map_err(|_| Reply::error(400, &format!("{call:?} is not a call id")))
    };
    let (review, call) = match act {
        Act::Draft => {
            let mut draft: Called<Draft> = serde_json::from_slice(body).map_err(bad)?;
            draft.write.task = task;
            (Write::Draft(draft.write), draft.call)
        }
        Act::Undraft(draft) => {
            let empty: Called<Empty> = serde_json::from_slice(body).map_err(bad)?;
            let draft = draft
                .parse()
                .map_err(|_| Reply::error(404, &format!("there is no draft {draft}")))?;
            (Write::Undraft { task, draft }, empty.call)
        }
        Act::Send => {
            let sent: Called<SendBody> = serde_json::from_slice(body).map_err(bad)?;
            if sent.call.is_none() {
                return Err(Reply::error(
                    400,
                    "send call with a review: its undo names it",
                ));
            }
            let body = sent.write;
            let answer = match body.answer {
                None => None,
                Some(answer) => {
                    let text = match (answer.option, answer.text) {
                        (Some(text), None) | (None, Some(text)) => text,
                        _ => return Err(Reply::error(400, "send one of option and text")),
                    };
                    Some(reviews::Answered {
                        ask: answer.ask,
                        revision: answer.revision,
                        text,
                        run: answer.run,
                    })
                }
            };
            let send = reviews::Send {
                task,
                drafts: body.drafts,
                summary: body.summary,
                head: body.head,
                answer,
                hold_ms: body.hold_ms,
            };
            (Write::Send(send), sent.call)
        }
        Act::Withdraw(withdrawn) => (
            Write::Withdraw {
                task,
                call: call(withdrawn)?,
            },
            None,
        ),
        Act::Retry(retried) => {
            let empty: Called<Empty> = serde_json::from_slice(body).map_err(bad)?;
            (
                Write::Retry {
                    task,
                    call: call(retried)?,
                },
                empty.call,
            )
        }
    };
    Ok(Called {
        write: Line { review },
        call,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_review_path_names_its_task_and_act() {
        let of = Act::of;
        assert_eq!(of("/api/tasks/7/review"), Some(("7", Act::Send)));
        assert_eq!(of("/api/tasks/7/review/drafts"), Some(("7", Act::Draft)));
        assert_eq!(
            of("/api/tasks/7/review/drafts/3/delete"),
            Some(("7", Act::Undraft("3")))
        );
        assert_eq!(
            of("/api/tasks/7/review/c1"),
            Some(("7", Act::Withdraw("c1")))
        );
        assert_eq!(
            of("/api/tasks/7/review/c1/retry"),
            Some(("7", Act::Retry("c1")))
        );
        assert_eq!(of("/api/tasks/7/review/c1/other"), None);
        assert_eq!(of("/api/tasks/7/reviews"), None);
    }

    proptest::proptest! {
        #[test]
        fn a_review_body_parses_or_is_refused_without_panicking(
            body in "\\PC{0,120}", act in 0usize..5,
        ) {
            let act = [Act::Send, Act::Draft, Act::Undraft("1"), Act::Withdraw("x"), Act::Retry("y")]
                .into_iter().nth(act).unwrap();
            let _ = written(1, &act, body.as_bytes());
        }
    }
}
