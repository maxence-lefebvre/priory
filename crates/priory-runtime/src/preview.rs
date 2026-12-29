//! A person's preview of a task's app: the app's process group, which ends when the daemon does,
//! and the proxy that serves it behind a secret on the factory's preview address
//! (docs/daemon/previews.md).

use crate::script::{self, Env};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, ChildStdin, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// The path that trades the secret for the cookie.
pub const ENTER: &str = "/_priory/";
/// The cookie that carries the secret.
const COOKIE: &str = "priory_preview";
/// The largest request head the proxy reads.
const HEAD: usize = 16 * 1024;
const HEADERS: usize = 64;
/// How long a client may take to send its whole request head.
const READ: Duration = Duration::from_secs(10);
/// How long a client may take to send each part of a request body.
const BODY: Duration = Duration::from_secs(30);
/// The connections served at once; one past it is closed unanswered.
const CONNECTIONS: usize = 64;
/// The most of the app's output its log keeps.
const LOG: u64 = 1024 * 1024;
/// The end of the app's output kept for the reason it stopped.
const TAIL: usize = 2048;

/// The digest of a secret, which is all the daemon keeps of it.
pub fn digest(secret: &str) -> [u8; 32] {
    Sha256::digest(secret.as_bytes()).into()
}

/// A new secret: 64 hexadecimal digits from two random UUIDs.
pub fn secret() -> String {
    format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    )
}

/// A free port on loopback for the app, read by binding port 0.
pub fn free_port() -> io::Result<u16> {
    Ok(TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?
        .local_addr()?
        .port())
}

/// The app's process group, in a scope of its own when `start` gets one. Its leader is a shell
/// that reads the daemon's end of a pipe: when the daemon ends, even by a crash, the read ends and
/// the shell kills its whole group.
pub struct App {
    child: Child,
    _feed: ChildStdin,
    tail: Arc<Mutex<Vec<u8>>>,
    reader: JoinHandle<()>,
}

/// What `systemd-run --user` reads to reach the user manager.
const BUS: [&str; 2] = ["XDG_RUNTIME_DIR", "DBUS_SESSION_BUS_ADDRESS"];

/// The shell that leads the group: it runs the program, and kills the group when the program ends
/// or when its standard input closes.
const GUARD: &str = "( \"$0\" </dev/null; kill -KILL 0 ) & read -r _; kill -KILL 0";

impl App {
    /// Starts `program` in `dir` with `env`, through the command `scope` names, such as
    /// `systemd-run --scope`. Its output goes to `log`, up to 1 MB.
    pub fn start(
        scope: &[String],
        program: &Path,
        dir: &Path,
        env: &Env,
        log: &Path,
    ) -> Result<App, String> {
        let at = |error: io::Error| format!("{}: {error}", log.display());
        let mut file = File::create(log).map_err(at)?;
        let (mut reader, writer) = io::pipe().map_err(at)?;
        let err = writer.try_clone().map_err(at)?;
        let mut command = match scope.split_first() {
            Some((first, rest)) => {
                let mut command = env.command(first);
                command.args(rest);
                // systemd-run needs the bus the cleared environment drops, and the app loses it
                // again.
                let lent: Vec<(&str, std::ffi::OsString)> = BUS
                    .into_iter()
                    .filter_map(|name| Some((name, std::env::var_os(name)?)))
                    .collect();
                if !lent.is_empty() {
                    command.arg("env");
                }
                for (name, value) in lent {
                    command.env(name, value).args(["-u", name]);
                }
                command.arg("sh");
                command
            }
            None => env.command("sh"),
        };
        command.arg("-c").arg(GUARD).arg(program);
        let mut child = command
            .current_dir(dir)
            .stdin(Stdio::piped())
            .stdout(writer)
            .stderr(err)
            .process_group(0)
            .spawn()
            .map_err(|error| format!("{}: {error}", program.display()))?;
        drop(command);
        let feed = child.stdin.take().expect("stdin is piped");
        let tail = Arc::new(Mutex::new(Vec::new()));
        let kept = Arc::clone(&tail);
        let reader = std::thread::spawn(move || {
            let mut written = 0;
            let mut buffer = [0; 8192];
            while let Ok(read) = reader.read(&mut buffer) {
                if read == 0 {
                    break;
                }
                let part = &buffer[..read];
                if written < LOG {
                    let room = (LOG - written).min(read as u64) as usize;
                    let _ = file.write_all(&part[..room]);
                    written += room as u64;
                }
                let mut tail = kept.lock().expect("a tail");
                tail.extend_from_slice(part);
                let over = tail.len().saturating_sub(TAIL);
                tail.drain(..over);
            }
        });
        Ok(App {
            child,
            _feed: feed,
            tail,
            reader,
        })
    }

