//! Reading one log message: which runner it concerns and what it changes in the state.

use super::{
    Dropping, Error, Hold, UNACCEPTED, beat, claimed, closed, drop_requests, labels, offer, owner,
    posts, release_picks, renew, reports, requested, send, settle, settled, silence, stamped,
    take_over, unaccepted, unclaim, wants,
};
use crate::trace::Trace;
use herdr_bus::Message;
use jiff::Timestamp;
use priory_intake::intake::{
    self, ASK_ANSWERED as ANSWERED, ASK_APPLIED as APPLIED, ASK_COMMENTED as COMMENTED,
    ASK_DISMISSED as DISMISSED, ASK_POSTED as POSTED, ASK_UNCOMMENTED as UNCOMMENTED,
    DIOCESE_ALIVE, JAM_POSTED, NOTIFY_POSTED, NOTIFY_READ, POOL_RELEASED, REPORT_APPLIED,
    REPORT_COMMENTED, REPORT_PICKED, REQUEST_SETTLED as SETTLED, RUNNER_ALIVE as ALIVE,
    TASK_ACTED as ACTED, TASK_APPLIED as ACT_APPLIED, TASK_CLAIMED as CLAIMED,
    TASK_DECLINED as DECLINED, TASK_DROPPED as DROPPED, TASK_HELD as HELD, TASK_OFFERED as OFFERED,
};
use rusqlite::{OptionalExtension, Transaction, params};
use serde_json::json;

/// The messages that name the runner they come from or go to, refused for a runner without a file.
const NAMED: [&str; 22] = [
    intake::RUN_POSTED,
    intake::PR_MERGED,
    ALIVE,
    HELD,
    OFFERED,
    DECLINED,
    POSTED,
    NOTIFY_POSTED,
    NOTIFY_READ,
    JAM_POSTED,
    APPLIED,
    ANSWERED,
    DISMISSED,
    COMMENTED,
    UNCOMMENTED,
    ACTED,
    ACT_APPLIED,
    POOL_RELEASED,
    SETTLED,
    REPORT_PICKED,
    REPORT_COMMENTED,
    REPORT_APPLIED,
];

