//! A person's Seen or hand-over that waits for an undo before it applies, as `tools::undo` holds an
//! answer: the daemon applies it at its deadline, also after a stop, unless it is withdrawn first.

use crate::ack::{self, Ack};
use crate::handover::{self, Handover};
use crate::tools::Called;
use crate::tools::undo::HOLD_MS;
use crate::trace::Trace;
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use serde_json::{Value, json};

/// How long an ended held act keeps its call id, as `calls` keeps a call's reply.
const KEPT: &str = "strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-7 days')";

const NOW_MS: &str = "strftime('%Y-%m-%dT%H:%M:%fZ', 'now')";

/// A Seen or a hand-over that applies once `hold_ms` passed, unless it is withdrawn first.
#[derive(serde::Serialize, serde::Deserialize)]
pub struct HeldAct {
    pub held_act: Act,
    pub hold_ms: u64,
}

/// The act a hold waits to apply.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(untagged)]
pub enum Act {
    Ack(Ack),
    Handover(Handover),
}

/// The undo of a held act: `DELETE /api/ack/{call}` or `DELETE /api/asks/{id}/handover/{call}`.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WithdrawLine {
    pub withdraw_act: Withdraw,
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Withdraw {
    /// `ack` or `handover`.
    pub act: String,
    /// A hand-over's ask.
    pub ask: Option<i64>,
    pub call: uuid::Uuid,
}

/// The act as `pending_acts` stores it: `ack` or `handover`, and the item it names.
struct Stored {
    act: &'static str,
    kind: String,
    item: String,
    revision: Option<i64>,
    /// A Seen's occurrence, which must still be the item's at the deadline.
    mark: Option<String>,
    person: String,
}

/// Stores a person's Seen or hand-over to apply at its deadline, once it passed the checks the act
/// passes now. An act that would be refused now is refused now.
pub(crate) fn hold(
    db: &mut Connection,
    held: &Called<HeldAct>,
    trace: &Trace,
) -> rusqlite::Result<Result<String, String>> {
    let Some(call) = held.call else {
        return Ok(Err(
            "a held act needs a call id, which its undo names".to_owned()
        ));
    };
    let hold_ms = held.write.hold_ms;
    if !HOLD_MS.contains(&hold_ms) {
        return Ok(Err(format!(
            "hold_ms is {hold_ms}: hold an act for {} to {} ms",
            HOLD_MS.start(),
            HOLD_MS.end()
        )));
    }
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if let Some(before) = held.before(&tx)? {
        return Ok(before);
    }
    tx.execute(
        &format!("DELETE FROM pending_acts WHERE outcome IS NOT NULL AND ended < {KEPT}"),
        [],
    )?;
    let held_now = hold_in(&tx, call, &held.write.held_act, hold_ms, trace)?;
    if let Ok(reply) = &held_now {
        held.applied(&tx, reply)?;
    }
    tx.commit()?;
    Ok(held_now)
}

fn hold_in(
    tx: &Transaction,
    call: uuid::Uuid,
    act: &Act,
    hold_ms: u64,
    trace: &Trace,
) -> rusqlite::Result<Result<String, String>> {
    if let Some(refused) = known(tx, call)? {
        return Ok(Err(refused));
    }
    // The act applies in a savepoint and is rolled back, so a hold refuses what the act refuses.
    tx.execute_batch("SAVEPOINT held")?;
    let checked = match act {
        Act::Ack(seen) => ack::ack_in(tx, seen, trace)?.map(|acked| {
            let stored = Stored {
                act: "ack",
                kind: acked.kind,
                item: acked.item,
                revision: None,
                mark: acked.mark,
                person: seen.person.clone(),
            };
            (stored, acked.before.then_some(acked.reply))
        }),
        Act::Handover(handing) => handover::handover_in(tx, handing, trace)?.map(|_| {
            let stored = Stored {
                act: "handover",
                kind: "ask".to_owned(),
                item: handing.handover.to_string(),
                revision: handing.revision,
                mark: None,
                person: handing.person.clone(),
            };
            (stored, None)
        }),
    };
    tx.execute_batch("ROLLBACK TO held; RELEASE held")?;
    let (stored, before) = match checked {
        Ok(checked) => checked,
        Err(refused) => return Ok(Err(refused)),
    };
    // Someone saw it first: there is nothing to hold or undo.
    if let Some(before) = before {
        return Ok(Ok(before));
    }
    if let Some(waiting) = waiting(tx, &stored)? {
        return Ok(Err(waiting));
    }
    let due: String = tx.query_row(
        "INSERT INTO pending_acts (call, act, kind, item, revision, mark, person, due)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7,
           strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '+' || (?8 / 1000.0) || ' seconds'))
         RETURNING due",
        params![
            call.to_string(),
            stored.act,
            stored.kind,
            stored.item,
            stored.revision,
            stored.mark,
            stored.person,
            hold_ms as i64
        ],
        |row| row.get(0),
    )?;
    Ok(Ok(format!(
        "{} at {due}, unless it is undone first",
        described(&stored)
    )))
}

