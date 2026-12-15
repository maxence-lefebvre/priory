use crate::calls;
use crate::enter::Entering;
use crate::idle;
use crate::link::Link;
use crate::memory::{self, Gate};
use crate::metrics;
use crate::otlp;
use crate::reload::{self, Polled};
use crate::room::Share;
use crate::route;
use crate::runners;
use crate::snooze::{self, Snooze};
use crate::state::{self, Admission, NewRun, Signal};
use crate::tools::{self, Act, Answer, Call, Called, Dismiss, Done, Repair};
use crate::trace::Trace;
use crate::upgrade::Upgrader;
use crate::{
    deliver, embed, handler, hold, notify, overlap, progress, push, search, sections, stall,
    subscribe, summary, sweep,
};
use priory_factory::factory::{self, Backend, Factory, Harness, OnChange, PermissionMode, Session};
use priory_factory::outside::{self as lines, OutsideTool, SocketLine};
use priory_intake::intake::{self, OUTPUT};
use priory_intake::log::{self, Log};
use priory_runtime::peer::{self, Peer};
use priory_runtime::runtime::{self, Launch, Line};
use priory_runtime::script::{self, Script};
use priory_runtime::{room, slice, ticks, transcript, upgrade};
use rusqlite::{Connection, OptionalExtension};
use sha2::{Digest, Sha256};
use std::cell::OnceCell;
use std::collections::{HashMap, VecDeque};
use std::path::Path;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

// shortcut: polls the bus file; switch to herdr-bus-client's notify with the systemd service.
const EVERY: Duration = Duration::from_secs(1);
/// How often the daemon removes the worktrees of ended tasks.
const SWEEP: Duration = Duration::from_secs(600);
/// How long the queue stays stalled after its scripts before the sweeper starts, unless `after` says.
const AFTER: Duration = Duration::from_secs(1800);
/// How often the daemon looks for merged tasks a `held` scorer is due to grade.
const HELD: Duration = Duration::from_secs(60);
/// How often a running daemon forgets the call ids no client can send again.
const FORGET: Duration = Duration::from_secs(60);
/// How often the daemon deletes old heartbeats from the inbox.
const BEATS_PRUNED: Duration = Duration::from_secs(3600);
/// How long a sweep script may run when it sets no `timeout`.
const SCRIPT_TIMEOUT: Duration = Duration::from_secs(300);
/// How long the daemon waits to publish a pick's pending request again after a publish failed.
const REDISPATCH: Duration = Duration::from_secs(10);
/// How long a turn may run when its step sets no `timeout`.
const TIMEOUT: Duration = Duration::from_secs(3 * 3600);
/// How long a run goes without a hook event or a pane change before it counts as stalled.
const STALLED: Duration = Duration::from_secs(600);
/// How long a handler call may take.
const HANDLER_TIMEOUT: Duration = Duration::from_secs(120);
/// How long the exporter waits after a failed send before it tries again.
const EXPORT_RETRY: Duration = Duration::from_secs(5);

/// What the daemon watches for stalls: each live run's last screen and when it changed, and the
/// handler calls in flight.
#[derive(Default)]
struct Stalls {
    screens: HashMap<i64, (Vec<String>, Instant)>,
    calls: Vec<Handling>,
    /// The screen on which the daemon pressed Esc to close a panel, by run.
    pressed: HashMap<i64, Vec<String>>,
    /// The screen each unread stall report was posted on, by run.
    reported: HashMap<i64, Vec<String>>,
}

/// What keeps a second daemon away: the lock alone, or with the socket a held daemon listens on.
enum Held {
    Lock(Option<runtime::Lock>),
    Listening(runtime::Listening),
}

/// A handler call in flight on `run`.
struct Handling {
    id: i64,
    run: i64,
    script: Script,
    started: Instant,
}

/// The OTLP exporter's send in flight, with the last record it carries, and when it may send again.
struct Export {
    endpoint: String,
    /// The file holding the header lines each request carries.
    headers: Option<std::path::PathBuf>,
    sending: Option<(std::process::Child, otlp::Cursor)>,
    after: Instant,
}

type Error = Box<dyn std::error::Error>;

/// Handles every message on `factory.intake` past the daemon's cursor. With `once`, stops there.
/// Otherwise it also runs agents: it starts runs, types their prompts and takes their signals.
pub fn run(factory: &Factory, once: bool, metrics: metrics::Pending) -> Result<(), String> {
    serve(factory, once, metrics).map_err(|error| error.to_string())
}

/// Waits until the replay that started this daemon closes its stdin, as the kernel does when the
/// replay dies by any signal. Then it stops the daemon's own tmux server, so no agent keeps
/// spending, and exits.
fn end_with_replay() {
    let _ = std::io::copy(&mut std::io::stdin(), &mut std::io::sink());
    // Only the scratch's own server: without `TMUX_TMPDIR` the default socket is the person's.
    if let Some(dir) = std::env::var_os("TMUX_TMPDIR") {
        let _ = std::process::Command::new("tmux")
            .env_remove("TMUX")
            .arg("-S")
            .arg(runtime::tmux_socket_in(Path::new(&dir)))
            .arg("kill-server")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }
    eprintln!("priory daemon: the replay that started it ended");
    std::process::exit(1);
}

/// Why a view-only machine refuses a write on its socket.
pub const VIEW_ONLY: &str = "this machine is view-only: it runs no task and changes none here. \
     Answer or dismiss an ask as <runner>:<ask>, or act on a task as <runner>:<key>, which goes to \
     its runner through the log. An added task goes there too, for a runner to claim";

/// Reads the whole log into mirrors of every runner's asks and tasks, and serves them when the
/// factory has `[serve]`. It claims, runs and publishes nothing: a person's answer, dismiss or task
/// action goes to its runner through the log, from the server or the command line. As the
/// `diocese`, it also publishes the heartbeat that keeps leases from running across a log outage.
pub fn view_only(
    factory: &Factory,
    diocese: bool,
    metrics: metrics::Pending,
) -> Result<(), String> {
    view(factory, diocese, metrics).map_err(|error| error.to_string())
}

