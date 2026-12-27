use super::*;

/// The socket of the daemon of `home`: a short path every client derives the same way, because a
/// Unix socket path over 108 bytes cannot be bound.
pub fn socket_path(home: &Path) -> PathBuf {
    let run = std::env::var_os("XDG_RUNTIME_DIR").filter(|run| !run.is_empty());
    socket_in(run.as_deref().map(Path::new), home)
}

/// `socket_path` with the runtime directory `run` given, or `/tmp/priory-<uid>` when there is none.
pub fn socket_in(run: Option<&Path>, home: &Path) -> PathBuf {
    let home = fs::canonicalize(home)
        .or_else(|_| std::path::absolute(home))
        .unwrap_or_else(|_| home.to_owned());
    // FNV-1a, so a hook and a daemon of different builds agree.
    let hash = home
        .as_os_str()
        .as_bytes()
        .iter()
        .fold(0xcbf29ce484222325u64, |hash, byte| {
            (hash ^ u64::from(*byte)).wrapping_mul(0x100000001b3)
        });
    let name = format!("{hash:016x}.sock");
    let under_run = run.map(|run| run.join("priory").join(&name));
    // sun_path holds 108 bytes with its NUL.
    under_run
        .filter(|path| path.as_os_str().len() < 108)
        .unwrap_or_else(|| PathBuf::from(format!("/tmp/priory-{}", uid())).join(name))
}

pub(crate) fn uid() -> u32 {
    if let Ok(own) = fs::metadata("/proc/self") {
        return own.uid();
    }
    let id = run(Command::new("id").arg("-u")).unwrap_or_default();
    id.trim().parse().unwrap_or(u32::MAX)
}

/// Why the socket of `home` is not under the runtime directory `run`, if it is not.
pub(super) fn fallback_reason(run: Option<&Path>, home: &Path) -> Option<String> {
    match run {
        None => Some("XDG_RUNTIME_DIR is not set".to_owned()),
        Some(run) if !socket_in(Some(run), home).starts_with(run) => Some(format!(
            "the socket path under XDG_RUNTIME_DIR {} is over the 108-byte limit of a Unix socket",
            run.display()
        )),
        Some(_) => None,
    }
}

/// Makes `dir` for the socket, readable by its owner only, and tightens one of the user `owner`
/// that others can enter. It refuses one that is not a folder or belongs to another user; `why`
/// says why the socket is there.
pub(crate) fn private_dir(dir: &Path, owner: u32, why: Option<&str>) -> Result<(), String> {
    let at = |error: std::io::Error| format!("{}: {error}", dir.display());
    let private = fs::Permissions::from_mode(0o700);
    match fs::DirBuilder::new().mode(0o700).create(dir) {
        // The mode a folder gets on create can be widened by a default ACL on its parent.
        Ok(()) => return fs::set_permissions(dir, private).map_err(at),
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(error) => return Err(at(error)),
    }
    let found = fs::symlink_metadata(dir).map_err(at)?;
    if found.is_dir() && found.uid() == owner {
        if found.mode() & 0o077 != 0 {
            fs::set_permissions(dir, private).map_err(at)?;
        }
        return Ok(());
    }
    let todo = match why {
        Some(why) => format!(
            "the socket falls back here because {why}. Remove the folder, or set XDG_RUNTIME_DIR \
             to a short folder of your own"
        ),
        None => "remove the folder so the daemon can make its own".to_owned(),
    };
    Err(format!(
        "{}: not a private folder of this user (owner {}, mode {:o}); {todo}",
        dir.display(),
        found.uid(),
        found.mode() & 0o777
    ))
}

pub(super) fn spool(home: &Path) -> PathBuf {
    home.join("signals.spool")
}

/// One line from the socket, with the process that sent it and the sender that takes its reply
/// once it is applied.
pub struct Line {
    pub text: String,
    pub peer: crate::peer::Peer,
    pub applied: Sender<String>,
}

/// The daemon's lock on its home, held until it is dropped.
pub struct Lock {
    _file: File,
}