/// Handles `message` when ownership decides it, and returns the tmux sessions to kill. `None` leaves
/// it to routing.
pub(crate) fn handle(
    tx: &Transaction,
    message: &Message,
    me: &str,
    trace: &Trace,
    counter: Option<&crate::embed::Counter>,
) -> Result<Option<Vec<String>>, Error> {
    let text = |field: &str| message.data[field].as_str().unwrap_or_default();
    let kind = message.kind.as_str();
    // A runner the factory lacks owns nothing, so no machine lists or applies its messages.
    if NAMED.contains(&kind) && !trace.factory.runners.contains_key(text("runner")) {
        crate::state::record(tx, message, None, "refused", None)?;
        return Ok(Some(Vec::new()));
    }
    let mut kill = Vec::new();
    let mut waits = None;
    let outcome = match kind {
        ALIVE => {
            silence(tx, message.time)?;
            renew(tx, text("runner"), message.time)?;
            wants::features(tx, text("runner"), &message.data)?;
            match trace.runner.as_deref() {
                // A view-only machine has no alive message of its own, and takes nothing.
                None => {
                    if message.data["jam"] == false {
                        crate::jam::forget(tx, text("runner"))?;
                    }
                    offer(tx, None, trace.factory, message.time)?;
                }
                Some(me) if text("runner") == me => {
                    take_over(tx, me, trace.factory, message)?;
                    release_picks(tx, me, trace.factory, message)?;
                    offer(tx, Some(me), trace.factory, message.time)?;
                }
                Some(_) => {}
            }
            "noted"
        }
        DIOCESE_ALIVE => {
            beat(
                tx,
                message.time,
                message.data["pushes"] == true,
                message.data["pushes_notes"] == true,
                message.data["pushes_jams"] == true,
            )?;
            "noted"
        }
        HELD => {
            if let Some(moved) = super::moves::consented(tx, message, me, trace, counter)? {
                return Ok(Some(moved));
            }
            super::moves::voided(tx, text("key"), Some(text("runner")))?;
            tx.execute(
                "UPDATE claims SET hold = ?3, generation = ?4 WHERE key = ?1 AND runner = ?2",
                params![
                    text("key"),
                    text("runner"),
                    text("hold"),
                    message.data["generation"].as_i64()
                ],
            )?;
            crate::subjects::held(tx, &message.data)?;
            // A request that waited for this claim of its subject goes back to the claims.
            if text("hold") == "ended" && crate::subjects::reoffer(tx)? > 0 {
                offer(tx, trace.runner.as_deref(), trace.factory, message.time)?;
            }
            renew(tx, text("runner"), message.time)?;
            // A build before held states sends none: another runner's task then shows no state.
            if text("runner") != me && message.data.get("state").is_some() {
                tx.execute(
                    "INSERT INTO held_states (key, runner, state, step, changed)
                     SELECT ?1, ?2, ?3, ?4, ?5 WHERE EXISTS
                       (SELECT 1 FROM claims WHERE key = ?1 AND runner = ?2)
                     ON CONFLICT (key) DO UPDATE SET runner = excluded.runner,
                       state = excluded.state, step = excluded.step, changed = excluded.changed",
                    params![
                        text("key"),
                        text("runner"),
                        message.data["state"].as_str(),
                        message.data["step"].as_str(),
                        message.data["changed"].as_str(),
                    ],
                )?;
            }
            // A build before refusals sends none, and its task's page keeps Say.
            if text("runner") != me {
                match message.data["say_refusal"].as_str() {
                    Some(refusal) => tx.execute(
                        "INSERT INTO claim_say_refusals (key, runner, refusal)
                         SELECT ?1, ?2, ?3 WHERE EXISTS
                           (SELECT 1 FROM claims WHERE key = ?1 AND runner = ?2)
                         ON CONFLICT (key) DO UPDATE SET runner = excluded.runner,
                           refusal = excluded.refusal",
                        params![text("key"), text("runner"), refusal],
                    )?,
                    None => tx.execute(
                        "DELETE FROM claim_say_refusals WHERE key = ?1",
                        [text("key")],
                    )?,
                };
            }
            // A build before held specs sends none: its key's hold stays unknown.
            if let Some(spec) = message.data.get("spec") {
                tx.execute(
                    "INSERT INTO claim_holds (key, runner, spec) VALUES (?1, ?2, ?3)
                     ON CONFLICT (key) DO UPDATE SET runner = excluded.runner, spec = excluded.spec",
                    params![text("key"), text("runner"), spec.to_string()],
                )?;
            }
            super::carried::heard(tx, &message.data)?;
            if owner(tx, text("key"))?.is_some_and(|owner| owner.hold != Hold::Ended) {
                unclaim(tx, text("key"), false)?;
                kill.extend(settle(tx, me, trace, counter)?);
            }
            "noted"
        }
        CLAIMED => return claimed(tx, message, me, trace, counter).map(Some),
        OFFERED => super::moves::offered(tx, message, me, trace)?,
        DECLINED => super::moves::declined(tx, message, me)?,
        POOL_RELEASED => {
            crate::keep_busy::released(tx, trace.factory, message)?;
            "noted"
        }
        SETTLED => {
            settled::apply(tx, &message.data, me)?;
            "noted"
        }
        // `priory costs` reads every cost row of the inbox, whatever its outcome.
        intake::STEP_COST => "noted",
        intake::RUN_POSTED => {
            if text("runner") != me {
                posts::mirror_run(tx, message)?;
            }
            "noted"
        }
        intake::PR_MERGED => {
            posts::mirror_merge(tx, message)?;
            "noted"
        }
        POSTED => {
            if text("runner") != me {
                mirror(tx, message)?;
            }
            "noted"
        }
        // Only a view-only machine keeps another runner's note: it notifies for it, as for asks.
        NOTIFY_POSTED => {
            if trace.runner.is_none() && text("runner") != me {
                crate::notes::mirror(tx, message, crate::stall::clock())?;
            }
            "noted"
        }
        NOTIFY_READ => {
            crate::notes::read_logged(tx, message, me)?;
            "noted"
        }
        // Only a view-only machine keeps another runner's jam, as it keeps its notes.
        JAM_POSTED => {
            if trace.runner.is_none() && text("runner") != me {
                crate::jam::mirror(tx, message, crate::stall::clock())?;
            }
            "noted"
        }
        APPLIED => {
            outcome(tx, message)?;
            "noted"
        }
        ANSWERED | DISMISSED => {
            submitted(tx, message)?;
            if text("runner") != me {
                "elsewhere"
            } else {
                apply(tx, message, me, trace)?
            }
        }
        COMMENTED | UNCOMMENTED => {
            comment_submitted(tx, message)?;
            match text("runner") == me {
                true => apply(tx, message, me, trace)?,
                false => "elsewhere",
            }
        }
        ACT_APPLIED => {
            acted_outcome(tx, message)?;
            "noted"
        }
        REPORT_APPLIED => {
            reports::outcome(tx, message)?;
            "noted"
        }
        REPORT_PICKED | REPORT_COMMENTED => match text("runner") == me {
            true => reports::apply(tx, message, me, trace)?,
            false => "elsewhere",
        },
        ACTED => {
            acted(tx, message)?;
            if text("runner") != me {
                "elsewhere"
            } else {
                let (outcome, tmux) = apply_act(tx, message, me, trace)?;
                kill.extend(tmux);
                outcome
            }
        }
        DROPPED => match drop_requests(tx, &Dropping::key(text("key")))? {
            0 => "refused",
            _ => "noted",
        },
        _ if crate::route::requests(message) => match requested(tx, message, trace)? {
            Some((outcome, reason)) => {
                waits = reason;
                outcome
            }
            None => return Ok(None),
        },
        _ => {
            closed(tx, message)?;
            return Ok(None);
        }
    };
    crate::state::record(tx, message, None, outcome, None)?;
    if let Some(reason) = waits {
        tx.execute(
            "UPDATE inbox SET reason = ?2 WHERE id = ?1",
            params![message.id.to_string(), reason],
        )?;
    }
    if crate::route::requests(message) {
        // The key names the row everywhere, whatever subject its sender set.
        tx.execute(
            "UPDATE inbox SET subject = ?2 WHERE id = ?1",
            params![
                message.id.to_string(),
                crate::route::resources(message).first()
            ],
        )?;
    }
    if outcome == UNACCEPTED {
        let now = intake::now().unwrap_or_else(|_| Timestamp::now());
        tx.execute(
            "UPDATE inbox SET reason = ?2 WHERE id = ?1",
            params![
                message.id.to_string(),
                unaccepted(trace.factory, &[labels(&message.data)], now)
            ],
        )?;
    }
    Ok(Some(kill))
}