/// What a held act does, as a clause: `failed 2 is seen by ana` or `ask 7 goes to its lead`.
fn described(stored: &Stored) -> String {
    match stored.act {
        "ack" => format!(
            "{} {} is seen by {}",
            stored.kind, stored.item, stored.person
        ),
        _ => format!("ask {} goes to its lead", stored.item),
    }
}

/// Why call `call` holds no new act: an undo came before it, or it held one already.
fn known(tx: &Transaction, call: uuid::Uuid) -> rusqlite::Result<Option<String>> {
    let found = tx
        .query_row(
            "SELECT person = '' AND outcome = 'withdrawn' FROM pending_acts WHERE call = ?1",
            [call.to_string()],
            |row| row.get::<_, bool>(0),
        )
        .optional()?;
    Ok(found.map(|early| match early {
        true => format!("call {call} was undone before its act arrived: nothing was sent"),
        false => format!("call {call} already held an act"),
    }))
}

/// Why `stored` cannot be held now: another device holds the same act on the same item.
fn waiting(tx: &Transaction, stored: &Stored) -> rusqlite::Result<Option<String>> {
    tx.query_row(
        "SELECT person, due FROM pending_acts
         WHERE act = ?1 AND kind = ?2 AND item = ?3 AND outcome IS NULL",
        params![stored.act, stored.kind, stored.item],
        |row| {
            let (person, due): (String, String) = (row.get(0)?, row.get(1)?);
            Ok(match stored.act {
                "ack" => format!(
                    "{} {} is held as seen by {person}, which applies at {due}: undo it or wait",
                    stored.kind, stored.item
                ),
                _ => format!(
                    "ask {} is held for its lead by {person}, which applies at {due}: undo it or wait",
                    stored.item
                ),
            })
        },
    )
    .optional()
}

/// Withdraws a held act before it applies. An undo sent again gets the same reply, and one that
/// comes before its act leaves a mark, so the act is refused when it arrives.
pub(crate) fn withdraw(
    db: &mut Connection,
    line: &WithdrawLine,
) -> rusqlite::Result<Result<String, String>> {
    let Withdraw { act, ask, call } = &line.withdraw_act;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let held = tx
        .query_row(
            "SELECT act, kind, item, person, outcome, ended, why FROM pending_acts WHERE call = ?1",
            [call.to_string()],
            |row| {
                Ok((
                    Stored {
                        act: match row.get::<_, String>(0)?.as_str() {
                            "ack" => "ack",
                            _ => "handover",
                        },
                        kind: row.get(1)?,
                        item: row.get(2)?,
                        revision: None,
                        mark: None,
                        person: row.get(3)?,
                    },
                    row.get::<_, Option<String>>(4)?,
                    row.get::<_, Option<String>>(5)?,
                    row.get::<_, Option<String>>(6)?,
                ))
            },
        )
        .optional()?;
    let Some((stored, outcome, ended, why)) = held else {
        let (kind, item) = match ask {
            Some(ask) => ("ask".to_owned(), ask.to_string()),
            None => (String::new(), String::new()),
        };
        tx.execute(
            &format!(
                "INSERT INTO pending_acts (call, act, kind, item, person, due, ended, outcome, why)
                 VALUES (?1, ?2, ?3, ?4, '', {NOW_MS}, {NOW_MS}, 'withdrawn',
                   'undone before its act arrived')"
            ),
            params![call.to_string(), act, kind, item],
        )?;
        tx.commit()?;
        return Ok(Ok(format!(
            "call {call} is undone before its act arrived, and nothing will be sent"
        )));
    };
    let other = *act != stored.act || ask.is_some_and(|ask| ask.to_string() != stored.item);
    if other {
        return Ok(Err(format!(
            "call {call} held another act: {}",
            described(&stored)
        )));
    }
    let ended = ended.unwrap_or_default();
    let reply = match outcome.as_deref() {
        None => {
            tx.execute(
                &format!(
                    "UPDATE pending_acts SET outcome = 'withdrawn', ended = {NOW_MS} WHERE call = ?1"
                ),
                [call.to_string()],
            )?;
            Ok(undone(&stored))
        }
        Some("withdrawn") => Ok(undone(&stored)),
        Some("applied") => Err(format!("{} since {ended}", described(&stored))),
        _ => Err(format!(
            "the held act was refused at {ended}: {}",
            why.unwrap_or_default()
        )),
    };
    tx.commit()?;
    Ok(reply)
}

