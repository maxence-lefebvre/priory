//! What every runner does with a journal message it reads from the log: it applies or refuses it,
//! in log order.

use super::Write;
use super::clock::advance;
use super::limits::{kept_in, requested};
use super::prune::prune_one;
use super::read::journal_rows;
use herdr_bus::Message;
use priory_factory::factory::Keep;
use priory_intake::intake::{JOURNAL_APPENDED, JOURNAL_COUNTED, JOURNAL_PRUNED, JOURNAL_PUT};
use rusqlite::{Connection, Transaction, params};
use serde_json::Value;

/// Handles a journal message read from the log: applies its entry, document or prune, or refuses
/// it. `None` for any other message.
pub(crate) fn handle(tx: &Transaction, message: &Message) -> rusqlite::Result<Option<()>> {
    if ![
        JOURNAL_APPENDED,
        JOURNAL_PUT,
        JOURNAL_PRUNED,
        JOURNAL_COUNTED,
    ]
    .contains(&message.kind.as_str())
    {
        return Ok(None);
    }
    let id = message.id.to_string();
    fold(
        tx,
        &id,
        &message.kind,
        message.time,
        &message.data,
        None,
        |outcome| crate::state::record(tx, message, None, outcome, None),
    )
    .map(Some)
}

/// What every runner does with the journal message `id` at its place in the log, before inbox
/// position `before` when given: it applies or refuses it, then records the outcome with `record`,
/// which returns the message's inbox position. Every decision reads the message and the log before
/// it alone, never this runner's factory or clock.
fn fold(
    tx: &Transaction,
    id: &str,
    kind: &str,
    time: jiff::Timestamp,
    data: &Value,
    before: Option<i64>,
    record: impl FnOnce(&str) -> rusqlite::Result<i64>,
) -> rusqlite::Result<()> {
    // Anyone can publish on the log, so a malformed or foreign message is refused, never fatal.
    let keep = data.get("keep").map(Keep::parse);
    if kind == JOURNAL_PRUNED {
        let text = |field: &str| data[field].as_str().filter(|text| !text.trim().is_empty());
        let cutoff = data.get("before").map(|time| {
            time.as_str()
                .and_then(|time| time.parse::<jiff::Timestamp>().ok())
        });
        let (Some(trigger), Some(_), None | Some(Some(_))) =
            (text("trigger"), text("person"), cutoff)
        else {
            return record("refused").map(drop);
        };
        if matches!(keep, Some(None)) {
            return record("refused").map(drop);
        }
        if let Some(Some(cutoff)) = cutoff {
            tx.execute(
                "DELETE FROM journal_entries WHERE trigger = ?1 AND seq IS NOT NULL AND at < ?2",
                params![trigger, cutoff.as_millisecond()],
            )?;
        }
        settle(tx, trigger, keep.flatten(), time, before)?;
        return record("noted").map(drop);
    }
    if kind == JOURNAL_COUNTED {
        return counted(tx, data, before, record);
    }
    let write = Write::of(id, kind, time, data);
    // Pruned first, so the size check sees the entries every runner still holds here.
    prune_one(tx, write.journal)?;
    if matches!(keep, Some(None)) || !write.applies(tx, before)? {
        record("refused")?;
        return write.forget_own(tx);
    }
    let seq = record("noted")?;
    write.apply(tx, seq)?;
    settle(tx, write.journal, keep.flatten(), time, before)
}

/// Adds one to the count of the entry a `priory.journal.counted` message names, when a task its
/// trigger requested sent it and the entry is in the task's journal, or refuses it.
fn counted(
    tx: &Transaction,
    data: &Value,
    before: Option<i64>,
    record: impl FnOnce(&str) -> rusqlite::Result<i64>,
) -> rusqlite::Result<()> {
    let text = |field: &str| data[field].as_str().unwrap_or_default();
    let (trigger, task, entry) = (text("trigger"), text("task"), text("entry"));
    let journal = data["journal"].as_str().unwrap_or(trigger);
    let applies = !trigger.is_empty()
        && !task.is_empty()
        && requested(tx, task, trigger, before)?
        && kept_in(tx, task, trigger, journal, before)?;
    if !applies {
        return record("refused").map(drop);
    }
    let bumped = tx.execute(
        "INSERT INTO journal_counts (entry, again)
         SELECT id, 1 FROM journal_entries WHERE id = ?1 AND trigger = ?2 AND seq IS NOT NULL
         ON CONFLICT (entry) DO UPDATE SET again = again + 1",
        params![entry, journal],
    )?;
    record(if bumped == 0 { "refused" } else { "noted" }).map(drop)
}

