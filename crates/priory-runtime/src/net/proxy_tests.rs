use super::*;
use crate::net::Allow;
use crate::net::hello::hello_for;
use proptest::prelude::*;
use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::net::TcpListener;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

/// A network where each name resolves as the test says, one answer per lookup, and each public
/// address the test names leads to a server on the loopback.
#[derive(Default)]
struct Fake {
    answers: Mutex<HashMap<String, Vec<Vec<SocketAddr>>>>,
    servers: HashMap<SocketAddr, SocketAddr>,
    lookups: AtomicUsize,
    dialed: Mutex<Vec<SocketAddr>>,
}

impl Net for Fake {
    fn resolve(&self, host: &str, _: u16) -> io::Result<Vec<SocketAddr>> {
        self.lookups.fetch_add(1, Ordering::SeqCst);
        let mut answers = self.answers.lock().unwrap();
        match answers.get_mut(host) {
            Some(queue) if !queue.is_empty() => Ok(queue.remove(0)),
            _ => Err(io::Error::other("no such name")),
        }
    }

    fn dial(&self, address: SocketAddr) -> io::Result<TcpStream> {
        self.dialed.lock().unwrap().push(address);
        let real = self
            .servers
            .get(&address)
            .ok_or(io::ErrorKind::ConnectionRefused)?;
        TcpStream::connect(real)
    }
}

/// A server on the loopback that sends `banner`, then echoes each byte back, and keeps what it got.
fn echo(banner: &'static [u8]) -> (SocketAddr, Arc<Mutex<Vec<u8>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let got = Arc::new(Mutex::new(Vec::new()));
    let kept = got.clone();
    crate::clock::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let kept = kept.clone();
            crate::clock::spawn(move || {
                let _ = stream.write_all(banner);
                let mut chunk = [0; 4096];
                while let Ok(read) = stream.read(&mut chunk) {
                    if read == 0 {
                        break;
                    }
                    kept.lock().unwrap().extend_from_slice(&chunk[..read]);
                    let _ = stream.write_all(&chunk[..read]);
                }
            });
        }
    });
    (address, got)
}

fn at(address: &str) -> SocketAddr {
    address.parse().unwrap()
}

struct Setup {
    net: Arc<Fake>,
    refusals: Arc<Mutex<Vec<Refusal>>>,
    proxy: Arc<Proxy>,
}

fn setup(list: &[&str], net: Fake) -> Setup {
    let net = Arc::new(net);
    let refusals = Arc::new(Mutex::new(Vec::new()));
    let kept = refusals.clone();
    let proxy = Arc::new(Proxy {
        allow: Allow::parse(
            &list
                .iter()
                .map(|entry| entry.to_string())
                .collect::<Vec<_>>(),
        )
        .unwrap(),
        net: net.clone(),
        refused: Box::new(move |refusal| kept.lock().unwrap().push(refusal)),
    });
    Setup {
        net,
        refusals,
        proxy,
    }
}

impl Setup {
    /// A client's connection, which the proxy answers on a thread.
    fn connect(&self) -> UnixStream {
        let (client, served) = UnixStream::pair().unwrap();
        let proxy = self.proxy.clone();
        crate::clock::spawn(move || proxy.handle(served));
        client
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        client
    }

    /// The refusals the proxy sent, once it sent `count`. It sends each after its reply, so those
    /// of several connections come in any order.
    fn refusals(&self, count: usize) -> Vec<Refusal> {
        let deadline = crate::clock::stopwatch() + std::time::Duration::from_secs(10);
        while self.refusals.lock().unwrap().len() < count && crate::clock::stopwatch() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        self.refusals.lock().unwrap().clone()
    }
}

/// The status line the proxy answers `request` with.
fn status(client: &mut UnixStream, request: &str) -> String {
    client.write_all(request.as_bytes()).unwrap();
    let mut reader = BufReader::new(client.try_clone().unwrap());
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header).unwrap() <= 2 {
            break;
        }
    }
    line.trim_end().to_owned()
}

fn refused(host: &str, port: u16, reason: &str, asker: Option<&str>) -> Refusal {
    Refusal {
        host: host.into(),
        port,
        reason: reason.into(),
        asker: asker.map(Into::into),
    }
}

