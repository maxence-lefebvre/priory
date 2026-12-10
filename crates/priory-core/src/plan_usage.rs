//! Usage caps: new runs wait while the Claude plan's usage reading is at a cap's ceiling, or
//! stale. See `docs/daemon/spend.md#usage-caps`.

pub mod meters;
pub(crate) mod probe;
pub mod readings;

use jiff::Timestamp;
use jiff::tz::TimeZone;
use priory_factory::factory::{Factory, Harness};
use priory_factory::filters;
use priory_factory::usage::{PlanWindow, UsageCap};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

/// How far ahead of this machine's clock a reading's time may be before it is not trusted.
const SKEW: Duration = Duration::from_secs(60);

/// The snapshot file under `$HOME` that a Claude Code status line command writes.
pub const SNAPSHOT: &str = ".cache/over9k/usage/claude.json";

/// One window's reading.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reading {
    pub used: f64,
    pub resets_at: Option<Timestamp>,
}

/// What the snapshot file holds.
#[derive(Debug, Clone, PartialEq)]
pub enum Snapshot {
    /// A plan's windows, read at `at`. A window it has no reading for is absent.
    Plan {
        at: Timestamp,
        windows: BTreeMap<PlanWindow, Reading>,
    },
    /// An account billed by use, which has no plan windows.
    Api,
}

/// Reads a snapshot such as `{"at": 1796224222, "five_hour": null, "seven_day":
/// {"used_percentage": 12, "resets_at": 1796706000}}`. Unknown fields are ignored, and a window
/// that is `null`, missing or without a percent has no reading.
pub fn parse(text: &str) -> Result<Snapshot, String> {
    let value: Value = serde_json::from_str(text).map_err(|error| error.to_string())?;
    let object = value.as_object().ok_or("it is not a JSON object")?;
    if object.get("api").is_some_and(|api| !api.is_null()) {
        return Ok(Snapshot::Api);
    }
    let at = object
        .get("at")
        .and_then(seconds)
        .ok_or("it has no `at` time in Unix seconds")?;
    let windows = [PlanWindow::FiveHour, PlanWindow::SevenDay]
        .into_iter()
        .filter_map(|window| {
            let reading = object.get(window.name())?;
            let used = reading.get("used_percentage")?.as_f64()?;
            let resets_at = reading.get("resets_at").and_then(seconds);
            Some((window, Reading { used, resets_at }))
        })
        .collect();
    Ok(Snapshot::Plan { at, windows })
}

fn seconds(value: &Value) -> Option<Timestamp> {
    let seconds = value.as_f64()?;
    if !seconds.is_finite() || seconds.abs() > i64::MAX as f64 {
        return None;
    }
    Timestamp::from_second(seconds as i64).ok()
}

/// The snapshot in `$HOME`, or why there is none.
fn read() -> Result<Snapshot, String> {
    let home = std::env::var_os("HOME").ok_or("HOME is not set")?;
    let path = PathBuf::from(home).join(SNAPSHOT);
    let shown = format!("~/{SNAPSHOT}");
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(format!("{shown} is missing"));
        }
        Err(error) => return Err(format!("{shown} cannot be read: {error}")),
    };
    parse(&text).map_err(|error| format!("{shown} is not a usage snapshot: {error}"))
}

/// What one cap says about new runs.
#[derive(Debug, PartialEq)]
pub enum Verdict {
    /// New runs may start.
    Open,
    /// New runs wait: `reason` for `priory tasks`, `desk` for `priory desk`. `stale` when for want
    /// of a fresh reading, which the probe can bring.
    Holds {
        reason: String,
        desk: String,
        stale: bool,
    },
    /// The account is billed by use, so the cap holds nothing; `notice` says so, once.
    Unbilled { notice: String },
}

