use super::*;
use std::cell::Cell;

/// The queue's first task that waits for room, as its open jam names it: no run of it is live yet.
pub(super) struct Head {
    task: i64,
    /// What it lacks, as `room::Short` names it: `memory`, `disk`, `CPU` or `unmeasured`.
    resource: String,
    /// The memory its step's agent declares.
    need: u64,
    /// Whether the queue has waited past `PATIENCE`.
    overdue: bool,
}

thread_local! {
    /// The open jam's id, and when each task first became its head.
    static HEADED: RefCell<Option<(i64, BTreeMap<i64, String>)>> = const { RefCell::new(None) };
    /// The task that the queue would start but that waits for the log to clear its claim.
    static FOR_LOG: Cell<Option<i64>> = const { Cell::new(None) };
}

/// Notes that the queue's next start, `task`, waits for the log rather than for room, or with
/// None that no start waits for it. A head that waits for the log holds back no grant: an outage
/// would hold every build back with it.
pub(crate) fn waits_for_log(task: Option<i64>) {
    FOR_LOG.set(task);
}

/// The head that waits for room in this runner's queue, at the time `now`. Its patience counts
/// from when it became the head, not from when the jam opened: a new task in band `now` that
/// passes the jam's head waits `PATIENCE` itself. A daemon that starts counts from the jam's start.
pub(super) fn read(
    db: &Connection,
    factory: &Factory,
    now: &str,
) -> rusqlite::Result<Option<Head>> {
    let found = db
        .prepare_cached(
            "SELECT jams.id, jams.task, jams.resource, jams.since, tasks.workflow, tasks.step
             FROM jams JOIN tasks ON tasks.id = jams.task
             WHERE jams.runner IS NULL AND jams.ended IS NULL
               AND tasks.state IN ('queued', 'ready')
               AND NOT EXISTS (SELECT 1 FROM runs WHERE runs.task = tasks.id AND runs.ended IS NULL)",
        )?
        .query_row([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
            ))
        })
        .optional()?;
    let Some((jam, task, resource, opened, workflow, step)) = found else {
        return Ok(None);
    };
    if FOR_LOG.get() == Some(task) {
        return Ok(None);
    }
    let since = HEADED.with_borrow_mut(|headed| {
        if !matches!(headed, Some((was, _)) if *was == jam) {
            *headed = Some((jam, BTreeMap::new()));
        }
        let (_, heads) = headed.as_mut().expect("the jam's heads are set");
        // The jam's first head has waited since the jam opened; a later one became it now. Two
        // heads that take turns each keep their first time, so neither waits afresh.
        let first = if heads.is_empty() {
            opened
        } else {
            now.to_owned()
        };
        heads.entry(task).or_insert(first).clone()
    });
    let overdue = db
        .prepare_cached("SELECT ?1 <= strftime('%Y-%m-%dT%H:%M:%SZ', ?2, ?3)")?
        .query_row(params![since, now, PATIENCE], |row| row.get(0))?;
    let step = factory
        .workflows
        .get(&workflow)
        .and_then(|workflow| workflow.value.step(&step));
    // A debate's step names the agent whose turn comes next, as admission reads it.
    let agent = match step.and_then(|step| Some((step, step.debate.as_ref()?))) {
        Some((step, debate)) => Some(crate::debate::speaker_of(db, task, step, debate)?),
        None => step.and_then(|step| step.agent.clone()),
    };
    let agent = agent
        .and_then(|agent| factory.agents.get(&agent))
        .map(|agent| &agent.value);
    Ok(Some(Head {
        task,
        resource,
        need: room::need(agent).memory,
        overdue,
    }))
}

/// One `admit` pass's view of the head: which tasks' grants come after it, and what it found.
pub(super) struct Queue {
    head: Option<Head>,
    /// The tasks of waiting grants after the head in start order.
    behind: BTreeSet<i64>,
    /// Whether some grant was given within `RELEASE`.
    held: bool,
    /// Whether the head fits once the held grants that may end soon have ended, once asked.
    fits_next: Option<bool>,
}

