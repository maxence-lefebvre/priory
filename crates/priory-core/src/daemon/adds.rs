//! A socket line's `add`. The loop decides who sent it and checks it, then queues it. At most
//! `RUNNING` worker threads take the queued adds in turn, each running an add's `pre` script and
//! publishing it, then taking the next, so no tick waits on a script and the queue moves at the
//! speed of the scripts, not of the loop's passes. The loop replies once an add ended.

use super::*;
use priory_intake::request::{self, By, Prepared, Published, Refused};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError, mpsc};

/// How many adds run their `pre` script at once.
const RUNNING: usize = 4;

/// How long a stop waits for running adds before it ends their scripts, well inside the
/// socket's 20 s stop window.
const STOP_WAITS: Duration = Duration::from_secs(10);

/// The adds that wait their turn or run their `pre` script on a worker thread.
pub(super) struct Adds {
    /// The callers and the cancel of each add queued or running, by its number.
    adds: BTreeMap<u64, Pending>,
    next: u64,
    queue: Arc<Mutex<Queue>>,
    ended: Receiver<Ended>,
    ends: Sender<Ended>,
    stopping: bool,
}

impl Default for Adds {
    fn default() -> Self {
        let (ends, ended) = mpsc::channel();
        Adds {
            adds: BTreeMap::new(),
            next: 0,
            queue: Arc::default(),
            ended,
            ends,
            stopping: false,
        }
    }
}

/// Who waits for an add's reply: the line that sent it, and each line that sent its call id again.
struct Callers {
    call: Option<String>,
    applied: Vec<Sender<String>>,
}

/// An add queued or running, as the loop keeps it until its reply.
struct Pending {
    callers: Callers,
    cancel: Arc<script::Cancel>,
}

/// The adds that wait for a worker, oldest first, and how many workers run.
#[derive(Default)]
struct Queue {
    waiting: VecDeque<Queued>,
    workers: usize,
    stopping: bool,
}

/// An add that waits for a worker, which runs its `pre` script, then publishes, unless a stop
/// cancels it first.
struct Queued {
    number: u64,
    prepared: Prepared,
    cancel: Arc<script::Cancel>,
}

/// What publishing the add of a number did.
type Ended = (u64, Result<Published, Refused>);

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
            Ok(prepared) => self.queue(callers, prepared),
            Err(refused) => answer(db, &callers, Err(refused))?,
        }
        Ok(None)
    }

    /// Replies to each add that ended since the last call. The replies share one `ADD_WAITS` of
    /// passes of the log, so a tick spends at most that on them, and `between` runs before each
    /// message they take in, as in the tick's own drain.
    pub(super) fn finish(
        &mut self,
        db: &mut Connection,
        trace: &Trace,
        counter: Option<&embed::Counter>,
        between: &mut dyn FnMut(&mut Connection) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let ended: Vec<Ended> = self.ended.try_iter().collect();
        let until = Instant::now() + ADD_WAITS;
        for (number, published) in ended {
            self.reply(db, number, published, trace, counter, until, between)?;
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
        let waiting = {
            let mut queue = self.queue.lock().unwrap_or_else(PoisonError::into_inner);
            queue.stopping = true;
            std::mem::take(&mut queue.waiting)
        };
        for queued in waiting {
            if let Some(pending) = self.adds.remove(&queued.number) {
                unapplied(db, &pending.callers)?;
            }
        }
        let until = Instant::now() + STOP_WAITS;
        while !self.adds.is_empty() {
            let left = until.saturating_duration_since(Instant::now());
            let Ok((number, published)) = self.ended.recv_timeout(left) else {
                break;
            };
            let until = Instant::now() + ADD_WAITS;
            self.reply(
                db,
                number,
                published,
                trace,
                counter,
                until,
                &mut |_| Ok(()),
            )?;
        }
        for pending in self.adds.values() {
            pending.cancel.cancel();
        }
        // Each worker sends what it took, so every add left ends once its script is ended.
        while !self.adds.is_empty() {
            let (number, published) = self.ended.recv().expect("the loop keeps a sender");
            let now = Instant::now();
            self.reply(db, number, published, trace, counter, now, &mut |_| Ok(()))?;
        }
        Ok(())
    }

    /// The callers of the queued or running add with the call id `call`.
    fn callers(&mut self, call: &str) -> Option<&mut Callers> {
        self.adds
            .values_mut()
            .map(|pending| &mut pending.callers)
            .find(|callers| callers.call.as_deref() == Some(call))
    }

    /// Queues `prepared` for a worker, and starts one while fewer than `RUNNING` run.
    fn queue(&mut self, callers: Callers, prepared: Prepared) {
        let number = self.next;
        self.next += 1;
        let cancel = Arc::new(script::Cancel::default());
        self.adds.insert(
            number,
            Pending {
                callers,
                cancel: Arc::clone(&cancel),
            },
        );
        let mut queue = self.queue.lock().unwrap_or_else(PoisonError::into_inner);
        queue.waiting.push_back(Queued {
            number,
            prepared,
            cancel,
        });
        if queue.workers < RUNNING {
            queue.workers += 1;
            let (queue, ends) = (Arc::clone(&self.queue), self.ends.clone());
            std::thread::spawn(move || work(&queue, &ends));
        }
    }

    /// Replies to the callers of the add `number` once `published` says what its worker did,
    /// taking in passes of the log until `until`, with `between` before each message.
    #[allow(clippy::too_many_arguments)]
    fn reply(
        &mut self,
        db: &mut Connection,
        number: u64,
        published: Result<Published, Refused>,
        trace: &Trace,
        counter: Option<&embed::Counter>,
        until: Instant,
        between: &mut dyn FnMut(&mut Connection) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let Some(pending) = self.adds.remove(&number) else {
            return Ok(());
        };
        if pending.cancel.cancelled() {
            return unapplied(db, &pending.callers);
        }
        let reply = reply_to(db, published, trace, counter, until, between)?;
        answer(db, &pending.callers, reply)
    }
}