/// The verdict of the cap on `window` at `now`, with times shown in `zone`.
pub fn verdict(
    window: PlanWindow,
    cap: &UsageCap,
    snapshot: &Result<Snapshot, String>,
    now: Timestamp,
    zone: &TimeZone,
) -> Verdict {
    if !cap.applies(now) {
        return Verdict::Open;
    }
    let stale = |reason: String| Verdict::Holds {
        desk: format!("{reason}; new runs wait for a new one"),
        reason,
        stale: true,
    };
    let (at, windows) = match snapshot {
        Err(cause) => return stale(format!("usage cap: no {window} reading: {cause}")),
        Ok(Snapshot::Api) => {
            return Verdict::Unbilled {
                notice: format!(
                    "usage cap: {window} holds nothing: the account is billed by use, with no plan windows"
                ),
            };
        }
        Ok(Snapshot::Plan { at, windows }) => (*at, windows),
    };
    let Some(reading) = windows.get(&window) else {
        return stale(format!("usage cap: no {window} reading"));
    };
    if let Some(why) = too_old(window, reading, at, now, cap.max_age(), zone) {
        return stale(why);
    }
    if reading.used < cap.ceiling {
        return Verdict::Open;
    }
    let reason = format!(
        "usage cap: {window} at {}% of its ceiling of {}%",
        reading.used, cap.ceiling
    );
    let until = match reading.resets_at {
        Some(reset) => format!(
            "the reset on {}",
            reset.to_zoned(zone.clone()).strftime("%a %H:%M")
        ),
        None => "a reading below it".to_owned(),
    };
    Verdict::Holds {
        desk: format!("{reason}; new runs wait for {until}"),
        reason,
        stale: false,
    }
}

/// Why `reading` of `window`, taken at `at`, is not to be trusted at `now`, if it is not: its
/// window reset since, its time is ahead of the clock, or it is older than `max_age`.
fn too_old(
    window: PlanWindow,
    reading: &Reading,
    at: Timestamp,
    now: Timestamp,
    max_age: Duration,
    zone: &TimeZone,
) -> Option<String> {
    if let Some(reset) = reading.resets_at.filter(|reset| *reset <= now) {
        let since = filters::when(reset, now, zone);
        return Some(format!(
            "usage cap: no {window} reading since its reset at {since}"
        ));
    }
    if at.duration_since(now).unsigned_abs() > SKEW && at > now {
        let ahead = filters::when(at, now, zone);
        return Some(format!(
            "usage cap: no {window} reading: its time {ahead} is ahead of this machine's clock"
        ));
    }
    let age = now.duration_since(at).unsigned_abs();
    if now > at && age > max_age {
        let since = filters::when(at, now, zone);
        return Some(format!("usage cap: no {window} reading since {since}"));
    }
    None
}

/// The factory's usage caps, by window.
pub fn caps(factory: &Factory) -> BTreeMap<PlanWindow, UsageCap> {
    factory
        .settings
        .as_ref()
        .and_then(|settings| settings.value.caps.as_ref())
        .map(|caps| caps.usage.clone())
        .unwrap_or_default()
}

/// Each usage cap of the factory with its verdict now, from the newer of the reading Priory's runs
/// or probe gave this machine's account and the snapshot in `$HOME`.
pub fn verdicts(factory: &Factory) -> Vec<(PlanWindow, Verdict)> {
    let caps = caps(factory);
    if caps.is_empty() {
        return Vec::new();
    }
    let snapshot = read();
    let stored = readings::stored(&priory_runtime::runtime::home(), &readings::account()).map(Ok);
    let now = Timestamp::now();
    let zone = TimeZone::system();
    caps.iter()
        .map(|(window, cap)| {
            let source = readings::newest(*window, stored.as_ref(), &snapshot, now);
            (*window, verdict(*window, cap, source, now, &zone))
        })
        .collect()
}

