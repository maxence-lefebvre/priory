//! Usage caps: new runs wait while the Claude plan's usage reading is at a cap's ceiling, or
//! stale. See `docs/daemon/spend.md#usage-caps`.

pub mod accounts;
pub mod folders;
pub mod kept;
pub mod meters;
pub mod overrides;
pub mod pick;
pub(crate) mod probe;
pub mod readings;
pub mod skips;
#[cfg(test)]
mod review_tests;

use jiff::Timestamp;
use jiff::tz::TimeZone;
use overrides::Overrides;
use priory_factory::factory::{Factory, Harness};
use priory_factory::filters;
use priory_factory::usage::{Ceiling, Field, PlanWindow, Source, Stale, UsageCap};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// How far ahead of this machine's clock a reading's time may be before it is not trusted.
const SKEW: Duration = Duration::from_secs(60);

/// A time above this many seconds, past the year 5000, is read as milliseconds.
const MILLIS: f64 = 1e11;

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
            let used = number(reading.get("used_percentage")?)?;
            let resets_at = reading.get("resets_at").and_then(seconds);
            Some((window, Reading { used, resets_at }))
        })
        .collect();
    Ok(Snapshot::Plan { at, windows })
}

/// A finite JSON number, or a string that holds one.
fn number(value: &Value) -> Option<f64> {
    let number = match value {
        Value::Number(number) => number.as_f64()?,
        Value::String(text) => text.trim().parse().ok()?,
        _ => return None,
    };
    number.is_finite().then_some(number)
}

/// A time in Unix seconds, or in milliseconds when it is above `MILLIS`.
fn seconds(value: &Value) -> Option<Timestamp> {
    let mut seconds = number(value)?;
    if seconds.abs() > MILLIS {
        seconds /= 1000.0;
    }
    if seconds.abs() > i64::MAX as f64 {
        return None;
    }
    Timestamp::from_second(seconds as i64).ok()
}

/// `field` of `document` read by `read`: none when it is absent or null, an error that names
/// `file` and the field when it holds something else than `what`.
fn field<T>(
    document: &Value,
    file: &str,
    field: &Field,
    what: &str,
    read: impl Fn(&Value) -> Option<T>,
) -> Result<Option<T>, String> {
    match field.read(document) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => read(value)
            .map(Some)
            .ok_or_else(|| format!("{file}: {field} is not {what}: {value}")),
    }
}

/// The text of `path`, shown as `shown`, or why there is none.
fn text(path: &Path, shown: &str) -> Result<String, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(text),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            Err(format!("{shown} is missing"))
        }
        Err(error) => Err(format!("{shown} cannot be read: {error}")),
    }
}

/// The snapshot in `$HOME`, or why there is none.
fn read() -> Result<Snapshot, String> {
    let home = std::env::var_os("HOME").ok_or("HOME is not set")?;
    let shown = format!("~/{SNAPSHOT}");
    let text = text(&PathBuf::from(home).join(SNAPSHOT), &shown)?;
    let snapshot =
        parse(&text).map_err(|error| format!("{shown} is not a usage snapshot: {error}"))?;
    let home = priory_runtime::runtime::home();
    let main = accounts::recorded(&home).unwrap_or_else(accounts::Daemon::own);
    let others = accounts::recorded_folders(&home);
    match folders::not_main(&text, &main.main_folder(), &others) {
        Some(why) => Err(format!("{shown} {why}")),
        None => Ok(snapshot),
    }
}

/// `window`'s reading from a cap's own `source` file, or why there is none.
fn read_source(source: &Source, window: PlanWindow) -> Result<Snapshot, String> {
    let shown = &source.file;
    let path = match shown.strip_prefix("~/") {
        Some(rest) => PathBuf::from(std::env::var_os("HOME").ok_or("HOME is not set")?).join(rest),
        None => PathBuf::from(shown),
    };
    let document: Value = serde_json::from_str(&text(&path, shown)?)
        .map_err(|error| format!("{shown} is not JSON: {error}"))?;
    const TIME: &str = "a time in Unix seconds or milliseconds";
    let at = field(&document, shown, &source.at, TIME, seconds)?
        .ok_or_else(|| format!("{shown} has no {} time in Unix seconds", source.at))?;
    let resets_at = match &source.resets {
        Some(resets) => field(&document, shown, resets, TIME, seconds)?,
        None => None,
    };
    let windows = field(&document, shown, &source.used, "a percent", number)?
        .map(|used| (window, Reading { used, resets_at }))
        .into_iter()
        .collect();
    Ok(Snapshot::Plan { at, windows })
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

/// A cap's ceiling for the budget day of a moment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Today {
    pub ceiling: f64,
    /// The end of the `priory budget set` override that gave the ceiling, if one did.
    pub set_until: Option<Timestamp>,
    /// When the next budget day starts.
    pub next_day: Timestamp,
}

