//! A pick or comment verb on another runner's report, sent on the log to that runner.

use super::{Remote, Write, choice_of, comments_of, comments_refusal, remark_of, unsent};
use crate::sections::remote;
use priory_runtime::http::Reply;
use rusqlite::Connection;
use serde_json::json;

/// The reply to a pick or comment verb on a report another runner posted: `202` with the
/// submission once it is on the log, or why this machine's copy of the report refuses it. `None`
/// for a report of this machine, or a pick or row no mirrored report holds.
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
        Write::Comments => {
            let line = match comments_of(body) {
                Ok(line) => line,
                Err(reply) => return Some(reply),
            };
            let sent = &line.write.report_comments;
            remote::comments(db, || Ok(sender.log.clone()), sent, line.call, "serve")?
        }
        _ => return None,
    };
    let sent = match sent {
        Ok(sent) => sent,
        Err(remote::Refused::Gone(why)) => return Some(Reply::error(404, &why)),
        Err(remote::Refused::Stale(why)) => return Some(Reply::error(409, &why)),
        Err(remote::Refused::Other(why)) if matches!(write, Write::Comments) => {
            return Some(comments_refusal(422, &why));
        }
        Err(remote::Refused::Other(why)) => return Some(Reply::error(422, &why)),
        Err(remote::Refused::Unsent(why)) => return Some(unsent(why, "report")),
    };
    // A write worker never waits on another runner: the view learns the outcome from the
    // report's next revision, which the events stream announces.
    let sent = json!({ "sent": sent.runner, "submission": sent.submission });
    Some(Reply::json(202, sent.to_string()))
}
