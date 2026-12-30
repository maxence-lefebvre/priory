use super::*;

/// Why a task that starts a tmux process waits in a tick that got no answer from tmux.
pub(super) const UNANSWERED: &str = "waits for tmux to answer before it starts a process";

/// Why a kept task waits when tmux answered its pane check with an error it cannot tell apart.
const KEPT_UNANSWERED: &str = "waits for tmux to answer whether its kept process lives";

/// What the daemon remembers between ticks of runs whose pane is gone.
#[derive(Default)]
pub(super) struct Vanishing {
    /// Runs whose session was missing from a server that answered: the next tick asks again.
    asked: std::collections::HashSet<i64>,
    /// Runs live when tmux answered that no server runs: each ends lost once its pane is gone,
    /// though a run restarted since may have started a new server.
    orphaned: std::collections::HashSet<i64>,
}

impl Vanishing {
    fn keep(&mut self, live: &[i64]) {
        self.asked.retain(|id| live.contains(id));
        self.orphaned.retain(|id| live.contains(id));
    }

    fn answered(&mut self, run: i64) {
        self.asked.remove(&run);
        self.orphaned.remove(&run);
    }
}

/// Ends runs that exited, timed out or wait on a prompt, fires due waits, starts every run that
/// fits in the room, and types prompts.
#[allow(clippy::too_many_arguments)]
pub(super) fn tend(
    db: &mut Connection,
    trace: &Trace,
    share: &Share,
    home: &Path,
    scope: &[String],
    jailing: &super::starts::Jailing,
    commands: &mut Vec<(i64, Script)>,
    recipes: &mut crate::recipe::Running,
    making: &mut super::making::Making,
    probes: &mut crate::connectors::Probes,
    kit: crate::kit::Current<'_>,
    entering: &mut Entering,
    attaching: &mut Vec<crate::attach::Attaching>,
    starting: &mut HashMap<i64, Option<slice::Cpu>>,
    vanishing: &mut Vanishing,
    sweeping: &mut sweep::Sweeping,
    wanting: &mut runners::wants::Wanting,
    lines: &mut Lines,
    checked: bool,
) -> Result<(), Error> {
    let factory = trace.factory;
    ticks::profiled_part("tend: live");
    let live = state::live(db)?;
    sweeping.forget_repairs(|id| live.iter().any(|run| run.id == id));
    for folder in ["direnv", "news", "checkouts"] {
        priory_runtime::trust::forget(&home.join(folder), &|session| {
            live.iter().any(|run| run.session == session) || making.keeps(session)
        });
    }
    priory_runtime::trust::forget(&runtime::consults(home), &|task| {
        live.iter().any(|run| run.task.to_string() == task)
    });
    priory_runtime::secrets::forget(home, &|session| {
        live.iter().any(|run| run.session == session)
    });
    starting.retain(|id, _| live.iter().any(|run| run.id == *id && !run.ready));
    let local: Vec<i64> = live
        .iter()
        .filter(|run| run.harness.as_deref() != Some(crate::cloud::HARNESS))
        .map(|run| run.id)
        .collect();
    vanishing.keep(&local);
    for mut run in live {
        // Each run can cost a tmux call, so a stop does not wait for them all.
        if runtime::stopping() {
            return Ok(());
        }
        // A cloud run has no local process: its branch or its deadline ends it.
        if run.harness.as_deref() == Some(crate::cloud::HARNESS) {
            continue;
        }
        if !run.ready && !scope.is_empty() {
            starting
                .entry(run.id)
                .or_insert_with(|| slice::cpu(&slice::name()));
        }
        if run.direnv == 1
            && let Some(error) = runtime::direnv_failed(home, &run.session)
        {
            direnv_failed(db, trace, &run, &error)?;
            run.direnv = 2;
        }
        let gone = match runtime::pane(&run.tmux, &run.session) {
            runtime::Found::Live(_) => {
                vanishing.answered(run.id);
                false
            }
            // The start's checks end it as lost once tmux answers them.
            runtime::Found::Gone if !checked => continue,
            runtime::Found::Gone => true,
            // A hung tmux says nothing of the pane, and would hang a timeout's kill too.
            runtime::Found::Unknown(_) => continue,
        };
        if gone {
            // Asked before the kill, which ends the server along with its last session. A run
            // that waits for its repair's sweep already exited, and its kill may have ended it.
            let sessions = match (
                sweeping.repairing(run.id),
                vanishing.orphaned.contains(&run.id),
            ) {
                (true, _) => runtime::Found::Live(vec![run.tmux.clone()]),
                (false, true) => runtime::Found::Gone,
                (false, false) => runtime::sessions(),
            };
            let died = match sessions {
                runtime::Found::Unknown(_) => continue,
                runtime::Found::Gone => {
                    vanishing.orphaned.extend(&local);
                    true
                }
                // remain-on-exit keeps the session of an agent that quit.
                runtime::Found::Live(names) if names.contains(&run.tmux) => false,
                // A server that is exiting can still answer: the next tick asks again.
                runtime::Found::Live(_) if vanishing.asked.insert(run.id) => continue,
                runtime::Found::Live(_) => false,
            };
            let lost = !died && super::missing::lost(db, factory, &run)?;
            // A dead pane that remain-on-exit keeps holds the session open.
            runtime::kill(&run.tmux);
            if tools::gone(db, &run.session, trace)? {
                continue;
            }
            if died {
                tools::lost(db, trace, &run.session, &run.tmux)?;
                continue;
            }
            if lost {
                super::missing::repair(db, factory, trace, &run)?;
                continue;
            }
            // A sweep can free the disk the run exited on. It takes several ticks.
            if run.ready
                && tools::interrupted_before(db, run.id)? != Some(tools::Interrupted::Repaired)
                && sweeping.repairs(run.id, || disk_short(db, factory, share, home, &run))?
            {
                continue;
            }
            let reason = format!(
                "run {} exited: {} no longer runs in tmux session {}",
                run.id,
                harness_of(factory, &run.agent).program(),
                run.tmux
            );
            state::block(db, trace, run.task, "exited", &reason)?;
            // A harness that died before SessionStart would die the same way again: a person looks.
            if !run.ready {
                continue;
            }
            // An exit stops right after a repair; an earlier loss leaves the repair to it.
            let repair =
                if tools::interrupted_before(db, run.id)? == Some(tools::Interrupted::Repaired) {
                    None
                } else {
                    Some(diagnose(
                        db,
                        factory,
                        share,
                        home,
                        &run.agent,
                        sweeping.repaired(run.id),
                    )?)
                };
            tools::fail(db, trace, run.task, run.id, &reason, repair.as_ref())?;
        } else if let Some((ended_as, reason, missed)) = verdict(
            &run,
            factory,
            home,
            &|| crate::trace::granted(db, run.id),
            &|| slice::throttled(&slice::name(), starting.get(&run.id).copied()??),
        ) {
            let worktree = run.worktree.as_deref().unwrap_or_default();
            let harness = harness_of(factory, &run.agent);
            // The harness may have rewritten its config from an older copy, dropping the grant.
            let held = missed.then(|| priory_runtime::trust::holds(harness, Path::new(worktree)));
            let overwritten = matches!(held, Some(Ok(false)));
            let reason = if overwritten {
                format!(
                    "{} asked whether to trust {worktree}: it overwrote the trust Priory recorded \
                     before it read it",
                    harness.program()
                )
            } else {
                reason
            };
            if missed && let Some(agent) = factory.agents.get(&run.agent) {
                let grant = priory_runtime::trust::Grant {
                    path: worktree.into(),
                    file: std::path::PathBuf::new(),
                    outcome: priory_runtime::trust::Outcome::Missed,
                    why: match &held {
                        Some(Ok(false)) => Some("the grant was gone from the config".to_owned()),
                        Some(Err(why)) => {
                            Some(format!("Priory could not read the grant back: {why}"))
                        }
                        _ => None,
                    },
                };
                let harness = agent.value.harness.name();
                let version = runtime::version(harness_of(factory, &run.agent).program());
                let tx = db.transaction()?;
                crate::trace::trusted(&tx, trace, run.id, harness, &grant, version.as_deref())?;
                tx.commit()?;
            }
            // A debate turn past its timeout goes to the person, as a debate that did not converge.
            if ended_as == "timeout"
                && let Some(tmux) = crate::debate::timed_out(db, trace, &run.session, &reason)?
            {
                runtime::kill(&tmux);
                continue;
            }
            // Committed first, so a crash before the kill leaves an ended run, not a lost one.
            state::block(db, trace, run.task, ended_as, &reason)?;
            runtime::kill(&run.tmux);
            let repair = if overwritten {
                let cause = format!("{} overwrote Priory's trust grant", harness.program());
                Some((cause, "restart"))
            } else if ended_as == "unresumed" {
                eprintln!("priory daemon: run {}: {reason}", run.id);
                let cause = match state::transcript(db, &run.session)? {
                    Some(transcript) => format!(
                        "it did not start the resumed session; its transcript is {transcript}, \
                         so read its end for where you were"
                    ),
                    None => "it did not start the resumed session, and Priory recorded no \
                             transcript of it"
                        .to_owned(),
                };
                Some((cause, "new session"))
            } else {
                None
            };
            // The next start writes the grant again or starts a new session; a second failure fails the task.
            if let Some((cause, action)) = repair {
                let repair = (tools::interrupted_before(db, run.id)?
                    != Some(tools::Interrupted::Repaired))
                .then_some(Repair {
                    cause,
                    action,
                    gone: true,
                });
                tools::fail(db, trace, run.task, run.id, &reason, repair.as_ref())?;
            }
        }
    }
    if runtime::stopping() {
        return Ok(());
    }
    ticks::profiled_part("tend: lift_pause");
    state::lift_pause(db)?;
    ticks::profiled_part("tend: cloud::tick");
    crate::cloud::tick(db, trace, kit)?;
    ticks::profiled_part("tend: state::due");
    state::due(db, factory, &|worktree, branch| {
        runtime::kept_tip(home, Path::new(worktree), branch)
    })?;
    ticks::profiled_part("tend: late_says");
    crate::late_says::tick(db, trace)?;
    ticks::profiled_part("tend: overlap");
    overlap::tick(db, factory, home)?;
    ticks::profiled_part("tend: stacked::pushed");
    crate::stacked::pushed(db, trace, home)?;
    ticks::profiled_part("tend: enter_queued");
    tools::enter_queued(db, factory)?;
    ticks::profiled_part("tend: disk_due");
    state::disk_due(db, || room::measure(home).ok().map(|room| room.disk_free))?;
    ticks::profiled_part("tend: memory::reclaim");
    memory::reclaim(db)?;
    if !people(lines, db, trace)? {
        return Ok(());
    }
    ticks::profiled_part("tend: perform");
    perform(db, trace, home, commands)?;
    ticks::profiled_part("tend: keyboard::sweep");
    crate::keyboard::sweep(db, trace)?;
    let now: String = db.query_row("SELECT strftime('%Y-%m-%dT%H:%M:%SZ', 'now')", [], |row| {
        row.get(0)
    })?;
    // Before admission, so an investigator past its deadline never starts.
    ticks::profiled_part("tend: consult::tick");
    for tmux in crate::consult::tick(db, trace)? {
        runtime::kill(&tmux);
    }
    // Before the outbox types, so a run between turns is held before its next prompt.
    ticks::profiled_part("tend: spend::tick");
    for tmux in crate::spend::tick(db, trace, &now, &watched)? {
        runtime::kill(&tmux);
    }
    ticks::profiled_part("tend: plan_usage");
    crate::plan_usage::probe::tick(db, factory, home)?;
    let at = priory_intake::intake::now().unwrap_or_else(|_| priory_runtime::clock::wall());
    ticks::profiled_part("tend: abbots::caps");
    crate::abbots::caps::tick(db, factory, home, at)?;
    // Before admission, so a run's slow start never delays another run's Enter.
    ticks::profiled_part("tend: entering");
    entering.tick(db, factory)?;
    // Before admission, so a task whose worktree a thread made starts in this pass.
    ticks::profiled_part("tend: making");
    making.collect(db, trace, home)?;
    // The last measurement of this tick, for the metrics.
    let mut last = None;
    // Kept tasks whose pane check got no answer: held for the rest of the tick, whatever tmux said,
    // so the pass never admits one again.
    let unknown = std::cell::RefCell::new(std::collections::HashSet::new());
    // Tasks whose carried approval's check failed: held for the rest of the tick, so the others
    // still start.
    let faulted = std::cell::RefCell::new(std::collections::HashSet::new());
    ticks::profiled_part("tend: admission");
    // This pass finds again whether its next start waits for the log.
    crate::memory::waits_for_log(None);
    let (promised, waiting) = loop {
        // Each pass reads the queue again, so an answer between two starts is one it sees.
        if !people(lines, db, trace)? {
            return Ok(());
        }
        // Measured again after each start, since its clone and worktree take disk. A worktree a
        // thread makes counts before git writes it.
        let measured = OnceCell::new();
        let under_way = making.under_way(home);
        let room = || {
            measured.get_or_init(|| {
                room::measure(home).map(|mut room| {
                    room.disk_free = room.disk_free.saturating_sub(under_way);
                    room
                })
            })
        };
        let checking = |admission: &state::Admission| {
            // A start in a tmux that gives no answer may make its session after the start
            // failed, a cloud start's among them.
            if runtime::unanswered() {
                return Some(UNANSWERED.to_owned());
            }
            if unknown.borrow().contains(&admission.task) {
                return Some(KEPT_UNANSWERED.to_owned());
            }
            if faulted.borrow().contains(&admission.task) {
                return Some(crate::plan::carried::FAULTED.to_owned());
            }
            // A check of its agent's claude.ai connectors runs in the background.
            if probes.checking(admission.task) {
                return Some(crate::connectors::CHECKING.to_owned());
            }
            // A mount in the folder its worktree would replace: asked again each tick.
            if admission.trigger == crate::consult::TRIGGER {
                return None;
            }
            let repo = repo_of(trace.factory, &admission.trigger, admission.repo.as_deref())?;
            let name = worktree_name(db, trace.runner.as_deref(), admission.task).ok()?;
            // A start that waits for a thread's first clone of its repository must not come back
            // in this pass, or the pass would admit it again and again.
            runtime::mounted_orphan(home, repo, &name)
                .or_else(|| runtime::fetch_waits(home, repo, &name))
                .or_else(|| making.waits(home, repo))
        };
        let pass = state::admissible(
            db,
            factory,
            trace.runner.as_deref(),
            share,
            room,
            &watched,
            &checking,
            &|| crate::sweep::most_held(home),
        )?;
        last = measured.into_inner().or(last);
        // A stopping daemon starts no run: the start would only race its stop.
        if runtime::stopping() {
            break (pass.promised, None);
        }
        let Some(admission) = pass.admission else {
            break (pass.promised, Some(pass.waiting));
        };
        if let Some(me) = &trace.runner {
            match runners::cleared(db, me, admission.task)? {
                Some(true) => {}
                Some(false) => continue,
                // Its claim is not on the log yet: the next tick tries again. The pass stopped
                // short of the tasks behind it, so it counts no waiting task. It waits for the
                // log, not for room, so the memory gate's order lets builds pass it.
                None => {
                    crate::memory::waits_for_log(Some(admission.task));
                    break (pass.promised, None);
                }
            }
        }
        if crate::keep_busy::recheck(db, factory, admission.task)? {
            continue;
        }
        // A fault in the check starts no run and fails no pass: the task waits for the next tick,
        // and the tasks behind it still start.
        let again =
            match crate::plan::carried::recheck(db, admission.task, &admission.step, factory) {
                Ok(again) => again,
                Err(error) => {
                    eprintln!(
                        "priory daemon: task {}: its carried approval does not check: {error}",
                        admission.task
                    );
                    faulted.borrow_mut().insert(admission.task);
                    continue;
                }
            };
        if let crate::plan::carried::Again::Asks(kill) = again {
            if let Some(tmux) = kill {
                runtime::kill(&tmux);
            }
            continue;
        }
        if admission.kept {
            let kept = crate::kept::of(db, admission.task)?;
            // A process that started in another sandbox stops, and the next tick admits a new run
            // in this one.
            if kept
                .as_ref()
                .is_some_and(|kept| !crate::kept::same_sandbox(factory, home, kept))
            {
                let stop = crate::kept::Stop::Sandbox;
                if let Some(tmux) = crate::kept::stop(db, trace, admission.task, stop, None)? {
                    runtime::kill(&tmux);
                }
                continue;
            }
            match kept.map(|kept| runtime::pane(&kept.tmux, &kept.session)) {
                Some(runtime::Found::Live(_)) => {
                    crate::kept::wake(db, admission.task, &admission.step)?;
                    continue;
                }
                // The tasks behind it still start when tmux answered with an error and set no latch.
                Some(runtime::Found::Unknown(_)) => {
                    unknown.borrow_mut().insert(admission.task);
                    continue;
                }
                Some(runtime::Found::Gone) | None => {}
            }
            // Its pane died while it slept: the task resumes its session in a new process.
            // remain-on-exit keeps its dead pane, whose session would hold the new run's name.
            if let Some(tmux) =
                crate::kept::stop(db, trace, admission.task, crate::kept::Stop::Pane, None)?
            {
                runtime::kill(&tmux);
            }
        }
        if crate::abbots::wakes::repeated(db, trace, &admission)? {
            continue;
        }
        let started = start(
            db,
            trace,
            trace.runner.as_deref(),
            home,
            scope,
            jailing,
            &admission,
            recipes,
            making,
            probes,
            kit,
            attaching,
        )?;
        // The run's agent takes memory that the gate's last room read still counts as free.
        crate::memory::forget();
        if let Err(reason) = started {
            state::block(db, trace, admission.task, "failed", &reason)?;
        } else if let Err(error) = crate::plan::carried::started(db, admission.task) {
            eprintln!(
                "priory daemon: task {}: its carried approval does not note the start: {error}",
                admission.task
            );
        }
    };
    ticks::profiled_part("tend: kept::due");
    for tmux in crate::kept::due(db, trace)? {
        runtime::kill(&tmux);
    }
    // An idle kept process gives its memory to a queued task before any live run stops.
    if waiting
        .as_ref()
        .is_some_and(|waiting| waiting.get("memory").is_some_and(|count| *count > 0))
        && let Some(tmux) = crate::kept::yield_one(db, trace)?
    {
        runtime::kill(&tmux);
    }
    // Only an idle queue gets a picked task: a pass that started nothing and stopped short of no task.
    ticks::profiled_part("tend: keep_busy");
    if let Some(waiting) = waiting.as_ref().filter(|_| !runtime::stopping()) {
        let short = |agent: Option<&factory::Agent>| {
            if waiting.values().any(|count| *count > 0) {
                return Some("a queued task waits for room".to_owned());
            }
            match room::measure(home) {
                Ok(measured) => {
                    crate::room::wait(&measured, share, promised, crate::room::need(agent))
                        .map(|short| short.reason)
                }
                Err(error) => Some(format!("cannot measure room: {error}")),
            }
        };
        if let Err(error) = crate::keep_busy::pick(db, factory, trace.runner.as_deref(), &short) {
            eprintln!("priory daemon: keep busy: {error}");
        }
    }
    let at = priory_intake::intake::now().unwrap_or_else(|_| priory_runtime::clock::wall());
    if let Some(me) = trace.runner.as_deref()
        && !runtime::stopping()
        && wanting.due(factory, at)
    {
        let room = last.clone().unwrap_or_else(|| room::measure(home));
        let now = runners::wants::Now {
            waiting: waiting.as_ref(),
            room: &room,
            share,
            promised,
        };
        wanting.tick(db, factory, me, home, at, now)?;
    }
    if let Some(me) = trace.runner.as_deref() {
        runners::moves::offer(db, factory, me, at)?;
    }
    ticks::profiled_part("tend: metrics");
    if metrics::wants_room(last.is_some()) {
        let room = last.unwrap_or_else(|| room::measure(home));
        // The metric shows what runs alone promise, beside the grants' own points.
        let none = state::Grants::None;
        let tree = |_, _| 0;
        match state::promised_with(db, factory, None, none, crate::usage::memory, tree) {
            Ok(runs) => metrics::sample_room(db, share, &room, runs.memory, waiting),
            Err(error) => eprintln!("priory daemon: room metric: {error}"),
        }
    }
    // A marked run idle between turns has no turn end to wait for.
    ticks::profiled_part("tend: hold::idle");
    for session in crate::hold::idle(db)? {
        if let Some(tmux) = tools::hold_idle(db, trace, &session)? {
            runtime::kill(&tmux);
        }
    }
    ticks::profiled_part("tend: unwatched");
    for tmux in tools::unwatched(db, factory, &watched)? {
        runtime::kill(&tmux);
    }
    ticks::profiled_part("tend: preempt");
    for session in crate::preempt::idle(db)? {
        if let Some(tmux) = tools::preempt_idle(db, trace, &session, &watched)? {
            runtime::kill(&tmux);
        }
    }
    // Enter goes on a later tick, so the agent never reads it as part of the paste.
    ticks::profiled_part("tend: dialogs_settled");
    state::dialogs_settled(db)?;
    let mut waiting = Vec::new();
    ticks::profiled_part("tend: outbox");
    while !runtime::stopping()
        && let Some(found) = state::next_attempt(db, &waiting)?
    {
        // The pane comes first, so a prompt tmux gave no answer for stays queued, never typed, and
        // the desk shows its wait as for a pane tmux cannot capture.
        let pane = runtime::pane(&found.tmux, &found.session);
        if let runtime::Found::Unknown(error) = &pane {
            if state::held_back(db, found.run, state::Hold::Unread, silent())? {
                eprintln!(
                    "priory daemon: run {} waits: tmux cannot list its pane: {error}",
                    found.run
                );
            }
            break;
        }
        if let runtime::Found::Live(live) = &pane
            && found.claude
        {
            // A paste and its Enter would answer a dialog, so its prompts wait for a person, and
            // so they do while tmux cannot read the pane, as a dialog may show there.
            let shown = runtime::shows_dialog(live);
            let hold = match &shown {
                Ok(None) => None,
                Ok(Some(dialog)) => Some(state::Hold::Dialog(dialog)),
                Err(_) => Some(state::Hold::Unread),
            };
            match hold {
                None => state::dialog_gone(db, found.run)?,
                Some(hold) => {
                    if state::held_back(db, found.run, hold, silent())? {
                        let why = match hold {
                            state::Hold::Unread => "tmux cannot read its pane",
                            state::Hold::Dialog(_) => "its pane shows a dialog",
                        };
                        eprintln!("priory daemon: run {} waits: {why}", found.run);
                    }
                    if let state::Hold::Dialog(dialog) = hold {
                        answer(db, trace, factory, &found, live, dialog)?;
                    }
                    waiting.push(found.run);
                    continue;
                }
            }
        } else {
            state::dialog_gone(db, found.run)?;
        }
        // A carried plan approval holds only while the plan reads as the person approved it.
        let again = match crate::plan::carried::retyped(db, found.outbox, factory) {
            Ok(again) => again,
            Err(error) => {
                eprintln!(
                    "priory daemon: run {}: its carried approval does not check: {error}",
                    found.run
                );
                waiting.push(found.run);
                continue;
            }
        };
        if let crate::plan::carried::Again::Asks(kill) = again {
            if let Some(tmux) = kill {
                runtime::kill(&tmux);
            }
            continue;
        }
        // The prompt as it reads now, unless a person took the keyboard or it changed state since.
        let Some(attempt) = state::attempt(db, &found)? else {
            continue;
        };
        let pasted = match pane.live() {
            Some(pane) => runtime::paste(&pane, &attempt.text).map(|()| pane),
            None => Err(runtime::Unpressed::Refused("its pane is gone".to_owned())),
        };
        match pasted {
            Ok(pane) => {
                if let Err(error) = crate::plan::carried::pasted(db, attempt.run, attempt.compact) {
                    eprintln!(
                        "priory daemon: run {}: its carried approval does not note the paste: {error}",
                        attempt.run
                    );
                }
                entering.pasted(attempt.outbox, pane, attempt.text, attempt.compact)
            }
            Err(failure) => {
                unpasted(db, &attempt, failure)?;
                waiting.push(attempt.run);
            }
        }
    }
    Ok(())
}

