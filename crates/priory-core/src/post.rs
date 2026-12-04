//! Report lines that scripts and automations post to the inbox for a person to read.

use herdr_bus::Message;
use jiff::Timestamp;
use priory_factory::factory::Factory;
use priory_intake::intake::POLLED;
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use std::time::Duration;

/// The inbox type of a posted report.
pub const REPORT: &str = "priory.report";

/// The first segment of every message type the intake and the daemon publish.
const DAEMON_SOURCES: [&str; 11] = [
    "autopilot",
    "cli",
    "factory",
    "github",
    "intake",
    "linear",
    "priory",
    "schedule",
    "slack",
    "stall",
    "upgrade",
];

/// The source of the reports the intake posts when a poll fails.
const INTAKE: &str = "intake";

const LINE_MAX: usize = 500;

/// Stores one report line from `source` and returns its inbox sequence number. A line past 500
/// characters is cut there.
pub fn post(db: &Connection, source: &str, line: &str) -> Result<i64, String> {
    let valid = !source.is_empty()
        && source.len() <= 32
        && source
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-');
    if !valid {
        return Err("the source must match [a-z0-9-]{1,32}".into());
    }
    if DAEMON_SOURCES.contains(&source) {
        return Err(format!("only priory itself posts as {source}"));
    }
    if line.contains(['\n', '\r']) {
        return Err("the line must be one line".into());
    }
    report(db, source, line)?;
    Ok(db.last_insert_rowid())
}

/// Stores one report line from `source`, which may be one of Priory's own sources.
pub(crate) fn report(db: &Connection, source: &str, line: &str) -> Result<(), String> {
    let line: String = line.chars().take(LINE_MAX).collect();
    db.execute(
        "INSERT INTO inbox (id, type, subject, time, data, links, outcome)
         VALUES (lower(hex(randomblob(16))), ?1, ?2, strftime('%Y-%m-%dT%H:%M:%SZ', 'now'),
           json_object('line', ?3), '[]', 'report')",
        params![REPORT, source, line],
    )
    .map_err(|error| error.to_string())?;
    Ok(())
}

/// Records a poll of intake `source` at `at`. Once the source has failed for `alarm_after`, its
/// error posts one report, and a changed error posts another; the next good poll marks it read.
/// Until then the failure shows only on the banner.
pub fn polled(
    db: &mut Connection,
    source: &str,
    error: Option<&str>,
    at: &str,
    alarm_after: Duration,
) -> Result<(), String> {
    // Immediate, so a busy daemon makes it wait: a read that then writes cannot wait in WAL mode.
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|error| error.to_string())?;
    record(&tx, source, error, at, alarm_after)?;
    tx.commit().map_err(|error| error.to_string())
}

/// Records a `factory.intake.polled` message the intake published on the log, as `polled` does for
/// each of its sources. Returns whether `message` was one.
pub(crate) fn heard(
    tx: &Transaction,
    message: &Message,
    factory: &Factory,
) -> Result<bool, Box<dyn std::error::Error>> {
    if message.kind != POLLED {
        return Ok(false);
    }
    crate::state::record(tx, message, None, "noted", None)?;
    let at = message.time.strftime("%Y-%m-%dT%H:%M:%SZ").to_string();
    let sources = message.data["sources"].as_object().into_iter().flatten();
    for (source, error) in sources {
        record(
            tx,
            source,
            error.as_str(),
            &at,
            factory.intake_alarm_after(),
        )?;
    }
    Ok(true)
}