/// `cap`'s ceiling on `window` at `now`: an override that has not ended, else the cap's own for
/// the budget day, read in `zone`.
pub fn today(
    window: PlanWindow,
    cap: &UsageCap,
    overrides: &Overrides,
    now: Timestamp,
    zone: &TimeZone,
) -> Today {
    let (day, next_day) = cap.day(now, zone);
    match overrides.get(&window).filter(|set| set.until > now) {
        Some(set) => Today {
            ceiling: set.ceiling,
            set_until: Some(set.until),
            next_day,
        },
        None => Today {
            ceiling: cap.ceiling.on(day),
            set_until: None,
            next_day,
        },
    }
}

/// One cap at one moment: today's ceiling, the fresh reading or why there is none, and the verdict.
#[derive(Debug, PartialEq)]
pub struct Status {
    pub window: PlanWindow,
    pub today: Today,
    /// The fresh reading and its time, or why there is none.
    pub reading: Result<(Timestamp, Reading), String>,
    pub verdict: Verdict,
    /// Why new runs start with no fresh reading, when they do: the cap's `stale = "start"`.
    pub starts: Option<String>,
    /// Where the reading came from, a reset the probe saw, and the numbers that wait for a probe.
    pub shown: Option<readings::Shown>,
}

impl Status {
    /// The status as `priory budget --json` and `/api/queue`'s `usage_caps` give it.
    pub fn json(&self) -> Value {
        let reading = self.reading.as_ref().ok();
        let line = match (&self.verdict, &self.reading) {
            (Verdict::Holds { desk, .. }, _) => Some(desk.clone()),
            (Verdict::Unbilled { notice }, _) => Some(notice.clone()),
            (Verdict::Open, Err(why)) => Some(format!(
                "{why}; {}",
                self.starts.as_deref().unwrap_or("new runs start")
            )),
            (Verdict::Open, Ok(_)) => None,
        };
        let shown = self.shown.as_ref();
        serde_json::json!({
            "window": self.window.name(),
            "source": shown.and_then(|shown| shown.origin).map(kept::Origin::name),
            "taken": shown.map(|shown| shown.taken.to_string()),
            "reset": shown.and_then(|shown| shown.reset),
            "pending": shown.map(|shown| shown.pending.clone()).unwrap_or_default(),
            "ceiling": self.today.ceiling,
            "set_until": self.today.set_until.map(|until| until.to_string()),
            "next_day": self.today.next_day.to_string(),
            "used": reading.map(|(_, reading)| reading.used),
            "at": reading.map(|(at, _)| at.to_string()),
            "fresh": reading.is_some(),
            "holds": matches!(self.verdict, Verdict::Holds { .. }),
            "line": line,
        })
    }
}

/// The status of the cap on `window` at `now`, with today's ceiling `today` and times shown in
/// `zone`.
pub fn status(
    window: PlanWindow,
    cap: &UsageCap,
    today: Today,
    snapshot: &Result<Snapshot, String>,
    now: Timestamp,
    zone: &TimeZone,
) -> Status {
    let reading = fresh(window, cap, snapshot, now, zone);
    let verdict = verdict(window, cap, &today, snapshot, &reading, now, zone);
    let starts = match (&verdict, &reading, cap.stale) {
        (Verdict::Open, Err(_), Stale::Start) if cap.applies(now) => {
            Some(match last(window, snapshot, now) {
                Some(last) => format!(
                    "new runs start, since stale = \"start\" counts the last reading, {}%, which is below the ceiling",
                    last.used
                ),
                None => "new runs start, since stale = \"start\" holds nothing with no reading"
                    .to_owned(),
            })
        }
        _ => None,
    };
    Status {
        window,
        today,
        reading,
        verdict,
        starts,
        shown: None,
    }
}

