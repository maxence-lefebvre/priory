use super::*;
use crate::sections::comments::published;

/// Applies a line from the socket and replies to its sender, and says when the next full pass may
/// start. A run its line ended is killed after the reply, so the hook that sent it is not killed
/// first. A line that failed before its reply goes back to the front of `unapplied`, for a pass
/// that met a locked state file to try again.
#[allow(clippy::too_many_arguments)]
pub(super) fn apply(
    db: &mut Connection,
    line: Line,
    trace: &Trace,
    counter: Option<&embed::Counter>,
    kit: crate::kit::Current<'_>,
    searching: &Sender<search::Asked>,
    adds: &mut Adds,
    unapplied: &mut VecDeque<Line>,
) -> Result<Pass, Error> {
    if wake::woken(&line) {
        return Ok(Pass::Woken);
    }
    // A search writes nothing, so it needs no call id.
    if let Ok(call) = serde_json::from_str::<Call>(&calls::inner(&line.text))
        && call.tool == "search"
    {
        let _ = searching.send((call, line.applied));
        return Ok(Pass::Paced);
    }
    let Some(line) = adds.start(db, line, trace, unapplied)? else {
        return Ok(Pass::Paced);
    };
    let input = serde_json::from_str::<Input>(&calls::parts(&line.text).1);
    // A person's write, and a turn's end, which may end its run or carry its result to the next step.
    let urgent = input.as_ref().is_ok_and(|input| match input {
        Input::Outside(line) => {
            OutsideTool::parse(&line.outside.tool).is_some_and(|tool| tool.person().is_some())
        }
        Input::Signal(signal) => signal.event == "Stop",
        input => input.line().sender() == lines::Sender::Person,
    });
    let waits = match input {
        Ok(Input::Gate(Gate::Poll {
            grant, wait: true, ..
        })) => Some(grant),
        _ => None,
    };
    let (reply, kill) = match take(db, &line.text, line.peer, trace, counter, kit) {
        Ok(taken) => taken,
        Err(error) => {
            unapplied.push_front(line);
            return Err(error);
        }
    };
    let reply_to = match waits {
        Some(grant) => memory::park(grant, &reply, line.applied),
        None => Some(line.applied),
    };
    if let Some(reply_to) = reply_to {
        let _ = reply_to.send(reply);
    }
    // A run's end kills its session, and frees its room for the next start.
    let pass = match urgent || kill.is_some() {
        true => Pass::Now,
        false => Pass::Paced,
    };
    kill.inspect(|tmux| runtime::kill(tmux));
    Ok(pass)
}

/// A person's answer, dismiss, desk action or other write from the desk or a CLI verb, which waits
/// for no tick. They share the path, so a cancel or a hold sent before an answer still applies first.
/// Each of the writes after `LaneAct` changes only the state file.
pub(super) enum Person {
    Answer(Called<Answer>),
    HeldAnswer(Called<tools::undo::HeldAnswer>),
    WithdrawAnswer(tools::undo::WithdrawLine),
    HeldAct(Called<crate::held_acts::HeldAct>),
    WithdrawAct(crate::held_acts::WithdrawLine),
    TakeBack(Called<crate::handover::TakeBack>),
    Quiet(crate::quiet::Line),
    Dismiss(Called<Dismiss>),
    Act(Act),
    Overturn(crate::overturn::Line),
    LaneAct(crate::bulk::LaneLine),
    AutopilotOff,
    Seen(state::SeenLine),
    AbbotOrder(crate::abbots::order::Line),
    ReportRead(sections::reads::Line),
    Read(crate::post::ReadLine),
    Snooze(Snooze),
    Ack(crate::ack::Ack),
    Choice(sections::Choice),
    Comment(sections::Comment),
    Comments(Called<sections::comments::Line>),
    PlanComment(Called<crate::plan::CommentLine>),
    PlanUncomment(Called<crate::plan::UncommentLine>),
    Review(Called<crate::reviews::Line>),
    Push(push::Line),
    Subscribe(subscribe::Line),
    Unsubscribe(subscribe::EndLine),
    Todo(crate::todo::Line),
    Label(crate::label::Line),
    BatchEdit(crate::batch::EditLine),
    Move(state::MoveLine),
    Guide(crate::guide::Line),
    Preview(crate::preview::Line),
}

