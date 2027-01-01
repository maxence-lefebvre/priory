use super::*;

/// What tmux said of a pane: it runs, it is gone, or tmux gave no answer, as when it hangs.
#[derive(Debug, Clone, PartialEq)]
pub enum Found<T> {
    Live(T),
    Gone,
    Unknown(String),
}

impl<T> Found<T> {
    /// What runs, or none when it is gone or tmux gave no answer.
    pub fn live(self) -> Option<T> {
        match self {
            Found::Live(found) => Some(found),
            Found::Gone | Found::Unknown(_) => None,
        }
    }

    /// What `find` finds in what runs, or `Gone` when it finds nothing.
    fn find<U>(self, find: impl FnOnce(T) -> Option<U>) -> Found<U> {
        match self {
            Found::Live(found) => find(found).map_or(Found::Gone, Found::Live),
            Found::Gone => Found::Gone,
            Found::Unknown(error) => Found::Unknown(error),
        }
    }
}

thread_local! {
    /// Within an `Asking`: why tmux gave no answer, once a call got none.
    static ASKING: std::cell::RefCell<Option<Option<String>>> =
        const { std::cell::RefCell::new(None) };
}

/// Whether a `new-session` got no answer, or a kill was not made, since the last `swept`, so a
/// session of an ended run may still live. It outlives every scope, so no early return of a tick
/// can lose it.
static LATE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether a `new-session` got no answer, or a kill was not made, since the last call to `swept`.
pub fn late() -> bool {
    LATE.load(std::sync::atomic::Ordering::SeqCst)
}

/// Records that the sessions of ended runs were killed after every late `new-session`.
pub fn swept() {
    LATE.store(false, std::sync::atomic::Ordering::SeqCst);
}

/// While it lives, this thread asks tmux nothing more once one call got no answer: a tick of the
/// daemon, so a hung tmux costs it one timeout however many runs it reads.
pub struct Asking(());

/// Starts an `Asking`.
pub fn asking() -> Asking {
    ASKING.set(Some(None));
    TICK.set(Some(crate::clock::system()));
    Asking(())
}

impl Drop for Asking {
    fn drop(&mut self) {
        let unanswered = unanswered();
        SILENT.with(|silent| match unanswered {
            true => silent.set(Some(silent.get().unwrap_or_else(crate::clock::instant))),
            false => silent.set(None),
        });
        if !unanswered {
            QUIET.set(None);
        }
        TICK.set(None);
        ASKING.set(None);
    }
}

thread_local! {
    /// When the run of ticks that each got no answer from tmux began, if the last tick got none.
    static SILENT: std::cell::Cell<Option<Instant>> = const { std::cell::Cell::new(None) };
    /// When the `Asking` around began.
    static TICK: std::cell::Cell<Option<std::time::SystemTime>> =
        const { std::cell::Cell::new(None) };
    /// When the first of a run of ticks that each got no answer from tmux began, on the clock.
    static QUIET: std::cell::Cell<Option<std::time::SystemTime>> =
        const { std::cell::Cell::new(None) };
}

/// Within a tick that got no answer from tmux: when the first tick of that silence began, so a
/// wait it causes counts from when tmux went silent, not from when its call timed out.
pub fn silent_since() -> Option<std::time::SystemTime> {
    unanswered().then(|| QUIET.get()).flatten()
}

/// How long the daemon may wait out tmux's silence before it decides as if tmux had answered: the
/// command timeout, and at least a minute.
pub fn silence_limit() -> Duration {
    command_timeout().max(Duration::from_secs(60))
}

/// Whether this tick got no answer from tmux, within a run of such ticks shorter than
/// `silence_limit`: a decision that needs tmux waits for a later tick.
pub fn silent_briefly() -> bool {
    unanswered()
        && SILENT.with(|silent| {
            silent
                .get()
                .is_none_or(|since| crate::clock::since(since) < silence_limit())
        })
}

/// Whether a tmux call within the `Asking` around got no answer.
pub fn unanswered() -> bool {
    ASKING.with_borrow(|asking| asking.as_ref().is_some_and(Option::is_some))
}