fn undone(stored: &Stored) -> String {
    match (stored.act, stored.person.as_str()) {
        (_, "") => "the act is undone before it arrived, and nothing will be sent".to_owned(),
        ("ack", person) => format!(
            "undone: {} {} is not seen by {person}, and nothing was sent",
            stored.kind, stored.item
        ),
        _ => format!(
            "undone: ask {} stays with you, and nothing was sent",
            stored.item
        ),
    }
}

/// Applies each held act whose deadline passed, through the path of the act with no hold, one
/// transaction each. A refusal is kept on the held act, with a report line for the person, who
/// may have left the page.
pub(crate) fn tick(db: &mut Connection, trace: &Trace) -> rusqlite::Result<()> {
    let due = db
        .prepare(&format!(
            "SELECT call FROM pending_acts WHERE outcome IS NULL AND due <= {NOW_MS} ORDER BY due"
        ))?
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for call in due {
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        // Read again in the transaction: an undo may have come first.
        let stored = tx
            .query_row(
                &format!(
                    "UPDATE pending_acts SET outcome = 'applied', ended = {NOW_MS}
                     WHERE call = ?1 AND outcome IS NULL
                     RETURNING act, kind, item, revision, person, mark"
                ),
                [&call],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, Option<i64>>(3)?,
                        row.get::<_, String>(4)?,
                        row.get::<_, Option<String>>(5)?,
                    ))
                },
            )
            .optional()?;
        if let Some((act, kind, item, revision, person, mark)) = stored {
            let applied = match act.as_str() {
                "ack" => {
                    let id = item
                        .parse::<i64>()
                        .map_or_else(|_| json!(item), Value::from);
                    let seen = Ack {
                        ack: ack::Item { kind, id, mark },
                        person,
                    };
                    ack::ack_in(&tx, &seen, trace)?.map(|acked| acked.reply)
                }
                _ => {
                    let handing = Handover {
                        handover: item.parse().unwrap_or_default(),
                        revision,
                        person,
                    };
                    handover::handover_in(&tx, &handing, trace)?
                }
            };
            let (outcome, why) = match applied {
                Ok(reply) => ("applied", reply),
                Err(why) => {
                    let line = format!("a held {act} was refused at its deadline: {why}");
                    crate::post::report(&tx, "priory", &line)
                        .map_err(|why| rusqlite::Error::ToSqlConversionFailure(why.into()))?;
                    ("refused", why)
                }
            };
            tx.execute(
                "UPDATE pending_acts SET outcome = ?2, why = ?3 WHERE call = ?1",
                params![call, outcome, why],
            )?;
        }
        tx.commit()?;
    }
    Ok(())
}

/// Gives an alarm or a warning `pending_seen` while a Seen waits on it, and an `ask` item
/// `pending_handover` while a hand-over waits on it, each `{call, person, due, left_ms}`, from one
/// read, so a page opened again still shows its undo.
pub(crate) fn mark(
    db: &Connection,
    items: &mut [Value],
    now: jiff::Timestamp,
) -> rusqlite::Result<()> {
    let waiting = db
        .prepare_cached(
            "SELECT act, kind, item, call, person, due FROM pending_acts WHERE outcome IS NULL",
        )?
        .query_map([], |row| {
            Ok((
                [row.get::<_, String>(0)?, row.get(1)?, row.get(2)?],
                json!({ "call": row.get::<_, String>(3)?, "person": row.get::<_, String>(4)?,
                    "due": row.get::<_, String>(5)? }),
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    if waiting.is_empty() {
        return Ok(());
    }
    for item in items.iter_mut() {
        let id = match &item["id"] {
            Value::String(name) => name.clone(),
            id => id.to_string(),
        };
        let kind = item["kind"].as_str().unwrap_or_default().to_owned();
        let pending = |act: &str, kind: &str| {
            waiting
                .iter()
                .find(|([held, of, on], _)| held == act && of == kind && *on == id)
                .map(|(_, pending)| left(pending.clone(), now))
        };
        let seen = match item["priority"].as_str() {
            Some("alarm" | "warning") => pending("ack", &kind),
            _ => None,
        };
        // Only an ask with no name can go to a lead, so its listed id is its number.
        let handover = (kind == "ask")
            .then(|| pending("handover", "ask"))
            .flatten();
        if let Some(seen) = seen {
            item["pending_seen"] = seen;
        }
        if let Some(handover) = handover {
            item["pending_handover"] = handover;
        }
    }
    Ok(())
}

/// Adds `left_ms`, the milliseconds until the held act applies by this server's clock.
fn left(mut pending: Value, now: jiff::Timestamp) -> Value {
    if let Some(due) = pending["due"]
        .as_str()
        .and_then(|due| due.parse::<jiff::Timestamp>().ok())
    {
        let left = (due - now)
            .total(jiff::Unit::Millisecond)
            .unwrap_or_default();
        pending["left_ms"] = json!(left.max(0.0).round() as i64);
    }
    pending
}
