//! The probe: while a usage cap holds and a reading waits for a probe, or while it holds for want
//! of a fresh reading and a task or a keep-busy pool waits to start, a one-word `claude -p` call
//! reads the plan's rate limits from its stream. See
//! `docs/daemon/spend.md#the-probe`.

use super::kept::Origin;
use super::{Verdict, readings};
use jiff::Timestamp;
use jiff::tz::TimeZone;
use priory_factory::factory::{Factory, Harness};
use priory_runtime::runtime;
use priory_runtime::script::Script;
use rusqlite::Connection;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// The least time between two probes of one account, so a failing probe never loops.
const EVERY: Duration = Duration::from_secs(600);

/// How long a probe may run before it is killed.
const TIMEOUT: Duration = Duration::from_secs(60);

struct Running {
    script: Script,
    account: String,
    stream: PathBuf,
}

/// The probe that runs, at most one.
static RUNNING: Mutex<Option<Running>> = Mutex::new(None);

/// When each account was last probed.
static LAST: Mutex<BTreeMap<String, Instant>> = Mutex::new(BTreeMap::new());

/// Keeps the reading of a probe that ended, or starts one when a cap holds while a reading waits
/// for a probe, or holds on a stale reading while a task or a keep-busy pool waits, and this
/// machine's account was not probed in the last 10 minutes.
pub(crate) fn tick(db: &Connection, factory: &Factory, home: &Path) -> rusqlite::Result<()> {
    let mut running = RUNNING
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(probe) = running.as_mut() {
        let Some((status, log)) = probe.script.poll() else {
            return Ok(());
        };
        let probe = running.take().expect("a probe runs");
        let stream = std::fs::read_to_string(&probe.stream).unwrap_or_default();
        let _ = std::fs::remove_file(&probe.stream);
        let now = Timestamp::now();
        let kept = match readings::probe_stream(&stream, now) {
            Some(snapshot) => readings::keep(home, &probe.account, &snapshot, Origin::Probe, now),
            None => Err(format!("it gave no rate_limit_event ({status}): {log}")),
        };
        if let Err(error) = kept {
            eprintln!("priory daemon: usage probe: {error}");
        }
        return Ok(());
    }
    let claude = factory.agents.values().any(|agent| {
        matches!(
            agent.value.harness,
            Harness::ClaudeCode | Harness::ClaudeCloud
        )
    });
    if !claude {
        return Ok(());
    }
    let account = readings::account();
    let statuses = super::statuses(
        &super::caps(factory),
        home,
        Timestamp::now(),
        &TimeZone::system(),
    );
    let mut stale = false;
    let mut doubted = false;
    for status in &statuses {
        let pending = status
            .shown
            .as_ref()
            .map(|shown| shown.pending.as_slice())
            .unwrap_or_default();
        if !pending.is_empty() {
            readings::ask(home, &account, status.window, pending);
        }
        if let Verdict::Holds { stale: held, .. } = status.verdict {
            stale |= held;
            doubted |= !pending.is_empty();
        }
    }
    if !stale && !doubted {
        return Ok(());
    }
    // A keep-busy pool requests no work while a cap holds, so it waits on the probe too.
    let waiting = factory.keep_busy.is_some()
        || db.query_row(
            "SELECT EXISTS (SELECT 1 FROM tasks WHERE state IN ('queued', 'ready'))",
            [],
            |row| row.get(0),
        )?;
    if !waiting && !doubted {
        return Ok(());
    }
    let mut last = LAST.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if last.get(&account).is_some_and(|at| at.elapsed() < EVERY) {
        return Ok(());
    }
    last.insert(account.clone(), Instant::now());
    let dir = home.join("usage");
    let stream = dir.join(format!("probe-{account}.jsonl"));
    let env = crate::secrets::daemon_env(factory);
    match runtime::probe_claude(&dir, &stream, &env, TIMEOUT) {
        Ok(script) => {
            *running = Some(Running {
                script,
                account,
                stream,
            });
        }
        Err(error) => eprintln!("priory daemon: usage probe: cannot start claude: {error}"),
    }
    Ok(())
}
