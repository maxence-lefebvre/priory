//! Which runner owns each task: claims, holds and leases read from the shared log.

use crate::subjects::Standing;
use crate::trace::Trace;
use herdr_bus::Message;
use jiff::{SignedDuration, Timestamp};
use priory_factory::factory::{EventLog, Factory};
use priory_factory::filters::{self, Labels};
use priory_intake::intake::{
    self, ASK_ANSWERED as ANSWERED, ASK_APPLIED as APPLIED, ASK_COMMENTED as COMMENTED,
    ASK_DISMISSED as DISMISSED, ASK_POSTED as POSTED, ASK_UNCOMMENTED as UNCOMMENTED,
    DIOCESE_ALIVE, JAM_POSTED, NOTIFY_POSTED, NOTIFY_READ, OUTPUT, POOL_RELEASED, REPORT_APPLIED,
    REPORT_COMMENTED, REPORT_PICKED, REPORT_POSTED, REQUEST_SETTLED as SETTLED,
    RUNNER_ALIVE as ALIVE, RUNNER_WANTED as WANTED, TASK_ACTED as ACTED,
    TASK_APPLIED as ACT_APPLIED, TASK_CLAIMED as CLAIMED, TASK_DROPPED as DROPPED,
    TASK_HELD as HELD, TASK_POSTED,
};
use priory_intake::log::Log;
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use uuid::Uuid;

pub(crate) mod abbots;
mod costs;
#[cfg(test)]
mod lookups;
mod named;
mod posts;
pub(crate) mod reports;
mod settled;
pub(crate) mod stories;
pub mod wants;

pub use named::{Named, named};
pub(crate) use posts::{remote_runs, remote_tasks_in};

pub(crate) use settled::served;

/// How long a runner's lease lasts past its last alive message.
pub(crate) const LEASE: SignedDuration = SignedDuration::from_mins(30);
/// A longer pause between two diocese heartbeats means the log was down.
pub(crate) const GAP: SignedDuration = SignedDuration::from_mins(3);
/// A diocese silent this long while runners reach the log is gone, and leases run as without one.
const GONE: SignedDuration = SignedDuration::from_hours(1);
const IDS: Uuid = Uuid::from_u128(0x7b1f_c2d4_9e3a_4c55_8a10_3f6e_2d9b_41c7);

type Error = Box<dyn std::error::Error>;

/// This machine's runner, when the factory has several, so that they own tasks through the log.
pub(crate) fn runner(factory: &Factory, host: Option<&str>) -> Result<Option<String>, String> {
    if factory.runners.len() < 2 {
        return Ok(None);
    }
    match host {
        Some(host) if factory.runners.contains_key(host) => Ok(Some(host.to_owned())),
        host => Err(format!(
            "this machine, `{}`, has no runner file in runners/, and the factory has several runners",
            host.unwrap_or("?")
        )),
    }
}

/// The consumer a daemon reads the log as: each runner reads all of it.
pub(crate) fn consumer(runner: Option<&str>) -> String {
    runner.map_or_else(|| "priory".to_owned(), |runner| format!("priory.{runner}"))
}

/// The name a view-only machine goes by: its hostname, which no runner file may name, since a
/// view-only machine owns nothing. Refused in a factory of one runner, which posts no ask.
pub(crate) fn viewer(factory: &Factory, host: Option<&str>) -> Result<String, String> {
    if factory.runners.len() < 2 {
        return Err(
            "--view-only needs a factory of several runners: with one, its daemon serves \
             every task and posts no ask"
                .to_owned(),
        );
    }
    match host {
        Some(host) if factory.runners.contains_key(host) => Err(format!(
            "this machine, `{host}`, has a runner file in runners/: run `priory daemon` without \
             --view-only"
        )),
        Some(host) => Ok(host.to_owned()),
        None => Ok("view".to_owned()),
    }
}

/// The consumer a view-only machine reads the log as, apart from every runner's.
pub(crate) fn view_consumer(viewer: &str) -> String {
    format!("priory.view.{viewer}")
}

/// The consumer the daemon of this state file reads the log as: a view-only daemon's own, or its
/// runner's.
pub(crate) fn local_consumer(db: &Connection) -> rusqlite::Result<(String, bool)> {
    let me = me(db)?;
    let viewing = db
        .query_row("SELECT 1 FROM view_only", [], |_| Ok(()))
        .optional()?
        .is_some();
    Ok(match (me, viewing) {
        (Some(viewer), true) => (view_consumer(&viewer), true),
        (me, _) => (consumer(me.as_deref()), false),
    })
}

/// Records `message` on a view-only machine named `viewer`: it keeps the runners' claims, holds,
/// leases, posts, submissions and memory candidates as a runner does, and claims, routes and
/// applies nothing. A task
/// request of a key no runner holds is `unaccepted` until a claim wins it, and any other source
/// event `ignored`.
pub(crate) fn view(
    db: &mut Connection,
    message: &Message,
    viewer: &str,
    trace: &Trace,
) -> Result<(), Error> {
    // A view-only machine places no task, so a want would only cost it a write.
    if message.kind == intake::RUNNER_WANTED {
        return Ok(());
    }
    let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    if message.kind == intake::WATCH_POSTED {
        posted(&tx, message, trace)?;
        return Ok(tx.commit()?);
    }
    if message.kind == TASK_POSTED {
        stories::mirror(&tx, message, trace)?;
        return Ok(tx.commit()?);
    }
    if message.kind == REPORT_POSTED {
        reports::mirror(&tx, &message.data, None, trace.factory)?;
        return Ok(tx.commit()?);
    }
    if message.kind == intake::ABBOT_STATUS {
        abbots::mirror(&tx, &message.data, None, trace.factory)?;
        return Ok(tx.commit()?);
    }
    let seen = tx
        .query_row(
            "SELECT 1 FROM inbox WHERE id = ?1",
            [message.id.to_string()],
            |_| Ok(()),
        )
        .optional()?;
    if seen.is_none() {
        let outcome = if crate::route::outsider(message) {
            Some("outsider")
        } else if crate::memories::handle(&tx, message)?.is_some()
            || crate::journals::handle(&tx, message)?.is_some()
            || crate::autopilot::handle(&tx, message, true)?.is_some()
            || crate::person_claims::handle(&tx, message)?.is_some()
            || crate::runbook::fold::handle(&tx, trace.factory, message)?.is_some()
            || crate::post::heard(&tx, message, trace.factory)?
            || handle(&tx, message, viewer, trace, None)?.is_some()
        {
            None
        } else {
            crate::state::renamed(&tx, message, crate::route::resources(message).first())?;
            if message.kind == "linear.issue.updated" {
                settle(&tx, viewer, trace, None)?;
            }
            Some("ignored")
        };
        if let Some(outcome) = outcome {
            crate::state::record(&tx, message, None, outcome, None)?;
        }
    }
    tx.commit()?;
    Ok(())
}

/// The messages that name the runner they come from or go to, refused for a runner without a file.
const NAMED: [&str; 20] = [
    intake::RUN_POSTED,
    intake::PR_MERGED,
    ALIVE,
    HELD,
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
            // A build before held specs sends none: its key's hold stays unknown.
            if let Some(spec) = message.data.get("spec") {
                tx.execute(
                    "INSERT INTO claim_holds (key, runner, spec) VALUES (?1, ?2, ?3)
                     ON CONFLICT (key) DO UPDATE SET runner = excluded.runner, spec = excluded.spec",
                    params![text("key"), text("runner"), spec.to_string()],
                )?;
            }
            if owner(tx, text("key"))?.is_some_and(|owner| owner.hold != Hold::Ended) {
                unclaim(tx, text("key"), false)?;
                kill.extend(settle(tx, me, trace, counter)?);
            }
            "noted"
        }
        CLAIMED => return claimed(tx, message, me, trace, counter).map(Some),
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
const ACTS: [&str; 5] = ["resume", "revive", "cancel", "release", "say"];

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
                "a malformed action: {} is none of resume, revive, cancel, release and say",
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
        let Some((task, now)) = tx
            .query_row(
                "SELECT id, generation FROM tasks WHERE key = ?1 ORDER BY id DESC LIMIT 1",
                [key],
                |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)),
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
            expected: None,
            now: false,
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
fn submission(message: &Message) -> String {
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
    tx.execute(
        "INSERT INTO remote_asks (runner, ask, version, data) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT (runner, ask) DO UPDATE SET version = excluded.version, data = excluded.data
         WHERE excluded.version > remote_asks.version",
        params![runner, ask, version, listed.to_string()],
    )?;
    Ok(())
}

/// Queues a post of each ask of this runner whose version moved past the one it posted last.
fn post(tx: &Transaction, me: &str, now: Timestamp) -> rusqlite::Result<()> {
    let moved = tx
        .prepare(
            "SELECT ask_versions.ask, ask_versions.version,
               CASE WHEN asks.task IS NULL THEN 'outside' ELSE asks.kind END
             FROM ask_versions JOIN asks ON asks.id = ask_versions.ask
             WHERE ask_versions.posted IS NULL OR ask_versions.posted < ask_versions.version
             ORDER BY ask_versions.ask",
        )?
        .query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (ask, version, kind) in moved {
        let Some(listed) = crate::listing::ask(tx, ask)? else {
            continue;
        };
        // Only an open ask carries its plan, so a closed one does not resend up to 128 KB.
        let plan_file = if listed["state"] == "open" {
            crate::listing::ask_plan(tx, ask)?
        } else {
            Value::Null
        };
        let data = json!({
            "runner": me, "ask": ask, "version": version, "kind": kind, "listed": listed,
            "plan_file": plan_file,
        });
        let id = format!("post/{me}/{ask}/{version}");
        let posted = stamped(POSTED, data, &id)
            .subject(format!("{me}:{ask}"))
            .time(now);
        send(tx, &posted)?;
        tx.execute(
            "UPDATE ask_versions SET posted = ?2 WHERE ask = ?1",
            params![ask, version],
        )?;
    }
    Ok(())
}

/// A request for a key no local task has: routed when this runner owns the key, else claimed when
/// this runner's filters accept it. A view-only machine claims none. With the outcome comes the
/// reason a request waits for another key's claim of its subject.
fn requested(
    tx: &Transaction,
    message: &Message,
    trace: &Trace,
) -> rusqlite::Result<Option<(&'static str, Option<String>)>> {
    let Some(key) = crate::route::resources(message).into_iter().next() else {
        return Ok(None);
    };
    let held_here = |owner: Option<Owned>| {
        owner.is_some_and(|owner| {
            owner.hold != Hold::Ended && Some(owner.runner.as_str()) == trace.runner.as_deref()
        })
    };
    let subjects = crate::subjects::of(message);
    let workflow = crate::subjects::workflow(&message.data);
    let alongside = message.data["alongside"] == true;
    let standing = crate::subjects::standing(tx, &key, &subjects, workflow, alongside)?;
    let joins_here = matches!(standing, Standing::Active { .. });
    if joins_here || crate::state::keyed(tx, Some(&key))?.is_some() {
        // A key this runner holds needs no settle: its claim tells the others.
        if let Some(me) = trace.runner.as_deref()
            && !held_here(owner(tx, &key)?)
        {
            served(tx, me, message)?;
        }
        return Ok(None);
    }
    // A picked request is the picking runner's: its pool's items and checks are there.
    if message.data["picked"] == true
        && let Some(picker) = message.data["runner"].as_str()
        && Some(picker) != trace.runner.as_deref()
    {
        return Ok(Some(("elsewhere", None)));
    }
    // Another key's active claim of one of its subjects owns it: its runner joins it there, else
    // it waits until that claim ends, and every runner offers it again.
    if let Standing::Claimed {
        key: holder,
        subject,
        ..
    } = &standing
    {
        let reason = crate::subjects::waiting(subject, holder);
        return Ok(Some(("elsewhere", Some(reason))));
    }
    match owner(tx, &key)? {
        Some(owner)
            if owner.hold != Hold::Ended
                && Some(owner.runner.as_str()) == trace.runner.as_deref() =>
        {
            Ok(None)
        }
        Some(owner) if owner.hold != Hold::Ended => Ok(Some(("elsewhere", None))),
        // A comment on a pull request a task owns goes to that task, on whichever runner holds it.
        _ if crate::route::feedback(message, trace.factory)
            && crate::state::joins(tx, message, trace.factory)? =>
        {
            if let Some(me) = trace.runner.as_deref() {
                served(tx, me, message)?;
            }
            Ok(None)
        }
        _ if crate::route::feedback(message, trace.factory)
            && watched_elsewhere(tx, message, &key)? =>
        {
            Ok(Some(("elsewhere", None)))
        }
        _ => {
            if let Standing::Held(holder) = &standing {
                crate::subjects::skipped(tx, message, holder)?;
                return Ok(Some(("skipped", Some(holder.reason()))));
            }
            let now = intake::now().unwrap_or_else(|_| Timestamp::now());
            let Some(me) = trace
                .runner
                .as_deref()
                .filter(|me| refusal(trace.factory, me, &labels(&message.data), now).is_none())
            else {
                return Ok(Some((UNACCEPTED, None)));
            };
            claim(
                tx,
                me,
                &key,
                &message.id.to_string(),
                &message.data["subjects"],
            )?;
            Ok(Some(("claiming", None)))
        }
    }
}

/// Keeps the newest watch posting of another runner of the factory, which names the pull requests
/// and branches its tasks own. A view-only machine keeps every runner's.
pub(crate) fn posted(tx: &Transaction, message: &Message, trace: &Trace) -> rusqlite::Result<()> {
    let Some(runner) = message.data["runner"].as_str().filter(|runner| {
        trace.factory.runners.len() > 1
            && trace.runner.as_deref() != Some(*runner)
            && trace.factory.runners.contains_key(*runner)
    }) else {
        return Ok(());
    };
    tx.execute("DELETE FROM postings WHERE runner = ?1", [runner])?;
    let resources = message.data["watches"].as_array().into_iter().flatten();
    for resource in resources.filter_map(|watch| watch["resource"].as_str()) {
        tx.execute(
            "INSERT OR IGNORE INTO postings (runner, resource, time) VALUES (?1, ?2, ?3)",
            params![runner, resource, message.time.to_string()],
        )?;
    }
    Ok(())
}

/// Whether another runner's posting, at most a week old at the comment request `message`, watches
/// its pull request `key` or the pull request's head branch, which a task's branch posting names
/// from its first run on.
fn watched_elsewhere(tx: &Transaction, message: &Message, key: &str) -> rusqlite::Result<bool> {
    let branch: Option<String> = tx
        .query_row(
            "SELECT 'github:' || json_extract(data, '$.repo') || '@' || json_extract(data, '$.head_branch')
             FROM inbox WHERE id = ?1",
            [message.data["source"].as_str()],
            |row| row.get(0),
        )
        .optional()?
        .flatten();
    tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM postings WHERE julianday(?3) - julianday(time) <= 7
           AND (resource = ?1 OR resource = ?2 OR ?2 GLOB resource || '-?*'))",
        params![key, branch, message.time.to_string()],
        |row| row.get(0),
    )
}

/// Publishes this runner's claim of `key` for its request `request`, about the request's
/// `subjects` when it names any.
fn claim(
    tx: &Transaction,
    me: &str,
    key: &str,
    request: &str,
    subjects: &Value,
) -> rusqlite::Result<()> {
    let mut claim = json!({ "key": key, "runner": me, "request": request });
    if subjects
        .as_array()
        .is_some_and(|subjects| !subjects.is_empty())
    {
        claim["subjects"] = subjects.clone();
    }
    let id = format!("claim/{request}/{me}");
    send(tx, &stamped(CLAIMED, claim, &id).subject(key))
}

/// The inbox outcome of a request that no filter of this runner let it claim.
const UNACCEPTED: &str = "unaccepted";

/// The inbox rows of the unaccepted requests whose key no runner holds.
/// Its users order by `+seq`, so SQLite reads the partial index `inbox_unaccepted` and not the whole inbox.
macro_rules! unheld {
    () => {
        "outcome = 'unaccepted' AND NOT EXISTS (SELECT 1 FROM claims
           WHERE claims.key = inbox.subject AND claims.hold != 'ended')"
    };
}

