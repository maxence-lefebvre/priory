//! The rate: the seven-day usage reading's rise over the week's spend prices a percent cap.

use super::{WEEK, stamp};
use crate::plan_usage;
use crate::spend::Book;
use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp};
use priory_factory::factory::Factory;
use priory_factory::usage::PlanWindow;
use rusqlite::{Connection, params};
use std::collections::BTreeMap;
use std::path::Path;

/// Keeps the seven-day reading when it is fresh and new, then prices a point of the week.
pub(super) fn sample(
    db: &Connection,
    factory: &Factory,
    book: &Book,
    home: &Path,
    now: Timestamp,
) -> rusqlite::Result<()> {
    let caps: BTreeMap<_, _> = plan_usage::caps(factory)
        .into_iter()
        .filter(|(window, _)| *window == PlanWindow::SevenDay)
        .collect();
    for status in plan_usage::statuses(&caps, home, now, &TimeZone::system()) {
        if let Ok((at, reading)) = status.reading {
            let at = stamp(at);
            // Read first, so a reading kept already takes no write lock.
            let kept: bool = db.query_row(
                "SELECT EXISTS (SELECT 1 FROM usage_samples WHERE at = ?1)",
                [&at],
                |row| row.get(0),
            )?;
            if !kept {
                db.execute(
                    "INSERT INTO usage_samples (at, used, resets_at) VALUES (?1, ?2, ?3)
                     ON CONFLICT (at) DO NOTHING",
                    params![at, reading.used, reading.resets_at.map(stamp)],
                )?;
            }
        }
    }
    let old = stamp(now - WEEK - SignedDuration::from_hours(24));
    crate::state::delete_any(db, "usage_samples WHERE at < ?1", &[&old])?;
    price(db, book)
}

