//! The parts of a pass that `[daemon] skip_quiet` skips while nothing they read changed.
//!
//! A part records the tables its statements read, as the server's kept listings do, with their
//! counts of changes before it began. A later pass skips it while those counts stand and its own
//! next due time has not come. Every `FULL`, a pass runs every part, and names in the log each one
//! that wrote something although it would have been skipped.

use super::*;
use crate::shared::tables::{Marks, Recording, Used};
use jiff::Timestamp;

/// How often a pass runs every part, whatever the counts say.
pub(super) const FULL: Duration = Duration::from_secs(30);

/// What a part read when it last ran, and when it is due again with nothing changed.
struct Kept {
    used: Used,
    due: Option<Timestamp>,
}

/// The parts this daemon skips, and what each read when it last ran.
#[derive(Default)]
pub(super) struct Skips {
    on: bool,
    /// When the last full pass began.
    full: Option<Instant>,
    /// Whether this pass runs every part.
    all: bool,
    now: Option<Timestamp>,
    /// The marks of the pass, with this connection's count of changes when they were read.
    marks: Option<(Marks, u64)>,
    kept: HashMap<&'static str, Kept>,
    /// The parts that read a table without counts, each named once in the log.
    unkept: std::collections::HashSet<&'static str>,
}

/// A part that runs, with what it needs to be kept after.
pub(super) struct Running {
    name: &'static str,
    recording: Option<(Recording, Marks)>,
    /// Whether a pass that was not full would have skipped it.
    skippable: bool,
    changes: u64,
}

impl Skips {
    /// Starts a pass at `now`, on the clock and on the clock of the state's timestamps. With
    /// `on` false, as without `[daemon] skip_quiet`, every part runs.
    pub(super) fn pass(&mut self, on: bool, now: Instant, at: Timestamp) {
        if !on {
            self.kept.clear();
        }
        self.on = on;
        self.all = !self.on || self.full.is_none_or(|full| now >= full + FULL);
        if self.all {
            self.full = Some(now);
        }
        self.now = Some(at);
        self.marks = None;
    }

    /// Runs every part in the next passes, as after a reload of the factory.
    pub(super) fn forget(&mut self) {
        self.kept.clear();
    }

    /// The marks as of now: those of the pass while this connection wrote nothing since.
    fn marks(&mut self, db: &Connection) -> rusqlite::Result<Marks> {
        let changes = db.total_changes();
        if let Some((marks, at)) = &self.marks
            && *at == changes
        {
            return Ok(marks.clone());
        }
        let marks = Marks::read(db)?;
        self.marks = Some((marks.clone(), changes));
        Ok(marks)
    }

    /// Runs part `name` with `step`, unless the pass skips it, when it returns the default. `due`
    /// reads when it is next due with nothing changed, after it ran. `busy` says it holds work in
    /// flight, which no table shows.
    pub(super) fn run<T: Default, E: From<rusqlite::Error>>(
        &mut self,
        db: &mut Connection,
        name: &'static str,
        busy: bool,
        now: Timestamp,
        step: impl FnOnce(&mut Connection) -> Result<T, E>,
        due: impl FnOnce(&Connection) -> rusqlite::Result<Option<Timestamp>>,
    ) -> Result<T, E> {
        let (value, miss) = self.attempt(db, name, busy, now, step, due)?;
        if let Some(miss) = miss {
            eprintln!("{miss}");
        }
        Ok(value)
    }

    /// Runs part `name` as `run` does, and returns the line that names a miss, if it found one.
    fn attempt<T: Default, E: From<rusqlite::Error>>(
        &mut self,
        db: &mut Connection,
        name: &'static str,
        busy: bool,
        now: Timestamp,
        step: impl FnOnce(&mut Connection) -> Result<T, E>,
        due: impl FnOnce(&Connection) -> rusqlite::Result<Option<Timestamp>>,
    ) -> Result<(T, Option<String>), E> {
        let _ = now;
        let Some(running) = self.begin(db, name, busy)? else {
            return Ok((T::default(), None));
        };
        let value = match step(db) {
            Ok(value) => value,
            Err(error) => {
                self.drop_part(db, running);
                return Err(error);
            }
        };
        let due = match running.recording.is_some() {
            true => due(db)?,
            false => None,
        };
        let miss = self.end(db, running, due)?;
        Ok((value, miss))
    }