/// Reads until `client` holds `count` bytes or ends.
fn read_n(client: &mut UnixStream, count: usize) -> Vec<u8> {
    let mut got = vec![0; count];
    let mut filled = 0;
    while filled < count {
        match client.read(&mut got[filled..]) {
            Ok(0) | Err(_) => break,
            Ok(read) => filled += read,
        }
    }
    got.truncate(filled);
    got
}

#[test]
fn a_listed_name_gets_a_tunnel_to_the_address_the_proxy_checked() {
    let (server, got) = echo(b"");
    let mut net = Fake::default();
    net.answers
        .lock()
        .unwrap()
        .insert("api.example.com".into(), vec![vec![at("8.8.8.8:443")]]);
    net.servers.insert(at("8.8.8.8:443"), server);
    let setup = setup(&["api.example.com"], net);
    let mut client = setup.connect();

    let line = status(
        &mut client,
        "asker: curl https://api.example.com\nCONNECT API.example.com.:443 HTTP/1.1\r\nHost: api.example.com:443\r\n\r\n",
    );
    let hello = hello_for(&["api.example.com"], 1 << 14);
    client.write_all(&hello).unwrap();
    client.write_all(b"after").unwrap();
    let echoed = read_n(&mut client, hello.len() + 5);

    assert_eq!(line, "HTTP/1.1 200 Connection established");
    assert_eq!(echoed.len(), hello.len() + 5);
    assert!(got.lock().unwrap().ends_with(b"after"));
    assert_eq!(*setup.net.dialed.lock().unwrap(), [at("8.8.8.8:443")]);
    assert_eq!(setup.refusals(0), []);
}

#[test]
fn an_unlisted_name_and_an_address_are_refused_with_what_asked() {
    let setup = setup(&["api.example.com"], Fake::default());

    let unlisted = status(
        &mut setup.connect(),
        "asker: node /usr/bin/npm install\nCONNECT registry.npmjs.org:443 HTTP/1.1\r\n\r\n",
    );
    let other_port = status(
        &mut setup.connect(),
        "CONNECT api.example.com:8443 HTTP/1.1\r\n\r\n",
    );
    let address = status(&mut setup.connect(), "CONNECT 8.8.8.8:443 HTTP/1.1\r\n\r\n");
    let v6 = status(
        &mut setup.connect(),
        "CONNECT [2606:4700::1111]:443 HTTP/1.1\r\n\r\n",
    );

    assert_eq!(
        [unlisted, other_port, address, v6],
        ["HTTP/1.1 403 Forbidden"; 4].map(str::to_owned)
    );
    let not_listed = "not in the sandbox's network list";
    let an_address = "an address in place of a name";
    let mut refusals = setup.refusals(4);
    refusals.sort_by(|a, b| a.host.cmp(&b.host));
    assert_eq!(
        refusals,
        [
            refused("2606:4700::1111", 443, an_address, None),
            refused("8.8.8.8", 443, an_address, None),
            refused("api.example.com", 8443, not_listed, None),
            refused(
                "registry.npmjs.org",
                443,
                not_listed,
                Some("node /usr/bin/npm install")
            ),
        ]
    );
    assert_eq!(setup.net.lookups.load(Ordering::SeqCst), 0);
}

#[test]
fn a_listed_name_that_resolves_to_a_private_address_is_refused_before_any_dial() {
    let net = Fake::default();
    for (name, address) in [
        ("loop.example.com", "127.0.0.1:443"),
        ("meta.example.com", "169.254.169.254:443"),
        ("mapped.example.com", "[::ffff:10.0.0.1]:443"),
    ] {
        // A public address beside the private one does not let it pass.
        net.answers
            .lock()
            .unwrap()
            .insert(name.into(), vec![vec![at("8.8.8.8:443"), at(address)]]);
    }
    let setup = setup(&["*.example.com"], net);

    for name in ["loop", "meta", "mapped"] {
        let line = status(
            &mut setup.connect(),
            &format!("CONNECT {name}.example.com:443 HTTP/1.1\r\n\r\n"),
        );
        assert_eq!(line, "HTTP/1.1 403 Forbidden");
    }

    let mut reasons: Vec<String> = setup.refusals(3).into_iter().map(|r| r.reason).collect();
    reasons.sort();
    assert_eq!(
        reasons,
        [
            "the name resolves to 127.0.0.1, which is not public",
            "the name resolves to 169.254.169.254, which is not public",
            "the name resolves to ::ffff:10.0.0.1, which is not public",
        ]
    );
    assert_eq!(*setup.net.dialed.lock().unwrap(), []);
}

