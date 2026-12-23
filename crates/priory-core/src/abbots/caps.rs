//! An abbot's caps (docs/reference/abbots.md#caps): what its wakes and workers spent today and in
//! the last hour, the rate that turns a percent of the week into dollars, the `workers` and `day`
//! waits, and the `burn` breaker with its one ask.
//!
//! This file holds the types every part shares. `ledger` reads them, `price` turns the seven-day
//! reading into a rate, and `breaker` trips and releases the `burn` breaker.

use crate::spend::Book;
use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp};
use priory_factory::abbots::caps::Amount;
use serde_json::Value;
use std::collections::BTreeMap;

mod breaker;
#[cfg(test)]
mod fixtures;
mod ledger;
mod price;

pub(crate) use breaker::{
    HOST, answered, desk_lines, host_of, hosts_key, open_breaker, refused, tick,
};
pub use breaker::{RELEASE, UNPRICED};

/// The window `burn` counts.
const HOUR: SignedDuration = SignedDuration::from_hours(1);

/// How far back a seven-day reading's rise prices a percent.
const WEEK: SignedDuration = SignedDuration::from_hours(7 * 24);

/// The two options of a breaker's ask; the second names the time it stays paused until.
const RESUME: &str = "resume";
const STAY: &str = "stay paused until";

/// A moment as the trace stores it, so the two compare as text.
fn stamp(at: Timestamp) -> String {
    format!("{}.000Z", at.strftime("%Y-%m-%dT%H:%M:%S"))
}

/// What a new task of an abbot is: a wake one of its triggers started, a worker a wake added, or a
/// wake its message trigger started.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Task {
    Wake,
    Worker,
    Message,
}

/// Each abbot's caps and what counts against them, read once per pass.
pub(crate) struct Ledger {
    /// Dollars per point of the seven-day window, when a reading priced one.
    rate: Option<f64>,
    /// When the next budget day starts, which a `day` cap waits for.
    day_ends: Timestamp,
    abbots: BTreeMap<String, Standing>,
    pub(super) projects: super::projects::Slots,
}

struct Standing {
    name: String,
    day: Option<Amount>,
    burn: Option<Amount>,
    workers: Option<u32>,
    today: f64,
    hour: f64,
    running: i64,
    working: Working,
    /// A message of the person's waits to start a wake, so no other wake starts before it.
    message: bool,
    /// When a person retired it, if one did.
    retired: Option<String>,
    /// When its open breaker releases by itself, `None` when it waits for an answer.
    breaker: Option<Option<String>>,
    /// When its open breaker tripped.
    tripped: Option<String>,
}

/// Which of an abbot's wakes work now: a run that waits on a person's ask or on a wait does not.
#[derive(Clone, Default)]
struct Working {
    wake: bool,
    message: bool,
    /// When the earliest of its working wakes' runs started.
    since: Option<String>,
}

/// An abbot's state as its panel shows it: the word, its caps' spend, and when the state started
/// and when it ends by itself, as stored moments.
pub(crate) struct Shown {
    pub state: Value,
    pub spend: Value,
    pub since: Option<String>,
    pub until: Option<String>,
}

impl Standing {
    /// Whether a percent cap is set while no rate prices it, so it holds nothing.
    fn unpriced(&self, rate: Option<f64>) -> bool {
        rate.is_none()
            && [self.day, self.burn]
                .iter()
                .any(|amount| matches!(amount, Some(Amount::Percent(_))))
    }

    fn dollars(amount: Option<Amount>, rate: Option<f64>) -> Option<f64> {
        match amount? {
            Amount::Dollars(dollars) => Some(dollars),
            Amount::Percent(percent) => rate.map(|rate| percent * rate),
        }
    }
}

/// What the caps of every abbot read, built once from the factory.
#[derive(Clone, Default)]
pub struct Plan {
    abbots: BTreeMap<String, (String, priory_factory::abbots::caps::Caps)>,
    day_starts: Option<jiff::civil::Time>,
    book: Book,
    projects: super::projects::Caps,
}

/// `at`, a stored moment, as a local `HH:MM`.
fn local_time(at: &str) -> String {
    at.parse::<Timestamp>()
        .map(|at| {
            at.to_zoned(TimeZone::system())
                .strftime("%H:%M")
                .to_string()
        })
        .unwrap_or_else(|_| at.to_owned())
}