/// A worker: takes the oldest queued add, runs its `pre` script and publishes it, sends what that
/// did on `ends`, and takes the next, until the queue is empty or a stop began.
fn work(queue: &Mutex<Queue>, ends: &Sender<Ended>) {
    loop {
        let next = {
            let mut queue = queue.lock().unwrap_or_else(PoisonError::into_inner);
            let next = match queue.stopping {
                true => None,
                false => queue.waiting.pop_front(),
            };
            if next.is_none() {
                queue.workers -= 1;
            }
            next
        };
        let Some(Queued {
            number,
            prepared,
            cancel,
        }) = next
        else {
            return;
        };
        let publish = std::panic::AssertUnwindSafe(|| prepared.publish(&cancel));
        let published = std::panic::catch_unwind(publish).unwrap_or_else(|_| {
            Err(Refused::Invalid(
                "the thread that ran its `pre` script panicked".to_owned(),
            ))
        });
        let _ = ends.send((number, published));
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
            let until = Instant::now() + ADD_WAITS;
            reply_to(db, published, trace, counter, until, &mut |_| Ok(()))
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
    let resolved = match &add.approved_named {
        Some(named) => match crate::plan::carried::resolve(db, named) {
            Ok(approved) => Some(request::Add {
                approved_by: Some(approved),
                ..add.clone()
            }),
            Err(refused) => return Ok(Err(format!("add refused: {refused}"))),
        },
        None => None,
    };
    let add = resolved.as_ref().unwrap_or(add);
    if let (Adder::Run { task, .. }, Some(approved)) = (&adder, &add.approved_by)
        && let Some(refused) = foreign_approval(db, *task, approved, "add")?
    {
        return Ok(Err(refused));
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
    if let Some(approved) = request.approved_by()
        && let Some(foreign) = foreign_approval(db, task, approved, "request")?
    {
        return Ok(Err(foreign));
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

/// Why a run of task `task` may not name `approved`: a run names only an ask of its own task, so it
/// never carries a person's approval of other work into the task it requests.
fn foreign_approval(
    db: &Connection,
    task: i64,
    approved: &request::ApprovedBy,
    verb: &str,
) -> Result<Option<String>, Error> {
    let me = crate::runners::me(db)?;
    let own = approved.runner.is_none() || approved.runner == me;
    let asked: Option<i64> = match own {
        true => db
            .query_row(
                "SELECT task FROM asks WHERE id = ?1",
                [approved.ask],
                |row| row.get(0),
            )
            .optional()?
            .flatten(),
        false => None,
    };
    Ok((asked != Some(task)).then(|| {
        format!(
            "{verb} refused: a run names only an ask of its own task in approvedBy, and ask {} is not task {task}'s",
            approved.named()
        )
    }))
}

/// The reply `add` gives once `published` says what publishing did, taking in passes of the log
/// until `until`, with `between` before each message.
fn reply_to(
    db: &mut Connection,
    published: Result<Published, Refused>,
    trace: &Trace,
    counter: Option<&embed::Counter>,
    until: Instant,
    between: &mut dyn FnMut(&mut Connection) -> Result<(), Error>,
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
    match take_in_request(&*log, &consumer, db, trace, counter, &key, until, between) {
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
/// machine spends on the messages ahead of the request. `between` runs before each message.
#[allow(clippy::too_many_arguments)]
pub(super) fn take_in_request(
    bus: &dyn Log,
    consumer: &str,
    db: &mut Connection,
    trace: &Trace,
    counter: Option<&embed::Counter>,
    key: &str,
    until: Instant,
    between: &mut dyn FnMut(&mut Connection) -> Result<(), Error>,
) -> Result<(), Error> {
    while Instant::now() < until
        && !take_in(bus, consumer, db, trace, counter, between)?
        && added(db, key)?.is_none()
    {}
    Ok(())
}

/// Takes in one pass of the log, and publishes what is queued only when the pass read it to its end,
/// since the rest of the log may overrule it. Returns whether it read the log to its end.
/// `between` runs before each message.
pub(super) fn take_in(
    bus: &dyn Log,
    consumer: &str,
    db: &mut Connection,
    trace: &Trace,
    counter: Option<&embed::Counter>,
    between: &mut dyn FnMut(&mut Connection) -> Result<(), Error>,
) -> Result<bool, Error> {
    let ended = drain_some(bus, consumer, db, trace, counter, false, between)?;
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
