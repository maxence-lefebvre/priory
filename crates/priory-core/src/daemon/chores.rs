use super::*;

/// How long the embedding thread waits between looks for TL;DRs to embed.
const EMBED_EVERY: Duration = Duration::from_secs(1);

/// How long the embedding thread waits after its embedder failed.
const EMBED_RETRY: Duration = Duration::from_secs(60);

/// Embeds, in the background, each task whose vector by the embedder `name` is missing or stale.
/// A failure is logged once, recorded for `priory search`, and retried later.
pub(super) fn embed_all(name: &str, mut embedder: embed::Lazy) {
    let db = match state::open() {
        Ok(db) => db,
        Err(error) => return eprintln!("priory daemon: embeddings are unavailable: {error}"),
    };
    loop {
        let mut pass = || -> Result<(), String> {
            let stale = search::stale(&db, name).map_err(|error| error.to_string())?;
            for (task, text) in stale {
                let vector = embedder.embed(name, &text)?;
                search::store(&db, task, name, &text, &vector)
                    .map_err(|error| error.to_string())?;
            }
            Ok(())
        };
        let pass = pass();
        let wait = match &pass {
            Ok(()) => EMBED_EVERY,
            Err(_) => EMBED_RETRY,
        };
        match search::failed(&db, name, pass.as_ref().err().map(String::as_str)) {
            Ok(true) => {
                if let Err(error) = &pass {
                    eprintln!("priory daemon: embeddings are unavailable: {error}");
                }
            }
            Ok(false) => {}
            Err(error) => eprintln!("priory daemon: cannot record the embedder's state: {error}"),
        }
        std::thread::sleep(wait);
    }
}

/// Records the summarizer calls that ended, then calls the summarizer on the tasks that have no
/// TL;DR yet, at most `summary::CALLS` at once. A factory with no summarizer marks them skipped.
pub(super) fn summarize(
    db: &mut Connection,
    trace: &Trace,
    dir: &Path,
    calls: &mut Vec<(i64, Script)>,
    counter: Option<&embed::Counter>,
) -> Result<(), Error> {
    for (id, mut script) in std::mem::take(calls) {
        let Some((status, log)) = script.poll() else {
            calls.push((id, script));
            continue;
        };
        let status = if status == "exit 0" || log.is_empty() {
            status
        } else {
            format!("{status}: {log}")
        };
        let output = runtime::answer(dir, id);
        summary::answered(db, trace, id, output.as_deref(), &status, counter)?;
        runtime::forget(dir, id);
    }
    let Some(model) = summary::model(trace.factory) else {
        let due = summary::due(db, summary::SKIPPED_A_PASS)?;
        // An idle pass takes no write lock.
        if due.is_empty() {
            return Ok(());
        }
        let tx = db.transaction()?;
        for (task, ..) in due {
            summary::skipped(&tx, task, "no summarizer")?;
        }
        tx.commit()?;
        return Ok(());
    };
    for (task, title, request) in summary::due(db, summary::CALLS.saturating_sub(calls.len()))? {
        let id = summary::called(db, task)?;
        let prompt = summary::prompt(&title, &request);
        let env = crate::secrets::daemon_env(trace.factory);
        match runtime::ask_claude(dir, id, model, &prompt, &env, HANDLER_TIMEOUT) {
            Ok(script) => {
                summary::spawned(db, id, script.pid(), memory::start_time(script.pid()))?;
                calls.push((id, script));
            }
            Err(error) => {
                let status = format!("cannot start: {error}");
                summary::answered(db, trace, id, None, &status, counter)?;
                runtime::forget(dir, id);
            }
        }
    }
    Ok(())
}

