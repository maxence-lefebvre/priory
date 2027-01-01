use super::*;

/// How long one pass's reads serve the lines after it: the daemon's pace between two passes.
const FRESH: Duration = Duration::from_secs(1);

/// What the gate read of the machine in one pass, shared by the pass's lines: the room, when each
/// holder started, and each holder's and run's memory. The grants and runs come from the state
/// file on each line, so what one line grants or ends counts for the next at once.
pub(crate) struct Taken<'a> {
    uses: &'a Uses<'a>,
    room: Option<Result<Room, String>>,
    starts: Starts,
    seen: BTreeSet<u32>,
    trees: BTreeMap<i64, u64>,
    runs: BTreeMap<i64, Option<u64>>,
    since: Instant,
}

impl<'a> Taken<'a> {
    pub(crate) fn new(uses: &'a Uses<'a>) -> Taken<'a> {
        Taken {
            uses,
            room: None,
            starts: Starts::new(),
            seen: BTreeSet::new(),
            trees: BTreeMap::new(),
            runs: BTreeMap::new(),
            since: priory_runtime::clock::instant(),
        }
    }

    /// Forgets what this pass read once it is `FRESH` old, so the next line reads again.
    fn renew(&mut self) {
        if priory_runtime::clock::since(self.since) >= FRESH {
            self.forget();
        }
    }

    /// Forgets what this pass read, so the room and the memory it holds are read together again.
    /// A command handed its grant, or a run that started, takes memory the room read before it
    /// still counts as free.
    pub(super) fn forget(&mut self) {
        *self = Taken::new(self.uses);
    }

    pub(super) fn room(&mut self) -> Result<Room, String> {
        self.room.get_or_insert_with(self.uses.room).clone()
    }

    /// When each of `pids` started, read once a pass. A pid read for the first time is read now.
    pub(super) fn starts(&mut self, pids: &BTreeSet<u32>) -> Starts {
        let unread: BTreeSet<u32> = pids
            .iter()
            .filter(|pid| !self.starts.contains_key(pid))
            .copied()
            .collect();
        if !unread.is_empty() {
            self.starts.extend((self.uses.started)(&unread));
        }
        pids.iter()
            .map(|pid| (*pid, self.starts[pid].clone()))
            .collect()
    }

    pub(super) fn tree(&mut self, grant: i64, pid: u32) -> u64 {
        *self
            .trees
            .entry(grant)
            .or_insert_with(|| (self.uses.tree)(pid, &mut self.seen))
    }

    pub(super) fn run(&mut self, run: i64, tmux: &str, session: &str) -> Option<u64> {
        *self
            .runs
            .entry(run)
            .or_insert_with(|| (self.uses.run)(run, tmux, session))
    }
}

thread_local! {
    /// The daemon's reads for its current pass.
    static DAEMON: RefCell<Taken<'static>> = RefCell::new(Taken::new(&MEASURED));
}

/// `gate`, with the reads the daemon's current pass shares.
pub(crate) fn gate_now(
    db: &mut Connection,
    message: &Gate,
    sender: &Sender,
    factory: &Factory,
    share: &Share,
    give_up_after: Option<Duration>,
) -> rusqlite::Result<Result<String, String>> {
    with_daemon(|taken| gate(db, message, sender, factory, share, give_up_after, taken))
}

/// Forgets the reads of the daemon's current pass, as a run that starts makes them stale.
pub(crate) fn forget() {
    DAEMON.with_borrow_mut(Taken::forget);
}

