use super::*;

/// The longest a person's answer may be held before it applies.
pub const HOLD_MS: std::ops::RangeInclusive<u64> = 1..=10_000;

/// A person's answer that applies once `hold_ms` passed, unless it is withdrawn first, as
/// `POST /api/asks/{id}/answer` with `hold_ms` sends it on the socket.
#[derive(serde::Serialize, serde::Deserialize)]
pub struct HeldAnswer {
    pub held_answer: Answer,
    pub hold_ms: u64,
}

/// `DELETE /api/asks/{id}/answer/{call}`'s line: withdraw the held answer sent with `call`.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WithdrawLine {
    pub withdraw_answer: Withdraw,
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Withdraw {
    pub ask: i64,
    pub call: uuid::Uuid,
}

/// Why ask `ask` takes no other answer now: a person's held answer waits on it.
pub(crate) fn waiting(tx: &Transaction, ask: i64) -> rusqlite::Result<Option<String>> {
    tx.query_row(
        "SELECT answer, by, due FROM pending_answers WHERE ask = ?1 AND outcome IS NULL",
        [ask],
        |row| {
            Ok(format!(
                "ask {ask} holds the answer {:?} that {} sent, which applies at {}: undo it or wait",
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?
            ))
        },
    )
    .optional()
}

/// Stores a person's answer to apply at its deadline, once it passed the checks an answer passes.
/// An answer that would refuse now is refused now, and one that cannot be undone takes no hold.
pub(crate) fn hold(
    db: &mut Connection,
    held: &Called<HeldAnswer>,
    trace: &Trace,
    head: &dyn Fn(&Path, &str) -> Option<String>,
) -> rusqlite::Result<Result<String, String>> {
    let Some(call) = held.call else {
        return Ok(Err(
            "a held answer needs a call id, which its withdraw names".to_owned(),
        ));
    };
    let HeldAnswer {
        held_answer: answer,
        hold_ms,
    } = &held.write;
    if !HOLD_MS.contains(hold_ms) {
        return Ok(Err(format!(
            "hold_ms is {hold_ms}: hold an answer for {} to {} ms",
            HOLD_MS.start(),
            HOLD_MS.end()
        )));
    }
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if let Some(before) = held.before(&tx)? {
        return Ok(before);
    }
    if let Some(refused) = undoable(&tx, answer.ask)? {
        return Ok(Err(refused));
    }
    // The answer applies in a savepoint and is rolled back, so a hold refuses what an answer
    // refuses, with the same record, and learns what the answer would do.
    tx.execute_batch("SAVEPOINT held")?;
    let applied = answer_in_tx(&tx, answer, trace, head)?;
    let dropped = match &applied {
        Ok(_) => drops(&tx, answer.ask)?,
        Err(_) => false,
    };
    match (&applied, dropped) {
        (Err(_), _) => tx.execute_batch("RELEASE held")?,
        _ => tx.execute_batch("ROLLBACK TO held; RELEASE held")?,
    }
    if let Err(refused) = applied {
        tx.commit()?;
        return Ok(Err(refused));
    }
    if dropped {
        return Ok(Err(format!(
            "ask {}: the answer {:?} drops its task, which an undo cannot bring back: answer it without hold_ms",
            answer.ask, answer.text
        )));
    }
    let due: String = tx.query_row(
        "INSERT INTO pending_answers (call, ask, revision, answer, by, run, due)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6,
           strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '+' || (?7 / 1000.0) || ' seconds'))
         RETURNING due",
        params![
            call.to_string(),
            answer.ask,
            answer.revision,
            answer.text,
            answer.by,
            answer.run,
            *hold_ms as i64
        ],
        |row| row.get(0),
    )?;
    let reply = format!(
        "ask {} answered {:?} at {due}, unless it is undone first",
        answer.ask, answer.text
    );
    held.applied(&tx, &reply)?;
    tx.commit()?;
    Ok(Ok(reply))
}

