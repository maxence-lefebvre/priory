use super::*;

/// Priory's own directory: `PRIORY_HOME`, else `$XDG_STATE_HOME/priory-oss`, else `~/.local/state/priory-oss`.
pub fn home() -> PathBuf {
    if let Some(home) = std::env::var_os("PRIORY_HOME").filter(|home| !home.is_empty()) {
        return PathBuf::from(home);
    }
    let state = std::env::var_os("XDG_STATE_HOME")
        .filter(|state| !state.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/state")
        });
    state.join("priory-oss")
}

/// The path hooks and MCP servers run Priory by: `PRIORY_EXE`, else the absolute path Priory was
/// invoked by, else its resolved binary. Codex keys hook trust on the command, so a path that
/// survives upgrades, such as a profile link rather than a Nix store path, keeps that trust.
pub fn exe() -> Result<PathBuf, String> {
    if let Some(exe) = std::env::var_os("PRIORY_EXE").filter(|exe| !exe.is_empty()) {
        return Ok(PathBuf::from(exe));
    }
    if let Some(invoked) = std::env::args_os().next().map(PathBuf::from)
        && invoked.is_absolute()
    {
        return Ok(invoked);
    }
    std::env::current_exe().map_err(|error| error.to_string())
}

static COMMAND_TIMEOUT: OnceLock<Duration> = OnceLock::new();

/// Sets how long one git, gh or tmux command may run, once per process; 5 minutes when unset.
pub fn bound_commands(timeout: Duration) {
    let _ = COMMAND_TIMEOUT.set(timeout);
}

pub fn command_timeout() -> Duration {
    COMMAND_TIMEOUT
        .get()
        .copied()
        .unwrap_or(Duration::from_secs(300))
}

/// How long the loop waits for a network call, or for git on a worktree it sweeps.
pub const LOOP_TIMEOUT: Duration = Duration::from_secs(30);

/// `LOOP_TIMEOUT`, or the command timeout when that is shorter.
pub fn loop_timeout() -> Duration {
    LOOP_TIMEOUT.min(command_timeout())
}

thread_local! {
    /// When the work in `as_one` must end, on the thread that runs it.
    static ENDS: std::cell::Cell<Option<Instant>> = const { std::cell::Cell::new(None) };
}

/// Runs `work`, whose `soon` commands share one `loop_timeout`.
pub(crate) fn as_one<T>(work: impl FnOnce() -> T) -> T {
    as_one_within(loop_timeout(), work)
}

/// As `as_one`, with `limit` to share.
pub(crate) fn as_one_within<T>(limit: Duration, work: impl FnOnce() -> T) -> T {
    let before = ENDS.replace(Some(crate::clock::stopwatch() + limit));
    let done = work();
    ENDS.set(before);
    done
}

/// What is left of `loop_timeout`, or of the `as_one` around.
pub(crate) fn loop_left() -> Duration {
    ENDS.get()
        .map_or_else(loop_timeout, left)
        .min(loop_timeout())
}

/// As `run`, giving up after `loop_timeout`, or at the end of the `as_one` around.
pub(crate) fn soon(command: &mut Command) -> Result<String, String> {
    within(command, loop_left())
}

/// As `soon`, returning the command's stdout as it wrote it.
pub(crate) fn soon_raw(command: &mut Command) -> Result<Vec<u8>, String> {
    fed_raw_within(command, None, loop_left())
}

/// As `soon`, with `input` on the command's stdin.
pub(crate) fn fed_soon(command: &mut Command, input: Vec<u8>) -> Result<String, String> {
    fed_raw_within(command, Some(input), loop_left())
        .map(|out| String::from_utf8_lossy(&out).into_owned())
}

pub(crate) fn within(command: &mut Command, timeout: Duration) -> Result<String, String> {
    fed_raw_within(command, None, timeout).map(|out| String::from_utf8_lossy(&out).into_owned())
}

/// Whether `error` is of a command that ran past its deadline.
pub fn timed_out(error: &str) -> bool {
    error.contains("timed out after ")
}

/// Runs `command` in its own process group and returns its output, or `None` when it ran past the
/// command timeout. Then it kills the whole group, so a hung fetch cannot stop the daemon's one
/// thread, and no child that ignores TERM keeps the output pipe open.
pub fn output_within(command: &mut Command) -> std::io::Result<Option<Output>> {
    fed_within(command, None, command_timeout())
}

/// How long a killed command may take to end before its caller goes on.
pub(super) const REAP: Duration = Duration::from_secs(1);

