//! A comment on the plan another runner's ask shows, and the removal of one: checked against this
//! machine's mirror of the ask and published on the log for the runner that holds it.

use super::{DismissBody, PlanCommentBody, Remote, Write, unsent};
use crate::{plan, runners, tools};
use priory_intake::intake::{ASK_COMMENTED, ASK_UNCOMMENTED};
use priory_runtime::http::Reply;
use rusqlite::{Connection, OptionalExtension};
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
        let (kind, revision, data, call) = match write {
            Write::PlanUncomment(_, comment) => {
                let body: DismissBody = serde_json::from_slice(body).map_err(bad)?;
                let comment: i64 = comment
                    .parse()
                    .map_err(|_| Reply::error(404, &format!("there is no comment {comment}")))?;
                let data = json!({ "ask": id, "revision": body.revision, "comment": comment });
                (ASK_UNCOMMENTED, body.revision, data, body.call)
            }
            _ => {
                let body: PlanCommentBody = serde_json::from_slice(body).map_err(bad)?;
                let data = json!({
                    "ask": id, "revision": body.revision, "file": body.file, "first": body.first,
                    "last": body.last, "quote": body.quote, "body": body.body,
                });
                (ASK_COMMENTED, body.revision, data, body.call)
            }
        };
        // A resend of a write this machine already sent gets the first reply, whatever the ask
        // says now.
        if let Some(call) = call {
            let submission =
                runners::called(call, kind, &format!("{runner}:{id}"), &data).to_string();
            let sent = db
                .query_row(
                    "SELECT 1 FROM remote_comment_submissions WHERE submission = ?1",
                    [&submission],
                    |_| Ok(()),
                )
                .optional()
                .map_err(|error| Reply::error(500, &error.to_string()))?;
            if sent.is_some() {
                let sent = json!({ "sent": runner, "submission": submission });
                return Ok(Reply::json(202, sent.to_string()));
            }
        }
        let mirrored = runners::mirrored(db, runner, id)
            .map_err(|error| Reply::error(500, &error.to_string()))?
            .ok_or_else(gone)?;
        if let Some(stale) = runners::stale(&mirrored, revision, false) {
            let body = json!({ "error": stale, "ask": mirrored });
            return Err(Reply::json(409, body.to_string()));
        }
        if kind == ASK_COMMENTED
            && let Some(refused) = refused(&mirrored["plan_file"], &data, ask, revision)
        {
            return Err(Reply::error(422, &refused));
        }
        let submission = runners::submit(&remote.log, kind, runner, id, data, call)
            .map_err(|why| unsent(why, "ask"))?;
        let sent = json!({ "sent": runner, "submission": submission });
        Ok(Reply::json(202, sent.to_string()))
    })();
    Some(reply.unwrap_or_else(|reply| reply))
}

/// Why the mirrored `plan` refuses `comment` on revision `revision` of ask `ask`: it holds no such
/// part, its lines are not the quote, the comment is too long, or the revision has all the
/// comments it takes. The runner that holds the ask checks each again.
fn refused(plan: &Value, comment: &Value, ask: &str, revision: i64) -> Option<String> {
    let Some(comments) = plan["comments"].as_array() else {
        return Some("that runner's Priory takes no comments from another machine".to_owned());
    };
    let body = comment["body"].as_str().unwrap_or_default().trim();
    let quote = comment["quote"].as_str().unwrap_or_default();
    if let Some(refused) = plan::oversized(body, quote) {
        return Some(refused);
    }
    let count = comments
        .iter()
        .filter(|held| held["revision"] == revision)
        .count();
    if let Some(refused) = plan::full(i64::try_from(count).unwrap_or(i64::MAX), ask, revision) {
        return Some(refused);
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

#[cfg(test)]
mod tests {
    use super::*;

    fn comment(body: &str) -> Value {
        json!({ "file": null, "first": 2, "last": 2, "quote": "- a table", "body": body })
    }

    fn plan(comments: Option<Value>) -> Value {
        let mut plan = json!({ "files": [{ "path": null, "text": "# Plan\n- a table" }] });
        if let Some(comments) = comments {
            plan["comments"] = comments;
        }
        plan
    }

    #[test]
    fn the_hub_refuses_a_comment_for_a_runner_older_than_comments() {
        let refused = refused(&plan(None), &comment("Why?"), "a:1", 1);

        assert_eq!(
            refused.as_deref(),
            Some("that runner's Priory takes no comments from another machine")
        );
    }

    #[test]
    fn the_hub_refuses_a_comment_once_its_revision_holds_twenty() {
        let held = |revision: i64, count: usize| vec![json!({ "revision": revision }); count];
        let mut twenty = held(1, 20);
        twenty.extend(held(2, 3));
        let nineteen = [held(1, 19), held(2, 5)].concat();

        let full = refused(&plan(Some(json!(twenty))), &comment("Why?"), "a:1", 1);
        let room = refused(&plan(Some(json!(nineteen))), &comment("Why?"), "a:1", 1);

        assert_eq!(
            full.as_deref(),
            Some("revision 1 of ask a:1 already has 20 comments")
        );
        assert_eq!(room, None);
    }

    #[test]
    fn the_hub_refuses_an_empty_or_oversized_comment() {
        let plan = plan(Some(json!([])));
        let size = Some("a comment takes a text and a quote of at most 4 KB each");

        assert_eq!(refused(&plan, &comment("  "), "a:1", 1).as_deref(), size);
        let long = comment(&"x".repeat(4097));
        assert_eq!(refused(&plan, &long, "a:1", 1).as_deref(), size);
    }
}
