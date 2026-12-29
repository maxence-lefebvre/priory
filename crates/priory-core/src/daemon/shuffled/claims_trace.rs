//! What a shuffle on a runner did, as a sequence of the actions of `docs/daemon/claims.tla`, for
//! TLC to check that the model allows it (docs/daemon/claims-trace.md). Each record names the
//! action and holds what the state file held after it: each key's claim and the task that holds it,
//! as `ownership::HOLDER` picks it.

use crate::route::TASK_REQUESTED;
use priory_intake::intake::{RUNNER_ALIVE, TASK_CLAIMED, TASK_HELD};
use rusqlite::Connection;
use std::collections::{BTreeMap, BTreeSet};

/// A key's claim and newest task, in the model's words.
#[derive(Clone, PartialEq)]
struct Key {
    own: &'static str,
    hold: String,
    published: String,
    task: &'static str,
    started: bool,
}

/// A record: the action, its key's index, each key as the state file held it after the action,
/// and the claims messages on the log and read by then.
type Record = (String, Option<usize>, BTreeMap<String, Key>, usize, usize);

/// The records so far, and the log as the model counts it: only its claims messages.
#[derive(Default)]
pub(super) struct Recorder {
    keys: Vec<String>,
    records: Vec<Record>,
    log: usize,
    read: usize,
    last: BTreeMap<String, Key>,
    /// The held messages queued so far, by id.
    known: BTreeSet<String>,
    /// The held messages that repeat the hold the claim published, for a new state or step of the
    /// task: the model has none, so the trace leaves them out.
    repeats: BTreeSet<String>,
}

/// The model's action that reads a message of `kind`, for the messages the model holds.
pub(super) fn read_of(kind: &str) -> Option<&'static str> {
    match kind {
        TASK_REQUESTED => Some("ReadRequest"),
        TASK_CLAIMED => Some("ReadClaim"),
        TASK_HELD => Some("ReadHeld"),
        RUNNER_ALIVE => Some("ReadAlive"),
        _ => None,
    }
}

/// How many messages of the model's kinds the runner queued to send.
pub(super) fn queued(db: &Connection) -> usize {
    db.query_row(
        "SELECT count(*) FROM sends WHERE json_extract(message, '$.type') IN (?1, ?2, ?3)",
        [TASK_CLAIMED, TASK_HELD, RUNNER_ALIVE],
        |row| row.get::<_, i64>(0),
    )
    .expect("sends read") as usize
}

/// How many claims the runner queued to send.
pub(super) fn claims_queued(db: &Connection) -> usize {
    db.query_row(
        "SELECT count(*) FROM sends WHERE json_extract(message, '$.type') = ?1",
        [TASK_CLAIMED],
        |row| row.get::<_, i64>(0),
    )
    .expect("sends read") as usize
}

/// Each held message queued to send: its id, key and hold.
fn held_sends(db: &Connection) -> Vec<(String, String, String)> {
    db.prepare(
        "SELECT json_extract(message, '$.id'), json_extract(message, '$.data.key'),
           json_extract(message, '$.data.hold')
         FROM sends WHERE json_extract(message, '$.type') = ?1 ORDER BY id",
    )
    .expect("sends read")
    .query_map([TASK_HELD], |row| {
        Ok((row.get(0)?, row.get(1)?, row.get(2)?))
    })
    .expect("sends read")
    .collect::<rusqlite::Result<_>>()
    .expect("sends read")
}