/// The actions another machine may send to a task of this runner.
const ACTS: [&str; 6] = ["resume", "revive", "cancel", "release", "say", "unsay"];

/// Applies an action another machine sent to a task of this runner, through the checks of a local
/// one, once it checked that this runner still holds the key at the generation the sender saw.
/// Queues its outcome for the log. Returns the inbox outcome and a tmux session to kill.
fn apply_act(
    tx: &Transaction,
    message: &Message,
    me: &str,
    trace: &Trace,
) -> Result<(&'static str, Option<String>), Error> {
    let data = &message.data;
    let (Some(key), Some(generation)) = (data["key"].as_str(), data["generation"].as_i64()) else {
        // Nothing names the task to tell the sender about.
        return Ok(("refused", None));
    };
    let mut tmux = None;
    let applied = (|| -> Result<Result<(), String>, Error> {
        let Some(act) = data["act"].as_str().filter(|act| ACTS.contains(act)) else {
            return Ok(Err(format!(
                "a malformed action: {} is none of resume, revive, cancel, release, say and unsay",
                data["act"]
            )));
        };
        match owner(tx, key)? {
            None => return Ok(Err(format!("no runner holds {key}"))),
            Some(owner) if owner.runner != me => {
                return Ok(Err(format!(
                    "runner {} holds {key}, not {me}",
                    owner.runner
                )));
            }
            Some(_) => {}
        }
        let Some(task) = super::holder(tx, key)? else {
            return Ok(Err(format!("runner {me} has no task {key}")));
        };
        let Some(now) = tx
            .query_row(
                "SELECT generation FROM tasks WHERE id = ?1",
                [task],
                |row| row.get::<_, i64>(0),
            )
            .optional()?
        else {
            return Ok(Err(format!("runner {me} has no task {key}")));
        };
        if now != generation {
            return Ok(Err(format!(
                "task {key} is at generation {now}, not {generation}"
            )));
        }
        let act = crate::tools::Act {
            act: act.to_owned(),
            task,
            step: data["step"].as_str().map(str::to_owned),
            hold: None,
            text: data["text"].as_str().map(str::to_owned),
            pull_request: None,
            resume: false,
            expected: None,
            now: false,
            prompt: None,
            say: data["say"].as_str().map(str::to_owned),
        };
        // A refused action leaves nothing behind, while the message itself is still recorded.
        tx.execute_batch("SAVEPOINT acted")?;
        let (reply, session) = crate::tools::act_in_tx(tx, &act, trace)?;
        match reply {
            Ok(_) => {
                tx.execute_batch("RELEASE acted")?;
                tmux = session;
                Ok(Ok(()))
            }
            Err(why) => {
                tx.execute_batch("ROLLBACK TO acted; RELEASE acted")?;
                Ok(Err(why))
            }
        }
    })()?;
    let submission = submission(message);
    let (outcome, why) = match &applied {
        Ok(()) => ("applied", None),
        Err(why) => ("refused", Some(why.as_str())),
    };
    let data = json!({
        "runner": me, "key": key, "generation": generation, "submission": submission,
        "outcome": outcome, "why": why,
    });
    let id = format!("task-applied/{submission}");
    send(
        tx,
        &stamped(ACT_APPLIED, data, &id).subject(format!("{me}:{key}")),
    )?;
    Ok((outcome, tmux))
}

