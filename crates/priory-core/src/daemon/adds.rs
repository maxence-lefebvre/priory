//! A socket line's `add`. The loop decides who sent it and checks it, a thread of its own runs the
//! `pre` script and publishes, and the loop replies, so no tick waits on a script.

use super::*;
use priory_intake::request::{self, Prepared, Published, Refused};
use std::thread::JoinHandle;

/// The adds whose `pre` script runs on a thread of its own.
#[derive(Default)]
pub(super) struct Adds {
    running: Vec<Running>,
}

/// An add whose thread runs its `pre` script, then publishes.
struct Running {
    call: Option<String>,
    applied: Sender<String>,
    done: JoinHandle<Result<Published, Refused>>,
}

impl Adds {
    /// Starts `line` on a thread when it is an add, and gives back any other line. It also gives
    /// back an add that `take` refuses or answered before, so `take` replies to it.
    pub(super) fn start(
        &mut self,
        db: &mut Connection,
        line: Line,
        trace: &Trace,
    ) -> Result<Option<Line>, Error> {
        let (call, text) = calls::parts(&line.text);
        let Some((add, marker)) = add_of(&text, line.peer) else {
            return Ok(Some(line));
        };
        if checked(&text, line.peer).is_err() {
            return Ok(Some(line));
        }
        if let Some(call) = &call {
            if calls::stored(db, call)?.is_some() {
                return Ok(Some(line));
            }
            calls::take(db, call)?;
        }
        let prepared = match adder(db, line.peer, marker.as_deref())? {
            Ok(adder) => prepared(db, &add, adder, trace.factory)?,
            Err(refused) => Err(refused),
        };
        match prepared {
            Ok(prepared) => self.running.push(Running {
                call,
                applied: line.applied,
                done: std::thread::spawn(move || prepared.publish()),
            }),
            Err(refused) => answer(db, call.as_deref(), &line.applied, Err(refused))?,
        }
        Ok(None)
    }

    /// Replies to each add whose thread ended, and with `wait`, to every add once its thread ends.
    pub(super) fn finish(
        &mut self,
        db: &mut Connection,
        trace: &Trace,
        counter: Option<&embed::Counter>,
        wait: bool,
    ) -> Result<(), Error> {
        let (ended, running) = std::mem::take(&mut self.running)
            .into_iter()
            .partition::<Vec<_>, _>(|add| wait || add.done.is_finished());
        self.running = running;
        for add in ended {
            let published = add.done.join().unwrap_or_else(|_| {
                Err(Refused::Invalid(
                    "the thread that ran its `pre` script panicked".to_owned(),
                ))
            });
            let reply = reply_to(db, published, trace, counter)?;
            answer(db, add.call.as_deref(), &add.applied, reply)?;
        }
        Ok(())
    }
}

/// Stores `reply` for the call id `call`, then sends it.
fn answer(
    db: &Connection,
    call: Option<&str>,
    applied: &Sender<String>,
    reply: Result<String, String>,
) -> Result<(), Error> {
    let reply = serde_json::to_string(&reply).expect("a result serializes");
    if let Some(call) = call {
        calls::answered(db, call, &reply)?;
    }
    let _ = applied.send(reply);
    Ok(())
}