impl Person {
    /// The person's write that `line` holds, if it holds one.
    fn of(line: &str) -> Option<Person> {
        match serde_json::from_str(line).ok()? {
            Input::Answer(answer) => Some(Person::Answer(answer)),
            Input::HeldAnswer(held) => Some(Person::HeldAnswer(held)),
            Input::WithdrawAnswer(line) => Some(Person::WithdrawAnswer(line)),
            Input::HeldAct(held) => Some(Person::HeldAct(held)),
            Input::WithdrawAct(line) => Some(Person::WithdrawAct(line)),
            Input::TakeBack(line) => Some(Person::TakeBack(line)),
            Input::Quiet(line) => Some(Person::Quiet(line)),
            Input::Dismiss(dismiss) => Some(Person::Dismiss(dismiss)),
            Input::Act(act) => Some(Person::Act(act)),
            Input::Overturn(line) => Some(Person::Overturn(line)),
            Input::LaneAct(line) => Some(Person::LaneAct(line)),
            Input::AutopilotOff(_) => Some(Person::AutopilotOff),
            Input::Seen(line) => Some(Person::Seen(line)),
            Input::AbbotOrder(line) => Some(Person::AbbotOrder(line)),
            Input::ReportRead(line) => Some(Person::ReportRead(line)),
            Input::Read(line) => Some(Person::Read(line)),
            Input::Snooze(snooze) => Some(Person::Snooze(snooze)),
            Input::Ack(ack) => Some(Person::Ack(ack)),
            Input::Choice(choice) => Some(Person::Choice(choice)),
            Input::Comment(comment) => Some(Person::Comment(comment)),
            Input::Comments(line) => Some(Person::Comments(line)),
            Input::PlanComment(line) => Some(Person::PlanComment(line)),
            Input::PlanUncomment(line) => Some(Person::PlanUncomment(line)),
            Input::Review(line) => Some(Person::Review(line)),
            Input::Push(line) => Some(Person::Push(line)),
            Input::Subscribe(line) => Some(Person::Subscribe(line)),
            Input::Unsubscribe(line) => Some(Person::Unsubscribe(line)),
            Input::Todo(line) => Some(Person::Todo(line)),
            Input::Label(line) => Some(Person::Label(line)),
            Input::BatchEdit(line) => Some(Person::BatchEdit(line)),
            Input::Move(line) => Some(Person::Move(line)),
            Input::Guide(line) => Some(Person::Guide(line)),
            Input::Preview(line) => Some(Person::Preview(line)),
            _ => None,
        }
    }

    /// The reply, and a tmux session to kill. `run` is the session of the run that sent it, which
    /// `checked` read from its process, and None for a person.
    pub(super) fn apply(
        self,
        db: &mut Connection,
        trace: &Trace,
        run: Option<&str>,
    ) -> Result<(Result<String, String>, Option<String>), Error> {
        let head =
            |worktree: &Path, branch: &str| runtime::kept_head(&runtime::home(), worktree, branch);
        Ok(match self {
            Person::Answer(answer) => (tools::answer(db, &answer, trace, &head)?, None),
            Person::HeldAnswer(held) => (tools::undo::hold(db, &held, trace, &head)?, None),
            Person::WithdrawAnswer(line) => (tools::undo::withdraw(db, &line)?, None),
            Person::HeldAct(held) => (crate::held_acts::hold(db, &held, trace)?, None),
            Person::WithdrawAct(line) => (crate::held_acts::withdraw(db, &line)?, None),
            Person::TakeBack(line) => (crate::handover::take_back(db, &line, trace)?, None),
            Person::Quiet(line) => {
                let quieted = intake::now().and_then(|now| {
                    crate::quiet::apply(db, &line, now).map_err(|error| error.to_string())
                });
                (quieted, None)
            }
            Person::Dismiss(dismiss) => (tools::dismiss(db, &dismiss, trace.factory)?, None),
            Person::Act(act) => tools::act(db, &act, trace)?,
            Person::Overturn(line) => crate::overturn::apply(db, &line, trace)?,
            Person::LaneAct(line) => (crate::bulk::apply(db, &line.lane_act, trace.factory)?, None),
            Person::AutopilotOff => (
                autopilot_off(db, trace.factory, trace.machine.as_deref()),
                None,
            ),
            Person::Seen(line) => (Ok(state::seen(db, &line.seen)?), None),
            Person::AbbotOrder(line) => {
                (Ok(crate::abbots::order::put(db, &line.abbot_order)?), None)
            }
            Person::ReportRead(line) => (sections::reads::put(db, &line.report_read)?, None),
            Person::Read(line) => (
                crate::notes::read(db, line.read, trace.runner.as_deref())?,
                None,
            ),
            Person::Snooze(snooze) => (snooze::snooze(db, &snooze, trace)?, None),
            Person::Ack(ack) => (crate::ack::ack(db, &ack, trace)?, None),
            Person::Choice(choice) => (sections::pick(db, &choice, trace)?, None),
            Person::Comment(comment) => {
                let done = sections::comment(db, &comment, run, trace.factory)?;
                (published(db, trace.factory, done)?, None)
            }
            Person::Comments(line) => {
                let done = sections::comments::send(db, &line, trace.factory)?;
                (published(db, trace.factory, done)?, None)
            }
            Person::PlanComment(line) => (crate::plan::comment(db, &line)?, None),
            Person::PlanUncomment(line) => (crate::plan::uncomment(db, &line)?, None),
            Person::Review(line) => (crate::reviews::apply(db, &line, trace, &head)?, None),
            Person::Push(line) => (push::change(db, &line)?, None),
            Person::Subscribe(line) => (subscribe::apply(db, &line.subscribe)?, None),
            Person::Unsubscribe(line) => {
                let end = &line.unsubscribe;
                (subscribe::unsubscribe(db, end.task, &end.resource)?, None)
            }
            Person::Todo(line) => (crate::todo::change(db, &line, trace.factory)?, None),
            Person::Label(line) => {
                let now = intake::now();
                let labeled =
                    now.and_then(|now| crate::label::apply(db, trace.factory, &line.label, now));
                (labeled, None)
            }
            Person::BatchEdit(line) => (crate::batch::apply(db, &line.batch_edit), None),
            Person::Move(line) => (state::move_line(db, line.r#move), None),
            Person::Guide(line) => (crate::guide::apply(db, &line)?, None),
            Person::Preview(line) => (
                crate::preview::apply(db, &line, trace.factory, trace.machine.as_deref())?,
                None,
            ),
        })
    }
}

/// The socket's lines: a person's are applied between two steps of a tick, the others keep their
/// order for its `signals` phase.
pub(super) struct Lines<'a> {
    pub(super) socket: &'a Receiver<Line>,
    pub(super) waiting: VecDeque<Line>,
    /// A person's write that failed before its reply, which goes before the socket's next lines.
    pub(super) again: Option<(Line, Option<String>)>,
}

impl Lines<'_> {
    /// Applies a person's writes that arrived, in order: answers, dismisses, desk actions and the
    /// writes that change only the state file, which `Person` and `docs/daemon/serve.md` list.
    /// Queues every other line for the tick's `signals` phase.
    pub(super) fn people(&mut self, db: &mut Connection, trace: &Trace) -> Result<(), Error> {
        loop {
            let (line, run) = match self.again.take() {
                Some(again) => again,
                None => {
                    let Ok(line) = self.socket.try_recv() else {
                        break;
                    };
                    if wake::woken(&line) {
                        wake::seen();
                        continue;
                    }
                    // Before its call id is stored, so a refused write stores nothing.
                    match checked(&calls::parts(&line.text).1, line.peer) {
                        Ok(run) => (line, run),
                        Err(refused) => {
                            let _ = line.applied.send(refused);
                            continue;
                        }
                    }
                }
            };
            let (call, text) = calls::parts(&line.text);
            let Some(person) = Person::of(&text) else {
                self.waiting.push_back(line);
                continue;
            };
            let applied = once(db, call.as_deref(), |db| {
                let (reply, kill) = person.apply(db, trace, run.as_deref())?;
                Ok((
                    serde_json::to_string(&reply).expect("a result serializes"),
                    kill,
                ))
            });
            let (reply, kill) = match applied {
                Ok(applied) => applied,
                Err(error) => {
                    self.again = Some((line, run));
                    return Err(error);
                }
            };
            let _ = line.applied.send(reply);
            kill.inspect(|tmux| runtime::kill(tmux));
        }
        Ok(())
    }
}

