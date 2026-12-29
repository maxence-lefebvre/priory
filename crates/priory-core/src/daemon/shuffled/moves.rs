//! The steps of a second runner, `b`, that wants work and answers the offers of this runner, `a`,
//! and the rules that keep a moved task from running twice or getting lost.

use super::driver::{Done, Shuffle};
use herdr_bus::Message;
use priory_intake::intake::{
    RUNNER_ALIVE, RUNNER_WANTED, TASK_CLAIMED, TASK_DECLINED, TASK_HELD, TASK_OFFERED,
};
use rusqlite::OptionalExtension;
use serde_json::json;
use std::collections::BTreeSet;

/// What a shuffle with moves keeps: whether the machine is full, and the offers `b` answered.
#[derive(Default)]
pub(super) struct Moving {
    pub(super) full: bool,
    answered: BTreeSet<String>,
}

fn skipped() -> Done {
    Done {
        skipped: true,
        ..Done::default()
    }
}

impl Shuffle {
    pub(super) fn full(&mut self, on: bool) -> Done {
        match self.moving.as_mut() {
            Some(moving) if moving.full != on => {
                moving.full = on;
                Done::default()
            }
            _ => skipped(),
        }
    }

    /// Runner `b`'s alive message, naming `offers`, and its want, at the clock's time.
    pub(super) fn want(&mut self) -> Done {
        if self.moving.is_none() {
            return skipped();
        }
        let alive = json!({ "runner": "b", "jam": false, "features": ["carried-says", "offers"] });
        self.deliver(Message::new(RUNNER_ALIVE, alive).subject("b"));
        let want = json!({
            "runner": "b", "want": self.id().to_string(),
            "room": { "memory_gb": 32, "disk_gb": 100, "load": 0.1, "ceiling": 19.8 },
            "full": {}, "clones": [],
        });
        self.deliver(Message::new(RUNNER_WANTED, want).subject("b"))
    }

    /// Runner `b`'s answer to the newest offer it has not answered, then what `a` sends on it.
    pub(super) fn reply(&mut self, how: u8) -> Done {
        let Some(moving) = self.moving.as_ref() else {
            return skipped();
        };
        let Some(offer) = self
            .delivered
            .iter()
            .rev()
            .find(|message| {
                message.kind == TASK_OFFERED && !moving.answered.contains(&message.id.to_string())
            })
            .cloned()
        else {
            return skipped();
        };
        let id = offer.id.to_string();
        if let Some(moving) = self.moving.as_mut() {
            moving.answered.insert(id.clone());
        }
        let key = offer.data["key"].as_str().unwrap_or_default().to_owned();
        let reply = match how % 3 {
            1 => Message::new(
                TASK_DECLINED,
                json!({ "key": key, "runner": "b", "from": "a", "offer": id,
                    "reason": "runner b has no workflow implement" }),
            ),
            _ => Message::new(
                TASK_CLAIMED,
                json!({ "key": key, "runner": "b", "request": offer.data["request"],
                    "from": "a", "offer": id }),
            ),
        };
        let done = self.deliver(reply.subject(&key));
        if how % 3 == 2
            && let Some(again) = self.delivered.last().cloned()
        {
            self.handle(again);
        }
        self.relay();
        done
    }

    /// As the daemon's tending does each pass: runner `a` offers the tasks that waited for room.
    pub(super) fn offer(&mut self) {
        if self.moving.is_none() {
            return;
        }
        crate::runners::moves::offer(&mut self.db, &self.factory, "a", self.now)
            .expect("the offers queue");
        self.relay();
    }
}

/// The reason of a task its runner dropped for a move.
const MOVED: &str = "moved to runner b: no room on a for %";

/// A task never runs twice and is never lost: no run of a moved task starts, no live run is of a
/// key another runner owns, each moved task's consent reached the log or waits to go out, and no
/// consent read back ends its key.
pub(super) fn broken(shuffle: &Shuffle) -> Option<String> {
    shuffle.moving.as_ref()?;
    let db = &shuffle.db;
    let one = |sql: &str| -> Option<i64> {
        db.query_row(sql, [MOVED], |row| row.get(0))
            .optional()
            .expect("tasks read")
    };
    if let Some(task) = one(
        "SELECT tasks.id FROM tasks JOIN runs ON runs.task = tasks.id WHERE tasks.reason LIKE ?1",
    ) {
        return Some(format!("task {task} ran and also moved to runner b"));
    }
    if let Some(task) = one(
        "SELECT runs.task FROM runs JOIN tasks ON tasks.id = runs.task
           JOIN claims ON claims.key = tasks.key
         WHERE runs.ended IS NULL AND claims.runner != 'a' AND ?1 IS NOT NULL",
    ) {
        return Some(format!("task {task} runs on a while runner b owns its key"));
    }
    // A consent that runner `a` read back passes the key, unless a claim took it first.
    if let Some(task) = one(
        "SELECT tasks.id FROM tasks JOIN claims ON claims.key = tasks.key
         WHERE tasks.reason LIKE ?1 AND claims.runner = 'a' AND claims.hold = 'ended'
           AND NOT EXISTS (SELECT 1 FROM tasks AS later WHERE later.key = tasks.key
             AND later.id > tasks.id)",
    ) {
        return Some(format!(
            "task {task} consented to a move and its key ended on a"
        ));
    }
    let moved: Vec<String> = db
        .prepare("SELECT key FROM tasks WHERE reason LIKE ?1")
        .expect("tasks read")
        .query_map([MOVED], |row| row.get(0))
        .expect("tasks read")
        .collect::<rusqlite::Result<_>>()
        .expect("tasks read");
    let queued: Vec<String> = db
        .prepare("SELECT message FROM sends")
        .expect("sends read")
        .query_map([], |row| row.get(0))
        .expect("sends read")
        .collect::<rusqlite::Result<_>>()
        .expect("sends read");
    let consent = |key: &str| {
        let held = |kind: &str, data: &serde_json::Value| {
            kind == TASK_HELD && data["key"] == key && data["outcome"] == "moved"
        };
        shuffle
            .delivered
            .iter()
            .any(|message| held(&message.kind, &message.data))
            || queued.iter().any(|text| {
                serde_json::from_str::<Message>(text)
                    .is_ok_and(|message| held(&message.kind, &message.data))
            })
    };
    moved
        .iter()
        .find(|key| !consent(key))
        .map(|key| format!("{key} moved without its consent on the log"))
}