/// Answers the dialog that holds back the prompts of `found`'s run on `pane`, when no person can
/// type there: the offer to resume from a summary gets the factory's `[sessions] resume` key once,
/// and a dialog left unchanged past `[sessions] dialog_timeout` ends the run and blocks its task,
/// which keeps the prompt queued.
fn answer(
    db: &mut Connection,
    trace: &Trace,
    factory: &Factory,
    found: &state::Attempt,
    pane: &str,
    dialog: &runtime::Dialog,
) -> Result<(), Error> {
    if watched(&found.tmux) {
        return state::dialog_watched(db, found.run).map_err(Error::from);
    }
    let choice = factory.resume();
    if let Some(keys) = &dialog.resume
        && state::resume_answered(db, found.run, choice)?
    {
        let (key, words) = match choice {
            priory_factory::factory::Resume::Summary => (&keys.summary, "summary"),
            priory_factory::factory::Resume::Full => (&keys.full, "full"),
        };
        match runtime::press(pane, key) {
            Ok(()) => {
                eprintln!(
                    "priory daemon: run {} resumes its session: {words}",
                    found.run
                );
                let tx = db.transaction()?;
                let fields = serde_json::json!({ "choice": words });
                crate::trace::terminal(&tx, trace, "factory.context.resumed", found.run, fields)?;
                tx.commit()?;
            }
            Err(error) => {
                eprintln!(
                    "priory daemon: run {} waits on its offer to resume from a summary, as pressing \
                     {key} failed: {error}",
                    found.run
                );
                if let runtime::Unpressed::Refused(_) = error {
                    state::resume_unanswered(db, found.run)?;
                }
            }
        }
        return Ok(());
    }
    let timeout = factory.dialog_timeout();
    let Some((task, question)) = state::dialog_ran_out(db, found.run, timeout)? else {
        return Ok(());
    };
    let asked = if question.is_empty() {
        "a dialog on the agent's pane".to_owned()
    } else {
        format!("a dialog asked \"{question}\"")
    };
    let reason = format!(
        "run {} ended, as {asked} and nobody answered it within {}. Its prompt stays queued: \
         resume the task, then answer the dialog",
        found.run,
        crate::consult::span(timeout),
    );
    // Committed first, so a crash before the kill leaves an ended run, not a lost one.
    state::block(db, trace, task, "blocked", &reason)?;
    runtime::kill(&found.tmux);
    Ok(())
}