fn observe(db: &Connection, runner: &str) -> BTreeMap<String, Key> {
    let mut statement = db
        .prepare(
            "SELECT keys.key, claims.runner, claims.hold, claims.published,
               (SELECT state FROM tasks WHERE tasks.key = keys.key
                 ORDER BY state IN ('done', 'failed', 'dropped'), id DESC LIMIT 1),
               EXISTS (SELECT 1 FROM runs WHERE runs.task =
                 (SELECT id FROM tasks WHERE tasks.key = keys.key
                   ORDER BY state IN ('done', 'failed', 'dropped'), id DESC LIMIT 1))
             FROM (SELECT key FROM claims UNION SELECT key FROM tasks) AS keys
             LEFT JOIN claims ON claims.key = keys.key",
        )
        .expect("claims read");
    statement
        .query_map([], |row| {
            let owner: Option<String> = row.get(1)?;
            let task: Option<String> = row.get(4)?;
            let started: bool = row.get(5)?;
            Ok((
                row.get::<_, String>(0)?,
                Key {
                    own: match owner.as_deref() {
                        Some(owner) if owner == runner => "Me",
                        Some(_) => "Other",
                        None => "None",
                    },
                    hold: row.get::<_, Option<String>>(2)?.unwrap_or("none".into()),
                    published: row.get::<_, Option<String>>(3)?.unwrap_or("none".into()),
                    task: match task.as_deref() {
                        None => "none",
                        Some("done" | "failed" | "dropped") => "dropped",
                        Some("queued" | "ready") => "queued",
                        Some(_) => "running",
                    },
                    started,
                },
            ))
        })
        .expect("claims read")
        .collect::<rusqlite::Result<_>>()
        .expect("claims read")
}

impl Recorder {
    /// Records `action` on `key`, after it changed the state file. `log` and `read` count the
    /// claims messages it put on the log and read from it.
    pub(super) fn record(
        &mut self,
        db: &Connection,
        runner: &str,
        action: &str,
        key: Option<&str>,
        (log, read): (usize, usize),
    ) {
        self.log += log;
        self.read += read;
        let key = key.map(|key| self.index(key));
        self.push(db, runner, action, key);
    }

    /// Records the changes code the model leaves out made since the last record.
    pub(super) fn outside(&mut self, db: &Connection, runner: &str) {
        if observe(db, runner) != self.last {
            self.push(db, runner, "Outside", None);
        }
    }

    fn push(&mut self, db: &Connection, runner: &str, action: &str, key: Option<usize>) {
        let seen = observe(db, runner);
        for name in seen.keys() {
            self.index(name);
        }
        self.records
            .push((action.to_owned(), key, seen.clone(), self.log, self.read));
        self.last = seen;
    }

    fn index(&mut self, key: &str) -> usize {
        match self.keys.iter().position(|known| known == key) {
            Some(at) => at,
            None => {
                self.keys.push(key.to_owned());
                self.keys.len() - 1
            }
        }
    }

    /// The trace as a TLA+ module named `name` and its TLC config, or none when it holds no
    /// record of the model's own.
    pub(super) fn module(&self, name: &str) -> Option<(String, String)> {
        if self.records.iter().all(|(action, ..)| action == "Outside") {
            return None;
        }
        let none = Key {
            own: "None",
            hold: "none".into(),
            published: "none".into(),
            task: "none",
            started: false,
        };
        let records: Vec<String> = self
            .records
            .iter()
            .map(|(action, key, seen, log, read)| {
                let keys: Vec<String> = (0..self.keys.len())
                    .map(|at| {
                        let found = seen.get(&self.keys[at]).unwrap_or(&none);
                        format!(
                            "k{} |-> [own |-> {}, hold |-> {:?}, pub |-> {:?}, task |-> {:?}, started |-> {}]",
                            at + 1,
                            found.own,
                            found.hold,
                            found.published,
                            found.task,
                            match found.started {
                                true => "TRUE",
                                false => "FALSE",
                            }
                        )
                    })
                    .collect();
                let key = key.map_or(String::new(), |at| format!("k{}", at + 1));
                format!(
                    "    [a |-> {action:?}, k |-> {key:?}, log |-> {log}, cur |-> {read},\n     keys |-> [{}]]",
                    keys.join(",\n               ")
                )
            })
            .collect();
        let keys: Vec<String> = (1..=self.keys.len())
            .map(|at| format!("\"k{at}\""))
            .collect();
        let module = format!(
            "---- MODULE {name} ----\n\\* Written by the shuffled test: what a runner's daemon did.\nEXTENDS ClaimsTrace\n\nRecorded == <<\n{}\n>>\n====\n",
            records.join(",\n")
        );
        let bound = self.records.len() + 2;
        let config = format!(
            "CONSTANTS\n    Runners = {{Me}}\n    Me = Me\n    Other = Other\n    Steady = Me\n    Keys = {{{}}}\n    None = None\n    Lease = 30\n    MaxTime = {bound}\n    Skew = 0\n    LogStamps = FALSE\n    ReadBack = TRUE\n    Consent = TRUE\n    OwnerCheck = TRUE\n    Void = TRUE\n    Eager = FALSE\n    ById = TRUE\n    Overtaken = TRUE\n    Beats = TRUE\n    MaxOffers = 0\n    MaxLog = {bound}\n    MaxRequests = {bound}\n    MaxFaults = {bound}\n    MaxGifts = 0\n    MaxSays = 0\n    MaxUnsays = 0\n    Trace <- Recorded\nINIT TraceInit\nNEXT TraceNext\nCONSTRAINT Reached\nINVARIANT Unmatched\nCHECK_DEADLOCK FALSE\n",
            keys.join(", ")
        );
        Some((module, config))
    }
}

