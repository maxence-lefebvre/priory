//! The line each write becomes, and the reply to a refused one.

use super::{
    AckBody, ActBody, AnswerBody, DismissBody, Empty, FollowBody, HandoverBody, LabelBody,
    MoveBody, OverturnBody, PlanCommentBody, QuietBody, ReadBody, SeenBody, SnoozeBody, SnoozeId,
    TakeBackBody, UnfollowBody, Unsubscribe, Write, choice_of, comments_of, comments_refusal,
    remark_of,
};
use crate::{autopilot, listing, push, snooze, state, todo, tools};
use priory_runtime::http::Reply;
use rusqlite::{Connection, OptionalExtension, params};

/// The revision a write was made on, which tells a stale write from a refused one.
pub(super) enum Sent {
    /// The ask and the ask's revision the body sent.
    Ask(i64, i64),
    /// The ask and the call id of the held answer to withdraw.
    Withdraw(i64, String),
    /// The kind and the id of the desk item a Seen names.
    Seen(String, String),
    /// The call id of a held Seen or hand-over to withdraw, and a hand-over's ask.
    WithdrawAct(String, Option<i64>),
    /// The task of a desk action, and the state's revision it was made on, if any.
    Task(i64, Option<i64>),
    /// The pick, the option and the report's revision the body sent.
    Pick(String, String, i64),
    /// The batch and the plan revision the body sent.
    Batch(String, i64),
    /// The report's task and the report's revision the body sent.
    Report(i64, i64),
    Nothing,
}