/// When tmux went silent, within a tick that got no answer from it.
fn silent() -> Option<jiff::Timestamp> {
    runtime::silent_since().and_then(|at| jiff::Timestamp::try_from(at).ok())
}

/// Settles a prompt whose paste failed: back to the queue when nothing reached the pane, else
/// `uncertain`, since a prompt typed twice is worse than one that waits.
fn unpasted(
    db: &mut Connection,
    attempt: &state::Attempt,
    failure: runtime::Unpressed,
) -> rusqlite::Result<()> {
    let (why, outcome) = match &failure {
        runtime::Unpressed::Refused(why) => (why, "goes back to the queue"),
        runtime::Unpressed::Unsure(why) => (why, "is uncertain"),
    };
    if state::paste_failed(db, attempt.outbox, why)? {
        eprintln!(
            "priory daemon: prompt {} {outcome}, as typing into {} failed: {why}",
            attempt.outbox, attempt.tmux
        );
    }
    match failure {
        runtime::Unpressed::Refused(_) => state::unattempted(db, attempt),
        runtime::Unpressed::Unsure(_) => state::unconfirmed(db, attempt.outbox).map(drop),
    }
}

/// Whether a person may be typing in the tmux session `name`: a client that can type is attached,
/// or tmux cannot tell. A read-only view, as Herdr opens by itself, protects nothing.
pub(super) fn watched(name: &str) -> bool {
    !matches!(runtime::clients(name), runtime::Found::Live(0))
}