/// After a message of trigger `trigger` applied, before inbox position `before` when given: keeps
/// the `keep` it carried as the trigger's, moves the journal clock to its `time`, and prunes the
/// trigger's entries.
fn settle(
    tx: &Connection,
    trigger: &str,
    keep: Option<Keep>,
    time: jiff::Timestamp,
    before: Option<i64>,
) -> rusqlite::Result<()> {
    if let Some(keep) = keep {
        tx.execute(
            "INSERT INTO journal_keeps (trigger, keep) VALUES (?1, ?2)
             ON CONFLICT (trigger) DO UPDATE SET keep = excluded.keep",
            params![trigger, keep.to_value().to_string()],
        )?;
    }
    advance(tx, time, before)?;
    prune_one(tx, trigger).map(drop)
}

/// Applies, in log order, the journal messages a daemon older than journals recorded in the inbox
/// without reading them, as `handle` would have when it read each.
pub(crate) fn backfill(tx: &Transaction) -> rusqlite::Result<()> {
    for (seq, id, kind, time, data) in journal_rows(tx, false)? {
        let data: Value = serde_json::from_str(&data).unwrap_or_default();
        let time = time.parse().unwrap_or_default();
        fold(tx, &id, &kind, time, &data, Some(seq), |outcome| {
            tx.execute(
                "UPDATE inbox SET outcome = ?2 WHERE seq = ?1",
                params![seq, outcome],
            )?;
            Ok(seq)
        })?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::journals::entries;
    use crate::journals::fixtures::fold;
    use crate::journals::fixtures::*;
    use serde_json::json;

    #[test]
    fn an_import_applies_on_a_runner_with_no_request_and_a_write_with_neither_task_nor_person_does_not()
     {
        let imported = |person: Option<&str>, body: &str| {
            let mut message = written(JOURNAL_APPENDED, "run", json!({ "line": body }));
            let data = message.data.as_object_mut().unwrap();
            data.remove("task");
            data["runner"] = Value::Null;
            if let Some(person) = person {
                data.insert("person".to_owned(), json!(person));
            }
            message
        };
        let log = [
            imported(Some("a-person"), "1"),
            imported(None, "anon"),
            imported(Some("a-person"), "2"),
        ];
        let mut later = crate::state::memory();
        fold(&mut later, &log);
        let read = entries(&later, "daily", None, None, None).unwrap().unwrap();
        let lines: Vec<&Value> = read["entries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| &e["body"]["line"])
            .collect();
        assert_eq!(lines, [&json!("1"), &json!("2")]);
    }

    #[test]
    fn runners_that_append_near_the_limit_at_once_and_one_that_reads_the_log_later_keep_equal_tables()
     {
        let factory = factory();
        let (mut a, mut b) = (runner("daily"), runner("daily"));
        let mut log = vec![request("daily")];
        // Room for one of two 15,000-byte entries.
        let fill = filled(20_000);
        fold(&mut a, &fill);
        fold(&mut b, &fill);
        log.extend(fill);
        let entry = json!({ "kind": "run", "body": sized(15_000) });
        let from_a = own(&mut a, &factory, "journal_append", entry.clone());
        let from_b = own(&mut b, &factory, "journal_append", entry.clone());
        let (refused, _) = call(&mut a, &factory, "journal_append", entry);
        assert!(
            refused.is_err_and(|why| why.contains("holds at most 8 MB")),
            "a's own entry on its way counts for a's next write"
        );
        // b's entry reaches the log first, while a's still waits on a.
        let tail = [from_b.clone(), from_a];
        fold(&mut a, &tail);
        fold(&mut b, &tail);
        log.extend(tail);
        let mut later = crate::state::memory();
        fold(&mut later, &log);

        assert_eq!(tables(&a), tables(&b));
        assert_eq!(tables(&a), tables(&later));
        assert_eq!(tables(&a).0, [from_b.id.to_string()]);
        let waiting: i64 = a
            .query_row(
                "SELECT count(*) FROM journal_entries WHERE seq IS NULL",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(waiting, 0, "a's refused entry left its tables");
    }

    #[test]
    fn a_refused_own_put_keeps_the_version_every_runner_holds_and_a_put_applied_meanwhile() {
        let factory = factory();
        let mut a = runner("daily");
        fold(&mut a, &[written(JOURNAL_PUT, "history", json!("v1"))]);
        let big = json!({ "name": "history", "body": sized(150_000) });
        let from_a = own(&mut a, &factory, "journal_put", big);
        assert_eq!(document(&a, "history").as_str().unwrap().len(), 149_998);

        // Before a's put reaches the log, b fills the journal and puts its own version.
        let mut from_b = filled(100_000);
        from_b.push(written(JOURNAL_PUT, "history", json!("v3")));
        fold(&mut a, &from_b);
        assert_eq!(
            document(&a, "history").as_str().unwrap().len(),
            149_998,
            "a's own later put still stands in"
        );
        fold(&mut a, &[from_a]);
        assert_eq!(document(&a, "history"), "v3");
    }

    #[test]
    fn a_second_own_put_stands_in_until_the_log_has_it_too() {
        let factory = factory();
        let mut a = runner("daily");
        let first = own(
            &mut a,
            &factory,
            "journal_put",
            json!({ "name": "history", "body": 1 }),
        );
        let second = own(
            &mut a,
            &factory,
            "journal_put",
            json!({ "name": "history", "body": 2 }),
        );
        assert_eq!(document(&a, "history"), 2);
        fold(&mut a, &[first]);
        assert_eq!(document(&a, "history"), 2);
        fold(&mut a, &[second]);
        assert_eq!(document(&a, "history"), 2);
        let pending: i64 = a
            .query_row("SELECT count(*) FROM journal_pending", [], |row| row.get(0))
            .unwrap();
        assert_eq!(pending, 0);
    }

    #[test]
    fn a_message_for_a_task_no_trigger_of_its_own_requested_reaches_no_journal() {
        let mut a = crate::state::memory();
        let mut other = written(JOURNAL_APPENDED, "run", json!(1));
        other.data["trigger"] = json!("weekly");
        // A request the log holds only after a write comes too late for it.
        let early = written(JOURNAL_APPENDED, "run", json!(2));
        fold(&mut a, &[other, early, request("daily")]);
        fold(&mut a, &[written(JOURNAL_APPENDED, "run", json!(3))]);
        assert_eq!(tables(&a).0.len(), 1);
        let read = entries(&a, "daily", None, None, None).unwrap().unwrap();
        assert_eq!(read["entries"][0]["body"], 3);
        assert_eq!(
            entries(&a, "weekly", None, None, None).unwrap().unwrap()["entries"],
            json!([])
        );
    }

    #[test]
    fn runners_whose_factories_keep_differently_fold_a_log_near_the_limit_into_equal_tables() {
        // a's factory keeps one entry; b's keeps the default 90 days.
        let (one, default) = (factory_with("one", "[journal]\nkeep = 1\n"), factory());
        let (mut a, mut b) = (runner("daily"), runner("daily"));
        let mut log = vec![request("daily")];
        // Room for one of two 15,000-byte entries, unless the first is pruned.
        let fill = filled(20_000);
        fold(&mut a, &fill);
        fold(&mut b, &fill);
        log.extend(fill);
        let entry = json!({ "kind": "run", "body": sized(15_000) });
        let from_b = own(&mut b, &default, "journal_append", entry.clone());
        let from_a = own(&mut a, &one, "journal_append", entry);
        let tail = [from_b.clone(), from_a.clone()];
        fold(&mut a, &tail);
        fold(&mut b, &tail);
        log.extend(tail.clone());
        let mut later = crate::state::memory();
        fold(&mut later, &log);

        assert_eq!(tables(&a), tables(&b));
        assert_eq!(tables(&a), tables(&later));
        // b's entry came first and carried 90 days, so a's entry found no room on any runner, even
        // on a, whose own factory would have pruned b's to make it.
        assert_eq!(tables(&a).0, [from_b.id.to_string()]);
        let outcome = |id: &Message| -> String {
            a.query_row(
                "SELECT outcome FROM inbox WHERE id = ?1",
                [id.id.to_string()],
                |row| row.get(0),
            )
            .unwrap()
        };
        assert_eq!(
            (outcome(&from_b), outcome(&from_a)),
            ("noted".to_owned(), "refused".to_owned())
        );
    }

    #[test]
    fn an_entry_read_from_the_log_moves_the_revision_on_another_runner_and_on_its_writer() {
        let factory = factory();
        let revision = |db: &Connection| -> i64 {
            db.query_row("SELECT value FROM revision", [], |row| row.get(0))
                .unwrap()
        };
        let mut writer = runner("daily");
        let said = own(
            &mut writer,
            &factory,
            "journal_append",
            json!({ "kind": "said", "body": "Sent the report." }),
        );
        let mut other = runner("daily");
        let mut viewer = crate::state::memory();
        let before = [revision(&writer), revision(&other), revision(&viewer)];

        for db in [&mut writer, &mut other, &mut viewer] {
            fold(db, std::slice::from_ref(&said));
        }

        // The inbox row `record` writes in the same transaction moves it.
        let after = [revision(&writer), revision(&other), revision(&viewer)];
        assert!(
            before.iter().zip(&after).all(|(b, a)| a > b),
            "{before:?} {after:?}"
        );
        let seq: Option<i64> = writer
            .query_row("SELECT seq FROM journal_entries", [], |row| row.get(0))
            .unwrap();
        assert!(seq.is_some());
    }
}