impl Queue {
    pub(super) fn new(db: &Connection, head: Option<Head>, now: &str) -> rusqlite::Result<Queue> {
        let mut behind = BTreeSet::new();
        if let Some(head) = &head {
            // A task that holds a grant asks for a nested one, as a build that runs a test: it
            // would wait on its own grant's end, so its order stays the gate's own. A lease older
            // than `RELEASE` is no build that waits on its nested grant.
            let mut statement = db.prepare_cached(&format!(
                "SELECT id FROM tasks WHERE id = ?1
                   OR id IN (SELECT task FROM grants WHERE state = 'waiting')
                   AND id NOT IN (SELECT task FROM grants
                     WHERE state = 'held' AND task IS NOT NULL
                       AND granted > strftime('%Y-%m-%dT%H:%M:%SZ', ?2, ?3))
                 ORDER BY {}",
                state::START_ORDER
            ))?;
            let order = statement
                .query_map(params![head.task, now, RELEASE], |row| row.get::<_, i64>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            behind.extend(
                order
                    .into_iter()
                    .skip_while(|task| *task != head.task)
                    .skip(1),
            );
        }
        // A lease older than `RELEASE`, such as a dev server's, is no build that will end.
        let held = db
            .prepare_cached(
                "SELECT EXISTS (SELECT 1 FROM grants WHERE state = 'held'
                   AND granted > strftime('%Y-%m-%dT%H:%M:%SZ', ?1, ?2))",
            )?
            .query_row(params![now, RELEASE], |row| row.get(0))?;
        Ok(Queue {
            head,
            behind,
            held,
            fits_next: None,
        })
    }

    /// Whether a grant of `task` comes after the head in start order.
    pub(super) fn waits_behind(&self, task: Option<i64>) -> bool {
        task.is_some_and(|task| self.behind.contains(&task))
    }

    /// Notes a grant this pass made.
    pub(super) fn granted(&mut self) {
        self.held = true;
    }

