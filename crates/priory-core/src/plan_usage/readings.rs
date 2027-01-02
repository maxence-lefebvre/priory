//! Where a usage cap's readings come from besides the snapshot file: Priory's own runs, through
//! their status line, and the probe. The daemon keeps the latest of each account in a file of the
//! snapshot's format. See `docs/daemon/spend.md#where-a-reading-comes-from`.

use super::kept::{self, Counted, Note, Notes, Origin, Pending, Reset, Taken};
use super::{Reading, Snapshot, parse};
use jiff::{SignedDuration, Timestamp};
use priory_factory::factory::folder_path;
use priory_factory::usage::PlanWindow;
use rusqlite::{Connection, OptionalExtension};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::SystemTime;

/// The folder under Priory's home that holds each account's latest reading.
const FOLDER: &str = "usage";

/// The account of a config that names none.
const DEFAULT: &str = "default";

/// How far past now a reading's `at` may be, for clocks that differ a little.
const SKEW: SignedDuration = SignedDuration::from_secs(120);

/// A run's status line reading: `{"usage": {"session": "...", "config_dir": "...", "reading":
/// {"at": ..., ...}}}`, with the `CLAUDE_CONFIG_DIR` it ran under, or none.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Line {
    pub(crate) usage: Sent,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Sent {
    session: String,
    #[serde(default)]
    config_dir: Option<String>,
    reading: Value,
}

/// The socket line that carries `snapshot`, a reading the run of `session` took in the config
/// folder `config_dir`, its `CLAUDE_CONFIG_DIR`.
pub fn line(session: &str, config_dir: Option<&str>, snapshot: &Snapshot) -> Option<String> {
    let reading = to_json(snapshot)?;
    let sent = json!({ "session": session, "config_dir": config_dir, "reading": reading });
    Some(json!({ "usage": sent }).to_string())
}

/// The snapshot file's JSON of a plan reading; none for an account billed by use.
fn to_json(snapshot: &Snapshot) -> Option<Value> {
    let Snapshot::Plan { at, windows } = snapshot else {
        return None;
    };
    let mut value = json!({ "at": at.as_second() });
    for (window, reading) in windows {
        value[window.name()] = json!({
            "used_percentage": reading.used,
            "resets_at": reading.resets_at.map(|reset| reset.as_second()),
        });
    }
    Some(value)
}

/// The reading in a Claude Code status line's input, taken at `at`: its `rate_limits` windows with
/// a `used_percentage`. None when it has no such window, as for an account billed by use.
pub fn status_line(input: &Value, at: Timestamp) -> Option<Snapshot> {
    let limits = input.get("rate_limits")?;
    let windows: BTreeMap<_, _> = [PlanWindow::FiveHour, PlanWindow::SevenDay]
        .into_iter()
        .filter_map(|window| {
            let reading = limits.get(window.name())?;
            let used = reading.get("used_percentage")?.as_f64()?;
            let resets_at = reading.get("resets_at").and_then(super::seconds);
            Some((window, Reading { used, resets_at }))
        })
        .collect();
    (!windows.is_empty()).then_some(Snapshot::Plan { at, windows })
}

/// The reading in the stream of `claude -p --output-format stream-json --verbose`, taken at `at`:
/// each `rate_limit_event`'s `unifiedWindows`, whose `utilization` is a fraction of the window.
pub fn probe_stream(stream: &str, at: Timestamp) -> Option<Snapshot> {
    let mut windows = BTreeMap::new();
    for line in stream.lines() {
        let Ok(event) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        if event.get("type").and_then(Value::as_str) != Some("rate_limit_event") {
            continue;
        }
        let info = &event["rate_limit_info"];
        for window in [PlanWindow::FiveHour, PlanWindow::SevenDay] {
            let unified = &info["unifiedWindows"][window.name()];
            let Some(utilization) = unified["utilization"].as_f64() else {
                continue;
            };
            let own = (info["rateLimitType"].as_str() == Some(window.name()))
                .then(|| info.get("resetsAt"))
                .flatten();
            let resets_at = unified
                .get("resetsAt")
                .or(unified.get("resets_at"))
                .or(own)
                .and_then(super::seconds);
            let used = utilization * 100.0;
            windows.insert(window, Reading { used, resets_at });
        }
    }
    (!windows.is_empty()).then_some(Snapshot::Plan { at, windows })
}