/// Applies the answers of the handler calls that ended. On each run stalled past the factory's
/// `stalled`, closes a known blocking panel with Esc, else calls the handler once per stall and at
/// most `handler::CALLS` times per run, and posts a report once no handler can act.
pub(super) fn handle_stalls(
    db: &mut Connection,
    trace: &Trace,
    home: &Path,
    stalls: &mut Stalls,
) -> Result<(), Error> {
    let factory = trace.factory;
    let model = handler::model(factory);
    let dir = home.join("handlers");
    // Screens first, so an answer is checked against what the run shows now.
    let quiet = handler::quiet(db)?;
    stalls
        .screens
        .retain(|run, _| quiet.iter().any(|quiet| quiet.run == *run));
    stalls
        .pressed
        .retain(|run, _| quiet.iter().any(|quiet| quiet.run == *run));
    // A tick that got no answer from tmux decides nothing, and holds the answers in flight.
    if runtime::unanswered() {
        stalls.hung = true;
        return Ok(());
    }
    for run in &quiet {
        // Each read costs a tmux call, so a stop does not wait for them all.
        if runtime::stopping() {
            break;
        }
        let shown = match runtime::pane(&run.tmux, &run.session) {
            runtime::Found::Live(pane) => runtime::agent_screen(&pane),
            runtime::Found::Gone => runtime::Found::Live(Vec::new()),
            runtime::Found::Unknown(error) => runtime::Found::Unknown(error),
        };
        let runtime::Found::Live(screen) = shown else {
            // An error that is no timeout says nothing of the other runs.
            if !runtime::unanswered() {
                stalls.screens.remove(&run.run);
                continue;
            }
            stalls.hung = true;
            return Ok(());
        };
        // A read cut short by the stop shows nothing, which is no redraw.
        if runtime::stopping() {
            break;
        }
        let seen = stalls
            .screens
            .entry(run.run)
            .or_insert_with(|| (screen.clone(), priory_runtime::clock::instant()));
        let joined = screen.join("\n");
        if seen.0 != screen {
            *seen = (screen, priory_runtime::clock::instant());
        }
        if run
            .left
            .as_deref()
            .is_some_and(|left| !left.is_empty() && left != joined)
        {
            handler::redrawn(db, run.run)?;
        }
    }
    if std::mem::take(&mut stalls.hung) {
        stalls.answered = Some(priory_runtime::clock::instant());
    }
    for mut call in std::mem::take(&mut stalls.calls) {
        let Some((status, log)) = call.script.poll() else {
            stalls.calls.push(call);
            continue;
        };
        let output = runtime::answer(&dir, call.id);
        let moved = stalls
            .screens
            .get(&call.run)
            .is_some_and(|(_, changed)| *changed > call.started);
        let status = if status == "exit 0" || log.is_empty() {
            status
        } else {
            format!("{status}: {log}")
        };
        let kill = handler::answered(db, trace, call.id, output.as_deref(), &status, moved)?;
        runtime::forget(&dir, call.id);
        kill.inspect(|tmux| runtime::kill(tmux));
    }
    let stalled = factory
        .settings
        .as_ref()
        .and_then(|settings| settings.value.stalled)
        .unwrap_or(STALLED)
        .as_secs() as i64;
    let mut stuck = HashMap::new();
    for run in handler::quiet(db)? {
        // A partial pass would report stalls from an incomplete list, so a stop skips the report.
        if runtime::stopping() {
            return Ok(());
        }
        let Some((screen, changed)) = stalls.screens.get(&run.run) else {
            continue;
        };
        let still = stalls
            .answered
            .map_or(*changed, |answered| answered.max(*changed));
        let stalled_for = run
            .silent
            .min(priory_runtime::clock::since(still).as_secs() as i64);
        if stalled_for < stalled {
            continue;
        }
        let screen = screen.clone();
        if let Some(panel) = handler::panel(&screen)
            && stalls.pressed.get(&run.run) != Some(&screen)
        {
            let pane = runtime::pane(&run.tmux, &run.session).live();
            match pane.map(|pane| runtime::press(&pane, "Escape")) {
                Some(Ok(())) => {
                    eprintln!(
                        "priory daemon: run {} stalled on Claude Code's panel \"{panel}\", so Priory pressed Esc",
                        run.run
                    );
                    handler::dismissed(db, run.run, panel)?;
                }
                Some(Err(error)) => {
                    eprintln!(
                        "priory daemon: cannot press Esc in run {}: {error}",
                        run.run
                    );
                }
                None => {}
            }
            stalls.pressed.insert(run.run, screen);
            continue;
        }
        let in_flight = stalls.calls.iter().any(|call| call.run == run.run);
        let joined = screen.join("\n");
        // One call per stall, also across a daemon restart: `left` is the screen the last call read.
        let left = run.left.as_deref() == Some(joined.as_str());
        let Some(model) = model.filter(|_| run.calls < handler::CALLS && !left) else {
            if !in_flight {
                stuck.insert(run.run, (stalled_for, screen));
            }
            continue;
        };
        if in_flight || run.handled.is_some_and(|handled| handled <= stalled_for) {
            continue;
        }
        let id = handler::called(db, run.run, &screen)?;
        let prompt = handler::prompt(db, factory, run.run, stalled_for, &screen)?;
        let env = crate::secrets::daemon_env(factory);
        match runtime::ask_claude(&dir, id, model, &prompt, &env, HANDLER_TIMEOUT) {
            Ok(script) => {
                handler::spawned(db, id, script.pid(), memory::start_time(script.pid()))?;
                stalls.calls.push(Handling {
                    id,
                    run: run.run,
                    script,
                    started: priory_runtime::clock::stopwatch(),
                });
            }
            Err(error) => {
                let status = format!("cannot start: {error}");
                handler::answered(db, trace, id, None, &status, false)?;
                runtime::forget(&dir, id);
            }
        }
    }
    report_stalls(
        db,
        &quiet,
        stalled,
        stuck,
        &stalls.screens,
        &mut stalls.reported,
    )
}

