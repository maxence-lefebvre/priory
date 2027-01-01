use std::ffi::{OsStr, OsString};
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// The most output kept from a script: its tail.
const KEPT: usize = 2000;

/// A sweep script running in its own process group, its output going to a log file.
pub struct Script {
    child: Child,
    log: PathBuf,
    timeout: Duration,
    started: Instant,
    kept: usize,
}

/// Starts `run` with `sh -c` and `env` in `home`, writing its output to `log`.
pub fn spawn(
    run: &str,
    env: &Env,
    home: &Path,
    log: &Path,
    timeout: Duration,
) -> Result<Script, String> {
    let mut command = env.command("sh");
    command.args(["-c", run]);
    spawn_command(command, home, log, timeout)
}

/// Starts `command` in `dir` in its own process group, writing its output to `log`.
pub fn spawn_command(
    command: Prepared,
    dir: &Path,
    log: &Path,
    timeout: Duration,
) -> Result<Script, String> {
    start(command.0, dir, log, None, Stdio::null(), timeout)
}

/// Execs `argv` with `env` in `dir`, in its own process group, its stdout going to `log` and its
/// stderr to `errors`. It waits for `release`, and never runs if the caller dies first, so the
/// caller can record the process group before anything runs. `poll` returns the tail of stdout
/// alone.
pub fn spawn_held(
    argv: &[&str],
    env: &Env,
    dir: &Path,
    log: &Path,
    errors: &Path,
    timeout: Duration,
) -> Result<Script, String> {
    start(
        held(argv, env),
        dir,
        log,
        Some(errors),
        Stdio::piped(),
        timeout,
    )
}

/// Execs `argv` as `spawn_held` does, with its stdout and stderr going to `log` in the order they
/// were written.
pub fn spawn_held_merged(
    argv: &[&str],
    env: &Env,
    dir: &Path,
    log: &Path,
    timeout: Duration,
) -> Result<Script, String> {
    start(held(argv, env), dir, log, None, Stdio::piped(), timeout)
}

/// What a child's environment changes from the daemon's: the variables it loses, by name, and the
/// ones it gets. No name or value is on its command line. Every constructor states what the child
/// loses, so no caller can start one with the daemon's secrets by leaving the scrub out.
#[derive(Debug, Clone)]
pub struct Env {
    clear: bool,
    remove: Vec<String>,
    set: Vec<(String, OsString)>,
    agents: Option<String>,
    unit: Option<String>,
}

impl Env {
    /// The daemon's environment without each variable of `remove`.
    pub fn scrubbed(remove: Vec<String>) -> Self {
        Self {
            clear: false,
            remove,
            set: Vec::new(),
            agents: None,
            unit: None,
        }
    }

    /// No variable of the daemon's environment at all: the child gets only what `set` adds.
    pub fn cleared() -> Self {
        Self {
            clear: true,
            remove: Vec::new(),
            set: Vec::new(),
            agents: None,
            unit: None,
        }
    }

    /// The environment of a process the person started themselves, such as the CLI: theirs.
    pub fn persons() -> Self {
        Self::scrubbed(Vec::new())
    }

    /// Adds `name` with `value`, which wins over a variable of the same name it removed.
    pub fn set(mut self, name: impl Into<String>, value: impl Into<OsString>) -> Self {
        self.set.push((name.into(), value.into()));
        self
    }

    /// This environment for a command that can run what an agent wrote, so a run's own: each
    /// command sets `PRIORY_COMMAND` to `what`, and starts in its own scope of the agents slice when
    /// the daemon has one. A line on the daemon's socket from it, or from a child it starts, is no
    /// person's.
    pub fn agents(mut self, what: impl Into<String>) -> Self {
        self.agents = Some(what.into());
        self
    }

    /// As `agents`, with the scope named `unit`, such as `priory-preview-<id>.scope`, so the daemon
    /// can stop every process in it later.
    pub fn agents_in(mut self, what: impl Into<String>, unit: impl Into<String>) -> Self {
        self.agents = Some(what.into());
        self.unit = Some(unit.into());
        self
    }

