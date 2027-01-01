//! Writes to another runner's asks, tasks and memories, published on the log.

use super::{AnswerBody, DismissBody, Empty, Remote, Write, decode};
use crate::{runners, tools};
use priory_intake::intake::{ASK_ANSWERED, ASK_DISMISSED};
use priory_runtime::http::Reply;
use rusqlite::{Connection, OptionalExtension};

/// An answer or dismiss of `<runner>:<ask>`, another runner's ask, which this machine does not
/// apply: it checks the ask against its mirror, publishes the write on the log for that runner and
/// answers `202` with the submission. `None` for a write to this machine's own ask.
pub(super) fn remote_write(
    db: &Connection,
    remote: &Remote,
    write: &Write,
    body: &[u8],
) -> Option<Reply> {
    if let Write::Act(task, "give") = write {
        return Some(remote_give(db, remote, task, body));
    }
    if let Write::Act(task, act) = write {
        if *act == "unsay" && task.parse::<i64>().is_err() {
            let refused =
                "unsay takes a task of this runner: take the prompt back on its own runner";
            return Some(Reply::error(400, refused));
        }
        return remote_act(db, remote, task, act, body);
    }
    let (Write::Answer(ask) | Write::Dismiss(ask)) = write else {
        return None;
    };
    let (runner, id) = ask.split_once(':')?;
    if tools::ask_named(db, ask).is_ok() {
        return None;
    }
    let bad = |error: serde_json::Error| Reply::error(400, &error.to_string());
    let reply = (|| {
        if !remote.runners.iter().any(|known| known == runner) {
            let refused = format!("runner {runner} has no runner file in runners/");
            return Err(Reply::error(404, &refused));
        }
        let gone = || Reply::error(404, &format!("there is no ask {ask}"));
        let id: i64 = id.parse().map_err(|_| gone())?;
        let (kind, revision, data, call) = match write {
            Write::Answer(_) => {
                let body: AnswerBody = serde_json::from_slice(body).map_err(bad)?;
                let text = match (body.option, body.text) {
                    (Some(text), None) | (None, Some(text)) => text,
                    _ => return Err(Reply::error(400, "send one of option and text")),
                };
                let answer = tools::Answer {
                    ask: id,
                    revision: body.revision,
                    text,
                    run: body.run,
                    by: "serve".to_owned(),
                    comments: Vec::new(),
                };
                let data = serde_json::to_value(&answer).expect("an answer serializes");
                (ASK_ANSWERED, body.revision, data, body.call)
            }
            _ => {
                let body: DismissBody = serde_json::from_slice(body).map_err(bad)?;
                let data = serde_json::json!({ "ask": id, "revision": body.revision });
                (ASK_DISMISSED, body.revision, data, body.call)
            }
        };
        // A resend of a write this machine already sent gets the first reply, whatever the ask says now.
        if let Some(call) = call {
            let submission =
                runners::called(call, kind, &format!("{runner}:{id}"), &data).to_string();
            let sent = db
                .query_row(
                    "SELECT 1 FROM remote_submissions WHERE submission = ?1",
                    [&submission],
                    |_| Ok(()),
                )
                .optional()
                .map_err(|error| Reply::error(500, &error.to_string()))?;
            if sent.is_some() {
                let sent = serde_json::json!({ "sent": runner, "submission": submission });
                return Ok(Reply::json(202, sent.to_string()));
            }
        }
        let mirrored = runners::mirrored(db, runner, id)
            .map_err(|error| Reply::error(500, &error.to_string()))?
            .ok_or_else(gone)?;
        if let Some(stale) = runners::stale(&mirrored, revision, kind == ASK_ANSWERED) {
            let body = serde_json::json!({ "error": stale, "ask": mirrored });
            return Err(Reply::json(409, body.to_string()));
        }
        let runs = mirrored["command"]["runs"]
            .as_array()
            .is_some_and(|runs| runs.contains(&data["text"]));
        if kind == ASK_ANSWERED && runs && data["run"] != true {
            let refused = format!(
                "ask {ask} runs its command when answered {}. Runs on {runner}: send run: true to run it",
                data["text"]
            );
            return Err(Reply::error(422, &refused));
        }
        let submission = runners::submit(&remote.log, kind, runner, id, data, call)
            .map_err(|why| unsent(why, "ask"))?;
        let sent = serde_json::json!({ "sent": runner, "submission": submission });
        Ok(Reply::json(202, sent.to_string()))
    })();
    Some(reply.unwrap_or_else(|reply| reply))
}

