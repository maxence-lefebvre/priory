use super::*;

/// The socket a tmux client of this process uses: the one `TMUX` names, else
/// `$TMUX_TMPDIR/tmux-<uid>/default`, with `/tmp` when `TMUX_TMPDIR` is unset.
pub(crate) fn tmux_socket() -> PathBuf {
    let set = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty());
    if let Some(socket) = set("TMUX").and_then(|tmux| {
        let tmux = tmux.to_string_lossy().into_owned();
        tmux.split(',').next().map(PathBuf::from)
    }) {
        return socket;
    }
    tmux_socket_in(&set("TMUX_TMPDIR").map_or_else(|| PathBuf::from("/tmp"), PathBuf::from))
}

/// The `TMUX_TMPDIR` that reaches the tmux server this process reaches, unless `TMUX` names a
/// socket no `TMUX_TMPDIR` names.
pub fn tmux_tmpdir() -> Result<PathBuf, String> {
    let socket = tmux_socket();
    let user = format!("tmux-{}", uid());
    socket
        .parent()
        .filter(|_| socket.file_name() == Some("default".as_ref()))
        .filter(|dir| dir.file_name() == Some(user.as_ref()))
        .and_then(Path::parent)
        .map(Path::to_path_buf)
        .ok_or_else(|| {
            format!(
                "the tmux socket {} is not one TMUX_TMPDIR names: start the daemon's tmux server on its default socket",
                socket.display()
            )
        })
}

/// The default socket of a tmux server started with `TMUX_TMPDIR` set to `dir`.
pub fn tmux_socket_in(dir: &Path) -> PathBuf {
    dir.join(format!("tmux-{}", uid())).join("default")
}

/// Refuses a tmux socket path that cannot be bound, before tmux fails on it at the end of a long
/// error.
pub(crate) fn tmux_socket_fits(socket: &Path) -> Result<(), String> {
    let length = socket.as_os_str().len();
    if length < 108 {
        return Ok(());
    }
    Err(format!(
        "the tmux socket path {} is {length} bytes, over the 108-byte limit of a Unix socket; set \
         TMUX_TMPDIR to a shorter folder, such as /tmp",
        socket.display()
    ))
}

/// `stderr` as one line.
pub fn one_line(stderr: &str) -> String {
    let lines: Vec<_> = stderr
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    lines.join("; ")
}

/// The first `fatal:` line of git's `stderr`, which names the cause where a warning may come first,
/// else all of `stderr` as one line.
pub fn fatal_line(stderr: &str) -> String {
    match stderr.lines().find(|line| line.contains("fatal:")) {
        Some(line) => line.trim().to_owned(),
        None => one_line(stderr),
    }
}

/// Runs the rest under `direnv exec "$1"`, with direnv's stderr in `$0/direnv.error`. When direnv
/// failed before the harness started, which no `$0/direnv.started` tells, it marks
/// `$0/direnv.failed` and runs the rest without the `.envrc`.
/// direnv alone gets the run's private `XDG_DATA_HOME`. The harness gets the old one, or the one the
/// `.envrc` exports.
pub(crate) const DIRENV_EXEC: &str = r#"s=$0 d=$1; shift
PRIORY_DATA_HOME=${XDG_DATA_HOME-} XDG_DATA_HOME=$DIRENV_CONFIG/data direnv exec "$d" sh -c ': > "$0"; exec 2>&3 3>&-
if [ "${XDG_DATA_HOME-}" = "$1" ]; then
  if [ -n "${PRIORY_DATA_HOME-}" ]; then XDG_DATA_HOME=$PRIORY_DATA_HOME; else unset XDG_DATA_HOME; fi
fi
unset PRIORY_DATA_HOME; shift; exec "$@"' "$s/direnv.started" "$DIRENV_CONFIG/data" "$@" 3>&2 2>"$s/direnv.error"
c=$?; [ -e "$s/direnv.started" ] && exit $c; : > "$s/direnv.failed"; exec "$@""#;