/// Records an action sent to a task of any runner, pending until that runner applies it.
fn acted(tx: &Transaction, message: &Message) -> rusqlite::Result<()> {
    let data = &message.data;
    let (Some(runner), Some(key), Some(generation), Some(act)) = (
        data["runner"].as_str(),
        data["key"].as_str(),
        data["generation"].as_i64(),
        data["act"].as_str().filter(|act| ACTS.contains(act)),
    ) else {
        return Ok(());
    };
    tx.execute(
        "INSERT OR IGNORE INTO remote_task_submissions
           (submission, runner, key, generation, act, text, step, sent)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            submission(message),
            runner,
            key,
            generation,
            act,
            data["text"].as_str(),
            data["step"].as_str(),
            message.time.to_string()
        ],
    )?;
    Ok(())
}

/// Records what a task's runner made of an action sent to it.
fn acted_outcome(tx: &Transaction, message: &Message) -> rusqlite::Result<()> {
    let data = &message.data;
    let outcome = data["outcome"].as_str();
    if !matches!(outcome, Some("applied" | "refused")) {
        return Ok(());
    }
    tx.execute(
        "UPDATE remote_task_submissions SET outcome = ?2, why = ?3, applied = ?4
         WHERE submission = ?1 AND runner = ?5 AND outcome IS NULL",
        params![
            data["submission"].as_str(),
            outcome,
            data["why"].as_str(),
            message.time.to_string(),
            data["runner"].as_str()
        ],
    )?;
    Ok(())
}