/// Why a jailed run's own socket refuses `text`, sent there by run `session`: a person's write, an
/// outside session's call, a line that names another run's session, or a progress line for another
/// run's task. A tool call's arguments may name another task, which the tool itself checks. The
/// socket takes no other run's line and no person's. The daemon checks each line of the run's own
/// spool the same way.
pub(crate) fn foreign(text: &str, session: &str) -> Option<String> {
    foreign_of(text, session, run_task)
}

/// The task of the latest run of `session`, read from the database.
fn run_task(session: &str) -> Option<i64> {
    let db = state::read_only().ok()?;
    db.query_row(
        "SELECT task FROM runs WHERE session = ?1 ORDER BY id DESC LIMIT 1",
        [session],
        |row| row.get(0),
    )
    .ok()
}

/// `foreign`, with `task_of` naming the task of a run's session.
pub(super) fn foreign_of(
    text: &str,
    session: &str,
    task_of: impl Fn(&str) -> Option<i64>,
) -> Option<String> {
    let (_, line) = calls::parts(text);
    if let Ok(input) = serde_json::from_str::<Input>(&line) {
        let kind = input.line();
        let own_comment = matches!(&input, Input::Comment(comment) if comment.session.as_deref() == Some(session));
        if (kind.sender() == lines::Sender::Person && !own_comment)
            || matches!(input, Input::Outside(_))
        {
            return Some(format!(
                "{}: only a person or an outside session sends it, and this socket takes only run {session}'s lines. Priory changed nothing.",
                kind.name()
            ));
        }
        // Only a progress line names its task as its target: each tool checks its own.
        if let Input::Progress(put) = &input
            && task_of(session) != Some(put.task)
        {
            return Some(format!(
                "the line names task {}, and this socket takes only the lines of run {session}'s own task. Priory changed nothing.",
                put.task
            ));
        }
    }
    let value: serde_json::Value = serde_json::from_str(&line).ok()?;
    let object = value.as_object()?;
    let inner = object.values().filter_map(serde_json::Value::as_object);
    let fields: Vec<_> = std::iter::once(object).chain(inner).collect();
    for other in fields
        .iter()
        .filter_map(|fields| fields.get("session")?.as_str())
    {
        if other != session {
            return Some(format!(
                "the line names run {other}, and this socket takes only run {session}'s lines. Priory changed nothing."
            ));
        }
    }
    None
}

