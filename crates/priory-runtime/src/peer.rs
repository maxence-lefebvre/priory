//! Which process sent a line on the daemon's socket, and what shows that a process runs inside a
//! run: its `PRIORY_SESSION` or `PRIORY_COMMAND`, an ancestor's, or the agents slice every run and
//! every command of a task's folder starts in.

use std::collections::HashSet;
use std::fs;
use std::net::{IpAddr, SocketAddr};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};

/// The variables a run's processes carry: a run's pane sets the first, and the daemon sets the
/// second on each command it starts in a task's folder.
pub const MARKERS: [&str; 2] = ["PRIORY_SESSION", COMMAND];

/// The variable that marks a command the daemon starts in a task's folder, a run's own.
pub const COMMAND: &str = "PRIORY_COMMAND";

/// Where a line on the socket came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Peer {
    /// The process that connected, by its id.
    Process(u32),
    /// A connection whose process the daemon cannot read, as on a system with no `SO_PEERCRED`.
    Unread,
    /// A run's spool, which the daemon replays when it starts.
    Spool,
}

/// The process at the other end of `stream`, from `SO_PEERCRED`.
#[cfg(target_os = "linux")]
pub fn of(stream: &UnixStream) -> Peer {
    use std::os::fd::AsRawFd;
    let mut cred = libc::ucred {
        pid: 0,
        uid: 0,
        gid: 0,
    };
    let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    // SAFETY: `cred` and `len` outlive the call, and `len` holds `cred`'s size.
    let done = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&raw mut cred).cast(),
            &raw mut len,
        )
    };
    match u32::try_from(cred.pid) {
        Ok(pid) if done == 0 && pid > 0 => Peer::Process(pid),
        _ => Peer::Unread,
    }
}

/// The process at the other end of `stream`: unread off Linux.
#[cfg(not(target_os = "linux"))]
pub fn of(_: &UnixStream) -> Peer {
    Peer::Unread
}

/// Why a line from `peer` cannot act as a person: it comes from a run, or from a process the
/// daemon cannot read on Linux. None for a person's process, and off Linux for an unread one.
pub fn refusal(peer: Peer) -> Option<String> {
    match peer {
        Peer::Spool => Some("it was replayed from a run's spool".to_owned()),
        Peer::Unread if cfg!(target_os = "linux") => {
            Some("the daemon cannot read which process sent it".to_owned())
        }
        Peer::Unread => None,
        Peer::Process(pid) => run_marker_of(Path::new("/proc"), pid, std::process::id(), &slices()),
    }
}

/// The slices a run starts in: the configured one and the default.
fn slices() -> [String; 2] {
    [crate::slice::name(), crate::slice::DEFAULT.to_owned()]
}

/// What shows that this process runs inside a run: its own `PRIORY_SESSION` or `PRIORY_COMMAND`,
/// an ancestor's, or the agents slice every run starts in. The real `/proc` counts first, and a
/// stand-in only after it.
pub fn run_marker() -> Option<String> {
    if let Some(name) = MARKERS.iter().find(|name| std::env::var_os(name).is_some()) {
        let value = std::env::var_os(name).unwrap_or_default();
        return Some(format!("{name} is set{}", hint(value.as_encoded_bytes())));
    }
    let real = PathBuf::from("/proc");
    let stand_in = Some(crate::room::proc()).filter(|proc| *proc != real);
    let slices = slices();
    let real = marker_in(&real, "self", test_bound(), &slices);
    real.or_else(|| stand_in.and_then(|proc| marker_in(&proc, "self", None, &slices)))
}

/// The process a test names in `PRIORY_TEST_ABOVE`: `run_marker` ignores it, its ancestors and its
/// cgroup, so a suite run from a run's pane passes as on CI. A release build never reads it.
fn test_bound() -> Option<u32> {
    if !cfg!(debug_assertions) {
        return None;
    }
    std::env::var("PRIORY_TEST_ABOVE").ok()?.parse().ok()
}

/// What `proc` shows of process `own` running inside a run, ignoring `bound`, its ancestors and its
/// cgroup.
fn marker_in(proc: &Path, own: &str, bound: Option<u32>, slices: &[String]) -> Option<String> {
    let stop = bound.map(|pid| ancestors(proc, pid)).unwrap_or_default();
    if let Some((_, name, value)) = marked_from(proc, parent(proc, own), &stop) {
        return Some(format!("a parent process sets {name}{}", hint(&value)));
    }
    let path = crate::cgroup::path_in(proc, own)?;
    let shared = bound.and_then(|pid| crate::cgroup::path_in(proc, &pid.to_string()));
    if shared.as_deref() == Some(path.as_str()) {
        return None;
    }
    slices
        .iter()
        .find(|slice| crate::cgroup::in_slice(&path, slice))
        .map(|slice| format!("it runs in {slice}"))
}

/// What shows that process `peer` runs inside a run, read from `proc` by the daemon, process `own`.
/// It stops at the daemon's own ancestors, and skips the daemon's own cgroup, since what the daemon
/// shares tells no run from a person. A peer it cannot read is refused too.
pub fn run_marker_of(proc: &Path, peer: u32, own: u32, slices: &[String]) -> Option<String> {
    let id = peer.to_string();
    let started = start_in(proc, peer);
    if started.is_none() || fs::read(proc.join(&id).join("environ")).is_err() {
        return Some(format!("the daemon cannot read process {peer}"));
    }
    let marker = read_marker(proc, peer, own, slices);
    // A peer that exited during the reads left nothing to read, which looks like a person's.
    if start_in(proc, peer) != started {
        return Some(format!(
            "process {peer} exited while the daemon read it: it hung up"
        ));
    }
    marker
}