/// What a `Short` says is missing, such as `10.0 GB of disk free, keeps 20.0 GB free`.
fn missing(short: &crate::room::Short) -> String {
    short
        .reason
        .trim_start_matches("waits for room: ")
        .to_owned()
}

/// Why `run` exited, when the disk is too short to start its agent again.
fn disk_short(
    db: &Connection,
    factory: &Factory,
    share: &Share,
    home: &Path,
    run: &state::LiveRun,
) -> rusqlite::Result<Option<String>> {
    let need = crate::room::need(factory.agents.get(&run.agent).map(|agent| &agent.value));
    let promised = state::promised_with(
        db,
        factory,
        Some(run.task),
        state::Grants::All,
        crate::usage::memory,
        |_, pid| priory_runtime::room::tree(pid, &mut std::collections::BTreeSet::new()),
    )?;
    Ok(room::measure(home)
        .ok()
        .and_then(|room| crate::room::wait(&room, share, promised, need))
        .filter(|short| short.resource == "disk")
        .map(|short| format!("disk full ({})", missing(&short))))
}

/// Classifies why a run's agent exited; the admission's room check holds a memory restart. `swept`
/// is the cause a sweep just ran for.
fn diagnose(
    db: &Connection,
    factory: &Factory,
    share: &Share,
    home: &Path,
    agent: &str,
    swept: Option<String>,
) -> Result<Repair, Error> {
    let need = crate::room::need(factory.agents.get(agent).map(|agent| &agent.value));
    let promised = state::promised(db, factory)?;
    // An unreadable room confirms nothing.
    let short = room::measure(home).map(|room| crate::room::wait(&room, share, promised, need));
    if let Some(cause) = swept {
        return Ok(Repair {
            cause,
            action: "sweep",
            gone: short.is_ok_and(|short| short.is_none_or(|short| short.resource != "disk")),
        });
    }
    match short {
        Ok(Some(found)) if found.resource == "memory" => Ok(Repair {
            cause: format!("out of memory ({})", missing(&found)),
            action: "wait for room",
            gone: true,
        }),
        _ => Ok(Repair {
            cause: "the harness crashed".to_owned(),
            action: "restart",
            gone: true,
        }),
    }
}