/// Records that a tmux call got no answer, for the `Asking` around, and that tmux may still run it
/// when it was a `new-session`.
pub(super) fn no_answer(error: &str, late: bool) {
    if late {
        LATE.store(true, std::sync::atomic::Ordering::SeqCst);
    }
    ASKING.with_borrow_mut(|asking| {
        let Some(unanswered) = asking else {
            return;
        };
        if unanswered.is_none() {
            if QUIET.get().is_none() {
                QUIET.set(TICK.get());
            }
            eprintln!(
                "priory daemon: tmux gave no answer, so this tick asks it nothing more: {error}"
            );
            *unanswered = Some(error.to_owned());
        }
    });
}

/// Why tmux is not asked now: a call within the `Asking` around got no answer.
fn not_asked() -> Option<String> {
    ASKING.with_borrow(|asking| asking.clone().flatten())
}

/// How long one tmux call may wait: within an `Asking`, what is left of the loop timeout, so a
/// tmux that hangs for good holds a tick once and briefly; else the command timeout.
pub(super) fn tmux_timeout() -> Duration {
    if ASKING.with_borrow(Option::is_some) {
        loop_left()
    } else {
        command_timeout()
    }
}

/// The stdout of the tmux listing `command`, `Gone` when tmux answered that its session or its
/// server does not exist, or `Unknown` when tmux gave no answer it can tell apart. Within an
/// `Asking` that met no answer, it asks tmux nothing.
fn listing(command: &mut Command) -> Found<String> {
    if let Some(error) = not_asked() {
        return Found::Unknown(error);
    }
    let timeout = tmux_timeout();
    let output = match fed_within(command, None, timeout) {
        Ok(Some(output)) => output,
        Ok(None) => {
            let after = timeout.as_secs_f64().ceil();
            let error = format!("{command:?}: timed out after {after}s");
            no_answer(&error, false);
            return Found::Unknown(error);
        }
        Err(error) => return Found::Unknown(format!("{command:?}: {error}")),
    };
    if output.status.success() {
        return Found::Live(String::from_utf8_lossy(&output.stdout).into_owned());
    }
    let error = String::from_utf8_lossy(&output.stderr);
    // A server left running with no session, as under `exit-empty off`, has no current target.
    // A socket file someone deleted reads as gone, though its server may still run.
    let gone = error.contains("can't find session")
        || error.contains("no current target")
        || error.contains("no server running on")
        || (error.contains("error connecting to") && error.contains("No such file or directory"));
    let error = format!("{command:?}: {} ({})", error.trim(), output.status);
    match (output.status.code(), gone) {
        (Some(_), true) => Found::Gone,
        (Some(_), false) => Found::Unknown(error),
        // A tmux killed by a signal gave no answer either.
        (None, _) => {
            no_answer(&error, false);
            Found::Unknown(error)
        }
    }
}

/// The pane of the tmux session `name` that runs the harness session `session`, if its process
/// lives. A tmux with `remain-on-exit` keeps a dead pane, which counts as gone.
pub fn pane(name: &str, session: &str) -> Found<String> {
    listing(tmux().args([
        "list-panes",
        "-s",
        "-t",
        &format!("={name}:"),
        "-F",
        "#{pane_id} #{pane_dead} #{@priory}",
    ]))
    .find(|panes| {
        panes.lines().find_map(|line| {
            let mut fields = line.splitn(3, ' ');
            let (pane, dead, tag) = (fields.next()?, fields.next()?, fields.next()?);
            (dead == "0" && tag == session).then(|| pane.to_owned())
        })
    })
}

/// The process id of the live pane of the tmux session `name` that runs the harness session
/// `session`. A scope execs the agent in place, so it is the scope's process.
pub fn pane_pid(name: &str, session: &str) -> Found<u32> {
    listing(tmux().args([
        "list-panes",
        "-s",
        "-t",
        &format!("={name}:"),
        "-F",
        "#{pane_pid} #{pane_dead} #{@priory}",
    ]))
    .find(|panes| {
        panes.lines().find_map(|line| {
            let mut fields = line.splitn(3, ' ');
            let (pid, dead, tag) = (fields.next()?, fields.next()?, fields.next()?);
            (dead == "0" && tag == session)
                .then(|| pid.parse().ok())
                .flatten()
        })
    })
}

