use super::*;

pub(super) fn serve(factory: &Factory, once: bool, metrics: metrics::Pending) -> Result<(), Error> {
    // Taken first, so an edit made while the daemon starts still reloads.
    let watch = reload::Watch::new(factory);
    runtime::bound_commands(factory.command_timeout());
    if !once {
        upgrade::admit(&runtime::home(), true)?;
    }
    let home = runtime::home();
    // Only the daemon migrates, under its lock. `--once` routes beside a running daemon otherwise.
    let lock = match !once || state::older()? {
        true => Some(runtime::lock(&home)?),
        false => None,
    };
    let mut db = match lock {
        Some(_) => state::migrate()?,
        None => state::open()?,
    };
    if !once {
        beside::record(&db, factory, &home)?;
        state::checkpoints_timed(&db);
    }
    // A `--once` beside a live daemon leaves that daemon's factory settings and rows alone.
    let beside = lock.is_none() && beside::live(&db, factory, &home)?;
    if !once && state::replaying(&db)? {
        priory_runtime::clock::spawn(end_with_replay);
    }
    // Started only now, so no read of the state meets the schema before this migration.
    metrics.start()?;
    let bus = log::open(factory.log())?;
    let embedder = factory.search().embedder().map(|spec| embed::name(&spec));
    let mut counting = Counting {
        embedder: embedder.clone(),
        counter: None,
        tried: None,
    };
    let machine = room::hostname();
    let trace = Trace {
        factory,
        revision: runtime::revision(&factory.dir),
        runner: runners::runner(factory, machine.as_deref())?,
        machine,
        usage: transcript::usage,
    };
    let consumer = runners::consumer(trace.runner.as_deref());
    // Only a log another machine reads carries the watches: an intake beside a SQLite log has the
    // state file. A factory of one runner has no runner name, so it posts by its hostname.
    let poster = (trace.runner.is_some() || factory.log().backend == Backend::Postgres)
        .then(|| trace.runner.clone().or_else(|| trace.machine.clone()))
        .map(|name| name.unwrap_or_else(|| "priory".to_owned()));
    if poster.is_some() {
        bus.declare(&intake::output())?;
    }
    let mut posted = crate::watches::Posted::default();
    if !beside {
        beside::settings(&mut db, factory, &trace, embedder.as_deref())?;
    }
    // What came before writes the state alone, which a rollback puts back. A dispatch reaches further.
    let held = match lock {
        Some(lock) if !once && upgrade::held(&home) => Held::Listening(hold(factory, &home, lock)?),
        lock => Held::Lock(lock),
    };
    if !beside {
        for error in sections::dispatch(&db, factory, None)? {
            eprintln!("priory daemon: {error}");
        }
        if trace.runner.is_none() {
            runners::unplace(&mut db, &trace, counting.get(&home))?
                .iter()
                .for_each(|tmux| runtime::kill(tmux));
        }
    }
    if once {
        drain(&*bus, &consumer, &mut db, &trace, counting.get(&home))?;
        reoffer_skipped(&mut db, &trace, counting.get(&home))?;
        if let Some(poster) = &poster {
            crate::watches::post(
                &mut db,
                poster,
                &factory.runners.keys().cloned().collect(),
                intake::now()?,
                &mut posted,
            )?;
        }
        runners::flush_all(&db, &*bus)?;
        crate::held::tick(&mut db, &trace, intake::now()?)?;
        crate::report::attention::notice(&db, factory, &intake::now()?.to_string())?;
        match state::waiting(&db)? {
            0 => {}
            1 => println!("1 task waits: --once only routes; a running daemon starts it"),
            waiting => {
                println!("{waiting} tasks wait: --once only routes; a running daemon starts them")
            }
        }
        return Ok(());
    }
    // The kit's and the memories repository's fetches come before any run, so the first runs get
    // their commits.
    let mut kit = crate::kit::Fetchers::new(&db, factory, &home)?;
    kit.start(&db)?;
    // Without its key the daemon sends no notification, but still runs tasks.
    if let Err(error) = push::keys(&home) {
        eprintln!("priory daemon: notifications are off: {error}");
    }
    let searching = search::answering(
        state::read_only()?,
        home.clone(),
        crate::secrets::daemon_env(factory),
    );
    let listening = match held {
        Held::Listening(listening) => listening,
        Held::Lock(Some(lock)) => {
            runtime::check_run_lines(super::inputs::foreign);
            runtime::listen(&home, lock)?
        }
        Held::Lock(None) => return Err("the daemon runs without its lock".into()),
    };
    wake::listen(factory, &home);
    sweep::move_back(&home);
    let headers = otlp::header_file(factory, &home, "otlp-headers")?;
    let server = match factory.serve() {
        Some(config) => Some(crate::serve::start(factory, config.listen)?),
        None => None,
    };
    if let Some(name) = embedder.clone() {
        let (home, env) = (home.clone(), crate::secrets::daemon_env(factory));
        priory_runtime::clock::spawn(move || embed_all(&name, embed::Lazy::new(&home, true, env)));
    }
    let share = Share::of(factory, trace.machine.as_deref());
    let slice = slice::name();
    let claimed = slice::claim(&slice, &home);
    let scope = slice::control_group(&slice)
        .and_then(|_| match &claimed {
            Ok(()) => slice::cap(&slice, share.cpu, share.memory),
            Err(_) => Ok(()),
        })
        .and_then(|()| slice::scope(Some(&slice)))
        .unwrap_or_else(|error| {
            eprintln!(
                "priory daemon: no systemd user manager, so runs start outside {slice} and only the room check caps them: {error}"
            );
            Vec::new()
        });
    script::start_agents_in(scope.clone());
    if !scope.is_empty() {
        // Outside the agents slice too, so its CPU quota never stalls the daemon's tmux calls.
        let server = slice::scope(slice::parent(&slice).as_deref());
        runtime::start_servers_in(server.unwrap_or_default());
    }
    sweep::clear_refusal(&home);
    crate::unit::check(&home);
    let mut limits = (!scope.is_empty()).then(|| sweep::Limits::new(&slice, &home, claimed.err()));
    let mut starting = HashMap::new();
    let mut vanishing = Vanishing::default();
    // Checked once, as the slice is: a jailed task never starts unjailed where this fails.
    // A sandbox with a network list probes a jail with no network of its own too.
    let probe = |network: bool| {
        priory_runtime::jail::probe(network).inspect_err(|error| {
            let which = if network { "a networked sandbox's" } else { "jailed" };
            eprintln!(
                "priory daemon: this runner cannot start bubblewrap, so {which} tasks block: {error}"
            );
        })
    };
    let mut probed = (factory.sandboxed(), factory.networked());
    let mut jailing = super::starts::Jailing {
        shared: if probed.0 { probe(false) } else { Ok(()) },
        networked: if probed.1 { probe(true) } else { Ok(()) },
    };
    state::uncertain(&db)?;
    crate::tools::heard_at_start(&mut db, &factory.workflows)?;
    priory_runtime::cloud::sweep_servers(&home);
    // A key the push scan cannot find must stop the daemon, never leave pushes unscreened.
    crate::diocese::cloud_key()?;
    crate::keyboard::adopt(&mut db, &trace)?;
    // No one watches a compaction a stopped daemon started, so it never types its `/compact`.
    for tmux in idle::tmux_sessions(&db)? {
        runtime::kill(&tmux);
    }
    for live in idle::live(&db)? {
        idle::end(&db, live.id, "interrupted")?;
    }
    replay_spools(&mut db, &home, |db, line| {
        let (_, kill) = take(
            db,
            line,
            Peer::Spool,
            &trace,
            counting.get(&home),
            kit.current(),
        )?;
        kill.inspect(|tmux| runtime::kill(tmux));
        Ok(())
    })?;
    // One listing of the panes answers every check, so a hung tmux costs the start one timeout.
    let mut checked = reconcile::check(&mut db, &trace, kit.current())?;
    // No one bounds a script a stopped daemon started; one whose pid another process reused is gone.
    for (id, group) in stall::orphans(&db)? {
        if let Some((pid, _)) =
            group.filter(|(pid, started)| memory::started(*pid) == Ok(Some(*started)))
        {
            script::kill(pid);
        }
        let output = script::collect(&log_of(&home, id));
        stall::ended(&db, id, "interrupted by a daemon restart", &output)?;
    }
    // A `run` command neither runs twice nor runs on unbounded: it ends `failed`, and its task moves on.
    for (id, group) in state::orphan_commands(&db)? {
        if let Some((pid, _)) =
            group.filter(|(pid, started)| memory::started(*pid) == Ok(Some(*started)))
        {
            script::kill(pid);
        }
        let (out, err) = outputs_of(&home, id);
        let (stdout, stderr) = (script::collect(&out), script::collect(&err));
        tools::ran(&mut db, &trace, id, handler::INTERRUPTED, &stdout, &stderr)?;
    }
    // A recipe never runs on unbounded: one a stopped daemon left running ends, and a setup or
    // resume it ends blocks its task.
    crate::recipe::orphans(&mut db, &trace, &home)?;
    // A worktree a stopped daemon's thread was making is made again by its task's next start.
    let mut making = super::making::Making::default();
    making.recover(&db, &home)?;
    // An answer's command never runs twice: one a stopped daemon left running ends `uncertain`.
    for (id, group) in state::orphan_answers(&db)? {
        if let Some((pid, _)) =
            group.filter(|(pid, started)| memory::started(*pid) == Ok(Some(*started)))
        {
            script::kill(pid);
        }
        let (out, err) = outputs_of(&home, id);
        let (stdout, stderr) = (script::collect(&out), script::collect(&err));
        tools::ran(&mut db, &trace, id, tools::UNCERTAIN, &stdout, &stderr)?;
    }
    // A crash between ending its last script and marking it swept leaves a stall unswept.
    stall::swept(&db)?;
    // A handler call a stopped daemon started still counts, and its answer is recorded but not applied.
    let handlers = home.join("handlers");
    for (id, group) in handler::orphans(&db)? {
        if let Some((pid, _)) =
            group.filter(|(pid, started)| memory::started(*pid) == Ok(Some(*started)))
        {
            script::kill(pid);
        }
        let output = runtime::answer(&handlers, id);
        let status = handler::INTERRUPTED;
        handler::answered(&mut db, &trace, id, output.as_deref(), status, true)?;
        runtime::forget(&handlers, id);
    }
    let summaries = home.join("summaries");
    for (id, group) in summary::orphans(&db)? {
        if let Some((pid, _)) =
            group.filter(|(pid, started)| memory::started(*pid) == Ok(Some(*started)))
        {
            script::kill(pid);
        }
        let output = runtime::answer(&summaries, id);
        let status = handler::INTERRUPTED;
        let counter = counting.get(&home);
        summary::answered(&mut db, &trace, id, output.as_deref(), status, counter)?;
        runtime::forget(&summaries, id);
    }
    let mut summarizing = Vec::new();
    crate::guide::adopt(&db, &home)?;
    crate::preview::adopt(&db, &home)?;
    let mut guiding = None;
    let mut stalls = Stalls::default();
    let mut export = factory.otlp().map(|endpoint| Export {
        endpoint: endpoint.trim_end_matches('/').to_owned(),
        headers,
        sending: None,
        after: priory_runtime::clock::instant(),
    });
    let mut scripts = Vec::new();
    let mut commands = Vec::new();
    let mut recipes = crate::recipe::Running::default();
    let mut probes = crate::connectors::Probes::default();
    let mut records = crate::evidence::Records::default();
    let mut previews = crate::preview::Previews::default();
    let mut posts = crate::reviews::Posts::default();
    let mut deliveries = deliver::adopt(&db)?;
    let mut attaching = Vec::new();
    let mut pushing = push::Sending::default();
    let mut desktop = factory
        .desktop_notifications()
        .then(notify::Desktop::default);
    let mut reads = Reads::default();
    let mut deciding = crate::decision::intake::Deciding::default();
    let mut weighing = crate::decision::asks::Weighing::default();
    let mut peeked = tools::Peeked::default();
    let mut reading = crate::doing::Reading::default();
    let mut grading = crate::gates::Grading::default();
    let every = factory.sweep().every.unwrap_or(SWEEP);
    let mut swept: Option<Instant> = None;
    let mut sweeping = sweep::Sweeping::default();
    let mut wanting = runners::wants::Wanting::default();
    let mut reclaiming = sweep::Reclaim::default();
    let mut held: Option<Instant> = None;
    let mut forgot = priory_runtime::clock::instant();
    let mut beats: Option<Instant> = None;
    let mut pruning = false;
    let mut alive = None;
    let mut aged = None;
    let mut link = Link::default();
    let mut redispatch: Option<Instant> = None;
    let mut entering = Entering::default();
    let mut live = Live::new(factory, watch, trace.revision.clone(), server);
    let mut upgrader = Upgrader::new(factory);
    crate::watchdog::watch(&home);
    // Until the first catch-up after a start or a lost link, the rest of the log may withdraw a task.
    let mut catching_up = true;
    // Passes that hold work are one tick for the watchdog, which the first other pass ends.
    let mut holding = false;
    // A runner applies no line of the socket until it has read the whole log, nor does its stop.
    let mut holds_lines = trace.runner.is_some();
    let mut lines = Lines {
        socket: &listening.lines,
        waiting: VecDeque::new(),
        again: None,
    };
    let mut adds = Adds::default();
    let mut locked = Locked::new(&home);
    // The wait before the next pass, which the pass before it sets: none after a held pass.
    let mut next: Option<Pace> = None;
    let mut behind = false;
    let mut skips = super::skips::Skips::default();
    'pass: loop {
        // Lines apply at once; the next whole tick waits for its pace, or a pasted prompt's Enter.
        if let Some(mut pace) = next.take().filter(|_| !runtime::stopping()) {
            if wake::take_seen() {
                pace.line(Pass::Woken);
            }
            let trace = live.trace(&trace);
            while let Some(wait) =
                pace.wait(priory_runtime::clock::instant(), behind, entering.due())
            {
                if !pace.takes_lines() {
                    std::thread::sleep(wait);
                    break;
                }
                let line = match lines.waiting.pop_front() {
                    Some(line) => Ok(line),
                    None => listening.lines.recv_timeout(wait),
                };
                match line {
                    Ok(line) => {
                        ticks::begin();
                        ticks::phase("signals");
                        let applied = apply(
                            &mut db,
                            line,
                            &trace,
                            counting.get(&home),
                            kit.current(),
                            &searching,
                            &mut adds,
                            &mut lines.waiting,
                        );
                        crate::watchdog::ended(&home);
                        // A line that met a lock is back in `waiting`, for the next try.
                        match applied {
                            Ok(pass) => pace.line(pass),
                            Err(error) if locked.met(&error, priory_runtime::clock::instant()) => {
                                pace.lock()
                            }
                            Err(error) => return Err(error),
                        }
                        if runtime::stopping() {
                            break;
                        }
                    }
                    Err(RecvTimeoutError::Timeout) => break,
                    Err(RecvTimeoutError::Disconnected) => {
                        return Err("the signal socket closed".into());
                    }
                }
            }
        }
        if runtime::stopping() {
            // A parked poll holds its socket open, so the stop answers it first.
            memory::release_all();
            let trace = live.trace(&trace);
            adds.stop(&mut db, &trace, counting.get(&home))?;
            crate::reviews::stop(&mut db, &mut posts)?;
            if let Some((line, _)) = lines.again.take() {
                lines.waiting.push_front(line);
            }
            let waiting = std::mem::take(&mut lines.waiting);
            let mut answer = |line: Line| match holds_lines {
                true => not_applied(line),
                false => {
                    let counter = counting.get(&home);
                    let kit = kit.current();
                    let mut unapplied = VecDeque::new();
                    apply(
                        &mut db,
                        line,
                        &trace,
                        counter,
                        kit,
                        &searching,
                        &mut adds,
                        &mut unapplied,
                    )
                    .map(drop)
                }
            };
            for line in waiting {
                answer(line)?;
            }
            return listening.stop(answer);
        }
        let tick = priory_runtime::clock::stopwatch();
        // A pass that meets a lock ends with `pass!`, and the next tries again at this pace.
        next = Some(Pace::after_lock(tick));
        peer::new_tick();
        if !std::mem::take(&mut holding) {
            ticks::begin();
        }
        if live.poll(&mut db, &trace, true)? {
            // What a part did depends on the factory too.
            skips.forget();
            let factory = live.factory();
            state::bands(&mut db, &factory.bands(), factory.age())?;
            state::fairness(&mut db, factory.fair(), &factory.lanes().weights())?;
            state::pattern_least(&db, factory.pattern_least())?;
            state::irreversible_asks(&mut db, &factory.workflows)?;
            state::undelegable_asks(&mut db, &factory.workflows)?;
            state::written_steps(&mut db, &factory.workflows)?;
            state::step_stages(&mut db, &factory.workflows)?;
            state::wake_bands(&mut db, &factory.workflows)?;
            // A reload that jails a workflow probes as a start would.
            if !probed.0 && factory.sandboxed() {
                probed.0 = true;
                jailing.shared = probe(false);
            }
            if !probed.1 && factory.networked() {
                probed.1 = true;
                jailing.networked = probe(true);
            }
        }
        let trace = live.trace(&trace);
        let factory = trace.factory;
        skips.pass(factory.skip_quiet(), tick);
        ticks::phase("messages");
        // A runner back from away reads the log, and so drops the tasks that moved, before any run
        // and before it publishes what it queued meanwhile.
        ticks::profiled_part("drain");
        let drained = link.due().then(|| {
            let counter = {
                let _part = ticks::part("token counter");
                counting.get(&home)
            };
            // A runner answers no ask before it read the whole log: a task may have moved.
            let mut people = |db: &mut Connection| match trace.runner {
                None => lines.people(db, &trace),
                Some(_) => Ok(()),
            };
            drain_some(
                &*bus,
                &consumer,
                &mut db,
                &trace,
                counter,
                true,
                &mut people,
            )
        });
        // What a runner says follows from the whole log, so it says nothing before it read it.
        behind = matches!(drained, Some(Ok(false)));
        ticks::profiled_part("journals::prune");
        pass!(locked, {
            let _part = ticks::part("journals");
            crate::journals::prune(&db)
        });
        holds_lines = behind && trace.runner.is_some();
        ticks::profiled_part("runners::tick");
        if let Some(me) = &trace.runner
            && !behind
        {
            pass!(locked, {
                let _part = ticks::part("runner");
                runners::tick(&mut db, me, factory, intake::now()?, &mut alive)
            });
            pass!(locked, {
                let _part = ticks::part("screens");
                runners::screens::answer(&mut db, me, factory, intake::now()?)
            });
        }
        ticks::profiled_part("watches::post");
        if let Some(poster) = poster.as_deref().filter(|_| !behind) {
            pass!(locked, {
                let _part = ticks::part("watches");
                crate::watches::post(
                    &mut db,
                    poster,
                    &factory.runners.keys().cloned().collect(),
                    intake::now()?,
                    &mut posted,
                )
            });
        }
        ticks::profiled_part("flush");
        if let Some(drained) = drained {
            let tried = drained.and_then(|caught_up| match caught_up {
                true => {
                    let _part = ticks::part("flush");
                    runners::flush(&db, &*bus)
                }
                false => Ok(()),
            });
            {
                let _part = ticks::part("backlog");
                metered(&*bus, tried.as_ref().copied());
            }
            let reached = tried.is_ok();
            catching_up = tried.is_err() || (catching_up && behind);
            pass!(locked, link.tried(&db, tried));
            // A pick's request that a lost log refused goes out once the log answers again.
            if reached && redispatch.is_none_or(|after| priory_runtime::clock::instant() >= after) {
                let _part = ticks::part("dispatch");
                let failed = sections::dispatch(&db, factory, None)?;
                for error in &failed {
                    eprintln!("priory daemon: {error}");
                }
                redispatch =
                    (!failed.is_empty()).then(|| priory_runtime::clock::instant() + REDISPATCH);
            }
        }
        crate::cloud::hold(behind && (trace.runner.is_some() || catching_up));
        // A task that moved may still be in the rest of the log: a runner acts on none before that,
        // not even on an answer to it.
        if behind && trace.runner.is_some() {
            ticks::record(tick.elapsed());
            holding = true;
            next = None;
            continue;
        }
        ticks::phase("signals");
        // A person's line goes on applying while the replies take in the log, as in the drain
        // above. A locked state file leaves it for the next try.
        let mut people = |db: &mut Connection| match trace.runner {
            None => match lines.people(db, &trace) {
                Err(error) if locks::locked(&error) => Ok(()),
                applied => applied,
            },
            Some(_) => Ok(()),
        };
        ticks::profiled_part("adds::finish");
        adds.finish(&mut db, &trace, counting.get(&home), &mut people)?;
        ticks::profiled_part("people");
        pass!(locked, lines.people(&mut db, &trace));
        while let Some(line) = lines.waiting.pop_front() {
            pass!(
                'pass,
                locked,
                apply(
                    &mut db,
                    line,
                    &trace,
                    counting.get(&home),
                    kit.current(),
                    &searching,
                    &mut adds,
                    &mut lines.waiting,
                )
            );
            pass!('pass, locked, lines.people(&mut db, &trace));
        }
        // A run that ended may have freed the memory a waiting build polls for.
        ticks::profiled_part("memory::answer");
        pass!(locked, memory::answer(&db, trace.factory, &share));
        if behind && catching_up {
            ticks::record(tick.elapsed());
            holding = true;
            next = None;
            continue;
        }
        // A stop starts after the phase in progress, not after the whole tick.
        if runtime::stopping() {
            continue;
        }
        ticks::phase("commands");
        // After the socket's lines, so an answer a person sent before this tick comes first.
        let head = |worktree: &Path, branch: &str| runtime::kept_head(&home, worktree, branch);
        // A lock ends the pass, for the next to try again, only at a step that keeps no work in
        // memory and does nothing outside the state file before its write; any other step ends
        // the daemon, and its start recovers.
        ticks::profiled_part("undo::tick");
        pass!(locked, tools::undo::tick(&mut db, &trace, &head));
        pass!(locked, crate::held_acts::tick(&mut db, &trace));
        ticks::profiled_part("reviews::tick");
        pass!(locked, crate::reviews::tick(&mut db, &trace));
        ticks::profiled_part("autopilot::tick");
        pass!(locked, crate::autopilot::tick(&mut db, &trace, &head));
        ticks::profiled_part("start_answers");
        pass!(locked, start_answers(&mut db, &trace, &home, &mut commands));
        ticks::profiled_part("run_commands");
        run_commands(&mut db, &trace, &home, &mut commands)?;
        // A teardown that ended lets the sweep remove its worktree now, not a sweep later.
        ticks::profiled_part("recipe::tick");
        if crate::recipe::tick(&mut db, &trace, &home, &mut recipes)? {
            swept = None;
        }
        if runtime::stopping() {
            continue;
        }
        pass!(locked, lines.people(&mut db, &trace));
        ticks::phase("evidence");
        ticks::profiled_part("evidence::tick");
        crate::evidence::tick(&mut db, factory, &home, &mut records)?;
        crate::preview::tick(&mut db, factory, &home, &scope, &mut previews)?;
        ticks::profiled_part("reviews::post");
        crate::reviews::post(&mut db, &home, &mut posts)?;
        if runtime::stopping() {
            continue;
        }
        ticks::phase("kit");
        pass!(locked, kit.tick(&db));
        let fetched = kit.current();
        if runtime::stopping() {
            continue;
        }
        pass!(locked, lines.people(&mut db, &trace));
        ticks::phase("runs");
        // Once a tmux call of the tick gets no answer, the tick asks tmux nothing more. The start's
        // checks go first, so the tick asks nothing until they ran.
        ticks::profiled_part("reconcile");
        let asking = runtime::asking();
        if !checked {
            checked = reconcile::check(&mut db, &trace, fetched)?;
        }
        // A session a start's `new-session` made late is killed once tmux answers.
        if runtime::late() && checked && reconcile::sweep(&db)? {
            runtime::swept();
        }
        ticks::profiled_part("tend");
        tend(
            &mut db,
            &trace,
            &share,
            &home,
            &scope,
            &jailing,
            &mut commands,
            &mut recipes,
            &mut making,
            &mut probes,
            fetched,
            &mut entering,
            &mut attaching,
            &mut starting,
            &mut vanishing,
            &mut sweeping,
            &mut wanting,
            &mut lines,
            checked,
        )?;
        // Committed first, so a crash before the kill leaves an ended run, not a lost one.
        ticks::profiled_part("over_budget_in_turn");
        for tmux in tools::over_budget_in_turn(&mut db, &trace, &mut peeked, &watched)? {
            runtime::kill(&tmux);
        }
        ticks::profiled_part("heard_all");
        for tmux in pass!(locked, tools::heard_all(&mut db, &trace)) {
            runtime::kill(&tmux);
        }
        ticks::profiled_part("doing::read");
        pass!(
            locked,
            crate::doing::read(
                &db,
                &trace,
                &mut reading,
                priory_runtime::clock::wall(),
                priory_runtime::clock::instant()
            )
        );
        if runtime::stopping() {
            continue;
        }
        pass!(locked, lines.people(&mut db, &trace));
        ticks::phase("background work");
        ticks::profiled_part("compact_idle");
        compact_idle(&db, &trace, &home, &scope, fetched)?;
        ticks::profiled_part("gauge::time_out");
        pass!(locked, crate::gauge::time_out(&mut db, &trace));
        ticks::profiled_part("api_errors::tick");
        // Committed first, so a crash before the kill leaves an ended run, not a lost one.
        for tmux in pass!(locked, crate::api_errors::tick(&mut db, &trace)) {
            runtime::kill(&tmux);
        }
        ticks::profiled_part("handle_stalls");
        handle_stalls(&mut db, &trace, &home, &mut stalls)?;
        drop(asking);
        let counter = counting.get(&home);
        let busy = !summarizing.is_empty();
        skips.run(
            &mut db,
            "summarize",
            busy,
            stall::clock(),
            |db| summarize(db, &trace, &summaries, &mut summarizing, counter),
            |_| Ok(None),
        )?;
        ticks::profiled_part("guide::tick");
        crate::guide::tick(&mut db, &trace, &home, &share, &mut guiding)?;
        ticks::profiled_part("send_spans");
        if let Some(export) = &mut export {
            send_spans(&db, &trace, &home, export)?;
        }
        pass!(locked, lines.people(&mut db, &trace));
        ticks::profiled_part("deliver::tick");
        deliver::tick(&db, factory, &home, &mut deliveries)?;
        ticks::profiled_part("attach::tick");
        crate::attach::tick(&mut db, &trace, &mut attaching)?;
        ticks::profiled_part("stall::alarm");
        pass!(locked, stall::alarm(&db, stall::clock()));
        ticks::profiled_part("jam::alarm");
        pass!(
            locked,
            crate::jam::alarm(
                &db,
                trace.runner.as_deref(),
                factory.jam_after(),
                stall::clock(),
            )
        );
        ticks::profiled_part("jam::forget_gone");
        if trace.runner.is_none() {
            pass!(
                locked,
                crate::jam::forget_gone(&db, factory, stall::clock())
            );
        }
        ticks::profiled_part("review::record");
        pass!(locked, crate::review::record(&db, factory, stall::clock()));
        let (repeat, now) = (factory.desk_repeat(), stall::clock());
        let again = skips.run(
            &mut db,
            "repeat::tick",
            false,
            now,
            |db| crate::repeat::tick(db, repeat, now),
            |db| crate::repeat::next(db, repeat, now),
        )?;
        pass!(locked, crate::returns::tick(&db, stall::clock()));
        ticks::profiled_part("push::tick");
        push::tick(&db, &home, &mut pushing)?;
        ticks::profiled_part("notify::tick");
        if let Some(desktop) = &mut desktop {
            notify::tick(&db, desktop, &again)?;
        }
        pass!(locked, lines.people(&mut db, &trace));
        ticks::profiled_part("snooze::tick");
        pass!(locked, snooze::tick(&mut db, &trace));
        ticks::profiled_part("age_queue");
        pass!(locked, state::age_queue(&db, &mut aged));
        ticks::profiled_part("reoffer_skipped");
        pass!(
            locked,
            reoffer_skipped(&mut db, &trace, counting.get(&home))
        );
        ticks::profiled_part("read_states");
        read_states(&mut db, &mut reads, &trace)?;
        ticks::profiled_part("read_heads");
        read_heads(&mut db, &mut reads, &trace)?;
        // The rest of the log may hold an outcome already, as it does on a replay.
        ticks::profiled_part("decision::intake");
        if !behind {
            crate::decision::intake::tick(&mut db, &trace, &mut deciding)?;
        }
        let head = |worktree: &Path, branch: &str| runtime::kept_head(&home, worktree, branch);
        ticks::profiled_part("decision::asks");
        crate::decision::asks::tick(&mut db, &trace, &mut weighing, &head)?;
        ticks::profiled_part("gates::tick");
        for tmux in crate::gates::tick(&mut db, &trace, &home, &mut grading, &head)? {
            runtime::kill(&tmux);
        }
        pass!(locked, lines.people(&mut db, &trace));
        ticks::profiled_part("sweep_scripts");
        if sweep_scripts(&db, factory, &home, &mut scripts)? {
            swept = None;
        }
        ticks::profiled_part("call_sweeper");
        let sweep = factory.sweep();
        if let (Some(_), Some(workflow)) = (&sweep.agent, factory.workflows.get(factory::SWEEP)) {
            let after = sweep.after.unwrap_or(AFTER);
            let band = factory.bands().first().copied();
            pass!(
                locked,
                stall::call_sweeper(&mut db, after, band, &workflow.value.start, &home)
            );
        }
        ticks::profiled_part("jam::call_agent");
        if let (Some(_), Some(workflow)) =
            (factory.jam_agent(), factory.workflows.get(factory::JAM))
        {
            let band = factory.bands().first().copied();
            pass!(
                locked,
                crate::jam::call_agent(
                    &mut db,
                    trace.runner.as_deref(),
                    band,
                    &workflow.value.start,
                    stall::clock(),
                )
            );
        }
        ticks::profiled_part("held::tick");
        if held.is_none_or(|at| priory_runtime::clock::since(at) >= HELD) {
            pass!(locked, crate::held::tick(&mut db, &trace, intake::now()?));
            pass!(
                locked,
                crate::report::attention::notice(&db, factory, &intake::now()?.to_string())
            );
            // After the steps, so a pass that meets the lock tries them again at the next one.
            held = Some(priory_runtime::clock::instant());
        }
        ticks::profiled_part("forget_unspooled");
        if priory_runtime::clock::since(forgot) >= FORGET {
            pass!(
                locked,
                calls::forget_unspooled(&db, &runtime::spooled(&home))
            );
            forgot = priory_runtime::clock::instant();
        }
        ticks::profiled_part("runners::prune");
        if pruning || beats.is_none_or(|at| priory_runtime::clock::since(at) >= BEATS_PRUNED) {
            if !pruning {
                beats = Some(priory_runtime::clock::instant());
                // Another runner's screens and details go only when a newer one comes, so the
                // hourly beat drops those past their keep.
                for (what, pruned) in [
                    ("screens", runners::screens::prune(&db)),
                    ("details", runners::details::prune(&db)),
                ] {
                    if let Err(error) = pruned {
                        eprintln!("priory daemon: pruning other runners' {what}: {error}");
                    }
                }
            }
            // Pruning only drops dedup rows, so a failure must not stop the daemon.
            pruning = match runners::prune(&db, PRUNED_A_PASS) {
                Ok(deleted) => deleted == PRUNED_A_PASS,
                Err(error) => {
                    eprintln!("priory daemon: pruning heartbeats: {error}");
                    false
                }
            };
        }
        if runtime::stopping() {
            continue;
        }
        pass!(locked, lines.people(&mut db, &trace));
        ticks::phase("sweep");
        let due =
            swept.is_none_or(|at| priory_runtime::clock::since(at) >= every) || sweeping.asked();
        if due && sweeping.start(&db, factory, &home)? {
            swept = Some(priory_runtime::clock::instant());
            if let Some(limits) = &mut limits {
                limits.check(&slice, &share, &home);
            }
        }
        // A measure from before the last removal would retire one task too many.
        let short =
            || room::measure_fresh(&home).is_ok_and(|room| crate::room::short_of_disk(&room));
        let ended = sweeping.tick(&db, factory, &home, short)?;
        if ended {
            sweep::measure(&home);
        }
        if runtime::stopping() {
            continue;
        }
        pass!(locked, lines.people(&mut db, &trace));
        ticks::phase("reclaim");
        let under = || {
            room::measure(&home)
                .is_ok_and(|room| crate::room::under_reclaim(&room, factory.sweep().reclaim))
        };
        reclaiming.tick(&mut db, factory, &home, &trace, ended, under)?;
        // A retirement costs a worktree, so it waits for what the reclaim frees.
        if reclaiming.retires() {
            sweeping.retire(&db)?;
        }
        if runtime::stopping() {
            continue;
        }
        pass!(locked, lines.people(&mut db, &trace));
        ticks::phase("upgrade");
        let working = !(commands.is_empty()
            && recipes.is_empty()
            && making.is_empty()
            && scripts.is_empty()
            && summarizing.is_empty()
            && guiding.is_none()
            && stalls.calls.is_empty()
            && deliveries.is_empty()
            && !crate::cloud::polling()
            && !posts.posting());
        upgrader.tick(&mut db, &trace, &home, working);
        locked.passed();
        ticks::record(tick.elapsed());
        crate::watchdog::ended(&home);
        next = Some(Pace::after(tick));
    }
}

