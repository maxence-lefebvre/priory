//! The probe: while a reading waits for a probe, or while a usage cap holds, or the picker lacks
//! another account's fresh reading, and a task waits to start, a one-word `claude -p` call reads
//! the plan's rate limits from its stream. See
//! `docs/daemon/spend.md#the-probe`.

use super::kept::Origin;
use super::{Snapshot, Status, Verdict, readings};
use jiff::Timestamp;
use jiff::tz::TimeZone;
use priory_factory::factory::{Factory, Harness};
use priory_factory::usage::PlanWindow;
use priory_runtime::runtime;
use priory_runtime::script::Script;
use rusqlite::Connection;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// The least time between two probes of one account, so a failing probe never loops.
pub(crate) const EVERY: Duration = Duration::from_secs(600);

/// The least time between two probes while every cap that holds is at or past its ceiling and no
/// number waits for a probe: only a free reset would lower the reading.
pub(crate) const SLOW: Duration = Duration::from_secs(1800);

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

/// Keeps the reading of a probe that ended, or starts one of the first of this runner's accounts,
/// `main` first, that `due` asks for and that was not probed for as long as it says, and at most
/// once every `SLOW` for an account other than `main`. With a token in the daemon's environment,
/// every folder reads one account, so only `main` is probed. It records the daemon's environment
/// first, so a command from another shell names the same main account.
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
        let now = priory_runtime::clock::wall();
        let kept = match readings::probe_stream(&stream, now) {
            Some(snapshot) => readings::keep(home, &probe.account, &snapshot, Origin::Probe, now),
            None => {
                let why = format!("it gave no rate_limit_event ({status})");
                readings::failed(home, &probe.account, &why, now);
                Err(format!("{why}: {log}"))
            }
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
    let caps = super::caps(factory);
    let now = priory_runtime::clock::wall();
    super::accounts::record(home);
    super::accounts::record_folders(home, &super::accounts::named(factory));
    for account in &super::accounts::here(factory) {
        let Some(id) = account.readings() else {
            continue;
        };
        if let Some(started) = start(db, factory, home, &caps, account, id, now)? {
            *running = Some(started);
            return Ok(());
        }
    }
    Ok(())
}

/// Starts a probe of `account`, whose readings are kept under `id`, when `due` says so and it was
/// not probed for as long as it says. Only the main account dates its windows by the snapshot.
fn start(
    db: &Connection,
    factory: &Factory,
    home: &Path,
    caps: &BTreeMap<PlanWindow, priory_factory::usage::UsageCap>,
    account: &super::accounts::Account,
    id: &str,
    now: Timestamp,
) -> rusqlite::Result<Option<Running>> {
    let recent = LAST
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .get(id)
        .is_some_and(|at| priory_runtime::clock::since(*at) < EVERY);
    if account.main() {
        let files: Vec<_> = caps
            .iter()
            .map(|(window, cap)| {
                let file = match &cap.source {
                    Some(source) => super::read_source(source, *window),
                    None => super::read(),
                };
                (*window, file, cap.max_age())
            })
            .collect();
        date(home, id, &files, recent, now);
    }
    let statuses = super::statuses_of(
        caps,
        home,
        id,
        account.main(),
        account.ceiling,
        now,
        &TimeZone::system(),
    );
    for status in &statuses {
        if let Some(shown) = status
            .shown
            .as_ref()
            .filter(|shown| !shown.pending.is_empty())
        {
            readings::ask(home, id, status.window, &shown.pending);
        }
    }
    let waiting = || -> rusqlite::Result<bool> {
        let queued = db.query_row(
            "SELECT EXISTS (SELECT 1 FROM tasks WHERE state IN ('queued', 'ready'))",
            [],
            |row| row.get(0),
        )?;
        Ok(queued || crate::keep_busy::could_pick(db, factory)?)
    };
    let picks = factory.settings.as_ref().is_some_and(|settings| {
        settings.value.accounts.pick == priory_factory::factory::Pick::Room
    });
    let other = (!account.main() && picks && statuses.iter().any(unread)).then(|| {
        super::statuses(caps, home, now, &TimeZone::system())
            .iter()
            .any(|status| matches!(status.verdict, Verdict::Holds { .. }))
    });
    let Some(mut every) = due(&statuses, other, waiting)? else {
        return Ok(None);
    };
    // Unless the daemon picks accounts, no run waits on another account's reading, and each probe
    // spends a little of its plan.
    if !account.main() && !picks {
        every = every.max(SLOW);
    }
    let mut last = LAST.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if last
        .get(id)
        .is_some_and(|at| priory_runtime::clock::since(*at) < every)
    {
        return Ok(None);
    }
    last.insert(id.to_owned(), priory_runtime::clock::instant());
    let dir = home.join("usage");
    let stream = dir.join(format!("probe-{id}.jsonl"));
    let mut env = crate::secrets::daemon_env(factory);
    if let Some(folder) = &account.dir {
        env = env.set("CLAUDE_CONFIG_DIR", folder);
    }
    match runtime::probe_claude(&dir, &stream, &env, TIMEOUT) {
        Ok(script) => Ok(Some(Running {
            script,
            account: id.to_owned(),
            stream,
        })),
        Err(error) => {
            let why = format!("cannot start claude: {error}");
            readings::failed(home, id, &why, now);
            eprintln!("priory daemon: usage probe: {why}");
            Ok(None)
        }
    }
}

/// Whether `status` lacks the fresh reading the picker needs to start a run on another account.
fn unread(status: &Status) -> bool {
    status.reading.is_err() && !matches!(status.verdict, Verdict::Unbilled { .. })
}

