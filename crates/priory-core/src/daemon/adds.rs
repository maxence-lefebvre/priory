//! A socket line's `add`. The loop decides who sent it and checks it, a thread of its own runs the
//! `pre` script and publishes, and the loop replies, so no tick waits on a script. At most
//! `RUNNING` threads run at once, and the rest wait in turn.

use super::*;
use priory_intake::request::{self, By, Prepared, Published, Refused};
use std::sync::Arc;
use std::thread::JoinHandle;

/// How many adds run their `pre` script at once.
const RUNNING: usize = 4;

/// How long a stop waits for running adds before it ends their scripts, well inside the
/// socket's 20 s stop window.
const STOP_WAITS: Duration = Duration::from_secs(10);

/// The adds that wait their turn or run their `pre` script on a thread of their own.
#[derive(Default)]
pub(super) struct Adds {
    queued: VecDeque<Queued>,
    running: Vec<Running>,
    stopping: bool,
}

/// Who waits for an add's reply: the line that sent it, and each line that sent its call id again.
struct Callers {
    call: Option<String>,
    applied: Vec<Sender<String>>,
}

/// An add that waits for a thread.
struct Queued {
    callers: Callers,
    prepared: Prepared,
}

/// An add whose thread runs its `pre` script, then publishes, unless a stop cancels it first.
struct Running {
    callers: Callers,
    cancel: Arc<script::Cancel>,
    done: JoinHandle<Result<Published, Refused>>,
}

impl Adds {
    /// Starts `line` when it is an add, and gives back any other line. It also gives back an add
    /// that `take` refuses or answered before, so `take` replies to it. A line that sends an
    /// add's call id again while the add runs gets that add's reply. An add whose call id cannot
    /// be taken goes back to the front of `unapplied`.
    pub(super) fn start(
        &mut self,
        db: &mut Connection,
        line: Line,
        trace: &Trace,
        unapplied: &mut VecDeque<Line>,
    ) -> Result<Option<Line>, Error> {
        let (call, text) = calls::parts(&line.text);
        let Some((add, marker)) = asked_of(&text, line.peer) else {
            return Ok(Some(line));
        };
        if checked(&text, line.peer).is_err() {
            return Ok(Some(line));
        }
        if let Some(call) = &call {
            if let Some(callers) = self.callers(call) {
                callers.applied.push(line.applied);
                return Ok(None);
            }
            if calls::stored(db, call)?.is_some() {
                return Ok(Some(line));
            }
        }
        if self.stopping {
            not_applied(line)?;
            return Ok(None);
        }
        if let Some(call) = &call
            && let Err(error) = calls::take(db, call)
        {
            unapplied.push_front(line);
            return Err(error.into());
        }
        let callers = Callers {
            call,
            applied: vec![line.applied],
        };
        let verb = match add {
            Asked::Add(_) => "add",
            Asked::Request(_) => "request",
        };
        let prepared = match adder(db, line.peer, marker.as_deref(), verb)? {
            Ok(adder) => prepared(db, &add, adder, trace.factory)?,
            Err(refused) => Err(refused),
        };
        match prepared {
            Ok(prepared) => {
                self.queued.push_back(Queued { callers, prepared });
                self.run_queued();
            }
            Err(refused) => answer(db, &callers, Err(refused))?,
        }
        Ok(None)
    }

    /// Replies to each add whose thread ended, and starts queued adds in their place. The replies
    /// share one `ADD_WAITS` of passes of the log, so a tick spends at most that on them.
    pub(super) fn finish(
        &mut self,
        db: &mut Connection,
        trace: &Trace,
        counter: Option<&embed::Counter>,
    ) -> Result<(), Error> {
        let (ended, running) = std::mem::take(&mut self.running)
            .into_iter()
            .partition::<Vec<_>, _>(|add| add.done.is_finished());
        self.running = running;
        self.run_queued();
        let until = Instant::now() + ADD_WAITS;
        for add in ended {
            self.reply(db, add, trace, counter, until)?;
        }
        Ok(())
    }

