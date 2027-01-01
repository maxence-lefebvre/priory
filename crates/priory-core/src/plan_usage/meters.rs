//! `GET /api/usage`: each account's plan windows against the factory's usage caps, for the web
//! view's rail meters. See `docs/reference/serve.md#usage`.

use super::kept::Notes;
use super::{Reading, Snapshot, overrides, readings, today, too_old};
use jiff::Timestamp;
use jiff::tz::TimeZone;
use priory_factory::usage::{MAX_AGE, PlanWindow, UsageCap};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

const WINDOWS: [PlanWindow; 2] = [PlanWindow::FiveHour, PlanWindow::SevenDay];

/// What one account's readings come from: its kept reading and the snapshot file. The newer of the
/// two counts for each window, as for the cap.
pub struct Account {
    pub id: String,
    pub stored: Option<Result<Snapshot, String>>,
    pub notes: Notes,
    pub snapshot: Result<Snapshot, String>,
}

/// The body of `GET /api/usage` at `now`: the daemon's account, the one its runs use, from its
/// reading in Priory's `home` and the snapshot file, then each other account of `named`, the
/// runner file's `accounts`, from its reading alone. With other accounts, each carries its `name`.
pub fn read(
    home: &Path,
    caps: &BTreeMap<PlanWindow, UsageCap>,
    named: &BTreeMap<String, String>,
    now: Timestamp,
) -> Value {
    let mut accounts = super::accounts::resolve(named);
    if super::accounts::token().is_some() {
        accounts.truncate(1);
    }
    let read: Vec<(String, Account)> = accounts
        .iter()
        .filter_map(|account| {
            let id = account.readings()?.to_owned();
            let (stored, notes) = match readings::stored(home, &id) {
                Some((stored, notes)) => (Some(Ok(stored)), notes),
                None => (None, Notes::new()),
            };
            let snapshot = match account.main() {
                true => super::read(),
                false => Err(super::OTHER.to_owned()),
            };
            let read = Account {
                stored,
                notes,
                snapshot,
                id,
            };
            Some((account.name.clone(), read))
        })
        .collect();
    let (names, read): (Vec<String>, Vec<Account>) = read.into_iter().unzip();
    let mut body = meters(&read, caps, &overrides::read(home), now);
    if named.is_empty() {
        return body;
    }
    // `meters` leaves out an account with nothing to show, so each entry finds its name by id.
    let by_id: BTreeMap<&str, &str> = read
        .iter()
        .zip(&names)
        .map(|(account, name)| (account.id.as_str(), name.as_str()))
        .collect();
    if let Some(shown) = body["accounts"].as_array_mut() {
        for entry in shown {
            let name = entry["account"]
                .as_str()
                .and_then(|id| by_id.get(id))
                .copied();
            entry["name"] = name.into();
        }
    }
    body
}

/// Each account that has a reading, is billed by use, or has a cap to show, with one entry per
/// window that has a reading or a cap.
pub fn meters(
    accounts: &[Account],
    caps: &BTreeMap<PlanWindow, UsageCap>,
    overrides: &overrides::Overrides,
    now: Timestamp,
) -> Value {
    let shown: Vec<Value> = accounts
        .iter()
        .filter_map(|account| {
            let sources = WINDOWS.map(|window| {
                let stored = account.stored.as_ref();
                let notes = &account.notes;
                let picked = readings::newest(window, stored, notes, &account.snapshot, now);
                (window, picked.source)
            });
            let api = sources
                .iter()
                .all(|(_, source)| matches!(source, Ok(Snapshot::Api)));
            let windows: Vec<Value> = if api {
                Vec::new()
            } else {
                sources
                    .into_iter()
                    .filter_map(|(window, source)| {
                        let cap = caps.get(&window);
                        let ceiling = cap.map(|cap| {
                            today(window, cap, overrides, now, &TimeZone::system()).ceiling
                        });
                        meter(window, &source, cap.zip(ceiling), now)
                    })
                    .collect()
            };
            (api || !windows.is_empty()).then(|| {
                json!({
                    "account": account.id,
                    "api": api,
                    "windows": windows,
                })
            })
        })
        .collect();
    json!({ "accounts": shown })
}

