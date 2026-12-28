//! The durations of a process's loop ticks, the other durations it times for a histogram, which
//! its metrics exporter takes each interval, and the counts it keeps for a counter.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

static ON: AtomicBool = AtomicBool::new(false);
static TICKS: Mutex<Vec<f64>> = Mutex::new(Vec::new());
static TIMED: Mutex<Vec<Timed>> = Mutex::new(Vec::new());
static COUNTS: Mutex<BTreeMap<Counter, u64>> = Mutex::new(BTreeMap::new());
static PROFILING: AtomicBool = AtomicBool::new(false);
static PROFILE: Mutex<BTreeMap<Part, Cost>> = Mutex::new(BTreeMap::new());

/// A phase of the loop's ticks, and the part of it that `profiled_part` names.
pub type Part = (&'static str, Option<&'static str>);

/// What one part of the loop's ticks cost in all, while a benchmark profiles them.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Cost {
    pub runs: u64,
    pub time: Duration,
    pub statements: u64,
    /// The bytes the process read meanwhile, page cache hits included. Linux only.
    pub read: u64,
}

/// A counter's series: metric `.0` under the attributes `.1`.
pub type Counter = (&'static str, Vec<(&'static str, &'static str)>);

/// One duration a process timed: metric `metric`, under its `attributes`, such as its outcome.
#[derive(Clone, Debug, PartialEq)]
pub struct Timed {
    pub metric: &'static str,
    pub attributes: Vec<(&'static str, &'static str)>,
    pub seconds: f64,
}

/// Starts keeping ticks; a process with no exporter keeps none.
pub fn keep() {
    ON.store(true, Ordering::SeqCst);
}

/// Whether this process keeps its ticks, durations and counts, which only an exporter wants.
pub fn on() -> bool {
    ON.load(Ordering::Relaxed)
}

/// Records one tick that took `elapsed`.
pub fn record(elapsed: Duration) {
    if ON.load(Ordering::Relaxed)
        && let Ok(mut ticks) = TICKS.lock()
    {
        ticks.push(elapsed.as_secs_f64());
    }
}

/// The ticks recorded since the last take, in seconds.
pub fn take() -> Vec<f64> {
    TICKS
        .lock()
        .map(|mut ticks| std::mem::take(&mut *ticks))
        .unwrap_or_default()
}

/// Records one duration of `metric`, such as a wait for the log's connection.
pub fn time(metric: &'static str, elapsed: Duration) {
    timed_as(metric, &[], elapsed);
}

/// Records one duration of `metric` under `attributes`, such as how it ended.
pub fn timed_as(
    metric: &'static str,
    attributes: &[(&'static str, &'static str)],
    elapsed: Duration,
) {
    if ON.load(Ordering::Relaxed)
        && let Ok(mut timed) = TIMED.lock()
    {
        timed.push(Timed {
            metric,
            attributes: attributes.to_vec(),
            seconds: elapsed.as_secs_f64(),
        });
    }
}

/// The durations timed since the last take.
pub fn take_timed() -> Vec<Timed> {
    TIMED
        .lock()
        .map(|mut timed| std::mem::take(&mut *timed))
        .unwrap_or_default()
}

/// Adds one to counter `metric` under `attributes`, such as an event the intake published.
pub fn count(metric: &'static str, attributes: &[(&'static str, &'static str)]) {
    if ON.load(Ordering::Relaxed)
        && let Ok(mut counts) = COUNTS.lock()
    {
        *counts.entry((metric, attributes.to_vec())).or_default() += 1;
    }
}

/// Every counter's total since the process started keeping them.
pub fn counts() -> BTreeMap<Counter, u64> {
    COUNTS
        .lock()
        .map(|counts| counts.clone())
        .unwrap_or_default()
}

/// Starts adding up what each part of the loop's ticks costs, for a benchmark.
pub fn profile() {
    PROFILING.store(true, Ordering::SeqCst);
}

/// What each part cost since the last take.
pub fn take_profile() -> BTreeMap<Part, Cost> {
    PROFILE
        .lock()
        .map(|mut profile| std::mem::take(&mut *profile))
        .unwrap_or_default()
}

/// Counts one SQL statement the loop's thread ran, while a benchmark profiles.
pub fn profiled_statement() {
    if !PROFILING.load(Ordering::Relaxed) || !LOOP.get() {
        return;
    }
    if let Some(tick) = tick().as_mut() {
        tick.part.statements += 1;
    }
}

/// Says which part of its phase the tick runs from now on, for the profile.
pub fn profiled_part(name: &'static str) {
    if !PROFILING.load(Ordering::Relaxed) {
        return;
    }
    if let Some(tick) = tick().as_mut() {
        let phase = tick.part.part.0;
        tick.close_part((phase, Some(name)));
    }
}

/// The bytes this process read through system calls, page cache hits included. Linux only.
fn read_bytes() -> u64 {
    std::fs::read_to_string("/proc/self/io")
        .ok()
        .and_then(|io| {
            io.lines()
                .find_map(|line| line.strip_prefix("rchar: "))?
                .parse()
                .ok()
        })
        .unwrap_or(0)
}

/// The part of a tick in progress, while a benchmark profiles.
struct Ongoing {
    part: Part,
    since: Instant,
    statements: u64,
    read: u64,
}

impl Ongoing {
    fn new(part: Part) -> Ongoing {
        let profiling = PROFILING.load(Ordering::Relaxed);
        Ongoing {
            part,
            since: Instant::now(),
            statements: 0,
            read: if profiling { read_bytes() } else { 0 },
        }
    }
}

/// The tick in progress, for the watchdog.
struct Tick {
    started: Instant,
    part: Ongoing,
    phase: (&'static str, Instant),
    /// The time of each phase so far, which a hold over several passes enters again.
    phases: BTreeMap<&'static str, Duration>,
    command: Option<(String, Instant)>,
    /// The command that took longest so far.
    slowest: Option<(String, Duration)>,
    /// What the tick spent waiting for a database lock, in COMMIT and in calls to the log.
    waits: Waits,
}

/// Where a tick spent its time outside its own work.
#[derive(Clone, Copy, Default)]
struct Waits {
    lock: Duration,
    commit: Duration,
    log: Duration,
}

/// What a tick waits on, which its line names when it is long.
#[derive(Clone, Copy)]
pub enum Wait {
    /// A busy handler's sleep until another connection let go of the database.
    Lock,
    /// A `COMMIT`, which writes the WAL to disk.
    Commit,
    /// A call to the log.
    Log,
}

/// Adds `elapsed` to what the tick in progress waited on, when the loop's thread waited.
pub fn waited(wait: Wait, elapsed: Duration) {
    if !LOOP.get() {
        return;
    }
    if let Some(tick) = tick().as_mut() {
        let total = match wait {
            Wait::Lock => &mut tick.waits.lock,
            Wait::Commit => &mut tick.waits.commit,
            Wait::Log => &mut tick.waits.log,
        };
        *total += elapsed;
    }
}

static TICK: Mutex<Option<Tick>> = Mutex::new(None);

thread_local! {
    /// Whether this thread runs the loop, whose commands hold the tick.
    static LOOP: Cell<bool> = const { Cell::new(false) };
}

fn tick() -> MutexGuard<'static, Option<Tick>> {
    TICK.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Starts a tick of the loop, on the calling thread.
pub fn begin() {
    LOOP.set(true);
    let now = Instant::now();
    let mut tick = tick();
    if let Some(tick) = tick.as_mut() {
        tick.close_part(("start", None));
    }
    *tick = Some(Tick {
        started: now,
        part: Ongoing::new(("start", None)),
        phase: ("start", now),
        phases: BTreeMap::new(),
        command: None,
        slowest: None,
        waits: Waits::default(),
    });
}

/// The phase of the tick in progress, when the calling thread runs the loop.
pub fn phase_now() -> Option<&'static str> {
    if !LOOP.get() {
        return None;
    }
    tick().as_ref().map(|tick| tick.phase.0)
}

/// Says what the tick does from now on.
pub fn phase(name: &'static str) {
    if let Some(tick) = tick().as_mut() {
        tick.close_phase();
        tick.close_part((name, None));
        tick.phase = (name, Instant::now());
    }
}

/// Ends the tick. When it took over `over`, returns what took longest.
pub fn end(over: Duration) -> Option<String> {
    let mut tick = tick().take()?;
    tick.close_phase();
    tick.close_part(("start", None));
    let took = tick.started.elapsed();
    (took >= over).then(|| {
        let longest = tick.phases.into_iter().max_by_key(|(_, time)| *time);
        let (phase, time) = longest.expect("a closed phase is counted");
        let command = tick.slowest.map_or_else(String::new, |(command, time)| {
            format!(", {command} for {}s", time.as_secs())
        });
        let waits = tick.waits;
        format!(
            "a tick took {}s: {phase} for {}s{command}; waited {:.1}s for the write lock, \
             {:.1}s in COMMIT, {:.1}s in the log",
            took.as_secs(),
            time.as_secs(),
            waits.lock.as_secs_f64(),
            waits.commit.as_secs_f64(),
            waits.log.as_secs_f64()
        )
    })
}

/// When the tick in progress started, and what it runs, once it runs for over `over`.
pub fn stuck(over: Duration) -> Option<(Instant, String)> {
    let tick = tick();
    let tick = tick.as_ref()?;
    (tick.started.elapsed() >= over).then(|| {
        let command = tick
            .command
            .as_ref()
            .map_or_else(String::new, |(command, _)| format!(", {command}"));
        let what = format!(
            "a tick runs for over {}s: {}{command}",
            over.as_secs(),
            tick.phase.0
        );
        (tick.started, what)
    })
}

impl Tick {
    /// Adds the part in progress to the profile, and starts `next`.
    fn close_part(&mut self, next: Part) {
        let done = std::mem::replace(&mut self.part, Ongoing::new(next));
        if !PROFILING.load(Ordering::Relaxed) {
            return;
        }
        if let Ok(mut profile) = PROFILE.lock() {
            let cost = profile.entry(done.part).or_default();
            cost.runs += 1;
            cost.time += done.since.elapsed();
            cost.statements += done.statements;
            cost.read += self.part.read.saturating_sub(done.read);
        }
    }

    fn close_phase(&mut self) {
        let (name, since) = self.phase;
        *self.phases.entry(name).or_default() += since.elapsed();
    }
}

/// Marks `command` as what the tick runs until it drops, on the loop's thread.
pub(crate) struct Running(bool);

pub(crate) fn running(command: &Command) -> Running {
    if !LOOP.get() {
        return Running(false);
    }
    if let Some(tick) = tick().as_mut() {
        tick.command = Some((label(command), Instant::now()));
    }
    Running(true)
}

impl Drop for Running {
    fn drop(&mut self) {
        if !self.0 {
            return;
        }
        if let Some(tick) = tick().as_mut()
            && let Some((command, since)) = tick.command.take()
        {
            let took = since.elapsed();
            if tick.slowest.as_ref().is_none_or(|(_, most)| took > *most) {
                tick.slowest = Some((command, took));
            }
        }
    }
}

/// The program and its subcommand, such as `git fetch`. Other arguments can hold private text.
fn label(command: &Command) -> String {
    let program = std::path::Path::new(command.get_program())
        .file_name()
        .unwrap_or_default()
        .to_string_lossy();
    let mut arguments = command
        .get_args()
        .map(|argument| argument.to_string_lossy());
    while let Some(argument) = arguments.next() {
        if matches!(&*argument, "-C" | "-c" | "-L" | "-S" | "-f") {
            arguments.next();
        } else if !argument.starts_with('-') {
            let word = argument.len() <= 24
                && argument
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b == b'-');
            return match word {
                true => format!("{program} {argument}"),
                false => program.into_owned(),
            };
        }
    }
    program.into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn a_tick_over_the_limit_names_its_phase_its_command_but_no_argument_and_its_waits() {
        begin();
        assert_eq!(end(Duration::from_secs(10)), None, "a short tick is silent");
        assert_eq!(stuck(Duration::ZERO), None, "no tick runs");

        begin();
        phase("sweep");
        let mut git = crate::runtime::git(Path::new("/private"));
        git.args(["fetch", "secret"]);
        let running = running(&git);
        let (_, what) = stuck(Duration::ZERO).unwrap();
        assert_eq!(what, "a tick runs for over 0s: sweep, git fetch");
        std::thread::sleep(Duration::from_millis(20));
        drop(running);
        phase("runs");
        let said = end(Duration::ZERO).unwrap();
        assert!(
            said.starts_with("a tick took 0s: sweep for 0s, git fetch for 0s; "),
            "{said}"
        );

        begin();
        for (name, millis) in [("messages", 200), ("signals", 250), ("messages", 200)] {
            phase(name);
            std::thread::sleep(Duration::from_millis(millis));
        }
        let said = end(Duration::ZERO).unwrap();
        assert!(
            said.starts_with("a tick took 0s: messages for 0s; "),
            "a phase sums up: {said}"
        );

        begin();
        for (wait, millis) in [
            (Wait::Lock, 1_200),
            (Wait::Commit, 300),
            (Wait::Lock, 300),
            (Wait::Log, 2_000),
        ] {
            waited(wait, Duration::from_millis(millis));
        }
        std::thread::spawn(|| waited(Wait::Lock, Duration::from_secs(60)))
            .join()
            .unwrap();

        let said = end(Duration::ZERO).unwrap();

        assert_eq!(
            said,
            "a tick took 0s: start for 0s; waited 1.5s for the write lock, 0.3s in COMMIT, 2.0s in the log",
            "another thread's wait is not the loop's"
        );
    }
}
