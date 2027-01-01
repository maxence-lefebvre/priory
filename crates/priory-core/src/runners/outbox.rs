//! What this runner publishes: stamped messages, the minute tick, adoption and the flush.

use super::{
    Error, HOLDER, Hold, IDS, Said, UNCLAIMED, abbots, carried, costs, details, hold, post, posts,
    reports, screens, settled, stories, wants,
};
use herdr_bus::Message;
use jiff::{SignedDuration, Timestamp};
use priory_factory::factory::Factory;
use priory_intake::intake::{
    self, OUTPUT, RUNNER_ALIVE as ALIVE, RUNNER_WANTED as WANTED, TASK_CLAIMED as CLAIMED,
    TASK_HELD as HELD,
};
use priory_intake::log::{Log, unreachable};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::{Value, json};
use std::time::Duration;
use uuid::Uuid;

/// A message of `kind` whose id derives from `name`, so a runner that sends it again adds nothing.
pub(crate) fn stamped(kind: &str, data: serde_json::Value, name: &str) -> Message {
    let time = intake::now().unwrap_or_else(|_| priory_runtime::clock::wall());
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
            json!({
                "runner": me, "jam": crate::jam::open(&tx)?, "features": features(factory),
            }),
            &format!("alive/{me}/{minute}"),
        );
        send(&tx, &alive.subject(me).time(now))?;
    }
    let changed = tx
        .prepare(&format!(
            "SELECT claims.key, tasks.state,
               EXISTS (SELECT 1 FROM runs WHERE runs.task = tasks.id), claims.published,
               tasks.generation, claims.published_generation, tasks.id, claims.hold,
               claims.generation IS claims.published_generation, said.published,
               tasks.step, tasks.changed, told.state, told.step,
               tasks.changed >= strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-7 days'),
               told_says.published, told_refusal.published
             FROM claims JOIN tasks ON tasks.id = {HOLDER}
               LEFT JOIN claim_holds AS said ON said.key = claims.key
               LEFT JOIN held_states AS told ON told.key = claims.key AND told.runner = ?1
               LEFT JOIN claim_says AS told_says ON told_says.key = claims.key
               LEFT JOIN claim_say_refusals AS told_refusal ON told_refusal.key = claims.key
             WHERE claims.runner = ?1"
        ))?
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
                row.get::<_, Option<String>>(15)?,
                row.get::<_, Option<String>>(16)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut says_of = carried::published(&tx, me)?;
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
        said_says,
        said_refusal,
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
        let says = says_of.remove(&task).unwrap_or_else(|| json!([]));
        let refusal = match hold {
            Hold::Ended => None,
            _ => crate::tools::say_refusal(&tx, &factory.workflows, task)?,
        };
        if published.as_deref() == Some(hold.as_str())
            && said_generation == Some(generation)
            && spec
                .as_ref()
                .is_none_or(|spec| said_spec.as_deref() == Some(spec.to_string().as_str()))
            && said.unchanged(hold)
            && said_says
                .and_then(|said| serde_json::from_str::<Value>(&said).ok())
                .unwrap_or_else(|| json!([]))
                == says
            && said_refusal == refusal
        {
            continue;
        }
        let spec = spec.unwrap_or(Value::Null);
        let mut held = json!({
            "key": key, "runner": me, "hold": hold.as_str(), "generation": generation, "spec": spec,
            "state": said.state, "step": said.step, "changed": said.changed, "says": says,
        });
        if hold != Hold::Ended {
            held["say_refusal"] = json!(refusal);
        }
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
            "INSERT INTO claim_says (key, published) VALUES (?1, ?2)
             ON CONFLICT (key) DO UPDATE SET published = excluded.published",
            params![key, says.to_string()],
        )?;
        tx.execute(
            "INSERT INTO claim_say_refusals (key, published) VALUES (?1, ?2)
             ON CONFLICT (key) DO UPDATE SET published = excluded.published",
            params![key, refusal],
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
    stories::doings(&tx, me, now)?;
    reports::post(&tx, me, factory)?;
    abbots::post(&tx, me, factory, now, said.is_none())?;
    post(&tx, me, now)?;
    // A picture's parts come last, a few at a time, so the messages above never wait behind them.
    // The wall clock, not `now`: a pinned `PRIORY_NOW` would hold every send to its first second.
    super::pictures::pace(&tx, me, priory_runtime::clock::wall())?;
    tx.commit()?;
    *said = Some(minute);
    Ok(())
}

