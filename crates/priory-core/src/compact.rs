//! `priory log compact`: deletes the journal messages that every reader has read and that no fold
//! keeps any more, so the log stops growing with every journal write.
//!
//! The decision reads the log alone. It replays the log through the routing every daemon runs,
//! picks the entries that applied and that the carried keep dropped since, and the puts a later put
//! of the same document replaced, then replays the log without them. It deletes only a set whose
//! replay ends in the same journal tables, keeps and clock, so a runner that reads the compacted
//! log from the start folds it as one that read the whole log did. It never deletes a refused
//! write, a prune, or the last message of a trigger that carried a keep.

use std::collections::{BTreeMap, HashSet};
use std::fmt::Write;

use herdr_bus::{Seq, Stored};
use priory_factory::factory::Factory;
use priory_intake::intake::{JOURNAL_APPENDED, JOURNAL_PUT, OUTPUT};
use priory_intake::log;
use priory_intake::log::sql::{GATEWAY_CONSUMER, INTAKE_CONSUMER};
use rusqlite::Connection;

/// How many messages one page of the log holds as compact reads it.
const PAGE: usize = 500;

/// What a compaction deletes, and how many candidates it keeps.
#[derive(Debug, Default)]
struct Plan {
    /// The lowest cursor on the log, if any reader has one.
    bound: Option<Seq>,
    doomed: Vec<Doomed>,
    /// Candidates a replay without them would fold into other tables.
    kept: usize,
    /// The journal messages no fold keeps past `bound` and up to the next reader's cursor.
    held: usize,
}

#[derive(Debug)]
struct Doomed {
    seq: Seq,
    trigger: String,
    kind: String,
    bytes: usize,
}

/// `priory log compact`: plans the compaction of `factory`'s log, deletes it unless `dry_run`,
/// and returns what it deleted, or would, per trigger and type.
pub fn compact(factory: &Factory, dry_run: bool) -> Result<String, String> {
    let text = |error: log::Error| error.to_string();
    let reader = log::open(factory.log()).map_err(text)?;
    let store = log::open_compact(factory.log()).map_err(text)?;
    let mut cursors = store.cursors(OUTPUT).map_err(text)?;
    let unread = unread(factory, &cursors);
    if !unread.is_empty() {
        return Err(format!(
            "{} has no cursor on the log yet, so compact cannot tell what it has read: \
             start its daemon and run compact once it has read the log",
            unread.join(", ")
        ));
    }
    cursors.sort_by_key(|(_, seq)| *seq);
    let bound = cursors.first().map(|(_, seq)| *seq);
    let next = cursors.get(1).map(|(_, seq)| *seq);
    let messages = oldest_first(&*reader).map_err(text)?;
    let plan = decide(factory, &messages, bound, next)?;
    let lowest = cursors.first().map(|(consumer, _)| consumer.as_str());
    if dry_run || plan.doomed.is_empty() {
        return Ok(report(&plan, None, lowest));
    }
    let seqs: Vec<Seq> = plan.doomed.iter().map(|doomed| doomed.seq).collect();
    let deleted = store.delete_journal(OUTPUT, &seqs).map_err(text)?;
    Ok(report(&plan, Some(deleted), lowest))
}

