//! What this runner publishes: stamped messages, the minute tick, adoption and the flush.

use super::{
    Error, HOLDER, Hold, IDS, Said, UNCLAIMED, abbots, carried, costs, hold, post, posts, reports,
    settled, stories, wants,
};
use herdr_bus::Message;
use jiff::{SignedDuration, Timestamp};
use priory_factory::factory::Factory;
use priory_intake::intake::{
    self, OUTPUT, RUNNER_ALIVE as ALIVE, RUNNER_WANTED as WANTED, TASK_CLAIMED as CLAIMED,
    TASK_HELD as HELD,
};
use priory_intake::log::Log;
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::{Value, json};
use uuid::Uuid;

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
            json!({
                "runner": me, "jam": crate::jam::open(&tx)?, "features": [carried::FEATURE],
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
               told_says.published
             FROM claims JOIN tasks ON tasks.id = {HOLDER}
               LEFT JOIN claim_holds AS said ON said.key = claims.key
               LEFT JOIN held_states AS told ON told.key = claims.key AND told.runner = ?1
               LEFT JOIN claim_says AS told_says ON told_says.key = claims.key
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
        {
            continue;
        }
        let spec = spec.unwrap_or(Value::Null);
        let mut held = json!({
            "key": key, "runner": me, "hold": hold.as_str(), "generation": generation, "spec": spec,
            "state": said.state, "step": said.step, "changed": said.changed, "says": says,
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
            "INSERT INTO claim_says (key, published) VALUES (?1, ?2)
             ON CONFLICT (key) DO UPDATE SET published = excluded.published",
            params![key, says.to_string()],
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
    super::pictures::pace(&tx, me, Timestamp::now())?;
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

/// Publishes the queued messages, oldest first, with a picture's parts after every other one, but
/// only the newest alive message and the newest want: a lease runs from the last alive message, so a runner back from a long cut sends one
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
    let (parts, queued): (Vec<_>, Vec<_>) = queued
        .into_iter()
        .partition(|(_, message)| message.kind == intake::PICTURE_SENT);
    for (id, message) in queued {
        if [ALIVE, WANTED].contains(&message.kind.as_str()) && !kept.contains(&Some(id)) {
            continue;
        }
        log.publish(OUTPUT, &message)?;
        db.execute("DELETE FROM sends WHERE id = ?1", [id])?;
    }
    // A tick's few parts go together, in one round trip on a distant log.
    let (ids, parts): (Vec<i64>, Vec<Message>) = parts.into_iter().unzip();
    if !parts.is_empty() {
        log.publish_all(OUTPUT, &parts)?;
        for id in ids {
            db.execute("DELETE FROM sends WHERE id = ?1", [id])?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod reopened;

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
}