    /// Takes no more adds, waits up to `STOP_WAITS` for those running, then ends the scripts of
    /// the rest. An add the stop kept from publishing answers `NOT_APPLIED` and forgets its call
    /// id, so the client sends it again to the next daemon, which applies it once.
    pub(super) fn stop(
        &mut self,
        db: &mut Connection,
        trace: &Trace,
        counter: Option<&embed::Counter>,
    ) -> Result<(), Error> {
        self.stopping = true;
        for queued in std::mem::take(&mut self.queued) {
            unapplied(db, &queued.callers)?;
        }
        let until = Instant::now() + STOP_WAITS;
        while !self.running.is_empty() && Instant::now() < until {
            self.finish(db, trace, counter)?;
            std::thread::sleep(Duration::from_millis(20));
        }
        for add in &self.running {
            add.cancel.cancel();
        }
        for add in std::mem::take(&mut self.running) {
            self.reply(db, add, trace, counter, Instant::now())?;
        }
        Ok(())
    }

    /// The callers of the queued or running add with the call id `call`.
    fn callers(&mut self, call: &str) -> Option<&mut Callers> {
        let queued = self.queued.iter_mut().map(|add| &mut add.callers);
        let running = self.running.iter_mut().map(|add| &mut add.callers);
        queued
            .chain(running)
            .find(|callers| callers.call.as_deref() == Some(call))
    }

    /// Starts queued adds while fewer than `RUNNING` run.
    fn run_queued(&mut self) {
        while self.running.len() < RUNNING
            && let Some(Queued { callers, prepared }) = self.queued.pop_front()
        {
            let cancel = Arc::new(script::Cancel::default());
            let cancelling = Arc::clone(&cancel);
            self.running.push(Running {
                callers,
                cancel,
                done: std::thread::spawn(move || prepared.publish(&cancelling)),
            });
        }
    }

    /// Waits for `add`'s thread, then replies to its callers, taking in passes of the log until
    /// `until`.
    fn reply(
        &self,
        db: &mut Connection,
        add: Running,
        trace: &Trace,
        counter: Option<&embed::Counter>,
        until: Instant,
    ) -> Result<(), Error> {
        let published = add.done.join().unwrap_or_else(|_| {
            Err(Refused::Invalid(
                "the thread that ran its `pre` script panicked".to_owned(),
            ))
        });
        if add.cancel.cancelled() {
            return unapplied(db, &add.callers);
        }
        let reply = reply_to(db, published, trace, counter, until)?;
        answer(db, &add.callers, reply)
    }
}

/// Stores `reply` for the call id of `callers`, then sends it to each of them.
fn answer(db: &Connection, callers: &Callers, reply: Result<String, String>) -> Result<(), Error> {
    let reply = serde_json::to_string(&reply).expect("a result serializes");
    if let Some(call) = &callers.call {
        calls::answered(db, call, &reply)?;
    }
    for applied in &callers.applied {
        let _ = applied.send(reply.clone());
    }
    Ok(())
}

/// Forgets the call id of `callers`, which nothing applied, and tells each of them to send it again.
fn unapplied(db: &Connection, callers: &Callers) -> Result<(), Error> {
    if let Some(call) = &callers.call {
        calls::untake(db, call)?;
    }
    let reply = serde_json::to_string(&Err::<String, _>(runtime::NOT_APPLIED))
        .expect("a result serializes");
    for applied in &callers.applied {
        let _ = applied.send(reply.clone());
    }
    Ok(())
}

/// What a socket line asks the daemon to publish: a quick request, or a run's full request.
pub(super) enum Asked {
    Add(request::Add),
    Request(RequestLine),
}

/// The request that the socket line `text` from `peer` holds, with the run marker its CLI sent: an
/// `add` or `request` line, or a call of the outside `add` tool that `take` would not refuse.
fn asked_of(text: &str, peer: Peer) -> Option<(Asked, Option<String>)> {
    match serde_json::from_str::<Input>(text).ok()? {
        Input::Add(line) => Some((Asked::Add(line.add), line.run)),
        Input::Request(line) => {
            let run = Some(line.run.clone());
            Some((Asked::Request(line), run))
        }
        Input::Outside(line)
            if OutsideTool::parse(&line.outside.tool) == Some(OutsideTool::Add)
                && crate::outside::refused(&line.outside, || peer::refusal(peer)).is_none() =>
        {
            crate::outside::request(&line.outside)
                .ok()
                .map(|add| (Asked::Add(add), None))
        }
        _ => None,
    }
}