/// The factory the daemon's loop reads: the one it started with, until an edit reloads it.
pub(super) struct Live<'a> {
    start: &'a Factory,
    reloaded: Option<Factory>,
    /// A valid edit the guard refused, and the digest of its files: it applies once no task is at
    /// a workflow or step it removes.
    held: Option<(Box<Factory>, reload::Digest)>,
    watch: reload::Watch,
    revision: Option<String>,
    server: Option<crate::serve::Server>,
}

impl<'a> Live<'a> {
    pub(super) fn new(
        start: &'a Factory,
        watch: reload::Watch,
        revision: Option<String>,
        server: Option<crate::serve::Server>,
    ) -> Self {
        Live {
            start,
            reloaded: None,
            held: None,
            watch,
            revision,
            server,
        }
    }

    fn factory(&self) -> &Factory {
        self.reloaded.as_ref().unwrap_or(self.start)
    }

    /// `base` with the live factory and its revision.
    pub(super) fn trace(&self, base: &Trace) -> Trace<'_> {
        Trace {
            factory: self.factory(),
            revision: self.revision.clone(),
            runner: base.runner.clone(),
            machine: base.machine.clone(),
            usage: base.usage,
        }
    }

    /// Loads an edit of the factory's files once it passes every rule, and with `guard`, once it
    /// strands no task. An edit the guard refused stays held and applies once its tasks leave,
    /// unless a newer edit is settling.
    /// Returns whether a new factory is live; a refused edit keeps the last good one. Each
    /// refusal is reported once, to stderr and to the trace, and so is each reload.
    pub(super) fn poll(
        &mut self,
        db: &mut Connection,
        base: &Trace,
        guard: bool,
    ) -> Result<bool, Error> {
        let polled = self.watch.poll();
        if self.watch.committed() {
            self.revision = runtime::revision(&self.factory().dir);
        }
        let (new, files, fresh) = match polled {
            // A newer edit is settling: it replaces or drops the held one once it holds.
            Polled::Same if self.watch.settling() => return Ok(false),
            Polled::Same => match self.held.take() {
                Some((new, files)) => (new, files, false),
                None => return Ok(false),
            },
            Polled::Current => {
                self.held = None;
                crate::keep_busy::reloaded(db, &[]).map_err(Error::from)?;
                return Ok(false);
            }
            Polled::Refused(problems) => {
                self.held = None;
                reload::report("daemon", Err(&problems));
                reload::record(db, &self.trace(base), Err(&problems))?;
                crate::keep_busy::reloaded(db, &problems).map_err(Error::from)?;
                return Ok(false);
            }
            // The newer edit replaces the held one, and holds itself if it strands a task.
            Polled::Loaded(new, files) => {
                self.held = None;
                (new, files, true)
            }
        };
        let stranded = match guard {
            true => reload::stranded(db, &new)?,
            false => Vec::new(),
        };
        if !stranded.is_empty() {
            if fresh {
                reload::report("daemon", Err(&stranded));
                reload::record(db, &self.trace(base), Err(&stranded))?;
            }
            self.held = Some((new, files));
            return Ok(false);
        }
        let restart = reload::restart_only(self.factory(), &new);
        // Logged first, so the line is out before a client can see the change.
        reload::report("daemon", Ok(&restart));
        if let Some(server) = &self.server {
            server.update(&new);
        }
        self.watch.applied(&new, files);
        self.revision = runtime::revision(&new.dir);
        self.reloaded = Some(*new);
        reload::record(db, &self.trace(base), Ok(&restart))?;
        crate::keep_busy::reloaded(db, &[]).map_err(Error::from)?;
        Ok(true)
    }
}