    /// A command of `program` that starts with this environment.
    pub fn command(&self, program: impl AsRef<OsStr>) -> Prepared {
        let Some(what) = &self.agents else {
            return self.plain(program);
        };
        let scope = AGENTS_SCOPE
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        let mut command = match scope.split_first() {
            None => self.plain(program),
            Some((systemd_run, options)) => {
                let mut command = self.plain(systemd_run);
                // The scope's description, which the journal shows, names the command and never its words.
                let end = options.iter().position(|option| option == "--");
                let (options, rest) = options.split_at(end.unwrap_or(options.len()));
                command
                    .args(options)
                    .arg(format!("--description=priory {what}"))
                    .args(self.unit.iter().map(|unit| format!("--unit={unit}")))
                    .args(rest);
                // systemd-run needs the bus this environment drops, and the program loses it again.
                let lent: Vec<(&str, OsString)> = BUS
                    .into_iter()
                    .filter(|name| self.drops(name))
                    .filter_map(|name| Some((name, std::env::var_os(name)?)))
                    .collect();
                if !lent.is_empty() {
                    command.arg("env");
                }
                for (name, value) in lent {
                    command.env(name, value).args(["-u", name]);
                }
                command.arg(program);
                command
            }
        };
        command.env(crate::peer::COMMAND, what);
        command
    }

    /// Whether a child started with this environment lacks the daemon's variable `name`.
    fn drops(&self, name: &str) -> bool {
        let set = self.set.iter().any(|(set, _)| set == name);
        !set && (self.clear || self.remove.iter().any(|removed| removed == name))
    }

    fn plain(&self, program: impl AsRef<OsStr>) -> Prepared {
        let mut command = Command::new(program);
        if self.clear {
            command.env_clear();
        }
        for name in &self.remove {
            command.env_remove(name);
        }
        command.envs(self.set.iter().map(|(name, value)| (name, value)));
        Prepared(command)
    }
}

/// The `systemd-run` prefix that starts a process in its own scope of the agents slice, which the
/// daemon sets once it has the slice. Empty on a host with no systemd user manager.
static AGENTS_SCOPE: std::sync::RwLock<Vec<String>> = std::sync::RwLock::new(Vec::new());

/// What `systemd-run --user` reads to reach the user manager.
const BUS: [&str; 2] = ["XDG_RUNTIME_DIR", "DBUS_SESSION_BUS_ADDRESS"];

/// Starts each later command of an [`Env::agents`] environment behind `scope`, as `slice::scope` builds it.
pub fn start_agents_in(scope: Vec<String>) {
    *AGENTS_SCOPE
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = scope;
}

/// A command whose environment an [`Env`] set, the only kind the spawners here start.
pub struct Prepared(Command);

impl std::ops::Deref for Prepared {
    type Target = Command;
    fn deref(&self) -> &Command {
        &self.0
    }
}

impl std::ops::DerefMut for Prepared {
    fn deref_mut(&mut self) -> &mut Command {
        &mut self.0
    }
}

fn held(argv: &[&str], env: &Env) -> Command {
    let mut command = env.command("sh");
    command
        .args(["-c", "read -r _ && exec \"$@\" </dev/null", "sh"])
        .args(argv);
    command.0
}

fn start(
    mut command: Command,
    dir: &Path,
    log: &Path,
    errors: Option<&Path>,
    stdin: Stdio,
    timeout: Duration,
) -> Result<Script, String> {
    let at = |error: std::io::Error| format!("{}: {error}", log.display());
    fs::create_dir_all(log.parent().unwrap_or(dir)).map_err(at)?;
    let out = File::create(log).map_err(at)?;
    let err = match errors {
        Some(errors) => File::create(errors).map_err(at)?,
        None => out.try_clone().map_err(at)?,
    };
    let program = command.get_program().to_string_lossy().into_owned();
    let child = command
        .current_dir(dir)
        .stdin(stdin)
        .stdout(out)
        .stderr(err)
        .process_group(0)
        .spawn()
        .map_err(|error| format!("{program}: {error}"))?;
    Ok(Script {
        child,
        log: log.to_path_buf(),
        timeout,
        started: crate::clock::stopwatch(),
        kept: KEPT,
    })
}

/// Kills the process group `pid` leads, with every child it left.
pub fn kill(pid: u32) {
    let _ = Command::new("kill")
        .args(["-KILL", "--", &format!("-{pid}")])
        .stderr(Stdio::null())
        .status();
}

/// The status of `child` once it ended, after its group is killed with every child it left.
#[cfg(target_os = "linux")]
fn finished(child: &mut Child) -> std::io::Result<Option<std::process::ExitStatus>> {
    match exited(child.id())? {
        true => end_group(child).map(Some),
        false => Ok(None),
    }
}

