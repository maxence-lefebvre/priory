//! The proxy on the host that a jailed run's connections reach through a unix socket. It opens a
//! tunnel to a listed host's HTTPS port, by name, to an address it resolved and checked itself.

use super::hello::{self, Hello};
use super::{Allow, HTTPS, public};
use std::io::{self, Read, Write};
use std::net::{IpAddr, Shutdown, SocketAddr, TcpStream, ToSocketAddrs};
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::Arc;
use std::time::Duration;

/// The most bytes of a request's head, the relay's line included.
const HEAD: usize = 16 << 10;
/// How long a client has to send its request, and then its first TLS message.
const READ: Duration = Duration::from_secs(10);
/// How long a client of another port than HTTPS has to speak first, before the proxy takes it for
/// a protocol whose server speaks first, such as SSH.
const FIRST: Duration = Duration::from_secs(1);
/// How long a dial may take, per address.
const DIAL: Duration = Duration::from_secs(10);

/// The line the relay in the jail sends before a connection's bytes: the command that opened it.
pub const ASKER: &str = "asker: ";

/// How the proxy reaches the network: the resolver and the dialer, which tests replace.
pub trait Net: Send + Sync {
    fn resolve(&self, host: &str, port: u16) -> io::Result<Vec<SocketAddr>>;
    fn dial(&self, address: SocketAddr) -> io::Result<TcpStream>;
}

/// The host's own resolver and network.
pub struct Internet;

impl Net for Internet {
    fn resolve(&self, host: &str, port: u16) -> io::Result<Vec<SocketAddr>> {
        (host, port).to_socket_addrs().map(Iterator::collect)
    }

    fn dial(&self, address: SocketAddr) -> io::Result<TcpStream> {
        TcpStream::connect_timeout(&address, DIAL)
    }
}

/// A connection the proxy refused, for the task's record.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Refusal {
    pub host: String,
    pub port: u16,
    pub reason: String,
    /// The command in the jail that opened the connection, as the relay saw it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asker: Option<String>,
}

pub struct Proxy {
    pub allow: Allow,
    pub net: Arc<dyn Net>,
    /// Called once per refused connection, on the connection's thread. A refusal the proxy
    /// answers is recorded after its reply, so a slow record never delays the client.
    pub refused: Box<dyn Fn(Refusal) + Send + Sync>,
}

/// Serves each connection of `listener` on a thread of its own, until the listener fails.
pub fn serve(listener: UnixListener, proxy: Arc<Proxy>) {
    for stream in listener.incoming() {
        let Ok(stream) = stream else { continue };
        let proxy = proxy.clone();
        crate::clock::spawn(move || proxy.handle(stream));
    }
}

/// What a connection asked for before its tunnel.
struct Asked {
    asker: Option<String>,
    host: String,
    port: u16,
    /// The bytes after the request's head, which belong to the tunnel.
    rest: Vec<u8>,
}

impl Proxy {
    /// Answers one connection: a tunnel, or a refusal that says why.
    pub fn handle(&self, mut client: UnixStream) {
        let _ = client.set_read_timeout(Some(READ));
        let asked = match read_request(&mut client) {
            Ok(asked) => asked,
            Err((status, refusal)) => {
                if let Some(refusal) = refusal {
                    let _ = refuse(&mut client, status, &refusal.reason);
                    (self.refused)(refusal);
                } else {
                    let _ = refuse(&mut client, status, "the proxy could not read the request");
                }
                return;
            }
        };
        let refusal = |reason: String| Refusal {
            host: asked.host.clone(),
            port: asked.port,
            reason,
            asker: asked.asker.clone(),
        };
        let server = match self.open(&asked) {
            Ok(server) => server,
            Err((status, reason)) => {
                let _ = refuse(&mut client, status, &reason);
                (self.refused)(refusal(reason));
                return;
            }
        };
        if client
            .write_all(b"HTTP/1.1 200 Connection established\r\n\r\n")
            .is_err()
        {
            return;
        }
        let first = match first_bytes(&mut client, asked.rest.clone(), asked.port) {
            Ok(first) => first,
            Err(()) => return,
        };
        if let Some(reason) = inside(&first, &asked.host, asked.port) {
            let _ = server.shutdown(Shutdown::Both);
            (self.refused)(refusal(reason));
            return;
        }
        let _ = client.set_read_timeout(None);
        splice(client, server, &first);
    }