/// A pane Priory tagged: its tmux session, the harness session it runs, and whether it lives.
#[derive(Debug, Clone, PartialEq)]
pub struct Tagged {
    pub tmux: String,
    pub session: String,
    pub live: bool,
}

/// Whether the tmux session `name` exists: `Gone` when tmux answered that it or its server does not.
pub fn has_session(name: &str) -> Found<()> {
    listing(tmux().args(["has-session", "-t", &format!("={name}")])).find(|_| Some(()))
}

/// The name of every tmux session: `Gone` when no server runs, as after a kill or a crash of it.
pub fn sessions() -> Found<Vec<String>> {
    listing(tmux().args(["list-sessions", "-F", "#{session_name}"]))
        .find(|names| Some(names.lines().map(str::to_owned).collect()))
}

/// Every pane Priory tagged, in one tmux call: none when no tmux server runs, as after a reboot,
/// or why tmux gave no answer.
pub fn tagged() -> Result<Vec<Tagged>, String> {
    let panes = match listing(tmux().args([
        "list-panes",
        "-a",
        "-F",
        "#{pane_dead} #{@priory} #{session_name}",
    ])) {
        Found::Live(panes) => panes,
        Found::Gone => return Ok(Vec::new()),
        Found::Unknown(error) => return Err(error),
    };
    Ok(panes
        .lines()
        .filter_map(|line| {
            let mut fields = line.splitn(3, ' ');
            let (dead, session, tmux) = (fields.next()?, fields.next()?, fields.next()?);
            (!session.is_empty()).then(|| Tagged {
                tmux: tmux.to_owned(),
                session: session.to_owned(),
                live: dead == "0",
            })
        })
        .collect())
}

/// The last 30 non-empty lines on the active pane of the tmux session `name`, each wrapped row
/// joined to the row it continues so a secret that wraps reads whole, or none once it is gone.
pub fn screen(name: &str) -> Vec<String> {
    shown(&format!("={name}:"), true)
}

