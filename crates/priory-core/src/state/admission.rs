use super::*;

/// How many tasks that fit may start ahead of a head that waits for room, in one wait.
pub(crate) const PASSES: i64 = 2;

/// The first task that waits for room, which the tasks behind it wait behind.
struct Head {
    task: i64,
    cause: &'static str,
    /// Whether a task behind it that fits may start first.
    passes: bool,
}

/// A queued task the daemon may start a run for.
pub(crate) struct Admission {
    pub task: i64,
    pub workflow: String,
    pub step: String,
    pub trigger: String,
    pub repo: Option<String>,
    /// Queued, not ready: its run is the task's first and gets the step's prompt.
    pub fresh: bool,
    /// The head task this task's last run was stopped for, until its next result, ask or wait.
    pub preempted: Option<i64>,
    /// The task's lane, whose `max_running` may hold its start.
    pub lane: Option<String>,
    /// From `priory trigger try`: no irreversible step runs, whatever the trigger says.
    pub staged: bool,
    /// Ready again after a lifted hold or a revive, with no run since.
    pub restarted: bool,
    /// Its run starts in its kept process, which the room already counts.
    pub kept: bool,
    pub band: Option<String>,
    pub batch: Option<i64>,
    /// A person placed it in its band, so it starts before any task behind it.
    pub placed: bool,
}

/// One pass over the queue.
pub(crate) struct Pass {
    /// The task to start, if any. The pass stops at it.
    pub admission: Option<Admission>,
    /// What live runs and held grants reserved in this pass.
    pub promised: room::Need,
    /// The tasks passed that wait for room, by what their queue's head lacks.
    pub waiting: BTreeMap<&'static str, u64>,
}