/// The inbox rows of the first unaccepted request of each key that no runner holds.
const WAITING: &str = concat!(
    unheld!(),
    " AND seq = (SELECT min(seq) FROM inbox AS first
        WHERE first.subject = inbox.subject AND first.outcome = 'unaccepted')"
);

/// The unaccepted requests whose key runner `?1` holds, oldest first.
const OWN: &str =
    "SELECT id FROM inbox WHERE outcome = 'unaccepted' AND EXISTS (SELECT 1 FROM claims
       WHERE claims.key = inbox.subject AND claims.hold != 'ended' AND claims.runner = ?1)
     ORDER BY +seq";

/// The unaccepted requests of the keys no runner holds, oldest first.
const UNHELD: &str = concat!(
    "SELECT id, subject, data FROM inbox WHERE ",
    unheld!(),
    " ORDER BY +seq"
);

/// The created requests of the tasks runner `?1` should claim, with `?2` the lead trigger.
// CROSS JOIN reads tasks first: with no statistics, SQLite walked all of `inbox_by_task`.
const UNCLAIMED: &str = "SELECT tasks.key, inbox.id, tasks.generation,
       tasks.state IN ('done', 'failed', 'dropped') FROM tasks
       CROSS JOIN inbox ON inbox.task = tasks.id AND inbox.outcome = 'created'
     WHERE tasks.trigger IS NOT ?2 AND tasks.trigger IS NOT 'priory/consult' AND CASE WHEN tasks.state IN ('done', 'failed', 'dropped')
       THEN tasks.id = (SELECT max(id) FROM tasks AS later WHERE later.key = tasks.key)
         AND NOT EXISTS (SELECT 1 FROM claims WHERE claims.key = tasks.key)
       ELSE NOT EXISTS (SELECT 1 FROM claims WHERE claims.key = tasks.key
         AND claims.runner = ?1) END";

/// Settles each unaccepted request whose key a runner holds: its owner routes it, as it would had
/// it read it now, and every other machine leaves it to that owner. Else its key's end would offer
/// a request that the owner served already.
pub(crate) fn settle(
    tx: &Transaction,
    me: &str,
    trace: &Trace,
    counter: Option<&crate::embed::Counter>,
) -> Result<Vec<String>, Error> {
    tx.execute(
        "UPDATE inbox SET outcome = 'elsewhere', reason = NULL
         WHERE outcome = 'unaccepted' AND EXISTS (SELECT 1 FROM claims
           WHERE claims.key = inbox.subject AND claims.hold != 'ended' AND claims.runner != ?1)",
        [me],
    )?;
    let own = tx
        .prepare(OWN)?
        .query_map([me], |row| row.get(0))?
        .collect::<rusqlite::Result<Vec<String>>>()?;
    reroute(tx, &own, trace, counter)
}

/// Routes every unaccepted request, in a factory that has one runner now: no filter keeps a
/// request from it, only its task's start.
pub(crate) fn unplace(
    db: &mut Connection,
    trace: &Trace,
    counter: Option<&crate::embed::Counter>,
) -> Result<Vec<String>, Error> {
    let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let all = tx
        .prepare("SELECT id FROM inbox WHERE outcome = 'unaccepted' ORDER BY seq")?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<Vec<String>>>()?;
    let kill = reroute(&tx, &all, trace, counter)?;
    tx.commit()?;
    Ok(kill)
}

fn reroute(
    tx: &Transaction,
    ids: &[String],
    trace: &Trace,
    counter: Option<&crate::embed::Counter>,
) -> Result<Vec<String>, Error> {
    let mut kill = Vec::new();
    for id in ids {
        let Some(request) = stored(tx, id)? else {
            continue;
        };
        tx.execute("UPDATE inbox SET reason = NULL WHERE id = ?1", [id])?;
        kill.extend(crate::state::route_in(tx, &request, trace, counter)?);
    }
    Ok(kill)
}

/// The labels a task request carries.
pub(crate) fn labels(data: &Value) -> Labels {
    serde_json::from_value(data["labels"].clone()).unwrap_or_default()
}

/// Why runner `runner`'s filters keep a task with `labels` off it at `at`, if they do:
/// `runner desktop's filter !project=oss holds it until 18:00`.
pub(crate) fn refusal(
    factory: &Factory,
    runner: &str,
    labels: &Labels,
    at: Timestamp,
) -> Option<String> {
    let file = &factory.runners.get(runner)?.value;
    let refused = filters::accepts(&file.filters, labels, at).err()?;
    let until = refused
        .until
        .map(|until| {
            format!(
                " until {}",
                filters::when(until, at, &filters::zone(&file.filters))
            )
        })
        .unwrap_or_default();
    Some(format!(
        "runner {runner}'s filter {} holds it{until}",
        refused.filter
    ))
}

/// Whether a runner's filters accept a key whose requests carry `requests`' labels at `at`.
#[derive(Debug, PartialEq)]
pub(crate) enum Accepting {
    Now,
    /// Why it waits: `no runner accepts it until 18:00`, at the first time one of them does.
    Later(String),
    Never,
}

/// Why no runner claims a key whose requests carry `requests`' labels at `at`: `no runner accepts it
/// until 18:00`, at the first time one of them does.
fn unaccepted(factory: &Factory, requests: &[Labels], at: Timestamp) -> String {
    match accepting(factory, requests, at) {
        Accepting::Now => "waits for a runner to claim it".to_owned(),
        Accepting::Later(why) => why,
        Accepting::Never => "no runner accepts it".to_owned(),
    }
}

pub(crate) fn accepting(factory: &Factory, requests: &[Labels], at: Timestamp) -> Accepting {
    let lifts = factory.runners.values().flat_map(|file| {
        let filters = &file.value.filters;
        requests.iter().filter_map(move |labels| {
            let until = match filters::accepts(filters, labels, at) {
                Ok(()) => at,
                Err(refused) => refused.until?,
            };
            Some((until, filters::zone(filters)))
        })
    });
    match lifts.min_by_key(|(until, _)| *until) {
        Some((until, zone)) if until > at => Accepting::Later(format!(
            "no runner accepts it until {}",
            filters::when(until, at, &zone)
        )),
        Some(_) => Accepting::Now,
        None => Accepting::Never,
    }
}

/// Claims, for each key no runner holds, the first unaccepted request that `me`'s filters accept at
/// `at`; tells again why the requests of each other key wait.
fn offer(
    tx: &Transaction,
    me: Option<&str>,
    factory: &Factory,
    at: Timestamp,
) -> rusqlite::Result<()> {
    let waiting = tx
        .prepare(UNHELD)?
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut keys: BTreeMap<String, Vec<(String, Labels, Value)>> = BTreeMap::new();
    for (id, key, data) in waiting {
        let data: Value = serde_json::from_str(&data).unwrap_or_default();
        let labels = labels(&data);
        keys.entry(key)
            .or_default()
            .push((id, labels, data["subjects"].clone()));
    }
    for (key, requests) in keys {
        let accepted = me.and_then(|me| {
            let (id, _, subjects) = requests
                .iter()
                .find(|(_, labels, _)| refusal(factory, me, labels, at).is_none())?;
            Some((me, id, subjects))
        });
        if let Some((me, id, subjects)) = accepted {
            claim(tx, me, &key, id, subjects)?;
            tx.execute(
                "UPDATE inbox SET outcome = 'claiming', reason = NULL WHERE id = ?1",
                [id],
            )?;
            continue;
        }
        let labels: Vec<_> = requests.into_iter().map(|(_, labels, _)| labels).collect();
        tx.execute(
            "UPDATE inbox SET reason = ?2
             WHERE subject = ?1 AND outcome = 'unaccepted' AND reason IS NOT ?2",
            params![key, unaccepted(factory, &labels, at)],
        )?;
    }
    Ok(())
}

/// Which waiting requests to drop.
struct Dropping<'a> {
    key: &'a str,
    /// Also the keys that extend `key` with a `.` suffix.
    extended: bool,
    /// Only requests no newer than this, so a late copy of an old close drops none.
    until: Option<Timestamp>,
    /// Only requests that an issue's entry into this Linear view made.
    view: Option<&'a str>,
}

impl<'a> Dropping<'a> {
    fn key(key: &'a str) -> Self {
        Self {
            key,
            extended: false,
            until: None,
            view: None,
        }
    }
}

/// Takes back this runner's claims of `key`, and with `extended` of the keys that extend it with a
/// `.` suffix, that are not on the log yet: their requests wait again, unless another runner won. A claim on the log
/// stays, since builds that know no drop accept it, so every build must.
pub(crate) fn unclaim(tx: &Transaction, key: &str, extended: bool) -> rusqlite::Result<()> {
    let queued = tx
        .prepare(
            "SELECT sends.id, inbox.id FROM sends
             JOIN inbox ON inbox.id = json_extract(message, '$.data.request')
             WHERE json_extract(message, '$.type') = ?3
               AND json_extract(message, '$.data.from') IS NULL
               -- A request that became a task here is adopted by its claim, which stays.
               AND inbox.outcome IN ('claiming', 'elsewhere')
               AND (inbox.subject = ?1
                 OR ?2 AND substr(inbox.subject, 1, length(?1) + 1) = ?1 || '.')",
        )?
        .query_map(params![key, extended, CLAIMED], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (send, request) in queued {
        tx.execute("DELETE FROM sends WHERE id = ?1", [send])?;
        tx.execute(
            "UPDATE inbox SET outcome = 'unaccepted' WHERE id = ?1 AND outcome = 'claiming'",
            [request],
        )?;
    }
    Ok(())
}

/// Drops the unaccepted requests of a key that no runner holds, and returns how many. It leaves a
/// request whose claim is on the log.
fn drop_requests(tx: &Transaction, drop: &Dropping) -> rusqlite::Result<usize> {
    unclaim(tx, drop.key, drop.extended)?;
    tx.execute(
        "UPDATE inbox SET outcome = 'dropped', reason = NULL
         WHERE outcome = 'unaccepted'
           AND (subject = ?1 OR ?2 AND substr(subject, 1, length(?1) + 1) = ?1 || '.')
           AND (?3 IS NULL OR julianday(time) <= julianday(?3))
           AND (?4 IS NULL OR EXISTS (SELECT 1 FROM inbox AS source
             WHERE source.id = json_extract(inbox.data, '$.source')
               AND source.type = 'linear.issue.entered'
               AND json_extract(source.data, '$.view') = ?4))
           AND NOT EXISTS (SELECT 1 FROM claims
             WHERE claims.key = inbox.subject AND claims.hold != 'ended')",
        params![
            drop.key,
            drop.extended,
            drop.until.map(|until| until.to_string()),
            drop.view
        ],
    )
}

/// Drops the waiting requests of the issue or pull request that `message` closes, of the review it
/// withdraws, or of the Linear view its issue left.
fn closed(tx: &Transaction, message: &Message) -> rusqlite::Result<()> {
    let review = crate::route::review(message).filter(|_| crate::route::withdraws(message));
    let view = message.data["view"]
        .as_str()
        .filter(|_| message.kind == "linear.issue.left");
    let closes = [intake::ISSUE_CLOSED, intake::PR_CLOSED].contains(&message.kind.as_str())
        || view.is_some();
    let resource = review.or_else(|| {
        crate::route::resources(message)
            .into_iter()
            .next()
            .filter(|_| closes)
    });
    let Some(resource) = resource else {
        return Ok(());
    };
    drop_requests(
        tx,
        &Dropping {
            extended: closes,
            until: Some(message.time),
            view,
            ..Dropping::key(&resource)
        },
    )
    .map(|_| ())
}

/// Publishes a person's drop of the requests of `key` that no runner claimed.
pub fn drop_request(factory: &Factory, db: &Connection, key: &str) -> Result<String, String> {
    crate::link::refuse_while_unreachable(db)?;
    let data = json!({ "key": key, "by": "cli" });
    publish(factory.log(), &Message::new(DROPPED, data).subject(key))
        .map_err(|why| why.said("task"))?;
    Ok(format!(
        "drop of {key} sent: every runner drops its request as it reads the log, unless a runner claimed it first"
    ))
}

/// Whether a request of `key` waits here that no runner claimed.
pub fn waits(db: &Connection, key: &str) -> rusqlite::Result<bool> {
    Ok(unaccepted_rows(db)?.iter().any(|row| row["key"] == key))
}

/// Applies a claim read from the log: the first that wins a key makes its runner the owner, which
/// creates the task from its request, and the runner it took the key from drops its copy.
fn claimed(
    tx: &Transaction,
    message: &Message,
    me: &str,
    trace: &Trace,
    counter: Option<&crate::embed::Counter>,
) -> Result<Vec<String>, Error> {
    let data = &message.data;
    let (key, runner) = (
        data["key"].as_str().unwrap_or_default(),
        data["runner"].as_str().unwrap_or_default(),
    );
    let given = data["given"] == true;
    let ended = data["ended"] == true;
    let current = owner(tx, key)?;
    let alive = match &current {
        Some(current) => lease(tx, &current.runner)?,
        None => None,
    };
    let request = data["request"].as_str().unwrap_or_default();
    crate::keep_busy::landed(tx, request)?;
    // Every runner records the log in its order, so inbox positions compare alike everywhere.
    let at = tx
        .query_row("SELECT seq FROM inbox WHERE id = ?1", [request], |row| {
            row.get::<_, i64>(0)
        })
        .optional()?;
    let won = current.as_ref().and_then(|current| current.won);
    let fresh = at.is_some_and(|at| won.is_none_or(|won| at > won));
    let claim = Claim {
        from: data["from"].as_str(),
        given,
        fresh,
        diocese: diocese(tx)?,
        time: message.time,
    };
    let held = current.as_ref().map(|current| Owner {
        runner: &current.runner,
        hold: current.hold,
        alive,
    });
    // A breaker's ask's task is this runner's own and never runs, so no claim takes its key.
    if crate::abbots::caps::hosts_key(tx, key)? {
        crate::state::record(tx, message, None, "refused", None)?;
        return Ok(Vec::new());
    }
    if claim.from.is_none() && claim.fresh && crate::subjects::loses(tx, key, request, data)? {
        crate::state::record(tx, message, None, "refused", None)?;
        // The runner whose task has its subject joins the request to it, as had it come first.
        let Some(stored) = stored(tx, request)? else {
            return Ok(Vec::new());
        };
        // Each runner that read the request before the winning claim claims it too: join it once.
        if crate::subjects::routed(tx, request)? {
            return Ok(Vec::new());
        }
        let subjects = crate::subjects::of(&stored);
        let workflow = crate::subjects::workflow(&stored.data);
        if crate::subjects::active(tx, &subjects, workflow)?.is_none() {
            return Ok(Vec::new());
        }
        let kill = crate::state::route_in(tx, &stored, trace, counter)?;
        served(tx, me, &stored)?;
        return Ok(kill);
    }
    if !trace.factory.runners.contains_key(runner) || !wins(&claim, held.as_ref()) {
        crate::state::record(tx, message, None, "refused", None)?;
        // A copy here whose own claim lost can never run: the log gives its key to another runner.
        let Some(owner) = current.filter(|current| runner == me && current.runner != me) else {
            return Ok(Vec::new());
        };
        let Some(task) = crate::state::keyed(tx, Some(&key.to_owned()))? else {
            return Ok(Vec::new());
        };
        let reason = format!("owned by runner {}", owner.runner);
        return Ok(crate::tools::cancel(tx, task.id, &reason)?
            .into_iter()
            .collect());
    }
    let seq = crate::state::record(tx, message, None, "claimed", None)?;
    // The hold its old runner last said the task has: the log gives it before the claim.
    let carried: Option<Value> = match claim.from {
        Some(from) => tx
            .query_row(
                "SELECT spec FROM claim_holds WHERE key = ?1 AND runner = ?2",
                [key, from],
                |row| row.get::<_, Option<String>>(0),
            )
            .optional()?
            .flatten()
            .map(|spec| serde_json::from_str(&spec).unwrap_or(Value::Null)),
        None => None,
    };
    tx.execute("DELETE FROM claim_holds WHERE key = ?1", [key])?;
    tx.execute("DELETE FROM held_states WHERE key = ?1", [key])?;
    tx.execute(
        "INSERT INTO claims (key, runner, request, won, hold) VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT (key) DO UPDATE SET runner = excluded.runner, request = excluded.request,
           hold = excluded.hold, published = NULL, won = excluded.won, generation = NULL,
           published_generation = NULL",
        params![
            key,
            runner,
            request,
            seq,
            // A person's gift stays with its runner until that runner says its own hold, even
            // while that runner is away: else the next alive message of the old one takes it back.
            match (ended, given) {
                (true, _) => "ended",
                (false, true) => "kept",
                (false, false) => "waiting",
            }
        ],
    )?;
    crate::subjects::won(tx, key, data)?;
    // The request, then each later one of the key that no task here took, and each one no filter
    // let this runner claim, are this task's.
    let mut pending: Vec<String> = tx
        .prepare(
            // Two queries, since each seeks in an index and an `OR` of them scans the inbox.
            "SELECT id, seq FROM inbox WHERE subject = ?1 AND id != ?2
               AND outcome IN ('claiming', 'elsewhere')
               AND seq > (SELECT seq FROM inbox WHERE id = ?2)
             UNION ALL
             SELECT id, seq FROM inbox WHERE subject = ?1 AND id != ?2 AND outcome = 'unaccepted'
             ORDER BY seq",
        )?
        .query_map([key, request], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    pending.insert(0, request.to_owned());
    let request_id = request;
    let mut kill = Vec::new();
    // Any copy of the task here stops, so the key runs on one runner only.
    if runner != me
        && let Some(task) = crate::state::keyed(tx, Some(&key.to_owned()))?
    {
        let reason = if given {
            format!("given to runner {runner}")
        } else if claim.from.is_some() {
            format!("moved to runner {runner}: its lease ended")
        } else {
            format!("claimed by runner {runner}")
        };
        kill.extend(crate::tools::cancel(tx, task.id, &reason)?);
    }
    for id in &pending {
        if runner != me {
            tx.execute(
                "UPDATE inbox SET outcome = 'elsewhere', reason = NULL
                 WHERE id = ?1 AND outcome IN ('claiming', 'unaccepted')",
                [id],
            )?;
            continue;
        }
        // A runner that adopts its own task, or is given it back, already has it; an ended one
        // needs none.
        if id == request && (ended || crate::state::keyed(tx, Some(&key.to_owned()))?.is_some()) {
            continue;
        }
        let Some(mut request) = stored(tx, id)? else {
            continue;
        };
        // A moved task keeps the hold it had, not the one its request first gave it.
        let moved = carried.as_ref().filter(|_| id.as_str() == request_id);
        if moved.is_some() {
            request.data["hold"] = Value::Null;
        }
        kill.extend(crate::state::route_in(tx, &request, trace, counter)?);
        if let Some(spec) = moved.filter(|spec| spec.is_object())
            && let Some(task) = crate::state::keyed(tx, Some(&key.to_owned()))?
        {
            crate::hold::carried(tx, task.id, spec)?;
        }
    }
    if runner == me {
        let task = crate::state::keyed(tx, Some(&key.to_owned()))?.map(|task| task.id);
        tx.execute(
            "UPDATE inbox SET task = ?2 WHERE seq = ?1",
            params![seq, task],
        )?;
    }
    Ok(kill)
}

/// The request `id` as the inbox stored it.
pub(crate) fn stored(tx: &Connection, id: &str) -> Result<Option<Message>, Error> {
    let row = tx
        .query_row(
            "SELECT type, subject, time, data, links FROM inbox WHERE id = ?1",
            [id],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                ))
            },
        )
        .optional()?;
    let Some((kind, subject, time, data, links)) = row else {
        return Ok(None);
    };
    Ok(Some(Message {
        id: id.parse()?,
        kind,
        subject,
        time: time.parse()?,
        data: serde_json::from_str(&data)?,
        links: serde_json::from_str(&links)?,
    }))
}

