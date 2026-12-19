//! An abbot's wakes: the journal a wake reads first, the one entry its triage leaves, and the alert
//! its journal already holds, which starts no second triage.

use crate::journals;
use crate::state::Admission;
use crate::trace::Trace;
use priory_factory::abbots::{TRIAGE, is_triage, journal};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use serde_json::{Value, json};

/// The most of its journal a wake reads, in tokens.
const TAIL_TOKENS: usize = 10_000;

/// Bytes per token: the tail is counted without a tokenizer, as a soft cap.
const BYTES_PER_TOKEN: usize = 4;

/// The journal of task `task` when it is an abbot's wake: a task its abbot's own trigger started.
/// A worker carries the label too, but `priory add` requests it, so it reads no journal.
fn wake_journal(db: &Connection, task: i64) -> rusqlite::Result<Option<String>> {
    let found: Option<(Option<String>, String)> = db
        .query_row(
            "SELECT json_extract(labels, '$.abbot'), trigger FROM tasks WHERE id = ?1",
            [task],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    Ok(match found {
        Some((Some(abbot), trigger)) if trigger != "cli" => Some(journal(&abbot)),
        _ => None,
    })
}

/// The log position of the journal's digest, and the digest itself, if it has one.
fn digest(db: &Connection, journal: &str) -> rusqlite::Result<Option<(i64, String, String)>> {
    db.query_row(
        "SELECT seq, body, written FROM journal_documents WHERE trigger = ?1 AND name = 'digest'",
        [journal],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )
    .optional()
}

/// A body as a wake reads it: a string as its text, anything else as JSON.
fn shown(body: &str) -> String {
    match serde_json::from_str::<Value>(body) {
        Ok(Value::String(text)) => text,
        _ => body.to_owned(),
    }
}

/// What the first run of an abbot's wake reads before its event: the journal's digest and the
/// entries after it, oldest first, at most `TAIL_TOKENS`. Older entries past the cap are left out,
/// and a line says how many. None for any other run.
pub(crate) fn tail(tx: &Transaction, task: i64) -> rusqlite::Result<Option<String>> {
    let Some(journal) = wake_journal(tx, task)? else {
        return Ok(None);
    };
    let runs: i64 = tx.query_row("SELECT count(*) FROM runs WHERE task = ?1", [task], |row| {
        row.get(0)
    })?;
    if runs != 1 {
        return Ok(None);
    }
    let digest = digest(tx, &journal)?;
    let after = digest.as_ref().map_or(-1, |(seq, _, _)| *seq);
    let newest_first: Vec<(String, String, String, i64)> = tx
        .prepare(&format!(
            "SELECT kind, body, written, {} FROM journal_entries
             WHERE trigger = ?1 AND (seq IS NULL OR seq > ?2)
             ORDER BY seq IS NULL DESC, seq DESC, rowid DESC",
            journals::COUNT
        ))?
        .query_map(params![journal, after], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut text = format!("Your journal, {journal}:\n");
    match &digest {
        Some((_, body, written)) => {
            text.push_str(&format!(
                "Its digest, written {written}:\n{}\n",
                shown(body)
            ));
        }
        None => text.push_str("It has no digest yet.\n"),
    }
    let mut left = (TAIL_TOKENS * BYTES_PER_TOKEN).saturating_sub(text.len());
    let mut lines = Vec::new();
    for (kind, body, written, count) in &newest_first {
        let seen = if *count > 1 {
            format!(" (seen {count} times)")
        } else {
            String::new()
        };
        let line = format!("- {written} {kind}{seen}: {}\n", shown(body));
        if line.len() > left {
            break;
        }
        left -= line.len();
        lines.push(line);
    }
    let dropped = newest_first.len() - lines.len();
    text.push_str(match lines.is_empty() {
        true => "No entries since the digest.\n",
        false => "The entries since the digest, oldest first:\n",
    });
    if dropped > 0 {
        text.push_str(&format!(
            "({dropped} older entries since the digest are past the 10,000 token cap: read them with journal_read.)\n"
        ));
    }
    lines.reverse();
    text.extend(lines);
    Ok(Some(text))
}

/// The newest triage entry since the digest of journal `journal` for alert `alert`, a task key.
fn triaged_before(db: &Connection, journal: &str, alert: &str) -> rusqlite::Result<Option<String>> {
    let after = digest(db, journal)?.map_or(-1, |(seq, _, _)| seq);
    db.query_row(
        "SELECT id FROM journal_entries
         WHERE trigger = ?1 AND kind = 'triage' AND json_extract(body, '$.alert') = ?2
           AND (seq IS NULL OR seq > ?3)
         ORDER BY seq IS NULL DESC, seq DESC, rowid DESC LIMIT 1",
        params![journal, alert, after],
        |row| row.get(0),
    )
    .optional()
}

/// Ends the wake `admission` with no run when its alert is already in the journal since the
/// digest: it adds one to that entry's count instead of a second triage. A schedule is no alert,
/// so it always wakes. Whether it ended the wake.
pub(crate) fn repeated(
    db: &mut Connection,
    trace: &Trace,
    admission: &Admission,
) -> rusqlite::Result<bool> {
    let factory = trace.factory;
    let Some(workflow) = factory.workflows.get(&admission.workflow) else {
        return Ok(false);
    };
    let first = workflow.value.start == admission.step
        && workflow.value.step(&admission.step).is_some_and(is_triage);
    let alert = factory
        .triggers
        .get(&admission.trigger)
        .is_some_and(|trigger| trigger.value.source != "schedule");
    if !first || !alert || !admission.fresh {
        return Ok(false);
    }
    let Some(journal) = wake_journal(db, admission.task)? else {
        return Ok(false);
    };
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let Ok(caller) = journals::caller_of(&tx, admission.task, factory)? else {
        return Ok(false);
    };
    let Some(entry) = triaged_before(&tx, &journal, &caller.key)? else {
        return Ok(false);
    };
    journals::count(&tx, &caller, &entry)?;
    let reason = format!("its alert is entry {entry} of {journal}, whose count went up by one");
    crate::tools::end_unstarted(&tx, admission.task, &admission.workflow, &reason, factory)?;
    tx.commit()?;
    Ok(true)
}

/// After the triage step of an abbot's wake stored its result: appends the one entry of kind
/// `triage` that records it, with the outcome, the summary and the alert, the task's key.
pub(crate) fn triaged(
    tx: &Transaction,
    task: i64,
    workflow: &str,
    step: &str,
    arguments: &Value,
    trace: &Trace,
) -> rusqlite::Result<()> {
    let factory = trace.factory;
    let Some(flow) = factory.workflows.get(workflow) else {
        return Ok(());
    };
    let outcome = arguments["outcome"].as_str().unwrap_or_default();
    let triage = flow.value.start == step && flow.value.step(step).is_some_and(is_triage);
    if !triage || !TRIAGE.contains(&outcome) || wake_journal(tx, task)?.is_none() {
        return Ok(());
    }
    let Ok(caller) = journals::caller_of(tx, task, factory)? else {
        return Ok(());
    };
    let body = json!({
        "outcome": outcome,
        "summary": arguments["summary"],
        "alert": caller.key,
        "trigger": caller.trigger,
    });
    if let Err(why) = journals::queue(tx, trace, &caller, true, "triage", &body)? {
        eprintln!(
            "priory daemon: task {task} triaged {outcome}, and its journal refused the entry: {why}"
        );
    }
    Ok(())
}
