//! The turns of a session's subagents, which Claude Code writes in files beside its transcript.
//! See `docs/daemon/spend.md`.

use super::{Trace, append};
use priory_runtime::transcript::{self, Usage};
use rusqlite::{OptionalExtension, Transaction, params};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;

/// Where the read of each subagent transcript stopped, in bytes, by file name.
type Offsets = BTreeMap<String, u64>;

/// Marks each subagent transcript of the session at `path` read to its end for `run`, since what
/// they hold belongs to earlier runs of the session.
pub(super) fn skip(tx: &Transaction, trace: &Trace, run: i64, path: &Path) -> rusqlite::Result<()> {
    let (_, ends) = read(trace, path, None);
    save(tx, run, &ends)
}

/// Reads the subagent turns and side calls of `run` since its last read. Returns the usage of those
/// on `model`, the step's model, or on no known model, for the step's tokens, and appends a
/// `factory.subagent.called` record for those of each other model, so each is priced at its own
/// model. A run that started before Priory read subagents only starts reading here.
pub(super) fn account(
    tx: &Transaction,
    trace: &Trace,
    run: i64,
    path: &Path,
    model: Option<&str>,
) -> rusqlite::Result<Usage> {
    let saved = tx
        .query_row(
            "SELECT offsets FROM subagent_reads WHERE run = ?1",
            [run],
            |row| row.get::<_, String>(0),
        )
        .optional()?
        .and_then(|text| serde_json::from_str::<Offsets>(&text).ok());
    let Some(saved) = saved else {
        skip(tx, trace, run, path)?;
        return Ok(Usage::default());
    };
    let (read, ends) = read(trace, path, Some(&saved));
    save(tx, run, &ends)?;
    let mut same = Usage::default();
    let mut others: BTreeMap<String, Usage> = BTreeMap::new();
    for usage in read {
        match usage.model.as_deref() {
            Some(name) if Some(name) != model => {
                add(others.entry(name.to_owned()).or_default(), &usage);
            }
            _ => add(&mut same, &usage),
        }
    }
    for (name, usage) in &others {
        called(tx, trace, run, name, usage)?;
    }
    Ok(same)
}

/// The keys, among a run's offsets, that say its reads list a Workflow's agent files and the
/// session's side calls too. A run whose offsets lack one started before Priory read the files
/// under it: its next read starts each at its end.
const LISTED: [&str; 2] = ["workflows/", "model-calls/"];

/// Reads each subagent transcript of the session at `path`, and its side calls, from its offset in
/// `saved`, or skips to its end when `saved` is `None`. Returns what each read that held a message,
/// and every file's new offset. An unreadable file keeps its offset.
fn read(trace: &Trace, path: &Path, saved: Option<&Offsets>) -> (Vec<Usage>, Offsets) {
    let mut read = Vec::new();
    let mut ends = saved.cloned().unwrap_or_default();
    for (name, file) in transcript::subagents(path) {
        let counted = saved.filter(|saved| {
            LISTED
                .iter()
                .all(|key| saved.contains_key(*key) || !name.starts_with(key))
        });
        let from = counted.map_or(0, |saved| saved.get(&name).copied().unwrap_or(0));
        let (usage, end) = if name == transcript::MODEL_CALLS {
            let Some(calls) = transcript::model_calls(&file, from) else {
                continue;
            };
            (calls.usage, calls.end)
        } else {
            let Some(usage) = (trace.usage)(&file, from) else {
                continue;
            };
            let end = usage.end;
            (vec![usage], end)
        };
        ends.insert(name, end);
        if counted.is_some() {
            read.extend(usage.into_iter().filter(|usage| usage.messages > 0));
        }
    }
    for key in LISTED {
        ends.insert(key.to_owned(), 0);
    }
    (read, ends)
}

fn save(tx: &Transaction, run: i64, ends: &Offsets) -> rusqlite::Result<()> {
    tx.execute(
        "INSERT INTO subagent_reads (run, offsets) VALUES (?1, ?2)
         ON CONFLICT (run) DO UPDATE SET offsets = excluded.offsets",
        params![run, json!(ends).to_string()],
    )?;
    Ok(())
}

/// Adds the counts of `more` to `usage`.
pub(super) fn add(usage: &mut Usage, more: &Usage) {
    usage.messages += more.messages;
    usage.input += more.input;
    usage.output += more.output;
    usage.cache_read += more.cache_read;
    usage.cache_write += more.cache_write;
    usage.cache_write_1h += more.cache_write_1h;
}

/// Appends a `factory.subagent.called` record for the subagent turns of `run` on `model`.
fn called(
    tx: &Transaction,
    trace: &Trace,
    run: i64,
    model: &str,
    usage: &Usage,
) -> rusqlite::Result<()> {
    let (task, workflow, step, key, generation, time): (i64, String, String, String, i64, String) =
        tx.query_row(
            "SELECT tasks.id, tasks.workflow, runs.step, tasks.key, tasks.generation,
             strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
             FROM runs JOIN tasks ON tasks.id = runs.task WHERE runs.id = ?1",
            [run],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                ))
            },
        )?;
    let mut data = json!({
        "factory": trace.factory.name,
        "factory_revision": trace.revision,
        "workflow": workflow,
        "task": task.to_string(),
        "key": key,
        "run": run.to_string(),
        "generation": generation,
        "step": step,
        "harness": "claude-code",
        "model": model,
        "machine": trace.machine,
        "messages": usage.messages,
        "tokens": {
            "input": usage.input,
            "output": usage.output,
            "cache_read": usage.cache_read,
            "cache_write": usage.cache_write,
            "cache_write_1h": (usage.cache_write_1h > 0).then_some(usage.cache_write_1h),
        },
    });
    if let Value::Object(tokens) = &mut data["tokens"] {
        tokens.retain(|_, value| !value.is_null());
    }
    if let Value::Object(fields) = &mut data {
        fields.retain(|_, value| !value.is_null());
    }
    append(tx, trace, SUBAGENT, &time, data)
}

/// The type of the record of a run's subagent turns on a model other than its step's.
pub const SUBAGENT: &str = "factory.subagent.called";

#[cfg(test)]
mod tests;
