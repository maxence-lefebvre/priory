use super::*;

/// The reads of wait conditions' current states that run on threads of their own, so a slow
/// Linear or GitHub read never holds the daemon's loop or a lock on the state file.
#[derive(Default)]
pub(super) struct Reads {
    started: std::collections::HashMap<(Reader, i64), Instant>,
    /// The waits whose last read failed.
    failed: std::collections::HashSet<i64>,
    /// Each wait's age in seconds when its last read started.
    read_at: std::collections::HashMap<i64, i64>,
    /// The reads that have not finished.
    running: std::collections::HashSet<(Reader, i64)>,
    /// When the last sweep for stale pull request waits ran.
    swept: Option<Instant>,
    done: Vec<std::thread::JoinHandle<(Reader, i64, Option<Read>)>>,
    /// The reads of pull request heads before a red head is told, by pull request, head and check.
    heads: Vec<std::thread::JoinHandle<(HeadRead, Result<crate::head_reads::Head, String>)>>,
    /// The head reads that have not finished.
    heads_running: std::collections::HashSet<HeadRead>,
}

/// A pull request, its red head and the inbox entry of the red check, whose head a read checks.
type HeadRead = (String, String, i64);

/// How long a read of a pull request's head may take before the red head is told as before.
const HEAD_READ_WITHIN: Duration = Duration::from_secs(30);

/// How often the daemon reads the state of a hold's unmet Linear issue again, as the intake polls.
const HOLD_READ_EVERY: Duration = Duration::from_secs(60);

/// How long after a failed read the daemon reads a wait's state again.
const WAIT_READ_AGAIN: Duration = Duration::from_secs(30);

/// Whose condition a read is for: an agent's wait, the daemon's checks gate, or a hold.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Reader {
    Wait,
    Gate,
    Hold,
}

/// A wait condition's current state, or why it could not be read.
type Read = Result<String, String>;

/// Starts a read for each open agent wait the daemon has not read yet, for each pull request wait
/// or checks gate gone stale since its last read (see `rereads`), and for each unmet issue
/// condition of a hold once a minute, since the Linear stream misses a close before its position.
/// Fires the waits and meets the conditions whose finished read shows they already hold, and
/// records the close of a gate's pull request that the intake lost.
pub(super) fn read_states(
    db: &mut Connection,
    reads: &mut Reads,
    trace: &Trace,
) -> Result<(), Error> {
    let holds = hold::readable(db)?.into_iter();
    let readable = tools::readable(db)?
        .into_iter()
        .map(|(wait, kind, resource, age, gate)| {
            let reader = if gate { Reader::Gate } else { Reader::Wait };
            (reader, wait, kind, resource, age)
        })
        .chain(
            holds.map(|(id, resource)| (Reader::Hold, id, "linear_state".to_owned(), resource, 0)),
        )
        .collect::<Vec<_>>();
    let open: std::collections::HashSet<(Reader, i64)> = readable
        .iter()
        .map(|(reader, id, ..)| (*reader, *id))
        .collect();
    reads.started.retain(|key, _| open.contains(key));
    let waits =
        |id: &i64| open.contains(&(Reader::Wait, *id)) || open.contains(&(Reader::Gate, *id));
    reads.failed.retain(waits);
    reads.read_at.retain(|id, _| waits(id));
    // The judge read the gate's events when it stored the gate, so its first read waits `AFTER`.
    for (_, id, ..) in readable
        .iter()
        .filter(|(reader, ..)| *reader == Reader::Gate)
    {
        reads.read_at.entry(*id).or_insert(0);
    }
    let stale = if reads
        .swept
        .is_none_or(|at| priory_runtime::clock::since(at) >= crate::rereads::EVERY)
    {
        reads.swept = Some(priory_runtime::clock::instant());
        let read = readable.iter().filter_map(|(reader, id, kind, _, age)| {
            let pull = ["pull_request", "checks", "review"].contains(&kind.as_str());
            let read_at = *reads.read_at.get(id)?;
            (*reader != Reader::Hold && pull).then(|| crate::rereads::Read {
                wait: *id,
                age: *age,
                read_at,
                running: reads.running.contains(&(*reader, *id)),
            })
        });
        crate::rereads::due(&read.collect::<Vec<_>>())
    } else {
        Vec::new()
    };
    for (reader, id, kind, resource, age) in readable {
        let due = match reads.started.get(&(reader, id)) {
            None => reader != Reader::Gate || stale.contains(&id),
            Some(at) if reader == Reader::Hold => {
                priory_runtime::clock::since(*at) >= HOLD_READ_EVERY
            }
            Some(at) => {
                (reads.failed.contains(&id) && priory_runtime::clock::since(*at) >= WAIT_READ_AGAIN)
                    || stale.contains(&id)
            }
        };
        if !due {
            continue;
        }
        reads
            .started
            .insert((reader, id), priory_runtime::clock::instant());
        reads.running.insert((reader, id));
        if reader != Reader::Hold {
            reads.failed.remove(&id);
            reads.read_at.insert(id, age);
        }
        reads.done.push(priory_runtime::clock::spawn(move || {
            (reader, id, current_state(&kind, &resource))
        }));
    }
    let (finished, running) = std::mem::take(&mut reads.done)
        .into_iter()
        .partition::<Vec<_>, _>(|read| read.is_finished());
    reads.done = running;
    for read in finished {
        let (reader, id, state) = read.join().expect("a state read does not panic");
        reads.running.remove(&(reader, id));
        match (reader, id, state) {
            (Reader::Wait, wait, Some(Ok(state))) => {
                reads.failed.remove(&wait);
                tools::read(db, wait, &state)?
            }
            (Reader::Gate, gate, Some(Ok(state))) => {
                reads.failed.remove(&gate);
                if let Some(close) = crate::rereads::close(db, gate, &state)? {
                    for tmux in state::handle(db, &close, trace, None)? {
                        runtime::kill(&tmux);
                    }
                }
            }
            (Reader::Hold, id, Some(Ok(state))) => hold::read(db, id, &state)?,
            (Reader::Wait | Reader::Gate, id, Some(Err(error))) => {
                reads.failed.insert(id);
                eprintln!("priory daemon: cannot read the current state of wait {id}: {error}")
            }
            (Reader::Hold, id, Some(Err(error))) => eprintln!(
                "priory daemon: cannot read the current state of hold condition {id}: {error}"
            ),
            (_, _, None) => {}
        }
    }
    Ok(())
}