/// `run_marker_of` for a peer whose environment the daemon could read.
fn read_marker(proc: &Path, peer: u32, own: u32, slices: &[String]) -> Option<String> {
    let id = peer.to_string();
    let daemons = ancestors(proc, own);
    match marked_from(proc, Some(peer), &daemons) {
        Some((pid, name, value)) if pid == peer => {
            return Some(format!("it sets {name}{}", hint(&value)));
        }
        Some((_, name, value)) => {
            return Some(format!("a parent process sets {name}{}", hint(&value)));
        }
        None => {}
    }
    let Ok(text) = fs::read_to_string(proc.join(&id).join("cgroup")) else {
        return Some(format!(
            "the daemon cannot read the cgroup of process {peer}"
        ));
    };
    let path = crate::cgroup::unified(&text)?;
    if crate::cgroup::path_in(proc, &own.to_string()).as_deref() == Some(path) {
        return None;
    }
    slices
        .iter()
        .find(|slice| crate::cgroup::in_slice(path, slice))
        .map(|slice| format!("it runs in {slice}"))
}

/// The run session a line from `peer` comes from: the `PRIORY_SESSION` of its run's pane, the
/// process whose parent is the daemon's tmux server. None for a person's process, a spool and a
/// peer the daemon cannot read. `Err` says which process claims a session its pane does not hold.
pub fn session_of(peer: Peer) -> Result<Option<String>, String> {
    let Peer::Process(pid) = peer else {
        return Ok(None);
    };
    session_in(Path::new("/proc"), pid, std::process::id(), server)
}

/// Where `server` asks for the daemon's tmux server: a test's stand-in, else tmux.
type Lookup = std::rc::Rc<dyn Fn() -> Option<u32>>;

thread_local! {
    static LOOKUP: std::cell::RefCell<Option<Lookup>> = const { std::cell::RefCell::new(None) };
    /// The server this tick found, with its start time, so a restarted server never passes for it.
    static KNOWN: std::cell::Cell<Option<(u32, u64)>> = const { std::cell::Cell::new(None) };
}

/// Starts a daemon tick: the next line that claims a session asks tmux for its server again.
pub fn new_tick() {
    KNOWN.set(None);
}

/// Runs `run` with process `server` standing in for the daemon's tmux server on this thread, as a
/// test substitutes its terminal host.
pub fn with_server<T>(server: u32, run: impl FnOnce() -> T) -> T {
    with_lookup(move || Some(server), run)
}

/// Runs `run` with `lookup` answering in place of tmux which process is the daemon's tmux server
/// on this thread, so a test can change the server and count how often it is asked.
pub fn with_lookup<T>(lookup: impl Fn() -> Option<u32> + 'static, run: impl FnOnce() -> T) -> T {
    let before = LOOKUP.replace(Some(std::rc::Rc::new(lookup)));
    let known = KNOWN.take();
    let result = run();
    LOOKUP.set(before);
    KNOWN.set(known);
    result
}

/// The daemon's tmux server: the one this tick found while that process still runs, else the one
/// tmux or this thread's stand-in names now. No server is never kept, so the next line asks again.
fn server() -> Option<u32> {
    if let Some((pid, started)) = KNOWN.get()
        && start_of(pid) == Some(started)
    {
        return Some(pid);
    }
    let pid = match LOOKUP.with_borrow(Clone::clone) {
        Some(lookup) => lookup(),
        None => crate::runtime::server_pid().and_then(|pid| pid.parse().ok()),
    };
    KNOWN.set(pid.and_then(|pid| Some((pid, start_of(pid)?))));
    pid
}

/// When process `pid` started, in clock ticks after boot, while it runs and is no zombie.
fn start_of(pid: u32) -> Option<u64> {
    start_in(Path::new("/proc"), pid)
}

/// `start_of` read from `proc`.
fn start_in(proc: &Path, pid: u32) -> Option<u64> {
    let stat = fs::read_to_string(proc.join(pid.to_string()).join("stat")).ok()?;
    // The fields after the command name, which may hold spaces, start at its last `)`.
    let fields: Vec<&str> = stat.rsplit_once(')')?.1.split_whitespace().collect();
    (fields.first() != Some(&"Z")).then_some(())?;
    fields.get(19)?.parse().ok()
}

/// The `PRIORY_SESSION` of the pane above process `peer` in `proc`: the process whose parent is the
/// tmux server that `server` finds. The daemon gave the pane that variable, and a run cannot change
/// it. The walk stops at the pane, init and the daemon `own`'s ancestors, so nothing above the
/// pane counts. `Err` when a process below the pane holds another value, and when one sets it but
/// the walk meets no pane, or uses up its depth first.
pub fn session_in(
    proc: &Path,
    peer: u32,
    own: u32,
    server: impl FnOnce() -> Option<u32>,
) -> Result<Option<String>, String> {
    let stop = ancestors(proc, own);
    let mut chain = Vec::new();
    let mut pid = Some(peer);
    for _ in 0..DEPTH {
        let Some(id) = pid.filter(|id| *id > 1 && !stop.contains(id)) else {
            break;
        };
        let above = parent(proc, &id.to_string());
        chain.push((id, session_value(proc, id), above));
        pid = above;
    }
    let ended = pid.is_none_or(|id| id <= 1 || stop.contains(&id));
    let deep = || format!("the walk from process {peer} passed {DEPTH} processes before its pane");
    let Some(first) = chain.iter().find(|(_, value, _)| value.is_some()) else {
        return if ended { Ok(None) } else { Err(deep()) };
    };
    let first = first.0;
    // Only a line that claims a session asks tmux for its server.
    let server = server();
    let Some(index) = chain
        .iter()
        .position(|(_, _, above)| above.is_some() && *above == server)
    else {
        return Err(if ended {
            format!(
                "process {first} sets PRIORY_SESSION outside a pane of the daemon's tmux server"
            )
        } else {
            deep()
        });
    };
    let below = &chain[..=index];
    let (pane, session, _) = &below[index];
    let Some(session) = session else {
        return match below.iter().find(|(_, value, _)| value.is_some()) {
            Some((other, _, _)) => Err(format!(
                "process {other} sets PRIORY_SESSION under a pane that sets none, process {pane}"
            )),
            None => Ok(None),
        };
    };
    if let Some((other, _, _)) = below
        .iter()
        .find(|(_, value, _)| value.as_ref().is_some_and(|value| value != session))
    {
        return Err(format!(
            "process {other} sets PRIORY_SESSION to another session than its run's pane, process {pane}"
        ));
    }
    Ok(String::from_utf8(session.clone()).ok())
}

