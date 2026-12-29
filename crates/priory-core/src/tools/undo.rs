use super::*;

/// The longest a person's answer may be held before it applies.
pub const HOLD_MS: std::ops::RangeInclusive<u64> = 1..=10_000;

/// How long an ended held answer keeps its call id, as `calls` keeps a call's reply.
const KEPT: &str = "strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-7 days')";

const NOW_MS: &str = "strftime('%Y-%m-%dT%H:%M:%fZ', 'now')";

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

/// Why ask `ask` takes no other answer now: a person's held answer waits on its current revision.
pub(crate) fn waiting(tx: &Transaction, ask: i64) -> rusqlite::Result<Option<String>> {
    tx.query_row(
        "SELECT held.answer, held.by, held.due FROM pending_answers AS held
         JOIN asks ON asks.id = held.ask AND asks.revision = held.revision
         WHERE held.ask = ?1 AND held.outcome IS NULL",
        [ask],
        |row| {
            Ok(holds(
                &ask.to_string(),
                &row.get::<_, String>(0)?,
                &row.get::<_, String>(1)?,
                &row.get::<_, String>(2)?,
            ))
        },
    )
    .optional()
}

/// Why ask `ask` takes no other answer or hand-over while `by`'s held `answer` waits until `due`.
pub(crate) fn holds(ask: &str, answer: &str, by: &str, due: &str) -> String {
    format!(
        "ask {ask} holds the answer {answer:?} that {by} sent, which applies at {due}: undo it or wait"
    )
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
    if !answer.comments.is_empty() {
        return Ok(Err(format!(
            "ask {}: an answer that carries plan comments takes no hold: send it without hold_ms",
            answer.ask
        )));
    }
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if let Some(before) = held.before(&tx)? {
        return Ok(before);
    }
    let held_now = hold_in(&tx, call, answer, *hold_ms, trace, head)?;
    if let Ok(reply) = &held_now {
        held.applied(&tx, reply)?;
    }
    tx.commit()?;
    Ok(held_now)
}

/// As `hold`, in `tx`, for call `call`: the transaction is the caller's to commit, also after a
/// refusal, which an answer that would be refused now records.
pub(crate) fn hold_in(
    tx: &Transaction,
    call: uuid::Uuid,
    answer: &Answer,
    hold_ms: u64,
    trace: &Trace,
    head: &dyn Fn(&Path, &str) -> Option<String>,
) -> rusqlite::Result<Result<String, String>> {
    tx.execute(
        &format!("DELETE FROM pending_answers WHERE outcome IS NOT NULL AND ended < {KEPT}"),
        [],
    )?;
    if let Some(refused) = known(tx, call)? {
        return Ok(Err(refused));
    }
    if let Some(refused) = undoable(tx, trace.factory, answer)? {
        return Ok(Err(refused));
    }
    // The answer applies in a savepoint and is rolled back, so a hold refuses what an answer
    // refuses, with the same record, and learns what the answer would do.
    tx.execute_batch("SAVEPOINT held")?;
    let applied = answer_in_tx(tx, answer, trace, head)?;
    let dropped = match &applied {
        Ok(_) => drops(tx, answer.ask)?,
        Err(_) => false,
    };
    match (&applied, dropped) {
        (Err(_), _) => tx.execute_batch("RELEASE held")?,
        _ => tx.execute_batch("ROLLBACK TO held; RELEASE held")?,
    }
    if let Err(refused) = applied {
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
            hold_ms as i64
        ],
        |row| row.get(0),
    )?;
    Ok(Ok(format!(
        "ask {} answered {:?} at {due}, unless it is undone first",
        answer.ask, answer.text
    )))
}

/// Why call `call` holds no new answer: a withdraw came before it, or it held one already.
fn known(tx: &Transaction, call: uuid::Uuid) -> rusqlite::Result<Option<String>> {
    let found = tx
        .query_row(
            "SELECT ask, answer = '' AND outcome = 'withdrawn' FROM pending_answers WHERE call = ?1",
            [call.to_string()],
            |row| Ok((row.get::<_, i64>(0)?, row.get::<_, bool>(1)?)),
        )
        .optional()?;
    Ok(found.map(|(ask, early)| match early {
        true => format!(
            "call {call} was withdrawn before its answer to ask {ask} arrived: nothing was sent"
        ),
        false => format!("call {call} already held an answer to ask {ask}"),
    }))
}