/// Claims each waiting key of another runner whose lease ended before this runner's `alive`, unless
/// this runner's filters refuse its task then.
fn take_over(
    tx: &Transaction,
    me: &str,
    factory: &Factory,
    alive: &Message,
) -> rusqlite::Result<()> {
    let lapsed_keys = tx
        .prepare(
            "SELECT claims.key, claims.runner, claims.request, leases.alive,
               coalesce(request.data, '{}')
             FROM claims LEFT JOIN leases ON leases.runner = claims.runner
               LEFT JOIN inbox AS request ON request.id = claims.request
             WHERE claims.runner != ?1 AND claims.hold = 'waiting' ORDER BY claims.key",
        )?
        .query_map([me], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, Option<i64>>(3)?,
                row.get::<_, String>(4)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let diocese = diocese(tx)?;
    for (key, from, request, renewed, data) in lapsed_keys {
        let renewed = renewed.and_then(|second| Timestamp::from_second(second).ok());
        let labels = labels(&serde_json::from_str(&data).unwrap_or_default());
        if !lapsed(renewed, diocese, alive.time)
            || refusal(factory, me, &labels, alive.time).is_some()
        {
            continue;
        }
        let claim = json!({ "key": key, "runner": me, "request": request, "from": from });
        let id = format!("takeover/{key}/{me}/{}", alive.id);
        send(
            tx,
            &stamped(CLAIMED, claim, &id).subject(key).time(alive.time),
        )?;
    }
    Ok(())
}

/// Releases each pick of a shared pool whose picker's lease ended before this runner's `alive`
/// while no claim of its key reached the log, unless a task holds the key. Every runner sends the
/// release under one id, so the log keeps one.
fn release_picks(
    tx: &Transaction,
    me: &str,
    factory: &Factory,
    alive: &Message,
) -> rusqlite::Result<()> {
    let diocese = diocese(tx)?;
    for (pick, key, from, at) in crate::keep_busy::unlanded(tx, factory, me)? {
        // The pick itself shows its runner alive when it sent it.
        let picked = Timestamp::from_second(at).ok();
        let renewed = lease(tx, &from)?.max(picked);
        if !lapsed(renewed, diocese, alive.time)
            || owner(tx, &key)?.is_some_and(|owner| owner.hold != Hold::Ended)
        {
            continue;
        }
        let release = json!({ "pick": pick, "key": key, "from": from, "runner": me });
        send(
            tx,
            &stamped(POOL_RELEASED, release, &format!("pool-release/{pick}"))
                .subject(key)
                .time(alive.time),
        )?;
    }
    Ok(())
}

fn renew(tx: &Transaction, runner: &str, time: Timestamp) -> rusqlite::Result<()> {
    tx.execute(
        "INSERT INTO leases (runner, alive) VALUES (?1, ?2)
         ON CONFLICT (runner) DO UPDATE SET alive = max(alive, excluded.alive)",
        // Rounded up, so a lease stored in whole seconds never ends before its full length.
        params![
            runner,
            time.as_second() + i64::from(time.subsec_nanosecond() > 0)
        ],
    )?;
    Ok(())
}

/// Notes a diocese heartbeat at `time`: one after a pause longer than `GAP` starts the log's uptime.
/// The first one ever read changes no lease, so runners that started reading at different times agree.
fn beat(
    tx: &Transaction,
    time: Timestamp,
    pushes: bool,
    notes: bool,
    jams: bool,
) -> rusqlite::Result<()> {
    tx.execute(
        "INSERT INTO diocese (id, last, back) VALUES (1, ?1, 0)
         ON CONFLICT (id) DO UPDATE SET
           back = CASE WHEN excluded.last - last > ?2 THEN excluded.last ELSE back END,
           last = max(last, excluded.last),
           silent = NULL",
        params![time.as_second(), GAP.as_secs()],
    )?;
    if pushes {
        tx.execute(
            "INSERT INTO diocese_pushes (id, last) VALUES (1, ?1)
             ON CONFLICT (id) DO UPDATE SET last = max(last, excluded.last)",
            [time.as_second()],
        )?;
    }
    if pushes && notes {
        tx.execute(
            "INSERT INTO diocese_notes (id, last) VALUES (1, ?1)
             ON CONFLICT (id) DO UPDATE SET last = max(last, excluded.last)",
            [time.as_second()],
        )?;
    }
    if pushes && jams {
        tx.execute(
            "INSERT INTO diocese_jams (id, last) VALUES (1, ?1)
             ON CONFLICT (id) DO UPDATE SET last = max(last, excluded.last)",
            [time.as_second()],
        )?;
    }
    Ok(())
}

/// Notes a runner's alive message at `time` that the log took while the diocese was silent: from
/// the first, the log is up without it, and the diocese counts as gone `GONE` later.
fn silence(tx: &Transaction, time: Timestamp) -> rusqlite::Result<()> {
    tx.execute(
        "UPDATE diocese SET silent = ?1 WHERE silent IS NULL AND ?1 - last > ?2",
        params![time.as_second(), GAP.as_secs()],
    )?;
    Ok(())
}

/// The diocese's heartbeats as read from the log so far, if any.
fn diocese(db: &Connection) -> rusqlite::Result<Option<Diocese>> {
    let row = db
        .query_row("SELECT last, back, silent FROM diocese", [], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, Option<i64>>(2)?,
            ))
        })
        .optional()?;
    Ok(row.and_then(|(last, back, silent)| {
        Some(Diocese {
            last: Timestamp::from_second(last).ok()?,
            back: Timestamp::from_second(back).ok()?,
            silent: silent.and_then(|silent| Timestamp::from_second(silent).ok()),
        })
    }))
}

/// Publishes the diocese's heartbeat once a minute. A failed one is not retried: it leaves the gap
/// that tells the runners the log was down. `pushes` tells them the diocese sends the notifications
/// of asks, of notes and of jams, which it mirrors.
pub(crate) fn heartbeat(
    log: &dyn Log,
    me: &str,
    now: Timestamp,
    pushes: bool,
    said: &mut Option<i64>,
) {
    let minute = now.as_second().div_euclid(60);
    if *said == Some(minute) {
        return;
    }
    *said = Some(minute);
    let name = format!("diocese/{me}/{minute}");
    let beat = stamped(
        DIOCESE_ALIVE,
        json!({ "diocese": me, "pushes": pushes, "pushes_notes": pushes, "pushes_jams": pushes }),
        &name,
    )
    .subject(me);
    if let Err(error) = log.publish(OUTPUT, &beat.time(now)) {
        eprintln!("priory: the diocese heartbeat did not reach the log: {error}");
    }
}

fn lease(tx: &Transaction, runner: &str) -> rusqlite::Result<Option<Timestamp>> {
    Ok(tx
        .query_row(
            "SELECT alive FROM leases WHERE runner = ?1",
            [runner],
            |row| row.get::<_, i64>(0),
        )
        .optional()?
        .and_then(|second| Timestamp::from_second(second).ok()))
}

struct Owned {
    runner: String,
    hold: Hold,
    /// Where in the log the claim that made it the owner sits.
    won: Option<i64>,
}

fn owner(tx: &Transaction, key: &str) -> rusqlite::Result<Option<Owned>> {
    tx.query_row(
        "SELECT runner, hold, won FROM claims WHERE key = ?1",
        [key],
        |row| {
            Ok(Owned {
                runner: row.get(0)?,
                hold: Hold::parse(&row.get::<_, String>(1)?),
                won: row.get(2)?,
            })
        },
    )
    .optional()
}

/// A message of `kind` whose id derives from `name`, so a runner that sends it again adds nothing.
pub(crate) fn stamped(kind: &str, data: serde_json::Value, name: &str) -> Message {
    let time = intake::now().unwrap_or_else(|_| Timestamp::now());
    Message::new(kind, data)
        .id(Uuid::new_v5(&IDS, name.as_bytes()))
        .time(time)
}

/// Queues `message` for the log, in the transaction of the change it follows.
pub(crate) fn send(tx: &Connection, message: &Message) -> rusqlite::Result<()> {
    tx.execute(
        "INSERT INTO sends (message) VALUES (?1)",
        [serde_json::to_string(message).expect("a message serializes")],
    )?;
    Ok(())
}

/// Queues this runner's alive message once a minute, and a held message for each task of its own
/// whose hold changed since it last said it. `said` is the minute of the last alive message: the
/// lease itself changes only as the log is read, so every runner judges it alike.
pub(crate) fn tick(
    db: &mut Connection,
    me: &str,
    factory: &Factory,
    now: Timestamp,
    said: &mut Option<i64>,
) -> rusqlite::Result<()> {
    adopt(db, me)?;
    let tx = db.transaction()?;
    settled::backfill(&tx, me)?;
    costs::backfill(&tx, me)?;
    posts::runs(&tx, me)?;
    posts::merges(&tx, me)?;
    let minute = now.as_second().div_euclid(60);
    if *said != Some(minute) {
        let alive = stamped(
            ALIVE,
            json!({ "runner": me, "jam": crate::jam::open(&tx)? }),
            &format!("alive/{me}/{minute}"),
        );
        send(&tx, &alive.subject(me).time(now))?;
    }
    let changed = tx
        .prepare(
            "SELECT claims.key, tasks.state,
               EXISTS (SELECT 1 FROM runs WHERE runs.task = tasks.id), claims.published,
               tasks.generation, claims.published_generation, tasks.id, claims.hold,
               claims.generation IS claims.published_generation, said.published,
               tasks.step, tasks.changed, told.state, told.step,
               tasks.changed >= strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-7 days')
             FROM claims JOIN tasks ON tasks.id =
               (SELECT max(id) FROM tasks WHERE tasks.key = claims.key)
               LEFT JOIN claim_holds AS said ON said.key = claims.key
               LEFT JOIN held_states AS told ON told.key = claims.key AND told.runner = ?1
             WHERE claims.runner = ?1",
        )?
        .query_map([me], |row| {
            let state = row.get::<_, String>(1)?;
            Ok((
                row.get::<_, String>(0)?,
                hold(&state, row.get(2)?),
                row.get::<_, Option<String>>(3)?,
                row.get::<_, i64>(4)?,
                row.get::<_, Option<i64>>(5)?,
                row.get::<_, i64>(6)?,
                row.get::<_, String>(7)?,
                row.get::<_, bool>(8)?,
                row.get::<_, Option<String>>(9)?,
                Said {
                    state,
                    step: row.get(10)?,
                    changed: row.get(11)?,
                    said_state: row.get(12)?,
                    said_step: row.get(13)?,
                    recent: row.get::<_, Option<bool>>(14)?.unwrap_or(false),
                },
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (
        key,
        hold,
        published,
        generation,
        said_generation,
        task,
        logged,
        current,
        said_spec,
        said,
    ) in changed
    {
        // Nothing may follow a `waiting` that gives a kept key back before it is read.
        if logged == "kept" && published.as_deref() == Some("waiting") {
            continue;
        }
        // A task reserved to start stays kept until it starts, unless a filter holds it now. Only a
        // `kept` read back is taken back: an older one still on its way would follow the `waiting`.
        let hold = match (published.as_deref(), hold) {
            (Some("kept"), Hold::Waiting)
                if logged != "kept"
                    || !current
                    || crate::state::filtered(&tx, factory, Some(me), task)?.is_none() =>
            {
                Hold::Kept
            }
            _ => hold,
        };
        // An ended task has no hold to carry, and a claim from before held specs needs none.
        let spec = match hold {
            Hold::Ended => None,
            _ => Some(crate::hold::spec(&tx, task)?.unwrap_or(Value::Null)),
        };
        if published.as_deref() == Some(hold.as_str())
            && said_generation == Some(generation)
            && spec
                .as_ref()
                .is_none_or(|spec| said_spec.as_deref() == Some(spec.to_string().as_str()))
            && said.unchanged(hold)
        {
            continue;
        }
        let spec = spec.unwrap_or(Value::Null);
        let mut held = json!({
            "key": key, "runner": me, "hold": hold.as_str(), "generation": generation, "spec": spec,
            "state": said.state, "step": said.step, "changed": said.changed,
        });
        if hold == Hold::Ended {
            let (outcome, by) = crate::subjects::ended(&tx, task)?;
            held["outcome"] = json!(outcome);
            held["by"] = json!(by);
        }
        send(&tx, &Message::new(HELD, held).subject(&key).time(now))?;
        tx.execute(
            "UPDATE claims SET published = ?2, published_generation = ?3 WHERE key = ?1",
            params![key, hold.as_str(), generation],
        )?;
        tx.execute(
            "INSERT INTO claim_holds (key, published) VALUES (?1, ?2)
             ON CONFLICT (key) DO UPDATE SET published = excluded.published",
            params![key, spec.to_string()],
        )?;
        tx.execute(
            "INSERT INTO held_states (key, runner, state, step) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT (key) DO UPDATE SET runner = excluded.runner, state = excluded.state,
               step = excluded.step",
            params![key, me, said.state, said.step],
        )?;
    }
    // A post follows the holds, so a runner that reads a post already holds the hold it reflects.
    stories::tasks(&tx, me, now)?;
    reports::post(&tx, me, factory)?;
    abbots::post(&tx, me, factory, now, said.is_none())?;
    post(&tx, me, now)?;
    tx.commit()?;
    *said = Some(minute);
    Ok(())
}

/// Why a task of this runner waits to start: the log has not given back its claim or its `kept`.
pub(crate) const CLAIMING: &str = "waits for its claim to reach the log";

/// Whether this runner may start the first run of `task` now, or `None` while no claim of its key
/// is on the log yet, as for a task it adopts. A task the log still holds as `waiting` or `ended`
/// could be taken, so its runner first says it keeps it and starts it only once it read that back:
/// a takeover or claim published before then wins, and drops the task here.
pub(crate) fn cleared(db: &mut Connection, me: &str, task: i64) -> rusqlite::Result<Option<bool>> {
    let tx = db.transaction()?;
    if lead(&tx, task)? {
        return Ok(Some(true));
    }
    let claim = tx
        .query_row(
            "SELECT claims.key, claims.hold, claims.published, tasks.generation FROM claims
             JOIN tasks ON tasks.key = claims.key WHERE tasks.id = ?1 AND claims.runner = ?2",
            params![task, me],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, i64>(3)?,
                ))
            },
        )
        .optional()?;
    let Some((key, hold, published, generation)) = claim else {
        crate::state::set_reason(&tx, task, CLAIMING)?;
        tx.commit()?;
        return Ok(None);
    };
    // A task the log holds as ended was reopened here: another runner may claim its key until
    // the log says this one keeps it again.
    // A `waiting` on its way gives the key back: it is read before this runner asks to keep it again.
    if hold == "kept" && published.as_deref() == Some("waiting") {
        tx.commit()?;
        return Ok(Some(false));
    }
    if hold == "kept" {
        tx.execute(
            "UPDATE tasks SET reason = NULL WHERE id = ?1 AND reason = ?2",
            params![task, CLAIMING],
        )?;
        tx.commit()?;
        return Ok(Some(true));
    }
    crate::state::set_reason(&tx, task, CLAIMING)?;
    if published.as_deref() != Some("kept") {
        let held = json!({ "key": key, "runner": me, "hold": "kept", "generation": generation });
        let now = intake::now().unwrap_or_else(|_| Timestamp::now());
        send(&tx, &Message::new(HELD, held).subject(&key).time(now))?;
        tx.execute(
            "UPDATE claims SET published = 'kept', published_generation = ?2 WHERE key = ?1",
            params![key, generation],
        )?;
    }
    tx.commit()?;
    Ok(Some(false))
}

/// Whether `task` is a lead task. Its source event and the ask it answers exist only on this
/// runner, so it never goes on the log and never moves.
fn lead(tx: &Transaction, task: i64) -> rusqlite::Result<bool> {
    tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM tasks WHERE id = ?1 AND trigger IN (?2, 'priory/consult'))",
        params![task, crate::tools::LEAD_TRIGGER],
        |row| row.get(0),
    )
}