/// The value of `PRIORY_SESSION` in the environment process `pid` started with, when it holds one.
fn session_value(proc: &Path, pid: u32) -> Option<Vec<u8>> {
    let environ = fs::read(proc.join(pid.to_string()).join("environ")).ok()?;
    environ
        .split(|byte| *byte == 0)
        .find_map(|entry| entry.strip_prefix(b"PRIORY_SESSION=").map(<[u8]>::to_vec))
}

/// The first of `MARKERS` in the environment process `pid` started with, and its value.
fn marker_of(proc: &Path, pid: u32) -> Option<(&'static str, Vec<u8>)> {
    let environ = fs::read(proc.join(pid.to_string()).join("environ")).ok()?;
    environ.split(|byte| *byte == 0).find_map(|entry| {
        MARKERS.into_iter().find_map(|name| {
            let value = entry.strip_prefix(name.as_bytes())?.strip_prefix(b"=")?;
            Some((name, value.to_vec()))
        })
    })
}

/// What a refusal adds for a marker of `value`: an answer's command in a task's worktree acts as
/// the person only from a folder the factory names.
fn hint(value: &[u8]) -> &'static str {
    match value.starts_with(ANSWER.as_bytes()) {
        true => {
            ", as an answer's command in a task's worktree does: to run it as the person, give the command a target that [asks.targets] names"
        }
        false => "",
    }
}

/// How `PRIORY_COMMAND` starts on an answer's command, which a person's answer starts.
pub const ANSWER: &str = "answer ";

/// Process `own` and its parents up to init, which a walk from a peer stops at.
fn ancestors(proc: &Path, own: u32) -> HashSet<u32> {
    let mut daemons = HashSet::new();
    let mut above = Some(own);
    for _ in 0..DEPTH {
        let Some(pid) = above.filter(|pid| *pid > 1 && daemons.insert(*pid)) else {
            break;
        };
        above = parent(proc, &pid.to_string());
    }
    daemons
}

/// How many processes up a walk reads at most, since a stand-in `/proc` may hold a loop.
const DEPTH: usize = 64;

/// The first process from `start` up, before init or one of `stop`, whose environment holds one
/// of `MARKERS`, with that marker and its value. It reads past a process whose environment it
/// cannot read, such as the `sshd` processes above a person's shell over SSH.
fn marked_from(
    proc: &Path,
    start: Option<u32>,
    stop: &HashSet<u32>,
) -> Option<(u32, &'static str, Vec<u8>)> {
    let mut pid = start;
    for _ in 0..DEPTH {
        let id = pid.filter(|id| *id > 1 && !stop.contains(id))?;
        if let Some((name, value)) = marker_of(proc, id) {
            return Some((id, name, value));
        }
        pid = parent(proc, &id.to_string());
    }
    None
}

/// Why an HTTP request may not act as a person.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refused {
    /// The process that sent it runs inside a run, for this reason.
    Run(String),
    /// The server could not tell which program sent it, for this reason.
    Unknown(String),
}

/// The user this process runs as.
pub fn own_uid() -> u32 {
    // SAFETY: geteuid reads the process's own user and cannot fail.
    unsafe { libc::geteuid() }
}

/// Why an HTTP request on the connection from `client` to `server` cannot act as a person: the
/// process that holds the client's end runs inside a run. A client at one of this machine's
/// addresses is refused too when no live socket holds its end, as when it hung up before the
/// reply, and when the daemon's user holds that end in a process the daemon cannot find, as an
/// `ssh -L` session's under `sshd`. None for a client at another machine's address, such as a phone,
/// and for a socket another user holds, such as a proxy that runs as root. Linux only.
pub fn http_refusal(client: SocketAddr, server: SocketAddr) -> Option<Refused> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    let mine = Own {
        pid: std::process::id(),
        uid: own_uid(),
    };
    refusal_in(
        Path::new("/proc"),
        client,
        server,
        mine,
        local(client),
        &slices(),
    )
}

/// The daemon's own process and user.
#[derive(Clone, Copy)]
struct Own {
    pid: u32,
    uid: u32,
}

/// Whether `client` is one of this machine's addresses: only a local address can be bound.
fn local(client: SocketAddr) -> bool {
    let probe = probe(client);
    probe.ip().is_loopback() || std::net::UdpSocket::bind(probe).is_ok()
}

/// The address to bind to learn whether `client` is local: its IP on port 0, an IPv4 one as itself,
/// and an IPv6 one with its scope, since a link-local address binds only on its own interface.
fn probe(client: SocketAddr) -> SocketAddr {
    match client {
        SocketAddr::V6(v6) if let Some(v4) = v6.ip().to_ipv4_mapped() => {
            SocketAddr::new(IpAddr::V4(v4), 0)
        }
        mut other => {
            other.set_port(0);
            other
        }
    }
}