/// The Claude account of this machine's config, `$CLAUDE_CONFIG_DIR/.claude.json` or else
/// `~/.claude.json`: its `oauthAccount.accountUuid`, or `default` when it names none.
pub fn account() -> String {
    identity(&priory_runtime::servers::claude_config()).unwrap_or_else(|| DEFAULT.to_owned())
}

/// The `oauthAccount.accountUuid` of the Claude config file `path`, if it names one.
pub fn identity(path: &Path) -> Option<String> {
    config(path)?.0
}

/// Whether the Claude config file `path` says Claude Code's first start finished, by
/// `hasCompletedOnboarding`. Before it, an interactive start asks for a theme, where a run in tmux
/// would wait for a person.
pub fn onboarded(path: &Path) -> bool {
    config(path).is_some_and(|(_, onboarded)| onboarded)
}

/// The account id and the first start's end that the Claude config file `path` gives.
fn config(path: &Path) -> Option<(Option<String>, bool)> {
    // The config can hold megabytes, so it is read again only once it changed.
    type Known = BTreeMap<PathBuf, (SystemTime, (Option<String>, bool))>;
    static KNOWN: Mutex<Known> = Mutex::new(BTreeMap::new());
    let modified = std::fs::metadata(path)
        .and_then(|file| file.modified())
        .ok()?;
    let mut known = KNOWN
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some((at, read)) = known.get(path)
        && *at == modified
    {
        return Some(read.clone());
    }
    let config = std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .unwrap_or_default();
    let read = (
        named(&config["oauthAccount"]["accountUuid"]),
        config[ONBOARDED] == Value::Bool(true),
    );
    known.insert(path.to_owned(), (modified, read.clone()));
    Some(read)
}

/// The key of a Claude config file that says Claude Code's first start finished.
pub const ONBOARDED: &str = "hasCompletedOnboarding";

/// An account id fit for a file name.
fn named(value: &Value) -> Option<String> {
    let id = value.as_str()?;
    let fits = !id.is_empty()
        && id.len() <= 64
        && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    fits.then(|| id.to_owned())
}

fn path(home: &Path, account: &str) -> PathBuf {
    home.join(FOLDER).join(format!("{account}.json"))
}

/// The latest reading of `account` that a run or the probe gave, if one did, with its notes.
pub(crate) fn stored(home: &Path, account: &str) -> Option<(Snapshot, Notes)> {
    let text = std::fs::read_to_string(path(home, account)).ok()?;
    let snapshot = parse(&text).ok()?;
    let value: Value = serde_json::from_str(&text).ok()?;
    let notes = [PlanWindow::FiveHour, PlanWindow::SevenDay]
        .into_iter()
        .filter_map(|window| {
            let note = serde_json::from_value::<Note>(value.get(window.name())?.clone()).ok()?;
            Some((window, note))
        })
        .collect();
    Some((snapshot, notes))
}

fn write(home: &Path, account: &str, snapshot: &Snapshot, notes: &Notes) -> Result<(), String> {
    let mut value = to_json(snapshot).ok_or("it has no plan window")?;
    for (window, note) in notes {
        let (Some(object), Ok(Value::Object(note))) = (
            value.get_mut(window.name()).and_then(Value::as_object_mut),
            serde_json::to_value(note),
        ) else {
            continue;
        };
        object.extend(note);
    }
    let file = path(home, account);
    let folder = file.parent().expect("the file is in a folder");
    let written = std::fs::create_dir_all(folder).and_then(|()| {
        let partial = folder.join(format!(".{account}.{}", std::process::id()));
        std::fs::write(&partial, value.to_string())?;
        std::fs::rename(&partial, &file)
    });
    written.map_err(|error| format!("{}: {error}", file.display()))
}

