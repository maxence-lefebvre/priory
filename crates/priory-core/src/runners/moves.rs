//! Moving a task that waits for room to a runner that has some: the offer every runner keeps, the
//! destination's claim or decline, and the owner's consent that passes the key
//! (docs/daemon/runners.md#moving-a-task-to-a-runner-with-room). `docs/daemon/claims.tla` models it.

use super::{
    Error, HOLDER, Hold, Taking, carried, labels, owner, refusal, renew, send, stamped, stored,
    take,
};
use crate::trace::Trace;
use herdr_bus::Message;
use jiff::Timestamp;
use priory_factory::factory::Factory;
use priory_intake::intake::{
    self, TASK_CLAIMED as CLAIMED, TASK_DECLINED as DECLINED, TASK_HELD as HELD,
};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::{Value, json};

mod offer;
pub(crate) use offer::offer;

/// The feature an alive message names when its runner reads offers, claims of them and consents.
pub(crate) const FEATURE: &str = "offers";

/// The outcome of an owner's consent read from the log, and of a claim that waits for one.
const MOVED: &str = "moved";
const ANSWERED: &str = "answered";
/// A decline's reason when an earlier offer took the want: it says nothing of the task.
const TAKEN: &str = "want taken";

fn now() -> Timestamp {
    intake::now().unwrap_or_else(|_| priory_runtime::clock::wall())
}

/// The whole minutes of `seconds`, at least one.
fn minutes(seconds: i64) -> i64 {
    (seconds / 60).max(1)
}

/// A claim won the key: its open offer closes.
pub(super) fn closed(tx: &Transaction, key: &str) -> rusqlite::Result<()> {
    tx.execute("DELETE FROM task_offers WHERE key = ?1", [key])
        .map(drop)
}

/// A message of the key voids its open offer: a claim that lost, before the offer's claim, or a
/// hold from `from`. Once the offer's claim is in, only the owner's own hold voids it: that is the
/// owner keeping the task.
pub(super) fn voided(tx: &Transaction, key: &str, from: Option<&str>) -> rusqlite::Result<()> {
    tx.execute(
        "DELETE FROM task_offers WHERE key = ?1 AND (claim IS NULL OR owner IS ?2)",
        params![key, from],
    )
    .map(drop)
}

/// Reads an offer: every runner keeps it while its owner holds the key `waiting`, and the runner
/// it names claims it or declines it.
pub(super) fn offered(
    tx: &Transaction,
    message: &Message,
    me: &str,
    trace: &Trace,
) -> Result<&'static str, Error> {
    let data = &message.data;
    let text = |field: &str| data[field].as_str().unwrap_or_default();
    let (key, from, to) = (text("key"), text("runner"), text("to"));
    let open =
        owner(tx, key)?.is_some_and(|owner| owner.runner == from && owner.hold == Hold::Waiting);
    if !open || !trace.factory.runners.contains_key(to) {
        return Ok("refused");
    }
    let offer = message.id.to_string();
    tx.execute(
        "INSERT INTO task_offers (key, offer, owner, dest, generation, at, data)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT (key) DO UPDATE SET offer = excluded.offer, owner = excluded.owner,
           dest = excluded.dest, generation = excluded.generation, at = excluded.at, claim = NULL,
           data = excluded.data",
        params![
            key,
            offer,
            from,
            to,
            data["generation"].as_i64(),
            message.time.to_string(),
            data.to_string()
        ],
    )?;
    // The first offer read for a want takes it, so no owner offers that want again.
    tx.execute(
        "INSERT INTO offer_answers (want, offer) VALUES (?1, ?2) ON CONFLICT DO NOTHING",
        [text("want"), &offer],
    )?;
    if to != me {
        return Ok("noted");
    }
    let answer = match fit(tx, data, &offer, me, trace)? {
        None => stamped(
            CLAIMED,
            json!({
                "key": key, "runner": me, "request": text("request"), "from": from,
                "offer": offer,
            }),
            &format!("offer-claim/{offer}"),
        ),
        Some(reason) => stamped(
            DECLINED,
            json!({ "key": key, "runner": me, "from": from, "offer": offer, "reason": reason }),
            &format!("offer-decline/{offer}"),
        ),
    };
    send(tx, &answer.subject(key))?;
    Ok("noted")
}

