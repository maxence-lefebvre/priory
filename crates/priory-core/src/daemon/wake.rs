//! Wakes the daemon's pass when its log gets a message, by a line the daemon sends its own socket.

use super::*;
use std::io::Write;
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicBool, Ordering};

/// The line the daemon sends itself. Any process may send it: it only starts a pass sooner.
const WAKE: &str = r#"{"wake":"log"}"#;

/// Set while a wake waits for the loop, so a burst of messages sends one line.
static PENDING: AtomicBool = AtomicBool::new(false);
/// Set when a wake arrived in the middle of a pass, for the wait after it.
static SEEN: AtomicBool = AtomicBool::new(false);

/// Listens to the log `factory` names, and sends a wake to the socket under `home` on each notice.
pub(super) fn listen(factory: &Factory, home: &Path) {
    let socket = runtime::socket_path(home);
    let wake = move || {
        if PENDING.swap(true, Ordering::SeqCst) {
            return;
        }
        let sent = UnixStream::connect(&socket)
            .and_then(|mut stream| stream.write_all(format!("{WAKE}\n").as_bytes()));
        if sent.is_err() {
            PENDING.store(false, Ordering::SeqCst);
        }
    };
    if let Err(error) = log::listen(factory.log(), wake) {
        eprintln!("priory daemon: the log's notices are off: {error}");
    }
}

/// Whether `line` is a wake, which the loop takes as read.
pub(super) fn woken(line: &Line) -> bool {
    let woken = line.text.trim_end() == WAKE;
    if woken {
        PENDING.store(false, Ordering::SeqCst);
    }
    woken
}

/// Notes a wake that arrived in the middle of a pass.
pub(super) fn seen() {
    SEEN.store(true, Ordering::SeqCst);
}

/// Whether a wake arrived in the middle of the last pass, and forgets it.
pub(super) fn take_seen() -> bool {
    SEEN.swap(false, Ordering::SeqCst)
}