/// `window`'s reading in `snapshot` when it is fresh at `now`, else why it is not.
fn fresh(
    window: PlanWindow,
    cap: &UsageCap,
    snapshot: &Result<Snapshot, String>,
    now: Timestamp,
    zone: &TimeZone,
) -> Result<(Timestamp, Reading), String> {
    let (at, windows) = match snapshot {
        Err(cause) => return Err(format!("usage cap: no {window} reading: {cause}")),
        Ok(Snapshot::Api) => return Err(format!("usage cap: no {window} reading: billed by use")),
        Ok(Snapshot::Plan { at, windows }) => (*at, windows),
    };
    let Some(reading) = windows.get(&window) else {
        return Err(format!("usage cap: no {window} reading"));
    };
    match too_old(window, reading, at, now, cap.max_age(), zone) {
        Some(why) => Err(why),
        None => Ok((at, *reading)),
    }
}

fn verdict(
    window: PlanWindow,
    cap: &UsageCap,
    today: &Today,
    snapshot: &Result<Snapshot, String>,
    reading: &Result<(Timestamp, Reading), String>,
    now: Timestamp,
    zone: &TimeZone,
) -> Verdict {
    let fresh = reading.is_ok();
    if !cap.applies(now) {
        return Verdict::Open;
    }
    if let Ok(Snapshot::Api) = snapshot {
        return Verdict::Unbilled {
            notice: format!(
                "usage cap: {window} holds nothing: the account is billed by use, with no plan windows"
            ),
        };
    }
    let reading = match (reading, cap.stale) {
        (Ok((_, reading)), _) => *reading,
        (Err(_), Stale::Start) => match last(window, snapshot, now) {
            Some(reading) => reading,
            None => return Verdict::Open,
        },
        (Err(reason), Stale::Wait) => {
            return Verdict::Holds {
                desk: format!("{reason}; new runs wait for a new one"),
                reason: reason.clone(),
                stale: true,
            };
        }
    };
    if reading.used < today.ceiling {
        return Verdict::Open;
    }
    let of = match (&cap.ceiling, today.set_until) {
        (Ceiling::Fixed(_), None) => "its ceiling",
        _ => "today's ceiling",
    };
    let reason = format!(
        "usage cap: {window} at {}% of {of} of {}%",
        reading.used, today.ceiling
    );
    let shown = |at: Timestamp| at.to_zoned(zone.clone()).strftime("%a %H:%M").to_string();
    let next = cap.ceiling.on(cap.day(today.next_day, zone).0);
    let rises = next > reading.used && reading.resets_at.is_none_or(|reset| today.next_day < reset);
    let until = match reading.resets_at {
        _ if rises => format!(
            "{}, when the ceiling rises to {next}%",
            shown(today.next_day)
        ),
        Some(reset) => format!("the reset on {}", shown(reset)),
        None => "a reading below it".to_owned(),
    };
    Verdict::Holds {
        desk: format!("{reason}; new runs wait for {until}"),
        reason,
        stale: !fresh,
    }
}

