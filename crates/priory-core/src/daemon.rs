use crate::calls;
use crate::enter::Entering;
use crate::idle;
use crate::link::Link;
use crate::memory::{self, Gate};
use crate::metrics;
use crate::otlp;
use crate::reload::{self, Polled};
use crate::room::Share;
use crate::route;
use crate::runners;
use crate::snooze::{self, Snooze};
use crate::state::{self, Admission, NewRun, Signal};
use crate::tools::{self, Act, Answer, Call, Called, Dismiss, Done, Repair};
use crate::trace::Trace;
use crate::upgrade::Upgrader;
use crate::{
    deliver, embed, handler, hold, notify, overlap, progress, push, search, sections, stall,
    subscribe, summary, sweep,
};
use priory_factory::factory::{self, Backend, Factory, Harness, OnChange, PermissionMode, Session};
use priory_factory::outside::{self as lines, OutsideTool, SocketLine};
use priory_intake::intake::{self, OUTPUT};
use priory_intake::log::{self, Log};
use priory_runtime::peer::{self, Peer};
use priory_runtime::runtime::{self, Launch, Line};
use priory_runtime::script::{self, Script};
use priory_runtime::{room, slice, ticks, transcript, upgrade};
use rusqlite::{Connection, OptionalExtension};
use sha2::{Digest, Sha256};
use std::cell::OnceCell;
use std::collections::{HashMap, VecDeque};
use std::path::Path;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

mod actions;
mod adds;
mod beside;
mod chores;
mod draining;
mod exits;
mod inputs;
mod launches;
#[cfg(test)]
mod locked_tests;
mod locks;
mod making;
mod missing;
mod pacing;
#[cfg(test)]
mod pass_costs;
#[cfg(test)]
mod pass_scans;
mod pull_requests;
#[cfg(test)]
mod quiet_costs;
mod reads;
mod reconcile;
mod serving;
#[cfg(test)]
mod shuffled;
mod skips;
mod starts;
mod tending;
#[cfg(test)]
mod test_support;
mod views;
mod wake;

use actions::*;
use adds::*;
use chores::*;
use draining::*;
use inputs::*;
pub(crate) use launches::*;
use locks::*;
use pacing::*;
pub(crate) use pull_requests::*;
use reads::*;
use serving::*;
use starts::*;
use tending::*;
use views::*;

// shortcut: polls the bus file; switch to herdr-bus-client's notify with the systemd service.
const EVERY: Duration = Duration::from_secs(1);

/// How often the daemon removes the worktrees of ended tasks.
const SWEEP: Duration = Duration::from_secs(600);

/// How long the queue stays stalled after its scripts before the sweeper starts, unless `after` says.
const AFTER: Duration = Duration::from_secs(1800);

/// How often the daemon looks for merged tasks a `held` scorer is due to grade.
const HELD: Duration = Duration::from_secs(60);

/// How often a running daemon forgets the call ids no client can send again.
const FORGET: Duration = Duration::from_secs(60);

/// How often the daemon deletes old heartbeats from the inbox.
const BEATS_PRUNED: Duration = Duration::from_secs(3600);

/// The most inbox rows one pass prunes, about 60 ms on a laptop: the rest waits for the next pass.
const PRUNED_A_PASS: usize = 1_000;

/// How long a sweep script may run when it sets no `timeout`.
const SCRIPT_TIMEOUT: Duration = Duration::from_secs(300);

/// How long the daemon waits to publish a pick's pending request again after a publish failed.
const REDISPATCH: Duration = Duration::from_secs(10);

/// How long a turn may run when its step sets no `timeout`.
const TIMEOUT: Duration = Duration::from_secs(3 * 3600);

/// How long a run goes without a hook event or a pane change before it counts as stalled.
const STALLED: Duration = Duration::from_secs(600);

/// How long a handler call may take.
const HANDLER_TIMEOUT: Duration = Duration::from_secs(120);

/// How long the exporter waits after a failed send before it tries again.
const EXPORT_RETRY: Duration = Duration::from_secs(5);

/// What the daemon watches for stalls: each live run's last screen and when it changed, and the
/// handler calls in flight.
#[derive(Default)]
struct Stalls {
    screens: HashMap<i64, (Vec<String>, Instant)>,
    calls: Vec<Handling>,
    /// The screen on which the daemon pressed Esc to close a panel, by run.
    pressed: HashMap<i64, Vec<String>>,
    /// The screen each unread stall report was posted on, by run.
    reported: HashMap<i64, Vec<String>>,
    /// Whether a screen read of an earlier tick got no answer from tmux, which says nothing of
    /// stillness.
    hung: bool,
    /// When tmux answered again after such a read: no run counts as still since before it.
    answered: Option<Instant>,
}

/// What keeps a second daemon away: the lock alone, or with the socket a held daemon listens on.
enum Held {
    Lock(Option<runtime::Lock>),
    Listening(runtime::Listening),
}

/// A handler call in flight on `run`.
struct Handling {
    id: i64,
    run: i64,
    script: Script,
    started: Instant,
}

/// The OTLP exporter's send in flight, with the last record it carries, and when it may send again.
struct Export {
    endpoint: String,
    /// The file holding the header lines each request carries.
    headers: Option<std::path::PathBuf>,
    sending: Option<(std::process::Child, otlp::Cursor)>,
    after: Instant,
}

type Error = Box<dyn std::error::Error>;

/// Handles every message on `factory.intake` past the daemon's cursor. With `once`, stops there.
/// Otherwise it also runs agents: it starts runs, types their prompts and takes their signals.
pub fn run(factory: &Factory, once: bool, metrics: metrics::Pending) -> Result<(), String> {
    serve(factory, once, metrics).map_err(|error| error.to_string())
}

/// Waits until the replay that started this daemon closes its stdin, as the kernel does when the
/// replay dies by any signal. Then it stops the daemon's own tmux server, so no agent keeps
/// spending, and exits.
fn end_with_replay() {
    let _ = std::io::copy(&mut std::io::stdin(), &mut std::io::sink());
    // Only the scratch's own server: without `TMUX_TMPDIR` the default socket is the person's.
    if let Some(dir) = std::env::var_os("TMUX_TMPDIR") {
        let _ = std::process::Command::new("tmux")
            .env_remove("TMUX")
            .arg("-S")
            .arg(runtime::tmux_socket_in(Path::new(&dir)))
            .arg("kill-server")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }
    eprintln!("priory daemon: the replay that started it ended");
    std::process::exit(1);
}

/// Why a view-only machine refuses a write on its socket.
pub const VIEW_ONLY: &str = "this machine is view-only: it runs no task and changes none here. \
     Answer or dismiss an ask as <runner>:<ask>, or act on a task as <runner>:<key>, which goes to \
     its runner through the log. An added task goes there too, for a runner to claim";

/// Reads the whole log into mirrors of every runner's asks and tasks, and serves them when the
/// factory has `[serve]`. It claims, runs and publishes nothing: a person's answer, dismiss or task
/// action goes to its runner through the log, from the server or the command line. As the
/// `diocese`, it also publishes the heartbeat that keeps leases from running across a log outage.
pub fn view_only(
    factory: &Factory,
    diocese: bool,
    metrics: metrics::Pending,
) -> Result<(), String> {
    view(factory, diocese, metrics).map_err(|error| error.to_string())
}

#[cfg(test)]
mod senders;
