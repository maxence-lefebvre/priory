//! A TCP proxy to the test database that a test cuts, freezes or slows, as a lost, hung or slow
//! link does.

use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Link {
    Up,
    /// Every connection closes, and new ones close at once, as when the tunnel's ssh dies.
    Cut,
    /// Connections stay open and bytes wait, as when the tunnel's ssh is stopped.
    Frozen,
}

struct Shared {
    link: Mutex<Link>,
    /// The bytes a second each way and the delay each way, once a test slows the link.
    pace: Mutex<Option<(u64, Duration)>>,
    changed: Condvar,
    streams: Mutex<Vec<TcpStream>>,
    /// Exchanges and bytes from the client, then to it.
    pub counts: Mutex<[u64; 4]>,
}

pub struct Proxy {
    /// The database URL through this proxy.
    pub url: String,
    shared: Arc<Shared>,
}

impl Proxy {
    /// A proxy to the host and port of the libpq URL `url`, which names them as `@host:port/`.
    pub fn new(url: &str) -> Proxy {
        let at = url.find('@').expect("the URL names a user") + 1;
        let end = at + url[at..].find('/').expect("the URL names a database");
        let upstream = url[at..end].to_owned();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let shared = Arc::new(Shared {
            link: Mutex::new(Link::Up),
            pace: Mutex::new(None),
            changed: Condvar::new(),
            streams: Mutex::new(Vec::new()),
            counts: Mutex::new([0; 4]),
        });
        let accepting = Arc::clone(&shared);
        std::thread::spawn(move || {
            for client in listener.incoming().flatten() {
                if *accepting.link.lock().unwrap() == Link::Cut {
                    continue;
                }
                let Ok(server) = TcpStream::connect(&upstream) else {
                    continue;
                };
                let mut streams = accepting.streams.lock().unwrap();
                streams.extend([client.try_clone().unwrap(), server.try_clone().unwrap()]);
                drop(streams);
                for (up, (from, to)) in [
                    (client.try_clone().unwrap(), server.try_clone().unwrap()),
                    (server, client),
                ]
                .into_iter()
                .enumerate()
                {
                    let shared = Arc::clone(&accepting);
                    std::thread::spawn(move || pipe(from, to, &shared, up * 2));
                }
            }
        });
        Proxy {
            url: format!("{}127.0.0.1:{port}{}", &url[..at], &url[end..]),
            shared,
        }
    }

    /// Carries `bytes_per_second` each way, and holds what follows a pause for `delay`, as a
    /// slow, distant link does.
    #[allow(dead_code, reason = "the log suite slows no link")]
    pub fn slow(&self, bytes_per_second: u64, delay: Duration) {
        *self.shared.pace.lock().unwrap() = Some((bytes_per_second, delay));
    }

    /// Exchanges and bytes from the client, then to it, since the start.
    #[allow(dead_code)]
    pub fn counts(&self) -> [u64; 4] {
        *self.shared.counts.lock().unwrap()
    }

    pub fn set(&self, link: Link) {
        *self.shared.link.lock().unwrap() = link;
        self.shared.changed.notify_all();
        if link == Link::Cut {
            for stream in self.shared.streams.lock().unwrap().drain(..) {
                let _ = stream.shutdown(Shutdown::Both);
            }
        }
    }
}

impl Drop for Proxy {
    fn drop(&mut self) {
        self.set(Link::Cut);
    }
}

fn pipe(mut from: TcpStream, mut to: TcpStream, shared: &Shared, at: usize) {
    let old = std::env::var_os("MEASURE_OLD_PROXY").is_some();
    let mut buffer = [0; 16 * 1024];
    let mut last = Instant::now();
    loop {
        let read = match from.read(&mut buffer) {
            Ok(0) | Err(_) => break,
            Ok(read) => read,
        };
        let held = shared.pace.lock().unwrap();
        let pace = *held;
        let held = old.then_some(held);
        if let Some((rate, delay)) = pace {
            let mut counts = shared.counts.lock().unwrap();
            counts[at + 1] += read as u64;
            // A pause longer than the delay starts a new exchange, which crosses the distance.
            if last.elapsed() > delay {
                counts[at] += 1;
                drop(counts);
                std::thread::sleep(delay);
            } else {
                drop(counts);
            }
            std::thread::sleep(Duration::from_secs_f64(read as f64 / rate as f64));
        }
        drop(held);
        last = Instant::now();
        let mut link = shared.link.lock().unwrap();
        while *link == Link::Frozen {
            link = shared.changed.wait(link).unwrap();
        }
        if *link == Link::Cut {
            break;
        }
        drop(link);
        if to.write_all(&buffer[..read]).is_err() {
            break;
        }
    }
    let _ = to.shutdown(Shutdown::Both);
}
