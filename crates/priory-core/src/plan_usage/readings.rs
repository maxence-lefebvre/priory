//! Where a usage cap's readings come from besides the snapshot file: Priory's own runs, through
//! their status line, and the probe. The daemon keeps the latest of each account in a file of the
//! snapshot's format. See `docs/daemon/spend.md#where-a-reading-comes-from`.

use super::{Reading, Snapshot, parse};
use jiff::{SignedDuration, Timestamp};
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

/// A run's status line reading: `{"usage": {"session": "...", "reading": {"at": ..., ...}}}`.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Line {
    pub(crate) usage: Sent,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Sent {
    session: String,
    reading: Value,
}

/// The socket line that carries `snapshot`, a reading the run of `session` took.
pub fn line(session: &str, snapshot: &Snapshot) -> Option<String> {
    let reading = to_json(snapshot)?;
    Some(json!({ "usage": { "session": session, "reading": reading } }).to_string())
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
    // The config can hold megabytes, so it is read again only once it changed.
    static KNOWN: Mutex<Option<(PathBuf, SystemTime, String)>> = Mutex::new(None);
    let path = priory_runtime::servers::claude_config();
    let modified = std::fs::metadata(&path).and_then(|file| file.modified());
    let Ok(modified) = modified else {
        return DEFAULT.to_owned();
    };
    let mut known = KNOWN
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some((known_path, at, account)) = known.as_ref()
        && *known_path == path
        && *at == modified
    {
        return account.clone();
    }
    let account = std::fs::read_to_string(&path)
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .and_then(|config| named(&config["oauthAccount"]["accountUuid"]))
        .unwrap_or_else(|| DEFAULT.to_owned());
    *known = Some((path, modified, account.clone()));
    account
}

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

/// The latest reading of `account` that a run or the probe gave, if one did.
pub(crate) fn stored(home: &Path, account: &str) -> Option<Snapshot> {
    let text = std::fs::read_to_string(path(home, account)).ok()?;
    parse(&text).ok()
}