/// Whether `line` from `peer` applies. `Err` holds the reply that refuses a line only a person
/// sends, from a run's process. `Ok` holds the session of the run that sent a comment, read from
/// its process once here, so a run that exits before the line applies still sends it as its own.
/// A run's comment or reply that names the run that sent it passes, and `sections::comment` stores
/// it only on that run's own task's report.
pub(super) fn checked(line: &str, peer: Peer) -> Result<Option<String>, String> {
    let Ok(input) = serde_json::from_str::<Input>(line) else {
        return Ok(None);
    };
    let kind = input.line();
    if kind.sender() != lines::Sender::Person {
        return Ok(None);
    }
    let Input::Comment(comment) = &input else {
        return refused(kind, peer).map_or(Ok(None), Err);
    };
    let run = run_session(comment, peer).map_err(|why| claimed(kind, &why))?;
    if matches!(
        comment.comment,
        sections::Remark::Comment | sections::Remark::Reply
    ) && comment.session.is_some()
        && comment.session == run
    {
        return Ok(run);
    }
    refused(kind, peer).map_or(Ok(run), Err)
}

/// The reply that refuses a `kind` line from `peer`, when `peer` is a run's process.
fn refused(kind: SocketLine, peer: Peer) -> Option<String> {
    Some(refusal(kind, &peer::refusal(peer)?))
}

/// The reply that refuses a `kind` line from a run, for the reason `why`.
fn refusal(kind: SocketLine, why: &str) -> String {
    let refused = crate::outside::refusal(kind.name(), why);
    serde_json::to_string(&Err::<String, _>(refused)).expect("a result serializes")
}

/// The reply that refuses a `kind` line whose process claims another run's session, for `why`.
fn claimed(kind: SocketLine, why: &str) -> String {
    let refused = format!(
        "{}: the process that sent it claims another run's session ({why}). Priory changed nothing.",
        kind.name()
    );
    serde_json::to_string(&Err::<String, _>(refused)).expect("a result serializes")
}

/// The session of the run that sent `comment` from `peer`, read from its run's pane. `Err` when a
/// process claims a session its pane does not hold. Off Linux, where the daemon cannot read the
/// sender, the session the line names.
fn run_session(comment: &sections::Comment, peer: Peer) -> Result<Option<String>, String> {
    match peer {
        Peer::Unread if !cfg!(target_os = "linux") => Ok(comment.session.clone()),
        peer => peer::session_of(peer),
    }
}

impl Input {
    /// Which kind of socket line it is, so the shared table says who sends it.
    fn line(&self) -> SocketLine {
        match self {
            Input::Overturn(_) => SocketLine::Overturn,
            Input::Version(_) => SocketLine::Version,
            Input::Guard(_) => SocketLine::Guard,
            Input::Private(_) => SocketLine::Private,
            Input::Evidence(_) => SocketLine::Evidence,
            Input::Connector(_) => SocketLine::ConnectorUsed,
            Input::SandboxRefused(_) => SocketLine::SandboxRefused,
            Input::Usage(_) => SocketLine::Usage,
            Input::Scoped(_) => SocketLine::Scoped,
            Input::News(_) => SocketLine::News,
            Input::Says(_) => SocketLine::Says,
            Input::Gauge(_) => SocketLine::Gauge,
            Input::Budget(_) => SocketLine::Budget,
            Input::Todo(_) => SocketLine::Todo,
            Input::Subscribe(_) => SocketLine::Subscribe,
            Input::Unsubscribe(_) => SocketLine::Unsubscribe,
            Input::Label(_) => SocketLine::Label,
            Input::Deliver(_) => SocketLine::Deliver,
            Input::Add(_) => SocketLine::Add,
            Input::Request(_) => SocketLine::Request,
            Input::Outside(_) => SocketLine::Outside,
            Input::Signal(_) => SocketLine::Signal,
            Input::Call(_) => SocketLine::Call,
            Input::Answer(_) => SocketLine::Answer,
            Input::HeldAnswer(_) => SocketLine::HeldAnswer,
            Input::WithdrawAnswer(_) => SocketLine::WithdrawAnswer,
            Input::HeldAct(_) => SocketLine::HeldAct,
            Input::WithdrawAct(_) => SocketLine::WithdrawAct,
            Input::TakeBack(_) => SocketLine::TakeBack,
            Input::Quiet(_) => SocketLine::Quiet,
            Input::Dismiss(_) => SocketLine::Dismiss,
            Input::Act(_) => SocketLine::Act,
            Input::Snooze(_) => SocketLine::Snooze,
            Input::Ack(_) => SocketLine::Ack,
            Input::Handover(_) => SocketLine::Handover,
            Input::Choice(_) => SocketLine::Choice,
            Input::Comment(_) => SocketLine::Comment,
            Input::Comments(_) => SocketLine::ReportComments,
            Input::PlanComment(_) => SocketLine::PlanComment,
            Input::PlanUncomment(_) => SocketLine::PlanUncomment,
            Input::Review(_) => SocketLine::Review,
            Input::Progress(_) => SocketLine::Progress,
            Input::Gate(_) => SocketLine::Gate,
            Input::Proof(_) => SocketLine::Proof,
            Input::Push(_) => SocketLine::Push,
            Input::Seen(_) => SocketLine::Seen,
            Input::AbbotOrder(_) => SocketLine::AbbotOrder,
            Input::ReportRead(_) => SocketLine::ReportRead,
            Input::AutopilotOff(_) => SocketLine::AutopilotOff,
            Input::Read(_) => SocketLine::Read,
            Input::BatchEdit(_) => SocketLine::BatchEdit,
            Input::Move(_) => SocketLine::Move,
            Input::Guide(_) => SocketLine::Guide,
            Input::Preview(_) => SocketLine::Preview,
            Input::LaneAct(_) => SocketLine::LaneAct,
            Input::Keyboard(_) => SocketLine::Keyboard,
            Input::KeyboardReturn(_) => SocketLine::KeyboardReturn,
            Input::Keys(_) => SocketLine::Keys,
            Input::Attach(_) => SocketLine::AttachIssued,
        }
    }
}

