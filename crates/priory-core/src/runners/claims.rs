//! Claims read from the log: which runner wins a key, takeovers and released picks.

use super::{
    Claim, Error, HOLDER, Hold, Owner, carried, diocese, labels, lapsed, lease, owner, refusal,
    send, served, stamped, wins,
};
use crate::trace::Trace;
use herdr_bus::Message;
use jiff::Timestamp;
use priory_factory::factory::Factory;
use priory_intake::intake::{POOL_RELEASED, TASK_CLAIMED as CLAIMED};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::{Value, json};

/// Applies a claim read from the log: the first that wins a key makes its runner the owner, which
/// creates the task from its request, and the runner it took the key from drops its copy.
pub(super) fn claimed(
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
    let known = trace.factory.runners.contains_key(runner);
    // A claim that answers an offer and wins no takeover waits for the owner's consent.
    if known && data["offer"].is_string() && !wins(&claim, held.as_ref()) {
        return super::moves::answered(tx, message, me, trace);
    }
    if !known || !wins(&claim, held.as_ref()) {
        super::moves::voided(tx, key, None)?;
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
    super::moves::closed(tx, key)?;
    // The runner the key leaves: the one the claim takes it from, or the one whose task ended.
    let left_by = claim.from.map(str::to_owned).or_else(|| {
        current
            .as_ref()
            .filter(|current| current.hold == Hold::Ended)
            .map(|current| current.runner.clone())
    });
    let why = if given {
        format!("given to runner {runner}")
    } else if claim.from.is_some() {
        format!("moved to runner {runner}: its lease ended")
    } else {
        format!("claimed by runner {runner}")
    };
    let taking = Taking {
        key,
        runner,
        request,
        from: claim.from,
        left_by: left_by.as_deref(),
        given,
        ended,
        seq,
        data,
        why: &why,
        offer: None,
    };
    take(tx, me, trace, counter, &taking)
}

/// A key that passes to `runner` at inbox `seq`: by a claim that won it, or by its owner's consent
/// to a move, which gives it `offer`.
pub(super) struct Taking<'a> {
    pub(super) key: &'a str,
    pub(super) runner: &'a str,
    pub(super) request: &'a str,
    /// The owner it takes the key from, for a takeover, a gift or a move.
    pub(super) from: Option<&'a str>,
    /// The runner the key leaves, whose says the new owner keeps.
    pub(super) left_by: Option<&'a str>,
    pub(super) given: bool,
    pub(super) ended: bool,
    pub(super) seq: i64,
    /// The claim's data, with the request's subjects.
    pub(super) data: &'a Value,
    /// Why a copy of the task here stops.
    pub(super) why: &'a str,
    /// The offer of a move, whose band, place and age the new task keeps.
    pub(super) offer: Option<&'a Value>,
}

/// Makes `taking.runner` the key's owner: the task leaves every other runner, and its new owner
/// creates it from its request and the later ones, with the hold and says the old owner gave it.
pub(super) fn take(
    tx: &Transaction,
    me: &str,
    trace: &Trace,
    counter: Option<&crate::embed::Counter>,
    taking: &Taking,
) -> Result<Vec<String>, Error> {
    let Taking {
        key,
        runner,
        request,
        given,
        ended,
        seq,
        ..
    } = *taking;
    // The hold its old runner last said the task has: the log gives it before the claim.
    let carried: Option<Value> = match taking.from {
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
    let left_by = taking.left_by;
    let says = match left_by.filter(|from| *from != runner) {
        Some(from) => carried::carry(tx, key, from, seq)?,
        None => Vec::new(),
    };
    if runner != me && left_by == Some(me) {
        // A task back here since its owner's consent keeps says the consent did not carry.
        let moving: Option<Vec<String>> = taking
            .offer
            .map(|_| says.iter().map(|(id, _)| id.clone()).collect());
        if let Some(task) = holder(tx, key)? {
            carried::left(tx, trace, me, key, runner, task, seq, moving.as_deref())?;
        }
        if taking.offer.is_none() {
            super::moves::overtaken(tx, trace, me, key, runner, seq)?;
        }
    }
    tx.execute("DELETE FROM claim_holds WHERE key = ?1", [key])?;
    tx.execute("DELETE FROM claim_says WHERE key = ?1", [key])?;
    tx.execute("DELETE FROM held_states WHERE key = ?1", [key])?;
    tx.execute("DELETE FROM claim_say_refusals WHERE key = ?1", [key])?;
    // A moved task's new owner holds what the move carried, so a takeover before its first hold
    // carries it on.
    if taking.offer.is_some() {
        let ids: Vec<Value> = says
            .iter()
            .map(|(id, said)| json!({ "id": id, "said": said }))
            .collect();
        tx.execute(
            "INSERT INTO claim_says (key, runner, says) VALUES (?1, ?2, ?3)",
            params![key, runner, Value::from(ids).to_string()],
        )?;
        if let Some(spec) = &carried {
            tx.execute(
                "INSERT INTO claim_holds (key, runner, spec) VALUES (?1, ?2, ?3)",
                params![key, runner, spec.to_string()],
            )?;
        }
    }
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
    crate::subjects::won(tx, key, taking.data)?;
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
        kill.extend(crate::tools::cancel(tx, task.id, taking.why)?);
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
        if taking.offer.is_some() && id.as_str() == request_id {
            crate::decision::intake::moved(&mut request.data);
        }
        kill.extend(crate::state::route_in(tx, &request, trace, counter)?);
        if let Some(spec) = moved.filter(|spec| spec.is_object())
            && let Some(task) = crate::state::keyed(tx, Some(&key.to_owned()))?
        {
            crate::hold::carried(tx, task.id, spec)?;
        }
        if id.as_str() == request_id
            && !says.is_empty()
            && let Some(task) = crate::state::keyed(tx, Some(&key.to_owned()))?
        {
            carried::keep(tx, task.id, &says)?;
        }
    }
    if runner == me {
        let task = crate::state::keyed(tx, Some(&key.to_owned()))?.map(|task| task.id);
        tx.execute(
            "UPDATE inbox SET task = ?2 WHERE seq = ?1",
            params![seq, task],
        )?;
        if let (Some(task), Some(offer)) = (task, taking.offer) {
            super::moves::arrived(tx, task, offer)?;
        }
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
pub(super) fn take_over(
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
pub(super) fn release_picks(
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

/// This runner's task of `key` that the key's claim stands for, as `HOLDER` picks it.
pub(crate) fn holder(db: &Connection, key: &str) -> rusqlite::Result<Option<i64>> {
    db.query_row(
        &format!("SELECT {HOLDER} FROM (SELECT ?1 AS key) AS claims"),
        [key],
        |row| row.get(0),
    )
}
