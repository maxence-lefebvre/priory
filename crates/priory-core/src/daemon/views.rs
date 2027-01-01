use super::*;

pub(super) fn view(
    factory: &Factory,
    diocese: bool,
    metrics: metrics::Pending,
) -> Result<(), Error> {
    let watch = reload::Watch::new(factory);
    let machine = room::hostname();
    let viewer = runners::viewer(factory, machine.as_deref())?;
    // The lock keeps a second daemon of this `PRIORY_HOME` off the state, and off its migration.
    let lock = runtime::lock(&runtime::home())?;
    let mut db = state::migrate()?;
    beside::record(&db, factory, &runtime::home())?;
    metrics.start()?;
    let bus = log::open(factory.log())?;
    let trace = Trace {
        factory,
        revision: runtime::revision(&factory.dir),
        runner: None,
        machine,
        usage: transcript::usage,
    };
    // The listings add every runner's asks and tasks once this state file names its machine.
    runners::name(&db, Some(&viewer), true)?;
    runners::replay_ignored(&mut db, &viewer, factory)?;
    let consumer = runners::view_consumer(&viewer);
    let listening = runtime::listen(&runtime::home(), lock)?;
    // The key exists before the view serves, so its first `/api/push/key` finds it.
    let home = runtime::home();
    let keys = push::keys(&home);
    if let Err(error) = &keys {
        eprintln!("priory daemon: notifications are off: {error}");
    }
    let server = match factory.serve() {
        Some(config) => Some(crate::serve::start(factory, config.listen)?),
        None => None,
    };
    let serving = server.is_some();
    let mut pushing = push::Sending::default();
    let mut live = Live::new(factory, watch, trace.revision.clone(), server);
    let mut link = Link::default();
    let mut beat = None;
    let mut swept: Option<std::time::Instant> = None;
    loop {
        if runtime::stopping() {
            return listening.stop(|line| seen(&mut db, factory, line));
        }
        if swept.is_none_or(|at| priory_runtime::clock::since(at) >= Duration::from_secs(3600)) {
            hourly(&db, intake::now()?)?;
            swept = Some(priory_runtime::clock::instant());
        }
        live.poll(&mut db, &trace, false)?;
        let trace = live.trace(&trace);
        let mut behind = false;
        if link.due() {
            if diocese {
                let pushes = push::announced(&db, &keys, serving)?;
                runners::heartbeat(&*bus, &viewer, intake::now()?, pushes, &mut beat);
            }
            let drained = view_drain(&*bus, &consumer, &mut db, &viewer, &trace);
            metered(&*bus, drained.as_ref().map(|_| ()));
            behind = matches!(drained, Ok(false));
            let read_all = matches!(drained, Ok(true));
            link.tried(&db, drained.map(drop))?;
            if read_all {
                want_early(&*bus, &db, &consumer)?;
            }
        }
        push::tick(&db, &home, &mut pushing)?;
        let wait = if behind { Duration::ZERO } else { EVERY };
        match listening.lines.recv_timeout(wait) {
            Ok(line) => seen(&mut db, trace.factory, line)?,
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return Err("the signal socket closed".into()),
        }
    }
}

/// Wants the images of the open asks this view mirrors before a page reads them, once it read the
/// whole log, so an ask answered since is not one it wants for.
fn want_early(bus: &dyn Log, db: &Connection, consumer: &str) -> Result<(), Error> {
    let now = intake::now()?;
    let wants = runners::pictures::early(db, now)?;
    if wants.is_empty() {
        return Ok(());
    }
    let messages: Vec<_> = wants
        .iter()
        .map(|want| runners::pictures::wanted_message(consumer, want, now).time(now))
        .collect();
    match bus.publish_all(OUTPUT, &messages) {
        Ok(()) => runners::pictures::noted(db, &wants)?,
        Err(error) => eprintln!(
            "priory daemon: the wants of {} pictures did not reach the log: {error}",
            wants.len()
        ),
    }
    Ok(())
}

/// A view-only machine runs no sweep, yet it keeps copies of what other runners sent it: their
/// pictures, screens and task details. Its hourly pass drops those past their keep.
fn hourly(db: &Connection, now: jiff::Timestamp) -> rusqlite::Result<()> {
    runners::pictures::sweep(db, now)?;
    runners::screens::prune(db)?;
    runners::details::prune(db)?;
    Ok(())
}