impl super::driver::Shuffle {
    fn recording(&mut self) -> Option<(&mut Recorder, &Connection, &'static str)> {
        let runner = self.runner?;
        Some((self.recorder.as_mut()?, &self.db, runner))
    }

    /// Before an action: a change no action recorded, made by code the model leaves out, is
    /// recorded as `Outside`.
    pub(super) fn settle(&mut self) {
        if let Some((recorder, db, runner)) = self.recording() {
            recorder.outside(db, runner);
        }
    }

    /// Before the drain hands `message` over: a request reaches the log first. Returns the
    /// action that reads it, when the model holds its kind and the drain reads it for the first
    /// time.
    pub(super) fn reading(
        &mut self,
        message: &herdr_bus::Message,
        fresh: bool,
    ) -> Option<&'static str> {
        let read = read_of(&message.kind).filter(|_| fresh)?;
        if self
            .recorder
            .as_ref()?
            .repeats
            .contains(&message.id.to_string())
        {
            return None;
        }
        self.settle();
        let key = message.data["key"].as_str().map(str::to_owned);
        let (recorder, db, runner) = self.recording()?;
        if message.kind == TASK_REQUESTED {
            recorder.record(db, runner, "Request", key.as_deref(), (1, 0));
        }
        Some(read)
    }

    /// After the drain applied a message `reading` named.
    pub(super) fn read(&mut self, read: Option<&'static str>, message: &herdr_bus::Message) {
        let key = message.data["key"].as_str().map(str::to_owned);
        if let (Some(read), Some((recorder, db, runner))) = (read, self.recording()) {
            recorder.record(db, runner, read, key.as_deref(), (0, 1));
        }
    }

    /// The model's messages queued now, and the claims among them.
    pub(super) fn queued_now(&self) -> (usize, usize) {
        match self.recorder {
            Some(_) => (queued(&self.db), claims_queued(&self.db)),
            None => (0, 0),
        }
    }

    /// After `runners::tick`, which first adopts unclaimed tasks, then queues the alive message
    /// and the changed holds.
    pub(super) fn ticked(&mut self, (messages, claims): (usize, usize)) {
        let (now, claimed) = self.queued_now();
        let adopted: Vec<String> = self
            .db
            .prepare(
                "SELECT json_extract(message, '$.data.key') FROM sends
                 WHERE json_extract(message, '$.type') = ?1 ORDER BY id",
            )
            .expect("sends read")
            .query_map([TASK_CLAIMED], |row| row.get(0))
            .expect("sends read")
            .collect::<rusqlite::Result<_>>()
            .expect("sends read");
        let helds = held_sends(&self.db);
        let Some((recorder, db, runner)) = self.recording() else {
            return;
        };
        let mut repeated = 0;
        for (id, key, hold) in helds {
            if !recorder.known.insert(id.clone()) {
                continue;
            }
            if recorder
                .last
                .get(&key)
                .is_some_and(|last| last.published == hold)
            {
                recorder.repeats.insert(id);
                repeated += 1;
            }
        }
        for key in &adopted[claims.min(adopted.len())..] {
            recorder.record(db, runner, "Adopt", Some(key), (0, 0));
        }
        if now > messages + claimed.saturating_sub(claims) + repeated {
            recorder.record(db, runner, "Tick", None, (0, 0));
        }
    }

    /// After `runners::flush` published `published`.
    pub(super) fn flushed(&mut self, published: &[herdr_bus::Message]) {
        let count = published
            .iter()
            .filter(|message| {
                read_of(&message.kind).is_some()
                    && self
                        .recorder
                        .as_ref()
                        .is_some_and(|recorder| !recorder.repeats.contains(&message.id.to_string()))
            })
            .count();
        if let (true, Some((recorder, db, runner))) = (count > 0, self.recording()) {
            recorder.record(db, runner, "Flush", None, (count, 0));
        }
    }

    /// After `runners::cleared` for `task`: it queued `kept` when it queued a message.
    pub(super) fn cleared_as(&mut self, task: i64, (messages, _): (usize, usize)) {
        if self.queued_now().0 > messages {
            let helds = held_sends(&self.db);
            if let Some(recorder) = self.recorder.as_mut() {
                recorder.known.extend(helds.into_iter().map(|(id, ..)| id));
            }
            self.on_task("Reserve", task);
        }
    }

    /// After `state::start` started a run of `task`, or anything else on one key.
    pub(super) fn on_task(&mut self, action: &str, task: i64) {
        let key: String = self
            .db
            .query_row("SELECT key FROM tasks WHERE id = ?1", [task], |row| {
                row.get(0)
            })
            .expect("the task reads");
        if let Some((recorder, db, runner)) = self.recording() {
            recorder.record(db, runner, action, Some(&key), (0, 0));
        }
    }

    /// After the daemon stopped and started again on the same state file.
    pub(super) fn restarted(&mut self) {
        if let Some((recorder, db, runner)) = self.recording() {
            recorder.record(db, runner, "Crash", None, (0, 0));
            recorder.record(db, runner, "Restart", None, (0, 0));
        }
    }

    /// After the clock moved from `before`: one `Advance` a minute, the alive message's unit.
    pub(super) fn elapsed(&mut self, before: jiff::Timestamp) {
        let minutes = self.now.as_second().div_euclid(60) - before.as_second().div_euclid(60);
        if let Some((recorder, db, runner)) = self.recording() {
            for _ in 0..minutes {
                recorder.record(db, runner, "Advance", None, (0, 0));
            }
        }
    }

    /// The trace so far, as a module and its config.
    pub(super) fn claims_trace(&mut self, name: &str) -> Option<(String, String)> {
        let (recorder, db, runner) = self.recording()?;
        recorder.outside(db, runner);
        recorder.module(name)
    }
}

/// Writes what the runner did as a trace of the claims model into the folder
/// `PRIORY_SHUFFLE_TRACE` names, one module and config a sequence (docs/daemon/claims-trace.md).
pub(super) fn write(shuffle: &mut super::driver::Shuffle) {
    static WRITTEN: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let Some(dir) = std::env::var_os("PRIORY_SHUFFLE_TRACE") else {
        return;
    };
    let at = WRITTEN.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let name = format!("trace_{}_{at}", std::process::id());
    if let Some((module, config)) = shuffle.claims_trace(&name) {
        let dir = std::path::Path::new(&dir);
        std::fs::create_dir_all(dir).expect("the trace folder");
        std::fs::write(dir.join(format!("{name}.tla")), module).expect("the trace writes");
        std::fs::write(dir.join(format!("{name}.cfg")), config).expect("the config writes");
    }
}