/// `polled` in `tx`. A poll older than the source's last recorded one changes nothing, so a
/// message the log delivers late never moves the source back. Polls stamped in the same second
/// both apply, in the order they arrive: times have one-second precision, so neither is older.
fn record(
    tx: &Transaction,
    source: &str,
    error: Option<&str>,
    at: &str,
    alarm_after: Duration,
) -> Result<(), String> {
    type Row = (Option<String>, Option<i64>, Option<String>, String);
    let row: Option<Row> = tx
        .query_row(
            "SELECT error, report, failing_since, polled FROM intake_sources WHERE source = ?1",
            [source],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .optional()
        .map_err(|error| error.to_string())?;
    if row.as_ref().is_some_and(|row| row.3.as_str() > at) {
        return Ok(());
    }
    let (before, report, since) = row.map_or_else(Default::default, |row| (row.0, row.1, row.2));
    let changed = before.as_deref() != error;
    let stale = report.filter(|_| error.is_none() || changed);
    if let Some(stale) = stale {
        tx.execute(
            "UPDATE inbox SET read = coalesce(read, strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
             WHERE seq = ?1",
            [stale],
        )
        .map_err(|error| error.to_string())?;
    }
    let due = || failed_for(since.as_deref().unwrap_or(at), at) >= alarm_after;
    let report = match error {
        Some(_) if report.is_some_and(|_| !changed) => report,
        Some(error) if report.is_some() || due() => {
            self::report(tx, INTAKE, &format!("{source}: {error}"))?;
            let posted = tx.last_insert_rowid();
            if !changed {
                // The same error turned into an alarm: only `error` moves the revision by itself.
                tx.execute("UPDATE revision SET value = value + 1", [])
                    .map_err(|error| error.to_string())?;
            }
            Some(posted)
        }
        _ => None,
    };
    tx.execute(
        "INSERT INTO intake_sources (source, polled, error, failing_since, report)
         VALUES (?1, ?2, ?3, CASE WHEN ?3 IS NOT NULL THEN ?2 END, ?4)
         ON CONFLICT (source) DO UPDATE SET polled = ?2, error = ?3, report = ?4,
           failing_since = CASE WHEN ?3 IS NULL THEN NULL ELSE coalesce(failing_since, ?2) END",
        params![source, at, error, report],
    )
    .map_err(|error| error.to_string())?;
    Ok(())
}

/// How long from `since` to `at`, both as the intake writes them; past any threshold when either
/// does not parse, so a failure still reports.
fn failed_for(since: &str, at: &str) -> Duration {
    let (Ok(since), Ok(at)) = (since.parse::<Timestamp>(), at.parse::<Timestamp>()) else {
        return Duration::MAX;
    };
    Duration::from_secs(u64::try_from(at.as_second() - since.as_second()).unwrap_or_default())
}

/// Records a run of trigger `trigger`'s `pre` script. A failure posts one report from `intake`,
/// unless the trigger's unread report already says the same; a run that exits 0 or 1 marks it read.
pub fn pre_ran(db: &mut Connection, trigger: &str, failure: Option<&str>) -> Result<(), String> {
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|error| error.to_string())?;
    let prefix = format!("pre of trigger {trigger}: ");
    let unread: Option<(i64, String)> = tx
        .query_row(
            "SELECT seq, json_extract(data, '$.line') FROM inbox
             WHERE type = ?1 AND subject = ?2 AND read IS NULL
               AND substr(json_extract(data, '$.line'), 1, length(?3)) = ?3
             ORDER BY seq DESC LIMIT 1",
            params![REPORT, INTAKE, prefix],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(|error| error.to_string())?;
    let line = failure.map(|failure| failure.chars().take(LINE_MAX).collect::<String>());
    let line = line.map(|line| line.replace(['\n', '\r'], " "));
    if unread.as_ref().map(|(_, said)| said) == line.as_ref() {
        return Ok(());
    }
    tx.execute(
        "UPDATE inbox SET read = coalesce(read, strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
         WHERE type = ?1 AND subject = ?2 AND read IS NULL
           AND substr(json_extract(data, '$.line'), 1, length(?3)) = ?3",
        params![REPORT, INTAKE, prefix],
    )
    .map_err(|error| error.to_string())?;
    if let Some(line) = &line {
        report(&tx, INTAKE, line)?;
    }
    tx.commit().map_err(|error| error.to_string())
}

/// The intake's banner: when no source polled in the last 5 minutes, or else which fail and why. A
/// source that has not reported yet reads `the intake retries`. A tick records every source it
/// polls, so a source 5 minutes behind the newest is one no intake polls any more, and is left out.
pub fn intake_banner(db: &Connection) -> rusqlite::Result<Option<String>> {
    db.query_row(
        "SELECT CASE WHEN newest < strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-5 minutes')
           THEN 'the intake has not polled since ' || newest
             || ': waits on GitHub, Linear and Slack cannot fire'
           ELSE (SELECT group_concat(CASE WHEN report IS NULL THEN 'the intake retries '
               ELSE 'the intake fails to poll ' END || source || ' since ' || failing_since
               || ': ' || error, '; ') FROM intake_sources WHERE error IS NOT NULL
               AND polled >= strftime('%Y-%m-%dT%H:%M:%SZ', newest, '-5 minutes'))
           END
         FROM (SELECT max(polled) AS newest FROM intake_sources)",
        [],
        |row| row.get(0),
    )
}

/// `POST /api/inbox/{seq}/read` on the daemon's socket: `{"read": SEQ}`.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReadLine {
    pub read: i64,
}

