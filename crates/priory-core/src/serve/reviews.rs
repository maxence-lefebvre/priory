//! The review endpoints under `/api/tasks/{id}/review` and `/api/pulls/{owner}/{name}/{number}/review`
//! (docs/daemon/reviews.md). Each write goes to the daemon as one `review` line. Another runner's
//! task keeps its drafts and its diff there. A send or a retry from inside a run is refused here,
//! since a review speaks to GitHub in the person's name.

use super::{decode, line, pull_reviews, send};
use crate::reviews::{self, Draft, Event, Line, Pull, Write};
use crate::{runners, tools::Called};
use priory_runtime::http::{Reply, Request};
use rusqlite::Connection;
use std::path::Path;

/// What a review path is on: a task, as the path names it, or a pull request no task holds, by
/// the `owner/name/number` after `/api/pulls/`.
#[derive(Debug, PartialEq)]
pub(super) enum Owner<'a> {
    Task(&'a str),
    Pull(&'a str),
}

/// A review write, by its path under the task or the pull request.
#[derive(Debug, PartialEq)]
pub(super) enum Act<'a> {
    Send,
    Draft,
    Undraft(&'a str),
    /// `DELETE`: the undo of the review sent with this call id.
    Withdraw(&'a str),
    Retry(&'a str),
    /// `GET` only, on a pull request: whether an approval may merge it, read from GitHub now.
    Merges,
}

impl<'a> Act<'a> {
    /// What `path` is on and its write, if it is one.
    pub(super) fn of(path: &'a str) -> Option<(Owner<'a>, Act<'a>)> {
        if let Some(rest) = path.strip_prefix("/api/pulls/") {
            let mut parts = rest.splitn(4, '/');
            let (owner, name, number) = (parts.next()?, parts.next()?, parts.next()?);
            let rest = parts.next()?.strip_prefix("review")?;
            let named = &path["/api/pulls/".len()..][..owner.len() + name.len() + number.len() + 2];
            let act = match rest {
                "/merges" => Act::Merges,
                rest => Act::under(rest)?,
            };
            return Some((Owner::Pull(named), act));
        }
        let rest = path.strip_prefix("/api/tasks/")?;
        let (task, rest) = rest.split_once("/review")?;
        Some((Owner::Task(task), Act::under(rest)?))
    }

    /// The write of the path after `/review`.
    fn under(rest: &'a str) -> Option<Act<'a>> {
        Some(match rest {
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
        })
    }
}

/// `POST .../review`'s body.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SendBody {
    #[serde(default)]
    pub(super) drafts: Vec<i64>,
    #[serde(default)]
    pub(super) summary: String,
    pub(super) head: String,
    answer: Option<AnswerBody>,
    hold_ms: Option<u64>,
    /// What the review sends with its comments: only a pull request no task holds takes another
    /// than `COMMENT`.
    #[serde(default)]
    pub(super) event: Event,
    /// The second tap of an approval that may merge the pull request at once.
    #[serde(default)]
    pub(super) merges: bool,
    /// The login the page named on a pull request's ends.
    pub(super) login: Option<String>,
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

/// What a write names: a task here, or a pull request the factory names.
enum Named {
    Task(i64),
    Pull(Pull),
}

/// The task's id here, or the reply for a task that is not here.
fn local(db: &Connection, task: &str) -> Result<i64, Reply> {
    let named = decode(task).map(|named| runners::named(db, &named));
    match named {
        Some(Ok(Some(runners::Named::Local(id)))) => Ok(id),
        Some(Err(error)) => Err(Reply::error(500, &error.to_string())),
        _ => Err(elsewhere(task)),
    }
}

fn named(db: &Connection, repos: &[String], owner: &Owner) -> Result<Named, Reply> {
    match owner {
        Owner::Task(task) => local(db, task).map(Named::Task),
        Owner::Pull(rest) => pull_reviews::subject(repos, rest).map(Named::Pull),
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

/// `GET .../review`, and `GET /api/pulls/.../review/merges`.
pub(super) fn read(
    db: &Connection,
    home: &Path,
    repos: &[String],
    owner: &Owner,
    act: &Act,
    query: &str,
) -> Reply {
    if !query.is_empty() {
        return Reply::error(400, "review takes no parameter");
    }
    let named = match named(db, repos, owner) {
        Ok(named) => named,
        Err(reply) => return reply,
    };
    let id = match (named, act) {
        (Named::Pull(pull), Act::Merges) => return pull_reviews::merges(&pull),
        (Named::Pull(pull), _) => return pull_reviews::read(db, home, &pull),
        (Named::Task(_), Act::Merges) => return Reply::error(404, "no such path"),
        (Named::Task(id), _) => id,
    };
    match reviews::read(db, home, id) {
        Ok(Some(read)) => Reply::json(200, read.to_string()),
        Ok(None) => Reply::error(404, "no such task"),
        Err(error) => Reply::error(500, &error.to_string()),
    }
}

/// Sends a review write to the daemon, and answers with its reply.
pub(super) fn write(
    db: &Connection,
    home: &Path,
    repos: &[String],
    request: &Request,
    owner: &Owner,
    act: &Act,
) -> Reply {
    if matches!(act, Act::Merges) {
        return Reply::error(405, "only GET is served");
    }
    if matches!(act, Act::Send | Act::Retry(_))
        && let Some(why) = refusal(request.peer)
    {
        return Reply::error(403, &why);
    }
    let named = match named(db, repos, owner) {
        Ok(named) => named,
        Err(reply) => return reply,
    };
    let sendable = |pull: &Pull, body: &SendBody| pull_reviews::sendable(db, pull, body);
    let review = match written(named, act, request.body, &sendable) {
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

/// Why a send or a retry over the connection `peer` cannot act as the person: a review goes to
/// GitHub in their name. A connection whose ends the server could not read is refused too.
fn refusal(peer: Option<(std::net::SocketAddr, std::net::SocketAddr)>) -> Option<String> {
    use priory_runtime::peer::{self, Refused};
    let head = "a review goes to GitHub in the person's name";
    let unknown = |why: &str| {
        format!(
            "{head}, and Priory could not tell which program sent this request ({why}). Priory changed nothing. An ssh -L tunnel is a likely cause, since sshd holds its end where Priory cannot look. Send it again from the page on this machine, or through tailscale serve, in a browser started outside any run."
        )
    };
    let Some((client, server)) = peer else {
        return Some(unknown("the connection named no address"));
    };
    match peer::http_refusal(client, server)? {
        Refused::Run(why) => Some(format!(
            "{head}, and this request comes from inside a run ({why}). Priory changed nothing."
        )),
        Refused::Unknown(why) => Some(unknown(&why)),
    }
}

/// The socket line of a review write on `named`.
fn written(
    named: Named,
    act: &Act,
    body: &[u8],
    sendable: &dyn Fn(&Pull, &SendBody) -> Result<(), Reply>,
) -> Result<Called<Line>, Reply> {
    let bad = |error: serde_json::Error| Reply::error(400, &error.to_string());
    let call = |call: &str| {
        uuid::Uuid::parse_str(call)
            .map_err(|_| Reply::error(400, &format!("{call:?} is not a call id")))
    };
    let (task, pull) = match named {
        Named::Task(task) => (task, None),
        Named::Pull(pull) => (0, Some(pull)),
    };
    let (review, call) = match act {
        Act::Draft => {
            let mut draft: Called<Draft> = serde_json::from_slice(body).map_err(bad)?;
            draft.write.task = task;
            draft.write.pull = pull;
            (Write::Draft(draft.write), draft.call)
        }
        Act::Undraft(draft) => {
            let empty: Called<Empty> = serde_json::from_slice(body).map_err(bad)?;
            let draft = draft
                .parse()
                .map_err(|_| Reply::error(404, &format!("there is no draft {draft}")))?;
            (Write::Undraft { task, pull, draft }, empty.call)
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
            if let Some(pull) = &pull {
                sendable(pull, &body)?;
            }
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
                pull,
                drafts: body.drafts,
                summary: body.summary,
                head: body.head,
                answer,
                hold_ms: body.hold_ms,
                event: body.event,
                login: body.login,
                merges: body.merges,
            };
            (Write::Send(send), sent.call)
        }
        Act::Withdraw(withdrawn) => (
            Write::Withdraw {
                task,
                pull,
                call: call(withdrawn)?,
            },
            None,
        ),
        Act::Retry(retried) => {
            let empty: Called<Empty> = serde_json::from_slice(body).map_err(bad)?;
            (
                Write::Retry {
                    task,
                    pull,
                    call: call(retried)?,
                },
                empty.call,
            )
        }
        Act::Merges => return Err(Reply::error(405, "only GET is served")),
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
    fn each_review_path_names_its_task_or_pull_request_and_act() {
        let of = Act::of;
        let task = |act| Some((Owner::Task("7"), act));
        assert_eq!(of("/api/tasks/7/review"), task(Act::Send));
        assert_eq!(of("/api/tasks/7/review/drafts"), task(Act::Draft));
        assert_eq!(
            of("/api/tasks/7/review/drafts/3/delete"),
            task(Act::Undraft("3"))
        );
        assert_eq!(of("/api/tasks/7/review/c1"), task(Act::Withdraw("c1")));
        assert_eq!(of("/api/tasks/7/review/c1/retry"), task(Act::Retry("c1")));
        assert_eq!(of("/api/tasks/7/review/c1/other"), None);
        assert_eq!(of("/api/tasks/7/reviews"), None);

        let pull = |act| Some((Owner::Pull("acme/review/12"), act));
        assert_eq!(of("/api/pulls/acme/review/12/review"), pull(Act::Send));
        assert_eq!(
            of("/api/pulls/acme/review/12/review/drafts/4/delete"),
            pull(Act::Undraft("4"))
        );
        assert_eq!(
            of("/api/pulls/acme/review/12/review/merges"),
            pull(Act::Merges)
        );
        assert_eq!(of("/api/pulls/acme/review/12"), None);
        assert_eq!(of("/api/pulls/acme/review/12/files"), None);
        assert_eq!(of("/api/pulls/acme/review/12/reviews"), None);
    }

    proptest::proptest! {
        #[test]
        fn a_review_body_parses_or_is_refused_without_panicking(
            body in "\\PC{0,120}", act in 0usize..5,
        ) {
            let act = [Act::Send, Act::Draft, Act::Undraft("1"), Act::Withdraw("x"), Act::Retry("y")]
                .into_iter().nth(act).unwrap();
            let _ = written(Named::Task(1), &act, body.as_bytes(), &|_, _| Ok(()));
        }

        #[test]
        fn any_path_is_read_or_refused_without_panicking(rest in "[a-z0-9/._%-]{0,40}") {
            let _ = Act::of(&format!("/api/pulls/{rest}"));
        }
    }
}