/// Keeps each window of `snapshot`, read by `origin`, as the latest reading of `account`, unless
/// a newer one is kept already. It refuses a reading dated past `now`, which would hide every
/// later one until the clock caught up, a window whose `resets_at` passed, and a window that
/// `kept::take` refuses.
pub(crate) fn keep(
    home: &Path,
    account: &str,
    snapshot: &Snapshot,
    origin: Origin,
    now: Timestamp,
) -> Result<(), String> {
    let Snapshot::Plan { at, windows } = snapshot else {
        return Err("it has no plan window".to_owned());
    };
    if windows.is_empty() {
        return Err("it has no plan window".to_owned());
    }
    if *at > now + SKEW {
        return Err(format!("it is dated {at}, past now ({now})"));
    }
    let (mut kept_at, mut kept, mut notes) = match stored(home, account) {
        Some((Snapshot::Plan { at: kept_at, .. }, _)) if kept_at > *at => return Ok(()),
        Some((Snapshot::Plan { at, windows }, notes)) => (at, windows, notes),
        _ => (*at, BTreeMap::new(), Notes::new()),
    };
    let mut refused = Vec::new();
    for (window, reading) in windows {
        if let Some(reset) = reading.resets_at.filter(|reset| *reset <= now) {
            refused.push(format!("its {window} window reset at {reset}"));
            continue;
        }
        let note = notes.get(window).cloned().unwrap_or_default();
        let old = kept.get(window).map(|old| (old, &note));
        match kept::take(*window, old, reading, origin, *at) {
            Taken::Kept(note) => {
                kept.insert(*window, *reading);
                notes.insert(*window, note);
                kept_at = *at;
            }
            Taken::Refused(note, why) => {
                notes.insert(*window, note);
                refused.push(why);
            }
        }
    }
    let windows = kept;
    write(
        home,
        account,
        &Snapshot::Plan {
            at: kept_at,
            windows,
        },
        &notes,
    )?;
    match refused.is_empty() {
        true => Ok(()),
        false => Err(refused.join("; ")),
    }
}

/// Adds each of `pending`, numbers a file showed for `window`, to those that wait for the probe of
/// `account`, so the next probe refutes the ones it does not confirm.
pub(crate) fn ask(home: &Path, account: &str, window: PlanWindow, pending: &[Pending]) {
    let Some((snapshot, mut notes)) = stored(home, account) else {
        return;
    };
    let note = notes.entry(window).or_default();
    let mut asked = false;
    for pending in pending {
        asked |= note.ask(pending.used, pending.from);
    }
    if asked && let Err(error) = write(home, account, &snapshot, &notes) {
        eprintln!("priory daemon: usage reading: {error}");
    }
}

/// Records that the probe of `account` failed at `now` for `why`, so the snapshot counts as a run
/// until a probe or a run lands. It keeps the time of the first failure in a row.
pub(crate) fn failed(home: &Path, account: &str, why: &str, now: Timestamp) {
    let Some((snapshot, mut notes)) = stored(home, account) else {
        return;
    };
    let Snapshot::Plan { windows, .. } = &snapshot else {
        return;
    };
    for window in windows.keys() {
        let note = notes.entry(*window).or_default();
        let since = note
            .failed
            .as_ref()
            .map_or(now.as_second(), |failed| failed.since);
        note.failed = Some(kept::Failed {
            since,
            why: why.to_owned(),
        });
    }
    if let Err(error) = write(home, account, &snapshot, &notes) {
        eprintln!("priory daemon: usage reading: {error}");
    }
}