/// What arrives on the socket: a hook's signal, a run's tool call, a person's answer, desk action,
/// snooze or acknowledgement, a pick or a comment on a report, a task's progress, a memory gate
/// message, a quick request, a browser that turns notifications on or off, a visit to the desk, or a report read.
/// A person's writes, which `Person` lists, apply between two steps of a tick; the others wait for
/// its `signals` phase.
#[derive(serde::Deserialize)]
#[serde(untagged)]
pub(super) enum Input {
    Review(Called<crate::reviews::Line>),
    Overturn(crate::overturn::Line),
    Version(VersionLine),
    Guard(crate::guard::Line),
    Private(crate::private::Line),
    Evidence(crate::evidence::AddLine),
    Connector(crate::todo::ConnectorLine),
    SandboxRefused(crate::sandbox_net::Line),
    Usage(crate::plan_usage::readings::Line),
    Scoped(crate::scoped::Line),
    News(crate::news::Line),
    Says(crate::heard::Line),
    Gauge(crate::gauge::Line),
    Budget(crate::notice::Line),
    Todo(crate::todo::Line),
    Subscribe(subscribe::Line),
    Unsubscribe(subscribe::EndLine),
    Label(crate::label::Line),
    Deliver(deliver::Line),
    Add(AddLine),
    Request(RequestLine),
    Outside(crate::outside::Line),
    Signal(Signal),
    Call(Call),
    HeldAct(Called<crate::held_acts::HeldAct>),
    HeldAnswer(Called<tools::undo::HeldAnswer>),
    WithdrawAnswer(tools::undo::WithdrawLine),
    WithdrawAct(crate::held_acts::WithdrawLine),
    TakeBack(Called<crate::handover::TakeBack>),
    Quiet(crate::quiet::Line),
    Answer(Called<Answer>),
    Dismiss(Called<Dismiss>),
    Act(Act),
    Snooze(Snooze),
    Ack(crate::ack::Ack),
    Handover(crate::handover::Handover),
    Choice(sections::Choice),
    Comment(sections::Comment),
    Comments(Called<sections::comments::Line>),
    PlanComment(Called<crate::plan::CommentLine>),
    PlanUncomment(Called<crate::plan::UncommentLine>),
    Progress(progress::Put),
    Gate(Gate),
    Proof(crate::proof::Line),
    Push(push::Line),
    Seen(state::SeenLine),
    AbbotOrder(crate::abbots::order::Line),
    ReportRead(sections::reads::Line),
    AutopilotOff(crate::autopilot::OffLine),
    Read(crate::post::ReadLine),
    BatchEdit(crate::batch::EditLine),
    Move(state::MoveLine),
    Guide(crate::guide::Line),
    Preview(crate::preview::Line),
    LaneAct(crate::bulk::LaneLine),
    Keyboard(crate::keyboard::TakeLine),
    KeyboardReturn(crate::keyboard::ReturnLine),
    Keys(crate::keyboard::KeysLine),
    Attach(crate::keyboard::AttachLine),
}

/// `{"version": true}`, which the helper of an upgrade sends.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct VersionLine {
    #[serde(rename = "version")]
    _version: bool,
}

/// This daemon's version, as its reply to a `VersionLine`.
pub(super) fn version(_: &VersionLine) -> Result<String, String> {
    Ok(env!("CARGO_PKG_VERSION").to_owned())
}

/// Answers a line a stop does not apply, so its client sends it to the next daemon.
pub(super) fn not_applied(line: Line) -> Result<(), Error> {
    let reply = serde_json::to_string(&Err::<String, _>(runtime::NOT_APPLIED))
        .map_err(|error| error.to_string())?;
    let _ = line.applied.send(reply);
    Ok(())
}

/// Answers a line while the upgrade holds the daemon, with its version alone.
fn held_back(line: Line) -> Result<(), String> {
    let reply = match serde_json::from_str::<Input>(&calls::inner(&line.text)) {
        Ok(Input::Version(line)) => version(&line),
        _ => Err(upgrade::IN_PROGRESS.to_owned()),
    };
    let reply = serde_json::to_string(&reply).map_err(|error| error.to_string())?;
    let _ = line.applied.send(reply);
    Ok(())
}