/// Starts a read of the head of each pull request whose red head waits to be told, and records
/// each finished one, which tells the red head only when it is still the head.
pub(super) fn read_heads(
    db: &mut Connection,
    reads: &mut Reads,
    trace: &Trace,
) -> Result<(), Error> {
    for read in crate::head_reads::due(db)? {
        if !reads.heads_running.insert(read.clone()) {
            continue;
        }
        let runs = crate::head_reads::lists_runs(db, &read.0, &read.1)?;
        reads.heads.push(priory_runtime::clock::spawn(move || {
            let head = pull_request_head(&read.0, runs.then_some(&read.1));
            (read, head)
        }));
    }
    let (finished, running) = std::mem::take(&mut reads.heads)
        .into_iter()
        .partition::<Vec<_>, _>(|read| read.is_finished());
    reads.heads = running;
    for read in finished {
        let ((resource, head, seq), found) = read.join().expect("a head read does not panic");
        reads
            .heads_running
            .remove(&(resource.clone(), head.clone(), seq));
        if let Err(error) = &found {
            eprintln!("priory daemon: cannot read the head of {resource}: {error}");
        }
        for tmux in crate::head_reads::found(db, trace, (&resource, &head, seq), found)? {
            runtime::kill(&tmux);
        }
    }
    Ok(())
}

/// The head commit of the pull request `resource` on GitHub, and its checks still running. With
/// `runs`, the red head, it lists the workflow runs not completed there too, when it is the head.
fn pull_request_head(
    resource: &str,
    runs: Option<&String>,
) -> Result<crate::head_reads::Head, String> {
    let (repo, number) = resource
        .strip_prefix("github:")
        .and_then(|resource| resource.rsplit_once('#'))
        .and_then(|(repo, number)| Some((repo, number.parse().ok()?)))
        .ok_or_else(|| format!("{resource} is no GitHub pull request"))?;
    let (sha, running, names) = runtime::pull_request_head(repo, number, HEAD_READ_WITHIN)?;
    // A refused list, as for a token that may not read Actions, leaves the read as before.
    let workflows =
        runs.filter(|red| **red == sha).and_then(|_| {
            match runtime::running_workflows(repo, &sha, HEAD_READ_WITHIN) {
                Ok(workflows) => Some(workflows),
                Err(error) => {
                    eprintln!(
                        "priory daemon: cannot list the workflow runs of {resource}: {error}"
                    );
                    None
                }
            }
        });
    Ok(crate::head_reads::Head {
        sha,
        running,
        names,
        workflows,
    })
}

