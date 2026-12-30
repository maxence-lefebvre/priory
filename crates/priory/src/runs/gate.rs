//! `priory memory` and `priory gate`: the memory gate and the project's gate command.

use crate::inspect::list;
use crate::usage;
use priory_core::memory::{GAVE_UP, Gate};
use priory_core::proof;
use priory_runtime::runtime;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::{Duration, Instant};

/// `priory memory` lists the memory grants, held and waiting.
pub(crate) fn memory(args: Vec<OsString>) -> ExitCode {
    match args.split_first() {
        None => list(
            "id\ttask\tstate\tgb\tcommand\tage\tpid\tflag",
            priory_core::memory::LIST,
        ),
        Some((verb, args)) if verb == "acquire" => acquire(args, false),
        Some((verb, args)) if verb == "lease" => acquire(args, true),
        Some(_) => usage(),
    }
}

/// The exit code of `priory memory acquire` when the gate itself fails, as `env` and `timeout` use.
const GATE_FAILED: u8 = 125;

/// The exit code when the wait passes the factory's `[memory] give_up_after`: `EX_TEMPFAIL`.
const GATE_GAVE_UP: u8 = 75;

/// How long a grant waits without `--timeout`: two runs' grants can wait on each other's promises.
const GATE_TIMEOUT: Duration = Duration::from_secs(60 * 60);

/// Names the file that tells `priory gate` that a command it ran gave up its wait: a gate can exit 75
/// by itself, and a wrapper such as `make` turns 75 into another code.
const GATE_MARKER: &str = "PRIORY_GATE_GAVE_UP";

/// The GB a grant asks for without `--gb`, as Fleet's gate did and agents' instructions assume.
const GATE_GB: f64 = 10.0;