/// The socket line of `write`, and the revision it was made on.
pub(super) fn write_line(
    db: &Connection,
    write: &Write,
    body: &[u8],
    opted_out: &[String],
) -> Result<(String, Sent), Reply> {
    let bad = |error: serde_json::Error| Reply::error(400, &error.to_string());
    match write {
        Write::Answer(ask) => {
            let body: AnswerBody = serde_json::from_slice(body).map_err(bad)?;
            let written = body.text.is_some();
            let text = match (body.option, body.text) {
                (Some(text), None) | (None, Some(text)) => text,
                _ => return Err(Reply::error(400, "send one of option and text")),
            };
            let ask = ask_id(db, ask)?;
            // A held answer of such words gets the hold's own refusal instead.
            if written
                && body.hold_ms.is_none()
                && let Some(option) = tools::undo::two_taps(db, ask, &text)
                    .map_err(|error| Reply::error(500, &error.to_string()))?
            {
                let refused = format!(
                    "ask {ask}: these words answer {option}, which cannot be undone: send them as the option, as its second tap does"
                );
                return Err(Reply::error(422, &refused));
            }
            let revision = body.revision;
            let answer = tools::Answer {
                ask,
                revision,
                text,
                run: body.run,
                by: "serve".to_owned(),
                comments: Vec::new(),
            };
            let Some(hold_ms) = body.hold_ms else {
                let answer = tools::Called {
                    write: answer,
                    call: body.call,
                };
                return Ok((line(&answer), Sent::Ask(ask, revision)));
            };
            if body.call.is_none() {
                return Err(Reply::error(
                    400,
                    "send call with hold_ms: a withdraw names it",
                ));
            }
            let bounds = tools::undo::HOLD_MS;
            if !bounds.contains(&hold_ms) {
                let wrong = format!(
                    "hold_ms is {hold_ms}: send {} to {}",
                    bounds.start(),
                    bounds.end()
                );
                return Err(Reply::error(400, &wrong));
            }
            let held = tools::Called {
                write: tools::undo::HeldAnswer {
                    held_answer: answer,
                    hold_ms,
                },
                call: body.call,
            };
            Ok((line(&held), Sent::Ask(ask, revision)))
        }
        Write::WithdrawAnswer(ask, call) => {
            let call = uuid::Uuid::parse_str(call)
                .map_err(|_| Reply::error(400, &format!("{call:?} is not a call id")))?;
            let ask = ask_id(db, ask)?;
            let withdraw = tools::undo::WithdrawLine {
                withdraw_answer: tools::undo::Withdraw { ask, call },
            };
            Ok((line(&withdraw), Sent::Withdraw(ask, call.to_string())))
        }
        Write::Dismiss(ask) => {
            let body: DismissBody = serde_json::from_slice(body).map_err(bad)?;
            let ask = ask_id(db, ask)?;
            let dismiss = tools::Dismiss {
                dismiss: ask,
                revision: Some(body.revision),
            };
            let dismiss = tools::Called {
                write: dismiss,
                call: body.call,
            };
            Ok((line(&dismiss), Sent::Ask(ask, body.revision)))
        }
        Write::Handover(ask) => {
            let body: HandoverBody = serde_json::from_slice(body).map_err(bad)?;
            let ask = ask_id(db, ask)?;
            handover_line(ask, body)
        }
        Write::WithdrawHandover(ask, call) => {
            let call = call_id(call)?;
            let ask = ask_id(db, ask)?;
            let withdraw = crate::held_acts::WithdrawLine {
                withdraw_act: crate::held_acts::Withdraw {
                    act: "handover".to_owned(),
                    ask: Some(ask),
                    call,
                },
            };
            Ok((
                line(&withdraw),
                Sent::WithdrawAct(call.to_string(), Some(ask)),
            ))
        }
        Write::WithdrawAck(call) => {
            let call = call_id(call)?;
            let withdraw = crate::held_acts::WithdrawLine {
                withdraw_act: crate::held_acts::Withdraw {
                    act: "ack".to_owned(),
                    ask: None,
                    call,
                },
            };
            Ok((line(&withdraw), Sent::WithdrawAct(call.to_string(), None)))
        }
        Write::TakeBack(ask) => {
            let body: TakeBackBody = serde_json::from_slice(body).map_err(bad)?;
            let ask = ask_id(db, ask)?;
            let take_back = tools::Called {
                write: crate::handover::TakeBack {
                    take_back: ask,
                    revision: body.revision,
                    person: person(body.person)?,
                },
                call: body.call,
            };
            Ok((line(&take_back), Sent::Ask(ask, body.revision)))
        }
        Write::Overturn(ask) => {
            let body: OverturnBody = serde_json::from_slice(body).map_err(bad)?;
            let ask = ask_id(db, ask)?;
            let overturn = crate::overturn::Line {
                overturn: ask,
                text: body.text,
            };
            Ok((line(&overturn), Sent::Nothing))
        }
        Write::Quiet => {
            let body: QuietBody = serde_json::from_slice(body).map_err(bad)?;
            let to = match (body.span.as_deref(), body.until.as_deref(), body.off) {
                (None, None, true) => crate::quiet::To::Off,
                (span, at, false) if span.is_some() != at.is_some() => {
                    let now =
                        priory_intake::intake::now().map_err(|error| Reply::error(500, &error))?;
                    let end = autopilot::until(span, at, now, jiff::tz::TimeZone::system())
                        .map_err(|error| Reply::error(400, &error))?;
                    crate::quiet::To::Until(end.strftime("%Y-%m-%dT%H:%M:%SZ").to_string())
                }
                _ => return Err(Reply::error(400, "send one of for, until and off: true")),
            };
            Ok((line(&crate::quiet::Line { quiet: to }), Sent::Nothing))
        }
        Write::Handovers => Err(Reply::error(500, "hand-overs in bulk are sent one by one")),
        Write::PlanComment(ask) => {
            let body: PlanCommentBody = serde_json::from_slice(body).map_err(bad)?;
            let ask = ask_id(db, ask)?;
            let comment = crate::plan::CommentLine {
                plan_comment: ask,
                revision: body.revision,
                file: body.file,
                first: body.first,
                last: body.last,
                quote: body.quote,
                body: body.body,
            };
            let revision = comment.revision;
            let comment = tools::Called {
                write: comment,
                call: body.call,
            };
            Ok((line(&comment), Sent::Ask(ask, revision)))
        }
        Write::PlanUncomment(ask, comment) => {
            let body: DismissBody = serde_json::from_slice(body).map_err(bad)?;
            let ask = ask_id(db, ask)?;
            let comment = comment
                .parse()
                .map_err(|_| Reply::error(404, &format!("there is no comment {comment}")))?;
            let removal = tools::Called {
                write: crate::plan::UncommentLine {
                    plan_uncomment: comment,
                    ask,
                    revision: body.revision,
                },
                call: body.call,
            };
            Ok((line(&removal), Sent::Ask(ask, body.revision)))
        }
        Write::Snooze => {
            let body: SnoozeBody = serde_json::from_slice(body).map_err(bad)?;
            let until = match (&body.span, &body.until, body.clear) {
                (Some(span), None, false) => snooze::until(Some(span), None),
                (None, Some(at), false) => snooze::until(None, Some(at)),
                (None, None, true) => Ok(None),
                _ => return Err(Reply::error(400, "send one of for, until and clear: true")),
            }
            .map_err(|error| Reply::error(400, &error))?;
            let id = match (&body.id, body.kind.as_str()) {
                (SnoozeId::Number(id), _) => *id,
                (SnoozeId::Name(name), "ask") => ask_id(db, name)?,
                (SnoozeId::Name(_), kind) => {
                    return Err(Reply::error(400, &format!("a {kind} id is a number")));
                }
            };
            let snooze = snooze::Snooze {
                snooze: snooze::Item {
                    kind: body.kind,
                    id,
                },
                until,
            };
            Ok((line(&snooze), Sent::Nothing))
        }
        Write::Ack => {
            let body: AckBody = serde_json::from_slice(body).map_err(bad)?;
            let id = match body.id {
                SnoozeId::Number(id) => serde_json::Value::from(id),
                SnoozeId::Name(name) => serde_json::Value::from(name),
            };
            let ack = crate::ack::Ack {
                ack: crate::ack::Item {
                    kind: body.kind,
                    id,
                    mark: body.mark,
                },
                person: person(body.person)?,
            };
            let sent = Sent::Seen(
                ack.ack.kind.clone(),
                ack.ack
                    .id
                    .as_str()
                    .map_or_else(|| ack.ack.id.to_string(), str::to_owned),
            );
            let Some(hold_ms) = body.hold_ms else {
                return Ok((line(&ack), sent));
            };
            held(crate::held_acts::Act::Ack(ack), hold_ms, body.call, sent)
        }
        Write::Comment(remark) => Ok((line(&remark_of(*remark, body)?), Sent::Nothing)),
        Write::Comments => {
            let comments = comments_of(body)?;
            let sent = &comments.write.report_comments;
            let sent = Sent::Report(sent.report.parse().unwrap_or(-1), sent.expected);
            Ok((line(&comments), sent))
        }
        Write::Pick => {
            let choice = choice_of(body)?;
            let sent = Sent::Pick(choice.pick.clone(), choice.option.clone(), choice.expected);
            Ok((line(&choice), sent))
        }
        Write::Add => {
            let add: priory_intake::request::Add = serde_json::from_slice(body).map_err(bad)?;
            if let Some(workflow) = add.workflow.as_ref().filter(|w| opted_out.contains(w)) {
                let message = format!(
                    "workflow `{workflow}` is not requestable: its file under workflows/ sets `requestable = false`"
                );
                return Err(Reply::error(400, &message));
            }
            Ok((line(&serde_json::json!({ "add": add })), Sent::Nothing))
        }
        Write::Act(task, act) => {
            let body: ActBody = serde_json::from_slice(body).map_err(bad)?;
            let takes = match *act {
                "unsay" => {
                    body.prompt.is_some()
                        && body.text.is_none()
                        && body.step.is_none()
                        && body.revision.is_none()
                        && body.pull_request.is_none()
                        && !body.resume
                }
                _ if body.prompt.is_some() => false,
                "say" => body.text.is_some() && body.step.is_none() && body.revision.is_none(),
                _ if body.pull_request.is_some() || body.resume => false,
                "revive" => body.text.is_none() && body.revision.is_none(),
                "cancel" | "release" => body.text.is_none() && body.step.is_none(),
                _ => body.text.is_none() && body.step.is_none() && body.revision.is_none(),
            };
            if !takes {
                let fields = match *act {
                    "say" => "text, an optional pull_request and an optional resume",
                    "unsay" => "a prompt",
                    "revive" => "an optional step",
                    "cancel" | "release" => "an optional revision",
                    _ => "no field",
                };
                return Err(Reply::error(400, &format!("{act} takes {fields}")));
            }
            let task = task
                .parse()
                .map_err(|_| Reply::error(404, &format!("there is no task {task}")))?;
            let act = tools::Act {
                act: (*act).to_owned(),
                task,
                step: body.step,
                hold: None,
                text: body.text,
                pull_request: body.pull_request,
                resume: body.resume,
                expected: body.revision,
                now: false,
                prompt: body.prompt,
                say: None,
            };
            Ok((line(&act), Sent::Task(act.task, act.expected)))
        }
        Write::Memory(..) => unreachable!("write publishes a memory verdict on the log itself"),
        Write::AbbotSay(_) => unreachable!("write publishes an abbot's message on the log itself"),
        Write::AbbotOrder => unreachable!("write checks the abbots' order against the factory"),
        Write::Runbook(_) => unreachable!("write publishes a runbook's write on the log itself"),
        Write::Review(..) => unreachable!("write sends a review's write itself"),
        Write::Guide(..) => unreachable!("write reads the diff of a guide's start itself"),
        Write::Move(task) => {
            let body: MoveBody = serde_json::from_slice(body).map_err(bad)?;
            let place = match (body.top, body.before, body.after) {
                (false, None, None) => None,
                (true, None, None) => Some(state::Place::Top),
                (false, Some(other), None) => Some(state::Place::Before(other)),
                (false, None, Some(other)) => Some(state::Place::After(other)),
                _ => return Err(Reply::error(400, "move takes one of top, before and after")),
            };
            if place.is_none() && body.band.is_none() {
                return Err(Reply::error(400, "move takes a band, a place or both"));
            }
            let task = task
                .parse()
                .map_err(|_| Reply::error(404, &format!("there is no task {task}")))?;
            let moved = state::Move {
                task,
                band: body.band,
                place,
                expected: body.revision,
            };
            let sent = Sent::Task(task, Some(body.revision));
            Ok((line(&state::MoveLine { r#move: moved }), sent))
        }
        Write::Subscribe => {
            let subscription: push::Subscription = serde_json::from_slice(body).map_err(bad)?;
            let change = push::Change::Subscribe(subscription);
            Ok((line(&push::Line { push: change }), Sent::Nothing))
        }
        Write::Unsubscribe => {
            let gone: Unsubscribe = serde_json::from_slice(body).map_err(bad)?;
            let change = push::Change::Unsubscribe {
                endpoint: gone.endpoint,
            };
            Ok((line(&push::Line { push: change }), Sent::Nothing))
        }
        Write::Follow => {
            let body: FollowBody = serde_json::from_slice(body).map_err(bad)?;
            let Some(resource) = crate::subscribe::resource(&body.resource) else {
                return Err(not_a_resource(&body.resource));
            };
            let request = crate::subscribe::Request {
                task: body.task,
                resource,
                expected: body.revision,
            };
            let sent = Sent::Task(request.task, request.expected);
            Ok((line(&crate::subscribe::Line { subscribe: request }), sent))
        }
        Write::Unfollow => {
            let body: UnfollowBody = serde_json::from_slice(body).map_err(bad)?;
            let Some(resource) = crate::subscribe::resource(&body.resource) else {
                return Err(not_a_resource(&body.resource));
            };
            let end = crate::subscribe::End {
                task: body.task,
                resource,
            };
            let sent = Sent::Task(end.task, None);
            Ok((line(&crate::subscribe::EndLine { unsubscribe: end }), sent))
        }
        Write::Label(task) => {
            let body: LabelBody = serde_json::from_slice(body).map_err(bad)?;
            if body.clear != body.evidence.is_none() || (body.clear && body.happened.is_some()) {
                return Err(Reply::error(
                    400,
                    "send evidence and an optional happened to mark, or clear: true alone",
                ));
            }
            let task = task
                .parse()
                .map_err(|_| Reply::error(404, &format!("there is no task {task}")))?;
            let request = crate::label::Request {
                task,
                evidence: body.evidence,
                happened: body.happened,
                clear: body.clear,
            };
            Ok((
                line(&crate::label::Line { label: request }),
                Sent::Task(task, None),
            ))
        }
        Write::TodoAdd => {
            let add: todo::Add = serde_json::from_slice(body).map_err(bad)?;
            let change = todo::Change::Add(add);
            Ok((line(&todo::Line { todo: change }), Sent::Nothing))
        }
        Write::TodoDone(id) => {
            let Empty {} = serde_json::from_slice(body).map_err(bad)?;
            let change = todo::Change::Done(*id);
            Ok((line(&todo::Line { todo: change }), Sent::Nothing))
        }
        Write::Read(seq) => {
            let Empty {} = serde_json::from_slice(body).map_err(bad)?;
            Ok((line(&crate::post::ReadLine { read: *seq }), Sent::Nothing))
        }
        Write::BatchEdit(batch) => {
            let body: serde_json::Value = serde_json::from_slice(body).map_err(bad)?;
            let (revision, _) =
                crate::batch::edit_of(&body).map_err(|error| Reply::error(400, &error))?;
            let edit = crate::batch::EditLine {
                batch_edit: crate::batch::EditRequest {
                    batch: (*batch).to_owned(),
                    body,
                },
            };
            Ok((line(&edit), Sent::Batch((*batch).to_owned(), revision)))
        }
        Write::ReportRead => {
            let body: ReadBody = serde_json::from_slice(body).map_err(bad)?;
            let stored = crate::sections::reads::exists(db, &body.report);
            match stored {
                Ok(true) => {}
                Ok(false) => return Err(Reply::error(404, "no such report")),
                Err(error) => return Err(Reply::error(500, &error.to_string())),
            }
            let report_read = crate::sections::reads::Read {
                person: listing::ME.to_owned(),
                report: body.report,
            };
            Ok((
                line(&crate::sections::reads::Line { report_read }),
                Sent::Nothing,
            ))
        }
        Write::Seen => {
            let body: SeenBody = serde_json::from_slice(body).map_err(bad)?;
            // A browser clock ahead would hide the changes until it, so a visit is now at most.
            let at = body.at.min(priory_runtime::clock::wall());
            let seen = state::Visit {
                person: listing::ME.to_owned(),
                at,
                task: body.task,
                active: body.active,
            };
            Ok((line(&state::SeenLine { seen }), Sent::Nothing))
        }
        Write::AutopilotOff => {
            let Empty {} = serde_json::from_slice(body).map_err(bad)?;
            let off = autopilot::OffLine {
                autopilot: autopilot::OffVerb::Off,
            };
            Ok((line(&off), Sent::Nothing))
        }
    }
}

fn not_a_resource(resource: &str) -> Reply {
    Reply::error(
        400,
        &format!(
            "`{resource}` is not a resource: name github:owner/name#7, linear:ENG-7 or slack:C0123:1763500000.000100"
        ),
    )
}

/// The line of a hand-over of ask `ask`, held when the body sends `hold_ms`.
pub(super) fn handover_line(ask: i64, body: HandoverBody) -> Result<(String, Sent), Reply> {
    let handover = crate::handover::Handover {
        handover: ask,
        revision: Some(body.revision),
        person: person(body.person)?,
    };
    let sent = Sent::Ask(ask, body.revision);
    match body.hold_ms {
        None => Ok((line(&handover), sent)),
        Some(hold_ms) => held(
            crate::held_acts::Act::Handover(handover),
            hold_ms,
            body.call,
            sent,
        ),
    }
}

/// The line of `act` held for `hold_ms`, which needs the `call` its undo names.
fn held(
    act: crate::held_acts::Act,
    hold_ms: u64,
    call: Option<uuid::Uuid>,
    sent: Sent,
) -> Result<(String, Sent), Reply> {
    if call.is_none() {
        return Err(Reply::error(
            400,
            "send call with hold_ms: an undo names it",
        ));
    }
    let bounds = tools::undo::HOLD_MS;
    if !bounds.contains(&hold_ms) {
        let wrong = format!(
            "hold_ms is {hold_ms}: send {} to {}",
            bounds.start(),
            bounds.end()
        );
        return Err(Reply::error(400, &wrong));
    }
    let held = tools::Called {
        write: crate::held_acts::HeldAct {
            held_act: act,
            hold_ms,
        },
        call,
    };
    Ok((line(&held), sent))
}

/// Who a write names, `me` by default. A blank name names nobody, so it is refused.
fn person(person: Option<String>) -> Result<String, Reply> {
    match person {
        None => Ok(listing::ME.to_owned()),
        Some(person) if person.trim().is_empty() => Err(Reply::error(
            400,
            "person is blank: name who it is, or leave it out for me",
        )),
        Some(person) => Ok(person),
    }
}

fn call_id(call: &str) -> Result<uuid::Uuid, Reply> {
    uuid::Uuid::parse_str(call)
        .map_err(|_| Reply::error(400, &format!("{call:?} is not a call id")))
}

pub(super) fn line(message: &impl serde::Serialize) -> String {
    serde_json::to_string(message).expect("a socket line serializes")
}

/// The ask's number, from its number or the name of an outside ask, as `priory answer` reads it.
fn ask_id(db: &Connection, ask: &str) -> Result<i64, Reply> {
    if !ask.is_empty() && ask.bytes().all(|byte| byte.is_ascii_digit()) {
        return ask
            .parse()
            .map_err(|_| Reply::error(404, &format!("there is no ask {ask}")));
    }
    tools::ask_named(db, ask).map_err(|error| Reply::error(404, &error))
}

/// The reply to a write the daemon refused. For an ask: `404` once it is gone, `409` with the ask
/// when its revision moved or it closed. For a desk action: `404` without the task, `409` once the
/// state moved past the revision it was made on. `422` otherwise, such as an option a step does not
/// take.
pub(super) fn refusal(db: &Connection, sent: Sent, refused: &str) -> Reply {
    let (id, sent) = match sent {
        Sent::Ask(id, sent) => (id, sent),
        Sent::Withdraw(id, call) => return withdraw_refusal(db, id, &call, refused),
        Sent::WithdrawAct(call, ask) => return withdraw_act_refusal(db, &call, ask, refused),
        Sent::Task(task, expected) => {
            let found = db
                .query_row("SELECT 1 FROM tasks WHERE id = ?1", [task], |_| Ok(()))
                .optional()
                .and_then(|found| Ok((found, state::revision(db)?)));
            return match found {
                Ok((None, _)) => Reply::error(404, refused),
                Ok((_, at)) if expected.is_some_and(|expected| expected != at) => {
                    Reply::error(409, refused)
                }
                Ok(_) => Reply::error(422, refused),
                Err(error) => Reply::error(500, &error.to_string()),
            };
        }
        Sent::Pick(pick, option, sent) => return pick_refusal(db, &pick, &option, sent, refused),
        Sent::Batch(batch, sent) => {
            let at = db
                .query_row(
                    "SELECT plan_revision FROM batches WHERE CAST(id AS TEXT) = ?1 OR key = ?1",
                    [&batch],
                    |row| row.get::<_, i64>(0),
                )
                .optional();
            return match at {
                Ok(None) => Reply::error(404, refused),
                Ok(Some(at)) if at != sent => Reply::error(409, refused),
                Ok(Some(_)) => Reply::error(422, refused),
                Err(error) => Reply::error(500, &error.to_string()),
            };
        }
        Sent::Report(task, sent) => {
            let at = db
                .query_row(
                    "SELECT revision FROM reports WHERE task = ?1",
                    [task],
                    |row| row.get::<_, i64>(0),
                )
                .optional();
            return match at {
                Ok(None) => Reply::error(404, refused),
                Ok(Some(at)) if at != sent => Reply::error(409, refused),
                Ok(Some(_)) => comments_refusal(422, refused),
                Err(error) => Reply::error(500, &error.to_string()),
            };
        }
        Sent::Seen(kind, item) => {
            // Another device's Seen of the same item waits for its undo.
            return match held_act(db, "ack", &kind, &item) {
                Ok(true) => Reply::error(409, refused),
                Ok(false) => Reply::error(422, refused),
                Err(error) => Reply::error(500, &error.to_string()),
            };
        }
        Sent::Nothing => return Reply::error(422, refused),
    };
    let handing = match held_act(db, "handover", "ask", &id.to_string()) {
        Ok(handing) => handing,
        Err(error) => return Reply::error(500, &error.to_string()),
    };
    match listing::listed_ask(db, id) {
        Ok(None) => Reply::error(404, refused),
        Ok(Some(ask))
            if ask["state"] != "open"
                || ask["revision"] != sent
                || !ask["pending"].is_null()
                || handing =>
        {
            Reply::json(
                409,
                serde_json::json!({ "error": refused, "ask": ask }).to_string(),
            )
        }
        Ok(Some(_)) => Reply::error(422, refused),
        Err(error) => Reply::error(500, &error.to_string()),
    }
}

/// The reply to a withdraw the daemon refused: `404` when no held answer has its call, else `409`
/// with the ask, since the answer already applied or was refused.
fn withdraw_refusal(db: &Connection, id: i64, call: &str, refused: &str) -> Reply {
    let held = db
        .query_row(
            "SELECT 1 FROM pending_answers WHERE call = ?1 AND ask = ?2",
            params![call, id],
            |_| Ok(()),
        )
        .optional();
    match (held, listing::listed_ask(db, id)) {
        (Ok(Some(())), Ok(Some(ask))) => Reply::json(
            409,
            serde_json::json!({ "error": refused, "ask": ask }).to_string(),
        ),
        (Ok(_), Ok(_)) => Reply::error(404, refused),
        (Err(error), _) | (_, Err(error)) => Reply::error(500, &error.to_string()),
    }
}

/// Whether a held `act` waits on the desk item `kind` `item`.
fn held_act(db: &Connection, act: &str, kind: &str, item: &str) -> rusqlite::Result<bool> {
    db.query_row(
        "SELECT EXISTS (SELECT 1 FROM pending_acts
           WHERE act = ?1 AND kind = ?2 AND item = ?3 AND outcome IS NULL)",
        params![act, kind, item],
        |row| row.get(0),
    )
}

/// The reply to an undo of a held act the daemon refused: `404` when no held act has its call,
/// else `409`, with the ask for a hand-over, since the act already applied or was refused.
fn withdraw_act_refusal(db: &Connection, call: &str, ask: Option<i64>, refused: &str) -> Reply {
    let held = db
        .query_row(
            "SELECT 1 FROM pending_acts WHERE call = ?1 AND person != ''",
            [call],
            |_| Ok(()),
        )
        .optional();
    let listed = ask.map(|ask| listing::listed_ask(db, ask)).transpose();
    match (held, listed) {
        (Ok(Some(())), Ok(ask)) => {
            let mut body = serde_json::json!({ "error": refused });
            if let Some(Some(ask)) = ask {
                body["ask"] = ask;
            }
            Reply::json(409, body.to_string())
        }
        (Ok(None), Ok(_)) => Reply::error(404, refused),
        (Err(error), _) | (_, Err(error)) => Reply::error(500, &error.to_string()),
    }
}

/// The reply to a pick the daemon refused: `404` once no report holds it, `409` once its report
/// moved past the revision sent, or the pick holds this choice or an applied one. A pick this write recorded, whose request
/// then failed to publish, gets `422`, as does any other refusal.
fn pick_refusal(db: &Connection, pick: &str, option: &str, sent: i64, refused: &str) -> Reply {
    // `sections::pick` words a recorded pick so, whatever followed it.
    if refused.starts_with(&format!("pick {pick} is {option} at revision ")) {
        return Reply::error(422, refused);
    }
    let found = db
        .query_row(
            "SELECT reports.revision, json_extract(row.value, '$.pick.chosen'),
               json_extract(row.value, '$.pick.applied') IS NOT NULL
             FROM reports, json_each(reports.report, '$.sections') AS section,
               json_each(section.value, '$.rows') AS row
             WHERE json_extract(row.value, '$.pick.id') = ?1 LIMIT 1",
            [pick],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, bool>(2)?,
                ))
            },
        )
        .optional();
    match found {
        Ok(None) => Reply::error(404, refused),
        Ok(Some((at, chosen, applied)))
            if at != sent
                || (chosen.is_some() && (applied || chosen.as_deref() == Some(option))) =>
        {
            Reply::error(409, refused)
        }
        Ok(Some(_)) => Reply::error(422, refused),
        Err(error) => Reply::error(500, &error.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::{Write, write_line};
    use proptest::prelude::*;

    thread_local! {
        static DB: rusqlite::Connection = crate::state::memory();
    }

    proptest! {
        #[test]
        fn a_move_body_becomes_one_move_line_or_is_refused(
            body in r#"\{("revision": ?[0-9]{1,3}|"band": ?"[a-z]{0,6}"|"top": ?(true|false)|"before": ?[0-9]|"after": ?[0-9]|"x": ?1)(, ?("band": ?"[a-z]{0,6}"|"top": ?(true|false)|"before": ?[0-9]|"after": ?[0-9])){0,3}\}|.{0,40}"#
        ) {
            // A move reads nothing, so one migrated state serves every case.
            let written = DB.with(|db| write_line(db, &Write::Move("2"), body.as_bytes(), &[]));
            if let Ok((line, _)) = written {
                let line: crate::state::MoveLine = serde_json::from_str(&line).unwrap();
                prop_assert!(line.r#move.band.is_some() || line.r#move.place.is_some());
                prop_assert_eq!(line.r#move.task, 2);
            }
        }

        #[test]
        fn an_answer_body_keeps_the_id_of_its_call_or_is_refused(
            call in "[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-8[0-9a-f]{3}-[0-9a-f]{12}|.{0,60}"
        ) {
            let body = serde_json::json!({ "option": "a", "revision": 1, "call": call }).to_string();
            let written = DB.with(|db| {
                db.execute("INSERT OR IGNORE INTO asks (id, kind, name, question, options)
                    VALUES (1, 'outside', '1', 'q', '[]')", []).unwrap();
                write_line(db, &Write::Answer("1".to_owned()), body.as_bytes(), &[])
            });
            if let Ok((line, _)) = written {
                let line: crate::tools::Called<crate::tools::Answer> = serde_json::from_str(&line).unwrap();
                prop_assert_eq!(line.call, Some(call.parse::<uuid::Uuid>().unwrap()));
                prop_assert_eq!(line.write.ask, 1);
            }
        }

        #[test]
        fn a_plan_comment_body_becomes_one_comment_line_or_is_refused(
            body in r#"\{("revision": ?-?[0-9]{1,20}|"file": ?(null|"[a-z/.]{0,8}")|"first": ?-?[0-9]{1,22}|"last": ?-?[0-9]{1,22}|"quote": ?"[a-z\\]{0,4}"|"body": ?"[a-z ]{0,6}"|"x": ?1)(, ?("revision": ?-?[0-9]{1,20}|"file": ?(null|"[a-z/.]{0,8}")|"first": ?-?[0-9]{1,22}|"last": ?-?[0-9]{1,22}|"quote": ?"[a-z]{0,4}"|"body": ?"[a-z ]{0,6}")){0,6}\}|.{0,60}"#
        ) {
            let written = DB.with(|db| {
                db.execute("INSERT OR IGNORE INTO asks (id, kind, name, question, options)
                    VALUES (1, 'outside', '1', 'q', '[]')", []).unwrap();
                write_line(db, &Write::PlanComment("1".to_owned()), body.as_bytes(), &[])
            });
            if let Ok((line, _)) = written {
                let sent: serde_json::Value = serde_json::from_str(&body).unwrap();
                let line: crate::plan::CommentLine = serde_json::from_str(&line).unwrap();
                prop_assert_eq!(line.plan_comment, 1);
                prop_assert_eq!(Some(line.first as u64), sent["first"].as_u64());
                prop_assert_eq!(Some(line.last as u64), sent["last"].as_u64());
                prop_assert_eq!(Some(line.revision), sent["revision"].as_i64());
            }
        }

        #[test]
        fn a_plan_uncomment_names_one_comment_or_is_refused(
            comment in "-?[0-9]{1,22}|.{0,12}",
            body in r#"\{"revision": ?-?[0-9]{1,20}\}|\{"revision": ?1, ?"x": ?1\}|.{0,30}"#
        ) {
            let written = DB.with(|db| {
                db.execute("INSERT OR IGNORE INTO asks (id, kind, name, question, options)
                    VALUES (1, 'outside', '1', 'q', '[]')", []).unwrap();
                write_line(db, &Write::PlanUncomment("1".to_owned(), &comment), body.as_bytes(), &[])
            });
            if let Ok((line, _)) = written {
                let line: crate::plan::UncommentLine = serde_json::from_str(&line).unwrap();
                prop_assert_eq!(line.plan_uncomment, comment.parse::<i64>().unwrap());
                prop_assert_eq!(line.ask, 1);
            }
        }

        #[test]
        fn a_label_body_becomes_one_mark_or_one_clear_or_is_refused(
            body in r#"\{("evidence": ?"[a-z:/.]{0,12}"|"happened": ?"[0-9-]{0,10}"|"clear": ?(true|false)|"x": ?1)(, ?("evidence": ?"[a-z:/]{0,8}"|"happened": ?"[0-9-]{0,10}"|"clear": ?(true|false))){0,2}\}|.{0,40}"#
        ) {
            let written = DB.with(|db| write_line(db, &Write::Label("3"), body.as_bytes(), &[]));
            if let Ok((line, _)) = written {
                let line: crate::label::Line = serde_json::from_str(&line).unwrap();
                prop_assert_eq!(line.label.clear, line.label.evidence.is_none());
                prop_assert!(!line.label.clear || line.label.happened.is_none());
                prop_assert_eq!(line.label.task, 3);
            }
        }
    }
}