    /// The leader's process id, which is also the group's.
    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    /// Whether the group ended, as it does when the program ends.
    pub fn ended(&mut self) -> bool {
        !matches!(self.child.try_wait(), Ok(None))
    }

    /// The last line the app printed, if any, once its output ended or `wait` passed.
    pub fn last_line(&self, wait: Duration) -> Option<String> {
        let deadline = Instant::now() + wait;
        while !self.reader.is_finished() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        let tail = self.tail.lock().expect("a tail");
        let text = String::from_utf8_lossy(&tail);
        text.lines()
            .map(str::trim)
            .rfind(|line| !line.is_empty())
            .map(str::to_owned)
    }

    /// Kills the group, and reaps its leader.
    pub fn stop(&mut self) {
        script::kill(self.child.id());
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// What a request head gets.
#[derive(Debug, PartialEq)]
pub enum Decision {
    /// The secret is right: set the cookie and go to `/`.
    Enter(String),
    /// The cookie is right: send the request to the app.
    Forward(Forward),
    /// Refused with this status and reason.
    Refuse(u16, &'static str),
}

/// A request the app gets.
#[derive(Debug, PartialEq)]
pub struct Forward {
    /// Its head, the cookie taken out. Unless it upgrades, it asks the app to close after it.
    pub head: Vec<u8>,
    /// Whether it upgrades the connection, as a WebSocket does: then both ends pass through.
    pub upgrade: bool,
    /// The bytes of its body.
    pub body: usize,
}

/// What the head at the start of `bytes` gets under `key`, the secret's digest, and where it ends.
/// None while the head is not complete.
pub fn decide(bytes: &[u8], key: &[u8; 32]) -> Option<(Decision, usize)> {
    let mut headers = [httparse::EMPTY_HEADER; HEADERS];
    let mut request = httparse::Request::new(&mut headers);
    let end = match request.parse(bytes) {
        Ok(httparse::Status::Complete(end)) => end,
        Ok(httparse::Status::Partial) if bytes.len() < HEAD => return None,
        Ok(httparse::Status::Partial) | Err(httparse::Error::TooManyHeaders) => {
            return Some((
                Decision::Refuse(431, "the request head is too large"),
                bytes.len(),
            ));
        }
        Err(_) => {
            return Some((
                Decision::Refuse(400, "the request head does not parse"),
                bytes.len(),
            ));
        }
    };
    let refuse = |status, why| Some((Decision::Refuse(status, why), end));
    let (Some(method), Some(path), Some(version)) = (request.method, request.path, request.version)
    else {
        return refuse(400, "the request head does not parse");
    };
    if method.eq_ignore_ascii_case("CONNECT") || !path.starts_with('/') {
        return refuse(400, "the preview serves only paths of its own app");
    }
    if let Some(secret) = path.strip_prefix(ENTER) {
        return match digest(secret) == *key {
            true => Some((Decision::Enter(secret.to_owned()), end)),
            false => refuse(403, "this preview's address has changed"),
        };
    }
    let named = |name: &'static str| {
        request
            .headers
            .iter()
            .filter(move |header| header.name.eq_ignore_ascii_case(name))
            .map(|header| String::from_utf8_lossy(header.value).to_ascii_lowercase())
            .collect::<Vec<_>>()
    };
    let upgrade = !named("upgrade").is_empty()
        && named("connection")
            .iter()
            .any(|value| value.split(',').any(|token| token.trim() == "upgrade"));
    let lengths = named("content-length");
    let body = match &lengths[..] {
        [] => 0,
        [length] => match length.trim().parse() {
            Ok(length) => length,
            Err(_) => return refuse(400, "the request's Content-Length does not parse"),
        },
        _ => return refuse(400, "the request has two Content-Length headers"),
    };
    if !named("transfer-encoding").is_empty() {
        return refuse(
            411,
            "the preview takes a request body only with a Content-Length",
        );
    }
    let mut entered = false;
    let mut head = format!("{method} {path} HTTP/1.{version}\r\n").into_bytes();
    for header in request.headers.iter() {
        let name = header.name;
        if !upgrade
            && ["connection", "keep-alive", "proxy-connection"]
                .iter()
                .any(|hop| name.eq_ignore_ascii_case(hop))
        {
            continue;
        }
        let value = match name.eq_ignore_ascii_case("cookie") {
            true => {
                let (kept, ours) = cookies(header.value, key);
                entered |= ours;
                if kept.is_empty() {
                    continue;
                }
                kept
            }
            false => header.value.to_vec(),
        };
        head.extend_from_slice(format!("{name}: ").as_bytes());
        head.extend_from_slice(&value);
        head.extend_from_slice(b"\r\n");
    }
    if !upgrade {
        head.extend_from_slice(b"Connection: close\r\n");
    }
    head.extend_from_slice(b"\r\n");
    match entered {
        true => Some((
            Decision::Forward(Forward {
                head,
                upgrade,
                body,
            }),
            end,
        )),
        false => refuse(
            403,
            "open the address that `priory preview TASK` printed to sign in",
        ),
    }
}

/// A `Cookie` header's value without the preview's cookie, and whether it held the right one.
fn cookies(value: &[u8], key: &[u8; 32]) -> (Vec<u8>, bool) {
    let mut ours = false;
    let mut kept: Vec<&[u8]> = Vec::new();
    for pair in value.split(|byte| *byte == b';') {
        let pair = pair.trim_ascii();
        match pair
            .strip_prefix(COOKIE.as_bytes())
            .and_then(|rest| rest.strip_prefix(b"="))
        {
            Some(secret) => ours |= std::str::from_utf8(secret).is_ok_and(|s| digest(s) == *key),
            None if !pair.is_empty() => kept.push(pair),
            None => {}
        }
    }
    (kept.join(&b"; "[..]), ours)
}

/// What the proxy's threads share.
struct Shared {
    stop: AtomicBool,
    last: Mutex<Instant>,
    key: Mutex<[u8; 32]>,
    /// The client end of each connection being served, by its number.
    live: Mutex<HashMap<u64, TcpStream>>,
    next: AtomicU64,
    count: AtomicUsize,
}

impl Shared {
    fn touch(&self) {
        *self.last.lock().expect("a time") = Instant::now();
    }
}

/// A connection's place among `CONNECTIONS`, and in `live`, given back when its thread ends.
struct Slot {
    shared: Arc<Shared>,
    number: u64,
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.shared
            .live
            .lock()
            .expect("the live connections")
            .remove(&self.number);
        self.shared.count.fetch_sub(1, Ordering::SeqCst);
    }
}

/// The proxy: it accepts on its own thread and forwards each signed-in request to the app.
pub struct Proxy {
    shared: Arc<Shared>,
    address: SocketAddr,
    thread: Option<JoinHandle<()>>,
}

impl Proxy {
    /// Serves `listener`, forwarding to the app on loopback port `app`, under the digest `key`.
    pub fn serve(listener: TcpListener, app: u16, key: [u8; 32]) -> io::Result<Proxy> {
        listener.set_nonblocking(true)?;
        let address = listener.local_addr()?;
        let shared = Arc::new(Shared {
            stop: AtomicBool::new(false),
            last: Mutex::new(Instant::now()),
            key: Mutex::new(key),
            live: Mutex::new(HashMap::new()),
            next: AtomicU64::new(0),
            count: AtomicUsize::new(0),
        });
        let accepting = Arc::clone(&shared);
        let thread = std::thread::spawn(move || {
            let shared = accepting;
            while !shared.stop.load(Ordering::Relaxed) {
                let Ok((stream, _)) = listener.accept() else {
                    std::thread::sleep(Duration::from_millis(50));
                    continue;
                };
                if shared.count.fetch_add(1, Ordering::SeqCst) >= CONNECTIONS {
                    shared.count.fetch_sub(1, Ordering::SeqCst);
                    continue;
                }
                let number = shared.next.fetch_add(1, Ordering::SeqCst);
                if let Ok(clone) = stream.try_clone() {
                    shared
                        .live
                        .lock()
                        .expect("the live connections")
                        .insert(number, clone);
                }
                let slot = Slot {
                    shared: Arc::clone(&shared),
                    number,
                };
                std::thread::spawn(move || {
                    let _ = connection(stream, app, &slot.shared);
                    drop(slot);
                });
            }
        });
        Ok(Proxy {
            shared,
            address,
            thread: Some(thread),
        })
    }