/// The current state of a wait's resource outside Priory: a Linear issue's state, when the daemon
/// has a Linear key, or a pull request's state on GitHub.
fn current_state(kind: &str, resource: &str) -> Option<Read> {
    match kind {
        "linear_state" => priory_intake::intake::linear_state(resource.strip_prefix("linear:")?),
        _ => {
            let (repo, number) = resource.strip_prefix("github:")?.rsplit_once('#')?;
            Some(runtime::pull_request_state(repo, number.parse().ok()?))
        }
    }
}

/// Applies each line the spools of `home` hold, then forgets the call ids no line can still carry.
pub(super) fn replay_spools(
    db: &mut Connection,
    home: &Path,
    mut apply: impl FnMut(&mut Connection, &str) -> Result<(), Error>,
) -> Result<(), Error> {
    let started = calls::now(db)?;
    runtime::replay(home, |line| {
        apply(db, line).map_err(|error| error.to_string())
    })?;
    calls::forget(db, &started)?;
    Ok(())
}

/// Applies one line and returns its reply, with a tmux session to kill. A signal's reply is `ok`;
/// a call's or an answer's is the JSON of its `Result`. A line that is none of them is reported
/// and dropped.
pub(super) fn take(
    db: &mut Connection,
    line: &str,
    peer: Peer,
    trace: &Trace,
    counter: Option<&embed::Counter>,
    kit: crate::kit::Current<'_>,
) -> Result<(String, Option<String>), Error> {
    let (call, line) = calls::parts(line);
    // Before its call id is stored, so a refused call writes nothing.
    if let Ok(Input::Outside(outside)) = serde_json::from_str(&line)
        && let Some(refused) = crate::outside::refused(&outside.outside, || peer::refusal(peer))
    {
        let reply = serde_json::to_string(&Err::<String, _>(refused));
        return Ok((reply.expect("a result serializes"), None));
    }
    let run = match checked(&line, peer) {
        Ok(run) => run,
        Err(refused) => return Ok((refused, None)),
    };
    // A task's poll is a read that comes every 10 seconds for as long as an ask waits: it stores
    // no call id, and the one write it may make, a collection, is safe to repeat.
    if let Ok(Input::Outside(outside)) = serde_json::from_str(&line)
        && OutsideTool::parse(&outside.outside.tool) == Some(OutsideTool::TaskGet)
    {
        let home = runtime::home();
        let reply = crate::outside::apply(
            db,
            &outside.outside,
            OutsideTool::TaskGet,
            trace.factory,
            &home,
        )?;
        let reply = serde_json::to_string(&reply).expect("a result serializes");
        return Ok((reply, None));
    }
    // A memory poll comes every few seconds while a build waits: it stores no call id either, and
    // its one write, the end of a grant that gave up, is safe to repeat.
    if let Ok(Input::Gate(Gate::Poll { .. })) = serde_json::from_str(&line) {
        return take_line(db, &line, peer, run.as_deref(), trace, counter, kit);
    }
    // A hook tells no one its signal was lost, so the signal commits with its call id.
    if let (Some(call), Ok(Input::Signal(signal))) = (&call, serde_json::from_str(&line)) {
        return replied_once(db, call, |db| {
            let kill = state::signal(db, &signal, Some(call), trace, &watched)?;
            Ok(("ok".to_owned(), kill))
        });
    }
    once(db, call.as_deref(), |db| {
        take_line(db, &line, peer, run.as_deref(), trace, counter, kit)
    })
}

/// Runs `apply` once for the call id `call`: a call taken before gets the reply it had, and no kill.
pub(super) fn once(
    db: &mut Connection,
    call: Option<&str>,
    apply: impl FnOnce(&mut Connection) -> Result<(String, Option<String>), Error>,
) -> Result<(String, Option<String>), Error> {
    let Some(call) = call else {
        return apply(db);
    };
    replied_once(db, call, |db| {
        calls::take(db, call)?;
        apply(db)
    })
}