/// `priory log retire`: removes `consumer`'s cursor on `output`, the factory's when `None`, so
/// compaction no longer waits for a reader that will never return. It refuses a consumer the
/// factory configures, the intake's and the gateway's, and that of a daemon or a view-only daemon
/// of `home`, whose start waits until it returns.
pub fn retire(
    factory: &Factory,
    home: &std::path::Path,
    consumer: &str,
    output: Option<&str>,
) -> Result<String, String> {
    let output = output.unwrap_or(OUTPUT);
    if daemons(factory).iter().any(|daemon| daemon == consumer) {
        return Err(format!(
            "{consumer} is the consumer of a runner the factory configures, so its daemon reads \
             the log as it: remove that runner's file from runners/ first"
        ));
    }
    if [INTAKE_CONSUMER, GATEWAY_CONSUMER].contains(&consumer) {
        return Err(format!(
            "{consumer} is the intake's or the gateway's consumer, which every factory keeps"
        ));
    }
    // Held until the cursor is gone, so a daemon cannot start between this check and the delete.
    let _stopped = match priory_runtime::slice::daemon(home) {
        priory_runtime::slice::Daemon::Stopped(lock) => lock,
        priory_runtime::slice::Daemon::Running => {
            let db = crate::state::open()?;
            let (local, viewing) =
                crate::runners::local_consumer(&db).map_err(|error| error.to_string())?;
            if local == consumer {
                let daemon = if viewing {
                    "view-only daemon"
                } else {
                    "daemon"
                };
                return Err(format!(
                    "the {daemon} of this PRIORY_HOME reads the log as {consumer}: stop it first"
                ));
            }
            None
        }
    };
    let text = |error: log::Error| error.to_string();
    let store = log::open_compact(factory.log()).map_err(text)?;
    let cursors = store.cursors(output).map_err(text)?;
    let Some(seq) = cursors
        .iter()
        .find(|(name, _)| name == consumer)
        .map(|(_, seq)| *seq)
    else {
        let names: Vec<&str> = cursors.iter().map(|(name, _)| name.as_str()).collect();
        return Err(format!(
            "{consumer} has no cursor on {output}; the consumers there are {}",
            names.join(", ")
        ));
    };
    if !store.retire(consumer, output).map_err(text)? {
        return Err(format!(
            "{consumer} has no cursor of its own on {output}, only a tap's"
        ));
    }
    let lowest = cursors
        .iter()
        .filter(|(name, _)| name != consumer)
        .map(|(_, seq)| *seq)
        .min();
    Ok(match lowest {
        Some(lowest) => format!(
            "retired {consumer} on {output}, whose cursor was at seq {}; the lowest cursor left \
             is at seq {}",
            seq.0, lowest.0
        ),
        None => format!(
            "retired {consumer} on {output}, whose cursor was at seq {}; no cursor is left",
            seq.0
        ),
    })
}

/// The consumer of each daemon `factory` runs.
fn daemons(factory: &Factory) -> Vec<String> {
    if factory.runners.len() < 2 {
        vec![crate::runners::consumer(None)]
    } else {
        factory
            .runners
            .keys()
            .map(|runner| crate::runners::consumer(Some(runner)))
            .collect()
    }
}

/// The consumer of each daemon `factory` runs that has no cursor on the log: a runner that has
/// not acknowledged a message yet, whose reads a bound from the other cursors would skip.
fn unread(factory: &Factory, cursors: &[(String, Seq)]) -> Vec<String> {
    daemons(factory)
        .into_iter()
        .filter(|daemon| !cursors.iter().any(|(consumer, _)| consumer == daemon))
        .collect()
}

/// Every message of the factory's output, oldest first.
fn oldest_first(reader: &dyn log::Log) -> log::Result<Vec<Stored>> {
    let mut messages = Vec::new();
    let mut before = None;
    loop {
        let page = reader.messages(OUTPUT, before, PAGE)?;
        let Some(oldest) = page.last() else {
            break;
        };
        before = Some(oldest.seq);
        messages.extend(page);
    }
    messages.reverse();
    Ok(messages)
}

/// The messages of `log`, oldest first, to delete when every reader has read up to `bound`, and
/// how many more the lowest reader holds back when the next one has read up to `next`.
fn decide(
    factory: &Factory,
    log: &[Stored],
    bound: Option<Seq>,
    next: Option<Seq>,
) -> Result<Plan, String> {
    let Some(bound) = bound else {
        return Ok(Plan::default());
    };
    let sql = |error: rusqlite::Error| error.to_string();
    let full = replay(factory, log, &HashSet::new())?;
    let want = tables(&full).map_err(sql)?;
    let dropped = dropped(&full).map_err(sql)?;
    let moved = moved(log);
    let droppable = |stored: &&Stored| {
        dropped.contains(&stored.message.id.to_string())
            && stored.message.data["trigger"]
                .as_str()
                .is_none_or(|trigger| !moved.contains(trigger))
    };
    let candidates: Vec<&Stored> = log
        .iter()
        .filter(|stored| stored.seq <= bound)
        .filter(droppable)
        .collect();
    let held = next.map_or(0, |next| {
        log.iter()
            .filter(|stored| stored.seq > bound && stored.seq <= next)
            .filter(droppable)
            .count()
    });
    if candidates.is_empty() {
        return Ok(Plan {
            bound: Some(bound),
            held,
            ..Plan::default()
        });
    }
    let verifies = |count: usize| -> Result<bool, String> {
        let skip = candidates[..count]
            .iter()
            .map(|stored| stored.seq)
            .collect();
        Ok(tables(&replay(factory, log, &skip)?).map_err(sql)? == want)
    };
    // The largest prefix, in log order, whose deletion folds into the same tables.
    let mut count = candidates.len();
    if !verifies(count)? {
        let (mut good, mut bad) = (0, count);
        while bad - good > 1 {
            let middle = (good + bad) / 2;
            if verifies(middle)? {
                good = middle;
            } else {
                bad = middle;
            }
        }
        count = good;
    }
    let doomed = candidates[..count]
        .iter()
        .map(|stored| Doomed {
            seq: stored.seq,
            trigger: stored.message.data["trigger"]
                .as_str()
                .unwrap_or("?")
                .to_owned(),
            kind: stored.message.kind.clone(),
            bytes: serde_json::to_string(&stored.message).map_or(0, |text| text.len()),
        })
        .collect();
    Ok(Plan {
        bound: Some(bound),
        doomed,
        kept: candidates.len() - count,
        held,
    })
}

