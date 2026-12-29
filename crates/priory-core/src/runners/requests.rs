//! Requests read from the log: posting, claiming, settling and offering them to this runner.

use super::{Error, Hold, Owned, owner, send, served, stamped, stored};
use crate::subjects::Standing;
use crate::trace::Trace;
use herdr_bus::Message;
use jiff::Timestamp;
use priory_factory::factory::Factory;
use priory_factory::filters::{self, Labels};
use priory_intake::intake::{self, ASK_POSTED as POSTED, TASK_CLAIMED as CLAIMED};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// Queues a post of each ask of this runner whose version moved past the one it posted last.
pub(super) fn post(tx: &Transaction, me: &str, now: Timestamp) -> rusqlite::Result<()> {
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
        let Some(mut listed) = crate::listing::ask(tx, ask)? else {
            continue;
        };
        // The post carries the plan once, beside the listing, and each picture's hash, not its
        // address on this server or its bytes.
        let pictures = super::pictures::posted(&listed);
        if let Some(listed) = listed.as_object_mut() {
            listed.remove("plan_file");
            listed.remove("pictures");
        }
        // Only an open ask carries its plan, so a closed one does not resend up to 128 KB.
        let mut plan_file = if listed["state"] == "open" {
            crate::listing::ask_plan(tx, ask)?
        } else {
            Value::Null
        };
        if let Some(plan_file) = plan_file.as_object_mut() {
            plan_file.remove("pictures");
        }
        let mut data = json!({
            "runner": me, "ask": ask, "version": version, "kind": kind, "listed": listed,
            "plan_file": plan_file,
        });
        if let Some(pictures) = pictures {
            data["pictures"] = pictures;
        }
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
pub(super) fn requested(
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
    // A picked request is the picking runner's: its pool's items and checks are there. One whose
    // key moved here since is this runner's to route.
    if message.data["picked"] == true
        && let Some(picker) = message.data["runner"].as_str()
        && Some(picker) != trace.runner.as_deref()
        && !(held_here(owner(tx, &key)?) && moved_here(tx, &key, &message.id.to_string())?)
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
/// and branches its tasks work on. A view-only machine keeps every runner's.
pub(crate) fn posted(tx: &Transaction, message: &Message, trace: &Trace) -> rusqlite::Result<()> {
    let Some(runner) = message.data["runner"].as_str().filter(|runner| {
        trace.factory.runners.len() > 1
            && trace.runner.as_deref() != Some(*runner)
            && trace.factory.runners.contains_key(*runner)
    }) else {
        return Ok(());
    };
    tx.execute("DELETE FROM postings WHERE runner = ?1", [runner])?;
    let watches = message.data["watches"].as_array().into_iter().flatten();
    // A comment's request never goes to a task that only waits on the pull request.
    let worked = watches.filter(|watch| watch["only_waits"] != true);
    for resource in worked.filter_map(|watch| watch["resource"].as_str()) {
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

/// Whether `key` came here for its request `request` by an owner's consent to a move.
fn moved_here(tx: &Transaction, key: &str, request: &str) -> rusqlite::Result<bool> {
    tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM claims JOIN inbox ON inbox.seq = claims.won
           WHERE claims.key = ?1 AND claims.request = ?2
             AND json_extract(inbox.data, '$.offer') IS NOT NULL)",
        [key, request],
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
pub(super) const UNACCEPTED: &str = "unaccepted";

/// The inbox rows of the unaccepted requests whose key no runner holds.
/// Its users order by `+seq`, so SQLite reads the partial index `inbox_unaccepted` and not the whole inbox.
macro_rules! unheld {
    () => {
        "outcome = 'unaccepted' AND NOT EXISTS (SELECT 1 FROM claims
           WHERE claims.key = inbox.subject AND claims.hold != 'ended')"
    };
}

/// The inbox rows of the first unaccepted request of each key that no runner holds.
pub(super) const WAITING: &str = concat!(
    unheld!(),
    " AND seq = (SELECT min(seq) FROM inbox AS first
        WHERE first.subject = inbox.subject AND first.outcome = 'unaccepted')"
);

/// The unaccepted requests whose key runner `?1` holds, oldest first.
pub(super) const OWN: &str =
    "SELECT id FROM inbox WHERE outcome = 'unaccepted' AND EXISTS (SELECT 1 FROM claims
       WHERE claims.key = inbox.subject AND claims.hold != 'ended' AND claims.runner = ?1)
     ORDER BY +seq";

/// The unaccepted requests of the keys no runner holds, oldest first.
pub(super) const UNHELD: &str = concat!(
    "SELECT id, subject, data FROM inbox WHERE ",
    unheld!(),
    " ORDER BY +seq"
);

/// The created requests of the tasks runner `?1` should claim, with `?2` the lead trigger.
// CROSS JOIN reads tasks first: with no statistics, SQLite walked all of `inbox_by_task`.
pub(super) const UNCLAIMED: &str = "SELECT tasks.key, inbox.id, tasks.generation,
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
    refused_by(
        runner,
        &factory.runners.get(runner)?.value.filters,
        labels,
        at,
    )
}

/// Why `filters`, runner `runner`'s, keep a task with `labels` off it at `at`, if they do.
pub(crate) fn refused_by(
    runner: &str,
    filters: &[filters::Filter],
    labels: &Labels,
    at: Timestamp,
) -> Option<String> {
    let refused = filters::accepts(filters, labels, at).err()?;
    let until = refused
        .until
        .map(|until| {
            format!(
                " until {}",
                filters::when(until, at, &filters::zone(filters))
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
pub(super) fn unaccepted(factory: &Factory, requests: &[Labels], at: Timestamp) -> String {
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
pub(super) fn offer(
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

#[cfg(test)]
mod tests {
    use super::*;

    use jiff::Timestamp;

    use priory_factory::filters::Labels;

    use uuid::Uuid;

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
}