/// `finished` that reaps before the kill: macOS's waitid with WNOWAIT may never report an exit.
#[cfg(not(target_os = "linux"))]
fn finished(child: &mut Child) -> std::io::Result<Option<std::process::ExitStatus>> {
    let status = child.try_wait()?;
    if status.is_some() {
        kill(child.id());
    }
    Ok(status)
}

/// Whether the child `pid` ended, without reaping it.
#[cfg(target_os = "linux")]
fn exited(pid: u32) -> std::io::Result<bool> {
    loop {
        // SAFETY: an all-zero siginfo_t is valid, and waitid only writes into it.
        let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
        let options = libc::WEXITED | libc::WNOHANG | libc::WNOWAIT;
        // SAFETY: `info` lives for the call. WNOWAIT leaves the child to `Child::wait`.
        if unsafe { libc::waitid(libc::P_PID, pid, &mut info, options) } == 0 {
            // Zeroed when no child of that pid has ended yet.
            return Ok(info.si_signo == libc::SIGCHLD);
        }
        let error = std::io::Error::last_os_error();
        if error.kind() != std::io::ErrorKind::Interrupted {
            return Err(error);
        }
    }
}

/// Kills the group `child` leads, with every child it left, then reaps `child`. Unreaped, its pid
/// still names this group, so the kill cannot reach a group that took the pid after it.
fn end_group(child: &mut Child) -> std::io::Result<std::process::ExitStatus> {
    kill(child.id());
    let _ = child.kill();
    child.wait()
}

impl Script {
    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    /// Keeps the last `bytes` of its output in place of `KEPT`, for a line longer than that.
    pub fn keep(&mut self, bytes: usize) {
        self.kept = bytes;
    }

    /// Lets a script from `spawn_held` run its command.
    pub fn release(&mut self) {
        if let Some(mut stdin) = self.child.stdin.take() {
            let _ = std::io::Write::write_all(&mut stdin, b"\n");
        }
        self.started = crate::clock::stopwatch();
    }

    /// Its status and the tail of its output once it ended, killing its children, or killing it
    /// with them past its timeout; `None` while it runs.
    pub fn poll(&mut self) -> Option<(String, String)> {
        // A script runs once; children it left in the background end with it.
        let status = match finished(&mut self.child) {
            Ok(Some(status)) => status.code().map_or_else(
                || "killed by a signal".to_owned(),
                |code| format!("exit {code}"),
            ),
            Ok(None) if self.started.elapsed() < self.timeout => return None,
            Ok(None) => {
                let _ = end_group(&mut self.child);
                timed_out(self.timeout)
            }
            Err(error) => format!("cannot wait for it: {error}"),
        };
        Some((status, collect_tail(&self.log, self.kept)))
    }
}

/// The status [`Script::poll`] gives a script it killed past `timeout`.
pub fn timed_out(timeout: Duration) -> String {
    format!("timed out after {}s", timeout.as_secs())
}

/// The last `KEPT` bytes of `log`, read without loading the rest, then removes it.
pub fn collect(log: &Path) -> String {
    collect_tail(log, KEPT)
}

/// The last `KEPT` bytes of `text`, as `collect` keeps them of a log.
pub fn tail(text: &str) -> String {
    let bytes = text.as_bytes();
    String::from_utf8_lossy(&bytes[bytes.len().saturating_sub(KEPT)..])
        .trim()
        .to_owned()
}

fn collect_tail(log: &Path, bytes: usize) -> String {
    let mut kept = Vec::new();
    if let Ok(mut file) = File::open(log) {
        let length = file.metadata().map_or(0, |metadata| metadata.len());
        let _ = file.seek(SeekFrom::Start(length.saturating_sub(bytes as u64)));
        let _ = file.take(bytes as u64).read_to_end(&mut kept);
    }
    let _ = fs::remove_file(log);
    String::from_utf8_lossy(&kept).trim().to_owned()
}

/// How a script that [`run_bounded`] ran ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ended {
    /// It exited with this code.
    Exit(i32),
    /// A signal it did not send itself killed it.
    Signal,
    /// It ran past its timeout, and was killed with its process group.
    TimedOut,
    /// It printed more than the cap on `stdout` or `stderr`, and was killed with its process group.
    TooMuch(&'static str),
    /// It could not start.
    CannotStart(String),
}

impl std::fmt::Display for Ended {
    fn fmt(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Ended::Exit(code) => write!(formatter, "exit {code}"),
            Ended::Signal => write!(formatter, "killed by a signal"),
            Ended::TimedOut => write!(formatter, "timed out"),
            Ended::TooMuch(stream) => write!(formatter, "printed too much on {stream}"),
            Ended::CannotStart(error) => write!(formatter, "cannot start: {error}"),
        }
    }
}