/// The folder where a run under direnv leaves `direnv.started` and `direnv.error`: its spool, which
/// a jail binds writable.
pub fn direnv_spool(home: &Path, session: &str) -> PathBuf {
    let home = fs::canonicalize(home).unwrap_or_else(|_| home.to_path_buf());
    crate::jail::spool_dir(&home, session)
}

/// What direnv wrote to stderr when it kept the run `session` from starting in its `.envrc`, if it
/// did.
pub fn direnv_failed(home: &Path, session: &str) -> Option<String> {
    let spool = direnv_spool(home, session);
    if !spool.join("direnv.failed").exists() {
        return None;
    }
    let error = read_regular(&spool.join("direnv.error"), 64 << 10).unwrap_or_default();
    Some(String::from_utf8_lossy(&error).into_owned())
}

// Not libc's, which would be a new dependency for a few numbers.
#[cfg(all(
    target_os = "linux",
    any(
        target_arch = "aarch64",
        target_arch = "arm",
        target_arch = "powerpc64"
    )
))]
pub(crate) const O_NOFOLLOW: i32 = 0o100000;
#[cfg(all(
    target_os = "linux",
    not(any(
        target_arch = "aarch64",
        target_arch = "arm",
        target_arch = "powerpc64"
    ))
))]
pub(crate) const O_NOFOLLOW: i32 = 0o400000;
#[cfg(all(
    target_os = "linux",
    any(
        target_arch = "aarch64",
        target_arch = "arm",
        target_arch = "powerpc64"
    )
))]
pub(crate) const O_DIRECTORY: i32 = 0o40000;
#[cfg(all(
    target_os = "linux",
    not(any(
        target_arch = "aarch64",
        target_arch = "arm",
        target_arch = "powerpc64"
    ))
))]
pub(crate) const O_DIRECTORY: i32 = 0o200000;
#[cfg(target_os = "linux")]
pub(crate) const O_PATH: i32 = 0o10000000;
#[cfg(target_os = "macos")]
const O_NOFOLLOW: i32 = 0x100;
#[cfg(target_os = "linux")]
const O_NONBLOCK: i32 = 0o4000;
#[cfg(target_os = "macos")]
const O_NONBLOCK: i32 = 0x4;

/// The first `cap` bytes of the regular file at `path`, which an agent can write: no symlink is
/// followed, and no FIFO blocks the daemon.
pub(crate) fn read_regular(path: &Path, cap: u64) -> std::io::Result<Vec<u8>> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(O_NOFOLLOW | O_NONBLOCK)
        .open(path)?;
    if !file.metadata()?.is_file() {
        return Err(std::io::Error::other("not a regular file"));
    }
    let mut bytes = Vec::new();
    file.take(cap).read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// How long ago direnv handed the run `session` over to its harness, with or without the `.envrc`,
/// if it did.
pub fn direnv_handed(home: &Path, session: &str) -> Option<Duration> {
    let spool = direnv_spool(home, session);
    ["direnv.started", "direnv.failed"]
        .iter()
        .find_map(|name| fs::metadata(spool.join(name)).ok()?.modified().ok())
        .map(|at| at.elapsed().unwrap_or_default())
}

/// Whether the run `session` started under direnv is still loading its `.envrc`.
pub fn direnv_loading(home: &Path, session: &str) -> bool {
    let spool = direnv_spool(home, session);
    spool.join("direnv.error").exists()
        && !spool.join("direnv.started").exists()
        && !spool.join("direnv.failed").exists()
}

