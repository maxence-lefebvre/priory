//! Memory grants in a shuffle: builds that live runs ask for, a machine whose free memory changes,
//! and the rule that a queue's head waiting for memory takes it before a lower task's build.

use super::driver::{Done, Shuffle};
use crate::memory::{self, Gate, Taken, Uses};
use crate::room::{self, Share};
use priory_runtime::room::Room;
use std::collections::BTreeSet;

/// The free memory a `Room` step picks, in GB, of 64: one run of 4 GB fits beside the 6.4 GB kept
/// free, then two, three, or any number.
const FREE: [u64; 4] = [64, 12, 16, 20];

const GB: u64 = 1 << 30;

impl Shuffle {
    pub(super) fn room(&self) -> Room {
        Room {
            memory_free: self.free * GB,
            memory_total: 64 * GB,
            disk_free: 1 << 40,
            disk_total: 1 << 40,
            // A full runner of a move shuffle has no room: its load is past any ceiling.
            load: if self.moving.as_ref().is_some_and(|moving| moving.full) {
                1_000.0
            } else {
                0.0
            },
            cpus: 64,
        }
    }

    pub(super) fn room_to(&mut self, free: u8) -> Done {
        self.free = FREE[usize::from(free) % FREE.len()];
        Done::default()
    }

    /// The live run of `task` ends each grant it holds, as its build ended, then asks for `gb` GB
    /// as `priory memory acquire` does, from this process, unless `gb` is 0.
    pub(super) fn build(&mut self, task: i64, gb: u8) -> Done {
        let Some(session) = self.live_session(task) else {
            return Done {
                skipped: true,
                ..Done::default()
            };
        };
        let grants = rows(
            &self.db,
            "SELECT id FROM grants WHERE task = ?1 ORDER BY id",
            task,
        );
        let count = grants.len();
        let mut gates: Vec<Gate> = grants
            .into_iter()
            .map(|grant| Gate::Release { grant })
            .collect();
        if gb > 0 {
            gates.push(Gate::Acquire {
                bytes: u64::from(gb) * GB,
                pid: std::process::id(),
                session: None,
                command: format!("build {count}"),
            });
        }
        let free = self.room();
        let measure = move || Ok(free.clone());
        let started = |pids: &BTreeSet<u32>| {
            pids.iter()
                .map(|pid| (*pid, memory::started(*pid)))
                .collect()
        };
        // No run is measured, so each promises its agent's whole memory, as the queue counts it.
        let uses = Uses {
            room: &measure,
            started: &started,
            tree: &|_, _| 0,
            run: &|_, _, _| None,
        };
        let share = Share::of(&self.factory, None);
        let sender = memory::Sender::Run(session);
        for gate in gates {
            let mut taken = Taken::new(&uses);
            memory::gate(
                &mut self.db,
                &gate,
                &sender,
                &self.factory,
                &share,
                None,
                &mut taken,
            )
            .expect("the gate applies")
            // A grant of the task's earlier run is not this run's to end.
            .ok();
        }
        Done::default()
    }
}

fn rows(db: &rusqlite::Connection, sql: &str, task: i64) -> Vec<i64> {
    db.prepare(sql)
        .expect("grants read")
        .query_map([task], |row| row.get(0))
        .expect("grants read")
        .collect::<rusqlite::Result<_>>()
        .expect("grants read")
}

/// The queue's head that waits for memory, and the held grants, before a step.
pub(super) struct Before {
    head: Option<i64>,
    held: BTreeSet<i64>,
}

pub(super) fn before(shuffle: &Shuffle) -> Before {
    let head = shuffle
        .db
        .query_row(
            "SELECT task FROM jams WHERE runner IS NULL AND ended IS NULL AND resource = 'memory'",
            [],
            |row| row.get(0),
        )
        .ok();
    let held = shuffle
        .db
        .prepare("SELECT id FROM grants WHERE state = 'held'")
        .expect("grants read")
        .query_map([], |row| row.get(0))
        .expect("grants read")
        .collect::<rusqlite::Result<_>>()
        .expect("grants read");
    Before { head, held }
}