/// The triggers that requested a task whose Linear issue moved to another team on `log`. Each
/// runner renames such a key only on the requests it did not accept, so runners may disagree on
/// which of these triggers' writes apply, and a replay as one runner cannot speak for the others.
fn moved(log: &[Stored]) -> HashSet<String> {
    let keys: Vec<String> = log
        .iter()
        .filter(|stored| {
            stored.message.kind == "linear.issue.updated"
                && stored.message.data["changed"]
                    .as_array()
                    .is_some_and(|changed| changed.iter().any(|field| field == "identifier"))
        })
        .filter_map(|stored| stored.message.data["previous_issue"].as_str())
        .map(|previous| format!("linear:{previous}"))
        .collect();
    log.iter()
        .filter(|stored| stored.message.kind == "factory.task.requested")
        .filter(|stored| {
            stored.message.data["key"].as_str().is_some_and(|key| {
                keys.iter().any(|moved| {
                    key == moved
                        || key
                            .strip_prefix(moved.as_str())
                            .is_some_and(|rest| rest.starts_with('.'))
                })
            })
        })
        .filter_map(|stored| stored.message.data["trigger"].as_str().map(str::to_owned))
        .collect()
}

/// A state in memory that read `log`, but for the messages at `skip`, through the routing a
/// daemon runs on each message it reads, as the factory's first runner when it has several.
fn replay(factory: &Factory, log: &[Stored], skip: &HashSet<Seq>) -> Result<Connection, String> {
    let trace = crate::trace::Trace {
        factory,
        revision: None,
        machine: None,
        runner: (factory.runners.len() > 1)
            .then(|| factory.runners.keys().next().cloned())
            .flatten(),
        usage: |_, _| None,
    };
    let mut db = crate::state::in_memory()?;
    let tx = db.transaction().map_err(|error| error.to_string())?;
    for stored in log.iter().filter(|stored| !skip.contains(&stored.seq)) {
        crate::state::handle_in(&tx, &stored.message, &trace, None)
            .map_err(|error| format!("replaying message {}: {error}", stored.seq.0))?;
    }
    crate::journals::prune(&tx).map_err(|error| error.to_string())?;
    tx.commit().map_err(|error| error.to_string())?;
    Ok(db)
}

/// The ids of the journal messages the whole log's fold applied and keeps nothing of: entries the
/// carried keep dropped since, and puts a later put of the same document replaced. A refused
/// write, a prune, and each trigger's last applied message that carried a keep never count.
fn dropped(db: &Connection) -> rusqlite::Result<HashSet<String>> {
    db.prepare(&format!(
        "SELECT id FROM inbox WHERE outcome = 'noted' AND type IN ('{JOURNAL_APPENDED}', '{JOURNAL_PUT}')
           AND id NOT IN (SELECT id FROM journal_entries)
           AND id NOT IN (SELECT id FROM journal_documents)
           AND seq NOT IN (SELECT max(seq) FROM inbox
                           WHERE outcome = 'noted' AND type LIKE 'priory.journal.%'
                             AND json_extract(data, '$.keep') IS NOT NULL
                           GROUP BY json_extract(data, '$.trigger'))"
    ))?
    .query_map([], |row| row.get(0))?
    .collect()
}