/// `window`'s last reading in `snapshot`, however old, unless its window reset since. Usage only
/// grows until the reset, so a stale reading still bounds it from below.
fn last(
    window: PlanWindow,
    snapshot: &Result<Snapshot, String>,
    now: Timestamp,
) -> Option<Reading> {
    match snapshot {
        Ok(Snapshot::Plan { windows, .. }) => windows
            .get(&window)
            .filter(|reading| reading.resets_at.is_some_and(|reset| reset > now))
            .copied(),
        _ => None,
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

/// Each of `caps` with its status at `now`, from the newer of the reading Priory's runs or probe
/// gave this machine's account and the cap's source: its `source` file, else the snapshot in
/// `$HOME`. Today's ceilings read the overrides in Priory's `home`.
pub fn statuses(
    caps: &BTreeMap<PlanWindow, UsageCap>,
    home: &Path,
    now: Timestamp,
    zone: &TimeZone,
) -> Vec<Status> {
    statuses_of(caps, home, &readings::account(), true, None, now, zone)
}

/// What no reading of an account other than the main one comes from.
pub const OTHER: &str = "the probe has not read this account yet";

/// `statuses` of the account whose readings are kept under `account`, with its own `ceiling` in
/// place of each cap's when it sets one. A `priory budget set` override still wins. Only the
/// `main` account reads the snapshot file and a cap's `source`: they hold the person's own
/// sessions, which run on it.
pub fn statuses_of(
    caps: &BTreeMap<PlanWindow, UsageCap>,
    home: &Path,
    account: &str,
    main: bool,
    ceiling: Option<priory_factory::factory::AccountCeiling>,
    now: Timestamp,
    zone: &TimeZone,
) -> Vec<Status> {
    if caps.is_empty() {
        return Vec::new();
    }
    let snapshot = if main { read() } else { Err(OTHER.to_owned()) };
    let (stored, notes) = match readings::stored(home, account) {
        Some((stored, notes)) => (Some(Ok(stored)), notes),
        None => (None, kept::Notes::new()),
    };
    let overrides = overrides::read(home);
    caps.iter()
        .map(|(window, cap)| {
            let own = cap
                .source
                .as_ref()
                .filter(|_| main)
                .map(|source| read_source(source, *window));
            let picked = pick(
                *window,
                stored.as_ref(),
                &notes,
                own.as_ref(),
                &snapshot,
                now,
            );
            let mut today = today(*window, cap, &overrides, now, zone);
            if let Some(own) = ceiling
                .and_then(|ceiling| ceiling.on(*window))
                .filter(|_| today.set_until.is_none())
            {
                today.ceiling = own;
            }
            let status = status(*window, cap, today, &picked.source, now, zone);
            Status {
                shown: picked.shown,
                ..status
            }
        })
        .collect()
}

/// The newer of `stored` and the cap's file: its `own` source, else `snapshot`. When neither has
/// a reading of `window`, a cap's `own` source gives its own error.
fn pick(
    window: PlanWindow,
    stored: Option<&Result<Snapshot, String>>,
    notes: &kept::Notes,
    own: Option<&Result<Snapshot, String>>,
    snapshot: &Result<Snapshot, String>,
    now: Timestamp,
) -> readings::Picked {
    let newest = readings::newest(window, stored, notes, own.unwrap_or(snapshot), now);
    match (&newest.source, own) {
        (Ok(Snapshot::Plan { windows, .. }), _) if windows.contains_key(&window) => newest,
        (_, Some(own)) => readings::Picked {
            source: own.clone(),
            shown: None,
        },
        _ => newest,
    }
}

/// Each usage cap of the factory with its verdict now.
pub fn verdicts(factory: &Factory) -> Vec<(PlanWindow, Verdict)> {
    let home = priory_runtime::runtime::home();
    accounts::record_folders(&home, &accounts::named(factory));
    statuses(
        &caps(factory),
        &home,
        priory_runtime::clock::wall(),
        &TimeZone::system(),
    )
    .into_iter()
    .map(|status| (status.window, status.verdict))
    .collect()
}

/// Each usage cap of the factory as `/api/queue`'s `usage_caps` gives it, at `now`.
pub fn shown(caps: &BTreeMap<PlanWindow, UsageCap>, home: &Path, now: Timestamp) -> Value {
    statuses(caps, home, now, &TimeZone::system())
        .iter()
        .map(Status::json)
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

    fn on(window: PlanWindow, cap: &UsageCap, snapshot: &Result<Snapshot, String>) -> Verdict {
        on_with(window, cap, &Overrides::new(), snapshot)
    }

    fn on_with(
        window: PlanWindow,
        cap: &UsageCap,
        overrides: &Overrides,
        snapshot: &Result<Snapshot, String>,
    ) -> Verdict {
        let today = today(window, cap, overrides, now(), &TimeZone::UTC);
        status(window, cap, today, snapshot, now(), &TimeZone::UTC).verdict
    }

    fn of(cap: &UsageCap, snapshot: &Result<Snapshot, String>) -> Verdict {
        on(PlanWindow::SevenDay, cap, snapshot)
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
        let five_hour = on(PlanWindow::FiveHour, &cap, &snapshot(12.0, 60, 3600));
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

    #[test]
    fn plan_usage_holds_at_the_ceiling_of_the_budget_day() {
        // 2026-12-04 10:00 UTC is a Friday; Saturday and Sunday keep Friday's 80%.
        let cap = cap(r#"{"ceiling": {"thu": 60, "fri": 40, "mon": 97}, "day_starts": "06:00"}"#);
        assert_eq!(of(&cap, &snapshot(39.0, 60, 7 * 86400)), Verdict::Open);
        assert_eq!(
            of(&cap, &snapshot(41.0, 60, 7 * 86400)),
            Verdict::Holds {
                reason: "usage cap: seven_day at 41% of today's ceiling of 40%".into(),
                desk: "usage cap: seven_day at 41% of today's ceiling of 40%; new runs wait for the reset on Fri 10:00".into(),
                stale: false,
            }
        );
    }

    #[test]
    fn plan_usage_says_when_the_next_budget_day_raises_the_ceiling() {
        let cap = cap(r#"{"ceiling": {"fri": 40, "sat": 60}, "day_starts": "06:00"}"#);
        let Verdict::Holds { desk, .. } = of(&cap, &snapshot(41.0, 60, 7 * 86400)) else {
            panic!("the cap holds");
        };
        assert_eq!(
            desk,
            "usage cap: seven_day at 41% of today's ceiling of 40%; new runs wait for Sat 06:00, when the ceiling rises to 60%"
        );
    }

    #[test]
    fn plan_usage_takes_a_set_ceiling_until_it_ends() {
        let cap = cap(r#"{"ceiling": 40}"#);
        let set = |until: &str| {
            Overrides::from([(
                PlanWindow::SevenDay,
                overrides::Override {
                    ceiling: 60.0,
                    until: until.parse().unwrap(),
                },
            )])
        };
        let reading = snapshot(41.0, 60, 3600);
        let held = on_with(
            PlanWindow::SevenDay,
            &cap,
            &set("2026-12-04T09:59:00Z"),
            &reading,
        );
        assert!(matches!(held, Verdict::Holds { .. }));
        let raised = set("2026-12-05T00:00:00Z");
        assert_eq!(
            on_with(PlanWindow::SevenDay, &cap, &raised, &reading),
            Verdict::Open
        );
        let today = today(PlanWindow::SevenDay, &cap, &raised, now(), &TimeZone::UTC);
        assert_eq!(today.ceiling, 60.0);
        assert_eq!(
            today.set_until,
            Some("2026-12-05T00:00:00Z".parse().unwrap())
        );
    }

    #[test]
    fn plan_usage_with_stale_start_holds_on_its_last_reading_until_the_reset() {
        let cap = cap(r#"{"ceiling": 40, "stale": "start", "max_age": "5m"}"#);
        assert_eq!(
            of(&cap, &snapshot(41.0, 3600, 3600)),
            Verdict::Holds {
                reason: "usage cap: seven_day at 41% of its ceiling of 40%".into(),
                desk: "usage cap: seven_day at 41% of its ceiling of 40%; new runs wait for the reset on Fri 11:00".into(),
                stale: true,
            }
        );
        assert_eq!(of(&cap, &snapshot(39.0, 3600, 3600)), Verdict::Open);
        assert_eq!(of(&cap, &snapshot(41.0, 3600, -60)), Verdict::Open);
        assert_eq!(of(&cap, &Err("it is missing".into())), Verdict::Open);
        let starts = |snapshot: &Result<Snapshot, String>| {
            let today = today(
                PlanWindow::SevenDay,
                &cap,
                &Overrides::new(),
                now(),
                &TimeZone::UTC,
            );
            status(
                PlanWindow::SevenDay,
                &cap,
                today,
                snapshot,
                now(),
                &TimeZone::UTC,
            )
            .starts
        };
        assert_eq!(
            starts(&snapshot(39.0, 3600, 3600)).as_deref(),
            Some(
                "new runs start, since stale = \"start\" counts the last reading, 39%, which is below the ceiling"
            )
        );
        assert_eq!(
            starts(&Err("it is missing".into())).as_deref(),
            Some("new runs start, since stale = \"start\" holds nothing with no reading")
        );
        assert_eq!(starts(&snapshot(39.0, 60, 3600)), None);
        assert!(matches!(
            of(&cap, &snapshot(90.0, 60, 3600)),
            Verdict::Holds { stale: false, .. }
        ));
        let raised = Overrides::from([(
            PlanWindow::SevenDay,
            overrides::Override {
                ceiling: 60.0,
                until: "2026-12-05T00:00:00Z".parse().unwrap(),
            },
        )]);
        let stale = snapshot(41.0, 3600, 3600);
        assert_eq!(
            on_with(PlanWindow::SevenDay, &cap, &raised, &stale),
            Verdict::Open
        );
    }

    /// A source in a new folder named `name` whose file holds `text`, with `.week.pct` used,
    /// `.meta.time` at and `.week.resets` resets.
    fn source(name: &str, text: &str) -> (Source, std::path::PathBuf) {
        let folder = std::env::temp_dir().join(format!("plan-usage-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("usage.json");
        std::fs::write(&file, text).unwrap();
        let source = serde_json::from_value(serde_json::json!({
            "file": file.to_str().unwrap(), "used": ".week.pct", "at": ".meta.time",
            "resets": ".week.resets"
        }))
        .unwrap();
        (source, folder)
    }

    #[test]
    fn plan_usage_reads_numeric_strings_and_milliseconds_from_a_source() {
        let (source, folder) = source(
            "strings",
            r#"{"meta": {"time": "1796224222"}, "week": {"pct": " 41 ", "resets": 1796706000000}}"#,
        );
        let read = read_source(&source, PlanWindow::SevenDay);
        std::fs::remove_dir_all(&folder).unwrap();
        let Ok(Snapshot::Plan { at, windows }) = read else {
            panic!("{read:?}");
        };
        assert_eq!(at.as_second(), 1796224222);
        let reading = windows[&PlanWindow::SevenDay];
        assert_eq!(reading.used, 41.0);
        assert_eq!(reading.resets_at.unwrap().as_second(), 1796706000);
    }

    #[test]
    fn plan_usage_names_the_file_and_field_it_cannot_read() {
        for (text, error) in [
            (
                r#"{"meta": {"time": 1796224222}, "week": {"pct": "forty"}}"#,
                r#": .week.pct is not a percent: "forty""#,
            ),
            (
                r#"{"meta": {"time": 1796224222}, "week": {"pct": 41, "resets": "soon"}}"#,
                r#": .week.resets is not a time in Unix seconds or milliseconds: "soon""#,
            ),
            (
                r#"{"meta": {"time": 1e300}, "week": {"pct": 41}}"#,
                ": .meta.time is not a time in Unix seconds or milliseconds: 1e+300",
            ),
        ] {
            let (source, folder) = source("unreadable", text);
            let read = read_source(&source, PlanWindow::SevenDay);
            std::fs::remove_dir_all(&folder).unwrap();
            let shown = read.unwrap_err();
            assert!(
                shown.starts_with(&source.file) && shown.ends_with(error),
                "{shown}"
            );
        }
    }

    #[test]
    fn plan_usage_shows_a_sources_error_over_a_stored_billed_by_use() {
        let api: Result<Snapshot, String> = Ok(Snapshot::Api);
        let own: Result<Snapshot, String> =
            Err("/u.json: .week.pct is not a percent: \"x\"".into());
        let none = Err("~/snapshot is missing".to_owned());
        let notes = kept::Notes::new();
        let picked = pick(
            PlanWindow::SevenDay,
            Some(&api),
            &notes,
            Some(&own),
            &none,
            now(),
        );
        assert_eq!(picked.source, own);
        assert_eq!(
            reason(of(&cap(r#"{"ceiling": 40}"#), &picked.source)),
            "usage cap: no seven_day reading: /u.json: .week.pct is not a percent: \"x\""
        );
        let reading = snapshot(12.0, 60, 3600);
        assert_eq!(
            pick(
                PlanWindow::SevenDay,
                Some(&api),
                &notes,
                Some(&reading),
                &none,
                now()
            )
            .source,
            reading
        );
        assert_eq!(
            pick(PlanWindow::SevenDay, Some(&api), &notes, None, &none, now()).source,
            api
        );
    }

    #[test]
    fn plan_usage_reads_a_source_file_by_its_fields() {
        let folder = std::env::temp_dir().join(format!("plan-usage-source-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("usage.json");
        std::fs::write(
            &file,
            r#"{"meta": {"time": 1796224222}, "week": {"pct": 33.5}}"#,
        )
        .unwrap();
        let source: Source = serde_json::from_value(serde_json::json!({
            "file": file.to_str().unwrap(), "used": ".week.pct", "at": ".meta.time"
        }))
        .unwrap();
        let read = read_source(&source, PlanWindow::SevenDay).unwrap();
        let Snapshot::Plan { at, windows } = read else {
            panic!("a plan snapshot");
        };
        assert_eq!(at.as_second(), 1796224222);
        assert_eq!(windows[&PlanWindow::SevenDay].used, 33.5);
        std::fs::remove_dir_all(&folder).unwrap();
        assert!(
            read_source(&source, PlanWindow::SevenDay)
                .unwrap_err()
                .ends_with("is missing")
        );
    }

    proptest! {
        #[test]
        fn plan_usage_reads_any_json_value_as_a_number_or_time_without_panicking(
            text in prop_oneof![
                any::<f64>().prop_map(|n| n.to_string()),
                any::<i64>().prop_map(|n| format!("\"{n}\"")),
                ".{0,20}".prop_map(|t| serde_json::Value::String(t).to_string()),
                Just("[1]".to_owned()),
                Just("{}".to_owned()),
            ],
        ) {
            if let Ok(value) = serde_json::from_str::<Value>(&text) {
                if let Some(number) = number(&value) {
                    prop_assert!(number.is_finite());
                }
                let _ = seconds(&value);
            }
        }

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