    /// Whether the head holds back a grant of `bytes` of a task behind it, where the live runs and
    /// held grants promise `promised`, so that freed memory goes to the head first. A person's
    /// grant, the head task's own and those of tasks ahead of it keep their order.
    ///
    /// A head short of memory keeps its memory from a grant that would leave it unable to start,
    /// as the queue counts the grant in full beside its run's promise. Past `PATIENCE`, a
    /// grant passes a head that would still not fit once the held grants ended, as a grant passes a
    /// grant. A head short of CPU holds back grants while one is held, since builds make the load;
    /// with none held, the load is not theirs to free, and holding grants back would gain nothing.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn holds_back(
        &mut self,
        db: &Connection,
        factory: &Factory,
        share: &Share,
        room: &Room,
        now: &str,
        taken: &RefCell<&mut Taken>,
        promised: u64,
        bytes: u64,
    ) -> rusqlite::Result<bool> {
        let Some(head) = &self.head else {
            return Ok(false);
        };
        match head.resource.as_str() {
            "memory" => {
                if room::fits(room, share, promised.saturating_add(head.need), bytes) {
                    return Ok(false);
                }
                if !head.overdue {
                    return Ok(true);
                }
                let fits_next = match self.fits_next {
                    Some(fits) => fits,
                    None => {
                        let (room, promised) =
                            released(db, factory, room, now, Some(head.task), taken)?;
                        *self
                            .fits_next
                            .insert(room::fits(&room, share, promised, head.need))
                    }
                };
                Ok(fits_next)
            }
            "CPU" => Ok(self.held),
            _ => Ok(false),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{GB, NOW, held, room, share, states, wait};
    use super::*;

    /// A state with task 1 in band `later`, whose run ended so it promises nothing, and task 2 in
    /// band `now`, which needs 4 GB, waits for `resource` and has waited `ago` seconds.
    fn behind_a_head(resource: &str, ago: u64) -> Connection {
        let db = super::super::tests::one_run();
        db.execute_batch(
            "INSERT OR REPLACE INTO bands (name, rank) VALUES ('now', 0), ('later', 2);
             UPDATE tasks SET band = 'later';
             UPDATE runs SET ended = '2026-01-01T00:00:00Z';
             INSERT INTO tasks
               (key, workflow, step, state, band, lane, lane_derived, trigger, source, entered)
             VALUES ('cli:2', 'build', 'implement', 'queued', 'now', 'cli', 0, 'cli', 'a',
               strftime('%Y-%m-%dT%H:%M:%fZ', 'now'));",
        )
        .unwrap();
        db.execute(
            "INSERT INTO jams (task, resource, since)
             VALUES (2, ?1, strftime('%Y-%m-%dT%H:%M:%SZ', ?2, ?3))",
            params![resource, NOW, format!("-{ago} seconds")],
        )
        .unwrap();
        db
    }

    /// Queues a waiting grant of `gb` GB for task `task`.
    fn waiting_for(db: &Connection, task: Option<i64>, gb: u64) {
        db.execute(
            "INSERT INTO grants (bytes, pid, started, task, command, created)
             VALUES (?1, 1, 1, ?2, 'build', strftime('%Y-%m-%dT%H:%M:%SZ', ?3, '-10 seconds'))",
            params![(gb * GB) as i64, task, NOW],
        )
        .unwrap();
    }

    /// A held grant of `gb` GB, granted at `NOW`, whose command uses nothing yet.
    fn holding(db: &Connection, gb: u64) {
        db.execute(
            "INSERT INTO grants (bytes, pid, started, command, state, granted)
             VALUES (?1, 1, 1, 'build', 'held', ?2)",
            params![(gb * GB) as i64, NOW],
        )
        .unwrap();
    }

    /// Admits with `free` GB free, of 30 GB of which 3 GB are kept, at the load `load` on 8 CPUs.
    fn admit_with(db: &Connection, free: u64, load: f64) {
        admit_at(db, free, load, NOW);
    }

    /// `admit_with` at the time `now`.
    fn admit_at(db: &Connection, free: u64, load: f64, now: &str) {
        let mut room = room();
        room.memory_free = free * GB;
        room.load = load;
        let uses = Uses {
            room: &|| Ok(super::super::tests::room()),
            started: &started_each,
            tree: &|_, _| 0,
            run: &|_, _, _| Some(0),
        };
        let mut taken = Taken::new(&uses);
        admit(db, &Factory::default(), &share(), &room, now, &mut taken).unwrap();
    }

    #[test]
    fn a_waiting_run_in_band_now_takes_freed_memory_before_a_grant_in_band_later() {
        let db = behind_a_head("memory", 10);
        waiting_for(&db, Some(1), 4);
        // 9 GB less the 3 GB kept fits the 4 GB build, but not beside the head's 4 GB.
        admit_with(&db, 9, 0.0);
        assert_eq!(states(&db), [wait(4)]);

        admit_with(&db, 19, 0.0);
        assert_eq!(states(&db), [held(4)], "with room for both, the build goes");
    }

    #[test]
    fn a_persons_grant_and_a_grant_of_a_task_ahead_pass_the_head() {
        let db = behind_a_head("memory", 10);
        db.execute("UPDATE tasks SET band = 'now' WHERE id = 1", [])
            .unwrap();
        waiting_for(&db, Some(1), 2);
        waiting_for(&db, None, 2);

        admit_with(&db, 8, 0.0);

        assert_eq!(states(&db), [held(2), held(2)]);
    }

    #[test]
    fn past_patience_a_grant_passes_a_head_that_releases_cannot_fit_and_never_one_they_can() {
        let db = behind_a_head("memory", 400);
        waiting_for(&db, Some(1), 2);
        admit_with(&db, 6, 0.0);
        assert_eq!(
            states(&db),
            [held(2)],
            "6 GB never fits the head's 4 GB and 3 kept"
        );

        let db = behind_a_head("memory", 400);
        holding(&db, 4);
        waiting_for(&db, Some(1), 2);
        admit_with(&db, 10, 0.0);
        assert_eq!(
            states(&db),
            [held(4), wait(2)],
            "the held build's end fits the head"
        );
    }

    #[test]
    fn a_head_short_of_cpu_holds_back_lower_grants_only_while_a_build_holds_one() {
        let db = behind_a_head("CPU", 10);
        waiting_for(&db, Some(1), 2);
        waiting_for(&db, Some(1), 2);

        admit_with(&db, 19, 9.0);

        // The first goes, since no build made the load; the second waits behind it.
        assert_eq!(states(&db), [held(2), wait(2)]);
    }

    #[test]
    fn a_head_short_of_cpu_waits_for_no_lease_older_than_release() {
        let db = behind_a_head("CPU", 86400);
        holding(&db, 1);
        db.execute(
            "UPDATE grants SET command = 'dev server', granted = '2026-11-22T12:00:00Z'",
            [],
        )
        .unwrap();
        waiting_for(&db, Some(1), 2);
        waiting_for(&db, Some(1), 2);

        admit_with(&db, 25, 9.0);

        // The day-old lease holds nothing back; the first build's grant holds back the second.
        assert_eq!(states(&db), [held(1), held(2), wait(2)]);
    }

    #[test]
    fn a_task_that_holds_a_grant_gets_its_nested_one_beside_a_head() {
        let db = behind_a_head("memory", 10);
        holding(&db, 4);
        db.execute("UPDATE grants SET task = 1", []).unwrap();
        waiting_for(&db, Some(1), 2);

        // 10 GB less the 3 GB kept fits its 4 GB and 2 GB, though not the head's 4 GB beside them.
        admit_with(&db, 10, 0.0);

        assert_eq!(states(&db), [held(4), held(2)]);
    }

    #[test]
    fn a_persons_grant_beside_a_held_one_leaves_the_order_of_other_tasks() {
        let db = behind_a_head("memory", 10);
        holding(&db, 1);
        waiting_for(&db, Some(1), 4);

        admit_with(&db, 10, 0.0);

        // The person's held grant names no task, which leaves task 1 behind the head.
        assert_eq!(states(&db), [held(1), wait(4)]);
    }

    #[test]
    fn a_heads_patience_counts_from_when_it_became_the_head() {
        let db = behind_a_head("memory", 400);
        waiting_for(&db, Some(1), 2);
        admit_with(&db, 3, 0.0);
        assert_eq!(states(&db), [wait(2)], "nothing fits: 3 GB are kept");

        // A new task takes the head of the open jam at `NOW`.
        db.execute_batch(
            "INSERT INTO tasks
               (key, workflow, step, state, band, lane, lane_derived, trigger, source, entered)
             VALUES ('cli:3', 'build', 'implement', 'queued', 'now', 'cli', 0, 'cli', 'a',
               strftime('%Y-%m-%dT%H:%M:%fZ', 'now'));
             UPDATE jams SET task = 3;",
        )
        .unwrap();
        admit_with(&db, 6, 0.0);
        assert_eq!(
            states(&db),
            [wait(2)],
            "a head of a few seconds is not overdue"
        );

        admit_at(&db, 6, 0.0, "2026-11-23T12:05:01Z");
        assert_eq!(
            states(&db),
            [held(2)],
            "past patience, 6 GB never fits the head's 4 GB and 3 kept"
        );
    }

    #[test]
    fn a_head_that_waits_for_the_log_holds_back_no_grant() {
        let db = behind_a_head("memory", 10);
        waiting_for(&db, Some(1), 4);
        waits_for_log(Some(2));

        admit_with(&db, 9, 0.0);
        waits_for_log(None);

        assert_eq!(states(&db), [held(4)]);
    }

    #[test]
    fn a_lease_older_than_release_gives_its_task_no_pass_by_the_head() {
        let db = behind_a_head("memory", 10);
        holding(&db, 1);
        db.execute(
            "UPDATE grants SET task = 1, granted = '2026-11-21T12:00:00Z'",
            [],
        )
        .unwrap();
        waiting_for(&db, Some(1), 4);

        // 9 GB less the 3 kept and the 1 leased fits the 4 GB build, but not beside the head's 4.
        admit_with(&db, 9, 0.0);

        assert_eq!(states(&db), [held(1), wait(4)]);
    }

    #[test]
    fn two_heads_that_take_turns_keep_the_patience_each_one_had() {
        let db = behind_a_head("memory", 10);
        db.execute_batch(
            "INSERT INTO tasks
               (key, workflow, step, state, band, lane, lane_derived, trigger, source, entered)
             VALUES ('cli:3', 'build', 'implement', 'queued', 'now', 'cli', 0, 'cli', 'a',
               '2026-01-01T00:00:00Z');",
        )
        .unwrap();
        waiting_for(&db, Some(1), 2);
        let mut granted = None;
        for minute in 0..30 {
            db.execute("UPDATE jams SET task = 2 + ?1 % 2", [minute])
                .unwrap();
            let now: String = db
                .query_row(
                    "SELECT strftime('%Y-%m-%dT%H:%M:%SZ', ?1, ?2)",
                    params![NOW, format!("+{minute} minutes")],
                    |row| row.get(0),
                )
                .unwrap();
            // 6 GB never fits a head's 4 GB beside the 3 kept, so a head past patience lets it go.
            admit_at(&db, 6, 0.0, &now);
            if states(&db) == [held(2)] {
                granted = Some(minute);
                break;
            }
        }

        assert_eq!(
            granted,
            Some(6),
            "both heads are past 5 minutes at minute 6"
        );
    }
}