/// Claims the keys of this runner's active tasks that no runner holds yet, such as the tasks of a
/// factory that had one runner before or one it reopened, so that another runner does not claim
/// them too. Until the claim is read back, admission skips the task. A key whose last task ended
/// before the factory had runners is claimed once as ended, so no runner that reads its request
/// later runs it again.
fn adopt(db: &mut Connection, me: &str) -> rusqlite::Result<()> {
    let tx = db.transaction()?;
    let unclaimed = tx
        .prepare(UNCLAIMED)?
        .query_map(params![me, crate::tools::LEAD_TRIGGER], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, bool>(3)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (key, request, generation, ended) in unclaimed {
        let mut claim = json!({ "key": key, "runner": me, "request": request });
        if ended {
            claim["ended"] = json!(true);
        }
        // A reopened task claims afresh: its first claim's id is on the log already. So does a
        // task whose key a Linear team move changed.
        let id = format!("adopt/{request}/{me}/{generation}/{key}");
        send(&tx, &stamped(CLAIMED, claim, &id).subject(key))?;
    }
    tx.commit()
}

/// Publishes the queued messages, oldest first, but only the newest alive message and the newest
/// want: a lease runs from the last alive message, so a runner back from a long cut sends one
/// instead of one per minute away. A want older than its life says nothing of the room now, so it
/// goes nowhere. One published twice after a crash adds nothing, since the log keeps the first
/// message of each id.
pub(crate) fn flush(db: &Connection, log: &dyn Log) -> Result<(), Error> {
    let queued = db
        .prepare("SELECT id, message FROM sends ORDER BY id")?
        .query_map([], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let queued = queued
        .into_iter()
        .map(|(id, message)| Ok((id, serde_json::from_str::<Message>(&message)?)))
        .collect::<Result<Vec<_>, Error>>()?;
    let now = intake::now().unwrap_or_else(|_| Timestamp::now());
    let newest = |kind: &str| {
        queued
            .iter()
            .rev()
            .find(|(_, message)| message.kind == kind)
            .map(|(id, _)| *id)
    };
    let fresh_want = newest(WANTED).filter(|id| {
        queued.iter().any(|(at, message)| {
            // A want dated ahead of now comes from a clock that stepped back, and says nothing.
            let age = now.duration_since(message.time);
            at == id && age >= SignedDuration::ZERO && age < wants::LIFE
        })
    });
    crate::state::delete_any(
        db,
        "sends WHERE id < ?1 AND json_extract(message, '$.type') = ?2",
        params![newest(ALIVE), ALIVE],
    )?;
    crate::state::delete_any(
        db,
        "sends WHERE id IS NOT ?1 AND json_extract(message, '$.type') = ?2",
        params![fresh_want, WANTED],
    )?;
    let kept = [newest(ALIVE), fresh_want];
    for (id, message) in queued {
        if [ALIVE, WANTED].contains(&message.kind.as_str()) && !kept.contains(&Some(id)) {
            continue;
        }
        log.publish(OUTPUT, &message)?;
        db.execute("DELETE FROM sends WHERE id = ?1", [id])?;
    }
    Ok(())
}

/// How long the inbox keeps a heartbeat, as dedup for a log read again: liveness reads the
/// `leases` and `diocese` tables.
const BEATS_KEPT: SignedDuration = SignedDuration::from_hours(24);

/// The inbox rows `prune` may delete: none that a foreign key references.
const UNREFERENCED: &str = "NOT EXISTS (SELECT 1 FROM results WHERE results.inbox = inbox.seq)
           AND NOT EXISTS (SELECT 1 FROM actions WHERE actions.inbox = inbox.seq)
           AND NOT EXISTS (SELECT 1 FROM waits WHERE waits.inbox = inbox.seq)
           AND NOT EXISTS (
             SELECT 1 FROM subscription_deliveries WHERE subscription_deliveries.seq = inbox.seq)";

/// Deletes the noted alive and diocese heartbeats older than `BEATS_KEPT` before the newest one
/// the tables hold, so every machine deletes the same rows, and the task posts an older release
/// noted. Keeps a row that a foreign key references. Returns how many it deleted.
pub(crate) fn prune(db: &Connection) -> rusqlite::Result<usize> {
    let [beats, posts] = pruning();
    Ok(db.execute(&beats, [BEATS_KEPT.as_secs()])? + db.execute(&posts, [])?)
}

/// The DELETEs of `prune`: heartbeats, then task posts and the wants an older build recorded as
/// ignored, which no reader reads back. The types are literals, so the partial indexes
/// `inbox_beats` and `inbox_posts` of schema 226 match.
fn pruning() -> [String; 2] {
    [
        format!(
            "DELETE FROM inbox WHERE type IN ('{ALIVE}', '{DIOCESE_ALIVE}') AND outcome = 'noted'
           AND julianday(time) < julianday(
             max(coalesce((SELECT max(alive) FROM leases), 0), coalesce((SELECT last FROM diocese), 0))
               - ?1, 'unixepoch')
           AND {UNREFERENCED}"
        ),
        format!("DELETE FROM inbox WHERE type IN ('{TASK_POSTED}', '{WANTED}') AND {UNREFERENCED}"),
    ]
}

/// Another runner's ask `ask` as this runner's mirror holds it, listed as `asks` lists it.
pub fn mirrored(db: &Connection, runner: &str, ask: i64) -> rusqlite::Result<Option<Value>> {
    let found = db
        .query_row(
            "SELECT data FROM remote_asks WHERE runner = ?1 AND ask = ?2",
            params![runner, ask],
            |row| row.get::<_, String>(0),
        )
        .optional()?;
    let Some(data) = found else {
        return Ok(None);
    };
    let Ok(listed) = serde_json::from_str::<Value>(&data) else {
        return Ok(None);
    };
    Ok(Some(remote_row(db, runner, ask, listed)?))
}

/// Why the mirror refuses a write at `revision` to `ask`, as a local ask refuses it: closed, or
/// at another revision. Only the owner's check decides; this one catches most stale answers early.
pub fn stale(ask: &Value, revision: i64, answers: bool) -> Option<String> {
    let id = ask["id"].as_str().unwrap_or_default();
    match ask["state"].as_str() {
        Some("open") if ask["revision"] == revision => None,
        // A person's answer replaces autopilot's until the agent gets it, which its runner knows.
        Some("answered")
            if answers
                && ask["revision"] == revision
                && ask["answered_by"] == crate::tools::AUTOPILOT =>
        {
            None
        }
        Some("open") => Some(format!(
            "ask {id} is at revision {}, not {revision}",
            ask["revision"]
        )),
        Some(state) => Some(format!("ask {id} is {state}")),
        None => Some(format!("ask {id} has no state")),
    }
}

/// Publishes a person's answer to ask `answer.ask` of runner `runner`, which applies it when it
/// reads it. Returns the submission id that runner's `priory.ask.applied` names.
pub fn answer(
    factory: &Factory,
    runner: &str,
    answer: &crate::tools::Answer,
) -> Result<String, String> {
    known(factory, runner)?;
    let data = serde_json::to_value(answer).map_err(|error| error.to_string())?;
    submit(factory.log(), ANSWERED, runner, answer.ask, data, None).map_err(|why| why.said("ask"))
}

/// Publishes a person's dismiss of ask `ask` of runner `runner`, read at `revision`.
pub fn dismiss(factory: &Factory, runner: &str, ask: i64, revision: i64) -> Result<String, String> {
    known(factory, runner)?;
    let data = json!({ "ask": ask, "revision": revision });
    submit(factory.log(), DISMISSED, runner, ask, data, None).map_err(|why| why.said("ask"))
}

/// Refuses a runner the factory has no runner file for.
pub fn known(factory: &Factory, runner: &str) -> Result<(), String> {
    if factory.runners.contains_key(runner) {
        return Ok(());
    }
    Err(format!("runner {runner} has no runner file in runners/"))
}

/// Publishes a write to another runner's ask, with its own message id as its submission.
pub fn submit(
    log: &EventLog,
    kind: &str,
    runner: &str,
    ask: i64,
    data: Value,
    call: Option<uuid::Uuid>,
) -> Result<String, Unsent> {
    send_to(log, kind, runner, &format!("{runner}:{ask}"), data, call)
}

/// The id of the message that sends `data` for `call`: a resend of the same write has the same id,
/// which the log holds once.
pub(crate) fn called(call: uuid::Uuid, kind: &str, subject: &str, data: &Value) -> uuid::Uuid {
    uuid::Uuid::new_v5(&call, format!("{kind} {subject} {data}").as_bytes())
}

/// Publishes a write for runner `runner` about `subject`, with its own message id as its
/// submission.
pub(crate) fn send_to(
    log: &EventLog,
    kind: &str,
    runner: &str,
    subject: &str,
    mut data: Value,
    call: Option<uuid::Uuid>,
) -> Result<String, Unsent> {
    // A machine with no state file of its own runs no daemon to say whether it reaches the log.
    if let Ok(db) = crate::state::read_only() {
        crate::link::refuse_while_unreachable(&db).map_err(Unsent::Nothing)?;
    }
    let mut message = Message::new(kind, json!({})).subject(subject);
    if let Some(call) = call {
        message.id = called(call, kind, subject, &data);
    }
    data["runner"] = json!(runner);
    data["submission"] = json!(message.id.to_string());
    message.data = data;
    publish(log, &message)?;
    Ok(message.id.to_string())
}

/// Records which runner this state file belongs to, or that the factory has one runner only.
pub(crate) fn name(db: &Connection, me: Option<&str>, viewing: bool) -> rusqlite::Result<()> {
    match viewing {
        true => db.execute("INSERT OR IGNORE INTO view_only (id) VALUES (1)", [])?,
        false => db.execute("DELETE FROM view_only", [])?,
    };
    match me {
        Some(me) => db.execute(
            "INSERT INTO runner (id, name) VALUES (1, ?1)
             ON CONFLICT (id) DO UPDATE SET name = excluded.name WHERE name IS NOT excluded.name",
            [me],
        )?,
        None => db.execute("DELETE FROM runner", [])?,
    };
    Ok(())
}

/// On a view-only machine's start: applies the settles and runbook messages its older build
/// ignored, and sends nothing.
pub(crate) fn replay_ignored(
    db: &mut Connection,
    viewer: &str,
    factory: &Factory,
) -> rusqlite::Result<()> {
    let tx = db.transaction()?;
    settled::replay(&tx, viewer)?;
    reports::replay(&tx, None, factory)?;
    abbots::replay(&tx, None, factory)?;
    crate::runbook::fold::replay_in(&tx, factory)?;
    tx.commit()
}

/// The runner this state file belongs to, in a factory of several.
pub fn me(db: &Connection) -> rusqlite::Result<Option<String>> {
    db.query_row("SELECT name FROM runner WHERE id = 1", [], |row| row.get(0))
        .optional()
}

/// A mirrored ask as the listings show it: `<runner>:<ask>` as its id, its runner, when that
/// runner was last seen alive, and the writes sent to it from any machine with their outcome.
/// Its `task` stays the task's id on its own runner.
fn remote_row(
    db: &Connection,
    runner: &str,
    ask: i64,
    mut listed: Value,
) -> rusqlite::Result<Value> {
    listed["id"] = json!(format!("{runner}:{ask}"));
    listed["runner"] = json!(runner);
    listed["last_seen"] = json!(last_seen(db, runner)?);
    listed["submissions"] = crate::listing::rows(
        db,
        "SELECT submission, verb, revision, text, sent, outcome, why, applied
         FROM remote_submissions WHERE runner = ?1 AND ask = ?2 ORDER BY sent, submission",
        params![runner, ask],
    )?;
    listed["comment_submissions"] = crate::listing::rows(
        db,
        "SELECT submission, verb, revision, comment, file, first, last, body, sent, outcome, why,
                applied
         FROM remote_comment_submissions WHERE runner = ?1 AND ask = ?2
         ORDER BY sent, submission",
        params![runner, ask],
    )?;
    Ok(listed)
}

/// Every mirrored ask, open or closed since `since` when given, oldest first.
pub(crate) fn remote_rows(db: &Connection, since: Option<&str>) -> rusqlite::Result<Vec<Value>> {
    let mirrored = db
        .prepare("SELECT runner, ask, data FROM remote_asks ORDER BY runner, ask")?
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut rows = Vec::new();
    for (runner, ask, data) in mirrored {
        let Ok(listed) = serde_json::from_str::<Value>(&data) else {
            continue;
        };
        let closed = ["answered_at", "withdrawn_at", "since"]
            .into_iter()
            .find_map(|field| listed[field].as_str());
        let shown = listed["state"] == "open"
            || since.is_none_or(|since| closed.is_some_and(|closed| closed >= since));
        if shown {
            rows.push(remote_row(db, &runner, ask, listed)?);
        }
    }
    rows.sort_by(|a, b| a["since"].as_str().cmp(&b["since"].as_str()));
    Ok(rows)
}

/// In a factory of several runners, names this runner on each of `asks` and adds the asks other
/// runners posted, open or closed since `since`.
pub(crate) fn with_remote_asks(
    db: &Connection,
    asks: &mut Value,
    since: Option<&str>,
) -> rusqlite::Result<()> {
    let (Some(me), Some(list)) = (me(db)?, asks.as_array_mut()) else {
        return Ok(());
    };
    for ask in list.iter_mut() {
        ask["runner"] = json!(me);
    }
    list.extend(remote_rows(db, since)?);
    Ok(())
}

/// When runner `runner` was last alive, from its last alive or held message. A claim renews no
/// lease, so it does not count.
pub(crate) fn last_seen(db: &Connection, runner: &str) -> rusqlite::Result<Option<String>> {
    Ok(db
        .query_row(
            "SELECT alive FROM leases WHERE runner = ?1",
            [runner],
            |row| row.get::<_, i64>(0),
        )
        .optional()?
        .and_then(|second| Timestamp::from_second(second).ok())
        .map(|at| at.to_string()))
}

/// When runner `runner` was last seen, if its lease is over now: a write sent to it waits until it
/// reads the log again.
pub fn away(db: &Connection, runner: &str) -> Result<Option<String>, String> {
    let alive = db
        .query_row(
            "SELECT alive FROM leases WHERE runner = ?1",
            [runner],
            |row| row.get::<_, i64>(0),
        )
        .optional()
        .map_err(|error| error.to_string())?
        .and_then(|second| Timestamp::from_second(second).ok());
    let diocese = diocese(db).map_err(|error| error.to_string())?;
    if !lapsed(alive, diocese, intake::now()?) {
        return Ok(None);
    }
    Ok(Some(
        alive.map_or_else(|| "never".to_owned(), |at| at.to_string()),
    ))
}

/// Whether runner `runner` is gone at `now`: retired from the factory, or lost, its lease over as
/// `away` judges it.
pub(crate) fn gone(
    db: &Connection,
    factory: &Factory,
    runner: &str,
    now: Timestamp,
) -> rusqlite::Result<bool> {
    Ok(!factory.runners.contains_key(runner) || lost(db, runner, now)?)
}

/// Whether runner `runner`'s lease is over at `now`, as `away` judges it.
pub(crate) fn lost(db: &Connection, runner: &str, now: Timestamp) -> rusqlite::Result<bool> {
    let alive = db
        .query_row(
            "SELECT alive FROM leases WHERE runner = ?1",
            [runner],
            |row| row.get::<_, i64>(0),
        )
        .optional()?
        .and_then(|second| Timestamp::from_second(second).ok());
    Ok(lapsed(alive, diocese(db)?, now))
}

/// What runner `runner` made of the action sent as `submission`, once this machine read it:
/// `Ok(())` when it applied it, else its reason.
pub fn act_outcome(
    db: &Connection,
    runner: &str,
    submission: &str,
) -> rusqlite::Result<Option<Result<(), String>>> {
    Ok(db
        .query_row(
            "SELECT outcome, why FROM remote_task_submissions
             WHERE submission = ?1 AND runner = ?2 AND outcome IS NOT NULL",
            params![submission, runner],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?)),
        )
        .optional()?
        .map(|(outcome, why)| match outcome.as_str() {
            "applied" => Ok(()),
            _ => Err(why.unwrap_or(outcome)),
        }))
}