/// Starts the harness in a detached tmux session, with hooks that report to this daemon. The same
/// tmux command tags the new pane with the run's session id, so a crash cannot leave it untagged.
pub fn launch(harness: &dyn Harness, launch: &Launch) -> Result<(), NotStarted> {
    tmux_socket_fits(&tmux_socket())?;
    let exe = exe()?;
    if let Some((file, text)) = harness.file(launch) {
        fs::create_dir_all(file.parent().expect("the file has a parent"))
            .and_then(|()| fs::write(&file, text))
            .map_err(|error| format!("{}: {error}", file.display()))?;
    }
    if let Some((file, text)) = harness.private_file(&exe, launch) {
        write_private(&file, text.as_bytes())
            .map_err(|error| format!("{}: {error}", file.display()))?;
    }
    // A server started elsewhere holds them in its global environment, which the new pane and its
    // `.envrc` inherit, so they go before the session starts. A server not yet running starts
    // without them below, so this call's failure changes nothing.
    if let Some((first, rest)) = launch.hidden.split_first() {
        let mut unset = tmux();
        unset.args(["set-environment", "-g", "-u", first]);
        for name in rest {
            unset.args([";", "set-environment", "-g", "-u", name]);
        }
        let _ = asked(&mut unset);
    }
    let mut command = new_session();
    for name in launch.hidden {
        command.env_remove(name);
    }
    command
        .args(["-d", "-x", "200", "-y", "50", "-s", launch.tmux, "-c"])
        .arg(launch.dir)
        .arg("-e")
        .arg(format!("PRIORY_HOME={}", launch.home.display()))
        .arg("-e")
        .arg(format!("PRIORY_SESSION={}", launch.session));
    // A tmux server started elsewhere has its own, and the hooks must find this daemon's socket.
    if let Some(run) = std::env::var_os("XDG_RUNTIME_DIR").filter(|run| !run.is_empty()) {
        command
            .arg("-e")
            .arg(format!("XDG_RUNTIME_DIR={}", run.to_string_lossy()));
    }
    command.args(launch.env.iter().flat_map(|variable| ["-e", variable]));
    if let Some(account) = launch.account {
        command
            .arg("-e")
            .arg(format!("CLAUDE_CONFIG_DIR={}", account.display()));
    }
    if let Some(folder) = launch.direnv {
        command
            .arg("-e")
            .arg(format!("DIRENV_CONFIG={}", folder.display()));
    }
    command.arg("--");
    if launch.confined {
        let gh = gh_config_dir(launch.home, launch.session);
        let _ = fs::remove_dir_all(&gh);
        fs::create_dir_all(&gh).map_err(|error| format!("{}: {error}", gh.display()))?;
        // A jail clears the variables itself; here the shell does.
        if launch.jail.is_none() {
            command
                .args(["sh", "-c", &short_list(harness, launch, &[])])
                .arg("sh");
        }
    }
    // The real path, since a jail binds the spool there and reads the file inside.
    let secrets = (!launch.secrets.is_empty()).then(|| match launch.jail {
        Some(_) => crate::jail::secrets_file(
            &fs::canonicalize(launch.home).unwrap_or_else(|_| launch.home.to_path_buf()),
            launch.session,
        ),
        None => crate::secrets::file(launch.home, launch.session),
    });
    if let Some(file) = secrets
        .as_ref()
        .filter(|_| launch.jail.is_none() && !launch.confined)
    {
        command
            .args(["sh", "-c", crate::secrets::WRAPPER])
            .arg(file);
    }
    if let Some(prompt) = launch.prompt {
        // tmux refuses a command over about 16 KiB, so the prompt reaches the harness through a file.
        let file = launch.home.join("prompts").join(launch.session);
        fs::create_dir_all(file.parent().expect("the file has a parent"))
            .and_then(|()| fs::write(&file, prompt))
            .map_err(|error| format!("{}: {error}", file.display()))?;
        command
            .args([
                "sh",
                "-c",
                r#"p=$(cat "$0"; printf x); rm -f "$0"; exec "$@" "${p%x}""#,
            ])
            .arg(&file);
    }
    let jail = match launch.jail {
        Some(jail) => {
            let files: Vec<PathBuf> = harness
                .file(launch)
                .into_iter()
                .chain(harness.private_file(&exe, launch))
                .map(|(file, _)| file)
                .collect();
            jail.command(harness, &exe, launch, &files)?
        }
        None => Vec::new(),
    };
    // A scope execs the agent in place, so the pane's process is still the agent's, or the jail's.
    command.args(launch.scope).args(&jail);
    if launch.direnv.is_some() {
        let spool = direnv_spool(launch.home, launch.session);
        fs::create_dir_all(&spool).map_err(|error| format!("{}: {error}", spool.display()))?;
        // A resumed session keeps its spool, and the daemon must not read its last run's markers.
        for name in ["direnv.started", "direnv.failed", "direnv.error"] {
            let _ = fs::remove_file(spool.join(name));
        }
        // direnv's own failure exits 1 before the harness starts, as the harness's exit 1 might:
        // the marker tells them apart, and the harness then starts without the `.envrc`.
        command
            .args(["sh", "-c", DIRENV_EXEC])
            .arg(&spool)
            .arg(launch.dir);
    }
    // A confined run reads its secrets after the `.envrc`, so a repository cannot swap its token.
    if launch.confined {
        command
            .arg("env")
            .args(GITHUB_TOKENS.iter().flat_map(|name| ["-u", name]));
        if let Some(file) = &secrets {
            command
                .args(["sh", "-c", crate::secrets::WRAPPER])
                .arg(file);
        }
    }
    command
        .arg("env")
        .args(NESTED.iter().flat_map(|name| ["-u", name]))
        .args(launch.unset.iter().flat_map(|name| ["-u", name.as_str()]))
        .arg(harness.program())
        .args(harness.args(&exe, launch)?);
    if launch.prompt.is_some() {
        command.arg("--");
    }
    // Without a target, tmux may tag the pane of the session that last took keys, not the new one.
    let pane = format!("={}:", launch.tmux);
    command.args([
        ";",
        "set-option",
        "-p",
        "-t",
        &pane,
        "@priory",
        launch.session,
    ]);
    // An agent that quits leaves a dead pane and a server that answers, which a dead server does not.
    command.args([";", "set-option", "-w", "-t", &pane, "remain-on-exit", "on"]);
    for name in launch.hidden {
        command.args([";", "set-environment", "-g", "-u", name.as_str()]);
    }
    let shown = format!("{command:?}");
    let failed = |reason: String| NotStarted {
        reason,
        command: Some(shown.clone()),
    };
    if let Some(file) = &secrets {
        crate::secrets::write(file, launch.secrets).map_err(&failed)?;
    }
    // A start that gets no answer blocks its task, so it keeps the command timeout, as a slow
    // tmux still starts the run. It runs even after this start's set-environment got no answer.
    let timeout = command_timeout();
    let output = fed_within(&mut command, None, timeout);
    // The wrapper removes the file once the session runs; a session that never ran leaves it.
    if let Some(file) = secrets
        .as_ref()
        .filter(|_| !matches!(&output, Ok(Some(output)) if output.status.success()))
    {
        let _ = fs::remove_file(file);
    }
    let output = output
        .map_err(|error| failed(format!("tmux new-session could not run: {error}")))?
        .ok_or_else(|| {
            let error = format!(
                "tmux new-session timed out after {}s",
                timeout.as_secs_f64().ceil()
            );
            no_answer(&error, true);
            failed(error)
        })?;
    if output.status.success() {
        made(launch.tmux);
        return Ok(());
    }
    let stderr = one_line(&String::from_utf8_lossy(&output.stderr));
    let error = if stderr.is_empty() {
        format!("tmux new-session failed with {}", output.status)
    } else {
        format!("tmux new-session failed: {stderr}")
    };
    // A client killed by a signal gave no answer, and its server may still make the session.
    if output.status.code().is_none() {
        no_answer(&error, true);
    }
    Err(failed(error))
}