pub(super) fn with_daemon<T>(apply: impl FnOnce(&mut Taken<'static>) -> T) -> T {
    DAEMON.with_borrow_mut(|taken| {
        taken.renew();
        apply(taken)
    })
}

#[cfg(test)]
mod tests {
    use super::super::tests::{GB, one_run, room, share};
    use super::*;
    use std::cell::Cell;

    /// A state with 20 live runs, each of its own task, and 20 waiting grants of 30 GB, one for
    /// each task, which never fit. Each has waited past `PATIENCE`, so a pass reads every one.
    fn crowded() -> (Connection, Vec<i64>) {
        let db = one_run();
        for task in 2..=20 {
            db.execute(
                "INSERT INTO tasks (key, workflow, step, state, band, lane, lane_derived, trigger,
                   source, entered)
                 SELECT 'cli:' || ?1, workflow, step, state, band, lane, lane_derived, trigger,
                   source, entered FROM tasks WHERE id = 1",
                [task],
            )
            .unwrap();
            db.execute(
                "INSERT INTO runs (task, step, agent, tmux, session)
                 VALUES (?1, 'implement', 'implementer', 'priory-' || ?1, 's' || ?1)",
                [task],
            )
            .unwrap();
        }
        let pid = std::process::id();
        let grants = (1..=20)
            .map(|task| {
                db.execute(
                    "INSERT INTO grants (bytes, pid, started, task, command, created)
                     VALUES (?1, ?2, ?3, ?4, 'build', strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-600 seconds'))",
                    params![(30 * GB) as i64, pid, start_time(pid), task],
                )
                .unwrap();
                db.last_insert_rowid()
            })
            .collect();
        (db, grants)
    }

    #[test]
    fn a_pass_of_twenty_polls_reads_each_run_holder_and_the_room_once() {
        let (mut db, grants) = crowded();
        let (rooms, starts, runs) = (Cell::new(0), Cell::new(0), Cell::new(0));
        let measure = || {
            rooms.set(rooms.get() + 1);
            Ok(room())
        };
        let started = |pids: &BTreeSet<u32>| {
            starts.set(starts.get() + pids.len());
            started_each(pids)
        };
        let used = |_, _: &str, _: &str| {
            runs.set(runs.get() + 1);
            Some(0)
        };
        let uses = Uses {
            room: &measure,
            started: &started,
            tree: &|_, _| 0,
            run: &used,
        };
        let mut taken = Taken::new(&uses);

        for grant in grants {
            let poll = Gate::Poll {
                grant,
                waited: None,
                wait: false,
            };
            let reply = gate(
                &mut db,
                &poll,
                &Sender::Person,
                &Factory::default(),
                &share(),
                None,
                &mut taken,
            )
            .unwrap();
            assert_eq!(reply, Ok(format!("{grant} waiting")));
        }

        // Without the shared reads, each line read all 20 runs, the room and the holder's start.
        assert_eq!((runs.get(), rooms.get(), starts.get()), (20, 1, 1));
    }

    #[test]
    fn a_grant_handed_to_its_command_and_a_pass_past_fresh_read_the_room_again() {
        let (mut db, grants) = crowded();
        let rooms = Cell::new(0);
        let measure = || {
            rooms.set(rooms.get() + 1);
            Ok(room())
        };
        let uses = Uses {
            room: &measure,
            started: &started_each,
            tree: &|_, _| 0,
            run: &|_, _, _| Some(0),
        };
        let mut taken = Taken::new(&uses);
        let grant = grants[0];
        let poll = |db: &mut Connection, taken: &mut Taken| {
            let poll = Gate::Poll {
                grant,
                waited: None,
                wait: false,
            };
            let share = share();
            gate(
                db,
                &poll,
                &Sender::Person,
                &Factory::default(),
                &share,
                None,
                taken,
            )
            .unwrap()
        };
        let _ = poll(&mut db, &mut taken);
        let _ = poll(&mut db, &mut taken);
        assert_eq!(rooms.get(), 1, "one pass reads the room once");

        // Its command takes memory that the room read before it still counts as free.
        db.execute("UPDATE grants SET state = 'held' WHERE id = ?1", [grant])
            .unwrap();
        let run = Gate::Run {
            grant,
            pid: std::process::id(),
        };
        let share = share();
        let handed = gate(
            &mut db,
            &run,
            &Sender::Person,
            &Factory::default(),
            &share,
            None,
            &mut taken,
        );
        assert_eq!(handed.unwrap(), Ok(format!("{grant} held")));
        let _ = poll(&mut db, &mut taken);
        assert_eq!(rooms.get(), 2, "the hand-over forgets the pass's reads");

        taken.renew();
        let _ = poll(&mut db, &mut taken);
        assert_eq!(rooms.get(), 2, "a fresh pass keeps them");
        std::thread::sleep(FRESH);
        taken.renew();
        let _ = poll(&mut db, &mut taken);
        assert_eq!(rooms.get(), 3, "a pass past FRESH reads again");
    }
}
