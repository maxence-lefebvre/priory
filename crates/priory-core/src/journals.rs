//! Journals: the state a trigger's runs keep between them, on the log every runner reads. The
//! `journal_append`, `journal_read`, `journal_put` and `journal_get` tools, and the tables every
//! runner folds `priory.journal.appended`, `priory.journal.put` and `priory.journal.pruned` into,
//! in log order.
//!
//! Every runner must keep the same tables, so whether a message applies depends only on the
//! message and the log before it: the requests every runner recorded, and the writes it already
//! applied. A runner's own writes wait apart until it reads them back, and never count there.
//! Pruning by age reads the journal clock, the latest time of a journal message that applied, never
//! a runner's own clock, so every runner prunes the same entries.

//!
//! Each concern has its file: `write` takes a run's write, `fold` applies the log's messages,
//! `clock` and `prune` age entries, `read` and `pages` read them, `transfer` imports and exports,
//! and `limits` holds the checks a write must pass.

use limits::{kept_in, refused, requested, used};
use priory_factory::factory::Factory;
use priory_intake::abbot::About;
use priory_intake::intake::JOURNAL_APPENDED;
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::Value;

mod clock;
#[cfg(test)]
mod fixtures;
mod fold;
mod limits;
mod pages;
mod prune;
mod read;
mod transfer;
mod write;

pub(crate) use clock::replay_clock;
pub(crate) use fold::{backfill, handle};
pub use pages::{listed, listed_documents, opened_document, page, summary};
pub(crate) use prune::prune;
pub use prune::prune_now;
pub(crate) use read::read;
pub use read::{documents, entries};
pub use transfer::{Labelled, export, import};
pub(crate) use write::{count, queue, write};

/// The most bytes an entry's body holds, as JSON.
pub const ENTRY_LIMIT: usize = 16 * 1024;
/// The most bytes a document's body holds, as JSON.
pub const DOCUMENT_LIMIT: usize = 256 * 1024;
/// The most bytes a trigger's live entries and documents hold together.
pub const JOURNAL_LIMIT: usize = 8 * 1024 * 1024;
/// An entry's count: 1, plus each time an abbot's wake saw its alert again.
pub(crate) const COUNT: &str =
    "1 + coalesce((SELECT again FROM journal_counts WHERE entry = journal_entries.id), 0)";
/// The document an abbot's compaction writes, which every wake reads before the entries after it.
pub(crate) const DIGEST: &str = "digest";

/// The latest of this runner's puts of each name of trigger `?1` that it has yet to read back.
const PENDING: &str = "SELECT name, body, written, max(rowid) FROM journal_pending
    WHERE trigger = ?1 GROUP BY name";

/// A task that keeps a journal: its key, the trigger that requested it, and the journal its runs
/// write, the trigger's own or, for an abbot's wake, `abbot-<id>`.
pub(crate) struct Caller {
    pub(crate) id: i64,
    pub(crate) key: String,
    pub(crate) trigger: String,
    pub(crate) journal: String,
}

/// The task whose run has harness session `session`, or why it has no journal: no run has the
/// session, or no factory trigger requested its task.
fn caller(
    db: &Connection,
    session: &str,
    factory: &Factory,
) -> rusqlite::Result<Result<Caller, String>> {
    let task: Option<i64> = db
        .query_row(
            "SELECT task FROM runs WHERE session = ?1 ORDER BY id DESC LIMIT 1",
            [session],
            |row| row.get(0),
        )
        .optional()?;
    match task {
        None => Ok(Err(format!("no run has session {session}"))),
        Some(task) => caller_of(db, task, factory),
    }
}

/// As `caller`, for task `task`.
pub(crate) fn caller_of(
    db: &Connection,
    task: i64,
    factory: &Factory,
) -> rusqlite::Result<Result<Caller, String>> {
    let found: Option<(String, String, Option<String>)> = db
        .query_row(
            "SELECT key, trigger, json_extract(labels, '$.project') FROM tasks WHERE id = ?1",
            [task],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
    Ok(match found {
        None => Err(format!("no task {task}")),
        // `triggers/cli.toml` only sets defaults for a person's requests, which keep no journal.
        Some((key, trigger, _)) if trigger == "cli" || !factory.triggers.contains_key(&trigger) => {
            Err(format!(
                "task {key} has no trigger (it came from {trigger}), so it has no journal: only the runs of a factory trigger keep one"
            ))
        }
        Some((key, trigger, _)) if !requested(db, &key, &trigger, None)? => Err(format!(
            "the log holds no request of task {key} by trigger {trigger}, so no runner would keep its journal"
        )),
        Some((key, trigger, project)) => {
            let abbot = priory_factory::abbots::owner(factory, &trigger);
            let journal = match (abbot, project) {
                (Some(abbot), Some(project)) => {
                    priory_factory::abbots::projects::journal(abbot, &project)
                }
                (Some(abbot), None) => priory_factory::abbots::journal(abbot),
                (None, _) => trigger.clone(),
            };
            Ok(Caller {
                id: task,
                key,
                trigger,
                journal,
            })
        }
    })
}

/// One journal write, as a message or an inbox row holds it.
struct Write<'a> {
    id: &'a str,
    entry: bool,
    trigger: &'a str,
    /// The journal it writes: the trigger's own, or its abbot's.
    journal: &'a str,
    label: &'a str,
    body: String,
    /// For a person's message, the report it is about, as JSON.
    about: Option<String>,
    task: &'a str,
    /// The person who imported it, for a write no task made.
    person: &'a str,
    runner: Option<&'a str>,
    written: String,
    at: i64,
    /// For a digest: the newest entry of its journal the run that wrote it had read.
    covers: Option<i64>,
}

