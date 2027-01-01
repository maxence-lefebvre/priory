//! The writes: each path's body, and the line it becomes on the daemon's socket.

use super::{
    NOT_TYPING, Sent, Served, Typing, abbot_order, abbot_say, decide_memory, decode, refusal,
    relay, remote_write, reports, runbooks, type_in, write_line,
};
use crate::{listing, sections};
use priory_factory::factory::Terminal;
use priory_runtime::http::{Reply, Request};
use priory_runtime::runtime;
use rusqlite::Connection;
use std::path::Path;

/// A path that writes, each the twin of a CLI verb. An ask is named by its number or, for an
/// outside ask, its name. `Act` is a desk action on a task: `resume`, `revive`, `cancel`, `release`,
/// `say` or, for another runner's task, `give`. `Read` marks a report read.
pub(super) enum Write<'a> {
    // The ask's id, percent-decoded: a web view encodes the `:` of `<runner>:<ask>`.
    Answer(String),
    /// `DELETE` of a held answer: the ask, and the call id the answer was sent with.
    WithdrawAnswer(String, &'a str),
    Dismiss(String),
    Handover(String),
    /// `DELETE` of a held hand-over: the ask, and the call id it was sent with.
    WithdrawHandover(String, &'a str),
    /// Several hand-overs, each applied or refused alone.
    Handovers,
    TakeBack(String),
    Overturn(String),
    /// `DELETE` of a held Seen, by its call id.
    WithdrawAck(&'a str),
    Quiet,
    /// A comment on the plan an ask shows, and the removal of one, by its id.
    PlanComment(String),
    PlanUncomment(String, &'a str),
    Snooze,
    Ack,
    Add,
    Comment(sections::Remark),
    /// A person's comments on one report, sent together.
    Comments,
    Pick,
    Act(&'a str, &'a str),
    Subscribe,
    Unsubscribe,
    Follow,
    Unfollow,
    Label(&'a str),
    TodoAdd,
    TodoDone(i64),
    Seen,
    AutopilotOff,
    Read(i64),
    BatchEdit(&'a str),
    Move(&'a str),
    /// A person's accept (`true`) or drop of a memory candidate.
    Memory(&'a str, bool),
    /// A person's message to an abbot, by its id.
    AbbotSay(&'a str),
    /// The order a person keeps the abbots in.
    AbbotOrder,
    /// A person opened a report in the reader.
    ReportRead,
    /// A person's write to a runbook.
    Runbook(runbooks::Act<'a>),
    /// A person's review write on a task's pull request, by the task as the path names it, or on
    /// a pull request no task holds.
    Review(super::reviews::Owner<'a>, super::reviews::Act<'a>),
    /// A start, stop or quiz answer of the review guide of a task's pull request, or of one no
    /// task holds.
    Guide(super::reviews::Owner<'a>, super::guides::Act),
}

impl<'a> Write<'a> {
    pub(super) fn of(path: &'a str) -> Option<Self> {
        match path {
            "/api/snooze" => return Some(Write::Snooze),
            "/api/ack" => return Some(Write::Ack),
            "/api/handovers" => return Some(Write::Handovers),
            "/api/quiet" => return Some(Write::Quiet),
            "/api/request" => return Some(Write::Add),
            "/api/reports/pick" => return Some(Write::Pick),
            "/api/reports/comment" => return Some(Write::Comment(sections::Remark::Comment)),
            "/api/reports/comments" => return Some(Write::Comments),
            "/api/reports/reply" => return Some(Write::Comment(sections::Remark::Reply)),
            "/api/reports/resolve" => return Some(Write::Comment(sections::Remark::Resolve)),
            "/api/reports/reopen" => return Some(Write::Comment(sections::Remark::Reopen)),
            "/api/reports/read" => return Some(Write::ReportRead),
            "/api/push/subscribe" => return Some(Write::Subscribe),
            "/api/push/unsubscribe" => return Some(Write::Unsubscribe),
            "/api/subscribe" => return Some(Write::Follow),
            "/api/unsubscribe" => return Some(Write::Unfollow),
            "/api/todos" => return Some(Write::TodoAdd),
            "/api/seen" => return Some(Write::Seen),
            "/api/abbots/order" => return Some(Write::AbbotOrder),
            "/api/autopilot/off" => return Some(Write::AutopilotOff),
            _ => {}
        }
        if let Some(call) = path.strip_prefix("/api/ack/") {
            return Some(Write::WithdrawAck(call));
        }
        if path.starts_with("/api/runbooks") {
            return runbooks::Act::of(path).map(Write::Runbook);
        }
        if let Some(id) = path
            .strip_prefix("/api/abbots/")
            .and_then(|rest| rest.strip_suffix("/say"))
        {
            return Some(Write::AbbotSay(id));
        }
        if let Some(id) = path
            .strip_prefix("/api/todos/")
            .and_then(|rest| rest.strip_suffix("/done"))
        {
            return id.parse().ok().map(Write::TodoDone);
        }
        if let Some(seq) = path
            .strip_prefix("/api/inbox/")
            .and_then(|rest| rest.strip_suffix("/read"))
        {
            return seq.parse().ok().map(Write::Read);
        }
        if let Some((id, verdict)) = path
            .strip_prefix("/api/memories/")
            .and_then(|rest| rest.split_once('/'))
        {
            return match verdict {
                "accept" => Some(Write::Memory(id, true)),
                "drop" => Some(Write::Memory(id, false)),
                _ => None,
            };
        }
        if let Some((owner, act)) = super::reviews::Act::of(path) {
            return Some(Write::Review(owner, act));
        }
        if let Some(batch) = path
            .strip_prefix("/api/batches/")
            .and_then(|rest| rest.strip_suffix("/edit"))
        {
            return Some(Write::BatchEdit(batch));
        }
        if let Some(task) = path
            .strip_prefix("/api/tasks/")
            .and_then(|rest| rest.strip_suffix("/move"))
        {
            return Some(Write::Move(task));
        }
        if let Some(task) = path
            .strip_prefix("/api/tasks/")
            .and_then(|rest| rest.strip_suffix("/label"))
        {
            return Some(Write::Label(task));
        }
        if let Some((owner, act)) = super::guides::Act::under(path) {
            return Some(Write::Guide(owner, act));
        }
        // The last part names the action, so another runner's key may hold an encoded `/`.
        if let Some((task, act)) = path
            .strip_prefix("/api/tasks/")
            .and_then(|rest| rest.rsplit_once('/'))
            .filter(|(_, act)| {
                [
                    "resume", "revive", "cancel", "release", "say", "unsay", "give",
                ]
                .contains(act)
            })
        {
            return Some(Write::Act(task, act));
        }
        match path.strip_prefix("/api/asks/")?.split_once('/')? {
            (ask, "answer") => Some(Write::Answer(decode(ask)?)),
            (ask, "dismiss") => Some(Write::Dismiss(decode(ask)?)),
            (ask, "handover") => Some(Write::Handover(decode(ask)?)),
            (ask, "takeback") => Some(Write::TakeBack(decode(ask)?)),
            (ask, "overturn") => Some(Write::Overturn(decode(ask)?)),
            (ask, "comments") => Some(Write::PlanComment(decode(ask)?)),
            (ask, rest) => {
                if let Some(call) = rest.strip_prefix("answer/") {
                    return Some(Write::WithdrawAnswer(decode(ask)?, call));
                }
                if let Some(call) = rest.strip_prefix("handover/") {
                    return Some(Write::WithdrawHandover(decode(ask)?, call));
                }
                let comment = rest.strip_prefix("comments/")?.strip_suffix("/delete")?;
                Some(Write::PlanUncomment(decode(ask)?, comment))
            }
        }
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct AnswerBody {
    pub(super) option: Option<String>,
    pub(super) text: Option<String>,
    pub(super) revision: i64,
    #[serde(default)]
    pub(super) run: bool,
    /// The same for each send of one press, so a resend applies once.
    pub(super) call: Option<uuid::Uuid>,
    /// How long the daemon holds the answer, which `DELETE` withdraws until then.
    pub(super) hold_ms: Option<u64>,
}

/// A comment on lines of the plan an ask shows, on the revision the page drew.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct PlanCommentBody {
    pub(super) revision: i64,
    pub(super) file: Option<String>,
    pub(super) first: usize,
    pub(super) last: usize,
    pub(super) quote: String,
    pub(super) body: String,
    /// The same for each send of one press, so a resend stores one comment.
    pub(super) call: Option<uuid::Uuid>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct DismissBody {
    pub(super) revision: i64,
    pub(super) call: Option<uuid::Uuid>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct HandoverBody {
    pub(super) revision: i64,
    pub(super) person: Option<String>,
    /// The same for each send of one press, which an undo of a held hand-over names.
    pub(super) call: Option<uuid::Uuid>,
    /// How long the daemon holds the hand-over, which `DELETE` withdraws until then.
    pub(super) hold_ms: Option<u64>,
}

/// `POST /api/asks/{id}/takeback`'s body: the ask's revision the page showed, who takes it back,
/// `me` by default, and the press's call id.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct TakeBackBody {
    pub(super) revision: i64,
    pub(super) person: Option<String>,
    pub(super) call: Option<uuid::Uuid>,
}

/// `POST /api/asks/{id}/overturn`'s body: what the ask's task hears, as `priory overturn ASK TEXT`.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct OverturnBody {
    pub(super) text: String,
}

/// `POST /api/quiet`'s body: one of `for`, a duration, `until`, a time, or `off: true`.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct QuietBody {
    #[serde(rename = "for")]
    pub(super) span: Option<String>,
    pub(super) until: Option<String>,
    #[serde(default)]
    pub(super) off: bool,
}

/// `POST /api/handovers`' body: at most 50 asks, each with its revision and optionally its call,
/// held alike when `hold_ms` is given.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct HandoversBody {
    pub(super) asks: Vec<HandedAsk>,
    pub(super) person: Option<String>,
    pub(super) hold_ms: Option<u64>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct HandedAsk {
    pub(super) id: SnoozeId,
    pub(super) revision: i64,
    pub(super) call: Option<uuid::Uuid>,
}

/// What a desk action takes: `say` its text, `unsay` the prompt it takes back, `revive` an
/// optional step and `cancel` the optional revision it was made on, as the CLI's `--step` and
/// `--expected`.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ActBody {
    pub(super) text: Option<String>,
    pub(super) pull_request: Option<String>,
    #[serde(default)]
    pub(super) resume: bool,
    pub(super) step: Option<String>,
    pub(super) revision: Option<i64>,
    pub(super) prompt: Option<i64>,
}

/// What a move takes: the revision the page drew, a band, and at most one place.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct MoveBody {
    pub(super) revision: i64,
    pub(super) band: Option<String>,
    #[serde(default)]
    pub(super) top: bool,
    pub(super) before: Option<i64>,
    pub(super) after: Option<i64>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SnoozeBody {
    pub(super) kind: String,
    pub(super) id: SnoozeId,
    #[serde(rename = "for")]
    pub(super) span: Option<String>,
    pub(super) until: Option<String>,
    #[serde(default)]
    pub(super) clear: bool,
}

/// The ack endpoint's body: the item as the desk lists it, and who saw it, `me` by default.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct AckBody {
    pub(super) kind: String,
    pub(super) id: SnoozeId,
    pub(super) person: Option<String>,
    /// The desk's `mark` of the item the page shows: a newer occurrence is refused.
    pub(super) mark: Option<String>,
    /// The same for each send of one press, which an undo of a held Seen names.
    pub(super) call: Option<uuid::Uuid>,
    /// How long the daemon holds the Seen, which `DELETE /api/ack/{call}` withdraws until then.
    pub(super) hold_ms: Option<u64>,
}

/// A snooze's item: a number, or for an ask also the name a daemon-made or outside ask lists.
#[derive(serde::Deserialize)]
#[serde(untagged)]
pub(super) enum SnoozeId {
    Number(i64),
    Name(String),
}

/// The pick endpoint's body: `revision` is the report's revision the client showed.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct PickBody {
    pick: String,
    option: String,
    revision: i64,
    report: Option<String>,
}

/// A comment endpoint's body: `row` or `anchor` for a new thread, else `comment`; `revision` as
/// `--expected`.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct CommentBody {
    row: Option<String>,
    anchor: Option<sections::anchors::Anchor>,
    comment: Option<SnoozeId>,
    text: Option<String>,
    revision: Option<i64>,
    report: Option<String>,
}

/// The comment line a comment endpoint's body sends: `comment` is a number of this machine, or
/// `<runner>:<number>` on another runner's report.
pub(super) fn remark_of(remark: sections::Remark, body: &[u8]) -> Result<sections::Comment, Reply> {
    let body: CommentBody =
        serde_json::from_slice(body).map_err(|error| Reply::error(400, &error.to_string()))?;
    let new = remark == sections::Remark::Comment;
    let (on, anchor) = match (new, body.row, body.anchor, body.comment) {
        (true, Some(row), None, None) => (row, None),
        (true, None, Some(anchor), None) => (String::new(), Some(anchor)),
        (false, None, None, Some(SnoozeId::Number(comment))) => (comment.to_string(), None),
        (false, None, None, Some(SnoozeId::Name(comment))) => (comment, None),
        (true, ..) => {
            return Err(Reply::error(
                400,
                "send the row or the anchor, not both, and no comment",
            ));
        }
        (false, ..) => {
            return Err(Reply::error(
                400,
                "send the comment, not a row or an anchor",
            ));
        }
    };
    if new != body.revision.is_some() {
        return Err(Reply::error(400, "send revision with a new comment only"));
    }
    let writes = matches!(remark, sections::Remark::Comment | sections::Remark::Reply);
    if writes != body.text.is_some() {
        return Err(Reply::error(
            400,
            "send text with a comment or a reply only",
        ));
    }
    Ok(sections::Comment {
        comment: remark,
        on,
        anchor,
        text: body.text,
        expected: body.revision,
        session: None,
        report: body.report,
    })
}

/// The comments line the comments endpoint's body sends, with its call id.
pub(super) fn comments_of(
    body: &[u8],
) -> Result<crate::tools::Called<sections::comments::Line>, Reply> {
    serde_json::from_slice::<sections::comments::Body>(body)
        .map(sections::comments::Body::line)
        .map_err(|error| Reply::error(400, &error.to_string()))
}

/// A refusal of comments sent together: `422` names the comment refused by its place, counted from
/// 1, so the page keeps the drafts and marks that one.
pub(super) fn comments_refusal(status: u16, refused: &str) -> Reply {
    match sections::comments::refused_at(refused) {
        Some(comment) => Reply::json(
            422,
            serde_json::json!({ "error": refused, "comment": comment }).to_string(),
        ),
        None => Reply::error(status, refused),
    }
}

/// The choice the pick endpoint's body sends.
pub(super) fn choice_of(body: &[u8]) -> Result<sections::Choice, Reply> {
    let body: PickBody =
        serde_json::from_slice(body).map_err(|error| Reply::error(400, &error.to_string()))?;
    Ok(sections::Choice {
        pick: body.pick,
        option: body.option,
        expected: body.revision,
        report: body.report,
    })
}

/// The body of `POST /api/todos/{id}/done`: nothing.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Empty {}

/// `POST /api/seen`'s body: when the page read the desk it drew, as `priory seen --at`, or the
/// task it opened, as `--task`.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SeenBody {
    pub(super) at: jiff::Timestamp,
    pub(super) task: Option<i64>,
    /// Whether a person was behind the look, which only then moves History's line.
    #[serde(default)]
    pub(super) active: bool,
}

/// `POST /api/reports/read`'s body: the report the person opened, by its task.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ReadBody {
    pub(super) report: String,
}

/// `POST /api/subscribe`'s body: `revision` as `--expected`.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct FollowBody {
    pub(super) task: i64,
    pub(super) resource: String,
    pub(super) revision: Option<i64>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Unsubscribe {
    pub(super) endpoint: String,
}

/// `POST /api/unsubscribe`'s body. It takes no revision, as `priory unsubscribe` takes no
/// `--expected`.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct UnfollowBody {
    pub(super) task: i64,
    pub(super) resource: String,
}

/// `POST /api/tasks/{id}/label`'s body: `evidence` and an optional `happened` to mark the task
/// wrong, or `clear: true`, as `priory label TASK wrong`.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct LabelBody {
    pub(super) evidence: Option<String>,
    pub(super) happened: Option<String>,
    #[serde(default)]
    pub(super) clear: bool,
}

/// Sends a write to the daemon on its socket, as the CLI verb does; this thread never writes the
/// state. A refusal re-reads the ask to tell a stale or closed ask (`409`) from a refused one.
pub(super) fn write(
    db: &Result<Connection, String>,
    home: &Path,
    served: &Served,
    request: &Request,
) -> Reply {
    let remote = &served.remote;
    let path = request.path.split('?').next().unwrap_or_default();
    let typing = Typing::of(path);
    if typing.is_some() && served.terminal != Terminal::Type {
        return Reply::error(404, NOT_TYPING);
    }
    let write = Write::of(path);
    if write.is_none() && typing.is_none() {
        return Reply::error(405, "only GET is served");
    }
    let deletes = matches!(
        write,
        Some(
            Write::WithdrawAnswer(..)
                | Write::WithdrawHandover(..)
                | Write::WithdrawAck(_)
                | Write::Review(_, super::reviews::Act::Withdraw(_))
        )
    );
    if deletes != (request.method == "DELETE") {
        let allowed = if deletes { "DELETE" } else { "POST" };
        return Reply {
            headers: std::borrow::Cow::Owned(format!("Allow: {allowed}\r\n")),
            ..Reply::error(405, &format!("only {allowed} is served"))
        };
    }
    let json = deletes
        || request
            .header("content-type")
            .and_then(|value| std::str::from_utf8(value).ok())
            .and_then(|value| value.split(';').next())
            .is_some_and(|kind| kind.trim().eq_ignore_ascii_case("application/json"));
    if !json {
        return Reply::error(415, "send the body as Content-Type: application/json");
    }
    let db = match db {
        Ok(db) => db,
        Err(error) => return Reply::error(500, error),
    };
    if let Some((run, typing)) = typing {
        return type_in(db, home, request, run, typing);
    }
    let Some(write) = write else {
        return Reply::error(405, "only GET is served");
    };
    if let Write::Review(owner, act) = &write {
        return super::reviews::write(db, home, &served.repos, request, owner, act);
    }
    if let Write::Guide(owner, act) = &write {
        return super::guides::write(db, home, &served.repos, owner, *act, request.body);
    }
    if let Some(reply) = remote_hold(db, &write, request.body).or_else(|| remote_lead(db, &write)) {
        return reply;
    }
    if let Write::Handovers = write {
        return super::handovers::write(db, home, request.body);
    }
    if let Some(reply) = remote_write(db, remote, &write, request.body)
        .or_else(|| relay::remote_comment(db, remote, &write, request.body))
        .or_else(|| reports::remote(db, remote, &write, request.body))
    {
        return reply;
    }
    if let Write::Memory(id, accept) = write {
        return decide_memory(db, remote, id, accept, request.body);
    }
    if let Write::AbbotSay(id) = write {
        return abbot_say(db, served, remote, id, request.body);
    }
    if let Write::Runbook(act) = &write {
        return runbooks::write(db, remote, act, request.body);
    }
    let line = match write {
        Write::AbbotOrder => abbot_order(served, request.body).map(|line| (line, Sent::Nothing)),
        _ => write_line(db, &write, request.body, &served.opted_out),
    };
    let (line, sent) = match line {
        Ok(line) => line,
        Err(reply) => return reply,
    };
    let reply = match send(home, &line) {
        Ok(reply) => reply,
        Err(reply) => return reply,
    };
    match serde_json::from_str::<Result<String, String>>(&reply) {
        // A repeated text names the task it reached, with the reason nothing was added.
        Ok(Ok(added)) if matches!(write, Write::Add) => {
            let repeated = serde_json::from_str::<serde_json::Value>(&added)
                .is_ok_and(|reply| reply.get("error").is_some());
            Reply::json(if repeated { 409 } else { 200 }, added)
        }
        Ok(Ok(subscribed)) if matches!(write, Write::Subscribe) => Reply::json(200, subscribed),
        Ok(Ok(off)) if matches!(write, Write::AutopilotOff) => Reply::json(200, off),
        Ok(Ok(quieted)) if matches!(write, Write::Quiet) => {
            let until = priory_intake::intake::now()
                .ok()
                .and_then(|now| crate::quiet::until(db, now).ok().flatten())
                .map(|until| until.strftime("%Y-%m-%dT%H:%M:%SZ").to_string());
            Reply::json(
                200,
                serde_json::json!({ "ok": quieted, "quiet_until": until }).to_string(),
            )
        }
        Ok(Ok(done)) => {
            let mut body = serde_json::json!({ "ok": done });
            // The stored ask, so the client shows it without reading a listing again.
            if let Sent::Ask(id, _) | Sent::Withdraw(id, _) | Sent::WithdrawAct(_, Some(id)) = sent
                && let Ok(Some(ask)) = listing::listed_ask(db, id)
            {
                body["ask"] = ask;
            }
            Reply::json(200, body.to_string())
        }
        Ok(Err(refused)) => refusal(db, sent, &refused),
        Err(error) => Reply::error(500, &format!("unreadable reply {reply:?}: {error}")),
    }
}

/// The refusal of a hold on another runner's ask: that runner applies its answers, and no tick
/// here would apply one at its deadline.
fn remote_hold(db: &Connection, write: &Write, body: &[u8]) -> Option<Reply> {
    let (Write::Answer(ask) | Write::WithdrawAnswer(ask, _)) = write else {
        return None;
    };
    if !ask.contains(':') || crate::tools::ask_named(db, ask).is_ok() {
        return None;
    }
    let held = matches!(write, Write::WithdrawAnswer(..))
        || serde_json::from_slice::<serde_json::Value>(body)
            .is_ok_and(|body| !body["hold_ms"].is_null());
    held.then(|| {
        Reply::error(
            422,
            &format!("ask {ask} is another runner's, which applies its answers itself: answer it without hold_ms"),
        )
    })
}

/// The refusal of a lead's act on another runner's ask: only that runner routes its asks to a
/// lead, and only it records an overturn of its auto answers.
fn remote_lead(db: &Connection, write: &Write) -> Option<Reply> {
    let (Write::Handover(ask)
    | Write::WithdrawHandover(ask, _)
    | Write::TakeBack(ask)
    | Write::Overturn(ask)) = write
    else {
        return None;
    };
    let (runner, _) = ask.split_once(':')?;
    if crate::tools::ask_named(db, ask).is_ok() {
        return None;
    }
    let only = match write {
        Write::TakeBack(_) => "takes it back from its lead",
        Write::Overturn(_) => "overturns its auto answer",
        _ => "hands it to a lead",
    };
    let refused = format!("ask {ask} is runner {runner}'s: only that runner {only}");
    Some(Reply::error(422, &refused))
}

/// Sends `line` to the daemon on its socket and returns its reply: `503` when no daemon listens,
/// `504` when the reply never came.
pub(super) fn send(home: &Path, line: &str) -> Result<String, Reply> {
    match runtime::call(home, line, runtime::REPLY) {
        Ok(reply) => Ok(reply),
        // Only a refused connection proves the line never reached the daemon.
        Err(error) if error.starts_with(runtime::NO_DAEMON) => Err(Reply::error(
            503,
            &format!("{error}. Start `priory daemon` to write; reads still work"),
        )),
        Err(error) if runtime::may_have_applied(&error) => Err(Reply::error(
            504,
            &format!("{error}: read the state before you retry"),
        )),
        Err(error) => Err(Reply::error(
            504,
            &format!("{error}. The daemon may have applied it: read the state before you retry"),
        )),
    }
}