/// direnv's stderr `error` as one line with `secrets` hidden. They are hidden before the lines join,
/// since a joined value would no longer match one that spans lines.
fn envrc_error(error: &str, secrets: &[String]) -> String {
    let error = crate::screen::plain(error);
    crate::screen::redact(&error, secrets, None)
        .map(|(shown, _)| shown)
        .filter(|shown| !crate::screen::holds_any_secret(shown, secrets))
        .map_or_else(
            || "[redacted]".to_owned(),
            |shown| runtime::one_line(&shown),
        )
}

/// Records that direnv failed with `error` before run `run`'s harness started, which then started
/// without the `.envrc`: in the trace and as its task's reason.
fn direnv_failed(
    db: &mut Connection,
    trace: &Trace,
    run: &state::LiveRun,
    error: &str,
) -> Result<(), Error> {
    let secrets = crate::screen::secrets(&trace.factory.secret_envs());
    let mut error = envrc_error(error, &secrets);
    if let Some(worktree) = &run.worktree {
        error = error.replace(&format!("{worktree}/"), "");
    }
    let why = if error.is_empty() {
        "direnv exited before the harness started".to_owned()
    } else {
        error
    };
    let grant = priory_runtime::trust::Grant {
        path: run.worktree.as_deref().unwrap_or_default().into(),
        file: std::path::PathBuf::new(),
        outcome: priory_runtime::trust::Outcome::Failed,
        why: Some(why.clone()),
    };
    let tx = db.transaction()?;
    crate::trace::trusted(&tx, trace, run.id, "direnv", &grant, None)?;
    state::direnv(&tx, run.id, 2)?;
    state::without_envrc(&tx, run.task, &why)?;
    tx.commit()?;
    Ok(())
}