/// The daemon's end of the socket: its lock, and the lines that arrive.
pub struct Listening {
    _lock: Lock,
    pub lines: Receiver<Line>,
    open: Arc<Open>,
    path: PathBuf,
}

/// The connections of a socket that are not answered yet.
#[derive(Default)]
struct Open {
    /// Set once the socket takes no more.
    closing: AtomicBool,
    /// The listener, until it closed, and each connection.
    left: AtomicUsize,
}

/// One of `Open`'s `left`.
struct Left(Arc<Open>);

impl Left {
    fn new(open: &Arc<Open>) -> Left {
        open.left.fetch_add(1, Ordering::SeqCst);
        Left(open.clone())
    }
}

impl Drop for Left {
    fn drop(&mut self) {
        self.0.left.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Set by SIGTERM once the daemon listens.
static STOPPING: LazyLock<Arc<AtomicBool>> = LazyLock::new(Arc::default);

/// Whether the daemon was told to stop: it answers what it took, then ends.
pub fn stopping() -> bool {
    STOPPING.load(Ordering::SeqCst)
}

/// Whether the signals are caught, once per process.
static CAUGHT: LazyLock<Result<(), String>> = LazyLock::new(|| {
    use signal_hook::{consts::SIGTERM, flag};
    // The first in order, so a second SIGTERM ends a daemon that does not get to its stop.
    flag::register_conditional_default(SIGTERM, STOPPING.clone())
        .and_then(|_| flag::register(SIGTERM, STOPPING.clone()))
        .map(drop)
        .map_err(|error| format!("cannot catch SIGTERM: {error}"))
});

/// How long a stop may take to answer what the socket took.
const STOP: Duration = Duration::from_secs(20);

impl Listening {
    /// Takes no more connections, has `apply` answer each line that arrived, then ends this process
    /// by SIGTERM. The socket's file stays, so clients are refused and wait.
    pub fn stop<E>(self, mut apply: impl FnMut(Line) -> Result<(), E>) -> Result<(), E> {
        // Tells clients a daemon restarts here, so they wait for it. A crash writes none.
        let _ = fs::write(stopping_path(&self.path), "");
        self.open.closing.store(true, Ordering::SeqCst);
        // Wakes the listener.
        let _ = UnixStream::connect(&self.path);
        let deadline = Instant::now() + STOP;
        while self.open.left.load(Ordering::SeqCst) > 0 && Instant::now() < deadline {
            if let Ok(line) = self.lines.recv_timeout(Duration::from_millis(20)) {
                apply(line)?;
            }
        }
        // As before this handled SIGTERM, so systemd and an upgrade's helper see a stop.
        let _ = signal_hook::low_level::emulate_default_handler(signal_hook::consts::SIGTERM);
        Ok(())
    }
}

/// Takes the daemon lock under `home`.
pub fn lock(home: &Path) -> Result<Lock, String> {
    let at = |error: std::io::Error| format!("{}: {error}", home.display());
    fs::create_dir_all(home).map_err(at)?;
    let lock = File::create(home.join("daemon.lock")).map_err(at)?;
    // A killed daemon's lock lingers while a child it forked has not yet exec'd.
    let deadline = Instant::now() + Duration::from_secs(5);
    while lock.try_lock().is_err() {
        if Instant::now() >= deadline {
            return Err(format!("{}: another daemon holds its lock", home.display()));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Ok(Lock { _file: lock })
}

/// Whether a daemon holds its lock under `home` now. It creates no file and never waits.
pub fn daemon_locked(home: &Path) -> bool {
    File::open(home.join("daemon.lock"))
        .is_ok_and(|file| matches!(file.try_lock(), Err(fs::TryLockError::WouldBlock)))
}

/// Binds the signal socket of the daemon that holds `lock` on `home`. Each connection's line gets
/// the daemon's reply once the daemon applied it.
pub fn listen(home: &Path, lock: Lock) -> Result<Listening, String> {
    let at = |error: std::io::Error| format!("{}: {error}", home.display());
    let path = socket_path(home);
    let run = std::env::var_os("XDG_RUNTIME_DIR").filter(|run| !run.is_empty());
    let why = fallback_reason(run.as_deref().map(Path::new), home);
    private_dir(
        path.parent().unwrap_or(Path::new("/")),
        uid(),
        why.as_deref(),
    )?;
    // bind creates the file before listen: renamed after, it never refuses a client that saw it.
    let bound = path.with_extension("new");
    let _ = fs::remove_file(&bound);
    let listener = UnixListener::bind(&bound).map_err(at)?;
    // Before the socket shows: a SIGTERM sent to a daemon that listens must reach its stop.
    CAUGHT.clone()?;
    fs::rename(&bound, &path).map_err(at)?;
    let _ = fs::remove_file(stopping_path(&path));
    let (sender, lines) = mpsc::channel();
    let open = Arc::new(Open::default());
    let (listening, opened) = (Left::new(&open), open.clone());
    std::thread::spawn(move || {
        let _listening = listening;
        let mut closing = false;
        loop {
            if !closing && opened.closing.load(Ordering::SeqCst) {
                // What waits in the queue is still taken.
                closing = listener.set_nonblocking(true).is_ok();
            }
            let mut stream = match listener.accept() {
                Ok((stream, _)) => stream,
                Err(_) if closing => return,
                Err(_) => continue,
            };
            let left = Left::new(&opened);
            // A thread each, so a line the daemon answers late holds no other connection.
            let sender = sender.clone();
            std::thread::spawn(move || {
                let _left = left;
                // macOS hands on the listener's mode.
                let _ = stream.set_nonblocking(false);
                let Some(text) = line_within(&stream, Duration::from_secs(2)) else {
                    return;
                };
                if text.is_empty() {
                    return;
                }
                let peer = crate::peer::of(&stream);
                let (applied, done) = mpsc::channel();
                if sender
                    .send(Line {
                        text,
                        peer,
                        applied,
                    })
                    .is_err()
                {
                    return;
                }
                if let Ok(reply) = done.recv() {
                    let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));
                    let _ = stream.write_all(format!("{reply}\n").as_bytes());
                }
            });
        }
    });
    Ok(Listening {
        _lock: lock,
        lines,
        open,
        path,
    })
}

/// The most bytes a line on the socket holds, newline included. Real lines stay under 100 KiB.
pub(super) const LINE_CAP: usize = 1 << 20;

/// The first line `stream` sends, newline included, if it ends or the stream does within `limit`
/// and it holds at most `LINE_CAP` bytes.
pub(super) fn line_within(mut stream: &UnixStream, limit: Duration) -> Option<String> {
    let deadline = Instant::now() + limit;
    let mut line = Vec::new();
    let mut chunk = [0; 4096];
    loop {
        let room = LINE_CAP - line.len();
        if room == 0 {
            eprintln!("priory: dropped a socket connection whose line passed {LINE_CAP} bytes");
            return None;
        }
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return None;
        }
        stream.set_read_timeout(Some(left)).ok()?;
        let read = stream.read(&mut chunk[..room.min(4096)]).ok()?;
        line.extend_from_slice(&chunk[..read]);
        if read == 0 || chunk[..read].contains(&b'\n') {
            break;
        }
    }
    let end = line.iter().position(|&byte| byte == b'\n');
    line.truncate(end.map_or(line.len(), |end| end + 1));
    String::from_utf8(line).ok()
}

/// The signals spooled while no daemon listened. `apply` runs on each before the spool is removed.
pub fn replay(
    home: &Path,
    mut apply: impl FnMut(&str) -> Result<(), String>,
) -> Result<(), String> {
    drain(home, &mut apply)?;
    // Each jailed run's own spool, by its session.
    let mut runs: Vec<PathBuf> = fs::read_dir(home.join("spools"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .collect();
    runs.sort();
    for dir in runs {
        drain(&dir, &mut apply)?;
    }
    Ok(())
}

/// The lines the spools of `home` hold, read without taking them.
pub fn spooled(home: &Path) -> Vec<String> {
    let runs = fs::read_dir(home.join("spools"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path());
    std::iter::once(home.to_owned())
        .chain(runs)
        .flat_map(|dir| [spool(&dir), dir.join("signals.spool.taken")])
        .filter_map(|file| fs::read_to_string(file).ok())
        .flat_map(|text| text.lines().map(str::to_owned).collect::<Vec<_>>())
        .collect()
}

/// Applies and removes the spool in `dir`.
pub(super) fn drain(
    dir: &Path,
    apply: &mut impl FnMut(&str) -> Result<(), String>,
) -> Result<(), String> {
    let taken = dir.join("signals.spool.taken");
    let at = |error: std::io::Error| format!("{}: {error}", taken.display());
    loop {
        if !taken.exists() && fs::rename(spool(dir), &taken).is_err() {
            return Ok(());
        }
        // A hook that opened it before the rename appends under this lock, or sees that it moved.
        let file = File::open(&taken).map_err(at)?;
        locked(&file);
        for line in fs::read_to_string(&taken).map_err(at)?.lines() {
            apply(line)?;
        }
        fs::remove_file(&taken).map_err(at)?;
    }
}

/// Waits a little for the lock on `file`: a run can hold its own spool's, and must not hold the daemon.
fn locked(file: &File) {
    let deadline = Instant::now() + Duration::from_secs(2);
    while file.try_lock().is_err() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Appends `line` to the spool at `path`, on a file no daemon has taken.
pub(super) fn append(path: &Path, line: &str) -> std::io::Result<()> {
    loop {
        let mut file = OpenOptions::new().create(true).append(true).open(path)?;
        locked(&file);
        let id = |file: &fs::Metadata| (file.dev(), file.ino());
        match fs::metadata(path) {
            Ok(there) if id(&there) == id(&file.metadata()?) => {
                return file.write_all(line.as_bytes());
            }
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
    }
}

/// How long a verb waits for the daemon's reply to its line.
pub const REPLY: Duration = Duration::from_secs(10);

/// How `call`'s error starts when no daemon took the line, so it was never sent. After a lost
/// reply, a failed connect names the call `MAY_HAVE_APPLIED` instead.
pub const NO_DAEMON: &str = "no priory daemon listens on";

/// How `call`'s error starts when a reply was lost and then no daemon took the line again.
const MAY_HAVE_APPLIED: &str = "the daemon may have applied this call, then stopped listening on";

/// How `call`'s error ends when it gave up on a reply: the daemon took the line.
const MAY_STILL_APPLY: &str = "and it may still apply this call";

/// Whether `error`, from a `call`, says the daemon took the line and may have applied it.
pub fn may_have_applied(error: &str) -> bool {
    error.starts_with("the daemon may have applied this call") || error.ends_with(MAY_STILL_APPLY)
}

/// How long `call_through_restart` tries again while the daemon's socket refuses it.
pub const RESTART: Duration = Duration::from_secs(30);

/// The reply to a line a stopping daemon did not apply: the client may send it again.
pub const NOT_APPLIED: &str = "the daemon stopped before it applied this line: send it again";

/// The file a stopping daemon writes beside its socket at `path`, and its next start removes.
pub(super) fn stopping_path(path: &Path) -> PathBuf {
    path.with_extension("stopping")
}

/// Whether a daemon stopped at the socket `path` lately, so its restart is worth waiting for.
fn restarting(path: &Path) -> bool {
    fs::metadata(stopping_path(path))
        .and_then(|marker| marker.modified())
        .is_ok_and(|at| at.elapsed().is_ok_and(|age| age < STOP + RESTART))
}

/// Sends one line to the daemon and returns its reply within about `wait`. Nothing is spooled:
/// with no daemon, it fails at once.
pub fn call(home: &Path, line: &str, wait: Duration) -> Result<String, String> {
    call_at(&socket_path(home), line, wait, Duration::ZERO, false)
}

/// `call` for a person's verb, which outlives a daemon restart: while a daemon that stopped lately
/// restarts, it tries again for up to `RESTART`, then waits `wait`. Without a stop, it fails at once.
pub fn call_through_restart(home: &Path, line: &str, wait: Duration) -> Result<String, String> {
    call_at(&socket_path(home), line, wait, RESTART, false)
}

/// `call_through_restart` for an MCP server, which a run keeps across a daemon restart: it also
/// waits for a socket that refuses it after a crash, which systemd restarts.
pub fn call_for_run(home: &Path, line: &str, wait: Duration) -> Result<String, String> {
    call_at(&socket_path(home), line, wait, RESTART, true)
}

/// `call_through_restart` that tries again for up to `retry` alone.
pub fn call_retrying(
    home: &Path,
    line: &str,
    wait: Duration,
    retry: Duration,
) -> Result<String, String> {
    call_at(&socket_path(home), line, wait, retry.min(RESTART), false)
}

/// A line with its call id, which the daemon applies once however often it arrives.
pub fn envelope(line: &str) -> String {
    let call = uuid::Uuid::new_v4().to_string();
    json!({ "call": call, "line": line }).to_string()
}

/// What the daemon answers a line it cannot read, such as an envelope before call ids.
fn unread(reply: &str) -> bool {
    serde_json::from_str::<Result<String, String>>(reply)
        .is_ok_and(|reply| reply.is_err_and(|error| error.starts_with("unreadable line")))
}

/// Why one exchange on the socket failed.
enum Failed {
    /// No socket took the connection, so the line was never sent.
    Refused(String),
    /// The connection failed another way, such as a reset: the line was never sent.
    Unsent(String),
    /// The line went out and no reply came: it may have been applied.
    Lost(String),
}

/// Sends `line` on one connection to `path` and reads the reply within `wait`.
fn exchange(path: &Path, line: &str, wait: Duration) -> Result<String, Failed> {
    let mut stream = UnixStream::connect(path).map_err(|error| match error.kind() {
        std::io::ErrorKind::ConnectionRefused | std::io::ErrorKind::NotFound => {
            Failed::Refused(format!("{}: {error}", path.display()))
        }
        _ => Failed::Unsent(format!("{}: {error}", path.display())),
    })?;
    let mut reply = String::new();
    stream
        .set_write_timeout(Some(wait))
        .and_then(|()| stream.set_read_timeout(Some(wait)))
        .and_then(|()| stream.write_all(format!("{line}\n").as_bytes()))
        .and_then(|()| BufReader::new(&stream).read_line(&mut reply))
        .map_err(|error| match error.kind() {
            // Linux reports an expired read timeout as EAGAIN.
            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut => {
                Failed::Lost(format!("the daemon did not reply within {wait:?}"))
            }
            _ => Failed::Lost(format!("the daemon did not reply: {error}")),
        })?;
    if reply.is_empty() {
        return Err(Failed::Lost(
            "the daemon closed the connection without a reply".to_owned(),
        ));
    }
    Ok(reply.trim_end().to_owned())
}

/// Sends `line` with a call id on the socket at `path`. A line whose reply was lost goes again with
/// the same id for up to `retry`, so a restart applies it once. While a daemon that stopped there
/// restarts, a refused or missing socket, and a line the stop did not apply, go again too; with
/// `crash`, any refused socket. Once connected, the reply has the whole of `wait`. Only an error
/// for a line no daemon ever took starts with `NO_DAEMON`. One whose replies never came names how
/// long it waited in all and ends with `MAY_STILL_APPLY`.
pub(super) fn call_at(
    path: &Path,
    line: &str,
    wait: Duration,
    retry: Duration,
    crash: bool,
) -> Result<String, String> {
    let started = Instant::now();
    let deadline = started + retry;
    let mut tries = 0;
    let mut sent = envelope(line);
    let (mut plain, mut lost, mut said) = (false, false, false);
    let unsent = |lost: bool, error: String| {
        format!(
            "{} {error}",
            if lost { MAY_HAVE_APPLIED } else { NO_DAEMON }
        )
    };
    loop {
        tries += 1;
        let failed = match exchange(path, &sent, wait) {
            // A daemon from before call ids never applied it, so the plain line is safe, until a
            // reply is lost: that daemon would apply it again.
            Ok(reply) if !plain && unread(&reply) && !lost => {
                (sent, plain) = (line.to_owned(), true);
                continue;
            }
            Ok(reply) if !plain && unread(&reply) => {
                return Err("the daemon may have applied this call before it restarted: read the state before you retry".to_owned());
            }
            Ok(reply) if reply.contains(NOT_APPLIED) => Ok(reply),
            Ok(reply) => return Ok(reply),
            Err(Failed::Lost(error)) if plain => return Err(format!("{error}, {MAY_STILL_APPLY}")),
            Err(Failed::Lost(error)) => {
                lost = true;
                if Instant::now() >= deadline {
                    return Err(gave_up(&error, tries, started.elapsed()));
                }
                std::thread::sleep(Duration::from_millis(200));
                continue;
            }
            Err(Failed::Unsent(error)) if plain || Instant::now() >= deadline => {
                return Err(unsent(lost, error));
            }
            Err(Failed::Unsent(_)) => {
                std::thread::sleep(Duration::from_millis(200));
                continue;
            }
            Err(Failed::Refused(error)) => Err(unsent(lost, error)),
        };
        let waits = Instant::now() < deadline && (crash && path.exists() || restarting(path));
        if !waits {
            return failed;
        }
        if !std::mem::replace(&mut said, true) {
            eprintln!(
                "priory: the daemon is restarting: waiting up to {} s for it",
                retry.as_millis().div_ceil(1000)
            );
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// The error of a call whose `tries` all lost their reply, the last with `error`, after `waited`.
fn gave_up(error: &str, tries: u32, waited: Duration) -> String {
    match tries {
        1 => format!("{error}, {MAY_STILL_APPLY}"),
        _ => format!(
            "{error} (the last of {tries} tries, {} s in all), {MAY_STILL_APPLY}",
            waited.as_secs_f64().round()
        ),
    }
}

/// Sends one line to the daemon with a call id and waits up to 10 seconds for it to be applied.
/// When no daemon takes it, or no reply comes, it goes to the spool with that id, which the next
/// daemon applies unless it already did.
pub fn send(home: &Path, line: &str) -> Result<(), String> {
    // A jailed run sees only its own spool, which the daemon names.
    let spool = std::env::var_os("PRIORY_SPOOL")
        .filter(|spool| !spool.is_empty())
        .map_or_else(|| spool(home), PathBuf::from);
    send_to(&socket_path(home), &spool, line)
}

/// `send` to the daemon on `path`, spooling to `spool`.
pub(super) fn send_to(path: &Path, spool: &Path, line: &str) -> Result<(), String> {
    let wait = Duration::from_secs(10);
    let sent = envelope(line);
    let spooled = match exchange(path, &sent, wait) {
        Ok(reply) if reply == "ok" => return Ok(()),
        // A daemon from before call ids never applied it.
        Ok(reply) if unread(&reply) => match exchange(path, line, wait) {
            Ok(reply) if reply == "ok" => return Ok(()),
            // Never applied: the daemon after it reads a plain line from the spool too.
            Ok(reply) if reply.contains(NOT_APPLIED) => line.to_owned(),
            Err(Failed::Refused(_) | Failed::Unsent(_)) => line.to_owned(),
            _ => {
                eprintln!("priory hook: the daemon took the signal but has not applied it yet");
                return Ok(());
            }
        },
        // A stop that applied nothing: the next daemon applies it, once by its id.
        Ok(reply) if reply.contains(NOT_APPLIED) => sent,
        Ok(reply) => {
            eprintln!("priory hook: the daemon answered {reply}");
            return Ok(());
        }
        Err(Failed::Refused(_) | Failed::Unsent(_) | Failed::Lost(_)) => sent,
    };
    if let Some(parent) = spool.parent() {
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    append(spool, &format!("{spooled}\n")).map_err(|error| format!("{}: {error}", spool.display()))
}