/// The title of the task request in the inbox row `request`, as a local task's: its TL;DR, else
/// its source event's title, else that event's first line of text with no heading mark, cut to
/// 120 characters, else null.
fn request_title(request: &str) -> String {
    format!(
        "coalesce(nullif(json_extract({request}.data, '$.tldr'), ''),
           (SELECT nullif(substr(coalesce(nullif(json_extract(source.data, '$.title'), ''),
               {line}), 1, 120), '')
            FROM (SELECT data, coalesce(json_extract(data, '$.text'), json_extract(data, '$.body'),
                    json_extract(data, '$.description'), json_extract(data, '$.prompt'), '') AS text
                  FROM inbox AS event WHERE event.id = json_extract({request}.data, '$.source'))
              AS source))",
        line = crate::listing::first_line!("source.text")
    )
}

/// In a factory of several runners, names this runner and each task's hold on `tasks`, and adds
/// each task another runner holds, from its claim: its key, runner, hold, generation, the state and
/// step its held message said, and the request's workflow, band, lane and TL;DR. Their owner keeps
/// their runs, so `id` is null, and `state` is null from a build that sends none. A task that ended
/// shows when its runner said so and it ended since `since`, or with no `since`.
/// Every row lists the actions sent to it from any machine, with what became of each.
/// Task `key` of `runner` as its page shows it: its newest post, else its claim alone, with its
/// runner, hold, `last_seen` and submissions, the runs it posted, oldest first, and its asks named
/// `<runner>:<ask>`. This runner's own task is its detail. None when no post or claim names it.
pub fn remote_task(db: &Connection, runner: &str, key: &str) -> rusqlite::Result<Option<Value>> {
    if me(db)?.as_deref() == Some(runner) {
        let id = db.query_row("SELECT max(id) FROM tasks WHERE key = ?1", [key], |row| {
            row.get::<_, Option<i64>>(0)
        })?;
        return id.map_or(Ok(None), |id| crate::listing::task(db, id));
    }
    let mut listed = json!([]);
    with_remote_tasks(db, &mut listed, None)?;
    let claim = listed.as_array().and_then(|rows| {
        rows.iter()
            .find(|row| row["runner"] == runner && row["key"] == key && row["id"].is_null())
            .cloned()
    });
    let post = stories::posted(db, runner, key)?;
    let (mut task, claim) = match (post, claim) {
        (None, None) => return Ok(None),
        (Some(post), claim) => (post, claim.unwrap_or_else(|| json!({}))),
        (None, Some(claim)) => (claim.clone(), claim),
    };
    for field in [
        "runner",
        "hold",
        "last_seen",
        "generation",
        "submissions",
        "title",
        "conditions",
    ] {
        if !claim[field].is_null() {
            task[field] = claim[field].clone();
        }
    }
    // The post carries the owner's own words; the claim's are rebuilt from its hold.
    if task["reason"].is_null() || posted_before_claim(db, runner, key, &task["posted"])? {
        task["reason"] = claim["reason"].clone();
    }
    task["id"] = Value::Null;
    task["runner"] = json!(runner);
    let mut runs = posts::remote_runs(db, None, None)?
        .into_iter()
        .filter(|run| run["runner"] == runner && run["key"] == key)
        .map(|mut run| {
            run["id"] = run["run"].clone();
            run
        })
        .collect::<Vec<_>>();
    runs.reverse();
    task["runs"] = json!(runs);
    if let Some(asks) = task["asks"].as_array_mut() {
        for ask in asks {
            ask["id"] = json!(format!("{runner}:{}", ask["id"]));
            // Its task's number is the owner's: on this page the task has none.
            ask["task"] = Value::Null;
        }
    }
    Ok(Some(task))
}

/// Whether `posted`, the time of `runner`'s post of task `key`, is older than the claim that gave
/// `runner` the key.
fn posted_before_claim(
    db: &Connection,
    runner: &str,
    key: &str,
    posted: &Value,
) -> rusqlite::Result<bool> {
    db.query_row(
        "SELECT coalesce(julianday(?3) < julianday(claim.time), 0)
         FROM claims JOIN inbox AS claim ON claim.seq = claims.won
         WHERE claims.key = ?1 AND claims.runner = ?2",
        params![key, runner, posted.as_str()],
        |row| row.get(0),
    )
    .optional()
    .map(Option::unwrap_or_default)
}

pub(crate) fn with_remote_tasks(
    db: &Connection,
    tasks: &mut Value,
    since: Option<&str>,
) -> rusqlite::Result<()> {
    let (Some(me), Some(list)) = (me(db)?, tasks.as_array_mut()) else {
        return Ok(());
    };
    for task in list.iter_mut() {
        task["submissions"] = task_submissions(
            db,
            &me,
            task["key"].as_str().unwrap_or_default(),
            task["generation"].as_i64(),
        )?;
        let hold = db
            .query_row(
                // What the owner last published, before it reads it back from the log.
                "SELECT coalesce(published, hold) FROM claims WHERE key = ?1 AND runner = ?2",
                params![task["key"].as_str(), me],
                |row| row.get::<_, String>(0),
            )
            .optional()?;
        task["runner"] = json!(me);
        task["hold"] = json!(hold);
    }
    let mut remote = db
        .prepare(&format!(
            "SELECT claims.key, claims.runner, claims.hold, coalesce(said.changed, claim.time),
               json_extract(request.data, '$.workflow'), json_extract(request.data, '$.band'),
               json_extract(request.data, '$.lane'), {title},
               claims.generation, coalesce(json_extract(request.data, '$.labels'), '{{}}'),
               said.state, said.step, holds.spec
             FROM claims LEFT JOIN inbox AS claim ON claim.seq = claims.won
               LEFT JOIN inbox AS request ON request.id = claims.request
               LEFT JOIN held_states AS said ON said.key = claims.key
                 AND said.runner = claims.runner
               LEFT JOIN claim_holds AS holds ON holds.key = claims.key
                 AND holds.runner = claims.runner
             WHERE claims.runner != ?1 AND (claims.hold != 'ended' OR (said.state IS NOT NULL
               AND (?2 IS NULL OR julianday(said.changed) >= julianday(?2))))
             ORDER BY claim.seq, claims.key",
            title = request_title("request")
        ))?
        .query_map(params![&me, since], |row| {
            let mut task = json!({
                "id": null, "key": row.get::<_, String>(0)?, "runner": row.get::<_, String>(1)?,
                "hold": row.get::<_, String>(2)?, "since": row.get::<_, Option<String>>(3)?,
                "workflow": row.get::<_, Option<String>>(4)?,
                "band": row.get::<_, Option<String>>(5)?,
                "lane": row.get::<_, Option<String>>(6)?,
                "title": row.get::<_, Option<String>>(7)?,
                "generation": row.get::<_, Option<i64>>(8)?,
                "labels": serde_json::from_str::<Value>(&row.get::<_, String>(9)?)
                    .unwrap_or_default(),
                "state": row.get::<_, Option<String>>(10)?,
                "step": row.get::<_, Option<String>>(11)?,
            });
            crate::hold::remote::show(&mut task, row.get::<_, Option<String>>(12)?.as_deref());
            Ok((row.get::<_, String>(1)?, task))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (runner, task) in &mut remote {
        task["last_seen"] = json!(last_seen(db, runner)?);
        let key = task["key"].as_str().unwrap_or_default().to_owned();
        task["submissions"] = task_submissions(db, runner, &key, None)?;
    }
    list.extend(remote.into_iter().map(|(_, task)| task));
    list.extend(unaccepted_rows(db)?);
    Ok(())
}

/// The first request of each key that no runner's filters let it claim yet, as a task row with no
/// runner and the reason it waits.
fn unaccepted_rows(db: &Connection) -> rusqlite::Result<Vec<Value>> {
    db.prepare(&format!(
        "SELECT subject, time, reason, json_extract(data, '$.workflow'), json_extract(data, '$.band'),
           json_extract(data, '$.lane'), {title}, coalesce(json_extract(data, '$.labels'), '{{}}')
         FROM inbox WHERE {WAITING} ORDER BY +seq",
        title = request_title("inbox")
    ))?
    .query_map([], |row| {
        Ok(json!({
            "id": null, "key": row.get::<_, String>(0)?, "runner": null, "hold": null,
            "since": row.get::<_, String>(1)?, "reason": row.get::<_, Option<String>>(2)?,
            "workflow": row.get::<_, Option<String>>(3)?,
            "band": row.get::<_, Option<String>>(4)?,
            "lane": row.get::<_, Option<String>>(5)?,
            "title": row.get::<_, Option<String>>(6)?,
            "labels": serde_json::from_str::<Value>(&row.get::<_, String>(7)?).unwrap_or_default(),
            "generation": null, "state": null, "step": null, "submissions": [],
        }))
    })?
    .collect()
}

/// The desk's queue items of the requests no runner's filters let it claim yet.
pub(crate) fn unaccepted_desk_items(db: &Connection) -> rusqlite::Result<Vec<Value>> {
    Ok(unaccepted_rows(db)?
        .into_iter()
        .map(|row| {
            let band = row["band"].as_str().unwrap_or("-");
            let reason = row["reason"].as_str().unwrap_or_default();
            json!({
                "since": row["since"], "priority": "info", "kind": "queue", "id": row["key"], "task": null, "key": row["key"],
                "step": null, "lane": row["lane"], "what": format!("{band}: {reason}"),
                "generation": null, "snoozed_until": null, "snoozed_at": null, "back_early": null,
                "acknowledged_by": null, "acknowledged_at": null,
            })
        })
        .collect())
}

/// The actions sent to runner `runner`'s task of `key`, of `generation` when given, oldest first.
fn task_submissions(
    db: &Connection,
    runner: &str,
    key: &str,
    generation: Option<i64>,
) -> rusqlite::Result<Value> {
    crate::listing::rows(
        db,
        "SELECT submission, act, generation, text, step, sent, outcome, why, applied
         FROM remote_task_submissions WHERE runner = ?1 AND key = ?2
           AND (?3 IS NULL OR generation = ?3)
         ORDER BY sent, submission",
        params![runner, key, generation],
    )
}

/// Why this runner's copy of the claims refuses an action on runner `runner`'s task of `key` at
/// `generation`, or the generation to send when the person named none. Only the owner's check
/// decides; this one catches most stale actions while the person still sees the task.
pub fn task_generation(
    db: &Connection,
    runner: &str,
    key: &str,
    generation: Option<i64>,
) -> rusqlite::Result<Result<i64, Refused>> {
    let claim = db
        .query_row(
            "SELECT runner, generation FROM claims WHERE key = ?1",
            [key],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, Option<i64>>(1)?)),
        )
        .optional()?;
    let Some((owner, known)) = claim else {
        return Ok(Err(Refused::Unknown(format!("no runner holds {key}"))));
    };
    if owner != runner {
        return Ok(Err(Refused::Stale(format!(
            "runner {owner} holds {key}, not {runner}"
        ))));
    }
    Ok(match (generation, known) {
        (Some(sent), Some(known)) if sent != known => Err(Refused::Stale(format!(
            "task {runner}:{key} is at generation {known}, not {sent}"
        ))),
        (Some(sent), _) => Ok(sent),
        (None, Some(known)) => Ok(known),
        (None, None) => Err(Refused::Unknown(format!(
            "runner {runner} has not said which generation task {key} is at: pass --generation N"
        ))),
    })
}

/// Why a write to another runner's task is refused before it is sent.
pub enum Refused {
    /// This runner knows no such task, or not enough of it.
    Unknown(String),
    /// This runner's copy shows the task held elsewhere or at another generation.
    Stale(String),
}

/// What a person sends to another runner's task.
pub struct TaskAct<'a> {
    pub act: &'a str,
    pub runner: &'a str,
    pub key: &'a str,
    pub generation: i64,
    pub text: Option<&'a str>,
    pub step: Option<&'a str>,
    /// `cli` or `serve`.
    pub by: &'a str,
}

/// Publishes a person's action on runner `act.runner`'s task of `act.key`, which that runner
/// applies when it reads it. Returns the submission id its `priory.task.applied` names.
pub fn act(log: &EventLog, act: &TaskAct) -> Result<String, Unsent> {
    let mut data = json!({
        "key": act.key, "generation": act.generation, "act": act.act, "by": act.by,
    });
    if let Some(text) = act.text {
        data["text"] = json!(text);
    }
    if let Some(step) = act.step {
        data["step"] = json!(step);
    }
    send_to(
        log,
        ACTED,
        act.runner,
        &format!("{}:{}", act.runner, act.key),
        data,
        None,
    )
}

