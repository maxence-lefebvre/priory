//! `priory log compact`: deletes the journal messages that every reader has read and that no fold
//! keeps any more, so the log stops growing with every journal write.
//!
//! The decision reads the log alone. It replays the log through the fold every runner runs, picks
//! the entries the carried keep dropped, the puts a later put replaced, and the refused and pruned
//! messages, then replays the log without them. It deletes only a set whose replay ends in the same
//! journal tables, keeps and clock, so a runner that reads the compacted log from the start folds
//! it as one that read the whole log did.

use std::collections::{BTreeMap, HashSet};
use std::fmt::Write;

use herdr_bus::{Seq, Stored};
use priory_factory::factory::Factory;
use priory_intake::intake::{JOURNAL_APPENDED, JOURNAL_PUT, OUTPUT};
use priory_intake::log::{self, compact::JOURNAL_TYPES};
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
    let bound = store
        .cursors(OUTPUT)
        .map_err(text)?
        .into_iter()
        .map(|(_, seq)| seq)
        .min();
    let messages = oldest_first(&*reader).map_err(text)?;
    let plan = decide(&messages, bound).map_err(|error| error.to_string())?;
    if dry_run || plan.doomed.is_empty() {
        return Ok(report(&plan, None));
    }
    let seqs: Vec<Seq> = plan.doomed.iter().map(|doomed| doomed.seq).collect();
    let deleted = store.delete_journal(OUTPUT, &seqs).map_err(text)?;
    Ok(report(&plan, Some(deleted)))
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

/// The messages of `log`, oldest first, to delete when every reader has read up to `bound`.
fn decide(log: &[Stored], bound: Option<Seq>) -> Result<Plan, String> {
    let Some(bound) = bound else {
        return Ok(Plan::default());
    };
    let full = replay(log, &HashSet::new())?;
    let want = tables(&full).map_err(|error| error.to_string())?;
    let mut candidates = Vec::new();
    for stored in log.iter().filter(|stored| stored.seq <= bound) {
        if dropped(&full, stored).map_err(|error| error.to_string())? {
            candidates.push(stored);
        }
    }
    let verifies = |count: usize| -> Result<bool, String> {
        let skip = candidates[..count]
            .iter()
            .map(|stored| stored.seq)
            .collect();
        Ok(tables(&replay(log, &skip)?).map_err(|error| error.to_string())? == want)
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
    })
}

/// A state in memory that read `log`, but for the messages at `skip`, as a runner folds journals.
fn replay(log: &[Stored], skip: &HashSet<Seq>) -> Result<Connection, String> {
    let mut db = crate::state::in_memory()?;
    let folded = (|| {
        let tx = db.transaction()?;
        for stored in log {
            let message = &stored.message;
            if skip.contains(&stored.seq) || crate::route::outsider(message) {
                continue;
            }
            if crate::journals::handle(&tx, message)?.is_none()
                && message.kind == "factory.task.requested"
            {
                crate::state::record(&tx, message, None, "ignored", None)?;
            }
        }
        crate::journals::prune(&tx)?;
        tx.commit()
    })();
    folded.map_err(|error| error.to_string())?;
    Ok(db)
}