/// Keeps `snapshot` as the latest reading of `account`, unless a newer one is kept already. It
/// refuses a reading dated past `now`, which would hide every later one until the clock caught up.
pub(crate) fn keep(
    home: &Path,
    account: &str,
    snapshot: &Snapshot,
    now: Timestamp,
) -> Result<(), String> {
    let (Snapshot::Plan { at, .. }, Some(value)) = (snapshot, to_json(snapshot)) else {
        return Err("it has no plan window".to_owned());
    };
    if *at > now + SKEW {
        return Err(format!("it is dated {at}, past now ({now})"));
    }
    if let Some(Snapshot::Plan {
        at: kept,
        windows: kept_windows,
    }) = stored(home, account)
    {
        if kept > *at {
            return Ok(());
        }
        lower(snapshot, &kept_windows)?;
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

/// Refuses `snapshot` when it puts a window lower than `kept` does for the same window, the one
/// with the same `resets_at`, so a run cannot lower its own cap's reading. A window with a
/// different or missing `resets_at` may be a new one, so it passes.
fn lower(snapshot: &Snapshot, kept: &BTreeMap<PlanWindow, Reading>) -> Result<(), String> {
    let Snapshot::Plan { windows, .. } = snapshot else {
        return Ok(());
    };
    for (window, reading) in windows {
        if let Some(old) = kept.get(window)
            && reading.resets_at.is_some()
            && reading.resets_at == old.resets_at
            && reading.used < old.used
        {
            return Err(format!(
                "its {window} reading of {}% is below the kept {}% of the same window",
                reading.used, old.used
            ));
        }
    }
    Ok(())
}

/// Keeps the reading a run's status line sent, as a reading of this machine's account, the one
/// the run uses. It refuses a line whose session is no live run that Priory started.
pub(crate) fn sent(
    db: &Connection,
    home: &Path,
    line: &Line,
    now: Timestamp,
) -> rusqlite::Result<Result<(), String>> {
    let live = db
        .query_row(
            "SELECT 1 FROM runs WHERE session = ?1 AND ended IS NULL",
            [&line.usage.session],
            |_| Ok(()),
        )
        .optional()?;
    if live.is_none() {
        return Ok(Err("its session is no live run".to_owned()));
    }
    Ok(parse(&line.usage.reading.to_string())
        .and_then(|snapshot| keep(home, &account(), &snapshot, now)))
}

/// The source a cap on `window` reads: the newer of the kept reading and the snapshot file that
/// has one for `window`, leaving out one dated past `now`, which would win until the clock caught
/// up; else the kept reading, which says the window has none; else the file.
pub(crate) fn newest<'s>(
    window: PlanWindow,
    stored: Option<&'s Result<Snapshot, String>>,
    snapshot: &'s Result<Snapshot, String>,
    now: Timestamp,
) -> &'s Result<Snapshot, String> {
    let with_window = stored
        .into_iter()
        .chain([snapshot])
        .filter_map(|source| match source {
            Ok(Snapshot::Plan { at, windows })
                if windows.contains_key(&window) && *at <= now + SKEW =>
            {
                Some((*at, source))
            }
            _ => None,
        })
        .max_by_key(|(at, _)| *at);
    with_window
        .map(|(_, source)| source)
        .or(stored)
        .unwrap_or(snapshot)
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
        keep(home, "a-1", &reading(200, 41.0), at(1000)).unwrap();
        keep(home, "a-1", &reading(100, 12.0), at(1000)).unwrap();
        keep(home, "b-2", &reading(300, 90.0), at(1000)).unwrap();
        assert_eq!(
            seven_day(&Ok(stored(home, "a-1").unwrap())),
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
        let ahead = keep(home, "a-1", &reading(1_003_600, 0.0), now);
        assert!(ahead.unwrap_err().contains("past now"));
        keep(home, "a-1", &reading(1_000_000, 41.0), now).unwrap();
        assert_eq!(
            seven_day(&Ok(stored(home, "a-1").unwrap())),
            Some((1_000_000, 41.0))
        );
        keep(home, "a-1", &reading(1_000_060, 42.0), now).unwrap();
        assert_eq!(
            seven_day(&Ok(stored(home, "a-1").unwrap())),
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
        keep(home, "a-1", &reading(999_000, 41.0, reset), now).unwrap();
        let lowered = keep(home, "a-1", &reading(999_060, 0.0, reset), now);
        assert!(lowered.unwrap_err().contains("below"));
        assert_eq!(
            seven_day(&Ok(stored(home, "a-1").unwrap())),
            Some((999_000, 41.0))
        );
        keep(home, "a-1", &reading(999_120, 42.0, reset), now).unwrap();
        keep(home, "a-1", &reading(999_180, 3.0, reset + 604_800), now).unwrap();
        assert_eq!(
            seven_day(&Ok(stored(home, "a-1").unwrap())),
            Some((999_180, 3.0))
        );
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
            seven_day(newest(window, Some(&kept), &plan(now + 3600, 0.0), at(now))),
            Some((now, 41.0))
        );
        assert_eq!(
            seven_day(newest(window, Some(&kept), &plan(now + 60, 42.0), at(now))),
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
            seven_day(newest(window, Some(&new), &old, at(1000))),
            Some((200, 12.0))
        );
        assert_eq!(
            seven_day(newest(window, Some(&old), &new, at(1000))),
            Some((200, 12.0))
        );
        let missing = Err("missing".to_owned());
        assert_eq!(
            seven_day(newest(window, Some(&old), &missing, at(1000))),
            Some((100, 50.0))
        );
        assert_eq!(newest(window, None, &missing, at(1000)), &missing);
        let api = Ok(Snapshot::Api);
        assert_eq!(
            seven_day(newest(window, Some(&old), &api, at(1000))),
            Some((100, 50.0))
        );
        let five_hour_only = Ok(Snapshot::Plan {
            at: at(300),
            windows: BTreeMap::new(),
        });
        assert_eq!(
            newest(window, Some(&five_hour_only), &missing, at(1000)),
            &five_hour_only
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