    /// The host's checked address, dialed; or the status and reason of a refusal.
    fn open(&self, asked: &Asked) -> Result<TcpStream, (u16, String)> {
        if asked.host.parse::<IpAddr>().is_ok() {
            return Err((403, "an address in place of a name".to_owned()));
        }
        if !self.allow.allows(&asked.host, asked.port) {
            return Err((403, "not in the sandbox's network list".to_owned()));
        }
        let addresses = self
            .net
            .resolve(&asked.host, asked.port)
            .map_err(|error| (502, format!("the name does not resolve: {error}")))?;
        if let Some(private) = addresses.iter().find(|address| !public(address.ip())) {
            return Err((
                403,
                format!("the name resolves to {}, which is not public", private.ip()),
            ));
        }
        let mut last = "the name resolves to no address".to_owned();
        for address in &addresses {
            match self.net.dial(*address) {
                Ok(server) => return Ok(server),
                Err(error) => last = format!("{address}: {error}"),
            }
        }
        Err((502, last))
    }
}

/// Reads the relay's line and a `CONNECT host:port` request, or the status and refusal to answer.
fn read_request(client: &mut UnixStream) -> Result<Asked, (u16, Option<Refusal>)> {
    let mut buffer = Vec::new();
    let mut chunk = [0; 4096];
    // The relay's line holds no blank line, so the first one ends the request's head.
    let head_end = loop {
        if let Some(end) = find(&buffer, b"\r\n\r\n") {
            break end + 4;
        }
        if buffer.len() >= HEAD {
            return Err((431, None));
        }
        match client.read(&mut chunk) {
            Ok(0) | Err(_) => return Err((400, None)),
            Ok(read) => buffer.extend_from_slice(&chunk[..read]),
        }
    };
    let (asker, head_start) = match buffer.strip_prefix(ASKER.as_bytes()) {
        Some(line) => {
            let end = find(line, b"\n").ok_or((400, None))?;
            let asker = String::from_utf8_lossy(&line[..end]).trim().to_owned();
            (Some(asker), ASKER.len() + end + 1)
        }
        None => (None, 0),
    };
    let mut headers = [httparse::EMPTY_HEADER; 64];
    let mut request = httparse::Request::new(&mut headers);
    let parsed = request.parse(&buffer[head_start..head_end]);
    let (method, target) = match (parsed, request.method, request.path) {
        (Ok(httparse::Status::Complete(_)), Some(method), Some(target)) => (method, target),
        _ => return Err((400, None)),
    };
    if method != "CONNECT" {
        let (host, port) = absolute(target).unwrap_or_default();
        let reason = format!("a plain {method}: the proxy opens HTTPS tunnels only");
        return Err((
            405,
            Some(Refusal {
                host,
                port,
                reason,
                asker,
            }),
        ));
    }
    let (host, port) = authority(target).ok_or((400, None))?;
    Ok(Asked {
        asker,
        host,
        port,
        rest: buffer[head_end..].to_vec(),
    })
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

/// `host:port` of a CONNECT, with a bracketed IPv6 address unwrapped, the host in lower case.
pub fn authority(target: &str) -> Option<(String, u16)> {
    let (host, port) = target.rsplit_once(':')?;
    let port = port.parse::<u16>().ok().filter(|port| *port > 0)?;
    let host = host
        .strip_prefix('[')
        .and_then(|host| host.strip_suffix(']'))
        .unwrap_or(host);
    let host = host.strip_suffix('.').unwrap_or(host).to_ascii_lowercase();
    (!host.is_empty()).then_some((host, port))
}

/// The host and port of an absolute `http://host[:port]/path` target, for the refusal's record.
fn absolute(target: &str) -> Option<(String, u16)> {
    let (scheme, rest) = target.split_once("://")?;
    let default = if scheme.eq_ignore_ascii_case("https") {
        HTTPS
    } else {
        80
    };
    let named = rest.split(['/', '?', '#']).next()?;
    let named = named.rsplit_once('@').map_or(named, |(_, host)| host);
    authority(named).or_else(|| authority(&format!("{named}:{default}")))
}

/// The tunnel's first bytes: enough of a TLS ClientHello to read its name, or what came first. A
/// client of another port than HTTPS that says nothing for a second gets an empty start.
fn first_bytes(client: &mut UnixStream, mut first: Vec<u8>, port: u16) -> Result<Vec<u8>, ()> {
    let mut chunk = [0; 4096];
    if port != HTTPS && first.is_empty() {
        let _ = client.set_read_timeout(Some(FIRST));
        match client.read(&mut chunk) {
            Ok(0) => return Err(()),
            Ok(read) => first.extend_from_slice(&chunk[..read]),
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) =>
            {
                return Ok(first);
            }
            Err(_) => return Err(()),
        }
        let _ = client.set_read_timeout(Some(READ));
    }
    while hello::server_name(&first) == Hello::Need && first.len() <= hello::MOST {
        match client.read(&mut chunk) {
            Ok(0) | Err(_) => return Err(()),
            Ok(read) => first.extend_from_slice(&chunk[..read]),
        }
    }
    Ok(first)
}