/// `POST /api/request`'s line: `{"add": {...}}`. `priory add` inside a run adds `run`, the run
/// marker it found in its own process, which is all the daemon knows of a sender it cannot read.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct AddLine {
    pub(super) add: request::Add,
    #[serde(default)]
    pub(super) run: Option<String>,
}

/// `priory request`'s line from a run whose log needs the connection string the run lacks:
/// `{"request": {...}, "run": ..., "factory": ...}`, with the factory folder the CLI loaded.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RequestLine {
    pub(super) request: Box<request::Request>,
    pub(super) run: String,
    pub(super) factory: std::path::PathBuf,
    // An older CLI sends its `$USER`; the source event names the run's task instead.
    #[serde(default, rename = "person")]
    _person: Option<serde::de::IgnoredAny>,
}

/// Who sent an add line: a person, a person's process that the daemon cannot read, or a run of
/// task `task`, with the abbot and project whose labels it carries.
pub(super) enum Adder {
    Person,
    Unread,
    Run {
        task: i64,
        abbot: Option<String>,
        project: Option<String>,
    },
}

/// Who sent an add line from `peer`, read from its process, which the agent cannot change. `Err`
/// refuses a line from a run's process whose run the daemon cannot find, which is never a person's.
/// Off Linux, where the daemon cannot read the process, `unread` decides from the line's `marker`.
pub(super) fn adder(
    db: &Connection,
    peer: Peer,
    marker: Option<&str>,
    verb: &str,
) -> Result<Result<Adder, String>, Error> {
    if peer == Peer::Unread && !cfg!(target_os = "linux") {
        return Ok(unread(marker, verb));
    }
    let Some(marker) = peer::refusal(peer) else {
        return Ok(Ok(Adder::Person));
    };
    let session = match peer::session_of(peer) {
        Ok(Some(session)) => session,
        Ok(None) => {
            return Ok(Err(format!(
                "{verb} refused: it comes from inside a run ({marker}), and the daemon cannot tell which run"
            )));
        }
        Err(why) => return Ok(Err(format!("{verb} refused: {why}"))),
    };
    let run = db
        .query_row(
            "SELECT runs.task, json_extract(tasks.labels, '$.abbot'),
               json_extract(tasks.labels, '$.project') FROM runs
             JOIN tasks ON tasks.id = runs.task
             WHERE runs.session = ?1 ORDER BY runs.id DESC LIMIT 1",
            [&session],
            |row| {
                Ok(Adder::Run {
                    task: row.get(0)?,
                    abbot: row.get(1)?,
                    project: row.get(2)?,
                })
            },
        )
        .optional()?;
    Ok(run.ok_or_else(|| {
        format!("{verb} refused: it comes from the pane of session {session}, which no run has")
    }))
}

/// Who sent an add line off Linux, from a process the daemon cannot read: a run when the line
/// carries the run marker its CLI found, refused since the daemon cannot tell which run, and
/// otherwise a person, whose add the `pre` script screens as `priory add` does.
fn unread(marker: Option<&str>, verb: &str) -> Result<Adder, String> {
    match marker {
        Some(marker) => Err(format!(
            "{verb} refused: it comes from inside a run ({marker}), and the daemon cannot read which process sent it"
        )),
        None => Ok(Adder::Unread),
    }
}

/// Publishes `add` as `priory add` does, then takes in one pass of the log, so the reply names the
/// task and what the request did once the pass reached it: `{"key": ..., "id": ..., "outcome": ...}`,
/// with no id when no active task has the key. A repeated text adds `error`, which says nothing was
/// added, in place of `outcome`. A run's add is screened as `priory add` is, and an abbot's wake
/// adds a worker of the abbot; `warning` and `held` say what its `pre` script did.
pub(super) fn add(
    db: &mut Connection,
    add: &Asked,
    adder: Adder,
    trace: &Trace,
    counter: Option<&embed::Counter>,
) -> Result<Result<String, String>, Error> {
    match prepared(db, add, adder, trace.factory)? {
        Ok(prepared) => {
            let published = prepared.publish(&script::Cancel::default());
            reply_to(db, published, trace, counter, Instant::now() + ADD_WAITS)
        }
        Err(refused) => Ok(Err(refused)),
    }
}

