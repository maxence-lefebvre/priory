//! A run's writes: `journal_append`, `journal_put` and `note` store the write for the caller's
//! journal and queue its message for the log, and an alert seen again queues a count.

use super::limits::{full, refused, used};
use super::{Caller, DIGEST, JOURNAL_LIMIT, Write, caller};
use crate::tools::Call;
use crate::trace::Trace;
use herdr_bus::Message;
use priory_intake::intake::{self, JOURNAL_APPENDED, JOURNAL_COUNTED, JOURNAL_PUT};
use rusqlite::{Connection, Transaction, TransactionBehavior, params};
use serde_json::{Value, json};

fn argument<'a>(call: &'a Call, name: &str) -> Result<&'a str, String> {
    call.arguments[name]
        .as_str()
        .ok_or_else(|| format!("{name} must be a string"))
}

/// `journal_append(kind, body)`, `journal_put(name, body)` and `note(text)`: stores the write for
/// the caller's journal and queues its message for the log. A note is an entry of kind `said` in an
/// abbot's journal.
pub(crate) fn write(
    db: &mut Connection,
    call: &Call,
    trace: &Trace,
) -> rusqlite::Result<Result<String, String>> {
    let note = call.tool == "note";
    let entry = note || call.tool == "journal_append";
    let label = match note {
        true => Ok("said"),
        false => argument(call, if entry { "kind" } else { "name" }),
    };
    let label = match label {
        Ok(label) => label.trim().to_owned(),
        Err(why) => return Ok(Err(why)),
    };
    let body = &call.arguments[if note { "text" } else { "body" }];
    if note && !body.is_string() {
        return Ok(Err("text must be a string".to_owned()));
    }
    if body.is_null() {
        return Ok(Err(
            "body must be a JSON value or a string of Markdown".to_owned()
        ));
    }
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let caller = match caller(&tx, &call.session, trace.factory)? {
        Ok(found) => found,
        Err(why) => return Ok(Err(why)),
    };
    if note && priory_factory::abbots::owner(trace.factory, &caller.trigger).is_none() {
        return Ok(Err(format!(
            "task {} belongs to no abbot, so it has no abbot's journal to note in: use journal_append",
            caller.key
        )));
    }
    let written = queue(&tx, trace, &caller, entry, &label, body)?;
    tx.commit()?;
    Ok(written)
}

/// Stores the entry of kind `label`, or the document named `label`, with `body` in the journal of
/// `caller`, and queues its message for the log, or says why not and stores nothing.
pub(crate) fn queue(
    tx: &Transaction,
    trace: &Trace,
    caller: &Caller,
    entry: bool,
    label: &str,
    body: &Value,
) -> rusqlite::Result<Result<String, String>> {
    let text = body.to_string();
    if let Some(why) = refused(entry, label, text.len()) {
        return Ok(Err(why));
    }
    if crate::screen::holds_secret(&text) || crate::screen::holds_secret(label) {
        return Ok(Err(
            "the body looks like it holds a credential: keep secrets out of a journal".to_owned(),
        ));
    }
    let journal = &caller.journal;
    let bytes = used(tx, journal, (!entry).then_some(label), false)? + text.len();
    if bytes > JOURNAL_LIMIT {
        return Ok(Err(full(journal, bytes)));
    }
    // Every runner prunes by the keep the log carries, never by its own factory's.
    let keep = trace.factory.triggers[&caller.trigger]
        .value
        .keep()
        .to_value();
    let mut data = json!({ "trigger": caller.trigger, "body": body, "task": caller.key, "runner": trace.runner, "keep": keep });
    if *journal != caller.trigger {
        data["journal"] = json!(journal);
    }
    data[if entry { "kind" } else { "name" }] = json!(label);
    if !entry
        && label == DIGEST
        && *journal != caller.trigger
        && let Some(covers) = crate::abbots::wakes::read_up_to(tx, caller.id)?
    {
        data["covers"] = json!(covers);
    }
    let time = intake::now().unwrap_or_else(|_| priory_runtime::clock::wall());
    let kind = if entry { JOURNAL_APPENDED } else { JOURNAL_PUT };
    let message = Message::new(kind, data).subject(journal.clone()).time(time);
    let id = message.id.to_string();
    let write = Write::of(&id, kind, time, &message.data);
    if entry {
        write.entry(tx, None)?;
        // An open page waits on the revision; the log's copy moves it only once it comes back.
        tx.execute("UPDATE revision SET value = value + 1", [])?;
    } else {
        tx.execute(
            "INSERT INTO journal_pending (id, trigger, name, body, task, runner, written)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                id,
                write.journal,
                write.label,
                write.body,
                write.task,
                write.runner,
                write.written
            ],
        )?;
    }
    tx.execute(
        "INSERT INTO sends (message) VALUES (?1)",
        [serde_json::to_string(&message).expect("a message serializes")],
    )?;
    Ok(Ok(if entry {
        format!("appended entry {id} to the journal of {journal}")
    } else {
        format!("put document {label} in the journal of {journal}")
    }))
}

/// Queues the message that adds one to the count of entry `entry` of the journal of `caller`, for
/// an alert seen again. Every runner applies it once it reads it back.
pub(crate) fn count(tx: &Transaction, caller: &Caller, entry: &str) -> rusqlite::Result<()> {
    let data = json!({
        "trigger": caller.trigger, "journal": caller.journal, "task": caller.key, "entry": entry,
    });
    let time = intake::now().unwrap_or_else(|_| priory_runtime::clock::wall());
    let message = Message::new(JOURNAL_COUNTED, data)
        .subject(caller.journal.clone())
        .time(time);
    tx.execute(
        "INSERT INTO sends (message) VALUES (?1)",
        [serde_json::to_string(&message).expect("a message serializes")],
    )
    .map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::journals::fixtures::*;

    #[test]
    fn a_persons_request_and_a_batch_entry_keep_no_journal_even_with_a_cli_trigger_file() {
        let factory = factory();
        // A batch's entries copy their planning task's trigger, which `priory batch add` sets to cli.
        let mut a = runner("cli");
        let (reply, queued) = call(
            &mut a,
            &factory,
            "journal_append",
            json!({ "kind": "run", "body": 1 }),
        );
        assert!(
            reply.is_err_and(|why| why.ends_with("has no trigger (it came from cli), so it has no journal: only the runs of a factory trigger keep one")),
        );
        assert!(queued.is_none());
    }

    #[test]
    fn a_runs_own_entry_moves_the_revision_before_the_log_carries_it_back() {
        let factory = factory();
        let mut db = runner("daily");
        let revision = |db: &Connection| -> i64 {
            db.query_row("SELECT value FROM revision", [], |row| row.get(0))
                .unwrap()
        };
        let before = revision(&db);
        own(
            &mut db,
            &factory,
            "journal_append",
            json!({ "kind": "said", "body": "Sent the report." }),
        );
        assert!(revision(&db) > before);
    }
}