#[test]
fn a_name_is_resolved_once_so_a_second_answer_never_counts() {
    let (server, _) = echo(b"");
    let mut net = Fake::default();
    net.answers.lock().unwrap().insert(
        "api.example.com".into(),
        vec![vec![at("8.8.8.8:443")], vec![at("127.0.0.1:443")]],
    );
    net.servers.insert(at("8.8.8.8:443"), server);
    let setup = setup(&["api.example.com"], net);
    let mut client = setup.connect();

    let line = status(&mut client, "CONNECT api.example.com:443 HTTP/1.1\r\n\r\n");
    client
        .write_all(&hello_for(&["api.example.com"], 1 << 14))
        .unwrap();
    read_n(&mut client, 1);

    assert_eq!(line, "HTTP/1.1 200 Connection established");
    assert_eq!(setup.net.lookups.load(Ordering::SeqCst), 1);
    assert_eq!(*setup.net.dialed.lock().unwrap(), [at("8.8.8.8:443")]);
}

#[test]
fn a_tunnel_that_asks_tls_for_another_host_is_closed_before_a_byte_reaches_it() {
    let (server, got) = echo(b"");
    let mut net = Fake::default();
    let answers = vec![vec![at("8.8.8.8:443")]; 3];
    net.answers
        .lock()
        .unwrap()
        .insert("api.example.com".into(), answers);
    net.servers.insert(at("8.8.8.8:443"), server);
    let setup = setup(&["api.example.com"], net);

    for first in [
        hello_for(&["evil.example.net"], 1 << 14),
        hello_for(&[], 1 << 14),
        b"GET / HTTP/1.1\r\nHost: evil.example.net\r\n\r\n".to_vec(),
    ] {
        let mut client = setup.connect();
        let line = status(&mut client, "CONNECT api.example.com:443 HTTP/1.1\r\n\r\n");
        client.write_all(&first).unwrap();
        assert_eq!(line, "HTTP/1.1 200 Connection established");
        assert_eq!(read_n(&mut client, 1), b"");
    }

    let reasons: Vec<String> = setup.refusals(3).into_iter().map(|r| r.reason).collect();
    assert_eq!(
        reasons,
        [
            "the tunnel to api.example.com asks TLS for evil.example.net",
            "the tunnel to api.example.com asks TLS for no name",
            "the tunnel to api.example.com:443 speaks no TLS",
        ]
    );
    assert_eq!(*got.lock().unwrap(), b"");
}

#[test]
fn a_plain_request_is_refused_so_no_redirect_is_followed_by_the_proxy() {
    let setup = setup(&["api.example.com"], Fake::default());

    let line = status(
        &mut setup.connect(),
        "GET http://api.example.com/next HTTP/1.1\r\nHost: api.example.com\r\n\r\n",
    );

    assert_eq!(line, "HTTP/1.1 405 Method Not Allowed");
    assert_eq!(
        setup.refusals(1),
        [refused(
            "api.example.com",
            80,
            "a plain GET: the proxy opens HTTPS tunnels only",
            None
        )]
    );
}

#[test]
fn a_listed_port_of_a_protocol_whose_server_speaks_first_gets_its_banner() {
    let (server, _) = echo(b"SSH-2.0-test\r\n");
    let mut net = Fake::default();
    net.answers
        .lock()
        .unwrap()
        .insert("git.example.com".into(), vec![vec![at("8.8.8.8:22")]]);
    net.servers.insert(at("8.8.8.8:22"), server);
    let setup = setup(&["git.example.com:22"], net);
    let mut client = setup.connect();

    let line = status(&mut client, "CONNECT git.example.com:22 HTTP/1.1\r\n\r\n");

    assert_eq!(line, "HTTP/1.1 200 Connection established");
    assert_eq!(read_n(&mut client, 14), b"SSH-2.0-test\r\n");
}

proptest! {
    #[test]
    fn any_authority_returns_without_a_panic(target in ".{0,80}") {
        let _ = authority(&target);
        let _ = absolute(&target);
    }

    #[test]
    fn any_request_head_is_answered_without_a_panic(head in proptest::collection::vec(any::<u8>(), 0..300)) {
        let setup = setup(&["api.example.com"], Fake::default());
        let (mut client, served) = UnixStream::pair().unwrap();
        client.write_all(&head).unwrap();
        client.write_all(b"\r\n\r\n").unwrap();
        setup.proxy.handle(served);
    }
}