/// Runs a command once the daemon grants it `--gb` GB of memory, and releases the grant when it
/// exits. Exits with the command's code. A `lease` keeps the grant and stops the command when it dies.
fn acquire(args: &[OsString], lease: bool) -> ExitCode {
    let Some(split) = args.iter().position(|arg| arg == "--") else {
        return usage();
    };
    let (mut gb, mut timeout) = (None, None);
    for pair in args[..split].chunks(2) {
        match pair {
            [flag, value] if flag == "--gb" => {
                let Some(value) = value
                    .to_str()
                    .and_then(|value| value.parse::<f64>().ok())
                    .filter(|gb| *gb > 0.0 && gb.is_finite())
                else {
                    return usage();
                };
                gb = Some(value);
            }
            [flag, value] if flag == "--timeout" => {
                let Some(value) = value
                    .to_str()
                    .and_then(|value| value.parse::<jiff::SignedDuration>().ok())
                    .and_then(|value| Duration::try_from(value).ok())
                else {
                    return usage();
                };
                timeout = Some(value);
            }
            _ => return usage(),
        }
    }
    let command = &args[split + 1..];
    let gb = gb.unwrap_or(GATE_GB);
    let Some((program, rest)) = command.split_first() else {
        return usage();
    };
    let failed = |error: String| {
        eprintln!("priory memory: {error}; the command did not run");
        ExitCode::from(GATE_FAILED)
    };
    let path = std::env::var_os("PATH").unwrap_or_default();
    // A name without `/` is looked up on PATH; check it before the command waits for its grant.
    if !program.as_encoded_bytes().contains(&b'/')
        && !std::env::split_paths(&path).any(|dir| executable(&dir.join(program)))
    {
        eprintln!(
            "priory memory: {} is not on PATH ({}); the command did not run",
            program.to_string_lossy(),
            path.to_string_lossy()
        );
        return ExitCode::from(127);
    }
    let acquire = Gate::Acquire {
        bytes: (gb * f64::from(1u32 << 30)) as u64,
        pid: std::process::id(),
        session: std::env::var("PRIORY_SESSION").ok(),
        command: command.join(" ".as_ref()).to_string_lossy().into_owned(),
    };
    // CI cannot replace a leased server, and `--timeout` wins over the factory's limit.
    let gives_up = !lease && timeout.is_none();
    let timeout = timeout.unwrap_or(GATE_TIMEOUT);
    let began = Instant::now();
    let deadline = began + timeout;
    let (mut grant, mut said, mut sent) = (None, String::new(), false);
    // A restart's wait counts against `--timeout` too.
    let through_restart = |home: &Path, line: &str, wait: Duration| {
        let left = deadline.saturating_duration_since(Instant::now());
        runtime::call_retrying(home, line, wait, left)
    };
    // The daemon keeps a waiting grant while this process lives, so a lost reply or a daemon
    // restart only delays the next poll of the same grant.
    let grant = loop {
        let asked = match grant {
            Some(grant) => call(
                &Gate::Poll {
                    grant,
                    waited: gives_up.then(|| began.elapsed().as_secs()),
                    wait: true,
                },
                through_restart,
            ),
            None => call(&acquire, through_restart),
        };
        sent |= !matches!(&asked, Err(error) if error.starts_with(runtime::NO_DAEMON));
        let reply = match asked {
            Ok(Ok(reply)) => {
                let (id, _) = reply.split_once(' ').unwrap_or_default();
                grant = Some(id.parse().expect("the daemon replies with the grant id"));
                reply
            }
            Ok(Err(error)) => return failed(error),
            // Only an `Acquire` no daemon ever read is safe to give up: one that may have
            // arrived has a grant that lives while this process does.
            Err(error) if !sent && error.starts_with(runtime::NO_DAEMON) => {
                return failed(error);
            }
            Err(error) => format!(
                "{} waits: {error}",
                grant.map_or("?".into(), |id| id.to_string())
            ),
        };
        if let (Some(grant), true) = (grant, reply.ends_with(" held")) {
            break grant;
        }
        if let Some((_, why)) = reply.split_once(GAVE_UP) {
            eprintln!("priory memory: {why}; the command did not run: let CI run it");
            if let Some(marker) = std::env::var_os(GATE_MARKER) {
                let _ = std::fs::File::create_new(marker);
            }
            return ExitCode::from(GATE_GAVE_UP);
        }
        if said != reply {
            eprintln!("priory memory: grant {reply} for {gb} GB");
            said = reply;
        }
        if Instant::now() >= deadline {
            let Some(grant) = grant else {
                return failed(format!("no grant after {timeout:?}"));
            };
            let _ = gate(&Gate::Release { grant });
            return failed(format!("grant {grant} still waits after {timeout:?}"));
        }
        std::thread::sleep(Duration::from_millis(250));
    };
    let status = if lease {
        leased(program, rest)
    } else {
        match held(program, rest, grant) {
            Ok(status) => status,
            Err(error) => {
                let _ = gate(&Gate::Release { grant });
                return failed(error);
            }
        }
    };
    if let Err(error) = gate(&Gate::Release { grant }) {
        eprintln!(
            "priory memory: grant {grant} stays until the daemon sees this process end: {error}"
        );
    }
    match status {
        Ok(status) => {
            use std::os::unix::process::ExitStatusExt;
            let code = status
                .code()
                .or_else(|| status.signal().map(|signal| 128 + signal));
            ExitCode::from(code.unwrap_or(1) as u8)
        }
        Err(error) => {
            eprintln!("priory memory: {}: {error}", program.to_string_lossy());
            ExitCode::from(127)
        }
    }
}

fn executable(file: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(file)
        .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
}

/// Runs a command that holds `grant` from before it starts: a shell waits for a go-ahead on a pipe,
/// the daemon takes its pid, and only then it execs the command. A holder that dies first closes
/// the pipe, so the command never runs without its grant.
fn held(
    program: &OsString,
    rest: &[OsString],
    grant: i64,
) -> Result<std::io::Result<std::process::ExitStatus>, String> {
    use std::io::Write;
    use std::os::fd::AsRawFd;
    if !cfg!(target_os = "linux") {
        return held_without_proc(program, rest, grant);
    }
    let (reader, mut writer) = std::io::pipe().map_err(|error| error.to_string())?;
    // The shell opens the pipe's read end through /proc by this pid, not $PPID, which a dead holder turns into init, and which keeps the command's stdin as it was.
    let wait = format!(
        "read -r _ <\"/proc/{}/fd/{}\" && exec \"$@\"",
        std::process::id(),
        reader.as_raw_fd()
    );
    let mut child = match Command::new("sh")
        .args(["-c", &wait, "sh"])
        .arg(program)
        .args(rest)
        .spawn()
    {
        Ok(child) => child,
        Err(error) => return Ok(Err(error)),
    };
    let taken = take(&mut child, grant);
    if let Err(error) =
        taken.and_then(|_| writer.write_all(b"\n").map_err(|error| error.to_string()))
    {
        let _ = child.kill();
        let _ = child.wait();
        return Err(error);
    }
    drop(writer);
    Ok(child.wait())
}