/// Why `answer` must not wait for an undo: its ask is answered already, its answer is no option
/// of an irreversible ask's `undoable`, so it may let an irreversible step or a command run, or
/// only a person answers it after reading.
fn undoable(
    tx: &Transaction,
    factory: &Factory,
    answer: &Answer,
) -> rusqlite::Result<Option<String>> {
    let ask = answer.ask;
    let (irreversible, undoable) = (crate::listing::IRREVERSIBLE, crate::listing::UNDOABLE);
    let found = tx
        .query_row(
            &format!(
                "SELECT asks.answer IS NOT NULL, coalesce(asks.answered_by, ''),
                   {irreversible} AND NOT EXISTS (SELECT 1 FROM json_each({undoable}) AS safe
                     WHERE safe.value = ?2),
                   EXISTS (SELECT 1 FROM ask_reviews WHERE ask_reviews.ask = asks.id),
                   EXISTS (SELECT 1 FROM gates WHERE gates.ask = asks.id),
                   EXISTS (SELECT 1 FROM holds WHERE holds.ask = asks.id AND holds.released IS NULL),
                   coalesce(tasks.workflow, ''), coalesce(tasks.step, '')
                 FROM asks LEFT JOIN tasks ON tasks.id = asks.task WHERE asks.id = ?1"
            ),
            params![ask, answer.text.trim()],
            |row| {
                Ok((
                    [
                        row.get::<_, bool>(0)?,
                        row.get::<_, bool>(2)?,
                        row.get::<_, bool>(3)?,
                        row.get::<_, bool>(4)?,
                        row.get::<_, bool>(5)?,
                    ],
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(6)?,
                    row.get::<_, String>(7)?,
                ))
            },
        )
        .optional()?;
    let Some(([answered, irreversible, review, gate, held], by, workflow, at)) = found else {
        return Ok(None);
    };
    let ahead = held
        && factory.workflows.get(&workflow).is_some_and(|workflow| {
            workflow
                .value
                .step(&at)
                .is_some_and(|step| step.effect == Effect::Irreversible)
                || explain::irreversible_step_after(&workflow.value, &at).is_some()
        });
    let through = gate
        && !answer
            .text
            .trim()
            .eq_ignore_ascii_case(crate::gates::GRADE_AGAIN);
    let why = match () {
        _ if answered => {
            format!("is already answered by {by}: send the new answer without hold_ms")
        }
        _ if irreversible => "lets an irreversible step or a command run".to_owned(),
        _ if ahead => "releases a task held before an irreversible step".to_owned(),
        _ if through => "lets a gate's results through".to_owned(),
        _ if review => "is a review ask, which a person answers once".to_owned(),
        _ => return Ok(None),
    };
    Ok(Some(match answered {
        true => format!("ask {ask} {why}"),
        false => format!("ask {ask} {why}: answer it without hold_ms"),
    }))
}

