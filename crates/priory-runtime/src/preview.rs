//! A person's preview of a task's app: the app's process group, which ends when the daemon does,
//! and the proxy that serves it behind a secret on the factory's preview address
//! (docs/daemon/previews.md).

use crate::script::{self, Env};
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, ChildStdin, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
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
/// How long a client may take to send its request head.
const READ: Duration = Duration::from_secs(30);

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

/// The app's process group. Its leader is a shell that reads the daemon's end of a pipe: when the
/// daemon ends, even by a crash, the read ends and the shell kills its whole group.
pub struct App {
    child: Child,
    _feed: ChildStdin,
}

/// The shell that leads the group: it runs the program, and kills the group when the program ends
/// or when its standard input closes.
const GUARD: &str = "( \"$0\" </dev/null; kill -KILL 0 ) & read -r _; kill -KILL 0";

impl App {
    /// Starts `program` in `dir` with `env`, its output in `log`.
    pub fn start(program: &Path, dir: &Path, env: &Env, log: &Path) -> Result<App, String> {
        let at = |error: io::Error| format!("{}: {error}", log.display());
        let out = File::create(log).map_err(at)?;
        let err = out.try_clone().map_err(at)?;
        let mut command = env.command("sh");
        command.arg("-c").arg(GUARD).arg(program);
        let mut child = command
            .current_dir(dir)
            .stdin(Stdio::piped())
            .stdout(out)
            .stderr(err)
            .process_group(0)
            .spawn()
            .map_err(|error| format!("{}: {error}", program.display()))?;
        let feed = child.stdin.take().expect("stdin is piped");
        Ok(App { child, _feed: feed })
    }

    /// The leader's process id, which is also the group's.
    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    /// Whether the group ended, as it does when the program ends.
    pub fn ended(&mut self) -> bool {
        !matches!(self.child.try_wait(), Ok(None))
    }

    /// Kills the group, and reaps its leader.
    pub fn stop(mut self) {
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
    /// The cookie is right: send this head to the app, the cookie taken out.
    Forward(Vec<u8>),
    /// Refused with this status and reason.
    Refuse(u16, &'static str),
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
    let (Some(method), Some(path), Some(version)) = (request.method, request.path, request.version)
    else {
        return Some((
            Decision::Refuse(400, "the request head does not parse"),
            end,
        ));
    };
    if method.eq_ignore_ascii_case("CONNECT") || !path.starts_with('/') {
        return Some((
            Decision::Refuse(400, "the preview serves only paths of its own app"),
            end,
        ));
    }
    if let Some(secret) = path.strip_prefix(ENTER) {
        return Some(match digest(secret) == *key {
            true => (Decision::Enter(secret.to_owned()), end),
            false => (
                Decision::Refuse(403, "this preview's address has changed"),
                end,
            ),
        });
    }
    let mut entered = false;
    let mut head = format!("{method} {path} HTTP/1.{version}\r\n").into_bytes();
    for header in request.headers.iter() {
        if header.name.eq_ignore_ascii_case("cookie") {
            let (kept, ours) = cookies(header.value, key);
            entered |= ours;
            if kept.is_empty() {
                continue;
            }
            head.extend_from_slice(format!("{}: ", header.name).as_bytes());
            head.extend_from_slice(&kept);
        } else {
            head.extend_from_slice(format!("{}: ", header.name).as_bytes());
            head.extend_from_slice(header.value);
        }
        head.extend_from_slice(b"\r\n");
    }
    head.extend_from_slice(b"\r\n");
    match entered {
        true => Some((Decision::Forward(head), end)),
        false => Some((
            Decision::Refuse(
                403,
                "open the address that `priory preview TASK` printed to sign in",
            ),
            end,
        )),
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

/// The proxy: it accepts on its own thread and forwards each signed-in connection to the app.
pub struct Proxy {
    stop: Arc<AtomicBool>,
    last: Arc<Mutex<Instant>>,
    key: Arc<Mutex<[u8; 32]>>,
    address: SocketAddr,
    thread: Option<JoinHandle<()>>,
}

impl Proxy {
    /// Serves `listener`, forwarding to the app on loopback port `app`, under the digest `key`.
    pub fn serve(listener: TcpListener, app: u16, key: [u8; 32]) -> io::Result<Proxy> {
        listener.set_nonblocking(true)?;
        let address = listener.local_addr()?;
        let stop = Arc::new(AtomicBool::new(false));
        let last = Arc::new(Mutex::new(Instant::now()));
        let key = Arc::new(Mutex::new(key));
        let shared = (Arc::clone(&stop), Arc::clone(&last), Arc::clone(&key));
        let thread = std::thread::spawn(move || {
            let (stop, last, key) = shared;
            while !stop.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let (last, key) = (Arc::clone(&last), *key.lock().expect("a key"));
                        std::thread::spawn(move || {
                            let _ = connection(stream, app, &key, &last);
                        });
                    }
                    Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(50));
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(50)),
                }
            }
        });
        Ok(Proxy {
            stop,
            last,
            key,
            address,
            thread: Some(thread),
        })
    }

    /// Where it listens.
    pub fn address(&self) -> SocketAddr {
        self.address
    }

    /// When it last let a request through.
    pub fn last(&self) -> Instant {
        *self.last.lock().expect("a time")
    }

    /// Takes a new secret's digest: the old secret and its cookie stop working.
    pub fn rekey(&self, key: [u8; 32]) {
        *self.key.lock().expect("a key") = key;
    }
}