/// Why this runner cannot take the offered task now, if it cannot: one answer per want, its own
/// filters on its own clock, its room, a pause or a cap since its want, and what the task's steps
/// need here.
fn fit(
    tx: &Transaction,
    data: &Value,
    offer: &str,
    me: &str,
    trace: &Trace,
) -> Result<Option<String>, Error> {
    let text = |field: &str| data[field].as_str().unwrap_or_default();
    let (key, want) = (text("key"), text("want"));
    let first: Option<String> = tx
        .query_row(
            "SELECT offer FROM offer_answers WHERE want = ?1",
            [want],
            |row| row.get(0),
        )
        .optional()?;
    if first.as_deref() != Some(offer) {
        return Ok(Some(TAKEN.to_owned()));
    }
    if !live_want(tx, me, want)? {
        return Ok(Some(format!("runner {me} has no live want {want}")));
    }
    if let Some(why) = super::wants::held_back(tx, trace.factory)? {
        return Ok(Some(format!("runner {me} {why}")));
    }
    if crate::state::keyed(tx, Some(&key.to_owned()))?.is_some() {
        return Ok(Some(format!("runner {me} already has a task of {key}")));
    }
    let waiting: Option<i64> = tx
        .query_row(
            "SELECT id FROM tasks WHERE state IN ('queued', 'ready')
               AND substr(reason, 1, 14) = 'waits for room' LIMIT 1",
            [],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(task) = waiting {
        return Ok(Some(format!(
            "no room on runner {me}: task {task} waits for room"
        )));
    }
    let Some(request) = stored(tx, text("request"))? else {
        return Ok(Some(format!(
            "runner {me} has not read the request of {key}"
        )));
    };
    if let Some(refused) = refusal(trace.factory, me, &labels(&request.data), now()) {
        return Ok(Some(refused));
    }
    Ok(needs(trace.factory, &request.data, me))
}

/// Whether `want` is `runner`'s newest want and younger than a want's life in log time: a claim
/// that answers an older one, read late, gets no consent.
fn live_want(tx: &Connection, runner: &str, want: &str) -> rusqlite::Result<bool> {
    let newest: Option<(String, String)> = tx
        .query_row(
            "SELECT want, time FROM runner_wants WHERE runner = ?1",
            [runner],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some(log) = offer::log_time(tx)? else {
        return Ok(false);
    };
    Ok(newest.is_some_and(|(newest, time)| {
        newest == want
            && time
                .parse::<Timestamp>()
                .is_ok_and(|time| log.duration_since(time) < super::wants::LIFE)
    }))
}

/// What the request's workflow needs that this runner lacks: the workflow itself, or the variable
/// of a secret one of its steps or agents names. A secret's value never leaves its machine.
fn needs(factory: &Factory, request: &Value, me: &str) -> Option<String> {
    let name = request["workflow"].as_str().unwrap_or_default();
    let Some(workflow) = factory.workflows.get(name) else {
        return Some(format!("runner {me} has no workflow {name}"));
    };
    let secrets = factory.secrets();
    workflow
        .value
        .steps
        .iter()
        .flat_map(|step| {
            let agent = step
                .agent
                .as_ref()
                .and_then(|agent| factory.agents.get(agent))
                .and_then(|agent| agent.value.secrets.clone());
            step.secrets.clone().into_iter().chain(agent).flatten()
        })
        .find_map(|secret| {
            let env = &secrets.get(&secret)?.env;
            std::env::var_os(env)
                .is_none()
                .then(|| format!("runner {me} lacks secret {secret}: {env} is not set"))
        })
}

/// Reads a decline: the offer closes, and its owner offers that task to that runner no more for
/// an hour, unless another offer had taken the want.
pub(super) fn declined(
    tx: &Transaction,
    message: &Message,
    me: &str,
) -> Result<&'static str, Error> {
    let data = &message.data;
    let text = |field: &str| data[field].as_str().unwrap_or_default();
    tx.execute(
        "DELETE FROM task_offers WHERE key = ?1 AND offer = ?2 AND claim IS NULL",
        [text("key"), text("offer")],
    )?;
    if text("from") == me && text("reason") != TAKEN {
        tx.execute(
            "INSERT INTO offer_declines (key, runner, at, reason) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT (key, runner) DO UPDATE SET at = excluded.at, reason = excluded.reason",
            params![
                text("key"),
                text("runner"),
                message.time.to_string(),
                text("reason")
            ],
        )?;
    }
    Ok("noted")
}

/// Reads a claim that names an offer and wins no takeover. It answers the open offer when the
/// offer names its runner and the owner still holds the key `waiting`; then it waits for the
/// owner's consent, which the owner gives as it reads the claim. Any other is a claim that lost.
pub(super) fn answered(
    tx: &Transaction,
    message: &Message,
    me: &str,
    trace: &Trace,
) -> Result<Vec<String>, Error> {
    let data = &message.data;
    let text = |field: &str| data[field].as_str().unwrap_or_default();
    let key = text("key");
    let open: Option<(String, String)> = tx
        .query_row(
            "SELECT owner, data FROM task_offers WHERE key = ?1 AND offer = ?2 AND dest = ?3
               AND owner = ?4 AND claim IS NULL",
            [key, text("offer"), text("runner"), text("from")],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let held = owner(tx, key)?;
    let Some((owner, offer)) = open.filter(|(open, _)| {
        held.as_ref()
            .is_some_and(|held| held.runner == *open && held.hold == Hold::Waiting)
    }) else {
        voided(tx, key, None)?;
        crate::state::record(tx, message, None, "refused", None)?;
        return Ok(Vec::new());
    };
    let seq = crate::state::record(tx, message, None, ANSWERED, None)?;
    tx.execute(
        "UPDATE task_offers SET claim = ?2 WHERE key = ?1",
        params![key, seq],
    )?;
    if owner == me {
        let offer: Value = serde_json::from_str(&offer)?;
        consent(tx, &offer, text("offer"), seq, me, trace)?;
    }
    Ok(Vec::new())
}

/// The owner's task a consent moves, and what a person gave it that the consent carries.
struct Consenting {
    task: i64,
    generation: i64,
    step: Option<String>,
    changed: Option<String>,
    band: Option<String>,
    placed: bool,
    queued: String,
}

/// The owner's consent to the claim at `seq` that answered its offer `id`: it drops its copy and
/// says the task `ended`, `moved` to the claimant, with its hold and says. It refuses when its
/// task started, it said `kept` or `ended`, anything of the key still waits to go out, or the want
/// the offer answered is no longer live: then it says its hold again, which voids the offer
/// everywhere.
fn consent(
    tx: &Transaction,
    offer: &Value,
    id: &str,
    seq: i64,
    me: &str,
    trace: &Trace,
) -> Result<(), Error> {
    let text = |field: &str| offer[field].as_str().unwrap_or_default();
    let (key, to) = (text("key"), text("to"));
    let live = live_want(tx, to, text("want"))?;
    let task: Option<Consenting> = tx
        .query_row(
            &format!(
                "SELECT tasks.id, tasks.generation, tasks.step, tasks.changed, tasks.band,
                   tasks.position IS NOT NULL, coalesce(tasks.changed, tasks.created)
                 FROM claims JOIN tasks ON tasks.id = {HOLDER}
                 WHERE claims.key = ?1 AND claims.runner = ?2 AND claims.published IS NOT 'kept'
                   AND claims.published IS NOT 'ended'
                   AND tasks.state IN ('queued', 'ready')
                   AND NOT EXISTS (SELECT 1 FROM runs WHERE runs.task = tasks.id)
                   AND NOT EXISTS (SELECT 1 FROM sends
                     WHERE json_extract(sends.message, '$.subject') = claims.key)"
            ),
            [key, me],
            |row| {
                Ok(Consenting {
                    task: row.get(0)?,
                    generation: row.get(1)?,
                    step: row.get(2)?,
                    changed: row.get(3)?,
                    band: row.get(4)?,
                    placed: row.get(5)?,
                    queued: row.get(6)?,
                })
            },
        )
        .optional()?;
    let Some(Consenting {
        task,
        generation,
        step,
        changed,
        band,
        placed,
        queued,
    }) = task.filter(|_| live)
    else {
        // A task that ended, by an earlier consent or else, already said its last hold.
        tx.execute(
            "UPDATE claims SET published = NULL WHERE key = ?1 AND runner = ?2
               AND published IS NOT 'kept' AND published IS NOT 'ended'",
            [key, me],
        )?;
        return Ok(());
    };
    let now = now();
    let waited = offer["waited"].as_i64().unwrap_or_default();
    let says = carried::published(tx, me)?
        .remove(&task)
        .unwrap_or_else(|| json!([]));
    let spec = crate::hold::spec(tx, task)?.unwrap_or(Value::Null);
    let why = format!(
        "moved to runner {to}: no room on {me} for {} minutes",
        minutes(waited)
    );
    let moving: Vec<String> = says
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|say| say["id"].as_str().map(str::to_owned))
        .collect();
    carried::left(tx, trace, me, key, to, task, seq, Some(&moving))?;
    // Until this runner reads the consent back, a claim that takes the key first leaves these.
    tx.execute(
        "INSERT OR REPLACE INTO offer_consents (key, task, offer, says) VALUES (?1, ?2, ?3, ?4)",
        params![key, task, id, says.to_string()],
    )?;
    crate::tools::cancel(tx, task, &why)?;
    let (outcome, by) = crate::subjects::ended(tx, task)?;
    let held = json!({
        "key": key, "runner": me, "hold": Hold::Ended.as_str(), "generation": generation,
        "spec": spec, "state": "dropped", "step": step, "changed": changed, "says": says,
        "outcome": outcome, "by": by, "to": to, "offer": id,
        "band": band, "placed": placed, "queued": queued,
    });
    send(tx, &Message::new(HELD, held).subject(key).time(now))?;
    // As the tick would say it, so it says nothing more of the task.
    tx.execute(
        "UPDATE claims SET published = 'ended', published_generation = ?2 WHERE key = ?1",
        params![key, generation],
    )?;
    tx.execute(
        "INSERT INTO claim_holds (key, published) VALUES (?1, 'null')
         ON CONFLICT (key) DO UPDATE SET published = excluded.published",
        [key],
    )?;
    tx.execute(
        "INSERT INTO claim_says (key, runner, published) VALUES (?1, ?2, '[]')
         ON CONFLICT (key) DO UPDATE SET published = excluded.published",
        [key, me],
    )?;
    tx.execute(
        "INSERT INTO held_states (key, runner, state, step) VALUES (?1, ?2, 'dropped', ?3)
         ON CONFLICT (key) DO UPDATE SET runner = excluded.runner, state = excluded.state,
           step = excluded.step",
        params![key, me, step],
    )?;
    tx.execute(
        "INSERT OR REPLACE INTO task_moves (task, key, src, dst, waited, why, at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![task, key, me, to, waited, why, now.to_string()],
    )?;
    tx.execute("DELETE FROM room_waits WHERE task = ?1", [task])?;
    Ok(())
}

/// Reads a held message that may be an owner's consent to a move. One whose offer and claim the
/// log holds, read in that order, passes the key to that claim's runner while its owner still
/// holds it, as a claim that won would, and returns the sessions to kill. Only the consent decides:
/// a hold or another offer read since leaves it whole. `None` leaves it to the held message's
/// usual reading.
pub(super) fn consented(
    tx: &Transaction,
    message: &Message,
    me: &str,
    trace: &Trace,
    counter: Option<&crate::embed::Counter>,
) -> Result<Option<Vec<String>>, Error> {
    let data = &message.data;
    let text = |field: &str| data[field].as_str().unwrap_or_default();
    if text("outcome") != MOVED || !data["to"].is_string() {
        return Ok(None);
    }
    let (key, from, to, id) = (text("key"), text("runner"), text("to"), text("offer"));
    let pending: Option<(i64, String)> = match from == me {
        true => tx
            .query_row(
                "DELETE FROM offer_consents WHERE key = ?1 AND offer = ?2 RETURNING task, says",
                [key, id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?,
        false => None,
    };
    let read = |id: &str, outcome: &str| -> rusqlite::Result<Option<(i64, Value)>> {
        tx.query_row(
            "SELECT seq, data FROM inbox WHERE id = ?1 AND outcome = ?2",
            [id, outcome],
            |row| {
                let data: String = row.get(1)?;
                Ok((row.get(0)?, serde_json::from_str(&data).unwrap_or_default()))
            },
        )
        .optional()
    };
    let offer = match read(id, "noted")? {
        Some((_, offer)) if offer["runner"] == from && offer["to"] == to && offer["key"] == key => {
            Some(offer)
        }
        _ => None,
    };
    let claim: Option<(i64, Value)> = tx
        .query_row(
            "SELECT seq, data FROM inbox WHERE subject = ?1 AND type = ?2 AND outcome = ?3
               AND json_extract(data, '$.offer') = ?4 AND json_extract(data, '$.runner') = ?5
               AND json_extract(data, '$.from') = ?6
             ORDER BY seq LIMIT 1",
            params![key, CLAIMED, ANSWERED, id, to, from],
            |row| {
                let data: String = row.get(1)?;
                Ok((row.get(0)?, serde_json::from_str(&data).unwrap_or_default()))
            },
        )
        .optional()?;
    let owned =
        owner(tx, key)?.is_some_and(|owner| owner.runner == from && owner.hold != Hold::Ended);
    let Some((mut offer, (claim, claimed))) = offer.zip(claim).filter(|_| owned) else {
        if let Some((task, says)) = pending {
            let why = format!("the move to runner {to} did not happen");
            lost(tx, trace, task, &says, &[], &why)?;
        }
        return Ok(None);
    };
    // The consent's band, place and age are the task's when its owner consented.
    for field in ["band", "placed", "queued"] {
        if let Some(value) = data.get(field) {
            offer[field] = value.clone();
        }
    }
    renew(tx, from, message.time)?;
    tx.execute(
        "INSERT INTO claim_holds (key, runner, spec) VALUES (?1, ?2, ?3)
         ON CONFLICT (key) DO UPDATE SET runner = excluded.runner, spec = excluded.spec",
        params![key, from, data["spec"].to_string()],
    )?;
    carried::heard(tx, data)?;
    let seq = crate::state::record(tx, message, None, MOVED, None)?;
    tx.execute(
        "UPDATE inbox SET outcome = 'claimed' WHERE seq = ?1",
        [claim],
    )?;
    closed(tx, key)?;
    let waited = minutes(offer["waited"].as_i64().unwrap_or_default());
    let why = format!("moved to runner {to}: no room on {from} for {waited} minutes");
    let taking = Taking {
        key,
        runner: to,
        request: claimed["request"].as_str().unwrap_or_default(),
        from: Some(from),
        left_by: Some(from),
        given: false,
        ended: false,
        seq,
        data: &claimed,
        why: &why,
        offer: Some(&offer),
    };
    let kill = take(tx, me, trace, counter, &taking)?;
    Ok(Some(kill))
}

/// When a claim of `taker` at `seq` takes the key from this runner before its consent to a move
/// reached the log, as a takeover or a person's gift does: the consent will pass nothing, so the
/// person hears of each say it carried that the claim does not carry.
pub(super) fn overtaken(
    tx: &Transaction,
    trace: &Trace,
    me: &str,
    key: &str,
    taker: &str,
    seq: i64,
) -> rusqlite::Result<()> {
    let pending: Option<(i64, String)> = tx
        .query_row(
            "DELETE FROM offer_consents WHERE key = ?1 RETURNING task, says",
            [key],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((task, says)) = pending else {
        return Ok(());
    };
    let carried: Vec<String> = match super::wants::has(tx, taker, carried::FEATURE)? {
        true => carried::carry(tx, key, me, seq)?
            .into_iter()
            .map(|(id, _)| id)
            .collect(),
        false => Vec::new(),
    };
    let why = format!("runner {taker} took the task over before its move to another runner");
    lost(tx, trace, task, &says, &carried, &why)
}

/// A consent that passed nothing: the task's move line goes, and the person hears of each say of
/// the consent's `says` that `carried` lacks.
fn lost(
    tx: &Transaction,
    trace: &Trace,
    task: i64,
    says: &str,
    carried: &[String],
    why: &str,
) -> rusqlite::Result<()> {
    tx.execute("DELETE FROM task_moves WHERE task = ?1", [task])?;
    let says: Vec<Value> = serde_json::from_str(says).unwrap_or_default();
    let now: String = tx.query_row("SELECT strftime('%Y-%m-%dT%H:%M:%SZ', 'now')", [], |row| {
        row.get(0)
    })?;
    for say in &says {
        let (Some(id), Some(said)) = (say["id"].as_str(), say["said"].as_str()) else {
            continue;
        };
        if carried.iter().any(|carried| carried == id) {
            continue;
        }
        let text = format!("{}{said}", crate::tools::SAYS);
        crate::late_says::unsent(tx, trace, task, why, &text, &now)?;
    }
    Ok(())
}

/// The task a move brought here keeps what its old runner gave it: its band, a person's place in
/// it, and its age in the queue, so it starts where it would have there.
pub(super) fn arrived(tx: &Transaction, task: i64, offer: &Value) -> rusqlite::Result<()> {
    let queued = offer["queued"].as_str().unwrap_or_default();
    tx.execute(
        "UPDATE tasks SET band = coalesce((SELECT name FROM bands WHERE name = ?2), band),
           changed = coalesce(?3, changed) WHERE id = ?1",
        params![
            task,
            offer["band"].as_str(),
            Some(queued).filter(|queued| !queued.is_empty())
        ],
    )?;
    if offer["placed"] == true {
        tx.execute(
            "UPDATE tasks SET position = 1 + coalesce((SELECT max(position) FROM tasks AS placed
               WHERE placed.band IS tasks.band AND placed.id != tasks.id), 0) WHERE id = ?1",
            [task],
        )?;
    }
    // Among the tasks no person ordered, it goes before each one that entered the queue after it.
    tx.execute(
        "UPDATE tasks SET slot = (SELECT min(coalesce(later.slot, later.id)) - 1 FROM tasks AS later
           WHERE later.band IS tasks.band AND later.id != tasks.id AND later.position IS NULL
             AND later.state IN ('queued', 'ready')
             AND julianday(coalesce(later.changed, later.created)) > julianday(?2))
         WHERE id = ?1 AND position IS NULL",
        params![task, queued],
    )?;
    let (from, to) = (
        offer["runner"].as_str().unwrap_or_default(),
        offer["to"].as_str().unwrap_or_default(),
    );
    let waited = offer["waited"].as_i64().unwrap_or_default();
    let why = format!(
        "moved from runner {from}: no room there for {} minutes",
        minutes(waited)
    );
    tx.execute(
        "INSERT OR REPLACE INTO task_moves (task, key, src, dst, waited, why, at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            task,
            offer["key"].as_str(),
            from,
            to,
            waited,
            why,
            now().to_string()
        ],
    )?;
    Ok(())
}