/// The option that written words `text` answer on ask `ask` when a tap on that option takes two,
/// as it lets an irreversible step or a command run: words equal to it, case and outer spaces
/// aside, or a step's `OPTION: NOTE`. The page sends such words as the option on a second press.
pub(crate) fn two_taps(db: &Connection, ask: i64, text: &str) -> rusqlite::Result<Option<String>> {
    let (irreversible, undoable) = (crate::listing::IRREVERSIBLE, crate::listing::UNDOABLE);
    let found: Option<(String, String, String)> = db
        .query_row(
            &format!(
                "SELECT asks.kind, asks.options, {undoable} FROM asks
                 LEFT JOIN tasks ON tasks.id = asks.task WHERE asks.id = ?1 AND {irreversible}"
            ),
            [ask],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
    let Some((kind, options, undoable)) = found else {
        return Ok(None);
    };
    let options: Vec<String> = serde_json::from_str(&options).unwrap_or_default();
    let undoable: Vec<String> = serde_json::from_str(&undoable).unwrap_or_default();
    let noted = || {
        let (option, note) = text.split_once(':')?;
        let noted = kind == "step" && !options.iter().any(|known| known == text);
        (noted && !note.trim().is_empty()).then_some(option)
    };
    let typed = super::approvals::option_typed(text, &options)
        .or_else(|| noted().and_then(|option| super::approvals::option_typed(option, &options)));
    Ok(typed.filter(|option| !undoable.contains(option)).cloned())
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

/// Withdraws a held answer before it applies. A withdraw sent again gets the same reply, and one
/// that comes before its answer leaves a mark, so the answer is refused when it arrives.
pub(crate) fn withdraw(
    db: &mut Connection,
    line: &WithdrawLine,
) -> rusqlite::Result<Result<String, String>> {
    let Withdraw { ask, call } = line.withdraw_answer;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let held = tx
        .query_row(
            "SELECT ask, answer, outcome, ended, why FROM pending_answers WHERE call = ?1",
            [call.to_string()],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, Option<String>>(3)?,
                    row.get::<_, Option<String>>(4)?,
                ))
            },
        )
        .optional()?;
    let Some((held_ask, answer, outcome, ended, why)) = held else {
        tx.execute(
            &format!(
                "INSERT INTO pending_answers (call, ask, revision, answer, by, due, ended, outcome, why)
                 VALUES (?1, ?2, coalesce((SELECT revision FROM asks WHERE id = ?2), 0), '', '',
                   {NOW_MS}, {NOW_MS}, 'withdrawn', 'withdrawn before its answer arrived')"
            ),
            params![call.to_string(), ask],
        )?;
        tx.commit()?;
        return Ok(Ok(withdrawn(ask, "")));
    };
    if held_ask != ask {
        return Ok(Err(format!(
            "call {call} held an answer to ask {held_ask}, not ask {ask}"
        )));
    }
    let ended = ended.unwrap_or_default();
    let reply = match outcome.as_deref() {
        None => {
            tx.execute(
                &format!(
                    "UPDATE pending_answers SET outcome = 'withdrawn', ended = {NOW_MS} WHERE call = ?1"
                ),
                [call.to_string()],
            )?;
            crate::reviews::withdrawn_with(&tx, &call.to_string())?;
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
    match answer {
        "" => format!(
            "ask {ask}: the answer is withdrawn before it arrived, and nothing will be sent"
        ),
        answer => format!("ask {ask}: the answer {answer:?} is withdrawn, and nothing was sent"),
    }
}

/// Applies each held answer whose deadline passed, through the path of an answer with no hold,
/// one transaction each. A refusal is kept on the ask and the held answer, with a report line for
/// the person, who may have left the page.
pub(crate) fn tick(
    db: &mut Connection,
    trace: &Trace,
    head: &dyn Fn(&Path, &str) -> Option<String>,
) -> rusqlite::Result<()> {
    let due = db
        .prepare(&format!(
            "SELECT call FROM pending_answers WHERE outcome IS NULL AND due <= {NOW_MS} ORDER BY due"
        ))?
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for call in due {
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        // Read again in the transaction: a withdraw may have come first.
        let answer = tx
            .query_row(
                &format!(
                    "UPDATE pending_answers SET outcome = 'applied', ended = {NOW_MS}
                     WHERE call = ?1 AND outcome IS NULL
                     RETURNING ask, revision, answer, by, run"
                ),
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
                Err(why) => {
                    let line = format!(
                        "the held answer {:?} to ask {} was refused at its deadline: {why}",
                        answer.text, answer.ask
                    );
                    crate::post::report(&tx, "priory", &line)
                        .map_err(|why| rusqlite::Error::ToSqlConversionFailure(why.into()))?;
                    ("refused", why)
                }
            };
            tx.execute(
                "UPDATE pending_answers SET outcome = ?2, why = ?3 WHERE call = ?1",
                params![call, outcome, why],
            )?;
            crate::reviews::answered(&tx, trace, &call, outcome == "applied")?;
        }
        tx.commit()?;
    }
    Ok(())
}