/// Whether the fold of the whole log keeps nothing of the journal message `stored`: an entry the
/// keep dropped or a runner refused, a put a later one replaced, or any prune. False for every
/// other type.
fn dropped(db: &Connection, stored: &Stored) -> rusqlite::Result<bool> {
    let kind = stored.message.kind.as_str();
    let id = stored.message.id.to_string();
    let held = match kind {
        JOURNAL_APPENDED => "SELECT EXISTS (SELECT 1 FROM journal_entries WHERE id = ?1)",
        JOURNAL_PUT => "SELECT EXISTS (SELECT 1 FROM journal_documents WHERE id = ?1)",
        _ => return Ok(JOURNAL_TYPES.contains(&kind)),
    };
    db.query_row(held, [id], |row| row.get::<_, bool>(0))
        .map(|held| !held)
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
fn report(plan: &Plan, deleted: Option<usize>) -> String {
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
            "\nkept {} more that no fold keeps: without them the journal clock or a size check \
             would differ for a runner that reads the log from the start",
            plan.kept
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
    fn journal() -> Vec<Stored> {
        let mut messages = vec![
            Message::new(
                "factory.task.requested",
                json!({ "key": KEY, "trigger": "daily", "workflow": "w" }),
            )
            .time(at(0)),
            Message::new(TASK_CLAIMED, json!({ "task": KEY, "runner": "a" })).time(at(0)),
        ];
        for hour in 0..4 {
            messages.push(write(
                JOURNAL_APPENDED,
                "run",
                json!({ "hour": hour }),
                json!(2),
                hour,
            ));
        }
        messages.push(write(JOURNAL_PUT, "history", json!([1]), json!(2), 4));
        messages.push(write(JOURNAL_PUT, "history", json!([1, 2]), json!(2), 5));
        logged(messages)
    }

    fn seqs(plan: &Plan) -> Vec<i64> {
        plan.doomed.iter().map(|doomed| doomed.seq.0).collect()
    }

    fn folded(log: &[Stored], skip: &[i64]) -> Vec<String> {
        let skip = skip.iter().map(|seq| Seq(*seq)).collect();
        tables(&replay(log, &skip).unwrap()).unwrap()
    }

    #[test]
    fn compact_deletes_dropped_entries_and_replaced_puts_and_keeps_the_request_and_the_claim() {
        let log = journal();
        let plan = decide(&log, Some(Seq(8))).unwrap();
        // Seqs 3 and 4 are the entries keep 2 dropped, 7 the put that 8 replaced.
        assert_eq!(seqs(&plan), [3, 4, 7]);
        assert_eq!(plan.kept, 0);
        assert_eq!(folded(&log, &seqs(&plan)), folded(&log, &[]));
        let report = report(&plan, None);
        assert!(
            report.starts_with("would delete 3 journal messages")
                && report.contains("daily priory.journal.appended: 2,")
                && report.contains("daily priory.journal.put: 1,"),
            "{report}"
        );
    }

    #[test]
    fn compact_keeps_what_a_lagging_cursor_has_not_read_and_everything_without_a_cursor() {
        let log = journal();
        assert_eq!(seqs(&decide(&log, Some(Seq(3))).unwrap()), [3]);
        assert_eq!(
            seqs(&decide(&log, Some(Seq(2))).unwrap()),
            Vec::<i64>::new()
        );
        let none = decide(&log, None).unwrap();
        assert!(none.doomed.is_empty());
        assert!(report(&none, None).contains("nothing is deleted"));
    }

    #[test]
    fn compact_deletes_refused_writes_and_a_prune_a_later_write_overrides() {
        let mut messages: Vec<Message> = journal().into_iter().map(|s| s.message).collect();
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
        let log = logged(messages);
        let plan = decide(&log, Some(Seq(10))).unwrap();
        assert_eq!(seqs(&plan), [3, 4, 5, 6, 9]);
        assert_eq!(folded(&log, &seqs(&plan)), folded(&log, &[]));
    }

    #[test]
    fn compact_keeps_the_messages_that_move_a_journal_clock_that_trails_real_time() {
        // Weekly writes move the clock one day each, so it trails: without the first entry a new
        // runner's clock would start six days later.
        let log = logged(
            std::iter::once(
                Message::new(
                    "factory.task.requested",
                    json!({ "key": KEY, "trigger": "daily", "workflow": "w" }),
                )
                .time(at(0)),
            )
            .chain((0..4).map(|week| {
                write(
                    JOURNAL_APPENDED,
                    "run",
                    json!(week),
                    json!("2d"),
                    week * 7 * 24,
                )
            }))
            .collect(),
        );
        let full = folded(&log, &[]);
        assert_ne!(full, folded(&log, &[2]), "the clock differs without it");
        let plan = decide(&log, Some(Seq(5))).unwrap();
        assert_eq!((seqs(&plan), plan.kept), (Vec::new(), 1));
        assert!(report(&plan, None).contains("kept 1 more"));
    }
}