/// Has the daemon take the pid of `child` for `grant`, through a restart of the daemon.
fn take(child: &mut std::process::Child, grant: i64) -> Result<String, String> {
    let run = Gate::Run {
        grant,
        pid: child.id(),
    };
    // The daemon takes the same pid again, so a lost reply only delays the hand-over.
    let mut said = String::new();
    loop {
        match call(&run, runtime::call_through_restart) {
            Err(error) if matches!(child.try_wait(), Ok(None)) => {
                if said != error {
                    eprintln!("priory memory: grant {grant} waits to start its command: {error}");
                    said = error;
                }
                std::thread::sleep(Duration::from_millis(250));
            }
            taken => break taken.flatten(),
        }
    }
}

/// `held` where no `/proc` reaches the holder's pipe, as on macOS: the shell waits for a go-ahead
/// file instead, and gives up once this process, the holder, is gone.
fn held_without_proc(
    program: &OsString,
    rest: &[OsString],
    grant: i64,
) -> Result<std::io::Result<std::process::ExitStatus>, String> {
    let now = std::time::SystemTime::now();
    let nanos = now
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_nanos());
    let name = format!("{grant}-{nanos}");
    let folder = go_ahead_folder(&std::env::temp_dir(), &name)?;
    let mut child = match waiting(&folder, std::process::id(), program, rest).spawn() {
        Ok(child) => child,
        Err(error) => {
            let _ = std::fs::remove_dir(&folder);
            return Ok(Err(error));
        }
    };
    let taken = take(&mut child, grant);
    if let Err(error) = taken.and_then(|_| {
        std::fs::File::create_new(folder.join("go"))
            .map(drop)
            .map_err(|error| format!("{}: {error}", folder.display()))
    }) {
        let _ = child.kill();
        let _ = child.wait();
        let _ = std::fs::remove_dir_all(&folder);
        return Err(error);
    }
    Ok(child.wait())
}

/// Makes the folder of a go-ahead file, which only its owner can enter, and never takes one that is
/// already there: another user may have planted it.
fn go_ahead_folder(parent: &Path, name: &str) -> Result<PathBuf, String> {
    use std::os::unix::fs::DirBuilderExt;
    let folder = parent.join(format!("priory-go-{}-{name}", std::process::id()));
    std::fs::DirBuilder::new()
        .mode(0o700)
        .create(&folder)
        .map_err(|error| format!("{}: {error}", folder.display()))?;
    Ok(folder)
}

/// A shell that runs the command once `go` is in `folder`, or exits once process `holder` is gone.
fn waiting(folder: &Path, holder: u32, program: &OsString, rest: &[OsString]) -> Command {
    let wait = "while [ ! -f \"$1/go\" ]; do \
                kill -0 \"$2\" 2>/dev/null || { rm -rf \"$1\"; exit 125; }; sleep 0.05; done; \
                rm -rf \"$1\"; shift 2; exec \"$@\"";
    let mut command = Command::new("sh");
    command
        .args(["-c", wait, "sh"])
        .arg(folder)
        .arg(holder.to_string())
        .arg(program)
        .args(rest);
    command
}