/// Prices a point of the week from the readings of the seven days up to the newest one, unless
/// that one priced it already. With no reading left, no rate.
fn price(db: &Connection, book: &Book) -> rusqlite::Result<()> {
    let newest: Option<String> =
        db.query_row("SELECT max(at) FROM usage_samples", [], |row| row.get(0))?;
    let Some(newest) = newest else {
        crate::state::delete_any(db, "abbot_rate", &[])?;
        return Ok(());
    };
    let priced: bool = db.query_row(
        "SELECT EXISTS (SELECT 1 FROM abbot_rate WHERE id = 1 AND sample = ?1)",
        [&newest],
        |row| row.get(0),
    )?;
    if priced {
        return Ok(());
    }
    let since = newest
        .parse::<Timestamp>()
        .map(|at| stamp(at - WEEK))
        .unwrap_or_default();
    let samples: Vec<(String, f64, Option<String>)> = db
        .prepare("SELECT at, used, resets_at FROM usage_samples WHERE at >= ?1 ORDER BY at")?
        .query_map([&since], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let rate = match rise(&samples, &since) {
        Some((from, rise)) if rise > 0.0 => {
            let spent = crate::spend::spent_between(db, book, &from, &newest)?;
            (spent > 0.0).then(|| spent / rise)
        }
        _ => None,
    };
    db.execute(
        "INSERT INTO abbot_rate (id, sample, usd_per_point) VALUES (1, ?1, ?2)
         ON CONFLICT (id) DO UPDATE SET sample = excluded.sample, usd_per_point = excluded.usd_per_point",
        params![newest, rate],
    )?;
    Ok(())
}

/// The least rise, or span of readings, that prices a point when no window's start anchors them.
const LEAST_RISE: f64 = 2.0;
const LEAST_SPAN: SignedDuration = SignedDuration::from_hours(6);

/// Where the readings in `samples`, oldest first, start counting, and how many points they rose
/// from there: each step up within one window, and a new window's whole reading. The first
/// window's start counts as a reading of 0 when it is after `since`. Counting from the first
/// reading instead, they need a rise of `LEAST_RISE` or a span of `LEAST_SPAN`: a first reading
/// late in a priced step would price the point many times too cheap.
fn rise(samples: &[(String, f64, Option<String>)], since: &str) -> Option<(String, f64)> {
    let (first_at, first_used, first_resets) = samples.first()?;
    let opened = first_resets
        .as_deref()
        .and_then(|resets| resets.parse::<Timestamp>().ok())
        .map(|resets| stamp(resets - WEEK))
        .filter(|opened| opened.as_str() >= since && opened < first_at);
    let anchored = opened.is_some();
    let (from, mut rise) = match opened {
        Some(opened) => (opened, *first_used),
        None => (first_at.clone(), 0.0),
    };
    for pair in samples.windows(2) {
        let [(_, before, resets_before), (_, after, resets_after)] = pair else {
            continue;
        };
        rise += match resets_before == resets_after {
            true => (after - before).max(0.0),
            false => *after,
        };
    }
    let span = match (
        first_at.parse::<Timestamp>(),
        samples.last()?.0.parse::<Timestamp>(),
    ) {
        (Ok(first), Ok(last)) => last.duration_since(first),
        _ => SignedDuration::ZERO,
    };
    if !anchored && rise < LEAST_RISE && span < LEAST_SPAN {
        return None;
    }
    Some((from, rise))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::abbots::caps::fixtures::*;
    use crate::abbots::caps::{Ledger, Plan, Shown, Task};
    use serde_json::{Value, json};

    #[test]
    fn a_percent_day_cap_is_priced_from_the_weeks_spend_over_the_readings_rise() {
        let db = crate::state::memory();
        let factory = factory(json!({ "day": "2%" }));
        let plan = Plan::of(&factory);
        task(&db, 1, "alerts", "done");
        // The window opened on the 13th at 0%, so $40 rose it by 20 points: a point is $2, 2% is $4.
        sampled(
            &db,
            "2026-12-13T12:00:00.000Z",
            10.0,
            "2026-12-20T00:00:00.000Z",
        );
        sampled(
            &db,
            "2026-12-19T11:00:00.000Z",
            20.0,
            "2026-12-20T00:00:00.000Z",
        );
        spent(&db, 1, "2026-12-15T10:00:00.000Z", 32.0);
        spent(&db, 1, "2026-12-19T10:00:00.000Z", 8.0);
        price(&db, &plan.book).unwrap();
        let ledger = Ledger::read(&db, &plan, NOW.parse().unwrap()).unwrap();

        let Shown { state, spend, .. } = ledger.shown("lookout");
        assert_eq!(state, "capped");
        assert_eq!(
            (spend["rate"].clone(), spend["day"].clone()),
            (json!(2.0), json!(4.0))
        );
        assert_eq!(
            ledger.waits("lookout", Task::Wake).as_deref(),
            Some(
                "waits: abbot lookout spent $8.00 of its day cap of $4.00; its wakes and workers wait for the next budget day"
            )
        );
    }

    #[test]
    fn a_reading_that_did_not_rise_prices_nothing_and_holds_nothing() {
        let db = crate::state::memory();
        let plan = Plan::of(&factory(json!({ "day": "2%" })));
        task(&db, 1, "alerts", "done");
        sampled(
            &db,
            "2026-12-13T12:00:00.000Z",
            0.0,
            "2026-12-20T00:00:00.000Z",
        );
        sampled(
            &db,
            "2026-12-19T11:00:00.000Z",
            0.0,
            "2026-12-20T00:00:00.000Z",
        );
        spent(&db, 1, "2026-12-19T10:00:00.000Z", 8.0);
        price(&db, &plan.book).unwrap();
        let ledger = Ledger::read(&db, &plan, NOW.parse().unwrap()).unwrap();

        let Shown { state, spend, .. } = ledger.shown("lookout");
        assert_eq!(
            (state, spend["rate"].clone(), spend["day"].clone()),
            (json!("asleep"), Value::Null, Value::Null)
        );
        assert_eq!(ledger.waits("lookout", Task::Wake), None);
    }

    fn at(day: u32, hour: u32) -> String {
        format!("2026-12-{day:02}T{hour:02}:00:00.000Z")
    }

    #[test]
    fn a_rise_counts_steps_up_and_a_new_windows_whole_reading() {
        let old = Some(at(15, 0));
        let new = Some(at(22, 0));
        let samples = vec![
            (at(12, 0), 10.0, old.clone()),
            (at(13, 0), 14.0, old.clone()),
            (at(14, 0), 13.0, old),
            (at(15, 1), 3.0, new),
        ];
        assert_eq!(rise(&samples, &at(11, 0)), Some((at(12, 0), 7.0)));
    }

    #[test]
    fn readings_no_window_start_anchors_need_a_rise_of_two_points_or_six_hours() {
        let unanchored = |rise_by: f64, hours: u32| {
            let samples = vec![
                (at(18, 0), 10.0, None),
                (at(18, hours), 10.0 + rise_by, None),
            ];
            rise(&samples, &at(11, 0))
        };
        assert_eq!(unanchored(1.0, 1), None);
        assert_eq!(unanchored(2.0, 1), Some((at(18, 0), 2.0)));
        assert_eq!(unanchored(1.0, 6), Some((at(18, 0), 1.0)));
    }

    #[test]
    fn a_windows_start_inside_the_span_counts_as_a_reading_of_zero() {
        let samples = vec![(at(16, 0), 5.0, Some(at(22, 0)))];
        assert_eq!(rise(&samples, &at(12, 0)), Some((at(15, 0), 5.0)));
    }
}
