//! A stand-in for a run's pane, for tests that read which session a peer sends from.

use std::io::BufRead as _;
use std::process::{Child, Command, Stdio};

/// A process that sets `PRIORY_SESSION` to `session`, as a run's pane does. It returns once the
/// process runs its own code, since `/proc` shows an empty environment until its exec ends.
pub(crate) fn pane(session: &str) -> Child {
    let mut child = Command::new("sh")
        .args(["-c", "echo; read _"])
        .env("PRIORY_SESSION", session)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let stdout = child.stdout.take().unwrap();
    std::io::BufReader::new(stdout)
        .read_line(&mut String::new())
        .unwrap();
    child
}