/// What [`run_bounded`] kept of one run.
#[derive(Debug, Clone)]
pub struct Bounded {
    pub ended: Ended,
    /// At most the cap of its stdout.
    pub stdout: Vec<u8>,
    /// The last `KEPT` bytes of the at most cap bytes of stderr it read.
    pub stderr: String,
    pub seconds: f64,
}

/// Decides once whether a piece of work goes on to its last part or is cancelled before it.
#[derive(Debug, Default)]
pub struct Cancel(std::sync::atomic::AtomicU8);

const GOING: u8 = 0;
const COMMITTED: u8 = 1;
const CANCELLED: u8 = 2;

impl Cancel {
    /// Whether `cancel` won, so the work must stop.
    pub fn cancelled(&self) -> bool {
        self.0.load(std::sync::atomic::Ordering::SeqCst) == CANCELLED
    }

    /// Claims the last part of the work: false once it is cancelled.
    pub fn commit(&self) -> bool {
        self.claim(COMMITTED)
    }

    /// Cancels the work: false once it claimed its last part.
    pub fn cancel(&self) -> bool {
        self.claim(CANCELLED)
    }

    fn claim(&self, state: u8) -> bool {
        use std::sync::atomic::Ordering::SeqCst;
        match self.0.compare_exchange(GOING, state, SeqCst, SeqCst) {
            Ok(_) => true,
            Err(now) => now == state,
        }
    }
}