/// The desk items of other runners' open asks, ranked as a local ask of the same kind would be.
pub(crate) fn remote_desk_items(db: &Connection) -> rusqlite::Result<Vec<Value>> {
    if me(db)?.is_none() {
        return Ok(Vec::new());
    }
    let mut items = Vec::new();
    for ask in remote_rows(db, None)? {
        if ask["state"] != "open" {
            continue;
        }
        let risk = ask["risk"].as_array().cloned().unwrap_or_default();
        let key = ask["key"].as_str();
        let order = if risk.contains(&json!("irreversible")) {
            "irreversible"
        } else if key.is_some_and(|key| key.contains(":review:")) {
            "review"
        } else if ask["kind"] == "step" {
            "plan"
        } else {
            "ask"
        };
        let routed = ask["routed_to"]
            .as_str()
            .map(|to| format!("routed to {to}: "))
            .unwrap_or_default();
        let left = ask["autopilot_left"]
            .as_str()
            .map(|why| format!("autopilot left this ({why}): "))
            .unwrap_or_default();
        let what = format!(
            "{left}{routed}{} {}",
            ask["question"].as_str().unwrap_or_default(),
            ask["options"]
        );
        let title = ask["title"].as_str().map(str::to_owned).unwrap_or_else(|| {
            match (key, ask["step"].as_str()) {
                (Some(key), Some(step)) => format!("task {key} asks at {step}"),
                _ => format!("ask {}", ask["id"].as_str().unwrap_or_default()),
            }
        });
        items.push(json!({
            "since": ask["since"], "priority": "warning", "kind": "ask", "id": ask["id"], "task": null, "key": key,
            "step": ask["step"], "lane": ask["lane"], "what": what, "routed_to": ask["routed_to"],
            "autopilot_left": ask["autopilot_left"], "generation": null,
            "snoozed_until": null, "snoozed_at": null, "back_early": null, "title": title,
            "acknowledged_by": null, "acknowledged_at": null,
            "ask_order": order, "runner": ask["runner"], "last_seen": ask["last_seen"],
        }));
    }
    Ok(items)
}

/// Publishes a claim that gives the task of `key` to `runner`, from the runner that owns it. While
/// the owner's lease is live it may be cut off and still running the task, so only `force` gives it.
pub fn give(
    factory: &Factory,
    db: &Connection,
    key: &str,
    runner: &str,
    force: bool,
) -> Result<String, String> {
    if !factory.runners.contains_key(runner) {
        return Err(format!("runner {runner} has no runner file in runners/"));
    }
    crate::link::refuse_while_unreachable(db)?;
    let local = db
        .query_row(
            "SELECT trigger FROM tasks WHERE key = ?1 AND trigger IN (?2, ?3) LIMIT 1",
            params![key, crate::tools::LEAD_TRIGGER, crate::consult::TRIGGER],
            |row| row.get::<_, String>(0),
        )
        .optional()
        .map_err(|error| error.to_string())?;
    match local.as_deref() {
        Some(crate::tools::LEAD_TRIGGER) => {
            return Err(format!(
                "{key} is a lead task, which stays on the runner of the ask it answers"
            ));
        }
        Some(_) => {
            return Err(format!(
                "{key} is a consult task, which stays on the runner of the consult it answers"
            ));
        }
        None => {}
    }
    let owned = db
        .query_row(
            "SELECT runner, request, hold FROM claims WHERE key = ?1",
            [key],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            },
        )
        .optional()
        .map_err(|error| error.to_string())?;
    let Some((from, request, _)) = owned.filter(|(_, _, held)| held != "ended") else {
        return Err(format!("no runner holds {key}"));
    };
    if from == runner {
        return Err(format!("runner {runner} holds {key} already"));
    }
    let alive = db
        .query_row(
            "SELECT alive FROM leases WHERE runner = ?1",
            [&from],
            |row| row.get::<_, i64>(0),
        )
        .optional()
        .map_err(|error| error.to_string())?
        .and_then(|second| Timestamp::from_second(second).ok());
    let now = intake::now()?;
    let diocese = diocese(db).map_err(|error| error.to_string())?;
    if let Some(alive) = alive.filter(|alive| !force && !lapsed(Some(*alive), diocese, now)) {
        let diocese = diocese.filter(|diocese| diocese.counts(now));
        if let Some(diocese) = diocese.filter(|diocese| diocese.frozen(now)) {
            return Err(format!(
                "runner {from}'s lease is frozen: no diocese heartbeat since {}, so the log may have been down. Pass --force to give {key} now",
                diocese.last
            ));
        }
        let start = diocese.map_or(alive, |diocese| alive.max(diocese.back));
        return Err(format!(
            "runner {from}'s lease lasts until {}, and {from} may still run {key}: give it then, or pass --force",
            start + LEASE
        ));
    }
    let claim =
        json!({ "key": key, "runner": runner, "request": request, "from": from, "given": true });
    publish(factory.log(), &Message::new(CLAIMED, claim).subject(key))?;
    Ok(format!(
        "{key} given to runner {runner}: {runner} takes it and {from} drops it as each reads the log"
    ))
}

pub(crate) fn publish(log: &EventLog, message: &Message) -> Result<(), Unsent> {
    publish_all(log, std::slice::from_ref(message)).map_err(|(_, unsent)| unsent)
}

/// Publishes `messages` in order on one connection, or says how many it published before one failed.
pub(crate) fn publish_all(log: &EventLog, messages: &[Message]) -> Result<(), (usize, Unsent)> {
    let log =
        priory_intake::log::open(log).map_err(|error| (0, Unsent::Nothing(error.to_string())))?;
    log.declare(&intake::output())
        .map_err(|error| (0, Unsent::Nothing(error.to_string())))?;
    for (sent, message) in messages.iter().enumerate() {
        let mut message = message.clone();
        // An autopilot setting is ordered by when the person made it, not when the log took it.
        if message.kind != priory_intake::intake::AUTOPILOT_SET {
            message = message.time(intake::now().map_err(|why| (sent, Unsent::Nothing(why)))?);
        }
        // The publish may have reached the log before it failed, such as a commit whose answer the
        // connection lost.
        log.publish(OUTPUT, &message).map_err(|error| {
            if priory_intake::log::unreachable(&*error) {
                return (
                    sent,
                    Unsent::Unconfirmed(format!("{error}: try again when it is back")),
                );
            }
            (
                sent,
                Unsent::Unconfirmed(format!("publish on {OUTPUT}: {error}")),
            )
        })?;
    }
    Ok(())
}

/// Why a message for the log may not be on it.
#[derive(Debug)]
pub enum Unsent {
    /// It failed before the publish, so the log does not hold it.
    Nothing(String),
    /// The publish itself failed, after which the log may still hold it.
    Unconfirmed(String),
}

impl Unsent {
    /// What a person reads: a retry is safe after `Nothing`, and after `Unconfirmed` they first
    /// read `what` to see whether the log took it.
    pub fn said(self, what: &str) -> String {
        match self {
            Unsent::Nothing(why) => why,
            Unsent::Unconfirmed(why) => {
                format!("{why}. The log may hold it: read the {what} before you retry")
            }
        }
    }
}

impl From<Unsent> for String {
    fn from(unsent: Unsent) -> String {
        match unsent {
            Unsent::Nothing(why) | Unsent::Unconfirmed(why) => why,
        }
    }
}

/// What another runner may do with a task, as its owner last published it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Hold {
    /// Queued or ready, and no run of it ever started: it moves once its runner's lease ends.
    Waiting,
    /// Started or asleep: it stays with its owner until a person gives it away.
    Kept,
    /// Done, failed or dropped: a new request for its key claims it again.
    Ended,
}

impl Hold {
    fn as_str(self) -> &'static str {
        match self {
            Hold::Waiting => "waiting",
            Hold::Kept => "kept",
            Hold::Ended => "ended",
        }
    }

    fn parse(text: &str) -> Hold {
        match text {
            "waiting" => Hold::Waiting,
            "ended" => Hold::Ended,
            _ => Hold::Kept,
        }
    }
}

/// The hold of a task in `state`, which `started` a run or not.
pub(crate) fn hold(state: &str, started: bool) -> Hold {
    match state {
        "done" | "failed" | "dropped" => Hold::Ended,
        "queued" | "ready" if !started => Hold::Waiting,
        _ => Hold::Kept,
    }
}

/// A task's state and step now, and what its runner last said of them on the log.
struct Said {
    state: String,
    step: Option<String>,
    changed: Option<String>,
    said_state: Option<String>,
    said_step: Option<String>,
    /// Whether the task changed in the last 7 days.
    recent: bool,
}

impl Said {
    /// Whether the log already has the task's state and step. An ended task's step stays as it was
    /// said, and one that ended before held states is said again only when it ended this week.
    fn unchanged(&self, hold: Hold) -> bool {
        match hold {
            Hold::Ended => self
                .said_state
                .as_deref()
                .map_or(!self.recent, |said| said == self.state),
            _ => {
                self.said_state.as_deref() == Some(self.state.as_str())
                    && self.said_step == self.step
            }
        }
    }
}

/// A key's owner, as the log says at a claim's place in it.
pub(crate) struct Owner<'a> {
    pub(crate) runner: &'a str,
    pub(crate) hold: Hold,
    /// The owner's last alive message, if any.
    pub(crate) alive: Option<Timestamp>,
}

/// A claim of a key, read from the log.
pub(crate) struct Claim<'a> {
    /// The owner it takes the key from, for a takeover or a gift.
    pub(crate) from: Option<&'a str>,
    /// A person gave the key, so the hold and the lease do not matter.
    pub(crate) given: bool,
    /// No claim of its request won a key before, so it is not a late copy of one that did.
    pub(crate) fresh: bool,
    /// The diocese's heartbeats read before the claim.
    pub(crate) diocese: Option<Diocese>,
    pub(crate) time: Timestamp,
}

/// The diocese's heartbeats as a machine read them from the log.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Diocese {
    pub(crate) last: Timestamp,
    /// The first heartbeat after the latest gap: the log has been up since then.
    pub(crate) back: Timestamp,
    /// The first runner alive message read since the last heartbeat and more than `GAP` after it.
    pub(crate) silent: Option<Timestamp>,
}

impl Diocese {
    /// Whether the diocese still decides leases at `at`: not once silent for `GONE` while runners
    /// reached the log.
    fn counts(&self, at: Timestamp) -> bool {
        self.silent
            .is_none_or(|silent| at.duration_since(silent) < GONE)
    }

    /// Whether no lease runs at `at`, since the last heartbeat is more than `GAP` old.
    fn frozen(&self, at: Timestamp) -> bool {
        at.duration_since(self.last) > GAP
    }
}

/// Whether `claim` takes its key from `owner`.
pub(crate) fn wins(claim: &Claim, owner: Option<&Owner>) -> bool {
    let Some(from) = claim.from else {
        return claim.fresh && owner.is_none_or(|owner| owner.hold == Hold::Ended);
    };
    let Some(owner) = owner.filter(|owner| owner.runner == from) else {
        return false;
    };
    match owner.hold {
        Hold::Ended => false,
        _ if claim.given => true,
        Hold::Waiting => lapsed(owner.alive, claim.diocese, claim.time),
        Hold::Kept => false,
    }
}

/// Whether a lease last renewed at `alive` is over at `at`. With a diocese, the lease runs only
/// while its heartbeats go on, and starts again when they come back after a gap.
pub(crate) fn lapsed(alive: Option<Timestamp>, diocese: Option<Diocese>, at: Timestamp) -> bool {
    let Some(diocese) = diocese.filter(|diocese| diocese.counts(at)) else {
        return alive.is_none_or(|alive| at.duration_since(alive) >= LEASE);
    };
    !diocese.frozen(at)
        && alive.is_none_or(|alive| at.duration_since(alive.max(diocese.back)) >= LEASE)
}

/// `message` at the log's own time when the log gives one, so leases compare one clock rather than
/// each runner's. Only the runners' messages take it: routing reads the others' event times.
pub(crate) fn clocked(mut message: Message, logged: Option<Timestamp>) -> Message {
    if let Some(logged) = logged
        && [ALIVE, DIOCESE_ALIVE, CLAIMED, HELD, WANTED].contains(&message.kind.as_str())
    {
        message.time = logged;
    }
    message
}

#[cfg(test)]
mod tests {
    use super::*;
    use herdr_bus::{Output, Seq, Stored};
    use priory_intake::log::Delivery;
    use std::cell::RefCell;

    /// A log that only takes publishes, in order.
    #[derive(Default)]
    pub(super) struct Published(pub(super) RefCell<Vec<Message>>);

    impl Log for Published {
        fn declare(&self, _: &Output) -> priory_intake::log::Result<()> {
            Ok(())
        }
        fn publish(&self, _: &str, message: &Message) -> priory_intake::log::Result<Seq> {
            self.0.borrow_mut().push(message.clone());
            Ok(Seq(self.0.borrow().len() as i64))
        }
        fn message(&self, _: Seq) -> priory_intake::log::Result<Stored> {
            unimplemented!()
        }
        fn messages(
            &self,
            _: &str,
            _: Option<Seq>,
            _: usize,
        ) -> priory_intake::log::Result<Vec<Stored>> {
            unimplemented!()
        }
        fn read(&self, _: &str, _: &str, _: usize) -> priory_intake::log::Result<Vec<Delivery>> {
            unimplemented!()
        }
        fn ack(&self, _: &str, _: &Delivery) -> priory_intake::log::Result<()> {
            unimplemented!()
        }
        fn backlog(&self, _: &str) -> priory_intake::log::Result<Vec<(String, u64)>> {
            unimplemented!()
        }
    }

    #[test]
    fn a_request_is_accepted_now_later_or_never_by_the_runners_filters() {
        let dir = std::env::temp_dir().join(format!("priory-accepting-{}", Uuid::new_v4()));
        let runner = "platform = { os = \"linux\" }\n\n[[filters]]\nmatch = \"!project=oss\"\n\n\
            [[filters]]\nmatch = \"!tier=day\"\nwhen = { hours = \"08:00-18:00\", timezone = \"UTC\" }\n";
        for (path, text) in [
            ("factory.toml", "name = \"accepting\"\n"),
            ("runners/a.toml", runner),
            ("runners/b.toml", runner),
        ] {
            let file = dir.join(path);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text).unwrap();
        }
        let (factory, problems) = priory_factory::factory::load(&dir);
        assert!(problems.is_empty(), "{problems:?}");
        let noon: Timestamp = "2026-11-20T12:00:00Z".parse().unwrap();
        let labels = |pairs: &[(&str, &str)]| -> Vec<Labels> {
            vec![
                pairs
                    .iter()
                    .map(|(k, v)| (k.to_string(), v.to_string()))
                    .collect(),
            ]
        };