/// Waits until a migration's upgrade is committed. The daemon then answers its version alone, so a
/// rollback to the backups loses nothing.
pub(super) fn hold(
    factory: &Factory,
    home: &Path,
    lock: runtime::Lock,
) -> Result<runtime::Listening, Error> {
    runtime::check_run_lines(foreign);
    let listening = runtime::listen(home, lock)?;
    if let Some(config) = factory.serve() {
        drop(std::net::TcpListener::bind(config.listen)?);
    }
    while upgrade::uncommitted(home) {
        if runtime::stopping() {
            listening.stop(|line| held_back(line).map_err(Error::from))?;
            return Err("the daemon stopped".into());
        }
        match listening.lines.recv_timeout(EVERY) {
            Ok(line) => held_back(line)?,
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return Err("the signal socket closed".into()),
        }
    }
    Ok(listening)
}

#[cfg(test)]
mod tests {
    use super::super::test_support::{backlog, workflow};
    use super::*;
    use std::fs;

    #[test]
    fn a_jailed_runs_own_socket_takes_its_own_lines_and_refuses_the_rest() {
        let own = |line: &str| foreign_of(line, "s1", |session| (session == "s1").then_some(1));
        assert_eq!(own(r#"{"session":"s1","event":"Stop"}"#), None);
        assert_eq!(own(r#"{"task":1,"progress":{"latestChange":"c"}}"#), None);
        // A tool checks the task its arguments name, so the socket passes it.
        let relate = r#"{"tool":"relate","session":"s1","arguments":{"kind":"blocks","task":2}}"#;
        assert_eq!(own(relate), None);
        assert_eq!(
            own(r#"{"comment":"comment","on":"r","text":"Done","session":"s1"}"#),
            None
        );
        let enveloped =
            serde_json::json!({ "call": "c", "line": r#"{"session":"s1","event":"Stop"}"# });
        assert_eq!(own(&enveloped.to_string()), None);
        for refused in [
            r#"{"session":"s2","event":"Stop"}"#,
            r#"{"sandbox_refused":{"session":"s2","host":"a.com","port":443,"reason":"r"}}"#,
            r#"{"act":"cancel","task":1}"#,
            r#"{"comment":"comment","on":"r","text":"Done","session":"s2"}"#,
            r#"{"task":2,"progress":{"latestChange":"c"}}"#,
            r#"{"outside":{"tool":"progress","arguments":{}}}"#,
        ] {
            assert!(own(refused).is_some(), "{refused}");
        }
        // A session the database lacks owns no task, so a line that names one is refused.
        let unknown = foreign_of(r#"{"task":1,"progress":{}}"#, "s3", |_| None);
        assert!(unknown.is_some());
    }

    #[test]
    fn a_persons_write_with_a_call_id_applies_between_two_steps_once() {
        let dir = std::env::temp_dir().join(format!("priory-enveloped-{}", std::process::id()));
        fs::create_dir_all(dir.join("workflows")).unwrap();
        fs::write(dir.join("factory.toml"), "name = \"t\"\n").unwrap();
        fs::write(dir.join("workflows/w.toml"), workflow(&["a"])).unwrap();
        let factory = priory_factory::rules::validated(&dir).unwrap();
        let trace = Trace {
            factory: &factory,
            revision: None,
            machine: None,
            runner: None,
            usage: |_, _| None,
        };
        let mut db = state::memory();
        db.execute_batch(
            "INSERT INTO asks (id, kind, name, question, options)
             VALUES (1, 'outside', 'o', 'q', '[\"yes\"]')",
        )
        .unwrap();
        let (sender, socket) = std::sync::mpsc::channel();
        let (applied, reply) = std::sync::mpsc::channel();
        let send = |call: &str, line: &str| {
            let text = serde_json::json!({ "call": call, "line": line }).to_string();
            let applied = applied.clone();
            sender
                .send(Line {
                    text,
                    peer: Peer::Process(std::process::id()),
                    applied,
                })
                .unwrap();
        };
        let mut lines = Lines {
            socket: &socket,
            waiting: VecDeque::new(),
            again: None,
        };
        let answer = r#"{"ask":1,"text":"yes","revision":1,"by":"serve"}"#;
        send("c1", r#"{"act":"cancel","task":7}"#);
        send("a1", answer);
        send("a1", answer);

        lines.people(&mut db, &trace).unwrap();

        assert!(lines.waiting.is_empty(), "a person's write waited");
        let cancelled = reply.try_recv().unwrap();
        assert!(
            cancelled.contains("Err") && cancelled.contains('7'),
            "{cancelled}"
        );
        assert_eq!(reply.try_recv().unwrap(), r#"{"Ok":"ask o answered"}"#);
        assert_eq!(reply.try_recv().unwrap(), r#"{"Ok":"ask o answered"}"#);
        let answers: i64 = db
            .query_row("SELECT count(*) FROM replies", [], |row| row.get(0))
            .unwrap();
        assert_eq!(answers, 2);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn a_runs_comment_whose_sender_exited_before_it_applies_is_the_agents() {
        let dir = std::env::temp_dir().join(format!("priory-exited-{}", std::process::id()));
        fs::create_dir_all(dir.join("workflows")).unwrap();
        fs::write(dir.join("factory.toml"), "name = \"t\"\n").unwrap();
        fs::write(dir.join("workflows/w.toml"), workflow(&["a"])).unwrap();
        let factory = priory_factory::rules::validated(&dir).unwrap();
        let trace = Trace {
            factory: &factory,
            revision: None,
            machine: None,
            runner: None,
            usage: |_, _| None,
        };
        let mut db = state::memory();
        db.execute_batch(
            r#"INSERT INTO tasks (id, key, workflow, step, state, trigger, source)
                 VALUES (1, 'cli:a', 'w', 'a', 'running', 'cli', 'a');
               INSERT INTO runs (task, step, tmux, session) VALUES (1, 'a', 'priory-1', 's');
               INSERT INTO reports (task, revision, report, put) VALUES (1, 1,
                 '{"sections":[{"id":"s","title":"t","rows":[{"id":"r","text":"x"}]}]}', 'now');"#,
        )
        .unwrap();
        let mut sender = std::process::Command::new("sh")
            .args(["-c", "echo started; read _"])
            .env("PRIORY_SESSION", "s")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        // Spawn returns before exec fills in /proc/<pid>/environ, so wait until the sender runs.
        let mut started = String::new();
        std::io::BufRead::read_line(
            &mut std::io::BufReader::new(sender.stdout.take().unwrap()),
            &mut started,
        )
        .unwrap();
        assert_eq!(started, "started\n");
        let peer = Peer::Process(sender.id());
        let line = r#"{"comment":"comment","on":"r","text":"Done","session":"s"}"#;

        // This test process stands in for the tmux server, so the sender is a pane.
        let run = peer::with_server(std::process::id(), || checked(line, peer));
        sender.kill().unwrap();
        sender.wait().unwrap();
        assert_eq!(peer::session_of(peer), Ok(None), "the sender still runs");
        assert_eq!(run, Ok(Some("s".to_owned())));
        let person = Person::of(line).unwrap();
        let (reply, _) = person.apply(&mut db, &trace, Some("s")).unwrap();

        assert_eq!(reply.as_deref(), Ok("comment 1 on row r at revision 2"));
        let author: String = db
            .query_row("SELECT author FROM row_comments", [], |row| row.get(0))
            .unwrap();
        assert_eq!(author, "agent");
        let told: i64 = db
            .query_row("SELECT count(*) FROM outbox", [], |row| row.get(0))
            .unwrap();
        assert_eq!(told, 0, "the agent was told the person commented");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn a_run_cannot_mark_a_report_read_for_the_person() {
        let line = r#"{"report_read":{"person":"me","report":"1"}}"#;
        let mut sender = std::process::Command::new("sh")
            .args(["-c", "echo started; read _"])
            .env("PRIORY_SESSION", "s")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let mut started = String::new();
        std::io::BufRead::read_line(
            &mut std::io::BufReader::new(sender.stdout.take().unwrap()),
            &mut started,
        )
        .unwrap();

        // This test process stands in for the tmux server, so the sender is a pane.
        let peer = Peer::Process(sender.id());
        let checked = peer::with_server(std::process::id(), || checked(line, peer));
        let jailed = foreign_of(line, "s", |_| Some(1));
        sender.kill().unwrap();
        sender.wait().unwrap();

        let refused = checked.unwrap_err();
        assert!(
            refused.contains("report_read: only a person calls it, and this call comes from a run"),
            "{refused}"
        );
        assert!(
            jailed.is_some_and(|why| why.starts_with("report_read: only a person")),
            "a run's own socket refuses it too"
        );
    }

    #[test]
    fn a_desk_write_applies_between_two_steps_ahead_of_a_hook_signal() {
        let dir = std::env::temp_dir().join(format!("priory-desk-write-{}", std::process::id()));
        fs::create_dir_all(dir.join("workflows")).unwrap();
        fs::write(dir.join("factory.toml"), "name = \"t\"\n").unwrap();
        fs::write(dir.join("workflows/w.toml"), workflow(&["a"])).unwrap();
        let factory = priory_factory::rules::validated(&dir).unwrap();
        let trace = Trace {
            factory: &factory,
            revision: None,
            machine: None,
            runner: None,
            usage: |_, _| None,
        };
        let mut db = state::memory();
        let (sender, socket) = std::sync::mpsc::channel();
        let (applied, reply) = std::sync::mpsc::channel();
        let send = |text: String| {
            let applied = applied.clone();
            sender
                .send(Line {
                    text,
                    peer: Peer::Process(std::process::id()),
                    applied,
                })
                .unwrap();
        };
        let mut lines = Lines {
            socket: &socket,
            waiting: VecDeque::new(),
            again: None,
        };
        let visit = state::SeenLine {
            seen: state::Visit {
                person: "me".to_owned(),
                at: "2026-01-02T03:04:05Z".parse().unwrap(),
                task: None,
                active: false,
            },
        };
        send(r#"{"session":"s","event":"Stop"}"#.to_owned());
        send(serde_json::json!({ "call": "o1", "line": r#"{"autopilot":"off"}"# }).to_string());
        send(serde_json::to_string(&visit).unwrap());

        lines.people(&mut db, &trace).unwrap();

        let off: Result<String, String> = serde_json::from_str(&reply.try_recv().unwrap()).unwrap();
        let off: serde_json::Value = serde_json::from_str(&off.unwrap()).unwrap();
        assert_eq!(off["ok"], "autopilot was not on");
        assert_eq!(
            reply.try_recv().unwrap(),
            r#"{"Ok":"me looked at 2026-01-02T03:04:05Z"}"#
        );
        assert!(reply.try_recv().is_err(), "the hook signal was answered");
        assert_eq!(
            lines.waiting.len(),
            1,
            "only the hook signal waits for the tick"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_add_publishes_a_claim_only_once_it_read_the_whole_log() {
        let dir = std::env::temp_dir().join(format!("priory-take-in-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("runners")).unwrap();
        fs::create_dir_all(dir.join("workflows")).unwrap();
        fs::write(dir.join("factory.toml"), "name = \"t\"\n").unwrap();
        fs::write(dir.join("workflows/w.toml"), workflow(&["a"])).unwrap();
        for runner in ["a", "b"] {
            let file = dir.join(format!("runners/{runner}.toml"));
            fs::write(file, "platform = { os = \"linux\" }\n").unwrap();
        }
        let factory = priory_factory::rules::validated(&dir).unwrap();
        let trace = Trace {
            factory: &factory,
            revision: None,
            machine: None,
            runner: Some("a".to_owned()),
            usage: |_, _| None,
        };
        let bus = backlog("take-in-log", 0);
        let key = "github:owner/repo#1";
        let request = serde_json::json!({
            "key": key, "workflow": "w", "trigger": "cli", "source": "s"
        });
        let request = herdr_bus::Message::new("factory.task.requested", request).subject(key);
        Log::publish(&bus, OUTPUT, &request).unwrap();
        for at in 0..150 {
            let event = herdr_bus::Message::new("t.event", serde_json::json!({ "at": at }));
            Log::publish(&bus, OUTPUT, &event).unwrap();
        }
        let mut db = state::memory();
        let consumer = runners::consumer(Some("a"));
        let claims = || {
            let messages = Log::messages(&bus, OUTPUT, None, 1000).unwrap();
            let claimed = |stored: &&herdr_bus::Stored| stored.message.kind == intake::TASK_CLAIMED;
            messages.iter().filter(claimed).count()
        };
        let unread = || Log::read(&bus, &consumer, OUTPUT, 1000).unwrap().len();

        take_in(&bus, &consumer, &mut db, &trace, None, &mut |_| Ok(())).unwrap();

        let queued: i64 = db
            .query_row("SELECT count(*) FROM sends", [], |row| row.get(0))
            .unwrap();
        assert!(unread() > 0);
        assert_eq!((claims(), queued), (0, 1));

        // A slow disk may need more passes. The log's own claim then waits to be read.
        for _ in 0..200 {
            take_in(&bus, &consumer, &mut db, &trace, None, &mut |_| Ok(())).unwrap();
            if unread() == 0 {
                break;
            }
        }
        assert_eq!(claims(), 1);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_add_behind_more_than_one_pass_of_the_log_answers_with_its_task() {
        let dir = std::env::temp_dir().join(format!("priory-add-behind-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("workflows")).unwrap();
        fs::write(dir.join("factory.toml"), "name = \"t\"\n").unwrap();
        fs::write(dir.join("workflows/w.toml"), workflow(&["a"])).unwrap();
        let factory = priory_factory::rules::validated(&dir).unwrap();
        let trace = Trace {
            factory: &factory,
            revision: None,
            machine: None,
            runner: None,
            usage: |_, _| None,
        };
        // More messages than one pass handles are ahead of the request.
        let bus = backlog("add-behind", DRAIN + 50);
        let key = "github:owner/repo#1";
        let request = serde_json::json!({
            "key": key, "workflow": "w", "trigger": "cli", "source": "s"
        });
        let request = herdr_bus::Message::new("factory.task.requested", request).subject(key);
        let text = serde_json::json!({ "text": "Fix it" });
        let source = herdr_bus::Message::new(priory_intake::request::REQUESTED, text).subject(key);
        Log::publish(&bus, OUTPUT, &source).unwrap();
        Log::publish(&bus, OUTPUT, &request).unwrap();
        let mut db = state::memory();
        let consumer = runners::consumer(None);

        take_in_request(
            &bus,
            &consumer,
            &mut db,
            &trace,
            None,
            key,
            priory_runtime::clock::stopwatch() + Duration::from_secs(5),
            &mut |_| Ok(()),
        )
        .unwrap();

        let tx = db.transaction().unwrap();
        let owner = state::owner(&tx, &[key.to_owned()]).unwrap();
        drop(tx);
        assert_eq!(owner.map(|task| task.id), Some(1));
        assert_eq!(added(&db, key).unwrap().as_deref(), Some("created"));
        let _ = fs::remove_dir_all(&dir);
    }
}