/// Execs `argv` in `dir` in its own process group, with only `env` in its environment, writes
/// `input` to its stdin then closes it, and reads both streams as they come. It kills the group
/// once the script ends, at `timeout` counted from the start, once a stream passes `cap` bytes, or
/// once `cancel` is cancelled, which ends it as `Ended::Signal`.
pub fn run_bounded(
    argv: &[String],
    env: &[(String, std::ffi::OsString)],
    dir: &Path,
    input: &[u8],
    timeout: Duration,
    cap: usize,
    cancel: &Cancel,
) -> Bounded {
    use std::io::Write;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    let started = crate::clock::stopwatch();
    let failed = |error: String| Bounded {
        ended: Ended::CannotStart(error),
        stdout: Vec::new(),
        stderr: String::new(),
        seconds: started.elapsed().as_secs_f64(),
    };
    let Some((program, args)) = argv.split_first() else {
        return failed("no program".to_owned());
    };
    let spawned = Command::new(program)
        .args(args)
        .env_clear()
        .envs(env.iter().map(|(name, value)| (name, value)))
        .current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .spawn();
    let mut child = match spawned {
        Ok(child) => child,
        Err(error) => return failed(format!("{program}: {error}")),
    };
    let over = Arc::new(AtomicBool::new(false));
    let mut readers = Vec::new();
    for (name, stream) in [
        (
            "stdout",
            child
                .stdout
                .take()
                .map(|s| Box::new(s) as Box<dyn Read + Send>),
        ),
        (
            "stderr",
            child
                .stderr
                .take()
                .map(|s| Box::new(s) as Box<dyn Read + Send>),
        ),
    ] {
        let kept = Arc::new(Mutex::new(Vec::new()));
        let (done, finished) = std::sync::mpsc::channel::<bool>();
        if let Some(mut stream) = stream {
            let (kept, over) = (Arc::clone(&kept), Arc::clone(&over));
            crate::clock::spawn(move || {
                let mut buffer = [0u8; 8192];
                let mut passed = false;
                loop {
                    match stream.read(&mut buffer) {
                        Ok(0) | Err(_) => break,
                        Ok(read) => {
                            let mut kept = kept.lock().unwrap_or_else(|e| e.into_inner());
                            if kept.len() + read > cap {
                                passed = true;
                                over.store(true, Ordering::SeqCst);
                                break;
                            }
                            kept.extend_from_slice(&buffer[..read]);
                        }
                    }
                }
                let _ = done.send(passed);
            });
        }
        readers.push((name, kept, finished));
    }
    if let Some(mut stdin) = child.stdin.take() {
        let input = input.to_vec();
        // A script that never reads its input holds this thread until it is killed.
        crate::clock::spawn(move || {
            let _ = stdin.write_all(&input);
        });
    }
    let cannot_wait = |error| Ended::CannotStart(format!("cannot wait for it: {error}"));
    // Children it left in the background end with it, so its pipes close.
    let ended = loop {
        if over.load(Ordering::SeqCst) {
            let _ = end_group(&mut child);
            break None;
        }
        match finished(&mut child) {
            Ok(Some(status)) => break Some(status.code().map_or(Ended::Signal, Ended::Exit)),
            Ok(None) if started.elapsed() >= timeout => {
                let _ = end_group(&mut child);
                break Some(Ended::TimedOut);
            }
            Ok(None) if cancel.cancelled() => {
                let _ = end_group(&mut child);
                break Some(Ended::Signal);
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(5)),
            Err(error) => break Some(cannot_wait(error)),
        }
    };
    let mut passed = None;
    let mut streams = Vec::new();
    for (name, kept, finished) in readers {
        if finished.recv_timeout(Duration::from_secs(1)) == Ok(true) {
            passed = passed.or(Some(name));
        }
        let kept = std::mem::take(&mut *kept.lock().unwrap_or_else(|e| e.into_inner()));
        streams.push(kept);
    }
    let ended = match (ended, passed) {
        (Some(Ended::Exit(code)), None) => Ended::Exit(code),
        (_, Some(stream)) => Ended::TooMuch(stream),
        (Some(ended), None) => ended,
        (None, None) => Ended::TooMuch("stdout"),
    };
    let stderr = streams.pop().unwrap_or_default();
    let stdout = streams.pop().unwrap_or_default();
    let tail = &stderr[stderr.len().saturating_sub(KEPT)..];
    Bounded {
        ended,
        stdout,
        stderr: String::from_utf8_lossy(tail).trim().to_owned(),
        seconds: started.elapsed().as_secs_f64(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whether `pid` stops running within 5 s. A zombie counts: its exited parent left it to init.
    fn gone(pid: &str) -> bool {
        let deadline = crate::clock::stopwatch() + Duration::from_secs(5);
        loop {
            let ps = Command::new("ps").args(["-o", "stat=", "-p", pid]).output();
            let stat = String::from_utf8_lossy(&ps.unwrap().stdout)
                .trim()
                .to_owned();
            if stat.is_empty() || stat.starts_with('Z') {
                return true;
            }
            if crate::clock::stopwatch() >= deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn a_polled_script_that_ended_takes_its_background_children_with_it() {
        let dir = std::env::temp_dir().join(format!("priory-script-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let log = dir.join("poll.log");
        let run = "sleep 30 & echo $!";
        let mut script = spawn(run, &Env::persons(), &dir, &log, Duration::from_secs(20)).unwrap();
        let (status, background) = loop {
            if let Some(ended) = script.poll() {
                break ended;
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        assert_eq!(status, "exit 0");
        assert!(gone(&background), "sleep {background} still runs");
    }

    #[test]
    fn a_bounded_script_that_ended_takes_its_background_children_with_it() {
        let dir = std::env::temp_dir();
        let argv = ["sh", "-c", "sleep 30 & echo $!"].map(str::to_owned);
        let env = [("PATH".to_owned(), std::env::var_os("PATH").unwrap())];
        let bounded = run_bounded(
            &argv,
            &env,
            &dir,
            b"",
            Duration::from_secs(20),
            1 << 10,
            &Cancel::default(),
        );
        assert_eq!(bounded.ended, Ended::Exit(0));
        let background = String::from_utf8(bounded.stdout).unwrap();
        assert!(gone(background.trim()), "sleep {background} still runs");
    }

    #[test]
    fn a_scrubbed_env_starts_its_child_without_each_named_variable() {
        let dir = std::env::temp_dir().join(format!("priory-env-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let log = dir.join("env.log");
        // The test's own process holds it, as the daemon holds its secrets.
        let held = std::env::vars()
            .find(|(name, _)| name != "PATH" && !name.is_empty())
            .map(|(name, _)| name)
            .expect("the test runs with a variable besides PATH");
        let env = Env::scrubbed(vec![held.clone()]).set("PRIORY_FAKE_SET", "fake-set-value");
        let run = format!(
            "printenv {held} || echo held-gone; printenv PATH >/dev/null && echo path-kept; printenv PRIORY_FAKE_SET"
        );
        let mut script = spawn(&run, &env, &dir, &log, Duration::from_secs(20)).unwrap();
        let (status, output) = loop {
            if let Some(ended) = script.poll() {
                break ended;
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        assert_eq!(status, "exit 0");
        assert_eq!(output.trim(), "held-gone\npath-kept\nfake-set-value");
        let _ = fs::remove_dir_all(&dir);
    }
}