/// What every runner must agree on: the journal entries and documents but their local inbox
/// position, each trigger's carried keep, and the journal clock.
fn tables(db: &Connection) -> rusqlite::Result<Vec<String>> {
    let mut rows = Vec::new();
    for sql in [
        "SELECT json_array(id, trigger, kind, body, task, runner, written, at)
         FROM journal_entries WHERE seq IS NOT NULL ORDER BY id",
        "SELECT json_array(trigger, name, id, body, task, runner, written)
         FROM journal_documents ORDER BY trigger, name",
        "SELECT json_array(trigger, keep) FROM journal_keeps ORDER BY trigger",
        "SELECT json_array(at) FROM journal_clock",
    ] {
        let mut statement = db.prepare(sql)?;
        for row in statement.query_map([], |row| row.get::<_, String>(0))? {
            rows.push(row?);
        }
    }
    Ok(rows)
}

/// What `plan` deletes per trigger and type, as deleted when `deleted` is given.
fn report(plan: &Plan, deleted: Option<usize>, lowest: Option<&str>) -> String {
    let Some(bound) = plan.bound else {
        return "no reader has read the log yet, so nothing is deleted".to_owned();
    };
    let mut groups = BTreeMap::<(&str, &str), (usize, usize)>::new();
    for doomed in &plan.doomed {
        let group = groups.entry((&doomed.trigger, &doomed.kind)).or_default();
        group.0 += 1;
        group.1 += doomed.bytes;
    }
    let bytes: usize = plan.doomed.iter().map(|doomed| doomed.bytes).sum();
    let verb = if deleted.is_some() {
        "deleted"
    } else {
        "would delete"
    };
    let mut text = format!(
        "{verb} {} journal messages, {bytes} bytes, that every reader has read (up to seq {})",
        plan.doomed.len(),
        bound.0
    );
    for ((trigger, kind), (count, bytes)) in groups {
        let _ = write!(text, "\n  {trigger} {kind}: {count}, {bytes} bytes");
    }
    if let Some(deleted) = deleted.filter(|deleted| *deleted < plan.doomed.len()) {
        let _ = write!(
            text,
            "\n{} of them stayed: the log changed since compact read it, so run it again",
            plan.doomed.len() - deleted
        );
    }
    if plan.kept > 0 {
        let _ = write!(
            text,
            "\nkept {} more that no fold keeps: without them the journal clock would differ for a \
             runner that reads the log from the start",
            plan.kept
        );
    }
    if let Some(consumer) = lowest.filter(|_| plan.held > 0) {
        let _ = write!(
            text,
            "\n{consumer} holds back {} more: its cursor is the lowest, alone at seq {}. If no \
             daemon reads as {consumer} any more, run `priory log retire {consumer}`",
            plan.held, bound.0
        );
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use herdr_bus::Message;
    use priory_intake::intake::{JOURNAL_PRUNED, TASK_CLAIMED};
    use serde_json::{Value, json};

    const KEY: &str = "github:owner/repo#1";

    /// A factory of one runner, with the triggers `daily` and `weekly` and a workflow they start.
    fn factory() -> Factory {
        let thread = format!("{:?}", std::thread::current().id()).replace(['(', ')'], "");
        let dir =
            std::env::temp_dir().join(format!("priory-compact-{}-{thread}", std::process::id()));
        let trigger = "source = \"schedule\"\nrepo = \"owner/repo\"\nat = \"07:00\"\nworkflow = \"implement\"\n";
        for (path, text) in [
            ("factory.toml", "name = \"demo\"\n"),
            (
                "agents/implementer/agent.md",
                "+++\ndescription = \"Implements.\"\nharness = \"claude-code\"\n+++\n",
            ),
            (
                "workflows/implement.toml",
                "start = \"implement\"\n\n[[steps]]\nid = \"implement\"\ndecides = \"model\"\n\
                 agent = \"implementer\"\nprompt = \"Implement.\"\neffect = \"reversible\"\n\
                 next = { passed = \"done\", failed = \"stop\" }\n",
            ),
            ("triggers/daily.toml", trigger),
            ("triggers/weekly.toml", trigger),
        ] {
            let file = dir.join(path);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text).unwrap();
        }
        let factory = priory_factory::factory::load(&dir).0;
        assert!(factory.triggers.contains_key("daily"), "{dir:?}");
        factory
    }

    /// `hours` after a fixed start: a factory whose journal writes come hourly keeps a clock
    /// that tracks real time.
    fn at(hours: i64) -> jiff::Timestamp {
        jiff::Timestamp::from_second(1_790_000_000 + hours * 3_600).unwrap()
    }

    /// `messages` as the log stores them, from seq 1.
    fn logged(messages: Vec<Message>) -> Vec<Stored> {
        messages
            .into_iter()
            .zip(1..)
            .map(|(message, seq)| Stored {
                seq: Seq(seq),
                output: OUTPUT.to_owned(),
                published: message.time,
                message,
                request: None,
            })
            .collect()
    }

    /// Trigger `trigger`'s request of task `key`.
    fn request(key: &str, trigger: &str) -> Message {
        Message::new(
            "factory.task.requested",
            json!({ "key": key, "trigger": trigger, "workflow": "implement", "text": "t" }),
        )
        .subject(key.to_owned())
        .time(at(0))
    }

    /// A write of trigger `daily`'s task, at `hours`, that carries `keep`.
    fn write(kind: &str, label: &str, body: Value, keep: Value, hours: i64) -> Message {
        let field = if kind == JOURNAL_APPENDED {
            "kind"
        } else {
            "name"
        };
        Message::new(
            kind,
            json!({ "trigger": "daily", field: label, "body": body, "task": KEY,
                    "runner": "a", "keep": keep }),
        )
        .time(at(hours))
    }

    /// A request, a claim, four hourly entries that keep 2, and two puts of one document.
    fn journal() -> Vec<Message> {
        let mut messages = vec![
            request(KEY, "daily"),
            Message::new(TASK_CLAIMED, json!({ "task": KEY, "runner": "a" })).time(at(0)),
        ];
        for hour in 0..4 {
            let body = json!({ "hour": hour });
            messages.push(write(JOURNAL_APPENDED, "run", body, json!(2), hour));
        }
        messages.push(write(JOURNAL_PUT, "history", json!([1]), json!(2), 4));
        messages.push(write(JOURNAL_PUT, "history", json!([1, 2]), json!(2), 5));
        messages
    }

    fn seqs(plan: &Plan) -> Vec<i64> {
        plan.doomed.iter().map(|doomed| doomed.seq.0).collect()
    }

    fn folded(factory: &Factory, log: &[Stored], skip: &[i64]) -> Vec<String> {
        let skip = skip.iter().map(|seq| Seq(*seq)).collect();
        tables(&replay(factory, log, &skip).unwrap()).unwrap()
    }

    #[test]
    fn compact_deletes_dropped_entries_and_replaced_puts_and_keeps_the_request_and_the_claim() {
        let factory = factory();
        let log = logged(journal());
        let plan = decide(&factory, &log, Some(Seq(8)), None).unwrap();
        // Seqs 3 and 4 are the entries keep 2 dropped, 7 the put that 8 replaced.
        assert_eq!(seqs(&plan), [3, 4, 7]);
        assert_eq!(plan.kept, 0);
        assert_eq!(
            folded(&factory, &log, &seqs(&plan)),
            folded(&factory, &log, &[])
        );
        let report = report(&plan, None, None);
        assert!(
            report.starts_with("would delete 3 journal messages")
                && report.contains("daily priory.journal.appended: 2,")
                && report.contains("daily priory.journal.put: 1,"),
            "{report}"
        );
    }

    #[test]
    fn compact_keeps_what_a_lagging_cursor_has_not_read_and_refuses_a_runner_without_one() {
        let factory = factory();
        let log = logged(journal());
        assert_eq!(
            seqs(&decide(&factory, &log, Some(Seq(3)), None).unwrap()),
            [3]
        );
        let early = decide(&factory, &log, Some(Seq(2)), None).unwrap();
        assert_eq!(seqs(&early), Vec::<i64>::new());
        assert_eq!(unread(&factory, &[]), ["priory"]);
        let read = [("priory".to_owned(), Seq(3))];
        assert_eq!(unread(&factory, &read), Vec::<String>::new());
    }

    #[test]
    fn compact_never_deletes_a_refused_write_or_a_prune() {
        let mut messages = journal();
        // No request of this task by `weekly`, so every runner refuses it.
        let mut forged = write(JOURNAL_APPENDED, "run", json!("forged"), json!(2), 5);
        forged.data["trigger"] = json!("weekly");
        messages.insert(2, forged);
        messages.insert(
            3,
            Message::new(
                JOURNAL_PRUNED,
                json!({ "trigger": "daily", "person": "p", "keep": 3 }),
            )
            .time(at(0)),
        );
        let factory = factory();
        let log = logged(messages);
        let plan = decide(&factory, &log, Some(Seq(10)), None).unwrap();
        assert_eq!(seqs(&plan), [5, 6, 9]);
    }

    #[test]
    fn compact_leaves_every_write_of_a_trigger_whose_task_moved_linear_team() {
        let factory = factory();
        let other = "github:owner/repo#2";
        let mut messages = vec![request("linear:ENG-7", "daily"), request(other, "weekly")];
        let mut moved = Message::new(
            "linear.issue.updated",
            json!({ "issue": "OPS-3", "linear_id": "l-1", "team": "OPS", "state": "Todo",
                    "changed": ["identifier"], "previous_issue": "ENG-7", "description": null }),
        )
        .subject("OPS-3")
        .time(at(0));
        moved.data["description"] = json!(null);
        messages.push(moved);
        for (hour, key) in [
            (1, "linear:OPS-3"),
            (2, "linear:ENG-7"),
            (3, "linear:ENG-7"),
        ] {
            let mut entry = write(JOURNAL_APPENDED, "run", json!(hour), json!(1), hour);
            entry.data["task"] = json!(key);
            messages.push(entry);
        }
        for hour in [4, 5] {
            let mut entry = write(JOURNAL_APPENDED, "run", json!(hour), json!(1), hour);
            entry.data["trigger"] = json!("weekly");
            entry.data["task"] = json!(other);
            messages.push(entry);
        }
        let log = logged(messages);
        let plan = decide(&factory, &log, Some(Seq(8)), None).unwrap();
        // daily's entry at seq 5 is one keep 1 dropped, and stays: runners may disagree on daily.
        assert_eq!(seqs(&plan), [7], "only weekly's dropped entry goes");
        assert!(plan.doomed.iter().all(|doomed| doomed.trigger == "weekly"));
    }

    #[test]
    fn compact_keeps_the_last_message_that_carried_a_triggers_keep() {
        let factory = factory();
        let mut messages = vec![
            request(KEY, "daily"),
            request("github:owner/repo#2", "weekly"),
        ];
        messages.push(write(JOURNAL_APPENDED, "run", json!(0), json!("1h"), 0));
        for hour in 1..4 {
            let mut entry = write(JOURNAL_APPENDED, "run", json!(hour), json!(5), hour);
            entry.data["trigger"] = json!("weekly");
            entry.data["task"] = json!("github:owner/repo#2");
            messages.push(entry);
        }
        let log = logged(messages);
        let full = replay(&factory, &log, &HashSet::new()).unwrap();
        let kept: i64 = full
            .query_row(
                "SELECT count(*) FROM journal_entries WHERE trigger = 'daily'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(kept, 0, "the clock moved past daily's keep");
        let plan = decide(&factory, &log, Some(Seq(6)), None).unwrap();
        assert_eq!((seqs(&plan), plan.kept), (Vec::new(), 0));
    }

    #[test]
    fn compact_keeps_the_messages_that_move_a_journal_clock_that_trails_real_time() {
        // Weekly writes move the clock one day each, so it trails: without the first entry a new
        // runner's clock would start at the request's bound, three days later.
        let factory = factory();
        let mut messages = vec![request(KEY, "daily").time(at(48))];
        for week in 0..4 {
            messages.push(write(
                JOURNAL_APPENDED,
                "run",
                json!(week),
                json!("2d"),
                week * 7 * 24,
            ));
        }
        let log = logged(messages);
        let full = folded(&factory, &log, &[]);
        assert_ne!(
            full,
            folded(&factory, &log, &[2]),
            "the clock differs without it"
        );
        let plan = decide(&factory, &log, Some(Seq(5)), None).unwrap();
        assert_eq!((seqs(&plan), plan.kept), (Vec::new(), 1));
        assert!(report(&plan, None, None).contains("kept 1 more"));
    }
}