/// As `output_within`, with `input` written to the command's stdin, and `timeout` as its deadline.
pub fn fed_within(
    command: &mut Command,
    input: Option<Vec<u8>>,
    timeout: Duration,
) -> std::io::Result<Option<Output>> {
    spawned_within(command, input, timeout)?
}

/// As `fed_within`, with the error of a command that never started apart, as the outer one.
pub(crate) fn spawned_within(
    command: &mut Command,
    input: Option<Vec<u8>>,
    timeout: Duration,
) -> std::io::Result<std::io::Result<Option<Output>>> {
    let stdin = if input.is_some() {
        Stdio::piped()
    } else {
        Stdio::null()
    };
    let mut child = command
        .stdin(stdin)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .spawn()?;
    let _running = crate::ticks::running(command);
    let group = child.id();
    let stdin = child.stdin.take();
    let (sender, receiver) = mpsc::channel();
    crate::clock::spawn(move || {
        // Its output is read while it takes its input: a command that fills the output pipe first
        // would wait for its reader, and the writer for it.
        let writer = crate::clock::spawn(move || match (stdin, input) {
            (Some(mut stdin), Some(input)) => stdin.write_all(&input),
            _ => Ok(()),
        });
        let output = child.wait_with_output();
        let written = writer.join().expect("the writer does not panic");
        // A command that failed before reading its input explains itself better than the pipe.
        sender.send(output.and_then(|output| match written {
            Err(error)
                if error.kind() == std::io::ErrorKind::BrokenPipe && !output.status.success() =>
            {
                Ok(output)
            }
            written => written.map(|()| output),
        }))
    });
    if let Ok(output) = receiver.recv_timeout(timeout) {
        return Ok(output.map(Some));
    }
    crate::script::kill(group);
    // A process blocked on a hung mount outlives SIGKILL, so its end is not waited for without bound.
    let _ = receiver.recv_timeout(REAP);
    Ok(Ok(None))
}

/// Starts `curl` POSTing the JSON in `body` to `url`, without waiting for it. It prints the HTTP
/// status on stdout. `curl` gives up after the command timeout, and `--disable` skips a `.curlrc`.
/// Any header lines in the file `headers` go too, so no credential shows in the process list.
pub fn post_json(
    url: &str,
    headers: Option<&Path>,
    body: &Path,
) -> std::io::Result<std::process::Child> {
    let mut command = post(url, body);
    command.args(["--header", "Content-Type: application/json"]);
    if let Some(headers) = headers {
        command
            .arg("--header")
            .arg(format!("@{}", headers.display()));
    }
    command.spawn()
}

/// As `post_json`, for a Web Push request: HTTPS only, with the header lines in the file `headers`,
/// so no credential shows in the process list.
pub fn post_push(url: &str, headers: &Path, body: &Path) -> std::io::Result<std::process::Child> {
    post(url, body)
        .args(["--proto", "=https", "--header"])
        .arg(format!("@{}", headers.display()))
        .spawn()
}

pub(super) fn post(url: &str, body: &Path) -> Command {
    let mut command = Command::new("curl");
    command
        .args([
            "--disable",
            "--silent",
            "--show-error",
            "--output",
            "/dev/null",
        ])
        .args([
            "--write-out",
            "%{http_code}",
            "--connect-timeout",
            "10",
            "--max-time",
        ])
        .arg(command_timeout().as_secs().max(1).to_string())
        .arg("--data-binary")
        .arg(format!("@{}", body.display()))
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command
}

/// Runs `command` and returns its stdout, or an error naming it with its stderr.
pub fn run(command: &mut Command) -> Result<String, String> {
    fed(command, None)
}

/// As `run`, with `input` on the command's stdin.
pub(super) fn fed(command: &mut Command, input: Option<Vec<u8>>) -> Result<String, String> {
    fed_raw(command, input).map(|out| String::from_utf8_lossy(&out).into_owned())
}

/// As `fed`, returning the command's stdout as it wrote it.
pub(crate) fn fed_raw(command: &mut Command, input: Option<Vec<u8>>) -> Result<Vec<u8>, String> {
    fed_raw_within(command, input, command_timeout())
}

/// As `fed_raw`, giving up after `timeout`.
pub(crate) fn fed_raw_within(
    command: &mut Command,
    input: Option<Vec<u8>>,
    timeout: Duration,
) -> Result<Vec<u8>, String> {
    let output = fed_within(command, input, timeout)
        .map_err(|error| format!("{command:?}: {error}"))?
        .ok_or_else(|| {
            // Rounded up, since what is left of a deadline is just under it.
            format!(
                "{command:?}: timed out after {}s",
                timeout.as_secs_f64().ceil()
            )
        })?;
    if !output.status.success() {
        return Err(format!(
            "{command:?}: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(output.stdout)
}