/// As `screen`, with the last 50 rows of scrollback: tmux 3.8 scrolls a dead pane's last words off
/// its screen when it draws "Pane is dead".
pub fn last_words(name: &str) -> Vec<String> {
    let mut capture = tmux();
    let target = format!("={name}:");
    capture.args(["capture-pane", "-p", "-J", "-S", "-50", "-t", &target]);
    asked(&mut capture)
        .map(|shown| {
            shown
                .lines()
                .map(str::trim_end)
                .filter(|line| !line.is_empty())
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

/// The last 30 non-empty lines on `pane`, whichever pane of its session is active: none once it is
/// gone or the daemon was told to stop, or `Unknown` when tmux gave no answer within the loop
/// timeout or a capture of it got no answer a short while ago.
pub fn agent_screen(pane: &str) -> Found<Vec<String>> {
    if stopping() {
        return Found::Live(Vec::new());
    }
    if unanswered() {
        return Found::Unknown("an earlier tmux call gave no answer".to_owned());
    }
    if let Some(error) = left_unread(pane) {
        return Found::Unknown(error);
    }
    match captured_soon(pane) {
        Ok(lines) => {
            read_answered(pane);
            Found::Live(lines)
        }
        Err(error) if timed_out(&error) => {
            read_hung(pane, &error);
            Found::Unknown(error)
        }
        Err(_) => Found::Live(Vec::new()),
    }
}

/// How long the loop leaves a pane unread after a capture of it got no answer.
const HUNG_RETRY: Duration = Duration::from_secs(300);

thread_local! {
    static HUNG: std::cell::RefCell<Hung> = std::cell::RefCell::new(Hung::default());
}

/// The panes whose capture got no answer, each with when, so no tick waits on one again soon.
#[derive(Default)]
struct Hung(std::collections::HashMap<String, Instant>);

impl Hung {
    fn skips(&self, pane: &str, now: Instant, retry: Duration) -> bool {
        self.0
            .get(pane)
            .is_some_and(|at| now.saturating_duration_since(*at) < retry)
    }

    fn hung(&mut self, pane: &str, now: Instant, retry: Duration) {
        self.0
            .retain(|_, at| now.saturating_duration_since(*at) < retry);
        self.0.insert(pane.to_owned(), now);
    }

    fn answered(&mut self, pane: &str) {
        self.0.remove(pane);
    }

    /// How long `pane` is still left alone, if it is.
    fn left(&self, pane: &str, now: Instant, retry: Duration) -> Option<Duration> {
        let since = now.saturating_duration_since(*self.0.get(pane)?);
        retry.checked_sub(since).filter(|left| !left.is_zero())
    }
}

/// Why the loop does not capture `pane` now: a capture of it got no answer less than
/// `HUNG_RETRY` ago.
pub(super) fn left_unread(pane: &str) -> Option<String> {
    HUNG.with_borrow(|hung| hung.skips(pane, crate::clock::instant(), HUNG_RETRY))
        .then(|| {
            format!(
                "a capture of {pane} got no answer less than {}s ago",
                HUNG_RETRY.as_secs()
            )
        })
}

/// Records that a capture of `pane` got no answer, so the tick asks tmux nothing more and later
/// ticks leave the pane unread for `HUNG_RETRY`.
pub(super) fn read_hung(pane: &str, error: &str) {
    HUNG.with_borrow_mut(|hung| hung.hung(pane, crate::clock::instant(), HUNG_RETRY));
    no_answer(error, false);
}

/// Records that tmux captured `pane`.
pub(super) fn read_answered(pane: &str) {
    HUNG.with_borrow_mut(|hung| hung.answered(pane));
}

pub(super) fn shown(target: &str, joined: bool) -> Vec<String> {
    captured(target, joined).unwrap_or_default()
}

/// As `shown`, or why tmux could not capture the pane. Within an `Asking`, it asks nothing after
/// a call got no answer, and waits what is left of the loop timeout.
pub(super) fn captured(target: &str, joined: bool) -> Result<Vec<String>, String> {
    captured_by(target, joined, asked)
}

/// As `run` for the tmux `command`, under the rule of the `Asking` around: nothing runs after a
/// call got no answer, and a call that times out is one.
pub(super) fn asked(command: &mut Command) -> Result<String, String> {
    if let Some(error) = not_asked() {
        return Err(format!(
            "{command:?}: not run, as an earlier tmux call gave no answer: {error}"
        ));
    }
    let answered = within(command, tmux_timeout());
    if let Err(error) = &answered
        && timed_out(error)
    {
        no_answer(error, false);
    }
    answered
}

/// As `captured`, giving up after the loop timeout.
pub(super) fn captured_soon(target: &str) -> Result<Vec<String>, String> {
    captured_by(target, false, soon)
}

fn captured_by(
    target: &str,
    joined: bool,
    run: fn(&mut Command) -> Result<String, String>,
) -> Result<Vec<String>, String> {
    let mut capture = tmux();
    capture.args(["capture-pane", "-p", "-t", target]);
    if joined {
        capture.arg("-J");
    }
    let shown = run(&mut capture)?;
    let lines: Vec<_> = shown
        .lines()
        .map(str::trim_end)
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect();
    Ok(lines[lines.len().saturating_sub(30)..].to_vec())
}

/// What a pane shows: its size, its cursor unless hidden, how many rows of scrollback it keeps, and
/// each row with its SGR colour codes, trailing spaces trimmed: `earlier` rows of scrollback, then
/// the screen.
pub struct Snapshot {
    pub width: u16,
    pub height: u16,
    pub cursor: Option<(u16, u16)>,
    pub scrollback: usize,
    pub earlier: usize,
    pub lines: Vec<String>,
}

/// The screen of the live pane of the tmux session `name` that runs the harness session `session`,
/// after up to `history` rows of its scrollback, read by that pane's id, or none once it is gone or
/// when tmux takes longer than `deadline`.
pub fn snapshot(name: &str, session: &str, history: usize, deadline: Duration) -> Option<Snapshot> {
    let end = crate::clock::stopwatch() + deadline;
    let within = |command: &mut Command| {
        let left = end.saturating_duration_since(crate::clock::stopwatch());
        let output = fed_within(command, None, left).ok()??;
        output
            .status
            .success()
            .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
    };
    let panes = within(tmux().args([
        "list-panes",
        "-s",
        "-t",
        &format!("={name}:"),
        "-F",
        "#{pane_id} #{pane_dead} #{pane_width} #{pane_height} #{cursor_flag} #{cursor_x} #{cursor_y} #{history_size} #{@priory}",
    ]))?;
    let (pane, mut snapshot) = tagged_pane(&panes, session)?;
    snapshot.earlier = history.min(snapshot.scrollback);
    let start = format!("-{}", snapshot.earlier);
    let shown = within(tmux().args(["capture-pane", "-p", "-e", "-S", &start, "-t", pane]))?;
    snapshot.lines = shown
        .lines()
        .map(|line| line.trim_end().to_owned())
        .collect();
    snapshot.lines.resize(
        snapshot.earlier + usize::from(snapshot.height),
        String::new(),
    );
    Some(snapshot)
}

/// The live pane running the harness session `session` in a `list-panes` listing of id, dead flag,
/// width, height, cursor flag, cursor x and y, scrollback rows and tag: its id, its size, its cursor
/// unless hidden and its scrollback, with no rows yet.
pub(super) fn tagged_pane<'a>(panes: &'a str, session: &str) -> Option<(&'a str, Snapshot)> {
    panes.lines().find_map(|line| {
        let fields: Vec<_> = line.splitn(9, ' ').collect();
        let [pane, "0", width, height, shown, x, y, scrollback, tag] = fields[..] else {
            return None;
        };
        if tag != session {
            return None;
        }
        let cursor = match shown {
            "1" => Some((x.parse().ok()?, y.parse().ok()?)),
            "0" => None,
            _ => return None,
        };
        let (width, height) = (width.parse().ok()?, height.parse().ok()?);
        let scrollback = scrollback.parse().ok()?;
        let lines = Vec::new();
        Some((
            pane,
            Snapshot {
                width,
                height,
                cursor,
                scrollback,
                earlier: 0,
                lines,
            },
        ))
    })
}

/// The command that attaches a tmux client to the session `name`, through the socket of the server
/// that runs it, or none unless a live pane there runs the harness session `session`. A
/// `read_only` client cannot type, and sizes the window only while no other client does.
pub fn attach(name: &str, session: &str, read_only: bool) -> Option<Vec<String>> {
    let panes = run(tmux().args([
        "list-panes",
        "-s",
        "-t",
        &format!("={name}:"),
        "-F",
        "#{pane_dead} #{@priory} #{socket_path}",
    ]))
    .ok()?;
    let socket = panes.lines().find_map(|line| {
        let mut fields = line.splitn(3, ' ');
        let (dead, tag, socket) = (fields.next()?, fields.next()?, fields.next()?);
        (dead == "0" && tag == session).then_some(socket)
    })?;
    let read_only: &[&str] = if read_only {
        &["-f", "read-only,ignore-size"]
    } else {
        &[]
    };
    Some(
        ["tmux", "-S", socket, "attach-session"]
            .into_iter()
            .chain(read_only.iter().copied())
            .chain(["-t", &format!("={name}")])
            .map(str::to_owned)
            .collect(),
    )
}

/// How many tmux clients that can type are attached to the session `name`.
pub fn clients(name: &str) -> Found<usize> {
    listing(tmux().args([
        "list-clients",
        "-t",
        &format!("={name}"),
        "-F",
        "#{client_readonly}",
    ]))
    .find(|clients| Some(clients.lines().filter(|line| *line == "0").count()))
}

/// Kills the tmux session `name`, if it still exists.
pub fn kill(name: &str) {
    killed(name);
}

/// As `kill`, returning false when tmux gave no answer or was not asked. Then the next tick that
/// gets an answer kills the session of every ended run. A session whose kill got no answer is not
/// killed again for `kill_retry`, so the ticks between go on with other work. Until then, each kill
/// of it asks only whether it still exists: one that is gone counts as killed.
pub fn killed(name: &str) -> bool {
    let mut kill = tmux();
    kill.args(["kill-session", "-t", &format!("={name}")]);
    let answered = not_asked().is_none()
        && match kill_left(name).map(|_| has_session(name)) {
            Some(Found::Gone) => {
                HUNG_KILLS.with_borrow_mut(|hung| hung.answered(name));
                true
            }
            Some(Found::Live(()) | Found::Unknown(_)) => false,
            None => killed_now(&mut kill, name),
        };
    if !answered {
        LATE.store(true, std::sync::atomic::Ordering::SeqCst);
    }
    answered
}

/// Runs `kill`, the kill of the session `name`, and says whether tmux answered it.
fn killed_now(kill: &mut Command, name: &str) -> bool {
    match fed_within(kill, None, tmux_timeout()) {
        Ok(Some(output)) if output.status.code().is_some() => {
            HUNG_KILLS.with_borrow_mut(|hung| hung.answered(name));
            true
        }
        Ok(Some(output)) => {
            kill_hung(name, &format!("{kill:?}: {}", output.status));
            false
        }
        Ok(None) => {
            kill_hung(name, &format!("{kill:?}: timed out"));
            false
        }
        Err(_) => false,
    }
}

thread_local! {
    static HUNG_KILLS: std::cell::RefCell<Hung> = std::cell::RefCell::new(Hung::default());
}

/// How long the daemon leaves a session alone after a kill of it got no answer: `HUNG_RETRY`, or
/// `silence_limit` when that is shorter.
fn kill_retry() -> Duration {
    HUNG_RETRY.min(silence_limit())
}

/// How long the daemon still leaves the tmux session `name` alive, as a kill of it got no answer
/// less than `kill_retry` ago.
pub fn kill_left(name: &str) -> Option<Duration> {
    HUNG_KILLS.with_borrow(|hung| hung.left(name, crate::clock::instant(), kill_retry()))
}

/// Forgets a kill of `name` that got no answer, as tmux just made a new session of that name: the
/// old one is gone, and a kill of the new one is made at once.
pub(super) fn made(name: &str) {
    HUNG_KILLS.with_borrow_mut(|hung| hung.answered(name));
}

/// Records that a kill of `name` got no answer, so the tick asks tmux nothing more and later ticks
/// leave that session alone for `kill_retry`.
fn kill_hung(name: &str, error: &str) {
    HUNG_KILLS.with_borrow_mut(|hung| hung.hung(name, crate::clock::instant(), kill_retry()));
    no_answer(error, false);
}

/// The clone a worktree belongs to: the folder holding its common `.git`.
pub fn clone_of(worktree: &Path) -> Option<PathBuf> {
    let common =
        run(git(worktree).args(["rev-parse", "--path-format=absolute", "--git-common-dir"]))
            .ok()?;
    Path::new(common.trim()).parent().map(Path::to_path_buf)
}

/// Pastes `text` into `pane` as one bracketed paste, then presses Enter. tmux reads the text from
/// stdin, so none of it is taken for key names.
pub fn type_text(pane: &str, text: &str) -> Result<(), String> {
    paste(pane, text).map_err(|error| error.to_string())?;
    press(pane, "Enter").map_err(|error| error.to_string())
}

/// `text` without its control characters, newline and tab kept: an escape sequence would end a
/// bracketed paste, and what follows would reach the terminal as keystrokes.
pub fn typable(text: &str) -> String {
    text.replace(|c: char| c.is_control() && !matches!(c, '\n' | '\t'), "")
}

/// Pastes the `typable` part of `text` into `pane` as one bracketed paste, read from stdin so no
/// part of it is an argument tmux could take for a key name or a command. `Refused` says that
/// nothing reached the pane.
pub fn paste(pane: &str, text: &str) -> Result<(), Unpressed> {
    let buffer = format!("priory{pane}");
    // Only the paste types, so a load that failed in any way typed nothing.
    pressed(
        tmux().args(["load-buffer", "-b", &buffer, "-"]),
        Some(typable(text).into_bytes()),
    )
    .map_err(|error| Unpressed::Refused(error.to_string()))?;
    pressed(
        tmux().args(["paste-buffer", "-p", "-d", "-b", &buffer, "-t", pane]),
        None,
    )
}

/// Why a key press or a paste failed.
#[derive(Debug, Clone, PartialEq)]
pub enum Unpressed {
    /// tmux never started, was not asked, or exited with an error. It checks the pane, the key and
    /// the client before it sends one key or pastes, so it sent nothing.
    Refused(String),
    /// tmux ran past the command timeout, died of a signal, or its end could not be read, so the
    /// key may have gone.
    Unsure(String),
}

impl std::fmt::Display for Unpressed {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Unpressed::Refused(error) | Unpressed::Unsure(error) => formatter.write_str(error),
        }
    }
}