/// One window's meter, or none when it has neither a reading nor a cap.
fn meter(
    window: PlanWindow,
    source: &Result<Snapshot, String>,
    cap: Option<(&UsageCap, f64)>,
    now: Timestamp,
) -> Option<Value> {
    let reading = match source {
        Ok(Snapshot::Plan { at, windows }) => windows.get(&window).map(|reading| (*at, reading)),
        _ => None,
    };
    if reading.is_none() && cap.is_none() {
        return None;
    }
    let max_age = cap.map_or(MAX_AGE, |(cap, _)| cap.max_age());
    let state = match reading {
        None => "none",
        Some((at, reading))
            if too_old(window, reading, at, now, max_age, &TimeZone::UTC).is_some() =>
        {
            "stale"
        }
        Some(_) => "fresh",
    };
    let resets_at = reading.and_then(|(_, reading)| reading.resets_at);
    Some(json!({
        "window": window.name(),
        "used": reading.map(|(_, reading)| reading.used),
        "at": reading.map(|(at, _)| at.to_string()),
        "resets_at": resets_at.map(|reset| reset.to_string()),
        "pace": reading.and_then(|(_, reading)| pace(window, reading, now)),
        "cap": cap.map(|(cap, ceiling)| json!({
            "ceiling": ceiling,
            "when": cap.when.as_ref().map(ToString::to_string),
            "applies": cap.applies(now),
        })),
        "state": state,
    }))
}