/// The first queued or ready task at a model step, in start order, that fits in the runner's room.
/// Each one before it gets the reason it waits.
#[allow(clippy::too_many_arguments)]
pub(crate) fn admissible<'r>(
    db: &Connection,
    factory: &Factory,
    runner: Option<&str>,
    share: &Share,
    room: impl Fn() -> &'r Result<Room, String>,
    watched: &dyn Fn(&str) -> bool,
    checking: &dyn Fn(&Admission) -> Option<String>,
    held: &dyn Fn() -> Option<String>,
) -> rusqlite::Result<Pass> {
    // A disk wait names what holds the disk, read once a pass.
    let most = std::cell::OnceCell::new();
    let short_reason = |short: &room::Short| {
        let held = (short.resource == "disk").then(|| most.get_or_init(held).as_ref());
        match held.flatten() {
            Some(held) => format!("{}; {held}", short.reason),
            None => short.reason.clone(),
        }
    };
    crate::milestones::place(db)?;
    let mut statement = db.prepare(&format!(
        "SELECT id, workflow, step, trigger, state = 'queued', repo, preempted, lane,
           EXISTS (SELECT 1 FROM staged_tasks WHERE staged_tasks.task = tasks.id),
           EXISTS (SELECT 1 FROM restarted WHERE restarted.task = tasks.id
             AND NOT EXISTS (SELECT 1 FROM runs WHERE runs.task = tasks.id
               AND runs.id > restarted.after)), band, batch, position IS NOT NULL FROM tasks
             WHERE state IN ('queued', 'ready')
             -- A breaker's ask's task never runs, whatever woke it.
             AND source IS NOT '{host}'
             -- A task marked to be held while it ran is held on the next tick.
             AND NOT EXISTS (SELECT 1 FROM holds WHERE holds.task = tasks.id
               AND holds.released IS NULL)
             -- A task waits while a recipe runs in its worktree, or a teardown is owed there.
             AND NOT EXISTS (SELECT 1 FROM recipes WHERE recipes.task = tasks.id
               AND recipes.ended IS NULL
               AND (recipes.started IS NOT NULL OR recipes.moment = 'teardown'))
             -- A task waits while a thread makes its worktree.
             AND NOT EXISTS (SELECT 1 FROM starts WHERE starts.task = tasks.id)
             -- With several runners, only a task whose key the log gives this one, and not one
             -- whose `kept`, or `waiting` after one, it waits to read back. A lead task stays on its ask's runner.
             AND (?1 IS NULL OR tasks.trigger IN (?2, 'priory/consult') OR EXISTS (SELECT 1 FROM claims WHERE claims.key = tasks.key
               AND claims.runner = ?1
               AND NOT (claims.hold != 'kept' AND claims.published IS 'kept')
               AND NOT (claims.hold = 'kept' AND claims.published IS 'waiting')))
             ORDER BY {START_ORDER}",
        host = crate::abbots::caps::HOST
    ))?;
    let queued = statement
        .query_map(params![runner, crate::tools::LEAD_TRIGGER], |row| {
            Ok(Admission {
                task: row.get(0)?,
                workflow: row.get(1)?,
                step: row.get(2)?,
                trigger: row.get(3)?,
                fresh: row.get(4)?,
                repo: row.get(5)?,
                preempted: row.get(6)?,
                lane: row.get(7)?,
                staged: row.get(8)?,
                restarted: row.get(9)?,
                band: row.get(10)?,
                batch: row.get(11)?,
                placed: row.get(12)?,
                kept: false,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let promised = promised(db, factory)?;
    let checks = crate::starts::Checks::new(db, factory, runner)?;
    // The first task that waits for room: at most `PASSES` tasks behind it start first, so it is
    // never starved.
    let mut head: Option<Head> = None;
    let mut waiting = BTreeMap::new();
    let mut stall = None;
    // The head that waits for room, and what it lacks, for the queue's jam.
    let mut jammed = None;
    let mut planned = false;
    for admission in queued {
        let Some(step) = factory
            .workflows
            .get(&admission.workflow)
            .and_then(|workflow| workflow.value.step(&admission.step))
            .filter(|step| step.decides == priory_factory::factory::Decider::Model)
        else {
            continue;
        };
        if admission.fresh
            && crate::abbots::states::dropped(db, factory, admission.task, &admission.trigger)?
        {
            continue;
        }
        let kept = crate::kept::of(db, admission.task)?
            .filter(|kept| crate::kept::carries(factory, kept, step));
        if let Some(kept) = kept {
            let harness = step
                .agent
                .as_ref()
                .and_then(|name| factory.agents.get(name))
                .map(|agent| &agent.value.harness);
            let waits = checks.wake(
                db,
                admission.task,
                (&admission.trigger, admission.lane.as_deref()),
                (harness, &kept.session),
                || checking(&admission),
            )?;
            let Some(reason) = waits else {
                return Ok(Pass {
                    admission: Some(Admission {
                        kept: true,
                        ..admission
                    }),
                    promised,
                    waiting,
                });
            };
            crate::state::set_reason(db, admission.task, &reason)?;
            continue;
        }
        let helper = [crate::tools::LEAD_TRIGGER, crate::consult::TRIGGER]
            .contains(&admission.trigger.as_str());
        let speaker = match &step.debate {
            Some(debate) => Some(crate::debate::speaker_of(db, admission.task, step, debate)?),
            None => None,
        };
        let agent = speaker
            .as_ref()
            .or(step.agent.as_ref())
            .and_then(|name| Some((name, &factory.agents.get(name)?.value)));
        let busy = match agent {
            Some((name, agent)) if matches!(agent.session, Session::Shared) => serving(db, name)?
                .map(|task| {
                    format!("waits for agent {name}: its shared session serves task {task}")
                })
                .or(crate::idle::compacting(db, name)?.then(|| {
                    format!("waits for agent {name}: its shared session is being compacted")
                })),
            _ => None,
        };
        // A lead's or an investigator's task finishes a task that already ran, so no hold for new
        // work applies to it.
        let new_work = admission.fresh && !helper;
        // A pause holds new and restarted tasks: a woken or resumed one is `ready` and goes on.
        let restarted = admission.restarted && !helper;
        // A resumed session stays on its account, so only that account's room counts for it.
        let session = match (busy.is_none(), agent) {
            (true, Some((name, agent))) => {
                crate::starts::session_account(db, admission.task, step, (name, agent))?
            }
            _ => None,
        };
        let busy = match busy {
            Some(reason) => Some(reason),
            None => checks
                .waits(
                    db,
                    &crate::starts::Start {
                        who: crate::starts::Who::Queued(admission.task),
                        trigger: &admission.trigger,
                        lane: admission.lane.as_deref(),
                        band: admission.band.as_deref(),
                        batch: admission.batch,
                        harness: agent.map(|(_, agent)| &agent.harness),
                        agent: agent.map(|(_, agent)| agent),
                        session: session.as_deref(),
                        new_work,
                        restarted,
                        helper,
                    },
                )?
                .map(|wait| wait.reason),
        };
        // The queue's own probe, such as a fetch the sweep holds, runs after the other checks. It
        // passes by itself and may end before the next task is read, so a head that waits for it
        // still gets its room check below, and the tasks behind it keep their count.
        let probe = match busy {
            None => checking(&admission),
            Some(_) => None,
        };
        let busy = match (busy, agent) {
            (None, Some((_, agent))) if probe.is_none() && crate::cloud::is_cloud(agent) => {
                crate::cloud::waits(db, factory, admission.task)?
            }
            (busy, _) => busy,
        };
        let waits = match (busy, &head) {
            (Some(reason), _) => Some(reason),
            // The sweeper and the jam agent free the room the queue waits for, so neither waits
            // for room itself.
            (None, _)
                if admission.trigger == crate::stall::TRIGGER
                    || admission.trigger == crate::jam::TRIGGER =>
            {
                probe
            }
            // A cloud run takes no room here, so it never waits for it or behind a task that does.
            (None, _) if agent.is_some_and(|(_, agent)| crate::cloud::is_cloud(agent)) => probe,
            // A task behind the head that waits for a probe takes no pass.
            (None, Some(_)) if probe.is_some() => probe,
            (None, Some(head)) => {
                let need = room::need(agent.map(|(_, agent)| agent));
                let reason = match room() {
                    Ok(measured) => match room::wait(measured, share, promised, need) {
                        Some(short) => Some(short_reason(&short)),
                        // A task stopped for a head leaves the room its stop freed to that head.
                        // A task that took a pass keeps it for the pass that starts its run, once
                        // a thread made its worktree.
                        None if admission.preempted.is_none()
                            && (head.passes || passed(db, head.task, admission.task)?) =>
                        {
                            db.execute(
                                "INSERT OR IGNORE INTO queue_passes (head, task) VALUES (?1, ?2)",
                                params![head.task, admission.task],
                            )?;
                            None
                        }
                        None => Some(format!(
                            "waits behind task {}, which waits for room",
                            head.task
                        )),
                    },
                    Err(error) => Some(format!("waits for room: cannot measure it: {error}")),
                };
                if reason.is_some() {
                    *waiting.entry(head.cause).or_default() += 1;
                }
                reason
            }
            (None, None) => {
                let need = room::need(agent.map(|(_, agent)| agent));
                let reason = match room() {
                    Ok(measured) => {
                        let short = room::wait(measured, share, promised, need);
                        let mut reason = short.as_ref().map(short_reason);
                        // A lead that can never fit never answers: dropping it returns its ask.
                        if let Some(reason) = reason
                            .as_ref()
                            .filter(|_| helper && !room::fits_ever(measured, share, need))
                        {
                            db.execute(
                                "UPDATE tasks SET state = 'dropped', reason = ?2 WHERE id = ?1",
                                params![admission.task, reason],
                            )?;
                            continue;
                        }
                        if let Some(short) = &short {
                            *waiting.entry(short.cause()).or_default() += 1;
                        }
                        // A task that can never fit would hold the queue forever.
                        if let Some(short) = short
                            .as_ref()
                            .filter(|_| room::fits_ever(measured, share, need))
                        {
                            let mut passes = !admission.placed;
                            jammed = Some((
                                admission.task,
                                room::Short {
                                    resource: short.resource,
                                    missing: short.missing.clone(),
                                    reason: String::new(),
                                },
                            ));
                            // Waiting only for live runs to end is backpressure, not a stall.
                            stall = room::wait(measured, share, room::Need::default(), need)
                                .map(|short| (admission.task, short));
                            // Only memory and declared disk are promises a stop gives back.
                            if short.resource != "CPU" {
                                planned = true;
                                let urgent = crate::preempt::Head {
                                    task: admission.task,
                                    need,
                                    measured,
                                    promised,
                                };
                                if let Some(plan) =
                                    crate::preempt::plan(db, factory, share, &urgent, watched)?
                                {
                                    // The runs it stops free room for the head alone.
                                    passes = false;
                                    reason = reason.map(|reason| format!("{reason}; {plan}"));
                                }
                            }
                            head = Some(waited(db, admission.task, short.cause(), passes)?);
                        }
                        reason
                    }
                    Err(error) => {
                        head = Some(waited(db, admission.task, room::UNMEASURED, false)?);
                        jammed = Some((
                            admission.task,
                            room::Short {
                                resource: room::UNMEASURED,
                                missing: "unknown".to_owned(),
                                reason: String::new(),
                            },
                        ));
                        *waiting.entry(room::UNMEASURED).or_default() += 1;
                        Some(format!("waits for room: cannot measure it: {error}"))
                    }
                };
                probe.or(reason)
            }
        };
        let Some(mut reason) = waits else {
            // The tasks behind this one were not read, so a head found waiting keeps the jam
            // current, and none found leaves it open.
            if let Some((task, short)) = &jammed {
                crate::jam::record(db, factory, runner, Some((*task, short)))?;
            }
            // A head that starts ends its wait, so its next wait gives passes again.
            if head.is_none() {
                clear(db, "head = ?1", &[admission.task])?;
            }
            return Ok(Pass {
                admission: Some(admission),
                promised,
                waiting,
            });
        };
        // A stopped task waits for the room its stop made; its own plan, if any, says more.
        if let Some(head) = admission.preempted
            && (reason.starts_with("waits behind")
                || reason.starts_with("waits for room") && !reason.contains("; "))
        {
            let (band, _) = crate::preempt::prompt(db, factory, head)?;
            reason = format!("stopped for task {head} ({band}); resumes when there is room");
        }
        crate::state::set_reason(db, admission.task, &reason)?;
    }
    if !planned {
        crate::preempt::withdraw(db)?;
    }
    // A head that waits for something else for a while keeps its passes; one that left the queue
    // ends its wait.
    clear(
        db,
        "head NOT IN (SELECT id FROM tasks WHERE state IN ('queued', 'ready'))",
        &[],
    )?;
    crate::stall::record(db, stall.as_ref().map(|(task, short)| (*task, short)))?;
    crate::jam::record(
        db,
        factory,
        runner,
        jammed.as_ref().map(|(task, short)| (*task, short)),
    )?;
    Ok(Pass {
        admission: None,
        promised,
        waiting,
    })
}

/// Whether `task` took a pass from the head `head` in its wait.
fn passed(db: &Connection, head: i64, task: i64) -> rusqlite::Result<bool> {
    db.query_row(
        "SELECT EXISTS (SELECT 1 FROM queue_passes WHERE head = ?1 AND task = ?2)",
        [head, task],
        |row| row.get(0),
    )
}

/// The head `task`, which waits for `cause`. It ends the passes of any earlier head, and gives
/// passes while it `may` and has given fewer than `PASSES` in this wait.
fn waited(db: &Connection, task: i64, cause: &'static str, may: bool) -> rusqlite::Result<Head> {
    clear(db, "head != ?1", &[task])?;
    let given: i64 = db.query_row(
        "SELECT count(*) FROM queue_passes WHERE head = ?1",
        [task],
        |row| row.get(0),
    )?;
    Ok(Head {
        task,
        cause,
        passes: may && given < PASSES,
    })
}

/// Deletes the passes `filter` matches, with `args` as its parameters. It reads first, so an idle
/// pass takes no write lock.
fn clear(db: &Connection, filter: &str, args: &[i64]) -> rusqlite::Result<()> {
    let found: bool = db.query_row(
        &format!("SELECT EXISTS (SELECT 1 FROM queue_passes WHERE {filter})"),
        rusqlite::params_from_iter(args),
        |row| row.get(0),
    )?;
    if found {
        db.execute(
            &format!("DELETE FROM queue_passes WHERE {filter}"),
            rusqlite::params_from_iter(args),
        )?;
    }
    Ok(())
}

/// Why this runner's filters hold `task` now, if they do. They hold only a task that never ran a
/// step, since one that started stays on its runner, and never a lead's, an investigator's or a sweeper's. A
/// factory of one runner has no runner name, so its one runner file applies.
pub(crate) fn filtered(
    db: &Connection,
    factory: &Factory,
    runner: Option<&str>,
    task: i64,
) -> rusqlite::Result<Option<String>> {
    let Some(runner) = runner.or_else(|| match factory.runners.keys().collect::<Vec<_>>()[..] {
        [one] => Some(one.as_str()),
        _ => None,
    }) else {
        return Ok(None);
    };
    let (labels, started): (Option<String>, bool) = db.query_row(
        "SELECT labels, trigger IN (?2, ?3, ?4, ?5) OR EXISTS (SELECT 1 FROM runs WHERE runs.task = tasks.id)
           OR EXISTS (SELECT 1 FROM actions WHERE actions.task = tasks.id)
         FROM tasks WHERE id = ?1",
        params![
            task,
            crate::tools::LEAD_TRIGGER,
            crate::consult::TRIGGER,
            crate::stall::TRIGGER,
            crate::jam::TRIGGER
        ],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    if started {
        return Ok(None);
    }
    let labels = labels
        .and_then(|labels| serde_json::from_str(&labels).ok())
        .unwrap_or_default();
    Ok(refused(factory, Some(runner), &labels))
}

/// Why this runner's filters refuse a task with `labels` that never ran a step, if they do.
pub(crate) fn refused(
    factory: &Factory,
    runner: Option<&str>,
    labels: &priory_factory::filters::Labels,
) -> Option<String> {
    let runner = runner.or_else(|| match factory.runners.keys().collect::<Vec<_>>()[..] {
        [one] => Some(one.as_str()),
        _ => None,
    })?;
    let now = priory_intake::intake::now().unwrap_or_else(|_| priory_runtime::clock::wall());
    crate::runners::refusal(factory, runner, labels, now)
}

/// Why a task waits for its lane's or trigger's `max_running`, as `waits for its lane: 2 of 2
/// running`. A lane's cap is the one in force now. A run counts from its start to its end.
pub(crate) fn crowded(
    db: &Connection,
    factory: &Factory,
    trigger: &str,
    lane: Option<&str>,
) -> rusqlite::Result<Option<String>> {
    let now = priory_intake::intake::now().unwrap_or_else(|_| priory_runtime::clock::wall());
    let lane = lane.and_then(|lane| {
        let max = factory.lanes().lane.get(lane)?.cap(now)?;
        Some(("lane", lane, max))
    });
    let trigger = factory
        .triggers
        .get(trigger)
        .and_then(|loaded| loaded.value.max_running)
        .map(|max| ("trigger", trigger, max));
    for (kind, name, max) in lane.into_iter().chain(trigger) {
        let running = running_in(db, kind, name)?;
        if running >= i64::from(max) {
            return Ok(Some(format!(
                "waits for its {kind}: {running} of {max} running"
            )));
        }
    }
    Ok(None)
}

/// How many tasks of a `lane` or `trigger` named `name` have a live run, or a worktree a thread
/// makes for one.
pub(crate) fn running_in(db: &Connection, kind: &str, name: &str) -> rusqlite::Result<i64> {
    let column = if kind == "lane" {
        "tasks.lane"
    } else {
        "tasks.trigger"
    };
    db.query_row(
        &format!(
            "SELECT (SELECT count(*) FROM runs JOIN tasks ON tasks.id = runs.task
               WHERE runs.ended IS NULL AND {column} = ?1)
             + (SELECT count(*) FROM starts JOIN tasks ON tasks.id = starts.task
               WHERE {column} = ?1 AND {live})",
            live = super::LIVE_START
        ),
        [name],
        |row| row.get(0),
    )
}