    /// Drops what part `running` read, as after an error: it runs again in the next pass.
    fn drop_part(&mut self, db: &Connection, running: Running) {
        if let Some((recording, _)) = running.recording {
            recording.finish(db);
        }
        self.kept.remove(running.name);
    }

    /// Whether part `name` runs in this pass, and if so, what it records while it runs. `busy`
    /// says it holds work in flight, which no table shows.
    fn begin(
        &mut self,
        db: &Connection,
        name: &'static str,
        busy: bool,
    ) -> rusqlite::Result<Option<Running>> {
        ticks::profiled_part(name);
        let changes = db.total_changes();
        if !self.on {
            return Ok(Some(Running {
                name,
                recording: None,
                skippable: false,
                changes,
            }));
        }
        let marks = self.marks(db)?;
        let now = self.now.unwrap_or_else(Timestamp::now);
        let skippable = !busy
            && self.kept.get(name).is_some_and(|kept| {
                marks.stand(&kept.used) && kept.due.is_none_or(|due| now < due)
            });
        if skippable && !self.all {
            return Ok(None);
        }
        Ok(Some(Running {
            name,
            recording: Some((Recording::start(db), marks)),
            skippable,
            changes,
        }))
    }

    /// Keeps what part `running` read, and `due`, when it is next due with nothing changed.
    fn end(
        &mut self,
        db: &Connection,
        running: Running,
        due: Option<Timestamp>,
    ) -> rusqlite::Result<Option<String>> {
        let Some((recording, marks)) = running.recording else {
            return Ok(None);
        };
        let read = recording.finish(db);
        let miss = (running.skippable && db.total_changes() != running.changes).then(|| {
            format!(
                "priory daemon: a full pass found work in {} that the passes before it skipped",
                running.name
            )
        });
        let used = match &read {
            Some(read) => marks.used(db, read)?,
            None => None,
        };
        if used.is_none() && self.unkept.insert(running.name) {
            let tables = match &read {
                Some(read) => crate::shared::tables::uncounted(db, read)?.join(", "),
                None => "tables it could not watch".to_owned(),
            };
            eprintln!(
                "priory daemon: {} reads {tables} without counts of changes, so it runs on every pass",
                running.name
            );
        }
        match used {
            Some(used) => {
                self.kept.insert(running.name, Kept { used, due });
            }
            None => {
                self.kept.remove(running.name);
            }
        }
        Ok(miss)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::SignedDuration;

    fn seconds(at: Timestamp, seconds: i64) -> Timestamp {
        at + SignedDuration::from_secs(seconds)
    }

    /// A part that counts the open snoozes, and how often it ran.
    fn snoozes(
        skips: &mut Skips,
        db: &mut Connection,
        ran: &mut u32,
        now: Timestamp,
        due: Option<Timestamp>,
    ) {
        let read = |db: &mut Connection| {
            *ran += 1;
            db.query_row(
                "SELECT count(*) FROM snoozes WHERE ended IS NULL",
                [],
                |row| row.get::<_, i64>(0),
            )
        };
        skips
            .run(db, "snoozes", false, now, read, |_| Ok(due))
            .expect("the part runs");
    }

    fn snooze(db: &Connection) {
        db.execute_batch(
            "INSERT OR IGNORE INTO tasks (id, key, workflow, step, state, trigger, source)
               VALUES (1, 'k', 'w', 'a', 'asleep', 'cli', 's');
             INSERT INTO snoozes (kind, item, task, snoozed, until)
               VALUES ('ask', (SELECT count(*) FROM snoozes) + 1, 1, '2026-01-01T00:00:00Z', '2026-01-02T00:00:00Z');",
        )
        .expect("a snooze is stored");
    }

    /// A part that stores a snooze when `write` says so, a change no count shows, and the line
    /// of the miss it found, if any.
    fn writes(
        skips: &mut Skips,
        db: &mut Connection,
        write: bool,
        now: Timestamp,
        due: Option<Timestamp>,
    ) -> Option<String> {
        let step = |db: &mut Connection| {
            if write {
                snooze(db);
            }
            db.query_row("SELECT count(*) FROM tasks", [], |row| row.get::<_, i64>(0))
        };
        let (_, miss) = skips
            .attempt(db, "writes", false, now, step, |_| Ok(due))
            .expect("the part runs");
        miss
    }

    #[test]
    fn a_part_runs_again_only_after_a_write_to_a_table_it_read() {
        let mut db = state::memory();
        let (start, at) = (Instant::now(), Timestamp::now());
        let mut skips = Skips::default();
        let mut ran = 0;
        for second in 0..3 {
            skips.pass(true, start + Duration::from_secs(second), at);
            snoozes(&mut skips, &mut db, &mut ran, at, None);
        }
        assert_eq!(ran, 1, "the passes after the first skip it");

        snooze(&db);
        skips.pass(true, start + Duration::from_secs(3), at);
        snoozes(&mut skips, &mut db, &mut ran, at, None);
        assert_eq!(ran, 2, "a new snooze makes it run");

        skips.pass(true, start + Duration::from_secs(4), at);
        snooze(&db);
        snoozes(&mut skips, &mut db, &mut ran, at, None);
        assert_eq!(ran, 3, "a write earlier in the same pass makes it run");
    }

    #[test]
    fn a_part_runs_at_its_due_time_with_nothing_changed() {
        let mut db = state::memory();
        let (start, at) = (Instant::now(), Timestamp::now());
        let due = seconds(at, 10);
        let mut skips = Skips::default();
        let mut ran = 0;
        for second in [0, 5, 9] {
            let later = seconds(at, second);
            skips.pass(true, start + Duration::from_secs(second as u64), later);
            snoozes(&mut skips, &mut db, &mut ran, later, Some(due));
        }
        assert_eq!(ran, 1);

        skips.pass(true, start + Duration::from_secs(10), due);
        snoozes(&mut skips, &mut db, &mut ran, due, None);
        assert_eq!(ran, 2, "it runs at its due time");
    }

    #[test]
    fn a_part_due_after_its_pass_began_runs_in_that_pass() {
        let mut db = state::memory();
        let (start, at) = (Instant::now(), Timestamp::now());
        let due = seconds(at, 10);
        let mut skips = Skips::default();
        let mut ran = 0;
        skips.pass(true, start, at);
        snoozes(&mut skips, &mut db, &mut ran, at, Some(due));

        // The pass began a second before the due time, and reached the part 2 s later.
        skips.pass(true, start + Duration::from_secs(9), seconds(at, 9));
        snoozes(&mut skips, &mut db, &mut ran, seconds(at, 11), None);
        assert_eq!(ran, 2, "the part's own clock says it is due");
    }

    #[test]
    fn a_full_pass_names_no_miss_for_work_that_came_due_after_the_pass_began() {
        let mut db = state::memory();
        let (start, at) = (Instant::now(), Timestamp::now());
        let due = seconds(at, 29);
        let mut skips = Skips::default();
        skips.pass(true, start, at);
        writes(&mut skips, &mut db, false, at, Some(due));

        skips.pass(true, start + FULL, seconds(at, 28));
        let miss = writes(&mut skips, &mut db, true, seconds(at, 30), None);
        assert_eq!(miss, None);
    }

    #[test]
    fn a_full_pass_names_the_miss_of_a_change_no_count_shows() {
        let mut db = state::memory();
        let (start, at) = (Instant::now(), Timestamp::now());
        let due = seconds(Timestamp::now(), 3600);
        let mut skips = Skips::default();
        skips.pass(true, start, at);
        writes(&mut skips, &mut db, false, at, Some(due));

        skips.pass(true, start + FULL, seconds(at, 30));
        let miss = writes(&mut skips, &mut db, true, seconds(at, 30), None);
        assert!(
            miss.is_some_and(|miss| miss.contains(&due.to_string())),
            "the line names the due time it kept"
        );
    }

    #[test]
    fn a_full_pass_names_no_miss_for_a_dialog_that_joins_the_desk_during_the_tick() {
        let mut db = state::memory();
        db.execute_batch(
            "INSERT INTO tasks (id, key, workflow, step, state, trigger, source)
               VALUES (1, 'k', 'w', 'a', 'running', 'cli', 's');
             INSERT INTO runs (id, task, step, tmux, session) VALUES (1, 1, 'a', 't', 's');
             INSERT INTO outbox (task, run, text, state) VALUES (1, 1, 'go on', 'queued');",
        )
        .unwrap();
        let wall = Timestamp::now();
        let due = Timestamp::from_second(wall.as_second() + 2).unwrap();
        let since = seconds(due, -30).strftime("%Y-%m-%dT%H:%M:%SZ").to_string();
        db.execute(
            "INSERT INTO run_dialogs (run, since) VALUES (1, ?1)",
            [since],
        )
        .unwrap();
        let every = Duration::from_secs(30 * 60);
        let tick = |skips: &mut Skips, db: &mut Connection, now: Timestamp| {
            let step = |db: &mut Connection| crate::repeat::tick(db, every, now);
            let next = |db: &Connection| crate::repeat::next(db, every, now);
            skips
                .attempt(db, "repeat::tick", false, now, step, next)
                .unwrap()
                .1
        };
        let (start, mut skips) = (Instant::now(), Skips::default());
        skips.pass(true, start, wall);
        assert_eq!(tick(&mut skips, &mut db, wall), None);
        while Timestamp::now() < due {
            std::thread::sleep(Duration::from_millis(50));
        }

        // The tick read its clock just before the dialog's due second, and its statements after.
        let now = due - SignedDuration::from_millis(1);
        skips.pass(true, start + FULL, now);
        assert_eq!(tick(&mut skips, &mut db, now), None);
        let told: i64 = db
            .query_row("SELECT count(*) FROM repeats", [], |row| row.get(0))
            .unwrap();
        assert_eq!(told, 1, "the tick began the dialog's repeat");
    }

    #[test]
    fn without_the_key_every_part_runs_on_every_pass() {
        let mut db = state::memory();
        let (start, at) = (Instant::now(), Timestamp::now());
        let mut skips = Skips::default();
        let mut ran = 0;
        for second in 0..5 {
            skips.pass(false, start + Duration::from_secs(second), at);
            snoozes(&mut skips, &mut db, &mut ran, at, None);
        }
        assert_eq!(ran, 5);
    }

    #[test]
    fn a_full_pass_runs_every_part() {
        let mut db = state::memory();
        let (start, at) = (Instant::now(), Timestamp::now());
        let mut skips = Skips::default();
        let mut ran = 0;
        for second in [0, 1, FULL.as_secs() - 1, FULL.as_secs()] {
            skips.pass(true, start + Duration::from_secs(second), at);
            snoozes(&mut skips, &mut db, &mut ran, at, None);
        }
        assert_eq!(
            ran, 2,
            "the first pass and the one {FULL:?} after it run it"
        );
    }

    #[test]
    fn a_part_that_reads_an_uncounted_table_runs_on_every_pass() {
        let mut db = state::memory();
        db.execute_batch("CREATE TABLE uncounted (x)").unwrap();
        let (start, at) = (Instant::now(), Timestamp::now());
        let mut skips = Skips::default();
        let mut ran = 0;
        for second in 0..3 {
            skips.pass(true, start + Duration::from_secs(second), at);
            let read = |db: &mut Connection| {
                ran += 1;
                db.query_row("SELECT count(*) FROM uncounted", [], |row| {
                    row.get::<_, i64>(0)
                })
            };
            skips
                .run(&mut db, "uncounted", false, at, read, |_| Ok(None))
                .unwrap();
        }
        assert_eq!(ran, 3);
    }
}