fn view(factory: &Factory, diocese: bool, metrics: metrics::Pending) -> Result<(), Error> {
    let watch = reload::Watch::new(factory);
    let machine = room::hostname();
    let viewer = runners::viewer(factory, machine.as_deref())?;
    // The lock keeps a second daemon of this `PRIORY_HOME` off the state, and off its migration.
    let lock = runtime::lock(&runtime::home())?;
    let mut db = state::migrate()?;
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
    loop {
        if runtime::stopping() {
            return listening.stop(|line| seen(&mut db, factory, line));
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
            link.tried(&db, drained.map(drop))?;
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

/// Answers a line on a view-only machine, where since you looked and a person's autopilot `off` are
/// its own, an added task goes to the log for a runner to claim, and the rest is refused.
fn seen(db: &mut Connection, factory: &Factory, line: Line) -> Result<(), Error> {
    let reply = match serde_json::from_str::<Input>(&calls::inner(&line.text)) {
        Ok(Input::Seen(line)) => state::seen(db, &line.seen).map_err(|error| error.to_string()),
        Ok(Input::AutopilotOff(_)) => autopilot_off(db, factory, room::hostname().as_deref()),
        Ok(Input::Push(line)) => push::change(db, &line)?,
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
    let labels = match priory_intake::request::labels(&add.labels) {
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
fn autopilot_off(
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
        runners::view(db, &message, viewer, trace)
    })
}

fn serve(factory: &Factory, once: bool, metrics: metrics::Pending) -> Result<(), Error> {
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
    if !once && state::replaying(&db)? {
        std::thread::spawn(end_with_replay);
    }
    // Started only now, so no read of the state meets the schema before this migration.
    metrics.start()?;
    let bus = log::open(factory.log())?;
    tools::backfill_endings(&mut db, &factory.workflows)?;
    state::bands(&mut db, &factory.bands(), factory.age())?;
    state::fairness(&mut db, factory.fair(), &factory.lanes().weights())?;
    state::pattern_least(&db, factory.pattern_least())?;
    state::irreversible_asks(&mut db, &factory.workflows)?;
    state::undelegable_asks(&mut db, &factory.workflows)?;
    state::written_steps(&mut db, &factory.workflows)?;
    state::wake_bands(&mut db, &factory.workflows)?;
    let embedder = factory.search().embedder().map(|spec| embed::name(&spec));
    search::configure(&db, embedder.as_deref())?;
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
    runners::name(&db, trace.runner.as_deref(), false)?;
    // What came before writes the state alone, which a rollback puts back. A dispatch reaches further.
    let held = match lock {
        Some(lock) if !once && upgrade::held(&home) => Held::Listening(hold(factory, &home, lock)?),
        lock => Held::Lock(lock),
    };
    for error in sections::dispatch(&db, factory, None)? {
        eprintln!("priory daemon: {error}");
    }
    if trace.runner.is_none() {
        runners::unplace(&mut db, &trace, counting.get(&home))?
            .iter()
            .for_each(|tmux| runtime::kill(tmux));
    }
    if once {
        drain(&*bus, &consumer, &mut db, &trace, counting.get(&home))?;
        if let Some(poster) = &poster {
            crate::watches::post(&mut db, poster, intake::now()?, &mut posted)?;
        }
        runners::flush(&db, &*bus)?;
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
        Held::Lock(Some(lock)) => runtime::listen(&home, lock)?,
        Held::Lock(None) => return Err("the daemon runs without its lock".into()),
    };
    sweep::move_back(&home);
    let headers = otlp::header_file(factory, &home, "otlp-headers")?;
    let server = match factory.serve() {
        Some(config) => Some(crate::serve::start(factory, config.listen)?),
        None => None,
    };
    if let Some(name) = embedder.clone() {
        let (home, env) = (home.clone(), crate::secrets::daemon_env(factory));
        std::thread::spawn(move || embed_all(&name, embed::Lazy::new(&home, true, env)));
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
    if !scope.is_empty() {
        // Outside the agents slice too, so its CPU quota never stalls the daemon's tmux calls.
        let server = slice::scope(slice::parent(&slice).as_deref());
        runtime::start_servers_in(server.unwrap_or_default());
    }
    sweep::clear_refusal(&home);
    crate::unit::check(&home);
    let mut limits = (!scope.is_empty()).then(|| sweep::Limits::new(&slice, &home, claimed.err()));
    let mut starting = HashMap::new();
    // Checked once, as the slice is: a jailed task never starts unjailed where this fails.
    let probe = || {
        priory_runtime::jail::probe().inspect_err(|error| {
            eprintln!(
                "priory daemon: this runner cannot start bubblewrap, so jailed tasks block: {error}"
            );
        })
    };
    let mut probed = factory.sandboxed();
    let mut jailing = if probed { probe() } else { Ok(()) };
    state::uncertain(&db)?;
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
    // A crash between ending a run and killing its session leaves its agent running.
    let ended = state::ended_sessions(&db)?;
    for (tmux, _) in runtime::tagged()
        .into_iter()
        .filter(|pair| ended.contains(pair))
    {
        runtime::kill(&tmux);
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
    // A reboot or a killed tmux server takes the agents with it; that is the host's doing, not theirs.
    for run in state::live(&db)? {
        if run.harness.as_deref() == Some(crate::cloud::HARNESS)
            || runtime::pane(&run.tmux, &run.session).is_some()
        {
            continue;
        }
        runtime::kill(&run.tmux);
        if !tools::gone(&mut db, &run.session, &trace)? {
            tools::lost(&mut db, &trace, &run.session, &run.tmux)?;
        }
    }
    // A kept process outlives a restart, unless its pane is gone or it started with another kit.
    for held in crate::kept::all(&db)? {
        let pane = runtime::pane(&held.tmux, &held.session).is_some();
        let reason = match pane {
            false => crate::kept::Stop::Pane,
            true if kept_kit(&db, factory, kit.current(), &held)? => continue,
            true => crate::kept::Stop::Kit,
        };
        if let Some(tmux) = crate::kept::stop(&db, &trace, held.task, reason, None)? {
            runtime::kill(&tmux);
        }
    }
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
    let mut stalls = Stalls::default();
    let mut export = factory.otlp().map(|endpoint| Export {
        endpoint: endpoint.trim_end_matches('/').to_owned(),
        headers,
        sending: None,
        after: Instant::now(),
    });
    let mut scripts = Vec::new();
    let mut commands = Vec::new();
    let mut recipes = crate::recipe::Running::default();
    let mut probes = crate::connectors::Probes::default();
    let mut records = crate::evidence::Records::default();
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
    let mut grading = crate::gates::Grading::default();
    let every = factory.sweep().every.unwrap_or(SWEEP);
    let mut swept: Option<Instant> = None;
    let mut sweeping = sweep::Sweeping::default();
    let mut reclaiming = sweep::Reclaim::default();
    let mut held: Option<Instant> = None;
    let mut forgot = Instant::now();
    let mut beats: Option<Instant> = None;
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
    };
    loop {
        if runtime::stopping() {
            let trace = live.trace(&trace);
            let waiting = std::mem::take(&mut lines.waiting);
            let mut answer = |line: Line| match holds_lines {
                true => not_applied(line),
                false => {
                    let counter = counting.get(&home);
                    apply(&mut db, line, &trace, counter, kit.current(), &searching)
                }
            };
            for line in waiting {
                answer(line)?;
            }
            return listening.stop(answer);
        }
        let tick = Instant::now();
        peer::new_tick();
        if !std::mem::take(&mut holding) {
            ticks::begin();
        }
        if live.poll(&mut db, &trace, true)? {
            let factory = live.factory();
            state::bands(&mut db, &factory.bands(), factory.age())?;
            state::fairness(&mut db, factory.fair(), &factory.lanes().weights())?;
            state::pattern_least(&db, factory.pattern_least())?;
            state::irreversible_asks(&mut db, &factory.workflows)?;
            state::undelegable_asks(&mut db, &factory.workflows)?;
            state::written_steps(&mut db, &factory.workflows)?;
            state::wake_bands(&mut db, &factory.workflows)?;
            // A reload that jails a workflow probes as a start would.
            if !probed && factory.sandboxed() {
                probed = true;
                jailing = probe();
            }
        }
        let trace = live.trace(&trace);
        let factory = trace.factory;
        ticks::phase("messages");
        // A runner back from away reads the log, and so drops the tasks that moved, before any run
        // and before it publishes what it queued meanwhile.
        let drained = link.due().then(|| {
            let counter = counting.get(&home);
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
        let behind = matches!(drained, Some(Ok(false)));
        crate::journals::prune(&db)?;
        holds_lines = behind && trace.runner.is_some();
        if let Some(me) = &trace.runner
            && !behind
        {
            runners::tick(&mut db, me, factory, intake::now()?, &mut alive)?;
        }
        if let Some(poster) = poster.as_deref().filter(|_| !behind) {
            crate::watches::post(&mut db, poster, intake::now()?, &mut posted)?;
        }
        if let Some(drained) = drained {
            let tried = drained.and_then(|caught_up| match caught_up {
                true => runners::flush(&db, &*bus),
                false => Ok(()),
            });
            metered(&*bus, tried.as_ref().copied());
            let reached = tried.is_ok();
            catching_up = tried.is_err() || (catching_up && behind);
            link.tried(&db, tried)?;
            // A pick's request that a lost log refused goes out once the log answers again.
            if reached && redispatch.is_none_or(|after| Instant::now() >= after) {
                let failed = sections::dispatch(&db, factory, None)?;
                for error in &failed {
                    eprintln!("priory daemon: {error}");
                }
                redispatch = (!failed.is_empty()).then(|| Instant::now() + REDISPATCH);
            }
        }
        crate::cloud::hold(behind && (trace.runner.is_some() || catching_up));
        // A task that moved may still be in the rest of the log: a runner acts on none before that,
        // not even on an answer to it.
        if behind && trace.runner.is_some() {
            ticks::record(tick.elapsed());
            holding = true;
            continue;
        }
        ticks::phase("signals");
        lines.people(&mut db, &trace)?;
        while let Some(line) = lines.waiting.pop_front() {
            apply(
                &mut db,
                line,
                &trace,
                counting.get(&home),
                kit.current(),
                &searching,
            )?;
            lines.people(&mut db, &trace)?;
        }
        if behind && catching_up {
            ticks::record(tick.elapsed());
            holding = true;
            continue;
        }
        // A stop starts after the phase in progress, not after the whole tick.
        if runtime::stopping() {
            continue;
        }
        ticks::phase("commands");
        // After the socket's lines, so an answer a person sent before this tick comes first.
        let head = |worktree: &Path, branch: &str| runtime::kept_head(&home, worktree, branch);
        crate::autopilot::tick(&mut db, &trace, &head)?;
        start_answers(&mut db, &trace, &home, &mut commands)?;
        commands = run_commands(&mut db, &trace, &home, commands)?;
        // A teardown that ended lets the sweep remove its worktree now, not a sweep later.
        if crate::recipe::tick(&mut db, &trace, &home, &mut recipes)? {
            swept = None;
        }
        if runtime::stopping() {
            continue;
        }
        lines.people(&mut db, &trace)?;
        ticks::phase("evidence");
        crate::evidence::tick(&mut db, factory, &home, &mut records)?;
        if runtime::stopping() {
            continue;
        }
        ticks::phase("kit");
        kit.tick(&db)?;
        let fetched = kit.current();
        if runtime::stopping() {
            continue;
        }
        lines.people(&mut db, &trace)?;
        ticks::phase("runs");
        tend(
            &mut db,
            &trace,
            &share,
            &home,
            &scope,
            &jailing,
            &mut commands,
            &mut recipes,
            &mut probes,
            fetched,
            &mut entering,
            &mut attaching,
            &mut starting,
            &mut sweeping,
            &mut lines,
        )?;
        // Committed first, so a crash before the kill leaves an ended run, not a lost one.
        for tmux in tools::over_budget_in_turn(&mut db, &trace, &mut peeked, &watched)? {
            runtime::kill(&tmux);
        }
        for tmux in tools::heard_all(&mut db, &trace)? {
            runtime::kill(&tmux);
        }
        if runtime::stopping() {
            continue;
        }
        lines.people(&mut db, &trace)?;
        ticks::phase("background work");
        compact_idle(&db, &trace, &home, &scope, fetched)?;
        crate::gauge::time_out(&mut db, &trace)?;
        handle_stalls(&mut db, &trace, &home, &mut stalls)?;
        let counter = counting.get(&home);
        summarize(&mut db, &trace, &summaries, &mut summarizing, counter)?;
        if let Some(export) = &mut export {
            send_spans(&db, &trace, &home, export)?;
        }
        lines.people(&mut db, &trace)?;
        deliver::tick(&db, factory, &home, &mut deliveries)?;
        crate::attach::tick(&mut db, &trace, &mut attaching)?;
        stall::alarm(&db, stall::clock())?;
        crate::review::record(&db, factory, stall::clock())?;
        let again = crate::repeat::tick(&db, factory.desk_repeat(), stall::clock())?;
        push::tick(&db, &home, &mut pushing)?;
        if let Some(desktop) = &mut desktop {
            notify::tick(&db, desktop, &again)?;
        }
        lines.people(&mut db, &trace)?;
        snooze::tick(&mut db, &trace)?;
        state::age_queue(&db, &mut aged)?;
        read_states(&mut db, &mut reads, &trace)?;
        // The rest of the log may hold an outcome already, as it does on a replay.
        if !behind {
            crate::decision::intake::tick(&mut db, &trace, &mut deciding)?;
        }
        let head = |worktree: &Path, branch: &str| runtime::kept_head(&home, worktree, branch);
        crate::decision::asks::tick(&mut db, &trace, &mut weighing, &head)?;
        for tmux in crate::gates::tick(&mut db, &trace, &home, &mut grading, &head)? {
            runtime::kill(&tmux);
        }
        lines.people(&mut db, &trace)?;
        if sweep_scripts(&db, factory, &home, &mut scripts)? {
            swept = None;
        }
        let sweep = factory.sweep();
        if let (Some(_), Some(workflow)) = (&sweep.agent, factory.workflows.get(factory::SWEEP)) {
            let after = sweep.after.unwrap_or(AFTER);
            let band = factory.bands().first().copied();
            stall::call_sweeper(&mut db, after, band, &workflow.value.start, &home)?;
        }
        if held.is_none_or(|at| at.elapsed() >= HELD) {
            held = Some(Instant::now());
            crate::held::tick(&mut db, &trace, intake::now()?)?;
            crate::report::attention::notice(&db, factory, &intake::now()?.to_string())?;
        }
        if forgot.elapsed() >= FORGET {
            forgot = Instant::now();
            calls::forget_unspooled(&db, &runtime::spooled(&home))?;
        }
        if beats.is_none_or(|at| at.elapsed() >= BEATS_PRUNED) {
            beats = Some(Instant::now());
            // Pruning only drops dedup rows, so a failure must not stop the daemon.
            if let Err(error) = runners::prune(&db) {
                eprintln!("priory daemon: pruning heartbeats: {error}");
            }
        }
        if runtime::stopping() {
            continue;
        }
        lines.people(&mut db, &trace)?;
        ticks::phase("sweep");
        let due = swept.is_none_or(|at| at.elapsed() >= every) || sweeping.asked();
        if due && sweeping.start(&db, factory, &home)? {
            swept = Some(Instant::now());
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
        lines.people(&mut db, &trace)?;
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
        lines.people(&mut db, &trace)?;
        ticks::phase("upgrade");
        let working = !(commands.is_empty()
            && recipes.is_empty()
            && scripts.is_empty()
            && summarizing.is_empty()
            && stalls.calls.is_empty()
            && deliveries.is_empty()
            && !crate::cloud::polling());
        upgrader.tick(&mut db, &trace, &home, working);
        ticks::record(tick.elapsed());
        crate::watchdog::ended(&home);
        // A pasted prompt's Enter is due before the next whole tick.
        let wait = match behind {
            true => Duration::ZERO,
            false => entering.due().map_or(EVERY, |due| due.min(EVERY)),
        };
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
                );
                crate::watchdog::ended(&home);
                applied?;
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return Err("the signal socket closed".into()),
        }
    }
}

/// The factory the daemon's loop reads: the one it started with, until an edit reloads it.
struct Live<'a> {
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
    fn new(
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
    fn trace(&self, base: &Trace) -> Trace<'_> {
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
    fn poll(&mut self, db: &mut Connection, base: &Trace, guard: bool) -> Result<bool, Error> {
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

/// The token counter of the factory's embedder, loaded from what the embedding thread downloaded.
/// The daemon's own thread never downloads: until the tokenizer is on disk, TL;DRs count words.
struct Counting {
    embedder: Option<String>,
    counter: Option<embed::Counter>,
    tried: Option<Instant>,
}

impl Counting {
    fn get(&mut self, home: &Path) -> Option<&embed::Counter> {
        let due = self.tried.is_none_or(|at| at.elapsed() >= COUNTER_RETRY);
        if let (None, Some(name), true) = (&self.counter, &self.embedder, due) {
            self.tried = Some(Instant::now());
            self.counter = embed::counter(name, home).ok().flatten();
        }
        self.counter.as_ref()
    }
}

/// How long the embedding thread waits between looks for TL;DRs to embed.
const EMBED_EVERY: Duration = Duration::from_secs(1);

/// How long the embedding thread waits after its embedder failed.
const EMBED_RETRY: Duration = Duration::from_secs(60);

/// Embeds, in the background, each task whose vector by the embedder `name` is missing or stale.
/// A failure is logged once, recorded for `priory search`, and retried later.
fn embed_all(name: &str, mut embedder: embed::Lazy) {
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
fn summarize(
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
        for (task, ..) in summary::due(db, usize::MAX >> 1)? {
            summary::skipped(db, task, "no summarizer")?;
        }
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
fn handle_stalls(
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
    for run in &quiet {
        let screen = runtime::agent_screen(&run.tmux, &run.session);
        let seen = stalls
            .screens
            .entry(run.run)
            .or_insert_with(|| (screen.clone(), Instant::now()));
        let joined = screen.join("\n");
        if seen.0 != screen {
            *seen = (screen, Instant::now());
        }
        if run
            .left
            .as_deref()
            .is_some_and(|left| !left.is_empty() && left != joined)
        {
            handler::redrawn(db, run.run)?;
        }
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
        let Some((screen, changed)) = stalls.screens.get(&run.run) else {
            continue;
        };
        let stalled_for = run.silent.min(changed.elapsed().as_secs() as i64);
        if stalled_for < stalled {
            continue;
        }
        let screen = screen.clone();
        if let Some(panel) = handler::panel(&screen)
            && stalls.pressed.get(&run.run) != Some(&screen)
        {
            let pane = runtime::pane(&run.tmux, &run.session);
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
                    started: Instant::now(),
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
fn send_spans(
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
                export.after = Instant::now() + EXPORT_RETRY;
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
            export.after = Instant::now() + EXPORT_RETRY;
        }
    }
    if Instant::now() < export.after {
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
            export.after = Instant::now() + EXPORT_RETRY;
        }
    }
    Ok(())
}

/// Records the sweep scripts that ended, then starts the scripts of a stall that just opened, for
/// its resource, and the scripts due on their `every`. Returns whether that stall is short of disk,
/// which the built-in sweep frees too.
fn sweep_scripts(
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
fn log_of(home: &Path, id: i64) -> std::path::PathBuf {
    home.join("sweeps").join(format!("{id}.log"))
}

/// Applies a line from the socket and replies to its sender. A run its line ended is killed after
/// the reply, so the hook that sent it is not killed first.
fn apply(
    db: &mut Connection,
    line: Line,
    trace: &Trace,
    counter: Option<&embed::Counter>,
    kit: crate::kit::Current<'_>,
    searching: &Sender<search::Asked>,
) -> Result<(), Error> {
    // A search writes nothing, so it needs no call id.
    if let Ok(call) = serde_json::from_str::<Call>(&calls::inner(&line.text))
        && call.tool == "search"
    {
        let _ = searching.send((call, line.applied));
        return Ok(());
    }
    let (reply, kill) = take(db, &line.text, line.peer, trace, counter, kit)?;
    let _ = line.applied.send(reply);
    kill.inspect(|tmux| runtime::kill(tmux));
    Ok(())
}

/// A person's answer, dismiss, desk action or other write from the desk or a CLI verb, which waits
/// for no tick. They share the path, so a cancel or a hold sent before an answer still applies first.
/// Each of the writes after `LaneAct` changes only the state file.
enum Person {
    Answer(Called<Answer>),
    Dismiss(Called<Dismiss>),
    Act(Act),
    Overturn(crate::overturn::Line),
    LaneAct(crate::bulk::LaneLine),
    AutopilotOff,
    Seen(state::SeenLine),
    Read(crate::post::ReadLine),
    Snooze(Snooze),
    Ack(crate::ack::Ack),
    Choice(sections::Choice),
    Comment(sections::Comment),
    PlanComment(Called<crate::plan::CommentLine>),
    PlanUncomment(Called<crate::plan::UncommentLine>),
    Push(push::Line),
    Subscribe(subscribe::Line),
    Unsubscribe(subscribe::EndLine),
    Todo(crate::todo::Line),
    Label(crate::label::Line),
    BatchEdit(crate::batch::EditLine),
    Move(state::MoveLine),
}

impl Person {
    /// The person's write that `line` holds, if it holds one.
    fn of(line: &str) -> Option<Person> {
        match serde_json::from_str(line).ok()? {
            Input::Answer(answer) => Some(Person::Answer(answer)),
            Input::Dismiss(dismiss) => Some(Person::Dismiss(dismiss)),
            Input::Act(act) => Some(Person::Act(act)),
            Input::Overturn(line) => Some(Person::Overturn(line)),
            Input::LaneAct(line) => Some(Person::LaneAct(line)),
            Input::AutopilotOff(_) => Some(Person::AutopilotOff),
            Input::Seen(line) => Some(Person::Seen(line)),
            Input::Read(line) => Some(Person::Read(line)),
            Input::Snooze(snooze) => Some(Person::Snooze(snooze)),
            Input::Ack(ack) => Some(Person::Ack(ack)),
            Input::Choice(choice) => Some(Person::Choice(choice)),
            Input::Comment(comment) => Some(Person::Comment(comment)),
            Input::PlanComment(line) => Some(Person::PlanComment(line)),
            Input::PlanUncomment(line) => Some(Person::PlanUncomment(line)),
            Input::Push(line) => Some(Person::Push(line)),
            Input::Subscribe(line) => Some(Person::Subscribe(line)),
            Input::Unsubscribe(line) => Some(Person::Unsubscribe(line)),
            Input::Todo(line) => Some(Person::Todo(line)),
            Input::Label(line) => Some(Person::Label(line)),
            Input::BatchEdit(line) => Some(Person::BatchEdit(line)),
            Input::Move(line) => Some(Person::Move(line)),
            _ => None,
        }
    }

    /// The reply, and a tmux session to kill. `run` is the session of the run that sent it, which
    /// `checked` read from its process, and None for a person.
    fn apply(
        self,
        db: &mut Connection,
        trace: &Trace,
        run: Option<&str>,
    ) -> Result<(Result<String, String>, Option<String>), Error> {
        let head =
            |worktree: &Path, branch: &str| runtime::kept_head(&runtime::home(), worktree, branch);
        Ok(match self {
            Person::Answer(answer) => (tools::answer(db, &answer, trace, &head)?, None),
            Person::Dismiss(dismiss) => (tools::dismiss(db, &dismiss, trace.factory)?, None),
            Person::Act(act) => tools::act(db, &act, trace)?,
            Person::Overturn(line) => crate::overturn::apply(db, &line, trace)?,
            Person::LaneAct(line) => (crate::bulk::apply(db, &line.lane_act, trace.factory)?, None),
            Person::AutopilotOff => (
                autopilot_off(db, trace.factory, trace.machine.as_deref()),
                None,
            ),
            Person::Seen(line) => (Ok(state::seen(db, &line.seen)?), None),
            Person::Read(line) => (
                crate::post::read(db, line.read).map(|()| format!("{} read", line.read)),
                None,
            ),
            Person::Snooze(snooze) => (snooze::snooze(db, &snooze, trace)?, None),
            Person::Ack(ack) => (crate::ack::ack(db, &ack, trace)?, None),
            Person::Choice(choice) => (sections::pick(db, &choice, trace)?, None),
            Person::Comment(comment) => {
                (sections::comment(db, &comment, run, trace.factory)?, None)
            }
            Person::PlanComment(line) => (crate::plan::comment(db, &line)?, None),
            Person::PlanUncomment(line) => (crate::plan::uncomment(db, &line)?, None),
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
        })
    }
}

/// The socket's lines: a person's are applied between two steps of a tick, the others keep their
/// order for its `signals` phase.
struct Lines<'a> {
    socket: &'a Receiver<Line>,
    waiting: VecDeque<Line>,
}

impl Lines<'_> {
    /// Applies a person's writes that arrived, in order: answers, dismisses, desk actions and the
    /// writes that change only the state file, which `Person` and `docs/daemon/serve.md` list.
    /// Queues every other line for the tick's `signals` phase.
    fn people(&mut self, db: &mut Connection, trace: &Trace) -> Result<(), Error> {
        while let Ok(line) = self.socket.try_recv() {
            let (call, text) = calls::parts(&line.text);
            // Before its call id is stored, so a refused write stores nothing.
            let run = match checked(&text, line.peer) {
                Ok(run) => run,
                Err(refused) => {
                    let _ = line.applied.send(refused);
                    continue;
                }
            };
            let Some(person) = Person::of(&text) else {
                self.waiting.push_back(line);
                continue;
            };
            let (reply, kill) = once(db, call.as_deref(), |db| {
                let (reply, kill) = person.apply(db, trace, run.as_deref())?;
                Ok((
                    serde_json::to_string(&reply).expect("a result serializes"),
                    kill,
                ))
            })?;
            let _ = line.applied.send(reply);
            kill.inspect(|tmux| runtime::kill(tmux));
        }
        Ok(())
    }
}

/// Whether `line` from `peer` applies. `Err` holds the reply that refuses a line only a person
/// sends, from a run's process. `Ok` holds the session of the run that sent a comment, read from
/// its process once here, so a run that exits before the line applies still sends it as its own.
/// A run's comment or reply that names the run that sent it passes, and `sections::comment` stores
/// it only on that run's own task's report.
fn checked(line: &str, peer: Peer) -> Result<Option<String>, String> {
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
            Input::Usage(_) => SocketLine::Usage,
            Input::Scoped(_) => SocketLine::Scoped,
            Input::News(_) => SocketLine::News,
            Input::Gauge(_) => SocketLine::Gauge,
            Input::Budget(_) => SocketLine::Budget,
            Input::Todo(_) => SocketLine::Todo,
            Input::Subscribe(_) => SocketLine::Subscribe,
            Input::Unsubscribe(_) => SocketLine::Unsubscribe,
            Input::Label(_) => SocketLine::Label,
            Input::Deliver(_) => SocketLine::Deliver,
            Input::Add(_) => SocketLine::Add,
            Input::Outside(_) => SocketLine::Outside,
            Input::Signal(_) => SocketLine::Signal,
            Input::Call(_) => SocketLine::Call,
            Input::Answer(_) => SocketLine::Answer,
            Input::Dismiss(_) => SocketLine::Dismiss,
            Input::Act(_) => SocketLine::Act,
            Input::Snooze(_) => SocketLine::Snooze,
            Input::Ack(_) => SocketLine::Ack,
            Input::Handover(_) => SocketLine::Handover,
            Input::Choice(_) => SocketLine::Choice,
            Input::Comment(_) => SocketLine::Comment,
            Input::PlanComment(_) => SocketLine::PlanComment,
            Input::PlanUncomment(_) => SocketLine::PlanUncomment,
            Input::Progress(_) => SocketLine::Progress,
            Input::Gate(_) => SocketLine::Gate,
            Input::Proof(_) => SocketLine::Proof,
            Input::Push(_) => SocketLine::Push,
            Input::Seen(_) => SocketLine::Seen,
            Input::AutopilotOff(_) => SocketLine::AutopilotOff,
            Input::Read(_) => SocketLine::Read,
            Input::BatchEdit(_) => SocketLine::BatchEdit,
            Input::Move(_) => SocketLine::Move,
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
enum Input {
    Overturn(crate::overturn::Line),
    Version(VersionLine),
    Guard(crate::guard::Line),
    Private(crate::private::Line),
    Evidence(crate::evidence::AddLine),
    Connector(crate::todo::ConnectorLine),
    Usage(crate::plan_usage::readings::Line),
    Scoped(crate::scoped::Line),
    News(crate::news::Line),
    Gauge(crate::gauge::Line),
    Budget(crate::notice::Line),
    Todo(crate::todo::Line),
    Subscribe(subscribe::Line),
    Unsubscribe(subscribe::EndLine),
    Label(crate::label::Line),
    Deliver(deliver::Line),
    Add(AddLine),
    Outside(crate::outside::Line),
    Signal(Signal),
    Call(Call),
    Answer(Called<Answer>),
    Dismiss(Called<Dismiss>),
    Act(Act),
    Snooze(Snooze),
    Ack(crate::ack::Ack),
    Handover(crate::handover::Handover),
    Choice(sections::Choice),
    Comment(sections::Comment),
    PlanComment(Called<crate::plan::CommentLine>),
    PlanUncomment(Called<crate::plan::UncommentLine>),
    Progress(progress::Put),
    Gate(Gate),
    Proof(crate::proof::Line),
    Push(push::Line),
    Seen(state::SeenLine),
    AutopilotOff(crate::autopilot::OffLine),
    Read(crate::post::ReadLine),
    BatchEdit(crate::batch::EditLine),
    Move(state::MoveLine),
    LaneAct(crate::bulk::LaneLine),
    Keyboard(crate::keyboard::TakeLine),
    KeyboardReturn(crate::keyboard::ReturnLine),
    Keys(crate::keyboard::KeysLine),
    Attach(crate::keyboard::AttachLine),
}

/// `{"version": true}`, which the helper of an upgrade sends.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct VersionLine {
    #[serde(rename = "version")]
    _version: bool,
}

/// This daemon's version, as its reply to a `VersionLine`.
fn version(_: &VersionLine) -> Result<String, String> {
    Ok(env!("CARGO_PKG_VERSION").to_owned())
}

/// Answers a line a stop does not apply, so its client sends it to the next daemon.
fn not_applied(line: Line) -> Result<(), Error> {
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
fn hold(factory: &Factory, home: &Path, lock: runtime::Lock) -> Result<runtime::Listening, Error> {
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

/// `POST /api/request`'s line: `{"add": {...}}`.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct AddLine {
    add: priory_intake::request::Add,
}

/// Publishes `add` as `priory add` does, then takes in one pass of the log, so the reply names the
/// task and what the request did once the pass reached it: `{"key": ..., "id": ..., "outcome": ...}`,
/// with no id when no active task has the key. A repeated text adds `error`, which says nothing was
/// added, in place of `outcome`.
fn add(
    db: &mut Connection,
    add: &priory_intake::request::Add,
    trace: &Trace,
    counter: Option<&embed::Counter>,
) -> Result<Result<String, String>, Error> {
    use priory_intake::request::Refused;
    if let Some(missing) = crate::relate::missing(db, &add.relates)? {
        return Ok(Err(missing));
    }
    let (key, error) = match priory_intake::request::add(trace.factory, add) {
        Ok(key) => (key, None),
        Err(Refused::Invalid(refused)) => return Ok(Err(refused)),
        Err(Refused::Repeated(key)) => {
            let error = Refused::Repeated(key.clone()).to_string();
            (key, Some(error))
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
fn take_in_request(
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
fn take_in(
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
fn added(db: &Connection, key: &str) -> rusqlite::Result<Option<String>> {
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

/// The reads of wait conditions' current states that run on threads of their own, so a slow
/// Linear or GitHub read never holds the daemon's loop or a lock on the state file.
#[derive(Default)]
struct Reads {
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
}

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
fn read_states(db: &mut Connection, reads: &mut Reads, trace: &Trace) -> Result<(), Error> {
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
        .is_none_or(|at| at.elapsed() >= crate::rereads::EVERY)
    {
        reads.swept = Some(Instant::now());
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
            Some(at) if reader == Reader::Hold => at.elapsed() >= HOLD_READ_EVERY,
            Some(at) => {
                (reads.failed.contains(&id) && at.elapsed() >= WAIT_READ_AGAIN)
                    || stale.contains(&id)
            }
        };
        if !due {
            continue;
        }
        reads.started.insert((reader, id), Instant::now());
        reads.running.insert((reader, id));
        if reader != Reader::Hold {
            reads.failed.remove(&id);
            reads.read_at.insert(id, age);
        }
        reads.done.push(std::thread::spawn(move || {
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
fn replay_spools(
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
fn take(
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
fn once(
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
    calls::answered(db, call, &reply)?;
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
        Ok(Input::Usage(line)) => {
            let home = runtime::home();
            let kept = crate::plan_usage::readings::sent(db, &home, &line, jiff::Timestamp::now())?;
            Ok((replied(kept.map(|()| String::new())), None))
        }
        Ok(Input::Scoped(line)) => Ok((replied(crate::scoped::sent(db, &line.scoped)?), None)),
        Ok(Input::News(line)) => Ok((replied(crate::news::asked(db, &line.news)?), None)),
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
        Ok(Input::Add(line)) => Ok((replied(add(db, &line.add, trace, counter)?), None)),
        Ok(Input::Outside(line)) => {
            let call = &line.outside;
            let reply = match OutsideTool::parse(&call.tool) {
                Some(OutsideTool::Add) => match crate::outside::request(call) {
                    Ok(request) => add(db, &request, trace, counter)?,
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
            replied(sections::tool(db, &call.session, &call.arguments)),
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
        Ok(Input::Call(call)) if call.tool == "progress" => {
            Ok((replied(progress::tool(db, &call, trace)?), None))
        }
        Ok(Input::Call(call)) if matches!(call.tool.as_str(), "remember" | "forget") => Ok((
            replied(crate::memories::write(db, &call, trace, kit)?),
            None,
        )),
        Ok(Input::Call(call)) if matches!(call.tool.as_str(), "journal_append" | "journal_put") => {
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
        Ok(Input::PlanComment(line)) => person(db, Person::PlanComment(line)),
        Ok(Input::PlanUncomment(line)) => person(db, Person::PlanUncomment(line)),
        Ok(Input::Progress(put)) => Ok((replied(progress::put(db, &put, trace)?), None)),
        Ok(Input::Push(line)) => person(db, Person::Push(line)),
        Ok(Input::Read(line)) => person(db, Person::Read(line)),
        Ok(Input::Seen(line)) => person(db, Person::Seen(line)),
        Ok(Input::AutopilotOff(_)) => person(db, Person::AutopilotOff),
        Ok(Input::Gate(gate)) => {
            let share = Share::of(trace.factory, trace.machine.as_deref());
            let room = || room::measure(&runtime::home());
            let limit = trace.factory.give_up_after(trace.machine.as_deref());
            // The sender still waits for this reply, so its process is there to read.
            let sender = memory::Sender::of(peer);
            let reply = memory::gate(db, &gate, &sender, trace.factory, &share, limit, room)?;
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

/// Ends runs that exited, timed out or wait on a prompt, fires due waits, starts every run that
/// fits in the room, and types prompts.
#[allow(clippy::too_many_arguments)]
fn tend(
    db: &mut Connection,
    trace: &Trace,
    share: &Share,
    home: &Path,
    scope: &[String],
    jailing: &Result<(), String>,
    commands: &mut Vec<(i64, Script)>,
    recipes: &mut crate::recipe::Running,
    probes: &mut crate::connectors::Probes,
    kit: crate::kit::Current<'_>,
    entering: &mut Entering,
    attaching: &mut Vec<crate::attach::Attaching>,
    starting: &mut HashMap<i64, Option<slice::Cpu>>,
    sweeping: &mut sweep::Sweeping,
    lines: &mut Lines,
) -> Result<(), Error> {
    let factory = trace.factory;
    let live = state::live(db)?;
    sweeping.forget_repairs(|id| live.iter().any(|run| run.id == id));
    for folder in ["direnv", "news", "checkouts"] {
        priory_runtime::trust::forget(&home.join(folder), &|session| {
            live.iter().any(|run| run.session == session)
        });
    }
    priory_runtime::trust::forget(&runtime::consults(home), &|task| {
        live.iter().any(|run| run.task.to_string() == task)
    });
    priory_runtime::secrets::forget(home, &|session| {
        live.iter().any(|run| run.session == session)
    });
    starting.retain(|id, _| live.iter().any(|run| run.id == *id && !run.ready));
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
        if runtime::pane(&run.tmux, &run.session).is_none() {
            // A dead pane that remain-on-exit keeps holds the session open.
            runtime::kill(&run.tmux);
            if tools::gone(db, &run.session, trace)? {
                continue;
            }
            // A sweep can free the disk the run exited on. It takes several ticks.
            if run.ready
                && !tools::spent(db, run.id)?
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
            let repair = if tools::spent(db, run.id)? {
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
                let repair = (!tools::spent(db, run.id)?).then_some(Repair {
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
    state::lift_pause(db)?;
    crate::cloud::tick(db, trace, kit)?;
    state::due(db, factory, &|worktree, branch| {
        runtime::kept_head(home, Path::new(worktree), branch)
    })?;
    overlap::tick(db, factory, home)?;
    crate::stacked::pushed(db, trace, home)?;
    tools::enter_queued(db, factory)?;
    state::disk_due(db, || room::measure(home).ok().map(|room| room.disk_free))?;
    memory::reclaim(db)?;
    lines.people(db, trace)?;
    perform(db, trace, home, commands)?;
    crate::keyboard::sweep(db, trace)?;
    let now: String = db.query_row("SELECT strftime('%Y-%m-%dT%H:%M:%SZ', 'now')", [], |row| {
        row.get(0)
    })?;
    // Before admission, so an investigator past its deadline never starts.
    for tmux in crate::consult::tick(db, trace)? {
        runtime::kill(&tmux);
    }
    // Before the outbox types, so a run between turns is held before its next prompt.
    for tmux in crate::spend::tick(db, trace, &now, &watched)? {
        runtime::kill(&tmux);
    }
    crate::plan_usage::probe::tick(db, factory, home)?;
    // Before admission, so a run's slow start never delays another run's Enter.
    entering.tick(db)?;
    // The last measurement of this tick, for the metrics.
    let mut last = None;
    let (promised, waiting) = loop {
        // Each pass reads the queue again, so an answer between two starts is one it sees.
        lines.people(db, trace)?;
        // Measured again after each start, since its clone and worktree take disk.
        let measured = OnceCell::new();
        let room = || measured.get_or_init(|| room::measure(home));
        let checking = |admission: &state::Admission| {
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
            runtime::mounted_orphan(home, repo, &name)
                .or_else(|| runtime::fetch_waits(home, repo, &name))
        };
        let pass = state::admissible(
            db,
            factory,
            trace.runner.as_deref(),
            share,
            room,
            &watched,
            &checking,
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
                // short of the tasks behind it, so it counts no waiting task.
                None => break (pass.promised, None),
            }
        }
        if crate::keep_busy::recheck(db, admission.task)? {
            continue;
        }
        if admission.kept {
            let kept = crate::kept::of(db, admission.task)?;
            if kept.is_some_and(|kept| runtime::pane(&kept.tmux, &kept.session).is_some()) {
                crate::kept::wake(db, admission.task, &admission.step)?;
                continue;
            }
            // Its pane died while it slept: the task resumes its session in a new process.
            crate::kept::stop(db, trace, admission.task, crate::kept::Stop::Pane, None)?;
        }
        if let Err(reason) = start(
            db,
            trace,
            trace.runner.as_deref(),
            home,
            scope,
            jailing,
            &admission,
            recipes,
            probes,
            kit,
            attaching,
        )? {
            state::block(db, trace, admission.task, "failed", &reason)?;
        }
    };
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
    if metrics::wants_room(last.is_some()) {
        let room = last.unwrap_or_else(|| room::measure(home));
        metrics::sample_room(db, share, &room, promised.memory, waiting);
    }
    // A marked run idle between turns has no turn end to wait for.
    for session in crate::hold::idle(db)? {
        if let Some(tmux) = tools::hold_idle(db, trace, &session)? {
            runtime::kill(&tmux);
        }
    }
    for tmux in tools::unwatched(db, factory, &watched)? {
        runtime::kill(&tmux);
    }
    for session in crate::preempt::idle(db)? {
        if let Some(tmux) = tools::preempt_idle(db, trace, &session, &watched)? {
            runtime::kill(&tmux);
        }
    }
    // Enter goes on a later tick, so the agent never reads it as part of the paste.
    while !runtime::stopping()
        && let Some(attempt) = state::attempt(db)?
    {
        let pasted = runtime::pane(&attempt.tmux, &attempt.session)
            .ok_or_else(|| "its pane is gone".to_owned())
            .and_then(|pane| runtime::paste(&pane, &attempt.text).map(|()| pane));
        match pasted {
            Ok(pane) => entering.pasted(attempt.outbox, pane, attempt.text, attempt.compact),
            Err(error) => eprintln!("priory daemon: typing into {}: {error}", attempt.tmux),
        }
    }
    Ok(())
}

/// Whether a person may be typing in the tmux session `name`: a client that can type is attached,
/// or tmux cannot tell. A read-only view, as Herdr opens by itself, protects nothing.
fn watched(name: &str) -> bool {
    runtime::clients(name).is_none_or(|clients| clients > 0)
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
    let promised = state::promised_with(db, factory, Some(run.task), crate::usage::memory)?;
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

/// Runs the action of the oldest task at a code step that does not wait for disk, once an
/// irreversible step's approval holds. An action that is not built yet blocks the task.
fn perform(
    db: &mut Connection,
    trace: &Trace,
    home: &Path,
    commands: &mut Vec<(i64, Script)>,
) -> Result<(), Error> {
    for due in state::actionable(db, &trace.factory.workflows)? {
        if !act(db, trace, home, commands, &due)? {
            break;
        }
    }
    Ok(())
}

/// Runs `due`'s action, or returns true when it waits, for disk to add its worktree back or for
/// the log to say this runner keeps it, so the next task's action may run.
fn act(
    db: &mut Connection,
    trace: &Trace,
    home: &Path,
    commands: &mut Vec<(i64, Script)>,
    due: &state::Due,
) -> Result<bool, Error> {
    // A code step's action is a start like a run's: this runner's filters hold it as they hold a run,
    // and it waits until the log says this runner keeps it.
    let filtered = state::filtered(db, trace.factory, trace.runner.as_deref(), due.task)?;
    if let Some(reason) = filtered.or(crate::person_claims::waits(db, due.task)?) {
        db.execute(
            "UPDATE tasks SET reason = ?2 WHERE id = ?1 AND reason IS NOT ?2",
            rusqlite::params![due.task, reason],
        )?;
        return Ok(true);
    }
    if let Some(me) = &trace.runner
        && runners::cleared(db, me, due.task)? != Some(true)
    {
        return Ok(true);
    }
    let factory = trace.factory;
    let step = factory.workflows[&due.workflow]
        .value
        .step(&due.step)
        .expect("actionable checked the step");
    // The sweep or a retirement removed the worktree; its branch still holds the work. Only
    // `open-pr` pushes from it and `run` works in it, so no other action waits for disk to add it back.
    if let Some(repo) = repo_of(factory, &due.trigger, due.repo.as_deref())
        && matches!(step.action.as_deref(), Some("open-pr" | "run"))
        && due
            .worktree
            .as_deref()
            .is_some_and(|worktree| !Path::new(worktree).exists())
    {
        match restore_worktree(
            db,
            trace.factory,
            home,
            repo,
            trace.runner.as_deref(),
            due.task,
        )? {
            Restored::Ready => {}
            Restored::Waits => return Ok(true),
            Restored::Failed(reason) => {
                state::block(db, trace, due.task, "blocked", &reason)?;
                return Ok(false);
            }
        }
    }
    let head = due
        .worktree
        .as_deref()
        .zip(due.branch.as_deref())
        .and_then(|(worktree, branch)| runtime::kept_head(home, Path::new(worktree), branch));
    if !tools::approved(db, due.task, step, head.as_deref())? {
        return Ok(false);
    }
    if step.effect == factory::Effect::Irreversible && (due.staged || factory.staged(&due.trigger))
    {
        let preview = preview(db, factory, due, step, head.as_deref())?;
        tools::staged(db, due.task, step, &preview)?;
        return Ok(false);
    }
    if crate::keep_busy::recheck(db, due.task)? {
        return Ok(true);
    }
    let done = match step.action.as_deref().unwrap_or_default() {
        "open-pr" => open_pr(db, factory, due, head.as_deref())?,
        "open-issue" => open_issue(db, factory, due)?,
        factory::OPEN_MEMORIES_PR => crate::memories::open_pull_request(
            db,
            factory,
            home,
            repo_of(factory, &due.trigger, due.repo.as_deref()),
        )?,
        "start-batch" => {
            start_batch(db, trace, due, step)?;
            return Ok(false);
        }
        "run" => {
            start_command(db, trace, home, due, step, commands)?;
            return Ok(false);
        }
        other => {
            let reason = format!("action {other} is not built yet");
            state::block(db, trace, due.task, "blocked", &reason)?;
            return Ok(false);
        }
    };
    tools::performed(db, due.task, &due.workflow, step, done, trace)?;
    Ok(false)
}

/// The task's worktree folder and branch name, `priory/<name>`: the branch it has, else
/// `<runner>-<task>` with runners, whose task ids overlap, else `<task>`.
fn worktree_name(db: &Connection, runner: Option<&str>, task: i64) -> rusqlite::Result<String> {
    let branch: Option<String> =
        db.query_row("SELECT branch FROM tasks WHERE id = ?1", [task], |row| {
            row.get(0)
        })?;
    Ok(
        match (
            branch
                .as_deref()
                .and_then(|branch| branch.strip_prefix("priory/")),
            runner,
        ) {
            (Some(name), _) => name.to_owned(),
            (None, Some(runner)) => format!("{runner}-{task}"),
            (None, None) => task.to_string(),
        },
    )
}

/// The branch of the task that `task` stacks on, while that task's stack has a pull request open
/// from it; once it merged, `task` starts from and lands on the default branch.
fn base_branch(db: &Connection, task: i64) -> rusqlite::Result<Option<String>> {
    db.query_row(
        "SELECT base.branch FROM tasks JOIN tasks AS base ON base.id = tasks.base_task
         WHERE tasks.id = ?1 AND EXISTS (SELECT 1 FROM pull_requests
           WHERE pull_requests.task = base.id AND pull_requests.branch = base.branch
           AND pull_requests.state = 'open')",
        [task],
        |row| row.get(0),
    )
    .optional()
}

/// The branch of the task that `task` stacks on, whatever its pull request's state, and the commits
/// `task` started from: its worktree's first one, and the parent's one it last followed.
fn parent_branch(db: &Connection, task: i64) -> rusqlite::Result<Option<(String, Vec<String>)>> {
    db.query_row(
        "SELECT base.branch, tasks.base_sha, tasks.parent_head
         FROM tasks JOIN tasks AS base ON base.id = tasks.base_task
         WHERE tasks.id = ?1 AND base.branch IS NOT NULL",
        [task],
        |row| {
            let commits: [Option<String>; 2] = [row.get(1)?, row.get(2)?];
            Ok((row.get(0)?, commits.into_iter().flatten().collect()))
        },
    )
    .optional()
}

/// Whether the branch of the task that `task` stacks on moved since the `waiting` moment recorded
/// it, before `task`'s first run: then `task` is held until a person answers its ask.
fn parent_moved(db: &mut Connection, home: &Path, task: i64) -> rusqlite::Result<bool> {
    let recorded: Option<(i64, String, String, Option<String>)> = db
        .query_row(
            "SELECT tasks.base_task, tasks.parent_branch, tasks.parent_head, parent.worktree
             FROM tasks JOIN tasks AS parent ON parent.id = tasks.base_task
             WHERE tasks.id = ?1 AND tasks.parent_head IS NOT NULL
             AND NOT EXISTS (SELECT 1 FROM runs WHERE runs.task = tasks.id)",
            [task],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .optional()?;
    let Some((parent, branch, was, worktree)) = recorded else {
        return Ok(false);
    };
    // A branch that is gone refuses the start when the worktree is added.
    let Some(now) = worktree
        .and_then(|worktree| runtime::kept_head(home, Path::new(&worktree), &branch))
        .filter(|now| *now != was)
    else {
        return Ok(false);
    };
    let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    crate::hold::parent_moved(&tx, task, parent, &branch, &was, &now)?;
    tx.commit()?;
    Ok(true)
}

/// Starts `due`'s batch and records the action in one transaction, so a crash between them never
/// creates its tasks twice.
fn start_batch(
    db: &mut Connection,
    trace: &Trace,
    due: &state::Due,
    step: &factory::Step,
) -> Result<(), Error> {
    let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let done = match crate::batch::start(&tx, due.task, trace.factory)? {
        Ok(()) => Done {
            status: "started",
            pull_request: None,
            commit: None,
            error: None,
            stdout: None,
            stack: Vec::new(),
        },
        Err(error) => failed(error),
    };
    tools::performed_in(&tx, due.task, &due.workflow, step, done, trace)?;
    tx.commit()?;
    Ok(())
}

/// Where a removed worktree stands once `restore_worktree` looked at it.
enum Restored {
    Ready,
    Waits,
    Failed(String),
}

fn set_reason(db: &Connection, task: i64, reason: &str) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE tasks SET reason = ?2 WHERE id = ?1 AND reason IS NOT ?2",
        rusqlite::params![task, reason],
    )
    .map(drop)
}

/// Adds back the worktree of `task`, which the sweep or a retirement removed, from its branch once
/// there is disk room; a task waiting for room says so in its reason.
fn restore_worktree(
    db: &Connection,
    factory: &Factory,
    home: &Path,
    repo: &str,
    runner: Option<&str>,
    task: i64,
) -> Result<Restored, Error> {
    // A resurrected task goes through the room check, which a code step otherwise skips.
    let waits = match room::measure(home) {
        Err(error) => Some(format!(
            "{}: cannot measure it: {error}",
            crate::room::RESTORES
        )),
        Ok(room) if crate::room::short_of_disk(&room) => Some(crate::room::RESTORES.to_owned()),
        Ok(_) => None,
    };
    let name = worktree_name(db, runner, task)?;
    let waits = waits.or_else(|| runtime::fetch_waits(home, repo, &name));
    if let Some(reason) = waits {
        set_reason(db, task, &reason)?;
        return Ok(Restored::Waits);
    }
    match runtime::worktree(
        home,
        repo,
        &name,
        None,
        factory.trust_worktrees(),
        factory.cloud_repo(repo),
    ) {
        Ok((worktree, _, added)) => {
            state::set_base(db, task, added.base(), factory.trust_worktrees())?;
            db.execute(
                "UPDATE tasks SET reason = NULL WHERE id = ?1
                 AND (substr(reason, 1, length(?2)) = ?2 OR substr(reason, 1, length(?3)) = ?3
                      OR substr(reason, 1, length(?4)) = ?4)",
                rusqlite::params![
                    task,
                    crate::room::RESTORES,
                    runtime::FETCH_WAITS,
                    runtime::ORPHAN_WAITS
                ],
            )?;
            // The code step needs no resume; the task's next run starts it first.
            let resume = factory.recipe(repo, factory::Moment::Resume);
            if let (runtime::Added::Restored, Some(recipe)) = (&added, resume) {
                crate::recipe::owe(
                    db,
                    factory,
                    task,
                    factory::Moment::Resume,
                    &worktree,
                    recipe,
                )?;
            }
        }
        Err(reason) if runtime::waits(&reason) => {
            set_reason(db, task, &reason)?;
            return Ok(Restored::Waits);
        }
        Err(reason) => return Ok(Restored::Failed(reason)),
    }
    db.execute("UPDATE tasks SET retired = NULL WHERE id = ?1", [task])?;
    Ok(Restored::Ready)
}

/// Stores the task's `run` action, then starts its command with `sh -c` in the task's worktree, or
/// the factory folder when it has none, bounded by the step's `timeout` or `command_timeout`.
fn start_command(
    db: &mut Connection,
    trace: &Trace,
    home: &Path,
    due: &state::Due,
    step: &factory::Step,
    commands: &mut Vec<(i64, Script)>,
) -> Result<(), Error> {
    let factory = trace.factory;
    let id = tools::launched(db, due.task, step)?;
    let folder = std::path::absolute(&factory.dir)?;
    let dir = due.worktree.as_deref().map(Path::new).unwrap_or(&folder);
    let env = match crate::secrets::command_env(
        home,
        factory,
        due.task,
        &format!("step {}", step.id),
        step.secrets.as_deref(),
        repo_of(factory, &due.trigger, due.repo.as_deref()),
    ) {
        Ok(env) => env,
        Err(error) => {
            tools::ran(db, trace, id, &format!("cannot start: {error}"), "", "")?;
            return Ok(());
        }
    };
    let run = step.run.as_deref().unwrap_or_default();
    let argv = ["sh", "-c", run, "sh"];
    let (out, err) = outputs_of(home, id);
    let timeout = step.timeout.unwrap_or(factory.command_timeout());
    match script::spawn_held(&argv, &env, dir, &out, &err, timeout) {
        Ok(mut child) => {
            state::command_spawned(db, id, child.pid(), memory::start_time(child.pid()))?;
            child.release();
            commands.push((id, child));
        }
        Err(error) => tools::ran(db, trace, id, &format!("cannot start: {error}"), "", "")?,
    }
    Ok(())
}

/// Starts the command of each answer stored to run it, in the folder it was asked with, bounded by
/// its step's `timeout` or `command_timeout`. Its argv is exec'd, never parsed by a shell.
fn start_answers(
    db: &mut Connection,
    trace: &Trace,
    home: &Path,
    commands: &mut Vec<(i64, Script)>,
) -> Result<(), Error> {
    for (id, task, stored) in state::unstarted_answers(db)? {
        let ran: crate::command::Command =
            serde_json::from_str(&stored).expect("a stored command parses");
        // A cancel or a revive between the answer and this tick leaves it unwanted: it never starts.
        if !state::command_wanted(db, id)? {
            tools::ran(db, trace, id, "not started: the task moved on", "", "")?;
            continue;
        }
        if ran.target == crate::command::WORKTREE && !ran.dir.exists() {
            let (trigger, repo): (String, Option<String>) = db.query_row(
                "SELECT trigger, repo FROM tasks WHERE id = ?1",
                [task],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )?;
            let restored = match repo_of(trace.factory, &trigger, repo.as_deref()) {
                Some(repo) => {
                    restore_worktree(db, trace.factory, home, repo, trace.runner.as_deref(), task)?
                }
                None => Restored::Failed(format!("task {task} names no repo")),
            };
            match restored {
                Restored::Ready => {}
                Restored::Waits => continue,
                Restored::Failed(reason) => {
                    tools::ran(db, trace, id, &format!("cannot start: {reason}"), "", "")?;
                    continue;
                }
            }
        }
        let env = match answer_env(db, trace.factory, home, id, task)? {
            Ok(env) => env,
            Err(error) => {
                tools::ran(db, trace, id, &format!("cannot start: {error}"), "", "")?;
                continue;
            }
        };
        let program = ran.program();
        let argv: Vec<&str> = std::iter::once(program.as_str())
            .chain(ran.argv[1..].iter().map(String::as_str))
            .collect();
        let (out, err) = outputs_of(home, id);
        let timeout = ran
            .timeout
            .map_or_else(|| trace.factory.command_timeout(), Duration::from_secs);
        match script::spawn_held(&argv, &env, &ran.dir, &out, &err, timeout) {
            Ok(mut child) => {
                state::command_spawned(db, id, child.pid(), memory::start_time(child.pid()))?;
                child.release();
                commands.push((id, child));
            }
            Err(error) => tools::ran(db, trace, id, &format!("cannot start: {error}"), "", "")?,
        }
    }
    Ok(())
}

/// The environment of answer `id`'s command: the secrets the agent whose run asked it names, for
/// the task's repository.
fn answer_env(
    db: &Connection,
    factory: &Factory,
    home: &Path,
    id: i64,
    task: i64,
) -> Result<Result<script::Env, String>, Error> {
    let (trigger, repo, agent): (String, Option<String>, Option<String>) = db.query_row(
        "SELECT t.trigger, t.repo, r.agent FROM actions a JOIN tasks t ON t.id = a.task
         LEFT JOIN asks k ON k.id = a.ask LEFT JOIN runs r ON r.id = k.run WHERE a.id = ?1",
        [id],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )?;
    let named = agent
        .as_deref()
        .and_then(|agent| factory.agents.get(agent))
        .and_then(|agent| agent.value.secrets.as_deref());
    let who = format!("the command of answer {id}");
    let repo = repo_of(factory, &trigger, repo.as_deref());
    Ok(crate::secrets::command_env(
        home, factory, task, &who, named, repo,
    ))
}

/// Where `run` action `id` writes its stdout and its stderr.
fn outputs_of(home: &Path, id: i64) -> (std::path::PathBuf, std::path::PathBuf) {
    let dir = home.join("actions");
    (dir.join(format!("{id}.out")), dir.join(format!("{id}.err")))
}

/// Records each `run` command that ended and moves its task. A command whose task left its step, as
/// a cancel does, is killed. Returns the commands still running.
fn run_commands(
    db: &mut Connection,
    trace: &Trace,
    home: &Path,
    commands: Vec<(i64, Script)>,
) -> Result<Vec<(i64, Script)>, Error> {
    let mut still = Vec::new();
    for (id, mut command) in commands {
        if !state::command_wanted(db, id)? {
            script::kill(command.pid());
        }
        match command.poll() {
            Some((status, stdout)) => {
                let stderr = script::collect(&outputs_of(home, id).1);
                tools::ran(db, trace, id, &status, &stdout, &stderr)?;
            }
            None => still.push((id, command)),
        }
    }
    Ok(still)
}

/// Pushes each branch of the task's stack, bottom first, and opens or reuses its pull request on
/// the one below, titled and described by its latest result. The top branch is the task's own, at
/// `commit`, which its approval covers; each lower one must be below it.
fn open_pr(
    db: &Connection,
    factory: &Factory,
    due: &state::Due,
    commit: Option<&str>,
) -> Result<Done, Error> {
    let described = state::last_result(db, due.task)?;
    let repo = repo_of(factory, &due.trigger, due.repo.as_deref());
    let opened = match (repo, due.worktree.as_deref().zip(commit), described) {
        (None, ..) => Err(format!("task {} names no repo", due.task)),
        (_, None, _) => Err("the task's branch has no commit yet".to_owned()),
        (.., None) => Err("no result describes the pull request".to_owned()),
        (
            Some(repo),
            Some((worktree, commit)),
            Some(state::Described {
                summary,
                evidence,
                branches,
            }),
        ) => {
            let own = due
                .branch
                .as_deref()
                .expect("a commit comes from the branch");
            if let Some((merged, opened_at)) = merged_pull_request(db, due.task, own)? {
                return Ok(match opened_at.as_deref() == Some(commit) {
                    true => Done {
                        status: "opened",
                        pull_request: None,
                        commit: Some(commit.to_owned()),
                        error: None,
                        stdout: None,
                        stack: Vec::new(),
                    },
                    false => failed(format!(
                        "{merged} from {own} merged: make the change in a new pull request from the default branch"
                    )),
                });
            }
            let branches = branches.unwrap_or_else(|| vec![own.to_owned()]);
            let cap = factory.workflows[&due.workflow].value.max_prs;
            if let Some(cap) = cap.filter(|cap| branches.len() > cap.get()) {
                return Ok(failed(format!(
                    "the stack has {} branches, past max_prs = {cap} of workflow {}",
                    branches.len(),
                    due.workflow
                )));
            }
            let (title, body) = titled(&summary, evidence.as_deref());
            let body = with_evidence(db, factory, due.task, body)?;
            let base = base_branch(db, due.task)?;
            let stack = Stack {
                branches: &branches,
                base: base.as_deref(),
            };
            let worktree = Path::new(worktree);
            factory
                .private()
                .map_or(Ok(()), |private| {
                    crate::private::screen_stack(
                        private, worktree, repo, commit, stack.base, title, &body,
                    )
                })
                .and_then(|()| open_stack(worktree, repo, &stack, commit, title, &body))
        }
    };
    Ok(match opened {
        Ok(stack) => Done {
            status: "opened",
            pull_request: stack.last().map(|pull| pull.resource.clone()),
            commit: commit.map(str::to_owned),
            error: None,
            stdout: None,
            stack,
        },
        Err(error) => failed(error),
    })
}

/// The merged pull request of `task` from `branch`, and the commit `open-pr` opened it at: a reopen
/// after its merge may reply on it, but never push to its branch or open it again.
fn merged_pull_request(
    db: &Connection,
    task: i64,
    branch: &str,
) -> rusqlite::Result<Option<(String, Option<String>)>> {
    db.query_row(
        "SELECT resource, (SELECT commit_sha FROM actions WHERE task = ?1
           AND pull_request = pull_requests.resource AND status = 'opened' ORDER BY id DESC LIMIT 1)
         FROM pull_requests WHERE task = ?1 AND branch = ?2 AND state = 'merged'
         ORDER BY rowid DESC LIMIT 1",
        rusqlite::params![task, branch],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
    .optional()
}

/// The title and body of the pull request or issue a result describes: the first line of its
/// summary, then the summary and its evidence.
fn titled<'s>(summary: &'s str, evidence: Option<&str>) -> (&'s str, String) {
    let title = summary.lines().next().unwrap_or_default();
    let body = match evidence {
        Some(evidence) => format!("{summary}\n\n{evidence}"),
        None => summary.to_owned(),
    };
    (title, body)
}

/// `body` with the task's Evidence section after it, when the task has items to list.
fn with_evidence(
    db: &Connection,
    factory: &Factory,
    task: i64,
    body: String,
) -> Result<String, Error> {
    let url = factory.serve().and_then(|serve| serve.url.as_deref());
    Ok(match crate::evidence::section(db, task, url)? {
        Some(section) => format!("{body}\n\n{section}"),
        None => body,
    })
}

/// What the irreversible code step `step` of a staged task would do, without doing it: the pull
/// requests or issue it would open with their title and body, or the command it would run.
fn preview(
    db: &Connection,
    factory: &Factory,
    due: &state::Due,
    step: &factory::Step,
    commit: Option<&str>,
) -> Result<String, Error> {
    let action = step.action.as_deref().unwrap_or_default();
    let repo = repo_of(factory, &due.trigger, due.repo.as_deref());
    let described = state::last_result(db, due.task)?;
    let text = match (action, repo, described) {
        ("run", ..) => format!("would run: {}", step.run.as_deref().unwrap_or_default()),
        ("open-pr" | "open-issue", None, _) => {
            format!("would fail: task {} names no repo", due.task)
        }
        ("open-pr" | "open-issue", _, None) => {
            "would fail: no result describes what it opens".to_owned()
        }
        ("open-pr" | "open-issue", Some(repo), Some(described)) => {
            let (title, body) = titled(&described.summary, described.evidence.as_deref());
            let body = match action {
                "open-pr" => with_evidence(db, factory, due.task, body)?,
                _ => body,
            };
            let mut lines = Vec::new();
            if action == "open-issue" {
                lines.push(format!("would open an issue on {repo}"));
            } else {
                let own = due.branch.clone().unwrap_or_default();
                let branches = described.branches.unwrap_or_else(|| vec![own]);
                let mut below = match base_branch(db, due.task)? {
                    Some(base) => base,
                    None => due
                        .worktree
                        .as_deref()
                        .and_then(|worktree| runtime::default_branch(Path::new(worktree)).ok())
                        .unwrap_or_else(|| "the default branch".to_owned()),
                };
                for branch in branches {
                    lines.push(format!(
                        "would open a pull request on {repo} from {branch} into {below}"
                    ));
                    below = branch;
                }
                lines.push(format!("at: {}", commit.unwrap_or("no commit yet")));
            }
            lines.push(format!("title: {title}"));
            lines.push(format!("body:\n{body}"));
            lines.join("\n")
        }
        (other, ..) => format!("would run the {other} action"),
    };
    Ok(text)
}

pub(crate) fn failed(error: String) -> Done {
    Done {
        status: "failed",
        pull_request: None,
        commit: None,
        error: Some(error),
        stdout: None,
        stack: Vec::new(),
    }
}

/// The branches of a task's stack, bottom first, and the branch its bottom one is based on, when
/// not the default one.
struct Stack<'a> {
    branches: &'a [String],
    base: Option<&'a str>,
}

/// Opens the pull request of each of the stack's branches, bottom first, each on the one below.
fn open_stack(
    worktree: &Path,
    repo: &str,
    stack: &Stack,
    commit: &str,
    title: &str,
    body: &str,
) -> Result<Vec<tools::Stacked>, String> {
    let branches = stack.branches;
    let mut opened: Vec<tools::Stacked> = Vec::new();
    for (at, branch) in branches.iter().enumerate() {
        let head = match at + 1 == branches.len() {
            true => commit.to_owned(),
            false => {
                let above = || format!("branch {branch} is not below the approved commit {commit}");
                let head = runtime::head(worktree, branch).ok_or_else(above)?;
                if !runtime::is_ancestor(worktree, &head, commit)? {
                    return Err(above());
                }
                head
            }
        };
        let title = match branches.len() {
            1 => title.to_owned(),
            count => format!("{title} ({} of {count})", at + 1),
        };
        let below = opened
            .last()
            .map(|pull| pull.branch.as_str())
            .or(stack.base);
        let (number, base) =
            runtime::open_pull_request(worktree, repo, branch, &head, below, &title, body)?;
        opened.push(tools::Stacked {
            resource: route::pull_request(repo, number),
            branch: branch.clone(),
            base,
        });
    }
    Ok(opened)
}

/// Opens an issue on the task's repository, titled and described by its latest result.
fn open_issue(db: &Connection, factory: &Factory, due: &state::Due) -> Result<Done, Error> {
    let opened = match (
        repo_of(factory, &due.trigger, due.repo.as_deref()),
        state::last_result(db, due.task)?,
    ) {
        (None, _) => Err(format!("task {} names no repo", due.task)),
        (_, None) => Err("no result describes the issue".to_owned()),
        (
            Some(repo),
            Some(state::Described {
                summary, evidence, ..
            }),
        ) => {
            let (title, body) = titled(&summary, evidence.as_deref());
            let source: String = db.query_row(
                "SELECT source FROM tasks WHERE id = ?1",
                [due.task],
                |row| row.get(0),
            )?;
            let mark = format!("Filed by Priory for event {source}.");
            runtime::open_issue(repo, title, &body, &mark)
        }
    };
    Ok(match opened {
        Ok(_) => Done {
            status: "opened",
            pull_request: None,
            commit: None,
            error: None,
            stdout: None,
            stack: Vec::new(),
        },
        Err(error) => failed(error),
    })
}

/// The workflow whose sandbox a run of `task` starts in: its own, or, for a lead or an investigator
/// task, that of the task it serves, since its prompt holds that task's agent's words. The inner
/// error blocks the task: a helper whose served task is unknown never starts unjailed.
fn jailing_workflow(db: &Connection, helper: i64) -> rusqlite::Result<Result<String, String>> {
    let mut task = helper;
    loop {
        let served: Option<(Option<i64>, bool)> = db
            .query_row(
                "SELECT task, 1 FROM consults WHERE investigation = ?1
                 UNION ALL
                 SELECT CASE json_type(inbox.data, '$.task')
                   WHEN 'integer' THEN json_extract(inbox.data, '$.task') END, 0
                 FROM tasks JOIN inbox ON inbox.id = tasks.source
                 WHERE tasks.id = ?1 AND tasks.trigger = ?2 AND inbox.type = 'priory.ask.routed'",
                rusqlite::params![task, tools::LEAD_TRIGGER],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        match served {
            // A person's consult serves no task: its investigator starts in its own workflow's.
            None | Some((None, true)) => break,
            // A served task is inserted before its helper, so each step goes to a lower id and ends.
            Some((Some(served), _)) if served < task => task = served,
            Some(_) => {
                return Ok(Err(format!(
                    "task {helper} serves a task its routed ask does not name, so its sandbox is unknown"
                )));
            }
        }
    }
    let workflow = db
        .query_row("SELECT workflow FROM tasks WHERE id = ?1", [task], |row| {
            row.get(0)
        })
        .optional()?;
    Ok(workflow.ok_or(format!(
        "task {helper} serves task {task}, which is gone, so its sandbox is unknown"
    )))
}

/// Whether the kept run `held` started with the kit a new run of its agent would get now.
fn kept_kit(
    db: &Connection,
    factory: &Factory,
    kit: crate::kit::Current<'_>,
    held: &crate::kept::Held,
) -> rusqlite::Result<bool> {
    let agent = held
        .agent
        .as_ref()
        .and_then(|name| factory.agents.get(name));
    let candidates = crate::memories::layer(db, Some(held.task))?;
    let step = factory
        .workflows
        .get(&held.workflow)
        .and_then(|workflow| workflow.value.step(&held.step));
    let named = agent.and_then(|agent| match step {
        Some(step) => step.named_skills(&agent.value),
        None => agent.value.skills.as_deref(),
    });
    let sources = crate::kit::sources(factory, kit, &candidates, named);
    Ok(sources.hash() == held.kit_hash)
}

/// Starts a run for `admission`. The outer error stops the daemon; the inner one blocks the task.
#[allow(clippy::too_many_arguments)]
fn start(
    db: &mut Connection,
    trace: &crate::trace::Trace,
    runner: Option<&str>,
    home: &Path,
    scope: &[String],
    jailing: &Result<(), String>,
    admission: &Admission,
    recipes: &mut crate::recipe::Running,
    probes: &mut crate::connectors::Probes,
    kit: crate::kit::Current<'_>,
    attaching: &mut Vec<crate::attach::Attaching>,
) -> Result<Result<(), String>, Error> {
    let factory = trace.factory;
    let step = factory.workflows[&admission.workflow]
        .value
        .step(&admission.step)
        .expect("admissible checked the step");
    let jailed_by = match jailing_workflow(db, admission.task)? {
        Ok(workflow) => workflow,
        Err(reason) => return Ok(Err(reason)),
    };
    // A helper whose served workflow is gone cannot tell whether that workflow was jailed.
    if !factory.workflows.contains_key(&jailed_by) {
        return Ok(Err(format!(
            "task {} serves a task of workflow {jailed_by}, which the factory no longer has",
            admission.task
        )));
    }
    let sandbox = factory.sandbox_of(&jailed_by);
    if let (Some((name, _)), Err(why)) = (sandbox, jailing) {
        return Ok(Err(format!(
            "workflow {jailed_by} needs sandbox {name}, and this runner cannot start bubblewrap: {why}"
        )));
    }
    let jail = sandbox.map(|(_, sandbox)| priory_runtime::jail::Jail {
        read: sandbox.read.clone(),
        write: sandbox.write.clone(),
        env: sandbox.env.clone(),
    });
    let speaker = match &step.debate {
        Some(debate) => Some(crate::debate::speaker_of(db, admission.task, step, debate)?),
        None => None,
    };
    let Some((name, agent)) = speaker
        .as_ref()
        .or(step.agent.as_ref())
        .and_then(|name| Some((name, factory.agents.get(name)?)))
    else {
        return Ok(Err(format!("step {} names no known agent", step.id)));
    };
    let candidates = crate::memories::layer(db, Some(admission.task))?;
    let named = step.named_skills(&agent.value);
    let sources = crate::kit::sources(factory, kit, &candidates, named);
    for skill in &sources.missing {
        let held = match sources.commit {
            Some(commit) => format!(
                "which neither the factory nor kit commit {} holds",
                &commit[..commit.len().min(12)]
            ),
            None => "which the factory does not hold, and this runner has no kit commit yet".into(),
        };
        eprintln!("priory daemon: agent {name} names skill {skill}, {held}");
    }
    let repo = repo_of(factory, &admission.trigger, admission.repo.as_deref());
    let consulted = admission.trigger == crate::consult::TRIGGER;
    let (worktree, branch, head, base) = if consulted {
        match runtime::consult_folder(home, admission.task) {
            Ok(folder) => (folder, None, None, None),
            Err(reason) => return Ok(Err(reason)),
        }
    } else {
        let Some(repo) = repo else {
            return Ok(Err(format!("task {} names no repo", admission.task)));
        };
        match worktree_of(db, trace, runner, home, admission, recipes, repo)? {
            Ok(Some(Worktree { path, branch, base })) => {
                let head = runtime::head(&path, &branch);
                (path, Some(branch), head, base)
            }
            Ok(None) => return Ok(Ok(())),
            Err(reason) => return Ok(Err(reason)),
        }
    };
    if !tools::approved(db, admission.task, step, head.as_deref())? {
        return Ok(Ok(()));
    }
    let staged = admission.staged || factory.staged(&admission.trigger);
    if crate::cloud::is_cloud(&agent.value) {
        let (Some(repo), Some(branch)) = (repo, branch) else {
            return Ok(Err(format!(
                "step {} runs in no worktree, and a cloud run needs one",
                step.id
            )));
        };
        if state::replaying(db)? {
            return Ok(Err(format!(
                "a replay starts no cloud session, and step {} needs one",
                step.id
            )));
        }
        if staged {
            return Ok(Err(format!(
                "staged: step {} pushes the task's branch to GitHub, so its cloud run did not start",
                step.id
            )));
        }
        if !factory.cloud_repo(repo) {
            return Ok(Err(format!(
                "a cloud run pushes {branch} to GitHub before a person approves it, so it needs [repos.\"{repo}\"] cloud = true in factory.toml"
            )));
        }
        let reused = crate::cloud::reused(db, admission.task, &step.id, name)?;
        if reused.is_none()
            && let Some(reason) = crate::cloud::spent(db, factory, admission.task)?
        {
            return Ok(Err(reason));
        }
        if let Some((sandbox, _)) = sandbox {
            return Ok(Err(format!(
                "workflow {jailed_by} needs sandbox {sandbox}, and a cloud run cannot be jailed"
            )));
        }
        let head = match priory_runtime::cloud::clean_head(&worktree, &branch) {
            Ok(head) => head,
            Err(reason) if runtime::timed_out(&reason) => {
                return Ok(crate::cloud::slow(admission.task, &reason));
            }
            Err(reason) => return Ok(Err(reason)),
        };
        if let Some((parent, started)) = parent_branch(db, admission.task)? {
            match priory_runtime::cloud::holds_unpushed(&worktree, &head, &parent, &started) {
                Ok(false) => {}
                Ok(true) => {
                    return Ok(Err(format!(
                        "{branch} holds commits of {parent} that are not on origin, and a cloud run would push them. Push them to {parent}, or rebase {branch} onto a branch that is on origin, then resume the task"
                    )));
                }
                Err(reason) if runtime::timed_out(&reason) => {
                    return Ok(crate::cloud::slow(admission.task, &reason));
                }
                Err(reason) => return Ok(Err(reason)),
            }
        }
        crate::cloud::checked(admission.task);
        // Preparing the worktree takes time, in which a filter's window can open or a person claim the key.
        if state::filtered(db, factory, runner, admission.task)?.is_some()
            || crate::person_claims::waits(db, admission.task)?.is_some()
        {
            return Ok(Ok(()));
        }
        let session = uuid::Uuid::new_v4().to_string();
        let definition = definition(factory, &agent.value, &sources).to_string();
        let run = state::start(
            db,
            &NewRun {
                task: admission.task,
                step: &step.id,
                agent: name,
                tmux: &crate::cloud::tmux(admission.task),
                session: &session,
                repo: Some(repo),
                branch: Some(&branch),
                worktree: &worktree.to_string_lossy(),
                prompt: None,
                ending: &tools::ending(step),
                shared: false,
                definition: &definition,
                changed: None,
                lanes: factory.lanes(),
                kit_hash: sources.hash().as_deref(),
                kit_commit: sources.commit,
                debate: None,
                memories_commit: sources.memories_commit,
                harness: agent.value.harness.name(),
                resumes: false,
                sandbox: None,
                checkout: None,
                instructions: None,
                review: None,
            },
        )?;
        // `claude --cloud` shows Claude's trust dialog in a folder it does not trust.
        if factory.trust_worktrees() && factory.names_repo(repo) {
            let grants = priory_runtime::trust::grant_cloud(home, repo);
            let tx = db.transaction()?;
            for grant in &grants {
                crate::trace::trusted(&tx, trace, run, crate::cloud::HARNESS, grant, None)?;
            }
            tx.commit()?;
        }
        let private = factory.private().cloned();
        let screen = {
            let (worktree, repo) = (worktree.clone(), repo.to_owned());
            let head = head.clone();
            move || match private {
                Some(private) => {
                    crate::private::screen_push(&private, &worktree, &repo, &head, base.as_deref())
                }
                None => Ok(()),
            }
        };
        let start = priory_runtime::cloud::Start {
            tmux: crate::cloud::tmux(admission.task),
            home: home.to_path_buf(),
            repo: repo.to_owned(),
            worktree,
            branch,
            head,
            prompt: factory.prompt(&agent.value),
            session: reused,
            env: crate::secrets::daemon_env(factory),
        };
        let gateway = factory.cloud_gateway().is_some();
        crate::cloud::dispatch(
            db,
            step,
            run,
            admission.task,
            &session,
            start,
            gateway,
            screen,
        )?;
        return Ok(Ok(()));
    }
    let turn = match &step.debate {
        Some(debate) => Some(crate::debate::turn(
            db,
            admission.task,
            step,
            debate,
            head.as_deref(),
        )?),
        None => None,
    };
    let servers = match servers(name, &agent.value, &worktree) {
        Ok(servers) => servers,
        Err(reason) => return Ok(Err(reason)),
    };
    // A staged irreversible run holds the `[staged]` secrets in place of its agent's own.
    let staged_secrets = factory
        .staged_secrets()
        .filter(|_| staged && step.effect == factory::Effect::Irreversible);
    let confined = staged_secrets.is_some();
    let resolved = match staged_secrets {
        Some(named) => crate::secrets::resolve(factory, "staged", Some(named), repo),
        None => crate::secrets::resolve(
            factory,
            &format!("agent {name}"),
            agent.value.secrets.as_deref(),
            repo,
        ),
    };
    let secrets = match resolved {
        Ok(secrets) => secrets,
        Err(reason) => return Ok(Err(reason)),
    };
    if !servers.connectors.is_empty() {
        let connectors = &agent.value.connectors;
        let env = crate::secrets::daemon_env(factory);
        match probes.before_run(admission.task, name, connectors, &worktree, &env) {
            crate::connectors::Before::Go => {}
            crate::connectors::Before::Waits => {
                db.execute(
                    "UPDATE tasks SET reason = ?2 WHERE id = ?1 AND reason IS NOT ?2",
                    rusqlite::params![admission.task, crate::connectors::CHECKING],
                )?;
                return Ok(Ok(()));
            }
            crate::connectors::Before::Blocked(reason) => return Ok(Err(reason)),
        }
    }
    // Preparing the worktree takes time, in which a filter's window can open or a person claim the key.
    if state::filtered(db, factory, runner, admission.task)?.is_some()
        || crate::person_claims::waits(db, admission.task)?.is_some()
    {
        return Ok(Ok(()));
    }
    let detached = step.checkout == factory::Checkout::Detached;
    // A run in a detached checkout reads the change afresh, never another run's conversation.
    let shared = matches!(agent.value.session, Session::Shared) && !detached;
    let resumed = match &turn {
        Some(turn) => turn.resume.clone(),
        None if detached => None,
        None if shared => state::shared(db, name)?,
        None => state::resumable(db, admission.task, name)?,
    };
    let definition = definition(factory, &agent.value, &sources);
    let changed = match &resumed {
        Some(session) if shared => {
            state::definition(db, session)?.and_then(|stored| changed(&stored, &definition))
        }
        _ => None,
    };
    let fresh = changed.is_some() && agent.value.on_change == OnChange::Fresh;
    let resumed = resumed.filter(|_| !fresh);
    let resume = match (&resumed, &agent.value.harness) {
        (Some(session), Harness::Codex) => state::thread(db, session)?,
        (Some(session), Harness::ClaudeCode | Harness::ClaudeCloud) => {
            (state::thread(db, session)?.is_none()).then(|| session.clone())
        }
        (None, _) => None,
    };
    // A session the harness cannot resume, such as one of another harness, starts again.
    let session = resumed
        .filter(|_| resume.is_some())
        .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    let tmux = format!("priory-{}", admission.task);
    let review = match (detached, head.as_deref()) {
        (false, _) => None,
        (true, None) => {
            return Ok(Err(format!(
                "step {} checks out the head of {}, which Priory cannot read",
                step.id,
                branch.as_deref().unwrap_or("no branch")
            )));
        }
        (true, Some(head)) => Some(review(db, admission.task, &worktree, head)?),
    };
    let prompt = match &turn {
        Some(turn) => turn.prompt.clone(),
        None => tools::step_prompt(step),
    };
    let instructions = match detached {
        true => {
            let tx = db.transaction()?;
            Some(tools::entry_prompt(&tx, admission.task, step)?)
        }
        false => None,
    };
    let checkout = match (head.as_deref().filter(|_| detached), repo) {
        (Some(head), Some(repo)) => match runtime::checkout(home, repo, &session, head) {
            Ok(path) => Some(path),
            Err(reason) => {
                return Ok(Err(format!(
                    "step {} cannot check out {head}: {reason}",
                    step.id
                )));
            }
        },
        _ => None,
    };
    let run = state::start(
        db,
        &NewRun {
            task: admission.task,
            step: &step.id,
            agent: name,
            tmux: &tmux,
            session: &session,
            repo,
            branch: branch.as_deref(),
            worktree: &worktree.to_string_lossy(),
            prompt: (admission.fresh || turn.is_some()).then_some(prompt.as_str()),
            ending: &tools::ending(step),
            shared,
            definition: &definition.to_string(),
            changed: changed.filter(|_| resume.is_some()).as_deref(),
            lanes: factory.lanes(),
            kit_hash: sources.hash().as_deref(),
            kit_commit: sources.commit,
            debate: turn.as_ref().map(|turn| turn.debate),
            memories_commit: sources.memories_commit,
            harness: agent.value.harness.name(),
            resumes: resume.is_some(),
            sandbox: sandbox.map(|(name, _)| name),
            checkout: checkout.as_deref().and_then(Path::to_str),
            instructions: instructions.as_deref(),
            review: review.as_deref(),
        },
    )?;
    let dir = checkout.as_deref().unwrap_or(&worktree);
    // The new run is the task's only live one, so a session of this name is an ended run's agent.
    runtime::kill(&tmux);
    let first = match agent.value.harness {
        Harness::Codex => state::claim(db, run)?.map(|text| runtime::typable(&text)),
        Harness::ClaudeCode | Harness::ClaudeCloud => None,
    };
    // The agent reaches the factory's own scripts, such as a starter's `bin/`, through this.
    let factory_dir = format!(
        "PRIORY_FACTORY={}",
        std::path::absolute(&factory.dir)?.display()
    );
    let env: Vec<String> = factory
        .otlp()
        .map(|_| {
            let ids = format!("priory.task.id={},priory.run.id={run}", admission.task);
            match std::env::var("OTEL_RESOURCE_ATTRIBUTES") {
                Ok(own) if !own.is_empty() => format!("OTEL_RESOURCE_ATTRIBUTES={own},{ids}"),
                _ => format!("OTEL_RESOURCE_ATTRIBUTES={ids}"),
            }
        })
        .into_iter()
        .chain(guard_env(factory))
        .chain(crate::todo::connectors_env(db)?)
        .chain(crate::gauge::env(&agent.value))
        .chain(servers_env(&agent.value, &servers))
        .chain(std::iter::once(factory_dir))
        .chain(
            checkout
                .is_some()
                .then(|| "PRIORY_CHECKOUT=detached".to_owned()),
        )
        .chain(
            (staged && step.effect == factory::Effect::Irreversible)
                .then(|| "PRIORY_STAGED=1".to_owned()),
        )
        .collect();
    let mut trust = false;
    let mut direnv = None;
    if factory.trust_worktrees() {
        let grants = match repo.filter(|_| !consulted) {
            None => priory_runtime::trust::grant_consult(harness(&agent.value.harness), home, dir),
            Some(repo) if factory.names_repo(repo) => {
                priory_runtime::trust::grant(harness(&agent.value.harness), home, repo, dir)
            }
            Some(repo) => vec![priory_runtime::trust::Grant {
                path: worktree.clone(),
                file: std::path::PathBuf::new(),
                outcome: priory_runtime::trust::Outcome::Refused,
                why: Some(format!("the factory does not name {repo}")),
            }],
        };
        let tx = db.transaction()?;
        for grant in &grants {
            crate::trace::trusted(&tx, trace, run, agent.value.harness.name(), grant, None)?;
        }
        tx.commit()?;
        trust = grants.iter().any(|grant| {
            use priory_runtime::trust::Outcome;
            matches!(grant.outcome, Outcome::Granted | Outcome::Present)
        });
        // direnv's grant names the task's worktree, so a detached checkout loads no `.envrc`.
        if let Some(repo) = repo.filter(|repo| !consulted && factory.names_repo(repo))
            && checkout.is_none()
        {
            let folder = priory_runtime::trust::direnv_folder(home, &session);
            let base = state::root_base(db, admission.task)?;
            let grants =
                priory_runtime::trust::direnv(home, repo, &worktree, base.as_deref(), &folder);
            let tx = db.transaction()?;
            for grant in &grants {
                crate::trace::trusted(&tx, trace, run, "direnv", grant, None)?;
            }
            if let Some(why) = grants.iter().find_map(|grant| grant.why.as_deref()) {
                state::without_envrc(&tx, admission.task, why)?;
            }
            tx.commit()?;
            if grants
                .iter()
                .any(|grant| grant.outcome == priory_runtime::trust::Outcome::Granted)
            {
                state::direnv(db, run, 1)?;
                direnv = Some(folder);
            }
        }
    }
    let started = Started {
        name,
        tmux: &tmux,
        dir,
        session: &session,
        resume: resume.as_deref(),
        prompt: first.as_deref(),
        debate: turn.is_some(),
        gives_up: factory.give_up_after(trace.machine.as_deref()).is_some(),
        servers: &servers,
        jail: jail.as_ref(),
        trust,
        direnv: direnv.as_deref(),
        secrets: &secrets,
        confined,
    };
    let launched = launch(factory, &agent.value, &sources, home, scope, &env, &started);
    if launched.is_ok() && step.attach {
        crate::attach::start(db, trace, home, admission.task, run, &tmux, attaching)?;
    }
    Ok(launched)
}

/// A task's worktree, made or kept, its branch and the branch it stacks on.
struct Worktree {
    path: std::path::PathBuf,
    branch: String,
    base: Option<String>,
}

/// The task's worktree, with the recipe's setup done. None while it waits. The outer error stops
/// the daemon; the inner one blocks the task.
fn worktree_of(
    db: &mut Connection,
    trace: &crate::trace::Trace,
    runner: Option<&str>,
    home: &Path,
    admission: &Admission,
    recipes: &mut crate::recipe::Running,
    repo: &str,
) -> Result<Result<Option<Worktree>, String>, Error> {
    let factory = trace.factory;
    let folder = worktree_name(db, runner, admission.task)?;
    let base = base_branch(db, admission.task)?;
    if base.is_some() && parent_moved(db, home, admission.task)? {
        return Ok(Ok(None));
    }
    let (worktree, branch, added) = match runtime::worktree(
        home,
        repo,
        &folder,
        base.as_deref(),
        factory.trust_worktrees(),
        factory.cloud_repo(repo),
    ) {
        Ok((worktree, branch, added)) => {
            if let runtime::Added::Kept(Some(recovery)) = &added {
                let tx = db.transaction()?;
                crate::trace::worktree_recovered(&tx, trace, admission.task, &worktree, recovery)?;
                tx.commit()?;
            }
            let start = added.base();
            state::set_base(db, admission.task, start, factory.trust_worktrees())?;
            if base.is_some() && start.is_some() {
                db.execute(
                    "UPDATE tasks SET parent_head = ?2 WHERE id = ?1",
                    rusqlite::params![admission.task, start],
                )?;
            }
            (worktree, branch, added)
        }
        Err(reason) if runtime::waits(&reason) => {
            set_reason(db, admission.task, &reason)?;
            return Ok(Ok(None));
        }
        Err(reason) => return Ok(Err(reason)),
    };
    let task = admission.task;
    match crate::recipe::before_run(db, factory, home, task, repo, &worktree, &added, recipes)? {
        crate::recipe::Before::Go => {}
        crate::recipe::Before::Waits => return Ok(Ok(None)),
        crate::recipe::Before::Blocked(reason) => return Ok(Err(reason)),
    }
    Ok(Ok(Some(Worktree {
        path: worktree,
        branch,
        base,
    })))
}

/// The most of the diff a detached run's first prompt carries.
const REVIEW_DIFF: usize = 200_000;

/// What a run in a detached checkout of `head` reads after its step's prompt: what it may do there,
/// how to report its checks, the task's brief and the diff against the task's base.
fn review(db: &mut Connection, task: i64, worktree: &Path, head: &str) -> rusqlite::Result<String> {
    let base: Option<String> =
        db.query_row("SELECT base_sha FROM tasks WHERE id = ?1", [task], |row| {
            row.get(0)
        })?;
    let range = format!("{}...{head}", base.as_deref().unwrap_or("origin/HEAD"));
    let mut diff = runtime::run(runtime::git(worktree).args(["diff", &range]))
        .unwrap_or_else(|error| format!("Priory could not read the diff: {error}"));
    if diff.len() > REVIEW_DIFF {
        diff.truncate(diff.floor_char_boundary(REVIEW_DIFF));
        diff.push_str(&format!(
            "\n[The diff is cut at {REVIEW_DIFF} bytes. Run `git diff {range}` for the rest.]"
        ));
    }
    let brief = state::brief(db, task)?.unwrap_or_else(|| "(none)".to_owned());
    Ok(format!(
        "You run in your own checkout of commit {head}, detached. Build, run the tests and run your own scripts there. Nothing you change there reaches the task's branch, and Priory denies every push from it.\n\
         Report each check you run in your result's `evidence`: the command, its exit code and the output lines that matter.\n\
         The task's brief:\n{brief}\n\
         The change, as `git diff {range}`:\n{diff}"
    ))
}

/// What a shared session starts with: digests of its agent's prompt, tools, model and flags.
fn definition(
    factory: &Factory,
    agent: &factory::Agent,
    sources: &crate::kit::Sources,
) -> serde_json::Value {
    let digest = |part: serde_json::Value| {
        Sha256::digest(part.to_string().as_bytes())[..8]
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    };
    let permissions = &agent.permissions;
    serde_json::json!({
        // Without the factory's skills or instructions, the digest is the one sessions stored before them.
        "prompt": match sources.hash() {
            None => digest(serde_json::json!(factory.prompt(agent))),
            Some(kit) => digest(serde_json::json!([factory.prompt(agent), kit])),
        },
        // Without connectors, the digest is the one sessions stored before them.
        "tools": if agent.connectors.is_empty() {
            digest(serde_json::json!([
                agent.mcp_servers,
                permissions.allow,
                permissions.deny,
                agent.connector_sign_in
            ]))
        } else {
            digest(serde_json::json!([
                agent.mcp_servers,
                permissions.allow,
                permissions.deny,
                agent.connector_sign_in,
                agent.connectors
            ]))
        },
        "model": digest(serde_json::json!([agent.model, agent.effort])),
        "flags": digest(serde_json::json!(permissions.default_mode.map(PermissionMode::as_str))),
    })
}

/// The line that tells a resumed session which parts of its agent changed since `stored`, if any.
fn changed(stored: &str, definition: &serde_json::Value) -> Option<String> {
    let stored: serde_json::Value = serde_json::from_str(stored).ok()?;
    let parts: Vec<&str> = ["prompt", "tools", "model", "flags"]
        .into_iter()
        .filter(|part| stored[part] != definition[part])
        .collect();
    (!parts.is_empty()).then(|| {
        format!(
            "Your agent definition changed since this conversation started: its {}.",
            parts.join(", ")
        )
    })
}

/// Where and as what a harness starts.
struct Started<'a> {
    /// The agent's name.
    name: &'a str,
    tmux: &'a str,
    dir: &'a Path,
    session: &'a str,
    resume: Option<&'a str>,
    prompt: Option<&'a str>,
    debate: bool,
    gives_up: bool,
    servers: &'a priory_runtime::servers::Servers,
    /// The sandbox its harness starts in, if its workflow turns one on.
    jail: Option<&'a priory_runtime::jail::Jail>,
    /// Priory recorded the harness's trust in the run's folders, so a Codex run takes its profile.
    trust: bool,
    /// The direnv config folder that trusts the run's folders, so the harness starts in `.envrc`.
    direnv: Option<&'a Path>,
    /// The daemon's variables the run loses, and the secrets it gets.
    secrets: &'a crate::secrets::Resolved,
    /// It starts from the short list, as a staged irreversible run of a factory with `[staged]`.
    confined: bool,
}

/// The MCP servers `agent` names, found in the person's own config of its harness when its run
/// starts in `dir`, so their tokens never enter the factory or the trace.
fn servers(
    name: &str,
    agent: &factory::Agent,
    dir: &Path,
) -> Result<priory_runtime::servers::Servers, String> {
    match agent.harness {
        Harness::ClaudeCode | Harness::ClaudeCloud => {
            priory_runtime::servers::claude(&agent.mcp_servers, &agent.connectors, dir)
        }
        Harness::Codex => priory_runtime::servers::codex(&agent.mcp_servers, dir),
    }
    .inspect(|servers| {
        for warning in &servers.warnings {
            eprintln!("priory daemon: agent {name}: {warning}");
        }
    })
    .map_err(|reason| format!("agent {name} {reason}"))
}

/// `PRIORY_MCP_SERVERS` for a run with claude.ai connectors: the servers its tool guard lets
/// through, as their tools name them. Such a run loads every server and connector of the person's,
/// and the guard denies a tool of any other.
fn servers_env(
    agent: &factory::Agent,
    servers: &priory_runtime::servers::Servers,
) -> Option<String> {
    use priory_runtime::servers::tool_server;
    (!servers.connectors.is_empty()).then(|| {
        let names: Vec<String> = std::iter::once("priory")
            .chain(agent.mcp_servers.iter().map(String::as_str))
            .chain(servers.connectors.iter().map(String::as_str))
            .map(tool_server)
            .collect();
        format!("PRIORY_MCP_SERVERS={}", names.join(","))
    })
}

/// Starts `agent`'s harness with the flags every run of it gets, so a resumed session keeps them.
fn launch(
    factory: &Factory,
    agent: &factory::Agent,
    sources: &crate::kit::Sources,
    home: &Path,
    scope: &[String],
    env: &[String],
    started: &Started,
) -> Result<(), String> {
    let permissions = serde_json::to_value(&agent.permissions).expect("permissions serialize");
    let plugin = sources.plugin(home)?;
    let memories = sources.memories(home)?;
    let mut instructions = sources.run_instructions(
        &memories
            .as_deref()
            .map(|folder| folder.display().to_string())
            .unwrap_or_default(),
    );
    if let (Harness::Codex, Some(plugin)) = (&agent.harness, &plugin) {
        let index = sources.skill_index(&plugin.join("skills").display().to_string());
        instructions = factory::join_instructions(&instructions, &index);
    }
    instructions = factory::join_instructions(&instructions, &factory.consult_index(started.name));
    let tools = if agent.investigator {
        priory_runtime::mcp::Tools::Investigator
    } else if factory.consultable(started.name).is_empty() {
        priory_runtime::mcp::Tools::Worker
    } else {
        priory_runtime::mcp::Tools::Asker
    };
    let mut env = env.to_vec();
    if started.confined {
        env.extend(priory_runtime::runtime::confined_env(home, started.session));
    }
    if let Some(scoped) = sources.scoped(home, plugin.as_deref(), memories.as_deref())? {
        env.push(format!("PRIORY_PATHS={}", scoped.display()));
        env.push(format!("PRIORY_WORKTREE={}", started.dir.display()));
    }
    runtime::launch(
        harness(&agent.harness),
        &Launch {
            tmux: started.tmux,
            dir: started.dir,
            home,
            session: started.session,
            resume: started.resume,
            model: agent.model.as_deref(),
            effort: agent.effort.as_deref(),
            body: &factory.prompt(agent),
            instructions: &instructions,
            plugin: plugin.as_deref(),
            memories: memories.as_deref(),
            prompt: started.prompt,
            permissions,
            permission_mode: agent
                .permissions
                .default_mode
                .map_or("manual", PermissionMode::as_str),
            scope,
            env: &env,
            unset: &started.secrets.unset,
            hidden: &factory.own_secret_envs(),
            secrets: &started.secrets.given,
            debate: started.debate,
            gives_up: started.gives_up,
            servers: started.servers,
            tools,
            jail: started.jail,
            trust: started.trust,
            direnv: started.direnv,
            confined: started.confined,
        },
    )
    .map_err(|failed| {
        // The full command runs to kilobytes, so it goes to the daemon's log, not the reason.
        if let Some(command) = &failed.command {
            eprintln!(
                "priory daemon: starting {}: {}\n  command: {command}",
                started.tmux, failed.reason
            );
        }
        failed.reason
    })
}

/// Compacts each shared session left idle past its agent's `idleCompactAt` before its prompt cache
/// expires: it resumes the session in tmux, types `/compact` once Claude started, and kills the
/// session once Claude compacted it.
fn compact_idle(
    db: &Connection,
    trace: &Trace,
    home: &Path,
    scope: &[String],
    kit: crate::kit::Current<'_>,
) -> Result<(), Error> {
    let candidates = crate::memories::layer(db, None)?;
    for live in idle::live(db)? {
        let ended_as = match (live.overdue, live.late) {
            (true, _) => Some("timeout"),
            (false, true) => Some("late"),
            _ => None,
        };
        if let Some(ended_as) = ended_as {
            runtime::kill(&live.tmux);
            idle::end(db, live.id, ended_as)?;
            continue;
        }
        if !live.ready {
            continue;
        }
        let typed = runtime::pane(&live.tmux, &live.session)
            .ok_or_else(|| "its pane is gone".to_owned())
            .and_then(|pane| runtime::type_text(&pane, "/compact"));
        if let Err(error) = typed {
            eprintln!("priory daemon: compacting {}: {error}", live.tmux);
            runtime::kill(&live.tmux);
            idle::end(db, live.id, "failed")?;
            continue;
        }
        idle::typed(db, live.id)?;
    }
    for (name, agent) in &trace.factory.agents {
        let Some(limit) = agent.value.idle_compact_at else {
            continue;
        };
        let Some(due) = idle::due(db, name)? else {
            continue;
        };
        let named = agent.value.skills.as_deref();
        let sources = crate::kit::sources(trace.factory, kit, &candidates, named);
        let tmux = format!("priory-idle-{name}");
        let id = idle::begin(db, name, &due.session, &tmux)?;
        let dir = Path::new(&due.worktree);
        let context = (trace.usage)(Path::new(&due.transcript), 0).and_then(|usage| usage.context);
        // A resume with other flags than the cached conversation's would read it at full price.
        let stored = state::definition(db, &due.session)?;
        let skipped = if !dir.is_dir() {
            Some("no worktree")
        } else if context.is_none_or(|context| context < limit.get()) {
            Some("small")
        } else if stored.is_some_and(|stored| {
            changed(&stored, &definition(trace.factory, &agent.value, &sources)).is_some()
        }) {
            Some("changed")
        } else {
            None
        };
        if let Some(skipped) = skipped {
            idle::end(db, id, skipped)?;
            continue;
        }
        let servers = match servers(name, &agent.value, dir) {
            Ok(servers) => servers,
            Err(error) => {
                eprintln!("priory daemon: compacting {tmux}: {error}");
                idle::end(db, id, "failed")?;
                continue;
            }
        };
        // A compaction does no work of a task, so it gets no secret, and loses the daemon's.
        let secrets = crate::secrets::Resolved {
            unset: trace
                .factory
                .scrub(agent.value.secrets.as_deref(), None)
                .unset,
            given: Vec::new(),
        };
        let started = Started {
            name,
            tmux: &tmux,
            dir,
            session: &due.session,
            resume: Some(&due.session),
            prompt: None,
            debate: false,
            gives_up: trace
                .factory
                .give_up_after(trace.machine.as_deref())
                .is_some(),
            servers: &servers,
            jail: None,
            trust: false,
            direnv: None,
            secrets: &secrets,
            confined: false,
        };
        let env: Vec<String> = guard_env(trace.factory).collect();
        if let Err(error) = launch(
            trace.factory,
            &agent.value,
            &sources,
            home,
            scope,
            &env,
            &started,
        ) {
            eprintln!("priory daemon: compacting {tmux}: {error}");
            idle::end(db, id, "failed")?;
        }
    }
    Ok(())
}

/// `PRIORY_GUARD`: the factory's own guards, which the run's tool guard hook adds to the built-in
/// ones. `PRIORY_PRIVATE`: the factory has private terms, which the hook asks the daemon for.
fn guard_env(factory: &Factory) -> impl Iterator<Item = String> {
    let guards = factory.guards();
    let guards = (guards != Default::default()).then(|| {
        let json = serde_json::to_string(&guards).expect("guards serialize");
        format!("PRIORY_GUARD={json}")
    });
    let private = factory.private().map(|_| "PRIORY_PRIVATE=1".to_owned());
    guards.into_iter().chain(private)
}

/// The repository a task works in: its own, else its trigger's for a task stored before tasks
/// had one; a sweeper's is the `[sweep]` repository.
pub(crate) fn repo_of<'f>(
    factory: &'f Factory,
    trigger: &str,
    repo: Option<&'f str>,
) -> Option<&'f str> {
    if trigger == stall::TRIGGER {
        return Some(factory.sweep().repo());
    }
    repo.or_else(|| factory.triggers.get(trigger)?.value.repo.as_deref())
}

/// The harness that runs `agent`; Claude Code for an agent the factory lost.
fn harness_of(factory: &Factory, agent: &str) -> &'static dyn runtime::Harness {
    factory
        .agents
        .get(agent)
        .map_or(&runtime::ClaudeCode, |agent| harness(&agent.value.harness))
}

fn harness(harness: &Harness) -> &'static dyn runtime::Harness {
    match harness {
        Harness::ClaudeCode | Harness::ClaudeCloud => &runtime::ClaudeCode,
        Harness::Codex => &runtime::Codex,
    }
}

/// How many messages, and how long, one tick's drain takes before the loop does its other work.
const DRAIN: usize = 100;
const DRAIN_FOR: Duration = Duration::from_secs(1);

/// Handles every message past `consumer`'s cursor.
fn drain(
    bus: &dyn Log,
    consumer: &str,
    db: &mut Connection,
    trace: &Trace,
    counter: Option<&embed::Counter>,
) -> Result<(), Error> {
    while !drain_some(bus, consumer, db, trace, counter, false, &mut |_| Ok(()))? {}
    Ok(())
}

/// Handles the oldest messages past `consumer`'s cursor, up to the bounds of one tick, and returns
/// whether none is left. With `probe`, times the first read as the tick's probe of the log.
/// `between` runs before each message.
fn drain_some(
    bus: &dyn Log,
    consumer: &str,
    db: &mut Connection,
    trace: &Trace,
    counter: Option<&embed::Counter>,
    probe: bool,
    between: &mut dyn FnMut(&mut Connection) -> Result<(), Error>,
) -> Result<bool, Error> {
    some(bus, consumer, probe, &mut |delivery| {
        between(db)?;
        let mut message = runners::clocked(delivery.message.clone(), delivery.logged);
        crate::decision::triage(db, trace, &mut message)?;
        let ended = state::handle(db, &message, trace, counter)?;
        // Before the ack, which can fail on a lost link: a redelivered message kills nothing.
        ended.iter().for_each(|tmux| runtime::kill(tmux));
        Ok(())
    })
}

/// Hands `handle` each message past `consumer`'s cursor and acknowledges it, until none is left
/// (`true`) or a bound of one tick's drain is reached.
fn some(
    bus: &dyn Log,
    consumer: &str,
    probe: bool,
    handle: &mut dyn FnMut(&log::Delivery) -> Result<(), Error>,
) -> Result<bool, Error> {
    let mut probe = probe.then(Instant::now);
    let mut handled = 0;
    // The clock starts after the first read, so a slow log leaves a pass its time.
    let mut started = None;
    loop {
        let deliveries = read(bus, consumer, &mut probe)?;
        let started = *started.get_or_insert_with(Instant::now);
        if deliveries.is_empty() {
            return Ok(true);
        }
        for delivery in deliveries {
            handle(&delivery)?;
            bus.ack(consumer, &delivery)?;
            handled += 1;
            if handled == DRAIN || started.elapsed() >= DRAIN_FOR {
                return Ok(false);
            }
        }
    }
}

/// Reads up to `DRAIN` messages past `consumer`'s cursor, timing the read as the log's probe when
/// `probe` holds when it started, and then clearing it.
fn read(
    bus: &dyn Log,
    consumer: &str,
    probe: &mut Option<Instant>,
) -> Result<Vec<log::Delivery>, Error> {
    let read = bus.read(consumer, OUTPUT, DRAIN);
    if let Some(started) = probe.take() {
        metrics::probed(
            started.elapsed(),
            read.as_ref().map(|_| ()).map_err(|error| &**error),
        );
    }
    read
}

/// Samples the log's backlog for the metrics once a try on the log reached it, and forgets the
/// last one when it did not.
fn metered(bus: &dyn Log, tried: Result<(), &Error>) {
    match tried {
        Ok(()) => metrics::sample_backlog(bus),
        Err(_) => metrics::unreached(),
    }
}

#[cfg(test)]
mod senders;

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// A workflow of human steps, each one going to the next.
    fn workflow(steps: &[&str]) -> String {
        let mut text = format!("start = \"{}\"\n", steps[0]);
        for (at, step) in steps.iter().enumerate() {
            let next = steps.get(at + 1).unwrap_or(&"done");
            text.push_str(&format!(
                "\n[[steps]]\nid = \"{step}\"\ndecides = \"human\"\neffect = \"none\"\n\
                 options = [\"go\"]\nnext = {{ go = \"{next}\" }}\n"
            ));
        }
        text
    }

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

    /// A log of `count` messages the consumer `c` has yet to read, in the folder `name`.
    fn backlog(name: &str, count: usize) -> herdr_bus::Bus {
        let home = std::env::temp_dir().join(format!("priory-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        fs::create_dir_all(&home).unwrap();
        let bus = herdr_bus::Bus::open(&home.join("bus.db")).unwrap();
        Log::declare(&bus, &herdr_bus::Output::new(OUTPUT)).unwrap();
        for at in 0..count {
            let message = herdr_bus::Message::new("t.event", serde_json::json!({ "at": at }));
            Log::publish(&bus, OUTPUT, &message).unwrap();
        }
        bus
    }

    #[test]
    fn a_tick_handles_100_messages_at_most_and_the_next_ones_go_on_in_order() {
        let bus = backlog("bounded-drain", 250);
        let mut seen = Vec::new();

        let mut passes = vec![0];
        loop {
            let caught_up = some(&bus, "c", false, &mut |delivery| {
                seen.push(delivery.message.data["at"].as_u64().unwrap());
                Ok(())
            });
            passes.push(seen.len());
            if caught_up.unwrap() {
                break;
            }
        }

        // A slow disk may end a pass sooner, so only the most is certain.
        assert!(
            passes.windows(2).all(|pass| pass[1] - pass[0] <= 100),
            "{passes:?}"
        );
        assert!(seen.into_iter().eq(0..250));
    }

    /// A log whose every read takes as long as a tick's whole time.
    struct Slow(herdr_bus::Bus);

    impl Log for Slow {
        fn declare(&self, output: &herdr_bus::Output) -> log::Result<()> {
            Log::declare(&self.0, output)
        }
        fn publish(
            &self,
            output: &str,
            message: &herdr_bus::Message,
        ) -> log::Result<herdr_bus::Seq> {
            Log::publish(&self.0, output, message)
        }
        fn message(&self, seq: herdr_bus::Seq) -> log::Result<herdr_bus::Stored> {
            Log::message(&self.0, seq)
        }
        fn messages(
            &self,
            output: &str,
            before: Option<herdr_bus::Seq>,
            limit: usize,
        ) -> log::Result<Vec<herdr_bus::Stored>> {
            Log::messages(&self.0, output, before, limit)
        }
        fn read(
            &self,
            consumer: &str,
            output: &str,
            limit: usize,
        ) -> log::Result<Vec<log::Delivery>> {
            std::thread::sleep(DRAIN_FOR);
            Log::read(&self.0, consumer, output, limit)
        }
        fn ack(&self, consumer: &str, delivery: &log::Delivery) -> log::Result<()> {
            Log::ack(&self.0, consumer, delivery)
        }
        fn backlog(&self, output: &str) -> log::Result<Vec<(String, u64)>> {
            Log::backlog(&self.0, output)
        }
    }

    #[test]
    fn a_tick_whose_read_took_its_whole_time_still_handles_what_it_read() {
        let bus = Slow(backlog("slow-read", 3));
        let mut handled = 0;

        let drained = some(&bus, "c", false, &mut |_| {
            handled += 1;
            Ok(())
        });

        drained.unwrap();
        assert_eq!(handled, 3);
    }

    #[test]
    fn a_persons_writes_apply_in_order_between_two_messages_of_the_drain_and_the_other_lines_keep_theirs()
     {
        let dir = std::env::temp_dir().join(format!("priory-between-{}", std::process::id()));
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
        let bus = backlog("between", 3);
        let (sender, socket) = std::sync::mpsc::channel();
        let (applied, reply) = std::sync::mpsc::channel();
        let send = |text: &str| {
            let applied = applied.clone();
            let text = text.to_owned();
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
        };
        let mut passes = 0;

        let drained = drain_some(&bus, "c", &mut db, &trace, None, false, &mut |db| {
            passes += 1;
            if passes == 2 {
                send(r#"{"version":true}"#);
                send(r#"{"act":"cancel","task":7}"#);
                send(r#"{"ask":1,"text":"yes","revision":1,"by":"serve"}"#);
                send(r#"{"dismiss":1,"revision":1}"#);
                send(r#"{"keyboard":{"run":1,"label":"l","hash":"h"}}"#);
                send(r#"{"read":9}"#);
            }
            lines.people(db, &trace)?;
            if passes == 2 {
                let cancelled = reply.try_recv().expect("the cancel waited for the drain");
                assert!(
                    cancelled.contains("Err") && cancelled.contains('7'),
                    "{cancelled}"
                );
                let replied = reply.try_recv().expect("the answer waited for the drain");
                assert_eq!(replied, r#"{"Ok":"ask o answered"}"#);
                assert!(reply.try_recv().unwrap().contains("Err"));
                let read = reply.try_recv().expect("the read waited for the drain");
                assert_eq!(read, r#"{"Err":"9 is not a report"}"#);
                assert!(
                    reply.try_recv().is_err(),
                    "the keyboard line waits for the tick"
                );
            }
            Ok(())
        });

        assert!(drained.unwrap());
        assert_eq!(passes, 3);
        let waiting: Vec<_> = lines.waiting.iter().map(|line| &line.text).collect();
        assert_eq!(
            waiting,
            [
                r#"{"version":true}"#,
                r#"{"keyboard":{"run":1,"label":"l","hash":"h"}}"#
            ]
        );
        let _ = fs::remove_dir_all(&dir);
    }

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
        let mut sender = std::process::Command::new("sleep")
            .arg("30")
            .env("PRIORY_SESSION", "s")
            .spawn()
            .unwrap();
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
        let mut sender = std::process::Command::new("sleep")
            .arg("30")
            .env("PRIORY_SESSION", "s2")
            .spawn()
            .unwrap();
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
        };
        let visit = state::SeenLine {
            seen: state::Visit {
                person: "me".to_owned(),
                at: "2026-01-02T03:04:05Z".parse().unwrap(),
                task: None,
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
    fn a_tick_past_its_time_stops_after_the_message_it_handles() {
        let bus = backlog("slow-drain", 3);
        let mut handled = 0;
        let mut slow = || {
            some(&bus, "c", false, &mut |_| {
                handled += 1;
                std::thread::sleep(DRAIN_FOR);
                Ok(())
            })
            .unwrap()
        };

        let first = slow();
        let second = slow();

        assert!(!first && !second);
        assert_eq!(handled, 2);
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

        take_in(&bus, &consumer, &mut db, &trace, None).unwrap();

        let queued: i64 = db
            .query_row("SELECT count(*) FROM sends", [], |row| row.get(0))
            .unwrap();
        assert!(unread() > 0);
        assert_eq!((claims(), queued), (0, 1));

        // A slow disk may need more passes. The log's own claim then waits to be read.
        for _ in 0..200 {
            take_in(&bus, &consumer, &mut db, &trace, None).unwrap();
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

        take_in_request(&bus, &consumer, &mut db, &trace, None, key).unwrap();

        let tx = db.transaction().unwrap();
        let owner = state::owner(&tx, &[key.to_owned()]).unwrap();
        drop(tx);
        assert_eq!(owner.map(|task| task.id), Some(1));
        assert_eq!(added(&db, key).unwrap().as_deref(), Some("created"));
        let _ = fs::remove_dir_all(&dir);
    }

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