/// Why the tunnel's first bytes may not go to `host`: a TLS client that asks for another name, or
/// for none, or a client that speaks no TLS to the HTTPS port.
fn inside(first: &[u8], host: &str, port: u16) -> Option<String> {
    if first.is_empty() {
        return None;
    }
    match hello::server_name(first) {
        Hello::Name(Some(name)) => {
            let name = name.strip_suffix('.').unwrap_or(&name).to_ascii_lowercase();
            (name != host).then(|| format!("the tunnel to {host} asks TLS for {name}"))
        }
        Hello::Name(None) => Some(format!("the tunnel to {host} asks TLS for no name")),
        Hello::Bad | Hello::Need => {
            Some(format!("the tunnel to {host} sent a malformed TLS hello"))
        }
        Hello::NotTls if port == HTTPS => Some(format!("the tunnel to {host}:443 speaks no TLS")),
        Hello::NotTls => None,
    }
}

/// Answers `status` with `reason`, which a client such as curl shows.
fn refuse(client: &mut UnixStream, status: u16, reason: &str) -> io::Result<()> {
    let text = match status {
        400 => "Bad Request",
        403 => "Forbidden",
        405 => "Method Not Allowed",
        431 => "Request Header Fields Too Large",
        _ => "Bad Gateway",
    };
    let body = format!("priory sandbox: {reason}\n");
    write!(
        client,
        "HTTP/1.1 {status} {text}\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

/// Copies both ways until each side ends, `first` to the server before the rest.
fn splice(client: UnixStream, mut server: TcpStream, first: &[u8]) {
    if server.write_all(first).is_err() {
        return;
    }
    let (Ok(mut client_in), Ok(mut server_out)) = (client.try_clone(), server.try_clone()) else {
        return;
    };
    let up = crate::clock::spawn(move || {
        let _ = io::copy(&mut client_in, &mut server_out);
        let _ = server_out.shutdown(Shutdown::Write);
    });
    let (mut client_out, mut server_in) = (client, server);
    let _ = io::copy(&mut server_in, &mut client_out);
    let _ = client_out.shutdown(Shutdown::Write);
    let _ = up.join();
}

#[cfg(test)]
#[path = "proxy_tests.rs"]
mod tests;