/// Where the reading would be at `now` had the window been spent evenly since its last reset, in
/// percent to one decimal. None without a reset time, or once the window has reset.
fn pace(window: PlanWindow, reading: &Reading, now: Timestamp) -> Option<f64> {
    let length = match window {
        PlanWindow::FiveHour => Duration::from_secs(5 * 3600),
        PlanWindow::SevenDay => Duration::from_secs(7 * 24 * 3600),
    };
    let reset = reading.resets_at.filter(|reset| *reset > now)?;
    let left = reset.duration_since(now).as_secs_f64();
    let gone = (1.0 - left / length.as_secs_f64()).clamp(0.0, 1.0);
    Some((gone * 1000.0).round() / 10.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan_usage::parse;

    const NOW: &str = "2026-12-04T10:00:00Z";

    fn now() -> Timestamp {
        NOW.parse().unwrap()
    }

    fn seven_day(used: f64, at_ago: i64, resets_in: i64) -> Result<Snapshot, String> {
        let at = now().as_second() - at_ago;
        let resets = now().as_second() + resets_in;
        parse(&format!(
            r#"{{"at": {at}, "five_hour": null, "seven_day": {{"used_percentage": {used}, "resets_at": {resets}}}}}"#
        ))
    }

    fn account(stored: Option<Result<Snapshot, String>>) -> Account {
        Account {
            id: "a1".to_owned(),
            stored,
            notes: Notes::new(),
            snapshot: Err("missing".to_owned()),
        }
    }

    fn caps(json: &str) -> BTreeMap<PlanWindow, UsageCap> {
        serde_json::from_str(json).unwrap()
    }

    fn windows(stored: Result<Snapshot, String>, caps: &BTreeMap<PlanWindow, UsageCap>) -> Value {
        meters(&[account(Some(stored))], caps, &Default::default(), now())["accounts"][0]["windows"]
            .clone()
    }

    #[test]
    fn plan_usage_meters_show_a_fresh_reading_against_its_cap_and_pace() {
        // Three and a half days left of seven: half the window is gone.
        let caps = caps(r#"{"seven_day": {"ceiling": 60}}"#);
        assert_eq!(
            meters(
                &[account(Some(seven_day(51.0, 60, 302_400)))],
                &caps,
                &Default::default(),
                now()
            ),
            json!({"accounts": [{
                "account": "a1",
                "api": false,
                "windows": [{
                    "window": "seven_day",
                    "used": 51.0,
                    "at": "2026-12-04T09:59:00Z",
                    "resets_at": "2026-12-07T22:00:00Z",
                    "pace": 50.0,
                    "cap": {"ceiling": 60.0, "when": null, "applies": true},
                    "state": "fresh",
                }],
            }]})
        );
    }

    #[test]
    fn plan_usage_meters_mark_a_reading_stale_by_age_and_after_its_reset() {
        let caps = caps(r#"{"seven_day": {"ceiling": 60, "max_age": "5m"}}"#);
        assert_eq!(
            windows(seven_day(12.0, 301, 3600), &caps)[0]["state"],
            "stale"
        );
        assert_eq!(
            windows(seven_day(12.0, 299, 3600), &caps)[0]["state"],
            "fresh"
        );
        let reset = windows(seven_day(12.0, 60, -60), &caps);
        assert_eq!(reset[0]["state"], "stale");
        assert_eq!(reset[0]["pace"], Value::Null);
        // With no cap, a reading is stale past the default of 10 minutes.
        let uncapped = windows(seven_day(12.0, 601, 3600), &BTreeMap::new());
        assert_eq!(uncapped[0]["state"], "stale");
        assert_eq!(uncapped[0]["cap"], Value::Null);
    }

    #[test]
    fn plan_usage_meters_show_a_capped_window_with_no_reading_as_none() {
        let caps = caps(r#"{"five_hour": {"ceiling": 80}}"#);
        assert_eq!(
            windows(seven_day(12.0, 60, 3600), &caps),
            json!([
                {
                    "window": "five_hour", "used": null, "at": null, "resets_at": null,
                    "pace": null, "cap": {"ceiling": 80.0, "when": null, "applies": true},
                    "state": "none",
                },
                {
                    "window": "seven_day", "used": 12.0, "at": "2026-12-04T09:59:00Z",
                    "resets_at": "2026-12-04T11:00:00Z", "pace": 99.4, "cap": null,
                    "state": "fresh",
                },
            ])
        );
        let malformed = Err(parse("{").unwrap_err());
        assert_eq!(windows(malformed, &caps)[0]["state"], "none");
    }

    #[test]
    fn plan_usage_meters_show_an_account_billed_by_use_with_no_windows() {
        let api = parse(r#"{"at": 1796224222, "api": "API"}"#);
        let caps = caps(r#"{"seven_day": {"ceiling": 60}}"#);
        assert_eq!(
            meters(&[account(Some(api))], &caps, &Default::default(), now()),
            json!({"accounts": [{"account": "a1", "api": true, "windows": []}]})
        );
    }

    #[test]
    fn plan_usage_meters_show_a_kept_plan_reading_over_a_snapshot_billed_by_use() {
        let mixed = Account {
            id: "a1".to_owned(),
            stored: Some(seven_day(51.0, 60, 3600)),
            notes: Notes::new(),
            snapshot: parse(r#"{"at": 1796224222, "api": "API"}"#),
        };
        let caps = caps(r#"{"seven_day": {"ceiling": 60}}"#);
        let shown = &meters(&[mixed], &caps, &Default::default(), now())["accounts"][0];
        assert_eq!(shown["api"], false);
        assert_eq!(shown["windows"][0]["used"], 51.0);
        assert_eq!(shown["windows"][0]["state"], "fresh");
    }

    #[test]
    fn plan_usage_meters_say_when_a_cap_does_not_apply_now() {
        // 2026-12-04 is a Friday.
        let caps = caps(
            r#"{"seven_day": {"ceiling": 60, "when": {"days": ["sat", "sun"], "timezone": "UTC"}}}"#,
        );
        assert_eq!(
            windows(seven_day(12.0, 60, 3600), &caps)[0]["cap"],
            json!({"ceiling": 60.0, "when": "sat,sun UTC", "applies": false})
        );
    }

    #[test]
    fn plan_usage_meters_are_empty_with_no_reading_and_no_cap() {
        assert_eq!(
            meters(
                &[account(None)],
                &BTreeMap::new(),
                &Default::default(),
                now()
            ),
            json!({"accounts": []})
        );
        assert_eq!(
            meters(&[], &BTreeMap::new(), &Default::default(), now()),
            json!({"accounts": []})
        );
    }

    #[test]
    fn plan_usage_meters_take_the_newer_of_the_kept_reading_and_the_snapshot() {
        let both = Account {
            id: "a1".to_owned(),
            stored: Some(seven_day(20.0, 300, 3600)),
            notes: Notes::new(),
            snapshot: seven_day(30.0, 60, 3600),
        };
        let shown = meters(&[both], &BTreeMap::new(), &Default::default(), now());
        assert_eq!(shown["accounts"][0]["windows"][0]["used"], 30.0);
    }
}