/// Applies an answer or dismiss another machine sent to an ask of this runner, and queues its
/// outcome for the log, so the sender learns what became of it.
pub(crate) fn apply(
    tx: &Transaction,
    message: &Message,
    me: &str,
    trace: &Trace,
) -> Result<&'static str, Error> {
    let submission = submission(message);
    let ask = message.data["ask"].as_i64();
    // Anyone can publish on the log, so a malformed write is refused, never fatal.
    let applied = if message.kind == COMMENTED || message.kind == UNCOMMENTED {
        commented(tx, message)?
    } else if message.kind == ANSWERED {
        match serde_json::from_value::<crate::tools::Answer>(message.data.clone()) {
            Ok(answer) => {
                let head = |worktree: &std::path::Path, branch: &str| {
                    priory_runtime::runtime::kept_head(
                        &priory_runtime::runtime::home(),
                        worktree,
                        branch,
                    )
                };
                crate::tools::answer_in_tx(tx, &answer, trace, &head)?.map(|_| "answered")
            }
            Err(error) => Err(format!("a malformed answer: {error}")),
        }
    } else {
        let dismiss = crate::tools::Dismiss {
            dismiss: ask.unwrap_or_default(),
            revision: message.data["revision"].as_i64(),
        };
        match ask {
            Some(_) => {
                crate::tools::dismiss_in_tx(tx, &dismiss, trace.factory, None)?.map(|_| "dismissed")
            }
            None => Err("a malformed dismiss: it names no ask".to_owned()),
        }
    };
    if let Some(ask) = ask {
        let (outcome, why) = match &applied {
            Ok(outcome) => (*outcome, None),
            Err(why) => ("refused", Some(why.as_str())),
        };
        let data = json!({
            "runner": me, "ask": ask, "submission": submission, "outcome": outcome, "why": why,
        });
        let id = format!("applied/{submission}");
        send(
            tx,
            &stamped(APPLIED, data, &id).subject(format!("{me}:{ask}")),
        )?;
    }
    Ok(match applied {
        Ok(outcome) => outcome,
        Err(_) => "refused",
    })
}

/// Applies a comment, or the removal of one, that another machine sent to an ask of this runner.
fn commented(
    tx: &Transaction,
    message: &Message,
) -> rusqlite::Result<Result<&'static str, String>> {
    let data = &message.data;
    let int = |field: &str| data[field].as_i64();
    let line = |field: &str| {
        data[field]
            .as_u64()
            .and_then(|line| usize::try_from(line).ok())
    };
    if message.kind == UNCOMMENTED {
        let removal = (|| {
            Some(crate::plan::UncommentLine {
                plan_uncomment: int("comment")?,
                ask: int("ask")?,
                revision: int("revision")?,
            })
        })();
        return match removal {
            Some(removal) => Ok(crate::plan::uncomment_in(tx, &removal)?.map(|_| "uncommented")),
            None => Ok(Err("a malformed removal of a comment".to_owned())),
        };
    }
    let comment = (|| {
        Some(crate::plan::CommentLine {
            plan_comment: int("ask")?,
            revision: int("revision")?,
            file: data["file"].as_str().map(str::to_owned),
            first: line("first")?,
            last: line("last")?,
            quote: data["quote"].as_str()?.to_owned(),
            body: data["body"].as_str()?.to_owned(),
        })
    })();
    match comment {
        Some(comment) => Ok(crate::plan::comment_in(tx, &comment)?.map(|_| "commented")),
        None => Ok(Err("a malformed comment".to_owned())),
    }
}

/// The id a sender knows its answer or dismiss by: the one it put in the message, else the
/// message's own, as an answer sent before submissions existed carries.
pub(super) fn submission(message: &Message) -> String {
    message.data["submission"]
        .as_str()
        .map_or_else(|| message.id.to_string(), str::to_owned)
}