/// Why a usage cap holds a new run of an agent on `harness` now, if one does. Only Claude runs use
/// the plan.
pub fn waits(verdicts: &[(PlanWindow, Verdict)], harness: Option<&Harness>) -> Option<String> {
    if !matches!(harness, Some(Harness::ClaudeCode | Harness::ClaudeCloud)) {
        return None;
    }
    verdicts.iter().find_map(|(_, verdict)| match verdict {
        Verdict::Holds { reason, .. } => Some(format!("waits: {reason}")),
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    const NOW: &str = "2026-12-04T10:00:00Z";

    fn now() -> Timestamp {
        NOW.parse().unwrap()
    }

    fn cap(json: &str) -> UsageCap {
        serde_json::from_str(json).unwrap()
    }

    fn snapshot(used: f64, at_ago: i64, resets_in: i64) -> Result<Snapshot, String> {
        let at = now().as_second() - at_ago;
        let resets = now().as_second() + resets_in;
        parse(&format!(
            r#"{{"at": {at}, "five_hour": null, "seven_day": {{"used_percentage": {used}, "resets_at": {resets}}}, "other": [1]}}"#
        ))
    }

    fn of(cap: &UsageCap, snapshot: &Result<Snapshot, String>) -> Verdict {
        verdict(PlanWindow::SevenDay, cap, snapshot, now(), &TimeZone::UTC)
    }

    fn reason(verdict: Verdict) -> String {
        match verdict {
            Verdict::Holds { reason, .. } => reason,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn plan_usage_holds_at_and_above_the_ceiling_only() {
        let cap = cap(r#"{"ceiling": 40}"#);
        assert_eq!(of(&cap, &snapshot(39.5, 60, 3600)), Verdict::Open);
        assert_eq!(
            of(&cap, &snapshot(40.0, 60, 3600)),
            Verdict::Holds {
                reason: "usage cap: seven_day at 40% of its ceiling of 40%".into(),
                desk: "usage cap: seven_day at 40% of its ceiling of 40%; new runs wait for the reset on Fri 11:00".into(),
                stale: false,
            }
        );
    }

    #[test]
    fn plan_usage_holds_on_a_stale_missing_reset_or_malformed_reading() {
        let cap = cap(r#"{"ceiling": 40, "max_age": "5m"}"#);
        assert_eq!(
            reason(of(&cap, &snapshot(12.0, 301, 3600))),
            "usage cap: no seven_day reading since 09:54"
        );
        assert_eq!(of(&cap, &snapshot(12.0, 299, 3600)), Verdict::Open);
        assert_eq!(
            reason(of(&cap, &snapshot(12.0, 60, -60))),
            "usage cap: no seven_day reading since its reset at 09:59"
        );
        let five_hour = verdict(
            PlanWindow::FiveHour,
            &cap,
            &snapshot(12.0, 60, 3600),
            now(),
            &TimeZone::UTC,
        );
        assert_eq!(reason(five_hour), "usage cap: no five_hour reading");
        let malformed = Err(parse("{").unwrap_err());
        assert!(reason(of(&cap, &malformed)).starts_with("usage cap: no seven_day reading: "));
    }

    #[test]
    fn plan_usage_holds_on_a_reading_stamped_ahead_of_the_clock() {
        let cap = cap(r#"{"ceiling": 40}"#);
        assert_eq!(
            reason(of(&cap, &snapshot(12.0, -3600, 7200))),
            "usage cap: no seven_day reading: its time 11:00 is ahead of this machine's clock"
        );
        assert_eq!(of(&cap, &snapshot(12.0, -60, 7200)), Verdict::Open);
    }

    #[test]
    fn plan_usage_holds_nothing_for_an_account_billed_by_use() {
        let api = parse(r#"{"at": 1796224222, "api": "API"}"#);
        assert!(matches!(
            of(&cap(r#"{"ceiling": 40}"#), &api),
            Verdict::Unbilled { .. }
        ));
    }

    #[test]
    fn plan_usage_holds_only_inside_its_when() {
        // 2026-12-04 is a Friday; the window is weekend days only.
        let weekend =
            cap(r#"{"ceiling": 40, "when": {"days": ["sat", "sun"], "timezone": "UTC"}}"#);
        assert_eq!(of(&weekend, &snapshot(90.0, 60, 3600)), Verdict::Open);
        let weekdays = cap(
            r#"{"ceiling": 40, "when": {"days": ["fri"], "hours": "08:00-18:00", "timezone": "UTC"}}"#,
        );
        assert!(matches!(
            of(&weekdays, &snapshot(90.0, 60, 3600)),
            Verdict::Holds { .. }
        ));
    }

    #[test]
    fn plan_usage_holds_only_claude_runs() {
        let verdicts = vec![(
            PlanWindow::SevenDay,
            of(&cap(r#"{"ceiling": 40}"#), &snapshot(90.0, 60, 3600)),
        )];
        assert!(waits(&verdicts, Some(&Harness::ClaudeCode)).is_some());
        assert!(waits(&verdicts, Some(&Harness::Codex)).is_none());
    }

    proptest! {
        #[test]
        fn plan_usage_parse_never_panics(text in ".{0,200}") {
            let _ = parse(&text);
        }

        #[test]
        fn plan_usage_parse_never_panics_on_mutated_snapshots(
            at in any::<f64>(),
            used in prop_oneof![any::<f64>().prop_map(|n| n.to_string()), Just("null".to_owned()), Just("\"x\"".to_owned())],
            resets in prop_oneof![any::<i64>().prop_map(|n| n.to_string()), Just("[]".to_owned())],
            cut in 0usize..200,
        ) {
            let text = format!(
                r#"{{"at": {at}, "seven_day": {{"used_percentage": {used}, "resets_at": {resets}}}}}"#
            );
            let _ = parse(&text);
            if let Some(head) = text.get(..cut) {
                let _ = parse(head);
            }
        }
    }
}