/// `asked` checked for `adder`, ready for its `pre` script, or why it is refused.
fn prepared(
    db: &Connection,
    asked: &Asked,
    adder: Adder,
    factory: &Factory,
) -> Result<Result<Prepared, String>, Error> {
    let add = match asked {
        Asked::Add(add) => add,
        Asked::Request(line) => return run_request(db, line, adder, factory),
    };
    if let Some(missing) = crate::relate::missing(db, &add.relates)? {
        return Ok(Err(missing));
    }
    let prepared = match adder {
        Adder::Person => request::prepare(factory, add, false, None, By::Person(None)),
        Adder::Unread => request::prepare(factory, add, true, None, By::Person(None)),
        Adder::Run {
            task,
            abbot,
            project,
        } => match worker_of(db, factory, task, abbot, project, "add")? {
            Ok(worker) => request::prepare(factory, add, true, worker.as_ref(), By::Task(task)),
            Err(refused) => return Ok(Err(refused)),
        },
    };
    Ok(prepared.map_err(|refused| refused.to_string()))
}

/// The worker that a run of task `task` starts when an abbot's wake runs it, or why the abbot's
/// state or its project's `workers` refuses the `verb` line. None for any other run.
fn worker_of(
    db: &Connection,
    factory: &Factory,
    task: i64,
    abbot: Option<String>,
    project: Option<String>,
    verb: &str,
) -> Result<Result<Option<request::Worker>, String>, Error> {
    let Some(abbot) = abbot else {
        return Ok(Ok(None));
    };
    if let Some(retired) = crate::abbots::states::worker_refused(db, &abbot, task)? {
        return Ok(Err(format!("{verb} refused: {retired}")));
    }
    if let Some(project) = &project {
        let at = (abbot.as_str(), project.as_str());
        if let Some(full) = crate::abbots::projects::adds_refused(db, factory, at, task)? {
            return Ok(Err(format!("{verb} refused: {full}")));
        }
    }
    Ok(Ok(Some(request::Worker {
        abbot,
        task,
        project,
    })))
}

/// A run's `request` line checked as `priory request` checks it, or why it is refused: only a run
/// of this daemon's own factory sends one.
fn run_request(
    db: &Connection,
    line: &RequestLine,
    adder: Adder,
    factory: &Factory,
) -> Result<Result<Prepared, String>, Error> {
    let Adder::Run {
        task,
        abbot,
        project,
    } = adder
    else {
        return Ok(Err(
            "request refused: only a run sends it; outside a run, priory request publishes with the log's connection string".to_owned(),
        ));
    };
    let own = factory
        .dir
        .canonicalize()
        .unwrap_or_else(|_| factory.dir.clone());
    if line.factory != own {
        return Ok(Err(format!(
            "request refused: it names the factory {}, and a run requests only on its own, {}",
            line.factory.display(),
            own.display()
        )));
    }
    let request = &line.request;
    let refused = |why: String| Ok(Err(format!("request refused: {why}")));
    if let Some(missing) = crate::relate::missing(db, request.relates())? {
        return refused(missing);
    }
    if let Some(held) = crate::subjects::held_elsewhere(db, &request.about(factory))? {
        return refused(held);
    }
    let worker = match worker_of(db, factory, task, abbot, project, "request")? {
        Ok(worker) => worker,
        Err(refused) => return Ok(Err(refused)),
    };
    let runner = crate::runners::me(db)?;
    let worker = worker.as_ref();
    match request::prepare_request(factory, request, task, runner.as_deref(), worker) {
        Ok(prepared) => Ok(Ok(prepared)),
        Err(why) => refused(why.to_string()),
    }
}