/// A head that waited for memory before a step and still waits after its pass would fit without
/// the builds the step granted to tasks behind it in start order (room.md, Memory gate).
pub(super) fn head_first(shuffle: &Shuffle, before: &Before) -> Option<String> {
    let head = before.head?;
    let db = &shuffle.db;
    let waits: bool = db
        .query_row(
            "SELECT state IN ('queued', 'ready')
               AND NOT EXISTS (SELECT 1 FROM runs WHERE task = tasks.id AND ended IS NULL)
             FROM tasks WHERE id = ?1",
            [head],
            |row| row.get(0),
        )
        .expect("the head reads");
    if !waits {
        return None;
    }
    let order = db
        .prepare(&format!(
            "SELECT id FROM tasks WHERE id = ?1 OR id IN (SELECT task FROM grants)
             ORDER BY {}",
            crate::state::START_ORDER
        ))
        .expect("the order reads")
        .query_map([head], |row| row.get::<_, i64>(0))
        .expect("the order reads")
        .collect::<rusqlite::Result<Vec<_>>>()
        .expect("the order reads");
    let behind: BTreeSet<i64> = order
        .into_iter()
        .skip_while(|task| *task != head)
        .skip(1)
        .collect();
    let promised = crate::state::promised(db, &shuffle.factory)
        .expect("promises read")
        .memory;
    let share = Share::of(&shuffle.factory, None);
    let need = room::need(
        shuffle
            .factory
            .agents
            .get("implementer")
            .map(|agent| &agent.value),
    )
    .memory;
    let granted = db
        .prepare("SELECT id, task, bytes FROM grants WHERE state = 'held' AND task IS NOT NULL")
        .expect("grants read")
        .query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, i64>(2)?,
            ))
        })
        .expect("grants read")
        .collect::<rusqlite::Result<Vec<_>>>()
        .expect("grants read");
    let new: Vec<(i64, i64, i64)> = granted
        .into_iter()
        .filter(|(grant, task, _)| !before.held.contains(grant) && behind.contains(task))
        .collect();
    let taken: u64 = new.iter().map(|(.., bytes)| *bytes as u64).sum();
    (!new.is_empty()
        && room::fits(
            &shuffle.room(),
            &share,
            promised.saturating_sub(taken),
            need,
        ))
    .then(|| format!("grants {new:?} of tasks behind task {head} took the memory it waits for"))
}

#[cfg(test)]
mod tests {
    use super::super::{Step, play};
    use super::*;

    /// Two runs of band `today` on 20 GB free, one with a 2 GB build, then a task of band `now`
    /// that waits for memory, while the other run asks for 6 GB and the first build ends.
    const STEPS: [Step; 7] = [
        Step::Room { free: 3 },
        Step::Request { issue: 0 },
        Step::Request { issue: 1 },
        Step::Build { task: 0, gb: 2 },
        Step::Urgent { issue: 0 },
        Step::Build { task: 1, gb: 6 },
        Step::Build { task: 0, gb: 2 },
    ];

    #[test]
    fn a_waiting_run_in_band_now_starts_before_the_builds_of_band_today() {
        assert_eq!(play(&STEPS), Ok(()));
        let mut shuffle = Shuffle::new(0);
        for step in &STEPS {
            if !shuffle.apply(step).skipped {
                shuffle.pass();
            }
        }

        assert!(shuffle.live_session(3).is_some(), "the head started");
        let waiting = rows(
            &shuffle.db,
            "SELECT bytes / 1073741824 FROM grants WHERE state = 'waiting' AND task != ?1
             ORDER BY id",
            3,
        );
        assert_eq!(waiting, [6, 2], "both builds wait behind it");
    }
}