/// Posts one report for each run in `stuck` that has none unread, and marks read the report of a
/// run whose stall ended: it left `quiet`, sent a hook event, or its screen changed since. Marks
/// read the report of an Esc once its run sent a hook event, ended or sleeps.
fn report_stalls(
    db: &Connection,
    quiet: &[handler::Quiet],
    stalled: i64,
    mut stuck: HashMap<i64, (i64, Vec<String>)>,
    screens: &HashMap<i64, (Vec<String>, Instant)>,
    reported: &mut HashMap<i64, Vec<String>>,
) -> Result<(), Error> {
    let unread = handler::stall_reports(db)?;
    reported.retain(|run, _| unread.iter().any(|(_, reported)| reported == run));
    for (seq, run) in unread {
        let silent = quiet
            .iter()
            .find(|quiet| quiet.run == run)
            .map(|quiet| quiet.silent);
        let still = screens
            .get(&run)
            .filter(|_| silent.is_some_and(|silent| silent >= stalled));
        let Some((screen, _)) = still else {
            crate::post::read(db, seq)?;
            reported.remove(&run);
            continue;
        };
        // A restarted daemon takes the screen it sees first as the one the report was posted on.
        let posted_on = reported.entry(run).or_insert_with(|| screen.clone());
        if posted_on != screen {
            crate::post::read(db, seq)?;
            reported.remove(&run);
            continue;
        }
        stuck.remove(&run);
    }
    for (run, (seconds, screen)) in stuck {
        handler::stalled(db, run, seconds, &screen)?;
        reported.insert(run, screen);
    }
    // An Esc's report stays until the run's next hook event, or until the run ends or sleeps.
    for (seq, run, age) in handler::dismissals(db)? {
        let silent = quiet.iter().find(|quiet| quiet.run == run);
        if silent.is_none_or(|quiet| quiet.silent < age) {
            crate::post::read(db, seq)?;
        }
    }
    Ok(())
}

/// Sends the trace records past the endpoint's cursor as OTLP spans, one request at a time. The
/// cursor moves only once `curl` reports success, so a failed send is retried after `EXPORT_RETRY`.
/// A batch whose sends started `otlp::UNSEEN` times without this daemon seeing them end is skipped,
/// with a report on the desk.
pub(super) fn send_spans(
    db: &Connection,
    trace: &Trace,
    home: &Path,
    export: &mut Export,
) -> Result<(), Error> {
    if let Some((mut child, cursor)) = export.sending.take() {
        let status = match child.try_wait() {
            Ok(None) => {
                export.sending = Some((child, cursor));
                return Ok(());
            }
            Ok(Some(status)) => status,
            Err(error) => {
                eprintln!("priory daemon: sending spans: {error}");
                otlp::failed(db, &export.endpoint)?;
                export.after = priory_runtime::clock::instant() + EXPORT_RETRY;
                return Ok(());
            }
        };
        let read = |pipe: Option<&mut dyn std::io::Read>| {
            let mut text = String::new();
            pipe.map(|pipe| pipe.read_to_string(&mut text));
            text.trim().to_owned()
        };
        let code = read(child.stdout.as_mut().map(|pipe| pipe as _));
        let stderr = read(child.stderr.as_mut().map(|pipe| pipe as _));
        let endpoint = &export.endpoint;
        // OTLP/HTTP: a 4xx other than 408 and 429 means the request will never be accepted.
        let rejected = code.starts_with('4') && code != "408" && code != "429";
        if status.success() && code.starts_with('2') {
            otlp::sent(db, endpoint, cursor)?;
        } else if status.success() && rejected {
            eprintln!(
                "priory daemon: {endpoint} rejected spans with HTTP {code}, so they are skipped"
            );
            otlp::sent(db, endpoint, cursor)?;
        } else {
            let detail = if status.success() {
                format!("HTTP {code}")
            } else {
                status.to_string()
            };
            eprintln!("priory daemon: sending spans to {endpoint} failed ({detail}): {stderr}");
            otlp::failed(db, endpoint)?;
            export.after = priory_runtime::clock::instant() + EXPORT_RETRY;
        }
    }
    if priory_runtime::clock::instant() < export.after {
        return Ok(());
    }
    let endpoint = &export.endpoint;
    let (cursor, request) = match otlp::pending(db, endpoint, trace)? {
        None => return Ok(()),
        Some(otlp::Pending::Batch(cursor, request)) => (cursor, request),
        Some(otlp::Pending::Empty(cursor)) => return Ok(otlp::sent(db, endpoint, cursor)?),
        Some(otlp::Pending::Unseen(cursor)) => {
            eprintln!(
                "priory daemon: gave up on spans to {endpoint} after {} sends with no end seen",
                otlp::UNSEEN
            );
            return Ok(otlp::skipped(db, endpoint, cursor)?);
        }
    };
    otlp::sending(db, endpoint, cursor)?;
    let body = home.join("otlp.json");
    let url = format!("{}/v1/traces", export.endpoint);
    let started = std::fs::write(&body, request.to_string())
        .and_then(|()| runtime::post_json(&url, export.headers.as_deref(), &body));
    match started {
        Ok(child) => export.sending = Some((child, cursor)),
        Err(error) => {
            eprintln!("priory daemon: cannot send spans to {url}: {error}");
            otlp::failed(db, &export.endpoint)?;
            export.after = priory_runtime::clock::instant() + EXPORT_RETRY;
        }
    }
    Ok(())
}