/// Marks report `seq` read, so it leaves the desk. Marking it again keeps the first time.
pub fn read(db: &Connection, seq: i64) -> Result<(), String> {
    let changed = db
        .execute(
            "UPDATE inbox SET read = coalesce(read, strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
             WHERE seq = ?1 AND type = ?2",
            params![seq, REPORT],
        )
        .map_err(|error| error.to_string())?;
    if changed == 0 {
        return Err(format!("{seq} is not a report"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The error and poll time recorded for `github`, and how many reports it posted.
    fn github(db: &Connection) -> (Option<String>, String, i64) {
        db.query_row(
            "SELECT error, polled, (SELECT count(*) FROM inbox WHERE type = ?1)
             FROM intake_sources WHERE source = 'github'",
            [REPORT],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap()
    }

    #[test]
    fn a_poll_older_than_the_recorded_one_changes_nothing() {
        let mut db = crate::state::memory();
        polled(
            &mut db,
            "github",
            None,
            "2026-12-03T08:00:10Z",
            Duration::ZERO,
        )
        .unwrap();

        polled(
            &mut db,
            "github",
            Some("HTTP 502"),
            "2026-12-03T08:00:05Z",
            Duration::ZERO,
        )
        .unwrap();

        assert_eq!(github(&db), (None, "2026-12-03T08:00:10Z".to_owned(), 0));
    }

    #[test]
    fn two_polls_in_the_same_second_both_apply_in_their_order() {
        let mut db = crate::state::memory();
        let at = "2026-12-03T08:00:10Z";
        polled(&mut db, "github", Some("HTTP 502"), at, Duration::ZERO).unwrap();
        assert_eq!(github(&db), (Some("HTTP 502".to_owned()), at.to_owned(), 1));

        polled(&mut db, "github", None, at, Duration::ZERO).unwrap();

        assert_eq!(github(&db), (None, at.to_owned(), 1));
        let unread: i64 = db
            .query_row(
                "SELECT count(*) FROM inbox WHERE type = ?1 AND read IS NULL",
                [REPORT],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(unread, 0, "the clean poll marks the report read");
    }

    #[test]
    fn the_banner_leaves_out_a_source_no_intake_polls_any_more() {
        let db = crate::state::memory();
        db.execute_batch(
            "INSERT INTO intake_sources (source, polled, error, failing_since)
             VALUES ('github', strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-30 seconds'), 'HTTP 502',
                 '2026-12-03T07:00:00Z'),
               ('slack', '2026-12-02T08:11:27Z', 'not_authed', '2026-12-02T08:00:00Z');",
        )
        .unwrap();

        assert_eq!(
            intake_banner(&db).unwrap().as_deref(),
            Some("the intake retries github since 2026-12-03T07:00:00Z: HTTP 502")
        );
    }
}