        assert_eq!(accepting(&factory, &labels(&[]), noon), Accepting::Now);
        assert_eq!(
            accepting(&factory, &labels(&[("tier", "day")]), noon),
            Accepting::Later("no runner accepts it until 18:00".to_owned())
        );
        assert_eq!(
            accepting(&factory, &labels(&[("project", "oss")]), noon),
            Accepting::Never
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_runner_back_from_a_cut_publishes_its_newest_alive_message_only_and_the_rest_in_order() {
        let mut db = crate::state::memory();
        let tx = db.transaction().unwrap();
        let alive = |minute: i64| {
            let alive = json!({ "runner": "a" });
            stamped(ALIVE, alive, &format!("alive/a/{minute}")).time(at(minute))
        };
        let claim = json!({ "key": "k", "runner": "a", "request": "r" });
        let held = json!({ "key": "k", "runner": "a", "hold": "kept" });
        for message in [
            alive(0),
            stamped(CLAIMED, claim, "claim/r/a"),
            alive(1),
            alive(2),
            Message::new(HELD, held),
            alive(3),
        ] {
            send(&tx, &message).unwrap();
        }
        tx.commit().unwrap();

        let log = Published::default();
        flush(&db, &log).unwrap();

        let published: Vec<_> = log
            .0
            .borrow()
            .iter()
            .map(|message| (message.kind.clone(), message.time))
            .collect();
        assert_eq!(published[0].0, CLAIMED);
        assert_eq!(published[1].0, HELD);
        assert_eq!(published[2..], [(ALIVE.to_owned(), at(3))]);
        let left: i64 = db
            .query_row("SELECT count(*) FROM sends", [], |row| row.get(0))
            .unwrap();
        assert_eq!(left, 0);
    }

    #[test]
    fn a_runner_message_takes_the_logs_time_and_an_event_keeps_its_own() {
        let alive = Message::new(ALIVE, json!({ "runner": "a" })).time(at(0));
        let request = Message::new("factory.task.requested", json!({})).time(at(0));
        assert_eq!(clocked(alive.clone(), Some(at(5))).time, at(5));
        assert_eq!(clocked(alive, None).time, at(0));
        assert_eq!(clocked(request, Some(at(5))).time, at(0));
    }

    #[test]
    fn another_runners_task_is_titled_by_its_tldr_else_its_source_else_not_at_all() {
        let db = crate::state::memory();
        db.execute("INSERT INTO runner (id, name) VALUES (1, 'b')", [])
            .unwrap();
        let event = |id: &str, subject: &str, data: Value| {
            db.execute(
                "INSERT INTO inbox (id, type, subject, time, data, links, outcome)
                 VALUES (?1, 't', ?2, ?3, ?4, '[]', 'elsewhere')",
                params![id, subject, T0, data.to_string()],
            )
            .unwrap();
        };
        let held = |key: &str, request: Value| {
            event(&format!("r-{key}"), key, request);
            db.execute(
                "INSERT INTO claims (key, runner, request, hold) VALUES (?1, 'a', ?2, 'kept')",
                params![key, format!("r-{key}")],
            )
            .unwrap();
        };
        event(
            "s-issue",
            "k",
            json!({ "title": "Fix the login", "body": "Steps" }),
        );
        event(
            "s-brief",
            "k",
            json!({ "text": "## Make search work\nThen ship it" }),
        );
        event(
            "s-blank",
            "k",
            json!({ "title": "", "text": "Meaningful brief" }),
        );
        held("cli:issue", json!({ "source": "s-issue" }));
        held("cli:blank", json!({ "source": "s-blank" }));
        held("cli:brief", json!({ "source": "s-brief", "tldr": "" }));
        held(
            "cli:tldr",
            json!({ "source": "s-brief", "tldr": "Said so" }),
        );
        held("cli:bare", json!({}));

        let mut tasks = json!([]);
        with_remote_tasks(&db, &mut tasks, None).unwrap();

        let titles: Vec<_> = tasks
            .as_array()
            .unwrap()
            .iter()
            .map(|task| (task["key"].as_str().unwrap(), task["title"].clone()))
            .collect();
        assert_eq!(
            titles,
            [
                ("cli:bare", json!(null)),
                ("cli:blank", json!("Meaningful brief")),
                ("cli:brief", json!("Make search work")),
                ("cli:issue", json!("Fix the login")),
                ("cli:tldr", json!("Said so")),
            ]
        );
    }

    const T0: &str = "2026-11-21T10:00:00Z";

    fn at(minutes: i64) -> Timestamp {
        T0.parse::<Timestamp>().unwrap() + SignedDuration::from_mins(minutes)
    }

    fn owner(runner: &str, hold: Hold, alive: i64) -> Owner<'_> {
        Owner {
            runner,
            hold,
            alive: Some(at(alive)),
        }
    }