/// Why a live run must end: its harness's trust dialog, no `SessionStart`, a permission prompt, or
/// a turn past its step's timeout. The flag says the dialog asked for trust that `granted`, the
/// run's own grant, had recorded. `throttled` says what the slice's CPU quota kept back.
fn verdict(
    run: &state::LiveRun,
    factory: &Factory,
    home: &Path,
    granted: &dyn Fn() -> bool,
    throttled: &dyn Fn() -> Option<String>,
) -> Option<(&'static str, String, bool)> {
    // Claude and Codex ask whether to trust a folder, and Codex its hooks, before any hook; Priory
    // never answers.
    let harness = harness_of(factory, &run.agent);
    let trust = || {
        let clone = run
            .worktree
            .as_deref()
            .and_then(|worktree| runtime::clone_of(Path::new(worktree)))
            .map_or_else(|| "<clone>".to_owned(), |clone| clone.display().to_string());
        let exe = runtime::exe().unwrap_or_else(|_| "priory".into());
        let worktrees = home.join("worktrees").display().to_string();
        harness.trust(&exe, &clone, &worktrees)
    };
    let rows = (!run.ready).then(|| runtime::screen(&run.tmux).join("\n"));
    // A screen the silent tick did not get reads as empty: the verdict waits for a later tick.
    if rows.is_some() && runtime::silent_briefly() {
        return None;
    }
    if let Some(rows) = &rows
        && harness.asks_trust(rows)
    {
        if granted() {
            let reason = format!(
                "{} asked whether to trust {} although Priory recorded its trust; this version of \
                 the harness keys trust differently. Trust the folder by hand, or turn \
                 trust_worktrees off",
                harness.program(),
                run.worktree.as_deref().unwrap_or("its folder"),
            );
            return Some(("exited", reason, true));
        }
        let trust = trust();
        let reason = format!(
            "{} asked whether to trust {}; Priory never answers it. {}{}",
            harness.program(),
            run.worktree.as_deref().unwrap_or("its folder"),
            trust[..1].to_uppercase(),
            &trust[1..]
        );
        return Some(("exited", reason, false));
    }
    let handed = || runtime::direnv_handed(home, &run.session).map(|ago| ago.as_secs() as i64);
    let late = run.waited.and_then(|waited| {
        // Read only past the shortest window, since each read is a query.
        let trusted = waited >= state::READY_WITHIN && granted();
        let handed = (run.direnv != 0).then(handed).flatten();
        state::late(waited, run.direnv != 0, handed, trusted).map(|within| (within, trusted))
    });
    if let Some((within, trusted)) = late {
        let program = harness.program();
        let ready = rows.as_deref().is_some_and(|rows| harness.at_prompt(rows));
        let throttling = throttled();
        // Claude 2.1.330 resumed some sessions to an idle prompt without running their hooks.
        if run.resumes && ready && throttling.is_none() {
            let reason = format!(
                "{program} showed no SessionStart within {within}s when Priory resumed session {}",
                run.session
            );
            return Some(("unresumed", reason, false));
        }
        let mut reason = if run.direnv == 1 && runtime::direnv_loading(home, &run.session) {
            format!(
                "direnv did not finish loading {}/.envrc within {within}s, so {program} never \
                 started; warm it with `direnv exec <worktree> true`, or fix the .envrc",
                run.worktree.as_deref().unwrap_or("its folder"),
            )
        } else {
            let known = trusted && !harness.reviews_hooks();
            let recorded = if known {
                " although Priory recorded its trust"
            } else {
                ""
            };
            let advice = match (ready || known, throttling) {
                (true, Some(throttled)) => throttled,
                (true, None) if ready => "its prompt is ready and asks for no trust, so its \
                                          SessionStart hook is late or never reached the daemon"
                    .to_owned(),
                (true, None) => "it started too slowly".to_owned(),
                (false, Some(throttled)) => format!("{}; {throttled}", trust()),
                (false, None) => trust(),
            };
            format!("{program} showed no SessionStart within {within}s{recorded}; {advice}")
        };
        reason.push_str(". Resume the task to try again");
        let rows = rows.unwrap_or_default();
        let secrets = crate::screen::secrets(&factory.secret_envs());
        // When a secret still shows after redaction, no row of the pane is kept.
        let shown = crate::screen::redact(&rows, &secrets, None)
            .map_or_else(|| "[redacted]".to_owned(), |(shown, _)| shown);
        eprintln!(
            "priory daemon: run {} never started; its pane ended with:\n{shown}",
            run.id,
        );
        let screen: Vec<_> = shown.lines().collect();
        let tail: Vec<_> = screen[screen.len().saturating_sub(5)..]
            .iter()
            .map(|line| line.trim())
            .collect();
        if !tail.is_empty() {
            reason.push_str(&format!(". Its pane ended with: {}", tail.join(" | ")));
        }
        return Some(("exited", reason, false));
    }
    if let Some(message) = &run.prompted {
        let reason = format!("run {} stopped on a permission prompt: {message}", run.id);
        return Some(("permission", reason, false));
    }
    let limit = factory
        .workflows
        .get(&run.workflow)
        .and_then(|workflow| workflow.value.steps.iter().find(|step| step.id == run.step))
        .and_then(|step| step.timeout)
        .unwrap_or(TIMEOUT)
        .as_secs();
    run.turn.filter(|turn| *turn >= limit as i64).map(|_| {
        let reason = format!("run {} timed out: its turn ran past {limit}s", run.id);
        ("timeout", reason, false)
    })
}