/// Runs a leased command in the process group of a guard that stops the group once its pipe from
/// this process closes, however this process ends.
fn leased(program: &OsString, rest: &[OsString]) -> std::io::Result<std::process::ExitStatus> {
    use std::os::unix::process::CommandExt;
    use std::process::Stdio;
    let guard = Command::new("sh")
        .args([
            "-c",
            "trap '' TERM; read _; kill -TERM -$$; sleep 5; kill -KILL -$$",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .map_err(|error| std::io::Error::other(format!("its guard did not start: {error}")))?;
    let status = Command::new(program)
        .args(rest)
        .stdin(Stdio::null())
        .process_group(guard.id() as i32)
        .spawn()
        .and_then(|mut child| child.wait());
    // Dropping the guard closes its pipe, so it also stops what the command left behind.
    drop(guard);
    status
}

/// Sends `gate` to the daemon and returns its reply.
pub(crate) fn gate(gate: &Gate) -> Result<String, String> {
    call(gate, runtime::call_through_restart)?
}

/// Sends `gate` to the daemon with `send` and returns its reply, or why none came.
fn call(
    gate: &Gate,
    send: impl Fn(&Path, &str, Duration) -> Result<String, String>,
) -> Result<Result<String, String>, String> {
    let line = serde_json::to_string(gate).expect("a gate message serializes");
    let reply = send(&runtime::home(), &line, runtime::REPLY)?;
    serde_json::from_str(&reply).map_err(|error| format!("unreadable reply {reply:?}: {error}"))
}

/// `priory gate`, from a run's pane: runs the factory's gate in the run's task worktree at its head,
/// records the run with the daemon unless a command in it gave up its wait for memory, and exits with the gate's code, or 1 when a signal killed it.
pub(crate) fn project_gate() -> ExitCode {
    let Some(session) = std::env::var("PRIORY_SESSION")
        .ok()
        .filter(|id| !id.is_empty())
    else {
        eprintln!("priory gate: PRIORY_SESSION is unset; run it from a run's pane");
        return ExitCode::FAILURE;
    };
    let call = |line: &proof::Line| {
        let line = serde_json::to_string(line).expect("a gate line serializes");
        runtime::call_through_restart(&runtime::home(), &line, runtime::REPLY).and_then(|reply| {
            serde_json::from_str::<Result<String, String>>(&reply)
                .map_err(|error| format!("unreadable reply {reply:?}: {error}"))?
        })
    };
    let started = call(&proof::Line::Start {
        session: session.clone(),
    })
    .and_then(|reply| {
        serde_json::from_str::<proof::Started>(&reply)
            .map_err(|error| format!("unreadable start {reply:?}: {error}"))
    });
    let started = match started {
        Ok(started) => started,
        Err(error) => {
            eprintln!("priory gate: {error}");
            return ExitCode::FAILURE;
        }
    };
    // The gate tests what is checked out, so a record for the branch head needs the two to match.
    let checked_out = || {
        priory_runtime::runtime::git(Path::new(&started.worktree))
            .args(["rev-parse", "HEAD"])
            .output()
            .ok()
            .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
            .unwrap_or_default()
    };
    let away = |at: String| {
        eprintln!(
            "priory gate: the worktree is at {at}, not at the head of its branch, {}: check out the branch, then run it again",
            started.commit
        );
        ExitCode::FAILURE
    };
    let at = checked_out();
    if at != started.commit {
        return away(at);
    }
    let nanos = jiff::Timestamp::now().as_nanosecond();
    let marker = std::env::temp_dir().join(format!("priory-gate-{}-{nanos}", std::process::id()));
    let clock = Instant::now();
    let ran = run_copied(
        Command::new("sh")
            .args(["-c", &started.command])
            .env(GATE_MARKER, &marker)
            .current_dir(&started.worktree),
    );
    let gave_up = std::fs::remove_file(&marker).is_ok();
    let (exit, error) = match ran {
        // shortcut: a gate killed by a signal records -1, the way a shell would not; fine for a proof.
        Ok((status, error)) => (status.code().unwrap_or(-1), error),
        Err(error) => {
            eprintln!("priory gate: cannot run sh: {error}");
            return ExitCode::FAILURE;
        }
    };
    let at = checked_out();
    if at != started.commit {
        return away(at);
    }
    if gave_up && exit != 0 {
        eprintln!("priory gate: not recorded: a command in the gate gave up its wait for memory");
        return ExitCode::from(u8::try_from(exit).unwrap_or(1));
    }
    let recorded = call(&proof::Line::Ran {
        session,
        commit: started.commit,
        exit,
        duration_ms: clock.elapsed().as_millis() as u64,
        error,
    });
    match recorded {
        Ok(text) => eprintln!("priory gate: {text}"),
        Err(error) => {
            eprintln!("priory gate: the gate ran, and the daemon did not record it: {error}");
            return ExitCode::FAILURE;
        }
    }
    ExitCode::from(u8::try_from(exit).unwrap_or(1))
}

/// Runs `gate` with its output copied to this pane line by line, stdout to stdout and stderr to
/// stderr, and returns its status and the first line that names an error: stderr's first, else
/// stdout's, so the same failure gives the same line however the two streams interleave.
fn run_copied(gate: &mut Command) -> std::io::Result<(std::process::ExitStatus, Option<String>)> {
    use std::io::{BufRead, Write};
    use std::sync::{Arc, Mutex, PoisonError};
    let mut child = gate
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()?;
    let (done, finished) = std::sync::mpsc::channel();
    let copy = |from: Box<dyn std::io::Read + Send>, mut to: Box<dyn Write + Send>| {
        let first = Arc::new(Mutex::new(None::<String>));
        let (kept, done) = (first.clone(), done.clone());
        std::thread::spawn(move || {
            let mut from = std::io::BufReader::new(from);
            let mut line = Vec::new();
            while from.read_until(b'\n', &mut line).is_ok_and(|read| read > 0) {
                let _ = to.write_all(&line).and_then(|()| to.flush());
                let mut kept = kept.lock().unwrap_or_else(PoisonError::into_inner);
                if kept.is_none() {
                    *kept = priory_core::breaker::error_line(&String::from_utf8_lossy(&line));
                }
                line.clear();
            }
            let _ = done.send(());
        });
        first
    };
    let mut firsts = Vec::new();
    if let Some(stderr) = child.stderr.take() {
        firsts.push(copy(Box::new(stderr), Box::new(std::io::stderr())));
    }
    if let Some(stdout) = child.stdout.take() {
        firsts.push(copy(Box::new(stdout), Box::new(std::io::stdout())));
    }
    let status = child.wait()?;
    // A process the gate left running may hold the pipes open, so the copies get a short while.
    let by = Instant::now() + Duration::from_secs(2);
    for _ in 0..firsts.len() {
        if finished
            .recv_timeout(by.saturating_duration_since(Instant::now()))
            .is_err()
        {
            break;
        }
    }
    let error = firsts
        .iter()
        .find_map(|first| first.lock().unwrap_or_else(PoisonError::into_inner).clone());
    Ok((status, error))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_gate_that_prints_errors_to_both_streams_gives_stderrs_first_line() {
        let (status, error) = run_copied(Command::new("sh").args([
            "-c",
            "echo 'test a ... FAILED'; sleep 0.2; echo 'error: b' >&2; echo 'error: c' >&2; exit 3",
        ]))
        .unwrap();
        assert_eq!(status.code(), Some(3));
        assert_eq!(error.as_deref(), Some("error: b"));
        let (_, error) =
            run_copied(Command::new("sh").args(["-c", "echo 'test a ... FAILED'; exit 1"]))
                .unwrap();
        assert_eq!(error.as_deref(), Some("test a ... FAILED"));
    }

    use std::os::unix::fs::PermissionsExt;

    /// A fresh folder, removed when the test ends.
    struct Dir(PathBuf);

    impl Dir {
        fn new(name: &str) -> Dir {
            let dir = std::env::temp_dir().join(format!("priory-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir(&dir).unwrap();
            Dir(dir)
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn touch(file: &Path, dir: &Dir, holder: u32) -> Command {
        waiting(&dir.0.join("f"), holder, &"touch".into(), &[file.into()])
    }

    #[test]
    fn only_its_owner_enters_a_go_ahead_folder_and_a_planted_one_is_refused() {
        let dir = Dir::new("go-folder");
        let folder = go_ahead_folder(&dir.0, "1").unwrap();
        let mode = std::fs::metadata(&folder).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
        assert!(go_ahead_folder(&dir.0, "1").is_err());
        std::fs::write(folder.with_file_name("planted"), "").unwrap();
        std::os::unix::fs::symlink(
            "planted",
            folder.with_file_name(format!("priory-go-{}-2", std::process::id())),
        )
        .unwrap();
        assert!(go_ahead_folder(&dir.0, "2").is_err());
    }

    #[test]
    fn a_command_runs_after_its_go_ahead_file_and_not_for_a_folder_of_that_name() {
        let dir = Dir::new("go-runs");
        let (folder, ran) = (dir.0.join("f"), dir.0.join("ran"));
        std::fs::create_dir_all(folder.join("go")).unwrap();
        let mut child = touch(&ran, &dir, std::process::id()).spawn().unwrap();
        std::thread::sleep(Duration::from_millis(300));
        assert!(child.try_wait().unwrap().is_none() && !ran.exists());
        std::fs::remove_dir(folder.join("go")).unwrap();
        std::fs::write(folder.join("go"), "").unwrap();
        assert!(child.wait().unwrap().success());
        assert!(ran.exists() && !folder.exists());
    }

    #[test]
    fn a_command_whose_holder_is_gone_never_runs() {
        let dir = Dir::new("go-gone");
        let (folder, ran) = (dir.0.join("f"), dir.0.join("ran"));
        std::fs::create_dir(&folder).unwrap();
        let mut holder = Command::new("true").spawn().unwrap();
        holder.wait().unwrap();
        let status = touch(&ran, &dir, holder.id()).status().unwrap();
        assert_eq!(status.code(), Some(125));
        assert!(!ran.exists() && !folder.exists());
    }
}