    fn claim(from: Option<&str>, given: bool, minutes: i64) -> Claim<'_> {
        Claim {
            from,
            given,
            fresh: true,
            diocese: None,
            time: at(minutes),
        }
    }

    #[test]
    fn a_late_claim_of_a_request_that_already_won_loses_even_once_its_task_ended() {
        let late = Claim {
            fresh: false,
            ..claim(None, false, 0)
        };
        assert!(!wins(&late, None));
        assert!(!wins(&late, Some(&owner("a", Hold::Ended, 0))));
    }

    #[test]
    fn a_first_claim_takes_an_unowned_key_or_one_whose_task_ended() {
        assert!(wins(&claim(None, false, 0), None));
        assert!(wins(
            &claim(None, false, 0),
            Some(&owner("a", Hold::Ended, 0))
        ));
    }

    #[test]
    fn a_second_claim_of_an_owned_key_loses_whatever_its_hold() {
        for hold in [Hold::Waiting, Hold::Kept] {
            assert!(!wins(&claim(None, false, 90), Some(&owner("a", hold, 0))));
        }
    }

    #[test]
    fn a_takeover_wins_a_waiting_key_only_once_its_owners_lease_is_over() {
        let waiting = owner("a", Hold::Waiting, 0);
        assert!(!wins(&claim(Some("a"), false, 29), Some(&waiting)));
        assert!(wins(&claim(Some("a"), false, 30), Some(&waiting)));
    }

    #[test]
    fn a_takeover_never_wins_a_kept_or_ended_key() {
        for hold in [Hold::Kept, Hold::Ended] {
            assert!(!wins(
                &claim(Some("a"), false, 600),
                Some(&owner("a", hold, 0))
            ));
        }
    }

    #[test]
    fn a_takeover_or_gift_from_a_runner_that_no_longer_owns_the_key_loses() {
        let other = owner("b", Hold::Waiting, 0);
        assert!(!wins(&claim(Some("a"), false, 600), Some(&other)));
        assert!(!wins(&claim(Some("a"), true, 600), Some(&other)));
        assert!(!wins(&claim(Some("a"), true, 0), None));
    }

    #[test]
    fn a_gift_takes_a_kept_key_from_a_live_runner() {
        assert!(wins(
            &claim(Some("a"), true, 1),
            Some(&owner("a", Hold::Kept, 0))
        ));
    }

    #[test]
    fn a_runner_never_seen_alive_holds_no_lease() {
        assert!(lapsed(None, None, at(0)));
        assert!(!lapsed(Some(at(0)), None, at(29)));
        assert!(lapsed(Some(at(0)), None, at(30)));
    }

    #[test]
    fn only_a_task_that_never_started_a_run_waits() {
        assert_eq!(hold("queued", false), Hold::Waiting);
        assert_eq!(hold("ready", false), Hold::Waiting);
        assert_eq!(hold("ready", true), Hold::Kept);
        for state in ["running", "blocked", "held", "asleep"] {
            assert_eq!(hold(state, false), Hold::Kept, "{state}");
        }
        for state in ["done", "failed", "dropped"] {
            assert_eq!(hold(state, true), Hold::Ended, "{state}");
        }
    }

    #[test]
    fn a_cleared_task_waits_until_the_hold_its_runner_published_last_is_read_back() {
        for (logged, published, cleared, sent) in [
            ("waiting", "waiting", Some(false), 1),
            ("waiting", "kept", Some(false), 0),
            ("kept", "kept", Some(true), 0),
            ("kept", "waiting", Some(false), 0),
        ] {
            let mut db = crate::state::memory();
            db.execute_batch(&format!(
                "INSERT INTO tasks (id, key, workflow, step, state, trigger, source)
                   VALUES (1, 'k', 'w', 's', 'queued', 't', 'r');
                 INSERT INTO claims (key, runner, request, won, hold, generation, published,
                   published_generation)
                   VALUES ('k', 'a', 'r', 1, '{logged}', 1, '{published}', 1);"
            ))
            .unwrap();
            let case = format!("the log says {logged}, the last sent is {published}");
            assert_eq!(super::cleared(&mut db, "a", 1).unwrap(), cleared, "{case}");
            let sends: i64 = db
                .query_row("SELECT count(*) FROM sends", [], |row| row.get(0))
                .unwrap();
            assert_eq!(sends, sent, "{case}");
        }
    }

    #[test]
    fn a_runner_keeps_the_newest_diocese_heartbeat_that_said_it_sends_asks() {
        let mut b = Reader::new(0);
        let pushes = |b: &Reader| -> Option<i64> {
            b.db.query_row("SELECT last FROM diocese_pushes", [], |row| row.get(0))
                .optional()
                .unwrap()
        };
        b.read(DIOCESE_ALIVE, json!({ "diocese": "d" }), at(0));
        assert_eq!(pushes(&b), None);
        b.read(
            DIOCESE_ALIVE,
            json!({ "diocese": "d", "pushes": true }),
            at(1),
        );
        assert_eq!(pushes(&b), Some(at(1).as_second()));
        b.read(
            DIOCESE_ALIVE,
            json!({ "diocese": "d", "pushes": false }),
            at(2),
        );
        assert_eq!(pushes(&b), Some(at(1).as_second()));
    }

    #[test]
    fn a_runner_keeps_the_newest_diocese_heartbeat_that_said_it_sends_notes() {
        let mut b = Reader::new(0);
        let notes = |b: &Reader| -> Option<i64> {
            b.db.query_row("SELECT last FROM diocese_notes", [], |row| row.get(0))
                .optional()
                .unwrap()
        };
        // An older diocese says it pushes asks but drops notes.
        b.read(
            DIOCESE_ALIVE,
            json!({ "diocese": "d", "pushes": true }),
            at(0),
        );
        assert_eq!(notes(&b), None);
        b.read(
            DIOCESE_ALIVE,
            json!({ "diocese": "d", "pushes": true, "pushes_notes": true }),
            at(1),
        );
        assert_eq!(notes(&b), Some(at(1).as_second()));
        b.read(
            DIOCESE_ALIVE,
            json!({ "diocese": "d", "pushes": false, "pushes_notes": true }),
            at(2),
        );
        assert_eq!(notes(&b), Some(at(1).as_second()));
    }

    #[test]
    fn a_runner_keeps_the_newest_diocese_heartbeat_that_said_it_sends_jams() {
        let mut b = Reader::new(0);
        let jams = |b: &Reader| -> Option<i64> {
            b.db.query_row("SELECT last FROM diocese_jams", [], |row| row.get(0))
                .optional()
                .unwrap()
        };
        // A diocese before jams says it pushes asks and notes, and drops jams.
        b.read(
            DIOCESE_ALIVE,
            json!({ "diocese": "d", "pushes": true, "pushes_notes": true }),
            at(0),
        );
        assert_eq!(jams(&b), None);
        b.read(
            DIOCESE_ALIVE,
            json!({ "diocese": "d", "pushes": true, "pushes_notes": true, "pushes_jams": true }),
            at(1),
        );
        assert_eq!(jams(&b), Some(at(1).as_second()));
    }

    #[test]
    fn the_diocese_publishes_one_heartbeat_a_minute_named_by_its_host() {
        let log = Published::default();
        let mut said = None;
        let seconds = |second| at(0) + SignedDuration::from_secs(second);
        for second in [0, 30, 59, 60] {
            heartbeat(&log, "d", seconds(second), false, &mut said);
        }
        let published = log.0.into_inner();
        assert_eq!(
            published[0].data,
            json!({ "diocese": "d", "pushes": false, "pushes_notes": false, "pushes_jams": false })
        );
        let beats: Vec<_> = published
            .iter()
            .map(|beat| (beat.kind.as_str(), beat.data["diocese"].clone(), beat.time))
            .collect();
        assert_eq!(
            beats,
            [
                (DIOCESE_ALIVE, json!("d"), at(0)),
                (DIOCESE_ALIVE, json!("d"), at(1))
            ]
        );
    }

    fn diocese_at(last: i64, back: i64) -> Option<Diocese> {
        Some(Diocese {
            last: at(last),
            back: at(back),
            silent: None,
        })
    }

    #[test]
    fn a_lease_runs_only_while_the_diocese_was_heard_within_three_minutes() {
        assert!(lapsed(Some(at(0)), diocese_at(57, 0), at(60)));
        assert!(!lapsed(Some(at(0)), diocese_at(56, 0), at(60)));
    }

    #[test]
    fn a_lease_starts_again_when_the_diocese_comes_back_after_a_gap() {
        assert!(!lapsed(Some(at(0)), diocese_at(69, 40), at(69)));
        assert!(lapsed(Some(at(0)), diocese_at(70, 40), at(70)));
        assert!(lapsed(None, diocese_at(70, 40), at(70)));
    }

    #[test]
    fn a_diocese_silent_an_hour_while_runners_reach_the_log_is_gone() {
        let silent = Some(Diocese {
            silent: Some(at(10)),
            ..diocese_at(0, 0).unwrap()
        });
        assert!(!lapsed(Some(at(0)), silent, at(69)));
        assert!(lapsed(Some(at(0)), silent, at(70)));
    }

    /// Runner `b` of a factory of `a` and `b`, reading the log.
    struct Reader {
        db: Connection,
        factory: Factory,
        dir: std::path::PathBuf,
    }

    impl Reader {
        /// `b`, holding none of `a`'s `keys` waiting tasks yet.
        fn new(keys: usize) -> Reader {
            let dir = std::env::temp_dir().join(format!("priory-leases-{}", Uuid::new_v4()));
            for (path, text) in [
                ("factory.toml", "name = \"leases\"\n"),
                ("runners/a.toml", "platform = { os = \"linux\" }\n"),
                ("runners/b.toml", "platform = { os = \"linux\" }\n"),
            ] {
                let file = dir.join(path);
                std::fs::create_dir_all(file.parent().unwrap()).unwrap();
                std::fs::write(file, text).unwrap();
            }
            let factory = priory_factory::factory::load(&dir).0;
            let db = crate::state::memory();
            for key in 0..keys {
                db.execute(
                    "INSERT INTO claims (key, runner, request, hold) VALUES (?1, 'a', ?1, 'waiting')",
                    [format!("cli:{key}")],
                )
                .unwrap();
            }
            Reader { db, factory, dir }
        }

        fn read(&mut self, kind: &str, data: Value, time: Timestamp) {
            let trace = Trace {
                factory: &self.factory,
                revision: None,
                machine: None,
                runner: Some("b".to_owned()),
                usage: |_, _| None,
            };
            let tx = self.db.transaction().unwrap();
            let message = Message::new(kind, data).time(time);
            handle(&tx, &message, "b", &trace, None).unwrap();
            tx.commit().unwrap();
        }

        fn alive(&mut self, runner: &str, minute: i64) {
            self.read(ALIVE, json!({ "runner": runner }), at(minute));
        }

        fn beat(&mut self, minute: i64) {
            self.read(DIOCESE_ALIVE, json!({ "diocese": "d" }), at(minute));
        }

        /// How many of `a`'s keys `b` claimed.
        fn taken(&self) -> usize {
            self.db
                .query_row(
                    "SELECT count(DISTINCT json_extract(message, '$.subject')) FROM sends
                     WHERE json_extract(message, '$.type') = ?1",
                    [CLAIMED],
                    |row| row.get::<_, i64>(0),
                )
                .unwrap() as usize
        }
    }

    impl Drop for Reader {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    #[test]
    fn prune_keeps_the_last_day_of_heartbeats_and_what_liveness_reads() {
        let mut b = Reader::new(0);
        for minute in 0..2880 {
            b.alive("a", minute);
            b.beat(minute);
        }
        let last = at(2879) + SignedDuration::from_secs(30);
        b.read(ALIVE, json!({ "runner": "a" }), last);
        let beats = |db: &Connection| {
            db.query_row(
                "SELECT count(*) FROM inbox WHERE type IN (?1, ?2)",
                [ALIVE, DIOCESE_ALIVE],
                |row| row.get::<_, i64>(0),
            )
            .unwrap()
        };
        let liveness = |db: &mut Connection| {
            let tx = db.transaction().unwrap();
            let lease = lease(&tx, "a").unwrap();
            drop(tx);
            (lease, diocese(db).unwrap())
        };
        let read = liveness(&mut b.db);
        assert_eq!(beats(&b.db), 5761);

        assert_eq!(prune(&b.db), Ok(2880));

        assert_eq!(beats(&b.db), 2881);
        assert_eq!(liveness(&mut b.db), read);
        assert_eq!(prune(&b.db), Ok(0));
    }

    #[test]
    fn prune_keeps_an_old_heartbeat_a_result_or_an_action_references() {
        let mut b = Reader::new(0);
        b.db.pragma_update(None, "foreign_keys", true).unwrap();
        for minute in [0, 1, 2, 3000] {
            b.alive("a", minute);
        }
        let seq = |minute: i64| {
            b.db.query_row(
                "SELECT seq FROM inbox WHERE time = ?1",
                [at(minute).to_string()],
                |row| row.get::<_, i64>(0),
            )
            .unwrap()
        };
        let (result, action) = (seq(0), seq(1));
        b.db.execute_batch(
            "INSERT INTO tasks (key, workflow, step, state, trigger, source)
               VALUES ('cli:1', 'default', 'implement', 'running', 'cli', 'cli');
             INSERT INTO runs (task, step, agent, tmux, session)
               VALUES (1, 'implement', 'implementer', 'priory-1', 's1');",
        )
        .unwrap();
        b.db.execute(
            "INSERT INTO results (run, task, step, outcome, summary, inbox)
               VALUES (1, 1, 'implement', 'done', 'done', ?1)",
            [result],
        )
        .unwrap();
        b.db.execute(
            "INSERT INTO actions (task, step, action, status, inbox)
               VALUES (1, 'implement', 'open-pr', 'done', ?1)",
            [action],
        )
        .unwrap();

        assert_eq!(prune(&b.db), Ok(1));

        let left =
            b.db.prepare("SELECT seq FROM inbox WHERE type = ?1 ORDER BY seq")
                .unwrap()
                .query_map([ALIVE], |row| row.get::<_, i64>(0))
                .unwrap()
                .collect::<rusqlite::Result<Vec<_>>>()
                .unwrap();
        assert_eq!(left, vec![result, action, seq(3000)]);
    }

    #[test]
    fn prune_checks_every_foreign_key_into_the_inbox() {
        let db = crate::state::memory();
        let keys = db
            .prepare(
                "SELECT m.name || '.' || f.\"from\" FROM sqlite_master m,
                   pragma_foreign_key_list(m.name) f
                 WHERE m.type = 'table' AND f.\"table\" = 'inbox' ORDER BY 1",
            )
            .unwrap()
            .query_map([], |row| row.get::<_, String>(0))
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap();
        assert_eq!(
            keys,
            [
                "actions.inbox",
                "results.inbox",
                "subscription_deliveries.seq",
                "waits.inbox"
            ],
            "add a NOT EXISTS for the new key to `prune`"
        );
    }

    #[test]
    fn prune_reads_only_indexes() {
        let db = crate::state::memory();
        let plans = pruning().map(|sql| {
            let mut plan = db.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
            let nulls = vec![rusqlite::types::Null; plan.parameter_count()];
            plan.query_map(rusqlite::params_from_iter(nulls), |row| {
                row.get::<_, String>(3)
            })
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap()
        });
        for plan in &plans {
            let scans: Vec<_> = plan
                .iter()
                .filter(|line| line.starts_with("SCAN"))
                // The one-row `diocese`, and the partial index of the posts only.
                .filter(|line| {
                    !["SCAN diocese", "SCAN inbox USING INDEX inbox_posts"].contains(&line.as_str())
                })
                .collect();
            assert!(scans.is_empty(), "{plan:#?}");
        }
        assert!(plans[0].contains(&"SEARCH inbox USING INDEX inbox_beats (<expr><?)".to_owned()));
        assert!(plans[1].contains(&"SCAN inbox USING INDEX inbox_posts".to_owned()));
    }

    #[test]
    fn a_heartbeat_after_a_pause_over_three_minutes_marks_the_log_back() {
        let mut b = Reader::new(0);
        b.beat(0);
        b.beat(3);
        assert_eq!(diocese(&b.db).unwrap().unwrap().back, Timestamp::UNIX_EPOCH);
        let late = at(6) + SignedDuration::from_secs(1);
        b.read(DIOCESE_ALIVE, json!({ "diocese": "d" }), late);
        let read = diocese(&b.db).unwrap().unwrap();
        assert_eq!((read.last, read.back), (late, late));
    }

    #[test]
    fn a_log_outage_over_a_day_still_moves_no_waiting_task() {
        let mut b = Reader::new(2);
        for minute in 0..10 {
            b.beat(minute);
            b.alive("a", minute);
            b.alive("b", minute);
        }
        b.alive("b", 24 * 60 + 10);
        assert_eq!(b.taken(), 0);
    }

    #[test]
    fn a_diocese_that_stops_while_runners_reach_the_log_counts_as_gone_an_hour_later() {
        let mut b = Reader::new(2);
        for minute in 0..10 {
            b.beat(minute);
            b.alive("a", minute);
        }
        // The first alive message more than 3 minutes after the last heartbeat, at 9, is at 13.
        for minute in 0..73 {
            b.alive("b", minute);
        }
        assert_eq!(b.taken(), 0);
        b.alive("b", 73);
        assert_eq!(b.taken(), 2);
    }

    #[test]
    fn a_runner_that_first_reads_heartbeats_late_ends_a_lease_as_one_that_read_none() {
        let mut b = Reader::new(2);
        b.alive("a", 0);
        for minute in 0..30 {
            if minute >= 20 {
                b.beat(minute);
            }
            b.alive("b", minute);
        }
        assert_eq!(b.taken(), 0);
        b.beat(30);
        b.alive("b", 30);
        assert_eq!(b.taken(), 2);
    }

    /// Runners `a` and `b`, each with its state file, reading one log in order. The factory has a
    /// comment trigger, `feedback`.
    pub(super) struct Pair {
        pub(super) dbs: [Connection; 2],
        pub(super) factories: [Factory; 2],
        /// Every message put on the log, in order, for a machine that reads it later.
        pub(super) log: Vec<Message>,
        dir: std::path::PathBuf,
    }

    const RUNNERS: [&str; 2] = ["a", "b"];

    impl Pair {
        fn new() -> Pair {
            Pair::with("")
        }

        /// A pair whose comment trigger runs a `pre` script.
        fn screened() -> Pair {
            Pair::with("\n[pre]\nargv = [\"scripts/pre\"]\n")
        }

        /// A pair whose comment trigger ends with `extra`.
        fn with(extra: &str) -> Pair {
            let trigger = feedback(extra);
            let files = [
                ("runners/b.toml", "platform = { os = \"linux\" }\n"),
                ("triggers/feedback.toml", trigger.as_str()),
            ];
            Pair::split(&files, &files)
        }

        /// A pair whose runners each read their own copy of the factory: its `factory.toml` and
        /// `runners/a.toml`, then `a`'s or `b`'s files over them.
        pub(super) fn split(a: &[(&str, &str)], b: &[(&str, &str)]) -> Pair {
            let dir = std::env::temp_dir().join(format!("priory-feedback-{}", Uuid::new_v4()));
            let factories = [("a", a), ("b", b)].map(|(runner, files)| {
                let base = [
                    ("factory.toml", "name = \"feedback\"\n"),
                    ("runners/a.toml", "platform = { os = \"linux\" }\n"),
                ];
                for (path, text) in base.iter().chain(files) {
                    let file = dir.join(runner).join(path);
                    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
                    std::fs::write(file, text).unwrap();
                }
                let (factory, problems) = priory_factory::factory::load(&dir.join(runner));
                assert!(problems.is_empty(), "{problems:?}");
                factory
            });
            let dbs = [crate::state::memory(), crate::state::memory()];
            Pair {
                dbs,
                factories,
                log: Vec::new(),
                dir,
            }
        }

        /// Puts `message` on the log: each runner reads it, then what each queued, `first`'s first.
        pub(super) fn publish(&mut self, message: Message, first: usize) {
            let mut log = vec![message];
            while !log.is_empty() {
                for message in std::mem::take(&mut log) {
                    self.log.push(message.clone());
                    for ((db, factory), runner) in
                        self.dbs.iter_mut().zip(&self.factories).zip(RUNNERS)
                    {
                        let trace = Trace {
                            factory,
                            revision: None,
                            machine: None,
                            runner: Some(runner.to_owned()),
                            usage: |_, _| None,
                        };
                        crate::state::handle(db, &message, &trace, None).unwrap();
                    }
                }
                for index in [first, 1 - first] {
                    let published = Published::default();
                    flush(&self.dbs[index], &published).unwrap();
                    log.extend(published.0.into_inner());
                }
            }
        }

        fn request(&mut self, key: &str, trigger: &str, source: &str, first: usize) {
            let data = json!({ "workflow": "implement", "key": key, "trigger": trigger, "source": source });
            self.publish(Message::new(TASK_REQUESTED, data), first);
        }

        /// A person's comment on pull request #3 and the task request the comment trigger makes.
        fn comment(&mut self, first: usize) {
            let data = json!({
                "repo": "owner/name", "pull_request": 3, "head_branch": "fix", "open": true,
                "author": "sam", "commenter": "sam", "url": "https://github.com/owner/name/pull/3#c1",
            });
            let comment = Message::new(COMMENTED, data);
            let id = comment.id.to_string();
            self.publish(comment, first);
            self.request(PULL_REQUEST, "feedback", &id, first);
        }

        /// Each runner's tasks keyed `key`.
        pub(super) fn keyed(&self, key: &str) -> [i64; 2] {
            self.dbs.each_ref().map(|db| {
                db.query_row("SELECT count(*) FROM tasks WHERE key = ?1", [key], |row| {
                    row.get(0)
                })
                .unwrap()
            })
        }

        /// The outcome and task of the newest task request on each runner.
        fn requested(&self) -> [(String, Option<i64>); 2] {
            self.dbs.each_ref().map(|db| {
                db.query_row(
                    "SELECT outcome, task FROM inbox WHERE type = ?1 ORDER BY seq DESC LIMIT 1",
                    [TASK_REQUESTED],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .unwrap()
            })
        }
    }

    /// A comment trigger, `feedback`, that ends with `extra`.
    pub(super) fn feedback(extra: &str) -> String {
        format!(
            "source = \"github\"\nrepo = \"owner/name\"\non = \"pull_request.comment\"\n\
             filter = {{ author = \"sam\" }}\nworkflow = \"implement\"\n{extra}"
        )
    }

    impl Drop for Pair {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    pub(super) const PULL_REQUEST: &str = "github:owner/name#3";
    pub(super) const TASK_REQUESTED: &str = "factory.task.requested";
    pub(super) const COMMENTED: &str = "github.pull_request.comment";

    #[test]
    fn a_comment_on_a_pull_request_a_task_on_another_runner_owns_reaches_that_task() {
        let mut pair = Pair::new();
        pair.request("cli:7", "cli", "", 1);
        assert_eq!(pair.keyed("cli:7"), [0, 1]);
        pair.dbs[1]
            .execute(
                "INSERT INTO subscriptions (task, resource) SELECT id, ?1 FROM tasks",
                [PULL_REQUEST],
            )
            .unwrap();
        let mut posted = crate::watches::Posted::default();
        crate::watches::post(
            &mut pair.dbs[1],
            "b",
            &std::collections::BTreeSet::new(),
            Timestamp::now(),
            &mut posted,
        )
        .unwrap();
        let published = Published::default();
        flush(&pair.dbs[1], &published).unwrap();
        for message in published.0.into_inner() {
            pair.publish(message, 0);
        }

        // `a` reads the comment first, as it would claim first.
        pair.comment(0);

        assert_eq!(pair.keyed(PULL_REQUEST), [0, 0]);
        let [(on_a, _), (on_b, task)] = pair.requested();
        assert_eq!((on_a.as_str(), on_b.as_str()), ("elsewhere", "coalesced"));
        let owner: i64 = pair.dbs[1]
            .query_row("SELECT id FROM tasks WHERE key = 'cli:7'", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(task, Some(owner));
        let claims: i64 = pair.dbs[0]
            .query_row(
                "SELECT count(*) FROM inbox WHERE type = ?1 AND subject = ?2",
                [CLAIMED, PULL_REQUEST],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(claims, 0);
    }

    #[test]
    fn a_comment_on_a_pull_request_no_task_owns_starts_one_task_on_either_runner() {
        for first in [0, 1] {
            let mut pair = Pair::new();

            pair.comment(first);

            let mut keyed = [0, 0];
            keyed[first] = 1;
            assert_eq!(pair.keyed(PULL_REQUEST), keyed);
        }
    }

    #[test]
    fn a_screened_comment_reopens_the_done_task_on_its_own_runner_instead_of_claiming() {
        let mut pair = Pair::screened();
        pair.dbs[1]
            .execute_batch(&format!(
                "INSERT INTO tasks (id, key, workflow, step, state, trigger, source, changed)
                   VALUES (1, '{PULL_REQUEST}', 'implement', 's', 'done', 'feedback', 'github',
                     '2026-01-01T00:00:00Z');
                 INSERT INTO owns (task, resource) VALUES (1, '{PULL_REQUEST}');"
            ))
            .unwrap();
        for db in &pair.dbs {
            db.execute(
                "INSERT INTO claims (key, runner, request, hold) VALUES (?1, 'b', 'r', 'ended')",
                [PULL_REQUEST],
            )
            .unwrap();
        }
        let data = json!({
            "repo": "owner/name", "pull_request": 3, "head_branch": "fix", "open": true,
            "author": "sam", "commenter": "sam", "url": "https://github.com/owner/name/pull/3#c1",
            "triggers": ["feedback"],
        });
        let comment = Message::new(COMMENTED, data).subject(PULL_REQUEST);
        let source = comment.id.to_string();
        // `a`, with no fresh posting from `b`, flushes its claim first.
        pair.publish(comment, 0);
        let request = json!({ "workflow": "implement", "key": PULL_REQUEST, "trigger": "feedback",
            "source": source, "pre": { "script": "scripts/pre" } });
        pair.publish(
            Message::new(TASK_REQUESTED, request).subject(PULL_REQUEST),
            0,
        );

        let state: String = pair.dbs[1]
            .query_row("SELECT state FROM tasks WHERE id = 1", [], |row| row.get(0))
            .unwrap();
        assert_ne!(state, "done");
        let [_, (on_b, task)] = pair.requested();
        assert_eq!((on_b.as_str(), task), ("reopened", Some(1)));
        let claims: i64 = pair.dbs[1]
            .query_row(
                "SELECT count(*) FROM inbox WHERE type = ?1 AND json_extract(data, '$.runner') = 'b'",
                [CLAIMED],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(claims, 0, "b claimed the pull request its done task owns");
    }

    use proptest::prelude::*;

    proptest! {
        // Each case migrates a state file, so few cases keep the debug build to seconds.
        #![proptest_config(ProptestConfig::with_cases(12))]

        /// The log ran `up` minutes with the diocese beating, `a` last alive `quiet` minutes before
        /// it went down for `gap` minutes. `b` comes back first.
        #[test]
        fn after_a_log_gap_the_first_runner_back_claims_none_of_the_others_waiting_tasks(
            up in 1i64..30,
            quiet in 0i64..30,
            gap in 31i64..=600,
            beat_first: bool,
            keys in 1usize..4,
        ) {
            let mut b = Reader::new(keys);
            for minute in 0..up {
                b.beat(minute);
                if minute <= (up - 1 - quiet).max(0) {
                    b.alive("a", minute);
                }
                b.alive("b", minute);
            }
            prop_assert_eq!(b.taken(), 0);
            let back = up - 1 + gap;
            if beat_first {
                b.beat(back);
            }
            b.alive("b", back);
            prop_assert_eq!(b.taken(), 0);
        }

        /// The diocese beats on while `a` sleeps `asleep` minutes from minute `up`.
        #[test]
        fn with_heartbeats_going_on_a_runner_asleep_for_its_lease_loses_its_waiting_tasks(
            up in 0i64..10,
            asleep in 30i64..40,
            keys in 1usize..4,
        ) {
            let mut b = Reader::new(keys);
            for minute in 0..=up + asleep {
                b.beat(minute);
                if minute <= up {
                    b.alive("a", minute);
                }
                b.alive("b", minute);
            }
            prop_assert_eq!(b.taken(), keys);
        }

        /// With no diocese, `b` takes `a`'s keys exactly when today's rule says so.
        #[test]
        fn with_no_heartbeat_leases_end_as_they_did_before_the_diocese(
            a in proptest::collection::btree_set(0i64..120, 0..10),
            b_alive in proptest::collection::btree_set(0i64..120, 1..10),
        ) {
            let mut b = Reader::new(2);
            let mut last = None;
            let mut expected = 0;
            for minute in 0..120 {
                if a.contains(&minute) {
                    b.alive("a", minute);
                    last = Some(minute);
                }
                if b_alive.contains(&minute) {
                    b.alive("b", minute);
                    if last.is_none_or(|last| minute - last >= 30) {
                        expected = 2;
                    }
                }
            }
            prop_assert_eq!(b.taken(), expected);
        }
    }
}
