//! An abbot's wakes: the journal a wake reads first, the one entry its triage leaves, and the alert
//! its journal already holds, which starts no second triage.

use crate::journals;
use crate::state::Admission;
use crate::trace::Trace;
use priory_factory::abbots::{TRIAGE, is_triage, journal, message_abbot, projects};
use priory_factory::factory::Factory;
use priory_intake::intake;
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use serde_json::{Value, json};

/// The most of its journal a wake reads, in tokens.
const TAIL_TOKENS: usize = 10_000;

/// The most of the tail its digest takes, in tokens, so entries after it always fit.
const DIGEST_TOKENS: usize = TAIL_TOKENS / 2;

/// Bytes per token: the tail is counted without a tokenizer, as a soft cap.
const BYTES_PER_TOKEN: usize = 4;

/// The abbot and journal of task `task` when it is an abbot's wake: a task its abbot's own trigger
/// started. A wake of a project reads that project's journal. A worker carries the label too, but
/// `priory add` requests it, so it reads no journal.
fn wake_journal(db: &Connection, task: i64) -> rusqlite::Result<Option<(String, String)>> {
    let found: Option<(Option<String>, Option<String>, String)> = db
        .query_row(
            "SELECT json_extract(labels, '$.abbot'), json_extract(labels, '$.project'), trigger
             FROM tasks WHERE id = ?1",
            [task],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
    Ok(match found {
        Some((Some(abbot), project, trigger)) if trigger != "cli" => {
            let journal = match &project {
                Some(project) => projects::journal(&abbot, project),
                None => journal(&abbot),
            };
            Some((abbot, journal))
        }
        _ => None,
    })
}

/// A journal's digest: the newest entry it covers, its body and when it was written.
struct Digest {
    covers: i64,
    body: String,
    written: String,
}

/// The digest of journal `journal`, if it has one. It covers the entries its writer had read, or,
/// for a put whose message said none, every entry before the put.
fn digest(db: &Connection, journal: &str) -> rusqlite::Result<Option<Digest>> {
    db.query_row(
        "SELECT coalesce(journal_digests.covers, journal_documents.seq), body, written
         FROM journal_documents LEFT JOIN journal_digests USING (trigger)
         WHERE trigger = ?1 AND name = ?2",
        params![journal, journals::DIGEST],
        |row| {
            Ok(Digest {
                covers: row.get(0)?,
                body: row.get(1)?,
                written: row.get(2)?,
            })
        },
    )
    .optional()
}

/// The newest entry of its journal task `task`'s last prompt was built after: what a digest it
/// writes covers. None for a task whose prompt read no journal.
pub(crate) fn read_up_to(tx: &Transaction, task: i64) -> rusqlite::Result<Option<i64>> {
    tx.query_row(
        "SELECT seq FROM wake_reads WHERE task = ?1",
        [task],
        |row| row.get(0),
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

/// `text` cut to at most `bytes`, at a character boundary.
fn cut(text: &str, bytes: usize) -> &str {
    let end = (0..=bytes.min(text.len()))
        .rev()
        .find(|at| text.is_char_boundary(*at))
        .unwrap_or_default();
    &text[..end]
}

/// What a step's first prompt in an abbot's wake reads before its event: the journal's digest, at
/// most `DIGEST_TOKENS`, and the entries after it, newest first up to `TAIL_TOKENS` in all, shown
/// oldest first. A line says how many older entries are left out. With `event`, for a step after
/// the first, it ends with the event that woke the wake, which only the first prompt carried.
/// None for another task.
pub(crate) fn tail(tx: &Transaction, task: i64, event: bool) -> rusqlite::Result<Option<String>> {
    let Some((_, journal)) = wake_journal(tx, task)? else {
        return Ok(None);
    };
    let read: Option<i64> = tx.query_row(
        "SELECT max(seq) FROM journal_entries WHERE trigger = ?1",
        [&journal],
        |row| row.get(0),
    )?;
    tx.execute(
        "INSERT INTO wake_reads (task, seq) VALUES (?1, ?2)
         ON CONFLICT (task) DO UPDATE SET seq = excluded.seq",
        params![task, read.unwrap_or(-1)],
    )?;
    let digest = digest(tx, &journal)?;
    let after = digest.as_ref().map_or(-1, |digest| digest.covers);
    let mut text = format!("Your journal, {journal}:\n");
    match &digest {
        Some(digest) => {
            let body = shown(&digest.body);
            let kept = cut(&body, DIGEST_TOKENS * BYTES_PER_TOKEN);
            text.push_str(&format!(
                "Its digest, written {}:\n{kept}\n",
                digest.written
            ));
            if kept.len() < body.len() {
                text.push_str(
                    "(The digest is cut at 5,000 tokens: read it whole with journal_get.)\n",
                );
            }
        }
        None => text.push_str("It has no digest yet.\n"),
    }
    let mut left = (TAIL_TOKENS * BYTES_PER_TOKEN).saturating_sub(text.len());
    let total: i64 = tx.query_row(
        "SELECT count(*) FROM journal_entries WHERE trigger = ?1 AND (seq IS NULL OR seq > ?2)",
        params![journal, after],
        |row| row.get(0),
    )?;
    let mut lines = Vec::new();
    // Each query reads newest first through `journal_entries_by_trigger` and stops at the cap.
    'cap: for applied in [false, true] {
        let mut statement = tx.prepare_cached(&format!(
            "SELECT kind, body, written, {} FROM journal_entries
             WHERE trigger = ?1 AND {}
             ORDER BY seq DESC, rowid DESC",
            journals::COUNT,
            if applied {
                "seq > ?2"
            } else {
                "seq IS NULL AND ?2 = ?2"
            },
        ))?;
        let mut rows = statement.query(params![journal, after])?;
        while let Some(row) = rows.next()? {
            let (kind, body, written, count): (String, String, String, i64) =
                (row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?);
            let seen = if count > 1 {
                format!(" (seen {count} times)")
            } else {
                String::new()
            };
            let line = format!("- {written} {kind}{seen}: {}\n", shown(&body));
            if line.len() > left {
                break 'cap;
            }
            left -= line.len();
            lines.push(line);
        }
    }
    let dropped = usize::try_from(total)
        .unwrap_or_default()
        .saturating_sub(lines.len());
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
    let source = crate::state::source(tx, task)?;
    if event && !source.is_empty() {
        text.push_str(&format!("The event that woke you:\n{source}\n"));
    }
    Ok(Some(text))
}

/// The newest triage entry of journal `journal` since its digest, newer than `since` (Unix ms), for
/// alert `alert`, a task key, that is still open: it led to `act` or `ask`, the wake of this runner
/// that wrote it did not fail or stop, and a worker that wake started is still active. A closed one
/// is for the triage to read in the journal.
fn open_alert(
    db: &Connection,
    journal: &str,
    alert: &str,
    task: i64,
    since: i64,
    runner: Option<&str>,
) -> rusqlite::Result<Option<String>> {
    let after = digest(db, journal)?.map_or(-1, |digest| digest.covers);
    db.query_row(
        "SELECT id FROM journal_entries
         WHERE trigger = ?1 AND kind = 'triage' AND json_extract(body, '$.alert') = ?2
           AND json_extract(body, '$.outcome') IN ('act', 'ask')
           AND at >= ?4 AND (seq IS NULL OR seq > ?5)
           AND EXISTS (
             SELECT 1 FROM tasks AS wake
               JOIN relations ON relations.other = wake.id AND relations.kind = 'relates'
               JOIN tasks AS worker ON worker.id = relations.task
             WHERE wake.id = json_extract(body, '$.wake') AND wake.key = ?2 AND wake.id != ?3
               AND journal_entries.runner IS ?6
               AND wake.state NOT IN ('failed', 'dropped')
               AND worker.state NOT IN ('done', 'failed', 'dropped'))
         ORDER BY seq IS NULL DESC, seq DESC, rowid DESC LIMIT 1",
        params![journal, alert, task, since, after, runner],
        |row| row.get(0),
    )
    .optional()
}

/// Ends the wake `admission` with no run when its alert is still open in the journal (`open_alert`):
/// an earlier wake's worker is on it, so a second triage would only race that worker. It adds one
/// to that entry's count instead. A schedule is no alert, so it always wakes. Whether it ended the
/// wake.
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
    let message = message_abbot(factory, &admission.trigger).is_some();
    if !first || !alert || message || !admission.fresh {
        return Ok(false);
    }
    let Some((abbot, journal)) = wake_journal(db, admission.task)? else {
        return Ok(false);
    };
    let Some(abbot) = factory.abbots.get(&abbot) else {
        return Ok(false);
    };
    let window = i64::try_from(abbot.value.dedupe_for().as_millis()).unwrap_or(i64::MAX);
    let now = intake::now().unwrap_or_else(|_| priory_runtime::clock::wall());
    let since = now.as_millisecond().saturating_sub(window);
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let Ok(caller) = journals::caller_of(&tx, admission.task, factory)? else {
        return Ok(false);
    };
    let Some(entry) = open_alert(
        &tx,
        &journal,
        &caller.key,
        admission.task,
        since,
        trace.runner.as_deref(),
    )?
    else {
        return Ok(false);
    };
    journals::count(&tx, &caller, &entry)?;
    let reason = format!(
        "its alert is entry {entry} of {journal}, whose worker is still on it: the entry's count went up by one"
    );
    crate::tools::end_unstarted(&tx, admission.task, &admission.workflow, &reason, factory)?;
    tx.commit()?;
    Ok(true)
}

/// The result `arguments` of the run of task `task` at `step`, with a message wake's triage of
/// `ignore` or `note` raised to `act`: a person's message always gets an answer. `triaged` keeps
/// what the triage said.
pub(crate) fn heard(
    tx: &Transaction,
    task: i64,
    (workflow, step): (&str, &str),
    arguments: &Value,
    factory: &Factory,
) -> rusqlite::Result<Value> {
    let outcome = arguments["outcome"].as_str().unwrap_or_default();
    let triage = factory.workflows.get(workflow).is_some_and(|flow| {
        flow.value.start == step && flow.value.step(step).is_some_and(is_triage)
    });
    if !triage || !["ignore", "note"].contains(&outcome) {
        return Ok(arguments.clone());
    }
    let trigger: Option<String> = tx
        .query_row("SELECT trigger FROM tasks WHERE id = ?1", [task], |row| {
            row.get(0)
        })
        .optional()?;
    if trigger.is_none_or(|trigger| message_abbot(factory, &trigger).is_none()) {
        return Ok(arguments.clone());
    }
    let mut raised = arguments.clone();
    raised["triaged"] = json!(outcome);
    raised["outcome"] = json!("act");
    Ok(raised)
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
        "wake": task,
    });
    let mut body = body;
    if let Some(triaged) = arguments["triaged"].as_str() {
        body["triaged"] = json!(triaged);
    }
    if let Err(why) = journals::queue(tx, trace, &caller, true, "triage", &body)? {
        eprintln!(
            "priory daemon: task {task} triaged {outcome}, and its journal refused the entry: {why}"
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ENTRIES: i64 = 10_000;

    /// A runner whose wake, task 1, has a journal of `ENTRIES` entries of about 800 bytes each,
    /// 8 MB in all, and a digest of 256 KB that covers none of them.
    fn full_journal() -> Connection {
        let db = crate::state::memory();
        db.execute(
            "INSERT INTO tasks (key, workflow, step, state, band, lane, lane_derived, trigger, source, entered, labels)
             VALUES ('slack:1', 'wake', 'triage', 'running', 'now', 'me/lookout', 0, 'alerts', 's', 'now', '{\"abbot\":\"lookout\"}')",
            [],
        )
        .unwrap();
        db.execute(
            "INSERT INTO runs (task, step, tmux, session) VALUES (1, 'triage', 'priory-1', 's')",
            [],
        )
        .unwrap();
        db.execute(
            "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < ?1)
             INSERT INTO journal_entries (id, trigger, kind, body, task, runner, written, at, seq)
             SELECT 'e' || i, 'abbot-lookout', 'triage',
               json_object('outcome', 'note', 'alert', 'slack:' || (i % 500 + 2), 'summary', printf('%.780c', 'x')),
               'slack:2', NULL, '2026-12-19T00:00:00Z', i, i FROM n",
            [ENTRIES],
        )
        .unwrap();
        db.execute(
            "INSERT INTO journal_documents (trigger, name, id, body, task, runner, written, seq)
             VALUES ('abbot-lookout', 'digest', 'd', json_quote(printf('%.262144c', 'd')), 'k', NULL, 'now', 0)",
            [],
        )
        .unwrap();
        db
    }

    #[test]
    fn a_wake_reads_a_full_journal_newest_first_within_its_cap() {
        let mut db = full_journal();
        let tx = db.transaction().unwrap();

        let started = priory_runtime::clock::stopwatch();
        let text = tail(&tx, 1, false).unwrap().unwrap();
        let read = started.elapsed();
        let started = priory_runtime::clock::stopwatch();
        let open = open_alert(&tx, "abbot-lookout", "slack:1", 1, 0, None).unwrap();
        let deduped = started.elapsed();

        eprintln!("tail of {ENTRIES} entries: {read:?}; open alert lookup: {deduped:?}");
        assert!(
            text.len() <= TAIL_TOKENS * BYTES_PER_TOKEN + 512,
            "{}",
            text.len()
        );
        assert!(text.contains("read it whole with journal_get"));
        assert!(text.contains(&"x".repeat(780)));
        let shown = text.matches("- 2026-12-19T00:00:00Z triage").count() as i64;
        assert!(text.contains(&format!("({} older entries", ENTRIES - shown)));
        assert_eq!(open, None);
    }
}