/// What an action on another runner's task takes: the generation the page drew, and the text or
/// step the action takes as a local one does.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct RemoteActBody {
    generation: i64,
    text: Option<String>,
    step: Option<String>,
}

/// An action on `<runner>:<key>`, another runner's task, with the key percent-encoded. It checks
/// the key's owner and generation against this runner's claims, publishes the action on the log
/// for that runner and answers `202` with the submission. `None` for a task of this machine, named
/// by its number.
/// `GET /api/tasks/<runner>:<key>`, with the key percent-encoded: that task as its page shows it.
/// Another runner's task carries what this machine keeps of its detail, and the read wants it
/// again once that is a minute old.
pub(super) fn remote_task(
    db: &Connection,
    home: &std::path::Path,
    served: &super::routes::Served,
    named: &str,
) -> Reply {
    let Some(named) = decode(named) else {
        return Reply::error(400, "the task is not percent-encoded UTF-8");
    };
    let Some((runner, key)) = named.split_once(':') else {
        return Reply::error(404, &format!("there is no task {named}"));
    };
    let shown = runners::remote_task(db, runner, key).and_then(|task| match task {
        // This runner's own task is its detail, with its diff.
        Some(mut task) if let Some(id) = task["id"].as_i64() => {
            task["say_refusal"] = crate::tools::say_refusal(db, &served.leads, id)?.into();
            crate::diff::attach(db, home, id, Some(task))
        }
        Some(mut task) => {
            let reason = format!("the diff stays on runner {runner}");
            task["diff"] = serde_json::json!({ "state": "remote", "reason": reason });
            detailed(db, served, runner, key, &mut task)?;
            Ok(Some(task))
        }
        None => Ok(None),
    });
    match shown {
        Ok(Some(task)) => Reply::json(200, task.to_string()),
        Ok(None) => Reply::error(404, &format!("there is no task {named}")),
        Err(error) => Reply::error(500, &error.to_string()),
    }
}

/// Puts on runner `runner`'s task `key` the detail this machine keeps, and wants it again when it
/// is due. A want that cannot go says why under `detail.error`.
fn detailed(
    db: &Connection,
    served: &super::routes::Served,
    runner: &str,
    key: &str,
    task: &mut serde_json::Value,
) -> rusqlite::Result<()> {
    use crate::runners::details;
    let now = priory_intake::intake::now().unwrap_or_else(|_| priory_runtime::clock::wall());
    let kept = details::kept(db, served.task_details, runner, key, now)?;
    let due = kept.due;
    details::attach(task, kept);
    if !due {
        return Ok(());
    }
    let (from, _) = runners::local_consumer(db)?;
    let wanting = super::wants::Wanting {
        log: served.remote.log.clone(),
        key: format!("detail {runner} {key}"),
        again: std::time::Duration::from_secs(details::AGAIN as u64),
        message: details::want(&from, runner, key, now),
    };
    if let Err(why) = wanting.start() {
        task["detail"]["error"] = serde_json::json!(why.said("task"));
    }
    Ok(())
}

fn remote_act(
    db: &Connection,
    remote: &Remote,
    task: &str,
    act: &str,
    body: &[u8],
) -> Option<Reply> {
    if task.parse::<i64>().is_ok() {
        return None;
    }
    let reply = (|| {
        let named = decode(task)
            .ok_or_else(|| Reply::error(400, "the task is not percent-encoded UTF-8"))?;
        let Some((runner, key)) = named.split_once(':') else {
            return Err(Reply::error(404, &format!("there is no task {named}")));
        };
        if !remote.runners.iter().any(|known| known == runner) {
            let refused = format!("runner {runner} has no runner file in runners/");
            return Err(Reply::error(404, &refused));
        }
        let body: RemoteActBody =
            serde_json::from_slice(body).map_err(|error| Reply::error(400, &error.to_string()))?;
        let takes = match act {
            "say" => body.text.is_some() && body.step.is_none(),
            "revive" => body.text.is_none(),
            _ => body.text.is_none() && body.step.is_none(),
        };
        if !takes {
            let fields = match act {
                "say" => "a generation and text",
                "revive" => "a generation and an optional step",
                _ => "a generation",
            };
            return Err(Reply::error(
                400,
                &format!("{act} on another runner's task takes {fields}"),
            ));
        }
        let generation = runners::task_generation(db, runner, key, Some(body.generation))
            .map_err(|error| Reply::error(500, &error.to_string()))?
            .map_err(|refused| match refused {
                runners::Refused::Unknown(why) => Reply::error(404, &why),
                runners::Refused::Stale(why) => Reply::error(409, &why),
            })?;
        let sent = runners::TaskAct {
            act,
            runner,
            key,
            generation,
            text: body.text.as_deref(),
            step: body.step.as_deref(),
            say: None,
            by: "serve",
        };
        let submission = runners::act(&remote.log, &sent).map_err(|why| unsent(why, "task"))?;
        let sent = serde_json::json!({ "sent": runner, "submission": submission });
        Ok(Reply::json(202, sent.to_string()))
    })();
    Some(reply.unwrap_or_else(|reply| reply))
}