/// `http_refusal` read from `proc`, for the daemon `own`, and a client `local` to this machine.
fn refusal_in(
    proc: &Path,
    client: SocketAddr,
    server: SocketAddr,
    own: Own,
    local: bool,
    slices: &[String],
) -> Option<Refused> {
    let gone = || {
        Refused::Unknown(
            "no live socket on this machine holds the client's end: it hung up".to_owned(),
        )
    };
    let Some(socket) = tcp_socket(proc, client, server) else {
        return local.then(gone);
    };
    if socket.inode == 0 {
        return local.then(gone);
    }
    if let Some(pid) = holder(proc, socket.inode) {
        let id = pid.to_string();
        if fs::read(proc.join(&id).join("environ")).is_err() {
            return Some(Refused::Unknown(format!(
                "the daemon cannot read process {pid}"
            )));
        }
        let marker = run_marker_of(proc, pid, own.pid, slices);
        // A holder that exited during the reads left nothing to read, which looks like a person's.
        if !holds(proc, pid, socket.inode) {
            return Some(gone());
        }
        return marker.map(Refused::Run);
    }
    if socket.uid != own.uid {
        return None;
    }
    Some(Refused::Unknown(
        "the daemon cannot find which of its user's processes holds it".to_owned(),
    ))
}

/// A line of `/proc/net/tcp`: the socket's inode, 0 once no process holds it, and its user.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Socket {
    inode: u64,
    uid: u32,
}

/// The socket in `proc` from `client` to `server`.
fn tcp_socket(proc: &Path, client: SocketAddr, server: SocketAddr) -> Option<Socket> {
    ["tcp", "tcp6"].iter().find_map(|table| {
        let text = fs::read_to_string(proc.join("net").join(table)).ok()?;
        text.lines()
            .skip(1)
            .find_map(|line| socket_of(line, client, server))
    })
}

/// The process in `proc` that holds socket `inode`.
fn holder(proc: &Path, inode: u64) -> Option<u32> {
    fs::read_dir(proc).ok()?.flatten().find_map(|entry| {
        let pid: u32 = entry.file_name().to_str()?.parse().ok()?;
        holds(proc, pid, inode).then_some(pid)
    })
}

/// Whether process `pid` in `proc` holds socket `inode`.
fn holds(proc: &Path, pid: u32, inode: u64) -> bool {
    let link = PathBuf::from(format!("socket:[{inode}]"));
    fs::read_dir(proc.join(pid.to_string()).join("fd")).is_ok_and(|fds| {
        fds.flatten()
            .any(|fd| fs::read_link(fd.path()).is_ok_and(|to| to == link))
    })
}

/// The process in `proc` that holds the TCP socket from `client` to `server`.
#[cfg(test)]
fn tcp_process(proc: &Path, client: SocketAddr, server: SocketAddr) -> Option<u32> {
    let socket = tcp_socket(proc, client, server)?;
    holder(proc, socket.inode)
}

/// The socket a line of `/proc/net/tcp` or `tcp6` holds, when its local end is `local` and its
/// remote end `remote`.
fn socket_of(line: &str, local: SocketAddr, remote: SocketAddr) -> Option<Socket> {
    let fields: Vec<&str> = line.split_whitespace().collect();
    let (from, to, uid, inode) = (
        fields.get(1)?,
        fields.get(2)?,
        fields.get(7)?,
        fields.get(9)?,
    );
    let same = |field: &str, wanted: SocketAddr| {
        address_of(field).is_some_and(|read| {
            read.port() == wanted.port() && read.ip().to_canonical() == wanted.ip().to_canonical()
        })
    };
    if !(same(from, local) && same(to, remote)) {
        return None;
    }
    Some(Socket {
        inode: inode.parse().ok()?,
        uid: uid.parse().ok()?,
    })
}

/// An address as `/proc/net/tcp` writes it: the IP's 32-bit words in hex, each in the host's byte
/// order, then the port in hex.
fn address_of(field: &str) -> Option<SocketAddr> {
    let (ip, port) = field.split_once(':')?;
    let port = u16::from_str_radix(port, 16).ok()?;
    let words: Option<Vec<[u8; 4]>> = (0..ip.len() / 8)
        .map(|at| {
            let word = u32::from_str_radix(ip.get(at * 8..at * 8 + 8)?, 16).ok()?;
            Some(word.to_ne_bytes())
        })
        .collect();
    let bytes: Vec<u8> = words?.concat();
    let ip = match bytes.len() {
        4 => IpAddr::from(<[u8; 4]>::try_from(bytes).ok()?),
        16 => IpAddr::from(<[u8; 16]>::try_from(bytes).ok()?),
        _ => return None,
    };
    Some(SocketAddr::new(ip, port))
}