/// The reply `add` gives once `published` says what publishing did, taking in passes of the log
/// until `until`.
fn reply_to(
    db: &mut Connection,
    published: Result<Published, Refused>,
    trace: &Trace,
    counter: Option<&embed::Counter>,
    until: Instant,
) -> Result<Result<String, String>, Error> {
    let (key, error, failed, held) = match published {
        Ok(published) => (published.key, None, published.failed, published.held),
        Err(Refused::Invalid(refused)) => return Ok(Err(refused)),
        Err(Refused::Repeated(key)) => {
            let error = Refused::Repeated(key.clone()).to_string();
            (key, Some(error), None, None)
        }
    };
    let log = log::open(trace.factory.log())?;
    let consumer = runners::consumer(trace.runner.as_deref());
    // A request the log took but did not hand back yet: the loop takes it in later.
    match take_in_request(&*log, &consumer, db, trace, counter, &key, until) {
        Err(error) if !log::unreachable(&*error) => return Err(error),
        _ => {}
    }
    let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Deferred)?;
    let id = state::owner(&tx, std::slice::from_ref(&key))?.map(|task| task.id);
    drop(tx);
    let mut reply = serde_json::json!({ "key": key, "id": id });
    if let Some(failed) = failed {
        reply["warning"] = serde_json::json!(failed);
    }
    if let Some(held) = held {
        reply["held"] = serde_json::json!(held);
    }
    match error {
        Some(error) => reply["error"] = serde_json::json!(error),
        None => reply["outcome"] = serde_json::json!(added(db, &key)?),
    }
    Ok(Ok(reply.to_string()))
}

/// How long `add` takes in passes of the log before it answers without the request's task.
const ADD_WAITS: Duration = Duration::from_secs(5);

/// Takes in passes of the log until one handled the request for `key`, one read the log to its
/// end, or `until` passed. One pass stops after `DRAIN` messages or `DRAIN_FOR`, which a busy
/// machine spends on the messages ahead of the request.
pub(super) fn take_in_request(
    bus: &dyn Log,
    consumer: &str,
    db: &mut Connection,
    trace: &Trace,
    counter: Option<&embed::Counter>,
    key: &str,
    until: Instant,
) -> Result<(), Error> {
    while Instant::now() < until
        && !take_in(bus, consumer, db, trace, counter)?
        && added(db, key)?.is_none()
    {}
    Ok(())
}

/// Takes in one pass of the log, and publishes what is queued only when the pass read it to its end,
/// since the rest of the log may overrule it. Returns whether it read the log to its end.
pub(super) fn take_in(
    bus: &dyn Log,
    consumer: &str,
    db: &mut Connection,
    trace: &Trace,
    counter: Option<&embed::Counter>,
) -> Result<bool, Error> {
    let ended = drain_some(bus, consumer, db, trace, counter, false, &mut |_| Ok(()))?;
    if ended {
        runners::flush(db, bus)?;
    }
    Ok(ended)
}

/// What the newest request for `key` did: `created` its task, `said` its text to the task's agent,
/// or `kept` it for the task's next run. None while the log has not handed it back.
pub(super) fn added(db: &Connection, key: &str) -> rusqlite::Result<Option<String>> {
    db.query_row(
        "SELECT CASE WHEN outcome IN ('said', 'kept') THEN outcome
           WHEN (SELECT outcome FROM inbox WHERE type = 'factory.task.requested' AND subject = ?1
             ORDER BY seq DESC LIMIT 1) = 'created' THEN 'created' END
         FROM inbox WHERE type = ?2 AND subject = ?1 ORDER BY seq DESC LIMIT 1",
        rusqlite::params![key, priory_intake::request::REQUESTED],
        |row| row.get(0),
    )
    .optional()
    .map(Option::flatten)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unread_add_with_a_run_marker_is_refused() {
        let refused = unread(Some("PRIORY_SESSION is set"), "add").err().unwrap();

        assert_eq!(
            refused,
            "add refused: it comes from inside a run (PRIORY_SESSION is set), and the daemon cannot read which process sent it"
        );
    }

    #[test]
    fn an_unread_add_with_no_run_marker_is_a_person_whose_pre_script_screens_it() {
        assert!(matches!(unread(None, "add"), Ok(Adder::Unread)));
    }
}