/// Presses the key tmux names `key`, such as `Enter` or `C-c`, in `pane`.
pub fn press(pane: &str, key: &str) -> Result<(), Unpressed> {
    match pressed(tmux().args(["send-keys", "-t", pane, key]), None) {
        // tmux 3.8 refuses send-keys while the client it picks is read-only, as a view's is.
        Err(Unpressed::Refused(error)) if error.contains("client is read-only") => {
            let bytes = key_bytes(key).ok_or(Unpressed::Refused(error))?;
            let buffer = format!("priorykey{pane}");
            pressed(
                tmux().args(["load-buffer", "-b", &buffer, "-"]),
                Some(bytes),
            )
            .map_err(|error| Unpressed::Refused(error.to_string()))?;
            pressed(
                tmux().args(["paste-buffer", "-d", "-r", "-b", &buffer, "-t", pane]),
                None,
            )
        }
        pressed => pressed,
    }
}

/// Runs the tmux `command` of a press or a paste, telling a refusal from an end it cannot see.
fn pressed(command: &mut Command, input: Option<Vec<u8>>) -> Result<(), Unpressed> {
    if let Some(error) = not_asked() {
        return Err(Unpressed::Refused(format!(
            "{command:?}: not run, as an earlier tmux call gave no answer: {error}"
        )));
    }
    let timeout = tmux_timeout();
    let ended = match spawned_within(command, input, timeout) {
        Ok(ended) => ended,
        Err(error) => return Err(Unpressed::Refused(format!("{command:?}: {error}"))),
    };
    match ended {
        Ok(Some(output)) if output.status.success() => Ok(()),
        Ok(Some(output)) => {
            let error = format!(
                "{command:?}: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            );
            // A tmux killed by a signal may have sent the key before it died.
            if output.status.code().is_some() {
                return Err(Unpressed::Refused(error));
            }
            let error = format!("{error} ({})", output.status);
            no_answer(&error, false);
            Err(Unpressed::Unsure(error))
        }
        // Rounded up, as `fed_raw_within` words it, since the keyboard reads this wording.
        Ok(None) => {
            let error = format!(
                "{command:?}: timed out after {}s",
                timeout.as_secs_f64().ceil()
            );
            no_answer(&error, false);
            Err(Unpressed::Unsure(error))
        }
        Err(error) => Err(Unpressed::Unsure(format!("{command:?}: {error}"))),
    }
}

/// The bytes a terminal sends for the tmux key `key`, for the keys the daemon and the keyboard press.
pub fn key_bytes(key: &str) -> Option<Vec<u8>> {
    let bytes: &[u8] = match key {
        "Enter" => b"\r",
        "Escape" => b"\x1b",
        "Tab" => b"\t",
        "BTab" => b"\x1b[Z",
        "Up" => b"\x1b[A",
        "Down" => b"\x1b[B",
        "Right" => b"\x1b[C",
        "Left" => b"\x1b[D",
        "PageUp" => b"\x1b[5~",
        "PageDown" => b"\x1b[6~",
        "C-c" => b"\x03",
        "C-d" => b"\x04",
        _ if key.len() == 1 && key.is_ascii() => key.as_bytes(),
        _ => return None,
    };
    Some(bytes.to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_whose_kill_hung_is_left_alone_for_the_rest_of_the_retry() {
        let at = crate::clock::stopwatch();
        let retry = Duration::from_secs(60);
        let mut hung = Hung::default();
        assert_eq!(hung.left("priory-1", at, retry), None);
        hung.hung("priory-1", at, retry);
        let later = at + Duration::from_secs(20);
        assert_eq!(
            hung.left("priory-1", later, retry),
            Some(Duration::from_secs(40))
        );
        assert_eq!(hung.left("priory-1", at + retry, retry), None);
        hung.answered("priory-1");
        assert_eq!(hung.left("priory-1", later, retry), None);
    }

    #[test]
    fn a_pane_whose_capture_hung_is_left_unread_until_the_retry() {
        let at = crate::clock::stopwatch();
        let mut hung = Hung::default();
        assert!(!hung.skips("%1", at, HUNG_RETRY));
        hung.hung("%1", at, HUNG_RETRY);
        assert!(hung.skips("%1", at + Duration::from_secs(1), HUNG_RETRY));
        assert!(!hung.skips("%2", at + Duration::from_secs(1), HUNG_RETRY));
        assert!(!hung.skips("%1", at + HUNG_RETRY, HUNG_RETRY));
        hung.hung("%1", at + HUNG_RETRY, HUNG_RETRY);
        hung.answered("%1");
        assert!(!hung.skips("%1", at + HUNG_RETRY + Duration::from_secs(1), HUNG_RETRY));
    }

    #[test]
    fn a_press_that_never_started_or_exited_with_an_error_sent_nothing() {
        let unstarted = pressed(&mut Command::new("/no/such/tmux"), None);
        let refused = pressed(Command::new("sh").args(["-c", "exit 1"]), None);

        assert!(
            matches!(unstarted, Err(Unpressed::Refused(_))),
            "{unstarted:?}"
        );
        assert!(matches!(refused, Err(Unpressed::Refused(_))), "{refused:?}");
    }

    fn listed(stderr: &str) -> Found<String> {
        listing(Command::new("sh").args(["-c", "echo \"$0\" >&2; exit 1", stderr]))
    }

    #[test]
    fn a_listing_is_gone_only_when_tmux_says_the_session_or_its_server_does_not_exist() {
        let gone = [
            "can't find session: priory-1",
            "no current target",
            "no server running on /tmp/tmux-1000/default",
            "error connecting to /tmp/tmux-1000/default (No such file or directory)",
        ];
        for stderr in gone {
            assert_eq!(listed(stderr), Found::Gone, "{stderr}");
        }
        let unknown = [
            "error connecting to /tmp/tmux-1000/default (Permission denied)",
            "server exited unexpectedly",
        ];
        for stderr in unknown {
            assert!(matches!(listed(stderr), Found::Unknown(_)), "{stderr}");
        }
    }

    #[test]
    fn a_listing_that_never_started_or_was_killed_gave_no_answer() {
        let unstarted = listing(&mut Command::new("/no/such/tmux"));
        let killed =
            listing(Command::new("sh").args(["-c", "echo \"can't find session\" >&2; kill -9 $$"]));

        assert!(matches!(unstarted, Found::Unknown(_)), "{unstarted:?}");
        assert!(matches!(killed, Found::Unknown(_)), "{killed:?}");
    }

    #[test]
    fn a_press_killed_by_a_signal_may_have_sent_its_key() {
        let killed = pressed(Command::new("sh").args(["-c", "kill -9 $$"]), None);

        assert!(matches!(killed, Err(Unpressed::Unsure(_))), "{killed:?}");
    }
}