/// The add that the socket line `text` from `peer` holds, with the run marker its CLI sent: an
/// `add` line, or a call of the outside `add` tool that `take` would not refuse.
fn add_of(text: &str, peer: Peer) -> Option<(request::Add, Option<String>)> {
    match serde_json::from_str::<Input>(text).ok()? {
        Input::Add(line) => Some((line.add, line.run)),
        Input::Outside(line)
            if OutsideTool::parse(&line.outside.tool) == Some(OutsideTool::Add)
                && crate::outside::refused(&line.outside, || peer::refusal(peer)).is_none() =>
        {
            crate::outside::request(&line.outside)
                .ok()
                .map(|add| (add, None))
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

/// Who sent an add line: a person, a person's process that the daemon cannot read, or a run of
/// task `task`, with the abbot whose label it carries.
pub(super) enum Adder {
    Person,
    Unread,
    Run { task: i64, abbot: Option<String> },
}

/// Who sent an add line from `peer`, read from its process, which the agent cannot change. `Err`
/// refuses a line from a run's process whose run the daemon cannot find, which is never a person's.
/// Off Linux, where the daemon cannot read the process, `unread` decides from the line's `marker`.
pub(super) fn adder(
    db: &Connection,
    peer: Peer,
    marker: Option<&str>,
) -> Result<Result<Adder, String>, Error> {
    if peer == Peer::Unread && !cfg!(target_os = "linux") {
        return Ok(unread(marker));
    }
    let Some(marker) = peer::refusal(peer) else {
        return Ok(Ok(Adder::Person));
    };
    let session = match peer::session_of(peer) {
        Ok(Some(session)) => session,
        Ok(None) => {
            return Ok(Err(format!(
                "add refused: it comes from inside a run ({marker}), and the daemon cannot tell which run"
            )));
        }
        Err(why) => return Ok(Err(format!("add refused: {why}"))),
    };
    let run = db
        .query_row(
            "SELECT runs.task, json_extract(tasks.labels, '$.abbot') FROM runs
             JOIN tasks ON tasks.id = runs.task
             WHERE runs.session = ?1 ORDER BY runs.id DESC LIMIT 1",
            [&session],
            |row| {
                Ok(Adder::Run {
                    task: row.get(0)?,
                    abbot: row.get(1)?,
                })
            },
        )
        .optional()?;
    Ok(run.ok_or_else(|| {
        format!("add refused: it comes from the pane of session {session}, which no run has")
    }))
}

/// Who sent an add line off Linux, from a process the daemon cannot read: a run when the line
/// carries the run marker its CLI found, refused since the daemon cannot tell which run, and
/// otherwise a person, whose add the `pre` script screens as `priory add` does.
fn unread(marker: Option<&str>) -> Result<Adder, String> {
    match marker {
        Some(marker) => Err(format!(
            "add refused: it comes from inside a run ({marker}), and the daemon cannot read which process sent it"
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
    add: &request::Add,
    adder: Adder,
    trace: &Trace,
    counter: Option<&embed::Counter>,
) -> Result<Result<String, String>, Error> {
    match prepared(db, add, adder, trace.factory)? {
        Ok(prepared) => reply_to(db, prepared.publish(), trace, counter),
        Err(refused) => Ok(Err(refused)),
    }
}

/// `add` checked for `adder`, ready for its `pre` script, or why it is refused.
fn prepared(
    db: &Connection,
    add: &request::Add,
    adder: Adder,
    factory: &Factory,
) -> Result<Result<Prepared, String>, Error> {
    if let Some(missing) = crate::relate::missing(db, &add.relates)? {
        return Ok(Err(missing));
    }
    let prepared = match adder {
        Adder::Person => request::prepare(factory, add, false, None),
        Adder::Unread | Adder::Run { abbot: None, .. } => {
            request::prepare(factory, add, true, None)
        }
        // The relation tells the wake's later alerts that this worker is still on it.
        Adder::Run {
            task,
            abbot: Some(abbot),
        } => {
            let mut worker = add.clone();
            worker.relates.push(request::Relation {
                kind: "relates".to_owned(),
                task,
            });
            request::prepare(factory, &worker, true, Some(&abbot))
        }
    };
    Ok(prepared.map_err(|refused| refused.to_string()))
}

/// The reply `add` gives once `published` says what publishing did.
fn reply_to(
    db: &mut Connection,
    published: Result<Published, Refused>,
    trace: &Trace,
    counter: Option<&embed::Counter>,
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
    match take_in_request(&*log, &consumer, db, trace, counter, &key) {
        Err(error) if !log::unreachable(&*error) => return Err(error),
        _ => {}
    }
    let tx = db.transaction()?;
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

/// Takes in passes of the log until one handled the request for `key` or read the log to its end.
/// One pass stops after `DRAIN` messages or `DRAIN_FOR`, which a busy machine spends on the
/// messages ahead of the request.
pub(super) fn take_in_request(
    bus: &dyn Log,
    consumer: &str,
    db: &mut Connection,
    trace: &Trace,
    counter: Option<&embed::Counter>,
    key: &str,
) -> Result<(), Error> {
    let until = Instant::now() + ADD_WAITS;
    while !take_in(bus, consumer, db, trace, counter)?
        && added(db, key)?.is_none()
        && Instant::now() < until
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
        let refused = unread(Some("PRIORY_SESSION is set")).err().unwrap();

        assert_eq!(
            refused,
            "add refused: it comes from inside a run (PRIORY_SESSION is set), and the daemon cannot read which process sent it"
        );
    }

    #[test]
    fn an_unread_add_with_no_run_marker_is_a_person_whose_pre_script_screens_it() {
        assert!(matches!(unread(None), Ok(Adder::Unread)));
    }
}