/// What this runner's build does beyond older builds, as its alive message names it: a detail or a
/// screen it answers only while its factory sets the key.
fn features(factory: &Factory) -> Vec<&'static str> {
    let mut features = vec![carried::FEATURE, crate::sections::readers::FEATURE];
    if details::on(factory) {
        features.push(details::FEATURE);
    }
    if screens::on(factory) {
        features.push(screens::FEATURE);
    }
    if factory.moves_set() {
        features.push(super::moves::FEATURE);
    }
    features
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
        let now = intake::now().unwrap_or_else(|_| priory_runtime::clock::wall());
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

/// How many queued messages, and how many bytes of them, go to the log in one call, and how long
/// one flush starts new batches. The bytes bound keeps a batch within the log's timeout on a slow
/// link, as `Postgres::read` does.
const FLUSH: usize = 100;
const FLUSH_BYTES: usize = 1024 * 1024;
const FLUSH_FOR: Duration = Duration::from_secs(1);

/// Publishes the queued messages, oldest first, with a picture's parts after every other one, but
/// only the newest alive message and the newest want: a lease runs from the last alive message, so
/// a runner back from a long cut sends one instead of one per minute away. A want older than its
/// life says nothing of the room now, so it goes nowhere. They go in batches of `FLUSH` messages
/// and `FLUSH_BYTES`, one call each, until `FLUSH_FOR` passed; the rest waits for the next flush.
/// The flush stops at a message the log refuses and returns its error: the messages before it are
/// sent, and it and those after it wait, in order. One published twice after a crash adds nothing,
/// since the log keeps the first message of each id.
pub(crate) fn flush(db: &Connection, log: &dyn Log) -> Result<(), Error> {
    let queued = db
        .prepare("SELECT id, message FROM sends ORDER BY id")?
        .query_map([], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let queued = queued
        .into_iter()
        .map(|(id, text)| Ok((id, serde_json::from_str::<Message>(&text)?, text.len())))
        .collect::<Result<Vec<_>, Error>>()?;
    let now = intake::now().unwrap_or_else(|_| priory_runtime::clock::wall());
    let newest = |kind: &str| {
        queued
            .iter()
            .rev()
            .find(|(_, message, _)| message.kind == kind)
            .map(|(id, _, _)| *id)
    };
    let fresh_want = newest(WANTED).filter(|id| {
        queued.iter().any(|(at, message, _)| {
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
    // The newest alive message keeps its place, though a lease waits on it: a runner's own alive
    // takes over the keys whose lease lapsed, judged on the holds it queued before (claims.tla).
    let (parts, queued): (Vec<_>, Vec<_>) = queued
        .into_iter()
        .filter(|(id, message, _)| {
            ![ALIVE, WANTED].contains(&message.kind.as_str()) || kept.contains(&Some(*id))
        })
        .partition(|(_, message, _)| message.kind == intake::PICTURE_SENT);
    let queued: Vec<_> = queued.into_iter().chain(parts).collect();
    let started = priory_runtime::clock::stopwatch();
    let mut rest = queued.as_slice();
    while !rest.is_empty() {
        // At least one batch a pass, so a slow log still moves the queue.
        if rest.len() < queued.len() && started.elapsed() >= FLUSH_FOR {
            break;
        }
        let (batch, after) = rest.split_at(batched(rest));
        rest = after;
        let messages: Vec<Message> = batch
            .iter()
            .map(|(_, message, _)| message.clone())
            .collect();
        match log.publish_all(OUTPUT, &messages) {
            Ok(()) => sent(db, batch.iter().map(|(id, _, _)| *id))?,
            Err(error) if unreachable(&*error) => return Err(error),
            // One at a time sends what comes before the message the log refuses, which then
            // waits with every message after it, so the log keeps the queue's order.
            Err(_) => {
                for (id, message, _) in batch {
                    log.publish(OUTPUT, message)?;
                    sent(db, [*id])?;
                }
            }
        }
    }
    Ok(())
}

/// How many messages of `queued` go in its first batch: at most `FLUSH` and `FLUSH_BYTES` of
/// them, and always the first, so one large message still goes.
fn batched(queued: &[(i64, Message, usize)]) -> usize {
    let mut bytes = 0;
    queued
        .iter()
        .take(FLUSH)
        .take_while(|(_, _, size)| {
            bytes += size;
            bytes <= FLUSH_BYTES
        })
        .count()
        .max(1)
}

/// Flushes until nothing is queued or the log fails, as `--once` does before it exits.
pub(crate) fn flush_all(db: &Connection, log: &dyn Log) -> Result<(), Error> {
    loop {
        flush(db, log)?;
        let left: i64 = db.query_row("SELECT count(*) FROM sends", [], |row| row.get(0))?;
        if left == 0 {
            return Ok(());
        }
    }
}

/// Deletes the queued messages `ids`, which the log holds now, in one transaction.
fn sent(db: &Connection, ids: impl IntoIterator<Item = i64>) -> rusqlite::Result<()> {
    let tx = db.unchecked_transaction()?;
    let mut delete = tx.prepare_cached("DELETE FROM sends WHERE id = ?1")?;
    for id in ids {
        delete.execute([id])?;
    }
    drop(delete);
    tx.commit()
}

#[cfg(test)]
mod reopened;

#[cfg(test)]
mod refusals;

#[cfg(test)]
mod tests {
    use super::*;

    use herdr_bus::Message;

    use priory_intake::intake::{
        RUNNER_ALIVE as ALIVE, TASK_CLAIMED as CLAIMED, TASK_HELD as HELD,
    };

    use serde_json::json;

    use crate::runners::tests::{Published, at};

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
    fn a_pictures_parts_go_after_every_other_queued_message() {
        let mut db = crate::state::memory();
        let tx = db.transaction().unwrap();
        let part = json!({ "runner": "a", "ask": 4, "n": 0, "sha256": "s", "part": 0, "parts": 1, "body": "" });
        let held = json!({ "key": "k", "runner": "a", "hold": "kept" });
        send(&tx, &stamped(intake::PICTURE_SENT, part, "picture/a/s/0")).unwrap();
        send(&tx, &Message::new(HELD, held)).unwrap();
        tx.commit().unwrap();

        let log = Published::default();
        flush(&db, &log).unwrap();

        let kinds: Vec<_> = log
            .0
            .borrow()
            .iter()
            .map(|message| message.kind.clone())
            .collect();
        assert_eq!(kinds, [HELD, intake::PICTURE_SENT]);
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

    /// A log that keeps what it is given and each call, refuses the message `refused`, and
    /// answers nothing while `down` holds.
    #[derive(Default)]
    struct Batched {
        published: std::cell::RefCell<Vec<Message>>,
        calls: std::cell::RefCell<Vec<(&'static str, usize)>>,
        refused: Option<Uuid>,
        down: bool,
    }

    impl Batched {
        fn take(&self, call: &'static str, messages: &[Message]) -> priory_intake::log::Result<()> {
            self.calls.borrow_mut().push((call, messages.len()));
            if self.down {
                return Err(Box::new(priory_intake::log::Unreachable("down".to_owned())));
            }
            if messages
                .iter()
                .any(|message| Some(message.id) == self.refused)
            {
                return Err("the log refuses it".into());
            }
            self.published.borrow_mut().extend_from_slice(messages);
            Ok(())
        }
    }

    impl Log for Batched {
        fn declare(&self, _: &herdr_bus::Output) -> priory_intake::log::Result<()> {
            Ok(())
        }
        fn publish(
            &self,
            _: &str,
            message: &Message,
        ) -> priory_intake::log::Result<herdr_bus::Seq> {
            self.take("publish", std::slice::from_ref(message))?;
            Ok(herdr_bus::Seq(0))
        }
        fn publish_all(&self, _: &str, messages: &[Message]) -> priory_intake::log::Result<()> {
            self.take("publish_all", messages)
        }
        fn message(&self, _: herdr_bus::Seq) -> priory_intake::log::Result<herdr_bus::Stored> {
            unimplemented!()
        }
        fn messages(
            &self,
            _: &str,
            _: Option<herdr_bus::Seq>,
            _: usize,
        ) -> priory_intake::log::Result<Vec<herdr_bus::Stored>> {
            unimplemented!()
        }
        fn read(
            &self,
            _: &str,
            _: &str,
            _: usize,
        ) -> priory_intake::log::Result<Vec<priory_intake::log::Delivery>> {
            unimplemented!()
        }
        fn ack(&self, _: &str, _: &priory_intake::log::Delivery) -> priory_intake::log::Result<()> {
            unimplemented!()
        }
        fn backlog(&self, _: &str) -> priory_intake::log::Result<Vec<(String, u64)>> {
            unimplemented!()
        }
    }

    /// A state that queued `count` held messages, and their ids in order.
    fn queued(count: usize) -> (Connection, Vec<Uuid>) {
        let mut db = crate::state::memory();
        let tx = db.transaction().unwrap();
        let ids = (0..count)
            .map(|at| {
                let held = json!({ "key": format!("k{at}"), "runner": "a", "hold": "kept" });
                let message = Message::new(HELD, held);
                send(&tx, &message).unwrap();
                message.id
            })
            .collect();
        tx.commit().unwrap();
        (db, ids)
    }

    fn left(db: &Connection) -> i64 {
        db.query_row("SELECT count(*) FROM sends", [], |row| row.get(0))
            .unwrap()
    }

    #[test]
    fn a_flush_of_20_messages_costs_one_call_on_the_log() {
        let (db, ids) = queued(20);
        let log = Batched::default();

        flush(&db, &log).unwrap();

        assert_eq!(*log.calls.borrow(), [("publish_all", 20)]);
        let published: Vec<_> = log.published.borrow().iter().map(|m| m.id).collect();
        assert_eq!(published, ids);
        assert_eq!(left(&db), 0);
    }

    #[test]
    fn a_long_queue_goes_in_order_in_batches_of_100() {
        let (db, ids) = queued(250);
        let log = Batched::default();

        flush(&db, &log).unwrap();

        let calls = log.calls.borrow().clone();
        assert_eq!(
            calls,
            [
                ("publish_all", 100),
                ("publish_all", 100),
                ("publish_all", 50)
            ]
        );
        let published: Vec<_> = log.published.borrow().iter().map(|m| m.id).collect();
        assert_eq!(published, ids);
    }

    #[test]
    fn a_message_the_log_refuses_waits_with_every_message_after_it() {
        let (db, ids) = queued(5);
        let log = Batched {
            refused: Some(ids[2]),
            ..Batched::default()
        };

        let flushed = flush(&db, &log);

        assert!(flushed.unwrap_err().to_string().contains("refuses"));
        let published: Vec<_> = log.published.borrow().iter().map(|m| m.id).collect();
        assert_eq!(published, [ids[0], ids[1]]);
        let waiting: Vec<String> = db
            .prepare("SELECT message FROM sends ORDER BY id")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(waiting.len(), 3);
        for (message, id) in waiting.iter().zip(&ids[2..]) {
            assert!(message.contains(&id.to_string()), "{message}");
        }
    }

    #[test]
    fn a_batch_holds_at_most_a_megabyte_but_always_one_message() {
        let mut db = crate::state::memory();
        let tx = db.transaction().unwrap();
        let body = |bytes: usize| json!({ "key": "k", "runner": "a", "body": "x".repeat(bytes) });
        send(&tx, &Message::new(HELD, body(2_000_000))).unwrap();
        for _ in 0..12 {
            send(&tx, &Message::new(HELD, body(200_000))).unwrap();
        }
        tx.commit().unwrap();
        let log = Batched::default();

        flush_all(&db, &log).unwrap();

        let calls = log.calls.borrow().clone();
        assert_eq!(
            calls,
            [
                ("publish_all", 1),
                ("publish_all", 5),
                ("publish_all", 5),
                ("publish_all", 2)
            ]
        );
        assert_eq!(left(&db), 0);
    }

    #[test]
    fn an_unreachable_log_keeps_every_message_queued_after_one_call() {
        let (db, _) = queued(5);
        let log = Batched {
            down: true,
            ..Batched::default()
        };

        let flushed = flush(&db, &log);

        assert!(priory_intake::log::unreachable(&*flushed.unwrap_err()));
        assert_eq!(*log.calls.borrow(), [("publish_all", 5)]);
        assert_eq!(left(&db), 5);
    }
}