/// The parent of `process` (`self` for this one) in `proc`.
fn parent(proc: &Path, process: &str) -> Option<u32> {
    let stat = fs::read_to_string(proc.join(process).join("stat")).ok()?;
    // The command name in parentheses may hold spaces, so the fields after it start at its last `)`.
    stat.rsplit_once(')')?
        .1
        .split_whitespace()
        .nth(1)?
        .parse()
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A stand-in `/proc` under a fresh folder.
    struct Proc(PathBuf);

    impl Proc {
        fn new(name: &str) -> Proc {
            let dir =
                std::env::temp_dir().join(format!("priory-peer-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Proc(dir)
        }

        /// Adds process `pid` under `parent`, with its environment and cgroup.
        fn process(&self, pid: u32, parent: u32, environ: &[&str], cgroup: &str) -> &Proc {
            let dir = self.0.join(pid.to_string());
            fs::create_dir_all(&dir).unwrap();
            let fields = format!("S {parent} 1 1{} 100", " 0".repeat(15));
            fs::write(dir.join("stat"), format!("{pid} (a (b) c) {fields}")).unwrap();
            let environ: Vec<u8> = environ
                .iter()
                .flat_map(|entry| entry.bytes().chain([0]))
                .collect();
            fs::write(dir.join("environ"), environ).unwrap();
            fs::write(dir.join("cgroup"), format!("0::{cgroup}\n")).unwrap();
            self
        }

        /// Adds process `pid` under `parent`, whose environment no one can read.
        fn unreadable(&self, pid: u32, parent: u32) -> &Proc {
            self.process(pid, parent, &[], USER);
            fs::remove_file(self.0.join(pid.to_string()).join("environ")).unwrap();
            self
        }

        fn marker(&self, peer: u32, own: u32) -> Option<String> {
            run_marker_of(&self.0, peer, own, &[DAEMON_SLICE.to_owned()])
        }

        /// The session of `peer` for the daemon 10, under the tmux server 3.
        fn session(&self, peer: u32) -> Result<Option<String>, String> {
            session_in(&self.0, peer, 10, || Some(3))
        }
    }

    impl Drop for Proc {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    const DAEMON_SLICE: &str = "priory-agents.slice";
    const USER: &str = "/user.slice/user-1000.slice/user@1000.service";

    fn scope(name: &str) -> String {
        format!("{USER}/priory.slice/{DAEMON_SLICE}/{name}.scope")
    }

    /// The daemon, 10 under the user manager 2, with no marker of its own.
    fn daemon(name: &str) -> Proc {
        let proc = Proc::new(name);
        proc.process(2, 1, &[], USER).process(
            10,
            2,
            &["HOME=/home/a"],
            &format!("{USER}/priory.service"),
        );
        proc
    }

    #[test]
    fn a_peer_that_holds_priory_session_or_under_a_parent_that_does_is_a_runs() {
        let proc = daemon("session");
        proc.process(20, 2, &["PRIORY_SESSION=abc"], USER)
            .process(21, 20, &["PATH=/bin"], USER)
            .process(22, 21, &[], USER);
        assert_eq!(
            proc.marker(20, 10).as_deref(),
            Some("it sets PRIORY_SESSION")
        );
        assert_eq!(
            proc.marker(22, 10).as_deref(),
            Some("a parent process sets PRIORY_SESSION")
        );
    }

    #[test]
    fn a_test_bound_hides_its_process_its_parents_and_its_cgroup_and_nothing_below() {
        let proc = Proc::new("bound");
        let pane = scope("run-a");
        // An agent's shell 20 runs the test process 30, which starts `priory` 40, `sh` 41 with a
        // session of its own and the child 42, and a process 50 in another run's scope.
        proc.process(2, 1, &[], USER)
            .process(20, 2, &["PRIORY_SESSION=agent"], &pane)
            .process(30, 20, &["PRIORY_SESSION=agent"], &pane)
            .process(40, 30, &["PATH=/bin"], &pane)
            .process(41, 30, &["PRIORY_SESSION=s"], &pane)
            .process(42, 41, &[], &pane)
            .process(50, 30, &[], &scope("run-b"))
            .process(60, 2, &[], &pane);
        let slices = [DAEMON_SLICE.to_owned()];
        let marker = |own: u32, bound| marker_in(&proc.0, &own.to_string(), bound, &slices);
        let parent = Some("a parent process sets PRIORY_SESSION");
        let slice = Some("it runs in priory-agents.slice");

        assert_eq!(marker(40, None).as_deref(), parent);
        assert_eq!(marker(60, None).as_deref(), slice);
        assert_eq!(marker(40, Some(30)), None);
        assert_eq!(marker(60, Some(30)), None);
        assert_eq!(marker(42, Some(30)).as_deref(), parent);
        assert_eq!(marker(50, Some(30)).as_deref(), slice);
    }

    /// The daemon 10 and the tmux server 3, both under the user manager 2. The server holds
    /// `server`, as one started from a shell that sets `PRIORY_SESSION` does.
    fn tmux(name: &str, server: &[&str]) -> Proc {
        let proc = daemon(name);
        proc.process(3, 2, server, USER);
        proc
    }

    #[test]
    fn a_peers_session_is_its_panes_and_nothing_above_the_pane_counts() {
        let proc = tmux("session-of", &["PRIORY_SESSION=server"]);
        proc.process(20, 3, &["PRIORY_SESSION=t3 abc"], USER)
            .unreadable(21, 20)
            .process(22, 21, &["PATH=/bin"], USER)
            .process(23, 22, &["PRIORY_SESSION=t3 abc"], USER)
            .process(30, 3, &["PATH=/bin"], USER)
            .process(31, 30, &[], USER);
        assert_eq!(proc.session(20), Ok(Some("t3 abc".to_owned())));
        assert_eq!(proc.session(22), Ok(Some("t3 abc".to_owned())));
        assert_eq!(proc.session(23), Ok(Some("t3 abc".to_owned())));
        assert_eq!(proc.session(30), Ok(None));
        assert_eq!(proc.session(31), Ok(None));
        assert_eq!(session_of(Peer::Spool), Ok(None));
        assert_eq!(session_of(Peer::Unread), Ok(None));
    }

    #[test]
    fn a_child_that_sets_another_runs_session_is_refused() {
        let proc = tmux("spoof", &[]);
        proc.process(20, 3, &["PRIORY_SESSION=a"], USER)
            .process(21, 20, &["PRIORY_SESSION=b"], USER)
            .unreadable(22, 21)
            .process(23, 22, &["PATH=/bin"], USER)
            .process(30, 3, &["PATH=/bin"], USER)
            .process(31, 30, &["PRIORY_SESSION=b"], USER);
        let refused = Err(
            "process 21 sets PRIORY_SESSION to another session than its run's pane, process 20"
                .to_owned(),
        );
        assert_eq!(proc.session(21), refused);
        assert_eq!(proc.session(23), refused);
        assert_eq!(
            proc.session(31),
            Err(
                "process 31 sets PRIORY_SESSION under a pane that sets none, process 30".to_owned()
            )
        );
    }

    #[test]
    fn a_chain_deeper_than_the_walk_is_refused() {
        let proc = tmux("deep", &[]);
        proc.process(20, 3, &["PRIORY_SESSION=a"], USER);
        // A run's child that sets another run's session, then nests more shells than the walk reads.
        for pid in 100..=165 {
            proc.process(
                pid,
                if pid == 100 { 20 } else { pid - 1 },
                &["PRIORY_SESSION=b"],
                USER,
            );
        }
        // A run's own deep chain within the walk.
        for pid in 200..=240 {
            proc.process(
                pid,
                if pid == 200 { 20 } else { pid - 1 },
                &["PRIORY_SESSION=a"],
                USER,
            );
        }
        assert_eq!(
            proc.session(165),
            Err("the walk from process 165 passed 64 processes before its pane".to_owned())
        );
        assert_eq!(proc.session(240), Ok(Some("a".to_owned())));
    }

    #[test]
    fn an_orphan_that_sets_a_session_is_refused() {
        let proc = tmux("orphan", &[]);
        proc.process(40, 1, &["PRIORY_SESSION=b"], USER)
            .process(41, 2, &["PRIORY_SESSION=b"], USER)
            .process(42, 41, &["PATH=/bin"], USER)
            .process(43, 1, &["PATH=/bin"], USER);
        let outside = |pid: u32| {
            Err(format!(
                "process {pid} sets PRIORY_SESSION outside a pane of the daemon's tmux server"
            ))
        };
        assert_eq!(proc.session(40), outside(40));
        assert_eq!(proc.session(41), outside(41));
        assert_eq!(proc.session(42), outside(41));
        assert_eq!(proc.session(43), Ok(None));
        // With no tmux server running, no process is a pane.
        proc.process(20, 3, &["PRIORY_SESSION=a"], USER);
        assert_eq!(session_in(&proc.0, 20, 10, || None), outside(20));
    }

    #[test]
    fn a_peer_in_the_agents_slice_is_a_runs_even_with_no_variable() {
        let proc = daemon("slice");
        proc.process(30, 2, &["PATH=/bin"], &scope("run-1"));
        assert_eq!(
            proc.marker(30, 10).as_deref(),
            Some("it runs in priory-agents.slice")
        );
    }

    #[test]
    fn a_task_commands_processes_are_a_runs_by_marker_or_by_slice() {
        let proc = daemon("command");
        let shared = format!("{USER}/priory.service");
        // 30 and its child 31 are a run's by the marker, and 40 by the agents slice. 41 shares the
        // daemon's cgroup, which tells no run from a person.
        proc.process(30, 10, &["PRIORY_COMMAND=record"], &scope("run-c"))
            .process(31, 30, &[], &scope("run-c"))
            .process(40, 1, &[], &scope("run-c"))
            .process(41, 1, &[], &shared);
        assert_eq!(
            proc.marker(30, 10).as_deref(),
            Some("it sets PRIORY_COMMAND")
        );
        assert_eq!(
            proc.marker(31, 10).as_deref(),
            Some("a parent process sets PRIORY_COMMAND")
        );
        assert_eq!(
            proc.marker(40, 10).as_deref(),
            Some("it runs in priory-agents.slice")
        );
        assert_eq!(proc.marker(41, 10), None);
    }

    #[test]
    fn an_answers_command_in_a_worktree_is_refused_with_what_to_do() {
        let proc = daemon("answer");
        proc.process(30, 10, &["PRIORY_COMMAND=answer 7"], &scope("run-a"))
            .process(31, 30, &[], &scope("run-a"));
        let what = ", as an answer's command in a task's worktree does: to run it as the person, give the command a target that [asks.targets] names";
        assert_eq!(
            proc.marker(30, 10),
            Some(format!("it sets PRIORY_COMMAND{what}"))
        );
        assert_eq!(
            proc.marker(31, 10),
            Some(format!("a parent process sets PRIORY_COMMAND{what}"))
        );
    }

    #[test]
    fn a_persons_peer_is_no_runs_and_neither_is_what_the_daemon_shares() {
        let proc = Proc::new("shared");
        // The daemon runs inside a run, as a test does: its parent holds the variable, and it shares
        // the parent's scope.
        proc.process(5, 1, &["PRIORY_SESSION=outer"], &scope("outer"))
            .process(10, 5, &[], &scope("outer"))
            .process(40, 5, &["PATH=/bin"], &scope("outer"))
            .process(41, 40, &[], &scope("outer"));
        assert_eq!(proc.marker(40, 10), None);
        assert_eq!(proc.marker(41, 10), None);
        assert_eq!(proc.marker(10, 10), None);
    }

    #[test]
    fn a_preview_app_its_cleared_child_and_an_orphan_in_its_scope_are_no_persons() {
        let proc = daemon("preview");
        let app = scope("priory-preview-1");
        proc.process(30, 10, &["PRIORY_COMMAND=preview", "PATH=/bin"], &app)
            .process(31, 30, &[], &app)
            .process(32, 1, &[], &app);
        let refused = |pid| proc.marker(pid, 10);
        assert_eq!(refused(30).as_deref(), Some("it sets PRIORY_COMMAND"));
        assert_eq!(
            refused(31).as_deref(),
            Some("a parent process sets PRIORY_COMMAND")
        );
        assert_eq!(
            refused(32).as_deref(),
            Some("it runs in priory-agents.slice")
        );
    }

    #[test]
    fn the_walk_reads_past_a_parent_it_cannot_read() {
        let proc = daemon("undumpable");
        // A run's shell starts a non-dumpable process, whose child clears its environment.
        proc.process(60, 2, &["PRIORY_SESSION=abc"], USER)
            .unreadable(61, 60)
            .process(62, 61, &["PATH=/bin"], USER);
        // A person's shell over SSH, under two `sshd` processes no user reads.
        proc.unreadable(70, 1)
            .unreadable(71, 70)
            .process(72, 71, &["PATH=/bin"], USER);
        assert_eq!(
            proc.marker(62, 10).as_deref(),
            Some("a parent process sets PRIORY_SESSION")
        );
        assert_eq!(proc.marker(72, 10), None);
    }

    #[test]
    fn a_peer_the_daemon_cannot_read_is_refused() {
        let proc = daemon("gone");
        assert_eq!(
            proc.marker(99, 10).as_deref(),
            Some("the daemon cannot read process 99")
        );
    }

    #[test]
    fn a_peer_that_exits_while_the_daemon_reads_it_is_refused_as_hung_up() {
        let proc = daemon("exits");
        proc.process(20, 2, &["PATH=/bin"], USER);
        let peer = proc.0.join("20");
        // The cgroup read waits on a FIFO, the delay in which the peer exits as a zombie.
        fs::remove_file(peer.join("cgroup")).unwrap();
        let fifo =
            std::ffi::CString::new(peer.join("cgroup").into_os_string().into_encoded_bytes());
        // SAFETY: the path is a valid C string that outlives the call.
        assert_eq!(unsafe { libc::mkfifo(fifo.unwrap().as_ptr(), 0o600) }, 0);
        let exit = crate::clock::spawn(move || {
            let mut cgroup = fs::OpenOptions::new()
                .write(true)
                .open(peer.join("cgroup"))
                .unwrap();
            let fields = format!("Z 2 1 1{} 100", " 0".repeat(15));
            fs::write(peer.join("stat"), format!("20 (a) {fields}")).unwrap();
            std::io::Write::write_all(&mut cgroup, format!("0::{USER}\n").as_bytes()).unwrap();
        });
        let marker = proc.marker(20, 10);
        exit.join().unwrap();
        assert_eq!(
            marker.as_deref(),
            Some("process 20 exited while the daemon read it: it hung up")
        );
    }

    #[test]
    fn a_peer_whose_cgroup_is_gone_is_refused_and_a_zombie_is_unread() {
        let proc = daemon("no-cgroup");
        proc.process(20, 2, &["PATH=/bin"], USER)
            .process(21, 2, &["PATH=/bin"], USER);
        fs::remove_file(proc.0.join("20").join("cgroup")).unwrap();
        let fields = format!("Z 2 1 1{} 100", " 0".repeat(15));
        fs::write(proc.0.join("21").join("stat"), format!("21 (a) {fields}")).unwrap();
        assert_eq!(
            proc.marker(20, 10).as_deref(),
            Some("the daemon cannot read the cgroup of process 20")
        );
        assert_eq!(
            proc.marker(21, 10).as_deref(),
            Some("the daemon cannot read process 21")
        );
    }

    #[test]
    fn a_persons_live_process_passes() {
        let mut child = std::process::Command::new("sleep")
            .arg("30")
            .env_remove("PRIORY_SESSION")
            .spawn()
            .unwrap();
        let marker = refusal(Peer::Process(child.id()));
        child.kill().unwrap();
        child.wait().unwrap();
        assert_eq!(marker, None);
    }

    #[test]
    fn a_loop_in_the_parents_ends() {
        let proc = Proc::new("loop");
        proc.process(10, 11, &[], USER).process(11, 10, &[], USER);
        proc.process(50, 51, &[], USER).process(51, 50, &[], USER);
        assert_eq!(proc.marker(50, 10), None);
    }

    #[test]
    fn spooled_lines_are_refused() {
        assert_eq!(
            refusal(Peer::Spool).as_deref(),
            Some("it was replayed from a run's spool")
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_peer_of_a_socket_pair_is_this_process() {
        let (one, _other) = UnixStream::pair().unwrap();
        assert_eq!(of(&one), Peer::Process(std::process::id()));
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn a_dead_server_is_asked_for_again_and_no_server_is_never_kept() {
        use std::cell::Cell;
        use std::process::Command;
        use std::rc::Rc;
        let mut first = Command::new("sleep").arg("30").spawn().unwrap();
        let mut second = Command::new("sleep").arg("30").spawn().unwrap();
        let (first_pid, second_pid) = (first.id(), second.id());
        let asked = Rc::new(Cell::new(0));
        let answer = Rc::new(Cell::new(Some(first_pid)));
        let lookup = {
            let (asked, answer) = (asked.clone(), answer.clone());
            move || {
                asked.set(asked.get() + 1);
                answer.get()
            }
        };
        let proc = tmux("restart", &[]);
        proc.process(20, 3, &["PRIORY_SESSION=a"], USER);

        with_lookup(lookup, || {
            assert_eq!((server(), server()), (Some(first_pid), Some(first_pid)));
            assert_eq!(asked.get(), 1, "one tick asks tmux once");
            first.kill().unwrap();
            first.wait().unwrap();
            answer.set(Some(second_pid));
            assert_eq!(
                server(),
                Some(second_pid),
                "a dead server is asked for again"
            );
            assert_eq!(asked.get(), 2);
            new_tick();
            answer.set(None);
            assert_eq!(
                session_in(&proc.0, 20, 10, server),
                Err(
                    "process 20 sets PRIORY_SESSION outside a pane of the daemon's tmux server"
                        .to_owned()
                )
            );
            assert_eq!(server(), None);
            assert_eq!(asked.get(), 4, "no server is never kept");
        });
        second.kill().unwrap();
        second.wait().unwrap();
    }

    #[test]
    fn a_tcp_client_is_found_by_its_socket_in_the_table_and_a_stranger_is_none() {
        let proc = daemon("tcp");
        proc.process(20, 2, &["PRIORY_SESSION=abc"], USER);
        let net = proc.0.join("net");
        fs::create_dir_all(&net).unwrap();
        let header = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n";
        // 127.0.0.1:45000 to 127.0.0.1:7391, as the host's byte order writes it.
        let ip = format!("{:08X}", u32::from_ne_bytes([127, 0, 0, 1]));
        let line = format!(
            "   0: {ip}:AFC8 {ip}:1CDF 01 00000000:00000000 00:00000000 00000000  1000        0 4242 1\n"
        );
        fs::write(net.join("tcp"), format!("{header}{line}")).unwrap();
        fs::create_dir_all(proc.0.join("20/fd")).unwrap();
        std::os::unix::fs::symlink("socket:[4242]", proc.0.join("20/fd/3")).unwrap();
        let client: SocketAddr = "127.0.0.1:45000".parse().unwrap();
        let server: SocketAddr = "127.0.0.1:7391".parse().unwrap();

        assert_eq!(tcp_process(&proc.0, client, server), Some(20));
        assert_eq!(
            tcp_process(&proc.0, server, client),
            None,
            "the server's own end"
        );
        let phone: SocketAddr = "100.64.0.9:45000".parse().unwrap();
        assert_eq!(tcp_process(&proc.0, phone, server), None);
        let mapped: SocketAddr = "[::ffff:127.0.0.1]:45000".parse().unwrap();
        assert_eq!(tcp_process(&proc.0, mapped, server), Some(20));
        assert_eq!(
            proc.marker(20, 10).as_deref(),
            Some("it sets PRIORY_SESSION")
        );
    }

    #[test]
    fn a_local_client_that_hung_up_or_hides_its_holder_is_refused_and_another_users_is_not() {
        let proc = daemon("tcp-gone");
        proc.process(30, 2, &["HOME=/home/a"], USER);
        let net = proc.0.join("net");
        fs::create_dir_all(&net).unwrap();
        let ip = format!("{:08X}", u32::from_ne_bytes([127, 0, 0, 1]));
        // Clients on ports 45000 to 45003 of the daemon on 7391: 45000 hung up and its row
        // lingers with inode 0, 45001 is the daemon user's with no holder, 45002 root's with no
        // holder, and 45003 is held by the person's process 30. 45004 has no row at all.
        let row = |port: u16, uid: u32, inode: u64| {
            format!(
                "   0: {ip}:{port:04X} {ip}:1CDF 01 00000000:00000000 00:00000000 00000000 {uid:>5}        0 {inode} 1\n"
            )
        };
        let header = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n";
        let rows = [
            row(45000, 1000, 0),
            row(45001, 1000, 5001),
            row(45002, 0, 5002),
            row(45003, 1000, 5003),
        ];
        fs::write(net.join("tcp"), format!("{header}{}", rows.concat())).unwrap();
        fs::create_dir_all(proc.0.join("30/fd")).unwrap();
        std::os::unix::fs::symlink("socket:[5003]", proc.0.join("30/fd/3")).unwrap();
        let server: SocketAddr = "127.0.0.1:7391".parse().unwrap();
        let own = Own { pid: 10, uid: 1000 };
        let slices = [DAEMON_SLICE.to_owned()];
        let refused = |port: u16, local: bool| {
            let client = SocketAddr::new(server.ip(), port);
            refusal_in(&proc.0, client, server, own, local, &slices)
        };

        let unknown = |refused: Option<Refused>, words: &str| matches!(refused, Some(Refused::Unknown(why)) if why.contains(words));
        assert!(unknown(refused(45000, true), "hung up"));
        assert!(unknown(refused(45004, true), "hung up"));
        assert!(unknown(refused(45001, true), "cannot find"));
        assert_eq!(refused(45002, true), None, "a proxy that runs as root");
        assert_eq!(refused(45003, true), None, "the person's own process");
        assert_eq!(
            refused(45004, false),
            None,
            "another machine, such as a phone"
        );
        let scoped: SocketAddr = "[fe80::1%7]:45000".parse().unwrap();
        assert_eq!(
            probe(scoped).to_string(),
            "[fe80::1%7]:0",
            "the scope stays"
        );
        assert!(local("127.0.0.1:1".parse().unwrap()));
        assert!(local("[::ffff:127.0.0.1]:1".parse().unwrap()));
        assert!(
            !local("192.0.2.9:1".parse().unwrap()),
            "a documentation address"
        );
    }

    #[test]
    fn a_real_loopback_connection_is_held_by_this_process() {
        if !cfg!(target_os = "linux") {
            return;
        }
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let server = listener.local_addr().unwrap();
        let stream = std::net::TcpStream::connect(server).unwrap();
        let client = stream.local_addr().unwrap();
        assert_eq!(
            tcp_process(Path::new("/proc"), client, server),
            Some(std::process::id())
        );
    }

    proptest::proptest! {
        #[test]
        fn any_table_line_is_read_or_skipped_without_a_panic(line in "\\PC{0,160}") {
            let any: SocketAddr = "127.0.0.1:1".parse().unwrap();
            let _ = socket_of(&line, any, any);
        }
    }
}