/// How often the daemon looks again for a tokenizer it could not load.
const COUNTER_RETRY: Duration = Duration::from_secs(10);

/// Routes again each request another workflow's task held in a factory with no runners, once that
/// task failed or was dropped. With runners, the end of the holder's claim offers it again.
fn reoffer_skipped(
    db: &mut Connection,
    trace: &Trace,
    counter: Option<&crate::embed::Counter>,
) -> Result<(), Error> {
    if !trace.factory.runners.is_empty() {
        return Ok(());
    }
    // A read first, so a loop with nothing to offer takes no write lock.
    let requests = crate::subjects::skipped_here(db)?;
    if requests.is_empty() {
        return Ok(());
    }
    let tx = db.transaction()?;
    let kill = crate::subjects::reoffer_here(&tx, &requests, trace, counter)?;
    tx.commit()?;
    for tmux in kill {
        runtime::kill(&tmux);
    }
    Ok(())
}

/// The token counter of the factory's embedder, loaded from what the embedding thread downloaded.
/// The daemon's own thread never downloads: until the tokenizer is on disk, TL;DRs count words.
struct Counting {
    embedder: Option<String>,
    counter: Option<embed::Counter>,
    tried: Option<Instant>,
}

impl Counting {
    fn get(&mut self, home: &Path) -> Option<&embed::Counter> {
        let due = self
            .tried
            .is_none_or(|at| priory_runtime::clock::since(at) >= COUNTER_RETRY);
        if let (None, Some(name), true) = (&self.counter, &self.embedder, due) {
            self.tried = Some(priory_runtime::clock::instant());
            self.counter = embed::counter(name, home).ok().flatten();
        }
        self.counter.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_support::workflow;
    use super::*;
    use std::fs;

    /// Writes the factory's file once `reload::EVERY` passed, then polls.
    fn edit_then_poll(
        live: &mut Live,
        db: &mut Connection,
        base: &Trace,
        edit: impl FnOnce(),
    ) -> bool {
        edit();
        std::thread::sleep(reload::EVERY);
        live.poll(db, base, true).unwrap()
    }

    fn steps(live: &Live) -> Vec<String> {
        let workflow = &live.factory().workflows["w"].value;
        workflow.steps.iter().map(|step| step.id.clone()).collect()
    }

    #[test]
    fn a_held_edit_waits_while_a_newer_edit_settles() {
        let dir = std::env::temp_dir().join(format!("priory-held-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("workflows")).unwrap();
        fs::write(dir.join("factory.toml"), "name = \"t\"\n").unwrap();
        fs::write(dir.join("workflows/w.toml"), workflow(&["a", "b"])).unwrap();
        let start = priory_factory::rules::validated(&dir).unwrap();
        let base = Trace {
            factory: &start,
            revision: None,
            machine: None,
            runner: None,
            usage: |_, _| None,
        };
        let mut db = state::memory();
        db.execute(
            "INSERT INTO tasks (key, workflow, step, state, trigger, source)
             VALUES ('cli:a', 'w', 'b', 'running', 'cli', 'a')",
            [],
        )
        .unwrap();
        let mut live = Live::new(&start, reload::Watch::new(&start), None, None);

        // The held edit removes step b, where the task is, and names a `writing` guide.
        let held = || {
            fs::write(dir.join("W.md"), "Write plainly.\n").unwrap();
            fs::write(
                dir.join("factory.toml"),
                "name = \"t\"\nwriting = \"W.md\"\n",
            )
            .unwrap();
            fs::write(dir.join("workflows/w.toml"), workflow(&["a"])).unwrap();
        };
        assert!(!edit_then_poll(&mut live, &mut db, &base, held));
        assert!(!edit_then_poll(&mut live, &mut db, &base, || {}));
        assert_eq!(steps(&live), ["a", "b"]);

        db.execute("UPDATE tasks SET state = 'done'", []).unwrap();
        let newer = || fs::write(dir.join("workflows/w.toml"), workflow(&["a", "c"])).unwrap();
        assert!(!edit_then_poll(&mut live, &mut db, &base, newer));
        assert!(edit_then_poll(&mut live, &mut db, &base, || {}));
        assert_eq!(steps(&live), ["a", "c"]);
        // The held edit was dropped, so it never reverts the newer one.
        assert!(!edit_then_poll(&mut live, &mut db, &base, || {}));
        assert_eq!(steps(&live), ["a", "c"]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_held_edit_applied_mid_edit_keeps_the_newer_edit() {
        let dir = std::env::temp_dir().join(format!("priory-mid-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("workflows")).unwrap();
        fs::write(dir.join("factory.toml"), "name = \"t\"\n").unwrap();
        fs::write(dir.join("workflows/w.toml"), workflow(&["a", "b"])).unwrap();
        let start = priory_factory::rules::validated(&dir).unwrap();
        let base = Trace {
            factory: &start,
            revision: None,
            machine: None,
            runner: None,
            usage: |_, _| None,
        };
        let mut db = state::memory();
        db.execute(
            "INSERT INTO tasks (key, workflow, step, state, trigger, source)
             VALUES ('cli:a', 'w', 'b', 'running', 'cli', 'a')",
            [],
        )
        .unwrap();
        let mut live = Live::new(&start, reload::Watch::new(&start), None, None);

        // The held edit removes step b and names a `writing` guide, which changes what is watched.
        let held = || {
            fs::write(dir.join("W.md"), "Write plainly.\n").unwrap();
            fs::write(
                dir.join("factory.toml"),
                "name = \"t\"\nwriting = \"W.md\"\n",
            )
            .unwrap();
            fs::write(dir.join("workflows/w.toml"), workflow(&["a"])).unwrap();
        };
        assert!(!edit_then_poll(&mut live, &mut db, &base, held));
        assert!(!edit_then_poll(&mut live, &mut db, &base, || {}));

        // The task leaves and a newer edit lands before the watch is due: the held edit applies.
        db.execute("UPDATE tasks SET state = 'done'", []).unwrap();
        fs::write(dir.join("workflows/w.toml"), workflow(&["a", "c"])).unwrap();
        assert!(live.poll(&mut db, &base, true).unwrap());
        assert_eq!(steps(&live), ["a"]);

        // The newer edit still settles and loads.
        assert!(!edit_then_poll(&mut live, &mut db, &base, || {}));
        assert!(edit_then_poll(&mut live, &mut db, &base, || {}));
        assert_eq!(steps(&live), ["a", "c"]);
        let _ = fs::remove_dir_all(&dir);
    }
}