/// Why ask `ask`'s answer must not wait for an undo: it lets an irreversible step or a command
/// run, or only a person answers it after reading.
fn undoable(tx: &Transaction, ask: i64) -> rusqlite::Result<Option<String>> {
    let irreversible = crate::listing::IRREVERSIBLE;
    let found = tx
        .query_row(
            &format!(
                "SELECT {irreversible},
                   EXISTS (SELECT 1 FROM ask_reviews WHERE ask_reviews.ask = asks.id)
                 FROM asks LEFT JOIN tasks ON tasks.id = asks.task WHERE asks.id = ?1"
            ),
            [ask],
            |row| Ok((row.get::<_, bool>(0)?, row.get::<_, bool>(1)?)),
        )
        .optional()?;
    Ok(match found {
        Some((true, _)) => Some(format!(
            "ask {ask} lets an irreversible step or a command run: answer it without hold_ms"
        )),
        Some((_, true)) => Some(format!(
            "ask {ask} is a review ask, which a person answers once: answer it without hold_ms"
        )),
        _ => None,
    })
}

/// Whether the answer just applied in `tx` dropped the task of ask `ask`.
fn drops(tx: &Transaction, ask: i64) -> rusqlite::Result<bool> {
    tx.query_row(
        "SELECT coalesce((SELECT tasks.state = 'dropped' FROM asks JOIN tasks ON tasks.id = asks.task
           WHERE asks.id = ?1), 0)",
        [ask],
        |row| row.get(0),
    )
}

/// Withdraws a held answer before it applies. A withdraw sent again gets the same reply.
pub(crate) fn withdraw(
    db: &mut Connection,
    line: &WithdrawLine,
) -> rusqlite::Result<Result<String, String>> {
    let Withdraw { ask, call } = line.withdraw_answer;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let held = tx
        .query_row(
            "SELECT answer, outcome, ended, why FROM pending_answers WHERE call = ?1 AND ask = ?2",
            params![call.to_string(), ask],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, Option<String>>(3)?,
                ))
            },
        )
        .optional()?;
    let Some((answer, outcome, ended, why)) = held else {
        return Ok(Err(format!(
            "ask {ask} holds no answer sent with call {call}"
        )));
    };
    let ended = ended.unwrap_or_default();
    let reply = match outcome.as_deref() {
        None => {
            tx.execute(
                "UPDATE pending_answers SET outcome = 'withdrawn',
                   ended = strftime('%Y-%m-%dT%H:%M:%fZ', 'now') WHERE call = ?1",
                [call.to_string()],
            )?;
            Ok(withdrawn(ask, &answer))
        }
        Some("withdrawn") => Ok(withdrawn(ask, &answer)),
        Some("applied") => Err(format!(
            "ask {ask}: the answer {answer:?} applied at {ended}"
        )),
        _ => Err(format!(
            "ask {ask}: the answer {answer:?} was refused at {ended}: {}",
            why.unwrap_or_default()
        )),
    };
    tx.commit()?;
    Ok(reply)
}

fn withdrawn(ask: i64, answer: &str) -> String {
    format!("ask {ask}: the answer {answer:?} is withdrawn, and nothing was sent")
}

/// Applies each held answer whose deadline passed, through the path of an answer with no hold,
/// one transaction each. A refusal is kept on the ask and on the held answer.
pub(crate) fn tick(
    db: &mut Connection,
    trace: &Trace,
    head: &dyn Fn(&Path, &str) -> Option<String>,
) -> rusqlite::Result<()> {
    let due = db
        .prepare(
            "SELECT call FROM pending_answers WHERE outcome IS NULL
               AND due <= strftime('%Y-%m-%dT%H:%M:%fZ', 'now') ORDER BY due",
        )?
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for call in due {
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        // Read again in the transaction: a withdraw may have come first.
        let answer = tx
            .query_row(
                "UPDATE pending_answers SET outcome = 'applied',
                   ended = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
                 WHERE call = ?1 AND outcome IS NULL
                 RETURNING ask, revision, answer, by, run",
                [&call],
                |row| {
                    Ok(Answer {
                        ask: row.get(0)?,
                        revision: row.get(1)?,
                        text: row.get(2)?,
                        by: row.get(3)?,
                        run: row.get(4)?,
                        comments: Vec::new(),
                    })
                },
            )
            .optional()?;
        if let Some(answer) = answer {
            let (outcome, why) = match answer_in_tx(&tx, &answer, trace, head)? {
                Ok(reply) => ("applied", reply),
                Err(why) => ("refused", why),
            };
            tx.execute(
                "UPDATE pending_answers SET outcome = ?2, why = ?3 WHERE call = ?1",
                params![call, outcome, why],
            )?;
        }
        tx.commit()?;
    }
    Ok(())
}