/// How long after the last probe a new one may run, if the caps want one: a cap holds while a
/// number waits for a probe, or while `waiting` says work waits to start, a cap holds for want of
/// a fresh reading or every cap that holds is at or past its ceiling. With no cap holding, a
/// number that waits wants one probe after `SLOW`, since it holds nothing. At the ceiling, fresh or
/// not, the probe runs only to see a free reset, so it waits `SLOW`: a live run that redraws an
/// old number keeps the reading fresh, and would otherwise hide a reset for as long as it does.
/// `other` is whether a cap holds main, given for another account the picker may take: while work
/// waits, a window of it with no fresh reading wants a probe whatever its `stale` says, after
/// `EVERY` while main is held and `SLOW` while main has room.
pub(crate) fn due(
    statuses: &[Status],
    other: Option<bool>,
    waiting: impl FnOnce() -> rusqlite::Result<bool>,
) -> rusqlite::Result<Option<Duration>> {
    let holding: Vec<&Status> = statuses
        .iter()
        .filter(|status| matches!(status.verdict, Verdict::Holds { .. }))
        .collect();
    let doubts = |status: &Status| {
        status
            .shown
            .as_ref()
            .is_some_and(|shown| !shown.pending.is_empty())
    };
    if holding.iter().any(|status| doubts(status)) {
        return Ok(Some(EVERY));
    }
    if holding.is_empty() && statuses.iter().any(doubts) {
        return Ok(Some(SLOW));
    }
    let stale = holding
        .iter()
        .any(|status| matches!(status.verdict, Verdict::Holds { stale: true, .. }));
    let high = !holding.is_empty()
        && holding.iter().all(|status| {
            status
                .shown
                .as_ref()
                .is_some_and(|shown| shown.used >= status.today.ceiling)
        });
    let unpicked = other.filter(|_| holding.is_empty() && statuses.iter().any(unread));
    if !(stale || high || unpicked.is_some()) || !waiting()? {
        return Ok(None);
    }
    Ok(Some(if high || unpicked == Some(false) {
        SLOW
    } else {
        EVERY
    }))
}

/// While the probe cannot give a fresh reading, keeps each window's reading in its cap's file as
/// a reading of the snapshot, so a machine fed only by the person's sessions still dates its
/// windows: after a failed probe, until a probe or a run lands, and while a window older than its
/// `max_age` waits for the probe's 10 minutes, as when `max_age` is shorter. `recent` says a probe
/// ran in the last 10 minutes.
pub(crate) fn date(
    home: &Path,
    account: &str,
    files: &[(PlanWindow, Result<Snapshot, String>, Duration)],
    recent: bool,
    now: Timestamp,
) {
    let Some((kept, notes)) = readings::stored(home, account) else {
        return;
    };
    for (window, file, max_age) in files {
        let note = notes.get(window).cloned().unwrap_or_default();
        let stale = note
            .taken
            .is_some_and(|taken| now.as_second() - taken >= max_age.as_secs() as i64);
        if note.failed.is_none() && !(recent && stale) {
            continue;
        }
        let Ok(Snapshot::Plan { at, windows }) = file else {
            continue;
        };
        let Some(reading) = windows.get(window) else {
            continue;
        };
        if let Snapshot::Plan { windows: kept, .. } = &kept
            && let Some(old) = kept.get(window)
            && old.resets_at == reading.resets_at
            && note.doubts(old.used, reading.used, now)
        {
            continue;
        }
        let one = Snapshot::Plan {
            at: *at,
            windows: BTreeMap::from([(*window, *reading)]),
        };
        let _ = readings::keep(home, account, &one, Origin::Snapshot, now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan_usage::{Overrides, parse, status, today};

    const NOW: i64 = 1_798_150_000;

    /// Another account's seven-day status under `stale = "start"` and a ceiling of 40: 10% read
    /// `age` seconds ago, or no reading.
    fn other(age: Option<i64>) -> Status {
        let cap: priory_factory::usage::UsageCap =
            serde_json::from_str(r#"{"ceiling": 40, "stale": "start"}"#).unwrap();
        let now = Timestamp::from_second(NOW).unwrap();
        let snapshot = match age {
            Some(age) => parse(&format!(
                r#"{{"at": {}, "seven_day": {{"used_percentage": 10, "resets_at": {}}}}}"#,
                NOW - age,
                NOW + 86_400
            )),
            None => Err("no reading".to_owned()),
        };
        let window = PlanWindow::SevenDay;
        let today = today(window, &cap, &Overrides::new(), now, &TimeZone::UTC);
        status(window, &cap, today, &snapshot, now, &TimeZone::UTC)
    }

    #[test]
    fn another_account_with_no_fresh_reading_wants_a_probe_under_stale_start_while_work_waits() {
        let (none, stale, fresh) = (other(None), other(Some(3600)), other(Some(60)));
        for status in [&none, &stale, &fresh] {
            assert_eq!(
                status.verdict,
                Verdict::Open,
                "stale = \"start\" holds nothing"
            );
        }
        let due = |status: &Status, other, waits: bool| {
            due(std::slice::from_ref(status), other, || Ok(waits)).unwrap()
        };
        for unread in [&none, &stale] {
            assert_eq!(due(unread, Some(true), true), Some(EVERY), "main is held");
            assert_eq!(due(unread, Some(false), true), Some(SLOW), "main has room");
            assert_eq!(due(unread, Some(true), false), None, "no work waits");
            assert_eq!(due(unread, None, true), None, "main, or pick = \"main\"");
        }
        assert_eq!(due(&fresh, Some(true), true), None);
        assert_eq!(due(&fresh, Some(false), true), None);
    }
}