/// Answers a line on a view-only machine, where since you looked, the abbots' order, a person's
/// autopilot `off`, a read report and a report opened in the reader are its own, an added task or
/// another runner's read note goes to the log, and the rest is refused.
fn seen(db: &mut Connection, factory: &Factory, line: Line) -> Result<(), Error> {
    let reply = match serde_json::from_str::<Input>(&calls::inner(&line.text)) {
        Ok(Input::Seen(line)) => state::seen(db, &line.seen).map_err(|error| error.to_string()),
        Ok(Input::AbbotOrder(line)) => {
            crate::abbots::order::put(db, &line.abbot_order).map_err(|error| error.to_string())
        }
        Ok(Input::ReportRead(line)) => crate::sections::reads::put(db, &line.report_read)?,
        Ok(Input::AutopilotOff(_)) => autopilot_off(db, factory, room::hostname().as_deref()),
        Ok(Input::Push(line)) => push::change(db, &line)?,
        Ok(Input::Read(line)) => crate::notes::read_viewed(db, factory.log(), line.read)?,
        Ok(Input::Add(line)) => view_add(db, factory, &line.add)?,
        Ok(Input::Outside(line)) if line.outside.tool == "add" => {
            match crate::outside::request(&line.outside) {
                Ok(add) => view_add(db, factory, &add)?,
                Err(refused) => Err(refused),
            }
        }
        _ => Err(VIEW_ONLY.to_owned()),
    };
    let reply = serde_json::to_string(&reply).expect("a result serializes");
    let _ = line.applied.send(reply);
    Ok(())
}

/// Publishes `add` from a view-only machine, as `priory add` does, for the runner whose filters
/// accept it to claim: `{"key": ..., "id": null, "outcome": "published"}`, with `reason` while no
/// runner accepts it yet. A request no runner ever accepts is refused, and nothing is published. A
/// repeated text adds `error`, which says nothing was added, in place of `outcome`.
fn view_add(
    db: &Connection,
    factory: &Factory,
    add: &priory_intake::request::Add,
) -> Result<Result<String, String>, Error> {
    use priory_intake::request::Refused;
    if let Some(missing) = crate::relate::missing(db, &add.relates)? {
        return Ok(Err(missing));
    }
    let labels = match priory_intake::request::person_labels(&add.labels) {
        Ok(labels) => labels,
        Err(refused) => return Ok(Err(refused)),
    };
    let reason = match runners::accepting(factory, &[labels], intake::now()?) {
        runners::Accepting::Now => None,
        runners::Accepting::Later(why) => Some(why),
        runners::Accepting::Never => {
            return Ok(Err(
                "no runner's filters accept this request, so nothing was added".to_owned(),
            ));
        }
    };
    let reply = match priory_intake::request::add(factory, add) {
        Ok(key) => {
            let mut reply = serde_json::json!({ "key": key, "id": null, "outcome": "published" });
            if let Some(reason) = reason {
                reply["reason"] = serde_json::json!(reason);
            }
            reply
        }
        Err(Refused::Invalid(refused)) => return Ok(Err(refused)),
        Err(Refused::Repeated(key)) => {
            let error = Refused::Repeated(key.clone()).to_string();
            serde_json::json!({ "key": key, "id": null, "error": error })
        }
    };
    Ok(Ok(reply.to_string()))
}

/// A person's autopilot `off` from the web view, as `priory autopilot off` does it: its reply is the
/// JSON of `autopilot::Off`.
pub(super) fn autopilot_off(
    db: &mut Connection,
    factory: &Factory,
    host: Option<&str>,
) -> Result<String, String> {
    crate::autopilot::off(db, Some(factory), host)
        .map(|off| serde_json::to_string(&off).expect("an off serializes"))
}

/// Reads the messages past the view's cursor into its mirrors, as `drain_some` does, and returns
/// whether none is left.
fn view_drain(
    bus: &dyn Log,
    consumer: &str,
    db: &mut Connection,
    viewer: &str,
    trace: &Trace,
) -> Result<bool, Error> {
    some(bus, consumer, true, &mut |delivery| {
        let message = runners::clocked(delivery.message.clone(), delivery.logged);
        runners::view(db, Some(consumer), &message, viewer, trace)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_view_only_machines_hourly_pass_drops_old_screens_and_details() {
        let db = crate::state::memory();
        db.execute(
            "INSERT INTO remote_screens (runner, run, data, taken, received)
             VALUES ('a', 3, '{}', '2026-12-28T10:00:00Z', unixepoch('now') - 3600)",
            [],
        )
        .unwrap();
        db.execute(
            "INSERT INTO remote_task_details (runner, key, data, read, received)
             VALUES ('a', 'cli:7', '{}', '2026-12-28T10:00:00Z', unixepoch('now'))",
            [],
        )
        .unwrap();
        hourly(&db, priory_runtime::clock::wall()).unwrap();
        let left = |table: &str| -> i64 {
            db.query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
                row.get(0)
            })
            .unwrap()
        };
        assert_eq!(
            left("remote_screens"),
            0,
            "a screen kept past 10 minutes goes"
        );
        assert_eq!(
            left("remote_task_details"),
            0,
            "a detail of a task no runner posts goes"
        );
    }
}