/// Runs `take_and_apply`, which takes the call id `call`, unless a daemon took it before: that call
/// gets the reply it had, and no kill.
fn replied_once(
    db: &mut Connection,
    call: &str,
    take_and_apply: impl FnOnce(&mut Connection) -> Result<(String, Option<String>), Error>,
) -> Result<(String, Option<String>), Error> {
    if let Some(reply) = calls::stored(db, call)? {
        let unanswered = || serde_json::to_string(&Err::<String, _>(calls::UNANSWERED));
        return Ok((reply.map_or_else(unanswered, Ok)?, None));
    }
    let (reply, kill) = take_and_apply(db)?;
    // The apply committed, so a reply that cannot be stored must not lose the run's kill too.
    if let Err(error) = calls::answered(db, call, &reply) {
        eprintln!("priory daemon: the reply to call {call} is not stored: {error}");
    }
    Ok((reply, kill))
}

/// Applies one line from `peer`, which carries no call id. `run` is the session `checked` read for a
/// comment.
fn take_line(
    db: &mut Connection,
    line: &str,
    peer: Peer,
    run: Option<&str>,
    trace: &Trace,
    counter: Option<&embed::Counter>,
    kit: crate::kit::Current<'_>,
) -> Result<(String, Option<String>), Error> {
    let replied = |result: Result<String, String>| {
        serde_json::to_string(&result).expect("a result serializes")
    };
    let person = |db: &mut Connection, person: Person| {
        let (reply, kill) = person.apply(db, trace, run)?;
        Ok((replied(reply), kill))
    };
    match serde_json::from_str::<Input>(line) {
        Ok(Input::Version(line)) => Ok((replied(version(&line)), None)),
        Ok(Input::Guard(line)) => {
            Ok((replied(crate::guard::decide(db, &line.guard, trace)?), None))
        }
        Ok(Input::Private(_)) => {
            let private = trace.factory.private().cloned().unwrap_or_default();
            let rules = serde_json::to_string(&private).expect("the rules serialize");
            Ok((replied(Ok(rules)), None))
        }
        Ok(Input::Evidence(line)) => Ok((
            replied(crate::evidence::add(
                db,
                &line.evidence,
                trace.factory,
                &runtime::home(),
                &|worktree, branch| runtime::kept_head(&runtime::home(), worktree, branch),
                &runtime::checked_out,
            )?),
            None,
        )),
        Ok(Input::Connector(line)) => {
            crate::todo::connector_used(db, &line.connector_used)?;
            Ok((replied(Ok(String::new())), None))
        }
        Ok(Input::SandboxRefused(line)) => Ok((
            replied(crate::sandbox_net::record(
                db,
                &line.sandbox_refused,
                trace,
            )?),
            None,
        )),
        Ok(Input::Usage(line)) => {
            let home = runtime::home();
            let kept =
                crate::plan_usage::readings::sent(db, &home, &line, priory_runtime::clock::wall())?;
            Ok((replied(kept.map(|()| String::new())), None))
        }
        Ok(Input::Scoped(line)) => Ok((replied(crate::scoped::sent(db, &line.scoped)?), None)),
        Ok(Input::News(line)) => Ok((replied(crate::news::asked(db, &line.news)?), None)),
        Ok(Input::Says(line)) => Ok((replied(crate::heard::asked(db, &line.says)?), None)),
        Ok(Input::Gauge(line)) => {
            Ok((replied(crate::gauge::warned(db, &line.gauge, trace)?), None))
        }
        Ok(Input::Budget(line)) => Ok((replied(crate::notice::taken(db, &line.budget)?), None)),
        Ok(Input::Todo(line)) => person(db, Person::Todo(line)),
        Ok(Input::Subscribe(line)) => person(db, Person::Subscribe(line)),
        Ok(Input::Unsubscribe(line)) => person(db, Person::Unsubscribe(line)),
        Ok(Input::Label(line)) => person(db, Person::Label(line)),
        Ok(Input::BatchEdit(line)) => person(db, Person::BatchEdit(line)),
        Ok(Input::Move(line)) => person(db, Person::Move(line)),
        Ok(Input::Guide(line)) => person(db, Person::Guide(line)),
        Ok(Input::Preview(line)) => person(db, Person::Preview(line)),
        Ok(Input::Keyboard(line)) => Ok((
            replied(crate::keyboard::take(db, &line.keyboard, trace)?),
            None,
        )),
        Ok(Input::KeyboardReturn(line)) => Ok((
            replied(crate::keyboard::give_back(
                db,
                &line.keyboard_return,
                trace,
            )?),
            None,
        )),
        Ok(Input::Keys(line)) => Ok((replied(crate::keyboard::keys(db, &line.keys, trace)?), None)),
        Ok(Input::Attach(line)) => Ok((
            replied(crate::keyboard::attach_issued(
                db,
                &line.attach_issued,
                trace,
            )?),
            None,
        )),
        Ok(Input::Deliver(line)) => Ok((replied(deliver::act(db, &line)?), None)),
        Ok(Input::Add(line)) => {
            let added = match adder(db, peer, line.run.as_deref(), "add")? {
                Ok(adder) => add(db, &Asked::Add(line.add), adder, trace, counter)?,
                Err(refused) => Err(refused),
            };
            Ok((replied(added), None))
        }
        Ok(Input::Request(line)) => {
            let added = match adder(db, peer, Some(&line.run), "request")? {
                Ok(adder) => add(db, &Asked::Request(line), adder, trace, counter)?,
                Err(refused) => Err(refused),
            };
            Ok((replied(added), None))
        }
        Ok(Input::Outside(line)) => {
            let call = &line.outside;
            let reply = match OutsideTool::parse(&call.tool) {
                Some(OutsideTool::Add) => match crate::outside::request(call) {
                    Ok(request) => match adder(db, peer, None, "add")? {
                        Ok(adder) => add(db, &Asked::Add(request), adder, trace, counter)?,
                        Err(refused) => Err(refused),
                    },
                    Err(refused) => Err(refused),
                },
                Some(OutsideTool::Answer | OutsideTool::Dismiss) => {
                    crate::outside::decide(db, call, trace, &|worktree, branch| {
                        runtime::kept_head(&runtime::home(), worktree, branch)
                    })?
                }
                Some(tool) => {
                    crate::outside::apply(db, call, tool, trace.factory, &runtime::home())?
                }
                None => Err(format!("unknown tool {}", call.tool)),
            };
            Ok((replied(reply), None))
        }
        Ok(Input::Signal(signal)) => Ok((
            "ok".to_owned(),
            state::signal(db, &signal, None, trace, &watched)?,
        )),
        Ok(Input::Call(call))
            if let Some(refused) =
                crate::consult::unserved(db, &call.session, &call.tool, trace.factory)? =>
        {
            Ok((replied(Err(refused)), None))
        }
        Ok(Input::Call(call)) if call.tool == "report" => Ok((
            replied(sections::tool(
                db,
                &call.session,
                &call.arguments,
                &crate::evidence::secrets(trace.factory),
                trace.factory,
            )),
            None,
        )),
        Ok(Input::Call(call)) if call.tool == "message" => Ok((
            replied(crate::talk::message(
                db,
                &call.session,
                &call.arguments,
                trace.factory,
            )?),
            None,
        )),
        Ok(Input::Call(call)) if call.tool == "relate" => Ok((
            replied(crate::relate::tool(db, &call.session, &call.arguments)),
            None,
        )),
        Ok(Input::Call(call)) if call.tool == "tldr" => Ok((
            replied(search::tldr(db, &call.session, &call.arguments, counter)),
            None,
        )),
        Ok(Input::Call(call)) if call.tool == "notify" => Ok((
            replied(crate::notes::tool(
                db,
                &call,
                trace.runner.as_deref(),
                crate::stall::clock(),
            )?),
            None,
        )),
        Ok(Input::Call(call)) if call.tool == "runbook" => Ok((
            replied(crate::runbook::tool::tool(db, &call, trace.factory)?),
            None,
        )),
        Ok(Input::Call(call)) if call.tool == "queue_move" => Ok((
            replied(crate::jam::tools::queue_move(
                db,
                &call,
                peer,
                trace.runner.as_deref(),
                crate::stall::clock(),
            )?),
            None,
        )),
        Ok(Input::Call(call)) if call.tool == "ask_release" => Ok((
            replied(crate::jam::tools::ask_release(
                db,
                &call,
                peer,
                trace.factory,
                trace.runner.as_deref(),
                crate::stall::clock(),
            )?),
            None,
        )),
        Ok(Input::Call(call)) if call.tool == "progress" => {
            Ok((replied(progress::tool(db, &call, trace)?), None))
        }
        Ok(Input::Call(call)) if matches!(call.tool.as_str(), "remember" | "forget") => Ok((
            replied(crate::memories::write(db, &call, trace, kit)?),
            None,
        )),
        Ok(Input::Call(call))
            if matches!(
                call.tool.as_str(),
                "journal_append" | "journal_put" | "note"
            ) =>
        {
            Ok((replied(crate::journals::write(db, &call, trace)?), None))
        }
        Ok(Input::Call(call)) if matches!(call.tool.as_str(), "journal_read" | "journal_get") => {
            Ok((
                replied(crate::journals::read(db, &call, trace.factory)?),
                None,
            ))
        }
        Ok(Input::Call(call)) if call.tool == "memory" => Ok((
            replied(crate::memories::recall(db, &call, trace.factory, kit)?),
            None,
        )),
        Ok(Input::Call(call)) if call.tool == "check_later" => {
            Ok((replied(crate::later::tool(db, &call, trace.factory)?), None))
        }
        Ok(Input::Call(call)) if call.tool == "finding" => Ok((
            replied(crate::findings::tool(db, &call, trace.factory)?),
            None,
        )),
        Ok(Input::Call(call)) if matches!(call.tool.as_str(), "subscribe" | "unsubscribe") => {
            Ok((replied(subscribe::tool(db, &call)?), None))
        }
        Ok(Input::Call(call)) => {
            let (reply, kill) = tools::call(db, &call, trace, kit, &|worktree, branch| {
                runtime::kept_head(&runtime::home(), worktree, branch)
            })?;
            Ok((replied(reply), kill))
        }
        Ok(Input::Proof(line)) => Ok((
            replied(crate::proof::gate(
                db,
                &line,
                trace,
                &|worktree, branch| runtime::kept_head(&runtime::home(), worktree, branch),
            )?),
            None,
        )),
        Ok(Input::Answer(answer)) => person(db, Person::Answer(answer)),
        Ok(Input::HeldAnswer(held)) => person(db, Person::HeldAnswer(held)),
        Ok(Input::HeldAct(held)) => person(db, Person::HeldAct(held)),
        Ok(Input::WithdrawAct(line)) => person(db, Person::WithdrawAct(line)),
        Ok(Input::TakeBack(line)) => person(db, Person::TakeBack(line)),
        Ok(Input::Quiet(line)) => person(db, Person::Quiet(line)),
        Ok(Input::WithdrawAnswer(line)) => person(db, Person::WithdrawAnswer(line)),
        Ok(Input::Dismiss(dismiss)) => person(db, Person::Dismiss(dismiss)),
        Ok(Input::Act(act)) => person(db, Person::Act(act)),
        Ok(Input::Overturn(line)) => person(db, Person::Overturn(line)),
        Ok(Input::LaneAct(line)) => person(db, Person::LaneAct(line)),
        Ok(Input::Snooze(snooze)) => person(db, Person::Snooze(snooze)),
        Ok(Input::Ack(ack)) => person(db, Person::Ack(ack)),
        Ok(Input::Handover(handover)) => Ok((
            replied(crate::handover::handover(db, &handover, trace)?),
            None,
        )),
        Ok(Input::Choice(choice)) => person(db, Person::Choice(choice)),
        Ok(Input::Comment(comment)) => person(db, Person::Comment(comment)),
        Ok(Input::Comments(line)) => person(db, Person::Comments(line)),
        Ok(Input::PlanComment(line)) => person(db, Person::PlanComment(line)),
        Ok(Input::PlanUncomment(line)) => person(db, Person::PlanUncomment(line)),
        Ok(Input::Review(line)) => person(db, Person::Review(line)),
        Ok(Input::Progress(put)) => Ok((replied(progress::put(db, &put, trace)?), None)),
        Ok(Input::Push(line)) => person(db, Person::Push(line)),
        Ok(Input::Read(line)) => person(db, Person::Read(line)),
        Ok(Input::Seen(line)) => person(db, Person::Seen(line)),
        Ok(Input::AbbotOrder(line)) => person(db, Person::AbbotOrder(line)),
        Ok(Input::ReportRead(line)) => person(db, Person::ReportRead(line)),
        Ok(Input::AutopilotOff(_)) => person(db, Person::AutopilotOff),
        Ok(Input::Gate(gate)) => {
            let share = Share::of(trace.factory, trace.machine.as_deref());
            let limit = trace.factory.give_up_after(trace.machine.as_deref());
            // The sender still waits for this reply, so its process is there to read.
            let sender = memory::Sender::of(peer);
            let reply = memory::gate_now(db, &gate, &sender, trace.factory, &share, limit)?;
            memory::answer(db, trace.factory, &share)?;
            Ok((replied(reply), None))
        }
        Err(error) => {
            // Never the line: a keys line holds what a person typed, maybe a password.
            eprintln!(
                "priory daemon: dropped a line of {} bytes: {error}",
                line.len()
            );
            Ok((replied(Err(format!("unreadable line: {error}"))), None))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_support::workflow;
    use super::*;
    use std::fs;

    /// Random text, and envelopes whole, with fields of every type, an extra field, or cut short.
    fn sent_lines() -> impl proptest::strategy::Strategy<Value = String> {
        use proptest::prelude::*;
        use serde_json::{Value, json};
        let value = prop_oneof![
            "\\PC{0,20}".prop_map(Value::from),
            any::<i64>().prop_map(Value::from),
            Just(Value::Null),
            Just(json!({ "a": 1 })),
            Just(json!(["x"])),
        ];
        prop_oneof![
            "\\PC{0,80}",
            ("\\PC{1,12}", "\\PC{0,40}")
                .prop_map(|(call, line)| json!({ "call": call, "line": line }).to_string()),
            (value.clone(), value)
                .prop_map(|(call, line)| json!({ "call": call, "line": line }).to_string()),
            ("\\PC{1,12}", "\\PC{0,40}", "[a-z]{1,6}").prop_map(|(call, line, extra)| {
                let mut envelope = json!({ "call": call, "line": line });
                envelope[extra] = json!(1);
                envelope.to_string()
            }),
            ("\\PC{1,12}", "\\PC{0,40}", any::<proptest::sample::Index>()).prop_map(
                |(call, line, cut)| {
                    let text = json!({ "call": call, "line": line }).to_string();
                    let mut at = cut.index(text.len());
                    while !text.is_char_boundary(at) {
                        at -= 1;
                    }
                    text[..at].to_owned()
                }
            ),
        ]
    }

    #[test]
    fn a_line_sent_twice_applies_once_with_a_call_id_and_twice_without() {
        use proptest::prop_assert_eq;
        let db = std::cell::RefCell::new(state::memory());
        let mut runner = proptest::test_runner::TestRunner::default();
        runner
            .run(&sent_lines(), |text| {
                let mut db = db.borrow_mut();
                db.execute("DELETE FROM replies", []).unwrap();
                let (call, line) = calls::parts(&text);
                let mut applied = 0;
                let mut replies = Vec::new();
                for _ in 0..2 {
                    let (reply, _) = once(&mut db, call.as_deref(), |_| {
                        applied += 1;
                        Ok((format!("reply {applied}"), None))
                    })
                    .unwrap();
                    replies.push(reply);
                }
                let Some(call) = call else {
                    prop_assert_eq!(line, text);
                    prop_assert_eq!(applied, 2);
                    return Ok(());
                };
                let sent: serde_json::Value = serde_json::from_str(&text).unwrap();
                prop_assert_eq!(&sent["call"], &serde_json::Value::from(call));
                prop_assert_eq!(&sent["line"], &serde_json::Value::from(line));
                prop_assert_eq!(applied, 1);
                prop_assert_eq!(&replies[0], &replies[1]);
                Ok(())
            })
            .unwrap();
    }

    #[test]
    fn a_hook_line_sent_again_after_two_quick_restarts_applies_once() {
        let home =
            std::env::temp_dir().join(format!("priory-quick-restarts-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        fs::create_dir_all(&home).unwrap();
        let mut db = state::memory();
        let applied = std::cell::Cell::new(0);
        let apply = |db: &mut Connection, text: &str| {
            let (call, _) = calls::parts(text);
            once(db, call.as_deref(), |_| {
                applied.set(applied.get() + 1);
                Ok(("ok".to_owned(), None))
            })
            .map(|_| ())
        };
        let sent = r#"{"call":"hook-1","line":"{\"signal\":\"Stop\"}"}"#;
        // The daemon applies the hook's line, and the hook's reply is lost.
        apply(&mut db, sent).unwrap();

        replay_spools(&mut db, &home, apply).unwrap();
        replay_spools(&mut db, &home, apply).unwrap();
        // The client sends it again within its 30 seconds, and a slow hook spools it only now.
        apply(&mut db, sent).unwrap();
        fs::write(home.join("signals.spool"), format!("{sent}\n")).unwrap();
        replay_spools(&mut db, &home, apply).unwrap();

        assert_eq!(applied.get(), 1);
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn a_jailed_runs_spool_applies_only_its_own_runs_lines() {
        let home = std::env::temp_dir().join(format!("priory-run-spool-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        let spool = home.join("spools/s1");
        fs::create_dir_all(&spool).unwrap();
        let own = r#"{"event":"Stop","session":"s1"}"#;
        let relate = r#"{"tool":"relate","session":"s1","arguments":{"kind":"blocks","task":2}}"#;
        let lines = [
            own,
            relate,
            r#"{"tool":"progress","session":"s2","arguments":{"latestChange":"c"}}"#,
            r#"{"call":"c-1","line":"{\"event\":\"Stop\",\"session\":\"s2\"}"}"#,
            r#"{"act":"cancel","task":2}"#,
            r#"{"task":2,"progress":{"latestChange":"c"}}"#,
        ];
        fs::write(spool.join("signals.spool"), lines.join("\n") + "\n").unwrap();
        // The daemon's own spool takes any line, as before.
        let other = r#"{"event":"Stop","session":"s2"}"#;
        fs::write(home.join("signals.spool"), format!("{other}\n")).unwrap();
        runtime::check_run_lines(super::super::inputs::foreign);
        let mut db = state::memory();
        let mut applied = Vec::new();
        replay_spools(&mut db, &home, |_, line| {
            applied.push(line.to_owned());
            Ok(())
        })
        .unwrap();
        assert_eq!(applied, [other, own, relate]);
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn a_stop_a_killed_daemon_took_but_never_committed_applies_from_the_spool() {
        let dir = std::env::temp_dir().join(format!("priory-killed-stop-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("factory/workflows")).unwrap();
        fs::write(dir.join("factory/factory.toml"), "name = \"t\"\n").unwrap();
        fs::write(dir.join("factory/workflows/w.toml"), workflow(&["a"])).unwrap();
        let factory = priory_factory::rules::validated(&dir.join("factory")).unwrap();
        let trace = Trace {
            factory: &factory,
            revision: None,
            machine: None,
            runner: None,
            usage: |_, _| None,
        };
        let mut db = state::memory();
        db.execute_batch(
            "INSERT INTO tasks
               (key, workflow, step, state, band, lane, lane_derived, trigger, source, entered, branch)
             VALUES ('cli:a', 'w', 'a', 'running', 'now', 'cli', 0, 'cli', 'a',
               strftime('%Y-%m-%dT%H:%M:%fZ', 'now'), 'priory/1');
             INSERT INTO runs (task, step, agent, tmux, session, idle)
             VALUES (1, 'a', 'a', 'priory-1', 's', 0);
             CREATE TEMP TRIGGER killed BEFORE UPDATE OF signaled ON runs
             BEGIN SELECT RAISE(ABORT, 'killed'); END;",
        )
        .unwrap();
        let kit = crate::kit::Current::default();
        let sent = r#"{"call":"stop-1","line":"{\"event\":\"Stop\",\"session\":\"s\"}"}"#;
        // The daemon is killed before the signal commits, so the hook's reply is lost.
        assert!(take(&mut db, sent, Peer::Spool, &trace, None, kit).is_err());
        db.execute_batch("DROP TRIGGER killed").unwrap();

        fs::write(dir.join("signals.spool"), format!("{sent}\n")).unwrap();
        replay_spools(&mut db, &dir, |db, line| {
            take(db, line, Peer::Spool, &trace, None, kit).map(drop)
        })
        .unwrap();

        let idle: bool = db
            .query_row("SELECT idle FROM runs WHERE id = 1", [], |row| row.get(0))
            .unwrap();
        assert!(idle, "the spooled Stop was not applied");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn a_runs_release_of_another_runs_grant_changes_nothing() {
        let factory = priory_factory::factory::Factory::default();
        let trace = Trace {
            factory: &factory,
            revision: None,
            machine: None,
            runner: None,
            usage: |_, _| None,
        };
        let mut db = state::memory();
        db.execute_batch(
            "INSERT INTO grants (bytes, pid, started, command, state) VALUES (1, 1, 1, 'make', 'held');
             INSERT INTO grant_owners (grant_id, session) VALUES (1, 's1');",
        )
        .unwrap();
        let mut sender = crate::panes::pane("s2");
        let line = r#"{"memory":"release","grant":1}"#;

        let taken = peer::with_server(std::process::id(), || {
            take(
                &mut db,
                line,
                Peer::Process(sender.id()),
                &trace,
                None,
                Default::default(),
            )
        });
        sender.kill().unwrap();
        sender.wait().unwrap();

        let (reply, _) = taken.unwrap();
        assert_eq!(reply, r#"{"Err":"grant 1 belongs to another run"}"#);
        let left: i64 = db
            .query_row("SELECT count(*) FROM grants", [], |row| row.get(0))
            .unwrap();
        assert_eq!(left, 1);
    }
}
