//! A comment on the plan another runner's ask shows, and the removal of one: checked against this
//! machine's mirror of the ask and published on the log for the runner that holds it.

use super::{DismissBody, PlanCommentBody, Remote, Write, unsent};
use crate::{runners, tools};
use priory_intake::intake::{ASK_COMMENTED, ASK_UNCOMMENTED};
use priory_runtime::http::Reply;
use rusqlite::Connection;
use serde_json::{Value, json};

/// The reply to a comment write on `<runner>:<ask>`, or `None` for an ask of this machine.
pub(super) fn remote_comment(
    db: &Connection,
    remote: &Remote,
    write: &Write,
    body: &[u8],
) -> Option<Reply> {
    let (Write::PlanComment(ask) | Write::PlanUncomment(ask, _)) = write else {
        return None;
    };
    let (runner, id) = ask.split_once(':')?;
    if tools::ask_named(db, ask).is_ok() {
        return None;
    }
    let reply = (|| {
        if !remote.runners.iter().any(|known| known == runner) {
            let refused = format!("runner {runner} has no runner file in runners/");
            return Err(Reply::error(404, &refused));
        }
        let gone = || Reply::error(404, &format!("there is no ask {ask}"));
        let id: i64 = id.parse().map_err(|_| gone())?;
        let bad = |error: serde_json::Error| Reply::error(400, &error.to_string());
        let (kind, revision, data) = match write {
            Write::PlanUncomment(_, comment) => {
                let body: DismissBody = serde_json::from_slice(body).map_err(bad)?;
                let comment: i64 = comment
                    .parse()
                    .map_err(|_| Reply::error(404, &format!("there is no comment {comment}")))?;
                let data = json!({ "ask": id, "revision": body.revision, "comment": comment });
                (ASK_UNCOMMENTED, body.revision, data)
            }
            _ => {
                let body: PlanCommentBody = serde_json::from_slice(body).map_err(bad)?;
                let data = json!({
                    "ask": id, "revision": body.revision, "file": body.file, "first": body.first,
                    "last": body.last, "quote": body.quote, "body": body.body,
                });
                (ASK_COMMENTED, body.revision, data)
            }
        };
        let mirrored = runners::mirrored(db, runner, id)
            .map_err(|error| Reply::error(500, &error.to_string()))?
            .ok_or_else(gone)?;
        if let Some(stale) = runners::stale(&mirrored, revision, false) {
            let body = json!({ "error": stale, "ask": mirrored });
            return Err(Reply::json(409, body.to_string()));
        }
        if kind == ASK_COMMENTED
            && let Some(refused) = unquoted(&mirrored["plan_file"], &data)
        {
            return Err(Reply::error(422, &refused));
        }
        let submission = runners::submit(&remote.log, kind, runner, id, data, None)
            .map_err(|why| unsent(why, "ask"))?;
        let sent = json!({ "sent": runner, "submission": submission });
        Ok(Reply::json(202, sent.to_string()))
    })();
    Some(reply.unwrap_or_else(|reply| reply))
}

/// Why the mirrored `plan` refuses `comment`: it holds no such part, or its lines are not the
/// quote. The runner that holds the ask checks it again.
fn unquoted(plan: &Value, comment: &Value) -> Option<String> {
    if !plan["comments"].is_array() {
        return Some("that runner's Priory takes no comments from another machine".to_owned());
    }
    let files = plan["files"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let Some(part) = files.iter().find(|part| part["path"] == comment["file"]) else {
        return Some("the plan has no such part".to_owned());
    };
    let lines: Vec<&str> = part["text"]
        .as_str()
        .unwrap_or_default()
        .split('\n')
        .collect();
    let at = |field: &str| {
        comment[field]
            .as_u64()
            .and_then(|line| usize::try_from(line).ok())
    };
    let quoted = at("first")
        .zip(at("last"))
        .filter(|(first, last)| (1..=*last).contains(first))
        .and_then(|(first, last)| lines.get(first - 1..last))
        .map(|lines| lines.join("\n"));
    (quoted.as_deref() != comment["quote"].as_str())
        .then(|| "those lines are not the quote sent: read the ask's revision again".to_owned())
}