/// Records an answer or dismiss sent to another runner's ask, pending until that runner applies it.
fn submitted(tx: &Transaction, message: &Message) -> rusqlite::Result<()> {
    let data = &message.data;
    let (Some(runner), Some(ask)) = (data["runner"].as_str(), data["ask"].as_i64()) else {
        return Ok(());
    };
    let verb = if message.kind == ANSWERED {
        "answer"
    } else {
        "dismiss"
    };
    tx.execute(
        "INSERT OR IGNORE INTO remote_submissions (submission, runner, ask, revision, verb, text, sent)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            submission(message),
            runner,
            ask,
            data["revision"].as_i64(),
            verb,
            data["text"].as_str(),
            message.time.to_string()
        ],
    )?;
    Ok(())
}

/// Records a comment or its removal sent to another runner's ask, pending until that runner
/// applies it.
fn comment_submitted(tx: &Transaction, message: &Message) -> rusqlite::Result<()> {
    let data = &message.data;
    let (Some(runner), Some(ask)) = (data["runner"].as_str(), data["ask"].as_i64()) else {
        return Ok(());
    };
    let verb = if message.kind == COMMENTED {
        "comment"
    } else {
        "uncomment"
    };
    tx.execute(
        "INSERT OR IGNORE INTO remote_comment_submissions
           (submission, runner, ask, revision, verb, comment, file, first, last, body, sent)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
        params![
            submission(message),
            runner,
            ask,
            data["revision"].as_i64(),
            verb,
            data["comment"].as_i64(),
            data["file"].as_str(),
            data["first"].as_i64(),
            data["last"].as_i64(),
            data["body"].as_str(),
            message.time.to_string()
        ],
    )?;
    Ok(())
}

/// Records what the owner made of a submission: an answer, a dismiss, a comment or a removal.
fn outcome(tx: &Transaction, message: &Message) -> rusqlite::Result<()> {
    let data = &message.data;
    let outcome = data["outcome"].as_str();
    let tables: &[&str] = match outcome {
        Some("answered" | "dismissed") => &["remote_submissions"],
        Some("commented" | "uncommented") => &["remote_comment_submissions"],
        // A refusal names no verb, and its submission is in one of the two.
        Some("refused") => &["remote_submissions", "remote_comment_submissions"],
        _ => return Ok(()),
    };
    for table in tables {
        tx.execute(
            &format!(
                "UPDATE {table} SET outcome = ?2, why = ?3, applied = ?4
                 WHERE submission = ?1 AND runner = ?5 AND outcome IS NULL"
            ),
            params![
                data["submission"].as_str(),
                outcome,
                data["why"].as_str(),
                message.time.to_string(),
                data["runner"].as_str()
            ],
        )?;
    }
    Ok(())
}

/// Keeps another runner's post of an ask when it is newer than the one held.
fn mirror(tx: &Transaction, message: &Message) -> rusqlite::Result<()> {
    let data = &message.data;
    let (Some(runner), Some(ask), Some(version)) = (
        data["runner"].as_str(),
        data["ask"].as_i64(),
        data["version"].as_i64(),
    ) else {
        return Ok(());
    };
    let mut listed = data["listed"].clone();
    if !listed.is_object() {
        return Ok(());
    }
    listed["kind"] = data["kind"].clone();
    // An older runner posts no `plan_file`, so its ask lists none and the view names its runner.
    if let Some(plan) = data.get("plan_file") {
        listed["plan_file"] = plan.clone();
    }
    // An older runner posts no pictures, so its ask lists none, as before.
    if let Some(pictures) = data.get("pictures") {
        listed[super::pictures::POSTED] = pictures.clone();
    }
    tx.execute(
        "INSERT INTO remote_asks (runner, ask, version, data) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT (runner, ask) DO UPDATE SET version = excluded.version, data = excluded.data
         WHERE excluded.version > remote_asks.version",
        params![runner, ask, version, listed.to_string()],
    )?;
    Ok(())
}