impl<'a> Write<'a> {
    fn of(id: &'a str, kind: &str, time: jiff::Timestamp, data: &'a Value) -> Self {
        let entry = kind == JOURNAL_APPENDED;
        let text = |field: &str| data[field].as_str().unwrap_or_default();
        Write {
            id,
            entry,
            trigger: text("trigger"),
            journal: data["journal"].as_str().unwrap_or(text("trigger")),
            label: text(if entry { "kind" } else { "name" }),
            body: if data["body"].is_null() {
                String::new()
            } else {
                data["body"].to_string()
            },
            about: data
                .get("about")
                .filter(|_| entry && text("kind") == "heard")
                .and_then(|about| serde_json::from_value::<About>(about.clone()).ok())
                .map(|about| About {
                    headline: None,
                    ..about
                })
                .map(|about| serde_json::to_string(&about).expect("an about serializes")),
            task: text("task"),
            person: text("person"),
            runner: data["runner"].as_str(),
            written: time.to_string(),
            at: time.as_millisecond(),
            covers: data["covers"].as_i64(),
        }
    }

    /// Whether every runner applies it, from the log before inbox position `before` alone.
    fn applies(&self, tx: &Transaction, before: Option<i64>) -> rusqlite::Result<bool> {
        Ok(!self.trigger.is_empty()
            && !self.body.is_empty()
            && refused(self.entry, self.label, self.body.len()).is_none()
            && (if self.task.is_empty() {
                !self.person.trim().is_empty() && self.journal == self.trigger
            } else {
                requested(tx, self.task, self.trigger, before)?
                    && kept_in(tx, self.task, self.trigger, self.journal, before)?
            })
            && used(tx, self.journal, (!self.entry).then_some(self.label), true)? + self.body.len()
                <= JOURNAL_LIMIT)
    }

    /// Keeps it as an entry, read back at `seq` or on its way without.
    fn entry(&self, tx: &Transaction, seq: Option<i64>) -> rusqlite::Result<()> {
        tx.execute(
            "INSERT INTO journal_entries (id, trigger, kind, body, task, runner, written, at, seq)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT (id) DO UPDATE SET seq = excluded.seq WHERE seq IS NULL",
            params![
                self.id,
                self.journal,
                self.label,
                self.body,
                self.task,
                self.runner,
                self.written,
                self.at,
                seq
            ],
        )?;
        if let Some(about) = &self.about {
            tx.execute(
                "INSERT OR IGNORE INTO journal_abouts (id, about) VALUES (?1, ?2)",
                params![self.id, about],
            )?;
        }
        Ok(())
    }

    /// Applies it, read from the log at inbox position `seq`: an entry joins the journal, and a
    /// document replaces the one of its name. Either way this runner's own copy stops waiting.
    fn apply(&self, tx: &Transaction, seq: i64) -> rusqlite::Result<()> {
        if self.entry {
            return self.entry(tx, Some(seq));
        }
        tx.execute(
            "INSERT INTO journal_documents (trigger, name, id, body, task, runner, written, seq)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT (trigger, name) DO UPDATE SET id = excluded.id, body = excluded.body,
               task = excluded.task, runner = excluded.runner, written = excluded.written,
               seq = excluded.seq",
            params![
                self.journal,
                self.label,
                self.id,
                self.body,
                self.task,
                self.runner,
                self.written,
                seq
            ],
        )?;
        if self.label == DIGEST {
            tx.execute(
                "DELETE FROM journal_digests WHERE trigger = ?1",
                [self.journal],
            )?;
            if let Some(covers) = self.covers {
                tx.execute(
                    "INSERT INTO journal_digests (trigger, covers) VALUES (?1, ?2)",
                    params![self.journal, covers],
                )?;
            }
        }
        self.forget_own(tx)
    }

    /// Drops this runner's own copy on its way, if it wrote it: refused, or now applied.
    fn forget_own(&self, tx: &Transaction) -> rusqlite::Result<()> {
        tx.execute(
            "DELETE FROM journal_entries WHERE id = ?1 AND seq IS NULL",
            [self.id],
        )?;
        tx.execute("DELETE FROM journal_pending WHERE id = ?1", [self.id])
            .map(drop)
    }
}