/// Keeps the reading a run's status line sent, as a reading of the account the run uses. It
/// refuses a line whose session is no live run that Priory started, and one from another folder
/// than its account's.
pub(crate) fn sent(
    db: &Connection,
    home: &Path,
    line: &Line,
    now: Timestamp,
) -> rusqlite::Result<Result<(), String>> {
    let live: Option<(Option<String>, Option<String>)> = db
        .query_row(
            "SELECT run_accounts.name, run_accounts.identity
             FROM runs LEFT JOIN run_accounts ON run_accounts.run = runs.id
             WHERE runs.session = ?1 AND runs.ended IS NULL ORDER BY runs.id DESC LIMIT 1",
            [&line.usage.session],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((name, recorded)) = live else {
        return Ok(Err("its session is no live run".to_owned()));
    };
    let main = super::accounts::Daemon::own().main_folder();
    let from = line
        .usage
        .config_dir
        .as_deref()
        .filter(|dir| !dir.is_empty());
    let from = from.unwrap_or("~/.claude");
    if let Some(name) = name {
        let signed = identity(&folder_path(from).join(".claude.json"));
        let Some(identity) = recorded.filter(|recorded| signed.as_ref() == Some(recorded)) else {
            return Ok(Err(format!(
                "it comes from {from}, which is not signed in to the account of {name}"
            )));
        };
        return Ok(parse(&line.usage.reading.to_string())
            .and_then(|snapshot| keep(home, &identity, &snapshot, Origin::Run, now)));
    }
    if folder_path(from) != folder_path(&main) {
        return Ok(Err(format!(
            "it comes from {from}, not the main account's folder, {main}"
        )));
    }
    Ok(parse(&line.usage.reading.to_string())
        .and_then(|snapshot| keep(home, &account(), &snapshot, Origin::Run, now)))
}

/// Where the reading a cap counts came from, for `priory budget`.
#[derive(Debug, Clone, PartialEq)]
pub struct Shown {
    pub origin: Option<Origin>,
    /// When its source read it.
    pub taken: Timestamp,
    pub reset: Option<Reset>,
    /// The numbers that wait for a probe.
    pub pending: Vec<Pending>,
    /// The number that counts, however old.
    pub used: f64,
    /// Since when the probe fails, and why.
    pub failed: Option<kept::Failed>,
}

/// The source a cap on `window` reads, and where its reading came from.
#[derive(Debug, Clone, PartialEq)]
pub struct Picked {
    pub source: Result<Snapshot, String>,
    pub shown: Option<Shown>,
}

/// `window`'s reading in `source` and its time, unless it is dated past `now`.
fn plan(
    window: PlanWindow,
    source: &Result<Snapshot, String>,
    now: Timestamp,
) -> Option<(Timestamp, Reading)> {
    match source {
        Ok(Snapshot::Plan { at, windows }) if *at <= now + SKEW => windows
            .get(&window)
            .filter(|reading| reading.resets_at.is_none_or(|reset| reset > now))
            .map(|reading| (*at, *reading)),
        _ => None,
    }
}

/// The source a cap on `window` reads, from the kept reading, dated by its window's own time, and
/// the snapshot file. Of one window, with the same `resets_at`, `kept::count` says which counts. Else the newer of the two that has a reading of `window` counts, leaving out
/// one dated past `now`, which would win until the clock caught up; else the kept reading, which
/// says the window has none; else the file.
pub(crate) fn newest(
    window: PlanWindow,
    stored: Option<&Result<Snapshot, String>>,
    notes: &Notes,
    snapshot: &Result<Snapshot, String>,
    now: Timestamp,
) -> Picked {
    let note = notes.get(&window).cloned().unwrap_or_default();
    let taken = note
        .taken
        .and_then(|second| Timestamp::from_second(second).ok());
    let ours = stored
        .and_then(|stored| plan(window, stored, now))
        .map(|(at, reading)| (taken.unwrap_or(at), reading));
    let file = plan(window, snapshot, now);
    let shown = |origin, taken, reset, pending, used| {
        Some(Shown {
            origin,
            taken,
            reset,
            pending,
            used,
            failed: note.failed.clone(),
        })
    };
    let from_kept = |(at, reading): (Timestamp, Reading)| Picked {
        source: Ok(Snapshot::Plan {
            at,
            windows: BTreeMap::from([(window, reading)]),
        }),
        shown: shown(
            note.source,
            at,
            note.reset,
            note.pending.clone(),
            reading.used,
        ),
    };
    let from_file = |(at, reading): (Timestamp, Reading)| Picked {
        source: snapshot.clone(),
        shown: shown(Some(Origin::Snapshot), at, None, Vec::new(), reading.used),
    };
    match (ours, file) {
        (Some((kept_at, kept)), Some((file_at, file))) => {
            let Some(counted) = kept::count((kept_at, &kept), &note, (file_at, &file), now) else {
                return match file_at >= kept_at {
                    true => from_file((file_at, file)),
                    false => from_kept((kept_at, kept)),
                };
            };
            let Counted {
                at,
                reading,
                origin,
                taken,
                doubted,
            } = counted;
            let mut pending = note.pending.clone();
            if doubted && !pending.iter().any(|old| (old.used - file.used).abs() < 0.5) {
                pending.push(Pending {
                    used: file.used,
                    from: Origin::Snapshot,
                });
            }
            Picked {
                source: Ok(Snapshot::Plan {
                    at,
                    windows: BTreeMap::from([(window, reading)]),
                }),
                shown: shown(origin, taken, note.reset, pending, reading.used),
            }
        }
        (Some(ours), None) => from_kept(ours),
        (None, Some(file)) => from_file(file),
        (None, None) => Picked {
            source: stored.unwrap_or(snapshot).clone(),
            shown: None,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn at(second: i64) -> Timestamp {
        Timestamp::from_second(second).unwrap()
    }

    fn seven_day(snapshot: &Result<Snapshot, String>) -> Option<(i64, f64)> {
        match snapshot {
            Ok(Snapshot::Plan { at, windows }) => windows
                .get(&PlanWindow::SevenDay)
                .map(|reading| (at.as_second(), reading.used)),
            _ => None,
        }
    }

    #[test]
    fn plan_usage_reads_a_status_line_and_skips_a_null_or_missing_window() {
        let input = json!({
            "session_id": "s",
            "rate_limits": {
                "five_hour": null,
                "seven_day": { "used_percentage": 41, "resets_at": 1796706000, "x": 1 },
                "other": {}
            }
        });
        let Some(Snapshot::Plan { at: taken, windows }) = status_line(&input, at(100)) else {
            panic!("no reading");
        };
        assert_eq!(taken, at(100));
        assert_eq!(
            windows.into_iter().collect::<Vec<_>>(),
            [(
                PlanWindow::SevenDay,
                Reading {
                    used: 41.0,
                    resets_at: Some(at(1796706000))
                }
            )]
        );
        assert_eq!(status_line(&json!({ "session_id": "s" }), at(100)), None);
        let empty = json!({ "rate_limits": { "five_hour": null, "seven_day": null } });
        assert_eq!(status_line(&empty, at(100)), None);
    }

    #[test]
    fn plan_usage_reads_a_probe_stream_rate_limit_event() {
        let stream = [
            r#"{"type":"system","subtype":"init","tools":[]}"#,
            "not json",
            r#"{"type":"rate_limit_event","rate_limit_info":{"rateLimitType":"seven_day","resetsAt":1796706000,"status":"allowed","unifiedWindows":{"seven_day":{"utilization":0.12},"five_hour":{"utilization":null}}}}"#,
            r#"{"type":"result","subtype":"success"}"#,
        ]
        .join("\n");
        let snapshot = probe_stream(&stream, at(100));
        let Some(Snapshot::Plan { windows, .. }) = &snapshot else {
            panic!("no reading: {snapshot:?}");
        };
        let reading = windows[&PlanWindow::SevenDay];
        assert!((reading.used - 12.0).abs() < 1e-9, "{reading:?}");
        assert_eq!(reading.resets_at, Some(at(1796706000)));
        assert!(!windows.contains_key(&PlanWindow::FiveHour));
        assert_eq!(probe_stream(r#"{"type":"result"}"#, at(100)), None);
    }

    #[test]
    fn plan_usage_keeps_the_newest_reading_of_each_account_apart() {
        let home = std::env::temp_dir().join(format!("priory-usage-{}", uuid::Uuid::new_v4()));
        let home = home.as_path();
        let reading = |second, used| {
            let input = json!({ "rate_limits": { "seven_day": { "used_percentage": used } } });
            status_line(&input, at(second)).unwrap()
        };
        keep(home, "a-1", &reading(200, 41.0), Origin::Run, at(1000)).unwrap();
        keep(home, "a-1", &reading(100, 12.0), Origin::Run, at(1000)).unwrap();
        keep(home, "b-2", &reading(300, 90.0), Origin::Run, at(1000)).unwrap();
        assert_eq!(
            seven_day(&Ok(stored(home, "a-1").unwrap().0)),
            Some((200, 41.0))
        );
        assert!(stored(home, "c-3").is_none());
        let _ = std::fs::remove_dir_all(home);
    }

    #[test]
    fn plan_usage_refuses_a_reading_dated_past_now_so_later_readings_still_land() {
        let home = std::env::temp_dir().join(format!("priory-usage-{}", uuid::Uuid::new_v4()));
        let home = home.as_path();
        let reading = |second, used| {
            let input = json!({ "rate_limits": { "seven_day": { "used_percentage": used } } });
            status_line(&input, at(second)).unwrap()
        };
        let now = at(1_000_000);
        let ahead = keep(home, "a-1", &reading(1_003_600, 0.0), Origin::Run, now);
        assert!(ahead.unwrap_err().contains("past now"));
        keep(home, "a-1", &reading(1_000_000, 41.0), Origin::Run, now).unwrap();
        assert_eq!(
            seven_day(&Ok(stored(home, "a-1").unwrap().0)),
            Some((1_000_000, 41.0))
        );
        keep(home, "a-1", &reading(1_000_060, 42.0), Origin::Run, now).unwrap();
        assert_eq!(
            seven_day(&Ok(stored(home, "a-1").unwrap().0)),
            Some((1_000_060, 42.0))
        );
        let _ = std::fs::remove_dir_all(home);
    }

    #[test]
    fn plan_usage_refuses_a_lower_reading_for_the_same_window_and_takes_a_new_window() {
        let home = std::env::temp_dir().join(format!("priory-usage-{}", uuid::Uuid::new_v4()));
        let home = home.as_path();
        let reading = |second, used, resets: i64| {
            let input = json!({ "rate_limits": { "seven_day": {
                "used_percentage": used, "resets_at": resets } } });
            status_line(&input, at(second)).unwrap()
        };
        let now = at(1_000_000);
        let reset = 1_500_000;
        keep(
            home,
            "a-1",
            &reading(999_000, 41.0, reset),
            Origin::Run,
            now,
        )
        .unwrap();
        let lowered = keep(home, "a-1", &reading(999_060, 0.0, reset), Origin::Run, now);
        assert!(lowered.unwrap_err().contains("below"));
        assert_eq!(
            seven_day(&Ok(stored(home, "a-1").unwrap().0)),
            Some((999_000, 41.0))
        );
        keep(
            home,
            "a-1",
            &reading(999_120, 42.0, reset),
            Origin::Run,
            now,
        )
        .unwrap();
        keep(
            home,
            "a-1",
            &reading(999_180, 3.0, reset + 604_800),
            Origin::Run,
            now,
        )
        .unwrap();
        assert_eq!(
            seven_day(&Ok(stored(home, "a-1").unwrap().0)),
            Some((999_180, 3.0))
        );
        let _ = std::fs::remove_dir_all(home);
    }

    #[test]
    fn plan_usage_keeps_the_probe_s_reset_and_dates_an_old_session_s_number_by_the_probe() {
        let home = std::env::temp_dir().join(format!("priory-usage-{}", uuid::Uuid::new_v4()));
        let home = home.as_path();
        let reset = 1_798_520_400;
        let reading = |second, used: f64| {
            let input = json!({ "rate_limits": { "seven_day": {
                "used_percentage": used, "resets_at": reset } } });
            status_line(&input, at(second)).unwrap()
        };
        let now = at(1_798_150_000);
        keep(home, "a-1", &reading(1_798_149_000, 64.0), Origin::Run, now).unwrap();
        let probe = r#"{"type":"rate_limit_event","rate_limit_info":{"rateLimitType":"seven_day","resetsAt":1798520400,"unifiedWindows":{"seven_day":{"utilization":0}}}}"#;
        let probed = probe_stream(probe, at(1_798_149_600)).unwrap();
        keep(home, "a-1", &probed, Origin::Probe, now).unwrap();
        let (kept, notes) = stored(home, "a-1").unwrap();
        let kept = Ok(kept);
        assert_eq!(seven_day(&kept), Some((1_798_149_600, 0.0)));
        let old_session = Ok(reading(1_798_149_900, 60.0));
        let picked = newest(PlanWindow::SevenDay, Some(&kept), &notes, &old_session, now);
        assert_eq!(seven_day(&picked.source), Some((1_798_149_600, 60.0)));
        let shown = picked.shown.unwrap();
        assert_eq!(shown.origin, Some(Origin::Snapshot));
        assert_eq!(
            shown.reset.map(|reset| (reset.from, reset.to)),
            Some((64.0, 0.0))
        );
        assert_eq!(shown.pending.len(), 1);
        let _ = std::fs::remove_dir_all(home);
    }

    #[test]
    fn plan_usage_reads_past_a_snapshot_file_dated_ahead_of_now() {
        let plan = |second, used| -> Result<Snapshot, String> {
            let input = json!({ "rate_limits": { "seven_day": { "used_percentage": used } } });
            Ok(status_line(&input, at(second)).unwrap())
        };
        let window = PlanWindow::SevenDay;
        let now = 1_000_000;
        let kept = plan(now, 41.0);
        assert_eq!(
            seven_day(
                &newest(
                    window,
                    Some(&kept),
                    &Notes::new(),
                    &plan(now + 3600, 0.0),
                    at(now)
                )
                .source
            ),
            Some((now, 41.0))
        );
        assert_eq!(
            seven_day(
                &newest(
                    window,
                    Some(&kept),
                    &Notes::new(),
                    &plan(now + 60, 42.0),
                    at(now)
                )
                .source
            ),
            Some((now + 60, 42.0))
        );
    }

    #[test]
    fn plan_usage_reads_the_newer_of_the_kept_reading_and_the_snapshot_file() {
        let plan = |second, used| -> Result<Snapshot, String> {
            let input = json!({ "rate_limits": { "seven_day": { "used_percentage": used } } });
            Ok(status_line(&input, at(second)).unwrap())
        };
        let window = PlanWindow::SevenDay;
        let (old, new) = (plan(100, 50.0), plan(200, 12.0));
        assert_eq!(
            seven_day(&newest(window, Some(&new), &Notes::new(), &old, at(1000)).source),
            Some((200, 12.0))
        );
        assert_eq!(
            seven_day(&newest(window, Some(&old), &Notes::new(), &new, at(1000)).source),
            Some((200, 12.0))
        );
        let missing = Err("missing".to_owned());
        assert_eq!(
            seven_day(&newest(window, Some(&old), &Notes::new(), &missing, at(1000)).source),
            Some((100, 50.0))
        );
        assert_eq!(
            newest(window, None, &Notes::new(), &missing, at(1000)).source,
            missing
        );
        let api = Ok(Snapshot::Api);
        assert_eq!(
            seven_day(&newest(window, Some(&old), &Notes::new(), &api, at(1000)).source),
            Some((100, 50.0))
        );
        let five_hour_only = Ok(Snapshot::Plan {
            at: at(300),
            windows: BTreeMap::new(),
        });
        assert_eq!(
            newest(
                window,
                Some(&five_hour_only),
                &Notes::new(),
                &missing,
                at(1000)
            )
            .source,
            five_hour_only
        );
    }

    proptest! {
        #[test]
        fn plan_usage_status_line_and_probe_stream_never_panic(text in ".{0,300}") {
            if let Ok(value) = serde_json::from_str::<Value>(&text) {
                let _ = status_line(&value, at(0));
            }
            let _ = probe_stream(&text, at(0));
        }

        #[test]
        fn plan_usage_status_line_and_probe_stream_never_panic_on_mutated_input(
            used in prop_oneof![any::<f64>().prop_map(|n| n.to_string()), Just("null".to_owned()), Just("\"x\"".to_owned())],
            resets in prop_oneof![any::<i64>().prop_map(|n| n.to_string()), any::<f64>().prop_map(|n| n.to_string()), Just("[]".to_owned())],
            cut in 0usize..300,
        ) {
            let status = format!(
                r#"{{"rate_limits": {{"seven_day": {{"used_percentage": {used}, "resets_at": {resets}}}}}}}"#
            );
            let stream = format!(
                r#"{{"type":"rate_limit_event","rate_limit_info":{{"rateLimitType":"seven_day","resetsAt":{resets},"unifiedWindows":{{"seven_day":{{"utilization":{used}}}}}}}}}"#
            );
            for text in [&status, &stream] {
                for text in [text.as_str(), text.get(..cut).unwrap_or(text)] {
                    if let Ok(value) = serde_json::from_str::<Value>(text) {
                        let _ = status_line(&value, at(0));
                    }
                    let _ = probe_stream(text, at(0));
                }
            }
        }
    }
}