/// What a give takes: the runner to give the task to, and the client's call id. It takes no
/// `force`, so the web view never runs a task on two machines.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct GiveBody {
    to: String,
    call: Option<uuid::Uuid>,
}

/// A give of `<runner>:<key>`, with the key percent-encoded, as `priory give KEY TO` does without
/// `--force`: it publishes the claim that gives the task to `to` and answers `200` with the CLI's
/// sentence and the claim's id.
fn remote_give(db: &Connection, remote: &Remote, task: &str, body: &[u8]) -> Reply {
    let Some(named) = decode(task) else {
        return Reply::error(400, "the task is not percent-encoded UTF-8");
    };
    let Some((runner, key)) = named.split_once(':') else {
        return Reply::error(
            404,
            &format!("give names another runner's task as <runner>:<key>, not {named}"),
        );
    };
    let forced = serde_json::from_slice::<serde_json::Value>(body)
        .is_ok_and(|body| body.get("force").is_some());
    if forced {
        return Reply::error(
            400,
            "a give over HTTP takes no force: run priory give --force on a runner",
        );
    }
    let body: GiveBody = match serde_json::from_slice(body) {
        Ok(body) => body,
        Err(error) => return Reply::error(400, &error.to_string()),
    };
    let gift = runners::Gift {
        key,
        to: &body.to,
        from: Some(runner),
        force: false,
        filters: Some(remote.filters.get(&body.to).map_or(&[], Vec::as_slice)),
        call: body.call,
        by: "serve",
    };
    match runners::give(&remote.log, &remote.runners, db, &gift) {
        Ok(done) => Reply::json(200, serde_json::json!({ "ok": done }).to_string()),
        Err(runners::Ungiven::Unknown(why)) => Reply::error(404, &why),
        Err(runners::Ungiven::Stale(why)) => Reply::error(409, &why),
        Err(runners::Ungiven::Refused(why)) => Reply::error(422, &why),
        Err(runners::Ungiven::Unsent(why)) => unsent(why, "task"),
    }
}

/// The answer to a write for another runner that may not be on the log: `503` when nothing was
/// sent, so a retry is safe, else `504`, since a retry would be a second write if the log holds the
/// first. `what` is what to read before a retry.
pub(super) fn unsent(why: runners::Unsent, what: &str) -> Reply {
    match why {
        runners::Unsent::Nothing(why) => {
            Reply::error(503, &format!("{why}. Nothing was sent: try again"))
        }
        unconfirmed => Reply::error(504, &unconfirmed.said(what)),
    }
}

/// A person's accept or drop of memory candidate `id`, which `priory memories accept|drop` does too:
/// it publishes the verdict on the log, and every runner's daemon applies it as it reads the log.
pub(super) fn decide_memory(
    db: &Connection,
    remote: &Remote,
    id: &str,
    accept: bool,
    body: &[u8],
) -> Reply {
    if let Err(error) = serde_json::from_slice::<Empty>(body) {
        return Reply::error(400, &error.to_string());
    }
    let Some(id) = decode(id) else {
        return Reply::error(400, "the candidate is not percent-encoded UTF-8");
    };
    match crate::memories::decide(&remote.log, db, accept, &id) {
        Ok(done) => Reply::json(200, serde_json::json!({ "ok": done }).to_string()),
        Err(crate::memories::Refused::Unknown(why)) => Reply::error(404, &why),
        Err(crate::memories::Refused::Stale(why)) => Reply::error(409, &why),
        Err(crate::memories::Refused::Unsent(why)) => {
            Reply::error(503, &format!("{why}. Nothing was sent: try again"))
        }
        Err(crate::memories::Refused::Unconfirmed(why)) => Reply::error(
            504,
            &format!("{why}. The log may hold it: read the candidates before you retry"),
        ),
    }
}