/// Records the sweep scripts that ended, then starts the scripts of a stall that just opened, for
/// its resource, and the scripts due on their `every`. Returns whether that stall is short of disk,
/// which the built-in sweep frees too.
pub(super) fn sweep_scripts(
    db: &Connection,
    factory: &Factory,
    home: &Path,
    running: &mut Vec<(i64, Script)>,
) -> Result<bool, Error> {
    let mut still = Vec::new();
    for (id, mut script) in running.drain(..) {
        match script.poll() {
            Some((status, output)) => stall::ended(db, id, &status, &output)?,
            None => still.push((id, script)),
        }
    }
    *running = still;
    let scripts = &factory.sweep().scripts;
    let scheduled = scripts.iter().filter(|script| script.every.is_some());
    stall::prune(db, scheduled.map(|script| script.run.as_str()))?;
    let swept = match stall::unswept(db)? {
        Some((stall, resource)) => {
            for script in scripts
                .iter()
                .filter(|script| script.when.is_some_and(|when| when.name() == resource))
            {
                if !stall::adopt(db, stall, &script.run)? {
                    start_script(db, factory, home, Some(stall), script, running)?;
                }
            }
            stall::swept(db)?;
            resource == "disk"
        }
        None => false,
    };
    for script in scripts {
        if let Some(every) = script.every
            && stall::due(db, &script.run, every)?
        {
            start_script(db, factory, home, None, script, running)?;
        }
    }
    Ok(swept)
}

/// Starts a sweep script for `stall`, or on its schedule without one.
fn start_script(
    db: &Connection,
    factory: &Factory,
    home: &Path,
    stall: Option<i64>,
    script: &factory::Script,
    running: &mut Vec<(i64, Script)>,
) -> Result<(), Error> {
    let id = stall::started(db, stall, &script.run)?;
    let timeout = script.timeout.unwrap_or(SCRIPT_TIMEOUT);
    let env = crate::secrets::daemon_env(factory);
    match script::spawn(&script.run, &env, home, &log_of(home, id), timeout) {
        Ok(child) => {
            stall::spawned(db, id, child.pid(), memory::start_time(child.pid()))?;
            running.push((id, child));
        }
        Err(error) => stall::ended(db, id, &format!("cannot start: {error}"), "")?,
    }
    Ok(())
}

/// Where sweep script `id` writes its output.
pub(super) fn log_of(home: &Path, id: i64) -> std::path::PathBuf {
    home.join("sweeps").join(format!("{id}.log"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn without_a_summarizer_a_backlog_is_marked_skipped_a_batch_a_pass() {
        let factory = Factory::default();
        let trace = Trace {
            factory: &factory,
            revision: None,
            machine: None,
            runner: None,
            usage: |_, _| None,
        };
        let mut db = state::memory();
        let batch = summary::SKIPPED_A_PASS as i64;
        let tasks = 2 * batch + 7;
        db.execute(
            "WITH RECURSIVE n (i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < ?1)
             INSERT INTO tasks (id, key, workflow, step, state, trigger, source, pre_title)
               SELECT i, 'cli:t' || i, 'w', 's', 'done', 'cli', 'e' || i, 'title ' || i FROM n",
            [tasks],
        )
        .unwrap();
        let skipped = |db: &Connection| -> i64 {
            db.query_row(
                "SELECT count(*) FROM summaries WHERE status = 'no summarizer'",
                [],
                |row| row.get(0),
            )
            .unwrap()
        };

        let mut passes = Vec::new();
        for _ in 0..4 {
            summarize(
                &mut db,
                &trace,
                Path::new("/nonexistent"),
                &mut Vec::new(),
                None,
            )
            .unwrap();
            passes.push(skipped(&db));
        }

        assert_eq!(passes, [batch, 2 * batch, tasks, tasks]);
    }
}
