//! A pick or comment verb on another runner's report, sent on the log to that runner.

use super::{Remote, Write, choice_of, remark_of, unsent};
use crate::sections::remote;
use priory_runtime::http::Reply;
use rusqlite::Connection;
use serde_json::json;

/// The reply to a pick or comment verb on a report another runner posted: the runner's outcome as
/// a local write answers it, once it comes within `remote::WAIT`, else `202` with the submission.
/// `None` for a report of this machine, or a pick or row no mirrored report holds.
pub(super) fn remote(
    db: &Connection,
    sender: &Remote,
    write: &Write,
    body: &[u8],
) -> Option<Reply> {
    let sent = match write {
        Write::Pick => {
            let choice = match choice_of(body) {
                Ok(choice) => choice,
                Err(reply) => return Some(reply),
            };
            remote::pick(db, || Ok(sender.log.clone()), &choice, "serve")?
        }
        Write::Comment(remark) => {
            let comment = match remark_of(*remark, body) {
                Ok(comment) => comment,
                Err(reply) => return Some(reply),
            };
            remote::comment(db, || Ok(sender.log.clone()), &comment, "serve")?
        }
        _ => return None,
    };
    let sent = match sent {
        Ok(sent) => sent,
        Err(remote::Refused::Gone(why)) => return Some(Reply::error(404, &why)),
        Err(remote::Refused::Stale(why)) => return Some(Reply::error(409, &why)),
        Err(remote::Refused::Other(why)) => return Some(Reply::error(422, &why)),
        Err(remote::Refused::Unsent(why)) => return Some(unsent(why, "report")),
    };
    Some(match remote::wait(db, &sent) {
        Some(Ok(done)) => Reply::json(200, json!({ "ok": done }).to_string()),
        Some(Err(why)) if remote::stale(&why) => Reply::error(409, &why),
        Some(Err(why)) if why.starts_with("no report has") || why.starts_with("there is no") => {
            Reply::error(404, &why)
        }
        Some(Err(why)) => Reply::error(422, &why),
        None => {
            let sent = json!({ "sent": sent.runner, "submission": sent.submission });
            Reply::json(202, sent.to_string())
        }
    })
}