/// Applies what people sent, and says whether `tend` may go on. A locked state file ends `tend`
/// early and not the daemon: the line waits in `lines.again`, and the pass's next `pass!` tries it
/// again and reports the lock.
fn people(lines: &mut Lines, db: &mut Connection, trace: &Trace) -> Result<bool, Error> {
    match lines.people(db, trace) {
        Ok(()) => Ok(true),
        Err(error) if locks::locked(&error) => Ok(false),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn a_late_run_whose_envrc_still_loads_names_direnv_rather_than_folder_trust() {
        let home = std::env::temp_dir().join(format!("priory-late-direnv-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        let spool = runtime::direnv_spool(&home, "s");
        fs::create_dir_all(&spool).unwrap();
        fs::write(spool.join("direnv.error"), "direnv: loading .envrc\n").unwrap();
        let run = state::LiveRun {
            id: 1,
            task: 1,
            step: "implement".into(),
            agent: "implementer".into(),
            workflow: "w".into(),
            tmux: format!("priory-late-direnv-{}", std::process::id()),
            session: "s".into(),
            worktree: Some("/w/1".into()),
            ready: false,
            waited: Some(600),
            harness: None,
            direnv: 1,
            resumes: false,
            turn: None,
            prompted: None,
        };

        let (ended_as, reason, _) =
            verdict(&run, &Factory::default(), &home, &|| true, &|| None).unwrap();

        assert_eq!(ended_as, "exited");
        assert!(
            reason.starts_with(
                "direnv did not finish loading /w/1/.envrc within 600s, so claude never started"
            ),
            "{reason}"
        );
        assert!(!reason.contains("trust the"), "{reason}");
        assert!(
            reason.contains("fix the .envrc. Resume the task to try again"),
            "{reason}"
        );
    }

    #[test]
    fn a_secret_that_spans_lines_of_direnvs_error_is_hidden() {
        let secrets = ["first-half\n  second-half".to_owned()];

        let shown = envrc_error("direnv: first-half\n  second-half\nexit 1\n", &secrets);

        assert!(shown.contains("[redacted]"), "{shown}");
        assert!(!shown.contains("half"), "{shown}");
        assert!(shown.ends_with("exit 1"), "{shown}");
        let split = "first-\u{200b}half\n  second-half";
        assert_eq!(envrc_error(split, &secrets), "[redacted]");
    }
}