impl Drop for Proxy {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn connection(
    mut client: TcpStream,
    app: u16,
    key: &[u8; 32],
    last: &Mutex<Instant>,
) -> io::Result<()> {
    client.set_nonblocking(false)?;
    client.set_read_timeout(Some(READ))?;
    let mut bytes = Vec::new();
    let mut buffer = [0; 4096];
    let (decision, end) = loop {
        if let Some(decided) = decide(&bytes, key) {
            break decided;
        }
        match client.read(&mut buffer)? {
            0 => return Ok(()),
            read => bytes.extend_from_slice(&buffer[..read]),
        }
    };
    let head = match decision {
        Decision::Refuse(status, why) => return refuse(&mut client, status, why),
        Decision::Enter(secret) => {
            *last.lock().expect("a time") = Instant::now();
            let reply = format!(
                "HTTP/1.1 303 See Other\r\nLocation: /\r\nSet-Cookie: {COOKIE}={secret}; HttpOnly; SameSite=Strict; Path=/\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            );
            return client.write_all(reply.as_bytes());
        }
        Decision::Forward(head) => head,
    };
    *last.lock().expect("a time") = Instant::now();
    let Ok(mut upstream) = TcpStream::connect((Ipv4Addr::LOCALHOST, app)) else {
        return refuse(&mut client, 502, "the app does not answer yet");
    };
    client.set_read_timeout(None)?;
    upstream.write_all(&head)?;
    upstream.write_all(&bytes[end..])?;
    let (mut from_client, mut to_upstream) = (client.try_clone()?, upstream.try_clone()?);
    let up = std::thread::spawn(move || {
        let _ = io::copy(&mut from_client, &mut to_upstream);
        let _ = to_upstream.shutdown(Shutdown::Write);
    });
    let _ = io::copy(&mut upstream, &mut client);
    let _ = client.shutdown(Shutdown::Both);
    let _ = up.join();
    Ok(())
}

fn refuse(client: &mut TcpStream, status: u16, why: &str) -> io::Result<()> {
    let reason = match status {
        400 => "Bad Request",
        403 => "Forbidden",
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
            Decision::Forward(
                b"GET /app?q=1 HTTP/1.1\r\nHost: x\r\nCookie: theme=dark\r\n\r\n".to_vec()
            )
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
            if let Some((Decision::Forward(head), _)) = decide(&bytes, &digest(SECRET)) {
                prop_assert!(!head.windows(COOKIE.len()).any(|window| window == COOKIE.as_bytes()));
            }
        }
    }
}