    /// Where it listens.
    pub fn address(&self) -> SocketAddr {
        self.address
    }

    /// When bytes last passed for a signed-in client.
    pub fn last(&self) -> Instant {
        *self.shared.last.lock().expect("a time")
    }

    /// Takes a new secret's digest: the old secret and its cookie stop working, and each
    /// connection being served is closed.
    pub fn rekey(&self, key: [u8; 32]) {
        *self.shared.key.lock().expect("a key") = key;
        for stream in self
            .shared
            .live
            .lock()
            .expect("the live connections")
            .values()
        {
            let _ = stream.shutdown(Shutdown::Both);
        }
    }
}

impl Drop for Proxy {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        for stream in self
            .shared
            .live
            .lock()
            .expect("the live connections")
            .values()
        {
            let _ = stream.shutdown(Shutdown::Both);
        }
    }
}

fn connection(mut client: TcpStream, app: u16, shared: &Shared) -> io::Result<()> {
    client.set_nonblocking(false)?;
    let deadline = Instant::now() + READ;
    let mut bytes = Vec::new();
    let mut buffer = [0; 4096];
    let key = *shared.key.lock().expect("a key");
    let (decision, end) = loop {
        if let Some(decided) = decide(&bytes, &key) {
            break decided;
        }
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return refuse(&mut client, 408, "the request head took too long");
        }
        client.set_read_timeout(Some(left))?;
        match client.read(&mut buffer) {
            Ok(0) => return Ok(()),
            Ok(read) => bytes.extend_from_slice(&buffer[..read]),
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) =>
            {
                return refuse(&mut client, 408, "the request head took too long");
            }
            Err(error) => return Err(error),
        }
    };
    let forward = match decision {
        Decision::Refuse(status, why) => return refuse(&mut client, status, why),
        Decision::Enter(secret) => {
            shared.touch();
            let reply = format!(
                "HTTP/1.1 303 See Other\r\nLocation: /\r\nSet-Cookie: {COOKIE}={secret}; HttpOnly; SameSite=Strict; Path=/\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            );
            return client.write_all(reply.as_bytes());
        }
        Decision::Forward(forward) => forward,
    };
    shared.touch();
    let Ok(mut upstream) = TcpStream::connect((Ipv4Addr::LOCALHOST, app)) else {
        return refuse(&mut client, 502, "the app does not answer yet");
    };
    upstream.write_all(&forward.head)?;
    let rest = &bytes[end..];
    if forward.upgrade {
        upstream.write_all(rest)?;
        client.set_read_timeout(None)?;
        let (mut from_client, mut to_upstream) = (client.try_clone()?, upstream.try_clone()?);
        std::thread::scope(|threads| {
            threads.spawn(|| {
                pump(&mut from_client, &mut to_upstream, Some(shared));
                let _ = to_upstream.shutdown(Shutdown::Write);
            });
            pump(&mut upstream, &mut client, None);
            let _ = client.shutdown(Shutdown::Both);
        });
        return Ok(());
    }
    // One request a connection: the body its head declares, and never a second request. An app
    // that answers before it read the whole body still gets its answer to the client: the rest of
    // the body is read and dropped, so the client is not reset.
    let mut owed = forward.body;
    let first = rest.len().min(owed);
    let mut open = upstream.write_all(&rest[..first]).is_ok();
    owed -= first;
    client.set_read_timeout(Some(BODY))?;
    while owed > 0 {
        let read = client.read(&mut buffer[..owed.min(4096)])?;
        if read == 0 {
            return Ok(());
        }
        open = open && upstream.write_all(&buffer[..read]).is_ok();
        owed -= read;
        shared.touch();
    }
    // The client sends nothing more, so a read that ends means it went away, such as a closed tab
    // under an event stream: then the app's side closes too, and the connection's slot frees.
    client.set_read_timeout(None)?;
    let (mut watched, to_app) = (client.try_clone()?, upstream.try_clone()?);
    std::thread::scope(|threads| {
        threads.spawn(move || {
            let mut ignored = [0; 1024];
            while matches!(watched.read(&mut ignored), Ok(read) if read > 0) {}
            let _ = to_app.shutdown(Shutdown::Both);
        });
        pump(&mut upstream, &mut client, None);
        let _ = client.shutdown(Shutdown::Both);
    });
    Ok(())
}