/// The desk's line of why no task moves now, if a runner holds moves off.
pub(crate) fn off_lines(db: &Connection) -> rusqlite::Result<Vec<String>> {
    Ok(db
        .query_row("SELECT runner FROM moves_off", [], |row| {
            row.get::<_, String>(0)
        })
        .optional()?
        .map(|runner| format!("moves are off: runner {runner} does not read offers"))
        .into_iter()
        .collect())
}

/// The desk's line of each move of the last 24 hours, out or in, as
/// `moved github:o/r#7 to b after 12 minutes waiting for room on a`.
pub(crate) fn desk_lines(db: &Connection) -> rusqlite::Result<Vec<String>> {
    let mut lines = Vec::new();
    let since = (now() - jiff::SignedDuration::from_hours(24)).to_string();
    let mut statement = db.prepare(
        "SELECT key, src, dst, waited FROM task_moves
         WHERE julianday(at) > julianday(?1) ORDER BY at, task",
    )?;
    let moved = statement.query_map([since], |row| {
        Ok(format!(
            "moved {} to {} after {} minutes waiting for room on {}",
            row.get::<_, String>(0)?,
            row.get::<_, String>(2)?,
            minutes(row.get(3)?),
            row.get::<_, String>(1)?,
        ))
    })?;
    lines.extend(moved.collect::<rusqlite::Result<Vec<_>>>()?);
    Ok(lines)
}

/// The line of a task that moved, out or in, for its page.
pub(crate) fn of_task(db: &Connection, task: i64) -> rusqlite::Result<Option<String>> {
    db.query_row(
        "SELECT why FROM task_moves WHERE task = ?1",
        [task],
        |row| row.get(0),
    )
    .optional()
}

#[cfg(test)]
mod tests;
