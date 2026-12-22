//! The journal clock, which pruning by age reads: it moves only with the journal messages that
//! applied, in log order.

use super::read::journal_rows;
use rusqlite::{Connection, OptionalExtension, Transaction, params};

/// How far one message moves the journal clock at most.
const CLOCK_STEP: jiff::SignedDuration = jiff::SignedDuration::from_hours(24);

/// Moves the journal clock to `time` when that is later, by at most `CLOCK_STEP`, so one writer
/// whose clock runs ahead cannot age every journal at once. Only applied journal messages move it,
/// in log order, so every runner's clock is the same at the same place in the log.
///
/// The first value is at most `CLOCK_STEP` after the latest task request before inbox position
/// `before`, or the inbox's end, since a request is the one time on the log that its writer did not
/// stamp. With no request yet, the clock stays unset and pruning by age deletes nothing.
pub(super) fn advance(
    tx: &Connection,
    time: jiff::Timestamp,
    before: Option<i64>,
) -> rusqlite::Result<()> {
    let step = CLOCK_STEP.as_millis() as i64;
    let moved = tx.execute(
        "UPDATE journal_clock SET at = max(at, min(?1, at + ?2))",
        params![time.as_millisecond(), step],
    )?;
    if moved > 0 {
        return Ok(());
    }
    let requested: Option<String> = tx
        .query_row(
            "SELECT time FROM inbox WHERE type = 'factory.task.requested'
               AND (?1 IS NULL OR seq < ?1) ORDER BY seq DESC LIMIT 1",
            [before],
            |row| row.get(0),
        )
        .optional()?;
    let Some(requested) = requested.and_then(|time| time.parse::<jiff::Timestamp>().ok()) else {
        return Ok(());
    };
    tx.execute(
        "INSERT INTO journal_clock (one, at) VALUES (1, min(?1, ?2 + ?3))",
        params![time.as_millisecond(), requested.as_millisecond(), step],
    )
    .map(drop)
}

/// Sets the journal clock as a runner that read the whole log would: from the times of the journal
/// messages that applied, in log order.
pub(crate) fn replay_clock(tx: &Transaction) -> rusqlite::Result<()> {
    tx.execute("DELETE FROM journal_clock", [])?;
    for (seq, _, _, time, _) in journal_rows(tx, true)? {
        if let Ok(time) = time.parse() {
            advance(tx, time, Some(seq))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::journals::fixtures::*;
    use crate::journals::prune;
    use priory_intake::intake::JOURNAL_APPENDED;
    use serde_json::json;

    #[test]
    fn a_message_stamped_a_year_ahead_prunes_no_entry_within_keep() {
        let entry = |body: i64, time: &str| {
            keeping(written(JOURNAL_APPENDED, "run", json!(body)), json!("30d")).time(at(time))
        };
        let mut a = crate::state::memory();
        fold(
            &mut a,
            &[
                request("daily"),
                entry(1, "2026-11-20T07:00:00Z"),
                entry(2, "2026-11-21T07:00:00Z"),
                entry(3, "2027-11-21T07:00:00Z"),
            ],
        );
        prune(&a).unwrap();
        assert_eq!(bodies(&a, "daily"), [json!(1), json!(2), json!(3)]);
        // Each later message moves the clock a day at most, until real time catches up.
        fold(&mut a, &[entry(4, "2026-11-22T07:00:00Z")]);
        assert_eq!(bodies(&a, "daily").len(), 4);
    }

    #[test]
    fn a_first_message_stamped_30_days_ahead_starts_the_clock_a_day_after_the_request() {
        let entry = |body: i64, time: &str| {
            keeping(written(JOURNAL_APPENDED, "run", json!(body)), json!("7d")).time(at(time))
        };
        let mut a = crate::state::memory();
        fold(
            &mut a,
            &[
                request("daily").time(at("2026-11-21T06:00:00Z")),
                entry(1, "2026-12-21T07:00:00Z"),
                entry(2, "2026-11-21T07:00:00Z"),
            ],
        );
        prune(&a).unwrap();
        assert_eq!(bodies(&a, "daily"), [json!(1), json!(2)]);
        let clock: i64 = a
            .query_row("SELECT at FROM journal_clock", [], |row| row.get(0))
            .unwrap();
        assert_eq!(clock, at("2026-11-22T06:00:00Z").as_millisecond());
    }

    #[test]
    fn an_import_with_no_request_before_it_leaves_the_clock_unset() {
        let import = |body: i64, time: &str| {
            let mut message =
                keeping(written(JOURNAL_APPENDED, "run", json!(body)), json!("7d")).time(at(time));
            message.data["task"] = json!("");
            message.data["person"] = json!("a-person");
            message
        };
        let mut a = crate::state::memory();
        fold(
            &mut a,
            &[
                import(1, "2027-11-21T07:00:00Z"),
                import(2, "2026-11-21T07:00:00Z"),
            ],
        );
        prune(&a).unwrap();
        assert_eq!(bodies(&a, "daily"), [json!(1), json!(2)]);
        let clocks: i64 = a
            .query_row("SELECT count(*) FROM journal_clock", [], |row| row.get(0))
            .unwrap();
        assert_eq!(clocks, 0);
    }
}