/// Copies `from` to `to` until either ends. A client's bytes, which `shared` marks, move the idle
/// timer; the app's alone never do, so a page that only receives pings still goes idle.
fn pump(from: &mut TcpStream, to: &mut TcpStream, shared: Option<&Shared>) {
    let mut buffer = [0; 16 * 1024];
    while let Ok(read) = from.read(&mut buffer) {
        if read == 0 || to.write_all(&buffer[..read]).is_err() {
            break;
        }
        if let Some(shared) = shared {
            shared.touch();
        }
    }
}

fn refuse(client: &mut TcpStream, status: u16, why: &str) -> io::Result<()> {
    let reason = match status {
        400 => "Bad Request",
        403 => "Forbidden",
        408 => "Request Timeout",
        411 => "Length Required",
        431 => "Request Header Fields Too Large",
        _ => "Bad Gateway",
    };
    let body = format!("{why}\n");
    let reply = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    client.write_all(reply.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    const SECRET: &str = "a-secret";

    fn decided(head: &str) -> Decision {
        decide(head.as_bytes(), &digest(SECRET))
            .expect("a whole head")
            .0
    }

    #[test]
    fn the_secret_enters_and_the_cookie_forwards_without_itself() {
        assert_eq!(
            decided("GET /_priory/a-secret HTTP/1.1\r\nHost: x\r\n\r\n"),
            Decision::Enter(SECRET.to_owned())
        );
        assert_eq!(
            decided(
                "GET /app?q=1 HTTP/1.1\r\nHost: x\r\nCookie: theme=dark; priory_preview=a-secret\r\n\r\n"
            ),
            Decision::Forward(Forward {
                head: b"GET /app?q=1 HTTP/1.1\r\nHost: x\r\nCookie: theme=dark\r\nConnection: close\r\n\r\n".to_vec(),
                upgrade: false,
                body: 0,
            })
        );
    }

    #[test]
    fn a_wrong_secret_no_cookie_and_another_target_are_refused() {
        for head in [
            "GET /_priory/wrong HTTP/1.1\r\nHost: x\r\n\r\n",
            "GET / HTTP/1.1\r\nHost: x\r\n\r\n",
            "GET / HTTP/1.1\r\nHost: x\r\nCookie: priory_preview=wrong\r\n\r\n",
            "GET http://127.0.0.1:7340/api/tasks HTTP/1.1\r\nCookie: priory_preview=a-secret\r\n\r\n",
            "CONNECT 127.0.0.1:22 HTTP/1.1\r\nCookie: priory_preview=a-secret\r\n\r\n",
        ] {
            assert!(matches!(decided(head), Decision::Refuse(..)), "{head}");
        }
    }

    #[test]
    fn a_kept_alive_request_closes_and_an_upgrade_passes_through() {
        let kept = decided(
            "POST /save HTTP/1.1\r\nHost: x\r\nConnection: keep-alive\r\nKeep-Alive: timeout=5\r\nContent-Length: 4\r\nCookie: priory_preview=a-secret\r\n\r\n",
        );
        assert_eq!(
            kept,
            Decision::Forward(Forward {
                head: b"POST /save HTTP/1.1\r\nHost: x\r\nContent-Length: 4\r\nConnection: close\r\n\r\n".to_vec(),
                upgrade: false,
                body: 4,
            })
        );
        let Decision::Forward(socket) = decided(
            "GET /hmr HTTP/1.1\r\nHost: x\r\nConnection: Upgrade\r\nUpgrade: websocket\r\nCookie: priory_preview=a-secret\r\n\r\n",
        ) else {
            panic!("an upgrade is forwarded");
        };
        assert!(socket.upgrade);
        assert!(
            socket
                .head
                .ends_with(b"Connection: Upgrade\r\nUpgrade: websocket\r\n\r\n")
        );
        assert!(matches!(
            decided(
                "POST / HTTP/1.1\r\nTransfer-Encoding: chunked\r\nCookie: priory_preview=a-secret\r\n\r\n"
            ),
            Decision::Refuse(411, _)
        ));
    }

    /// An app on loopback that records each request head it reads, answers each with `ok`, and
    /// echoes what follows an upgrade.
    fn app() -> (u16, Arc<Mutex<Vec<String>>>) {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let heads = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&heads);
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let seen = Arc::clone(&seen);
                std::thread::spawn(move || {
                    let mut bytes = Vec::new();
                    let mut buffer = [0; 4096];
                    while !bytes.windows(4).any(|window| window == b"\r\n\r\n") {
                        match stream.read(&mut buffer) {
                            Ok(0) | Err(_) => return,
                            Ok(read) => bytes.extend_from_slice(&buffer[..read]),
                        }
                    }
                    let text = String::from_utf8_lossy(&bytes).into_owned();
                    seen.lock().unwrap().push(text.clone());
                    if text.starts_with("GET /events ") {
                        // An event stream: a ping every 20 ms until the proxy closes this side.
                        let _ = stream.write_all(
                            b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n",
                        );
                        while stream.write_all(b"data: ping\n\n").is_ok() {
                            std::thread::sleep(Duration::from_millis(20));
                        }
                        seen.lock().unwrap().push("closed".to_owned());
                        return;
                    }
                    if text.starts_with("POST /early ") {
                        // Answers before it reads the body, and closes.
                        let _ = stream
                            .write_all(b"HTTP/1.1 413 Too Large\r\nContent-Length: 4\r\n\r\nnope");
                        return;
                    }
                    if text.contains("Upgrade: websocket") {
                        let _ = stream.write_all(b"HTTP/1.1 101 Switching Protocols\r\n\r\n");
                        while let Ok(read) = stream.read(&mut buffer) {
                            if read == 0 || stream.write_all(&buffer[..read]).is_err() {
                                return;
                            }
                        }
                        return;
                    }
                    // Kept alive, as an app that ignores `Connection: close` would be, for a while.
                    let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok");
                    stream
                        .set_read_timeout(Some(Duration::from_millis(500)))
                        .unwrap();
                    while let Ok(read) = stream.read(&mut buffer) {
                        if read == 0 {
                            return;
                        }
                        seen.lock()
                            .unwrap()
                            .push(String::from_utf8_lossy(&buffer[..read]).into_owned());
                    }
                });
            }
        });
        (port, heads)
    }

    fn proxy(app: u16) -> Proxy {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        Proxy::serve(listener, app, digest(SECRET)).unwrap()
    }

    fn reply(stream: &mut TcpStream) -> String {
        let mut reply = Vec::new();
        let _ = stream.read_to_end(&mut reply);
        String::from_utf8_lossy(&reply).into_owned()
    }

    #[test]
    fn a_second_request_on_a_connection_never_reaches_the_app() {
        let (port, heads) = app();
        let proxy = proxy(port);
        let mut client = TcpStream::connect(proxy.address()).unwrap();
        let cookie = format!("Cookie: {COOKIE}={SECRET}\r\n");
        write!(
            client,
            "GET /one HTTP/1.1\r\nHost: x\r\n{cookie}\r\nGET /two HTTP/1.1\r\nHost: x\r\n{cookie}\r\n"
        )
        .unwrap();

        let answered = reply(&mut client);

        assert!(answered.ends_with("ok"), "{answered}");
        let heads = heads.lock().unwrap().clone();
        assert_eq!(heads.len(), 1, "{heads:?}");
        assert!(heads[0].starts_with("GET /one HTTP/1.1\r\n"), "{heads:?}");
        assert!(heads[0].contains("Connection: close"), "{heads:?}");
        assert!(!heads[0].contains(SECRET), "{heads:?}");
    }

    #[test]
    fn an_upgraded_connection_moves_the_idle_timer_and_closes_on_a_rekey() {
        let (port, _) = app();
        let proxy = proxy(port);
        let mut client = TcpStream::connect(proxy.address()).unwrap();
        write!(
            client,
            "GET /hmr HTTP/1.1\r\nHost: x\r\nConnection: Upgrade\r\nUpgrade: websocket\r\nCookie: {COOKIE}={SECRET}\r\n\r\n"
        )
        .unwrap();
        let mut buffer = [0; 64];
        let read = client.read(&mut buffer).unwrap();
        assert!(buffer[..read].starts_with(b"HTTP/1.1 101"));
        let before = proxy.last();
        std::thread::sleep(Duration::from_millis(20));

        client.write_all(b"ping").unwrap();
        let read = client.read(&mut buffer).unwrap();
        assert_eq!(&buffer[..read], b"ping");
        assert!(proxy.last() > before);

        proxy.rekey(digest("another"));
        client
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        assert_eq!(
            client.read(&mut buffer).unwrap_or(0),
            0,
            "the connection stays open"
        );
    }

    #[test]
    fn silent_connections_get_no_more_than_their_share_and_a_deadline_on_their_head() {
        let (port, heads) = app();
        let proxy = proxy(port);
        let started = Instant::now();
        let mut silent: Vec<TcpStream> = (0..CONNECTIONS)
            .map(|_| TcpStream::connect(proxy.address()).unwrap())
            .collect();
        for stream in &mut silent {
            stream.write_all(b"GET / HTTP/1.1\r\n").unwrap();
        }
        std::thread::sleep(Duration::from_millis(300));

        let mut past = TcpStream::connect(proxy.address()).unwrap();
        past.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        assert_eq!(
            reply(&mut past),
            "",
            "a connection past the cap is answered"
        );
        for stream in &mut silent {
            let answered = reply(stream);
            assert!(answered.starts_with("HTTP/1.1 408"), "{answered}");
        }
        assert!(started.elapsed() >= READ);
        assert!(heads.lock().unwrap().is_empty());
    }

    #[test]
    fn a_closed_event_stream_frees_its_slot_and_pings_alone_never_move_the_idle_timer() {
        let (port, heads) = app();
        let proxy = proxy(port);
        let mut client = TcpStream::connect(proxy.address()).unwrap();
        write!(
            client,
            "GET /events HTTP/1.1\r\nHost: x\r\nCookie: {COOKIE}={SECRET}\r\n\r\n"
        )
        .unwrap();
        let mut buffer = [0; 256];
        assert!(client.read(&mut buffer).unwrap() > 0);
        let asked = proxy.last();
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(proxy.last(), asked, "the app's pings moved the idle timer");
        assert_eq!(proxy.shared.count.load(Ordering::SeqCst), 1);

        drop(client);

        let deadline = Instant::now() + Duration::from_secs(10);
        while !heads.lock().unwrap().iter().any(|head| head == "closed")
            || proxy.shared.count.load(Ordering::SeqCst) > 0
        {
            assert!(Instant::now() < deadline, "the stream outlived its tab");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn an_app_that_answers_before_the_body_ends_still_reaches_the_client() {
        let (port, _) = app();
        let proxy = proxy(port);
        let mut client = TcpStream::connect(proxy.address()).unwrap();
        let body = vec![b'a'; 256 * 1024];
        write!(
            client,
            "POST /early HTTP/1.1\r\nHost: x\r\nContent-Length: {}\r\nCookie: {COOKIE}={SECRET}\r\n\r\n",
            body.len()
        )
        .unwrap();
        let mut sending = client.try_clone().unwrap();
        let sent = std::thread::spawn(move || sending.write_all(&body));

        let answered = reply(&mut client);

        assert!(answered.starts_with("HTTP/1.1 413"), "{answered:?}");
        assert!(answered.ends_with("nope"), "{answered:?}");
        sent.join().unwrap().unwrap();
    }

    #[test]
    fn the_log_keeps_the_first_megabyte_and_the_reason_gets_the_last_line() {
        let dir = std::env::temp_dir().join(format!("priory-preview-log-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let program = dir.join("app");
        std::fs::write(
            &program,
            "#!/bin/sh\nhead -c 3000000 /dev/zero | tr '\\0' a\necho\necho the last line\n",
        )
        .unwrap();
        std::fs::set_permissions(
            &program,
            std::os::unix::fs::PermissionsExt::from_mode(0o755),
        )
        .unwrap();
        let log = dir.join("app.log");

        let mut app = App::start(
            &[],
            &program,
            &dir,
            &Env::cleared().set("PATH", std::env::var_os("PATH").unwrap()),
            &log,
        )
        .unwrap();

        let deadline = Instant::now() + Duration::from_secs(30);
        while !app.ended() {
            assert!(Instant::now() < deadline, "the app never ended");
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(
            app.last_line(Duration::from_secs(10)).as_deref(),
            Some("the last line")
        );
        app.stop();
        assert_eq!(std::fs::metadata(&log).unwrap().len(), LOG);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn no_tool_of_a_run_names_a_preview() {
        let tools = crate::mcp::tools().to_string().to_lowercase();
        assert!(!tools.contains("preview"), "{tools}");
    }

    proptest! {
        #[test]
        fn any_head_is_decided_or_waited_for_without_a_panic(bytes in proptest::collection::vec(any::<u8>(), 0..2048)) {
            let _ = decide(&bytes, &digest(SECRET));
        }

        #[test]
        fn a_mutated_head_is_decided_without_a_panic(at in 0usize..200, byte in any::<u8>(), cut in 0usize..200) {
            let mut bytes = b"GET /app HTTP/1.1\r\nHost: x\r\nCookie: a=b; priory_preview=a-secret\r\n\r\nbody".to_vec();
            let at = at % bytes.len();
            bytes[at] = byte;
            bytes.truncate(cut.max(1).min(bytes.len()));
            if let Some((Decision::Forward(forward), _)) = decide(&bytes, &digest(SECRET)) {
                prop_assert!(!forward.head.windows(COOKIE.len()).any(|window| window == COOKIE.as_bytes()));
            }
        }
    }
}
