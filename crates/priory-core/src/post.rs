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
const DAEMON_SOURCES: [&str; 14] = [
    "attention",
    "autopilot",
    "cli",
    "factory",
    "github",
    "intake",
    "keep-busy",
    "linear",
    "notify",
    "priory",
    "schedule",
    "slack",
    "stall",
    "upgrade",
];

/// The source of the reports the intake posts when a poll fails.
const INTAKE: &str = "intake";

/// The longest report line, and the longest text of a note, in characters.
pub(crate) const LINE_MAX: usize = 4_000;

/// Stores one report line from `source`, with the one-line `title` its desk row shows, and returns
/// its inbox sequence number. Refuses a line past `LINE_MAX` characters, so a person never reads a
/// cut one, and a title past `TITLE_MAX`.
pub fn post(db: &Connection, source: &str, line: &str, title: Option<&str>) -> Result<i64, String> {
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
    let count = line.chars().count();
    if count > LINE_MAX {
        return Err(format!(
            "the line has {count} characters, past the {LINE_MAX} a report keeps"
        ));
    }
    let title = title.map(str::trim);
    if let Some(title) = title {
        let count = title.chars().count();
        if title.is_empty() || title.contains(['\n', '\r']) {
            return Err("the title must be one line of text".into());
        }
        if count > crate::notes::TITLE_MAX {
            return Err(format!(
                "the title has {count} characters, past the {} a desk row shows",
                crate::notes::TITLE_MAX
            ));
        }
    }
    insert(db, source, line, title)?;
    Ok(db.last_insert_rowid())
}

/// Stores one report line from `source`, which may be one of Priory's own sources, cut as `cut`.
pub(crate) fn report(db: &Connection, source: &str, line: &str) -> Result<(), String> {
    insert(db, source, &cut(line), None)
}

/// Stores one report line from `source`, with its title when it has one.
fn insert(db: &Connection, source: &str, line: &str, title: Option<&str>) -> Result<(), String> {
    let data = match title {
        Some(title) => serde_json::json!({ "line": line, "title": title }),
        None => serde_json::json!({ "line": line }),
    };
    db.execute(
        "INSERT INTO inbox (id, type, subject, time, data, links, outcome)
         VALUES (lower(hex(randomblob(16))), ?1, ?2, strftime('%Y-%m-%dT%H:%M:%SZ', 'now'),
           ?3, '[]', 'report')",
        params![REPORT, source, data.to_string()],
    )
    .map_err(|error| error.to_string())?;
    Ok(())
}

/// `line` cut to `LINE_MAX` characters, ending in "…" when it was longer.
fn cut(line: &str) -> String {
    match line.char_indices().nth(LINE_MAX - 1) {
        Some((at, _)) if line[at..].chars().nth(1).is_some() => format!("{}…", &line[..at]),
        _ => line.to_owned(),
    }
}

/// Records a poll of intake `source` by the intake on `host` at `at`. Once the source has failed for
/// `alarm_after`, its error posts one report, and a changed error posts another; the next good poll
/// marks it read. Until then the failure shows only on the banner.
pub fn polled(
    db: &mut Connection,
    host: &str,
    source: &str,
    error: Option<&str>,
    at: &str,
    alarm_after: Duration,
) -> Result<(), String> {
    // Immediate, so a busy daemon makes it wait: a read that then writes cannot wait in WAL mode.
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|error| error.to_string())?;
    record(&tx, host, source, error, at, alarm_after)?;
    tx.commit().map_err(|error| error.to_string())
}

/// Records the repositories one GitHub poll by the intake on `host` at `at` fetched, each with its
/// fetch error or none, and forgets the repositories that host's poll left out.
pub fn polled_repos<'a>(
    db: &mut Connection,
    host: &str,
    repos: impl IntoIterator<Item = (&'a str, Option<&'a str>)>,
    at: &str,
) -> Result<(), String> {
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|error| error.to_string())?;
    record_repos(&tx, host, repos, at)?;
    tx.commit().map_err(|error| error.to_string())
}

/// `polled_repos` in `tx`. A poll older than a repository's last recorded one changes nothing.
fn record_repos<'a>(
    tx: &Transaction,
    host: &str,
    repos: impl IntoIterator<Item = (&'a str, Option<&'a str>)>,
    at: &str,
) -> Result<(), String> {
    for (repo, error) in repos {
        tx.execute(
            "INSERT INTO intake_repos (host, repo, polled, error, failing_since)
             VALUES (?1, ?2, ?3, ?4, CASE WHEN ?4 IS NOT NULL THEN ?3 END)
             ON CONFLICT (host, repo) DO UPDATE SET polled = ?3, error = ?4,
               failing_since = CASE WHEN ?4 IS NULL THEN NULL ELSE coalesce(failing_since, ?3) END
             WHERE polled <= ?3",
            params![host, repo, at, error],
        )
        .map_err(|error| error.to_string())?;
    }
    tx.execute(
        "DELETE FROM intake_repos WHERE host = ?1 AND polled < ?2",
        params![host, at],
    )
    .map_err(|error| error.to_string())?;
    Ok(())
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
    let host = message.data["host"].as_str().unwrap_or("?");
    let sources = message.data["sources"].as_object().into_iter().flatten();
    for (source, error) in sources {
        record(
            tx,
            host,
            source,
            error.as_str(),
            &at,
            factory.intake_alarm_after(),
        )?;
    }
    if let Some(repos) = message.data["repos"].as_object() {
        let repos = repos
            .iter()
            .map(|(repo, error)| (repo.as_str(), error.as_str()));
        record_repos(tx, host, repos, &at)?;
    }
    Ok(true)
}

/// `polled` in `tx`. A poll older than the source's last recorded one changes nothing, so a
/// message the log delivers late never moves the source back. Polls stamped in the same second
/// both apply, in the order they arrive: times have one-second precision, so neither is older.
fn record(
    tx: &Transaction,
    host: &str,
    source: &str,
    error: Option<&str>,
    at: &str,
    alarm_after: Duration,
) -> Result<(), String> {
    type Row = (Option<String>, Option<i64>, Option<String>, String);
    let row: Option<Row> = tx
        .query_row(
            "SELECT error, report, failing_since, polled FROM intake_sources
             WHERE host = ?1 AND source = ?2",
            [host, source],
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
            self::report(tx, INTAKE, &format!("{source} on {host}: {error}"))?;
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
        "INSERT INTO intake_sources (host, source, polled, error, failing_since, report)
         VALUES (?5, ?1, ?2, ?3, CASE WHEN ?3 IS NOT NULL THEN ?2 END, ?4)
         ON CONFLICT (host, source) DO UPDATE SET polled = ?2, error = ?3, report = ?4,
           failing_since = CASE WHEN ?3 IS NULL THEN NULL ELSE coalesce(failing_since, ?2) END",
        params![source, at, error, report, host],
    )
    .map_err(|error| error.to_string())?;
    // An intake 5 minutes behind this poll stopped: its report leaves the desk with its banner line.
    tx.execute(
        "UPDATE inbox SET read = coalesce(read, strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
         WHERE seq IN (SELECT report FROM intake_sources
           WHERE host != ?1 AND polled < strftime('%Y-%m-%dT%H:%M:%SZ', ?2, '-5 minutes'))",
        params![host, at],
    )
    .map_err(|error| error.to_string())?;
    tx.execute(
        "UPDATE intake_sources SET report = NULL
         WHERE host != ?1 AND polled < strftime('%Y-%m-%dT%H:%M:%SZ', ?2, '-5 minutes')",
        params![host, at],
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
    let line = failure.map(cut);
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

/// The oldest poll of a live intake: a tick records every source it polls, so a row 5 minutes
/// behind the newest is one no intake polls any more.
pub(crate) const LIVE_SINCE: &str =
    "(SELECT strftime('%Y-%m-%dT%H:%M:%SZ', max(polled), '-5 minutes') FROM intake_sources)";

/// Why the intake cannot read `repo`, as its last live poll failed it and no live poll read it
/// cleanly, or None while that is not known.
pub fn unreadable(db: &Connection, repo: &str) -> rusqlite::Result<Option<String>> {
    let why: Option<String> = db
        .query_row(
            &format!(
                "SELECT 'the intake on ' || host || ' cannot read ' || repo || ' since '
                   || failing_since || ': ' || error
                 FROM intake_repos AS failing
                 WHERE lower(repo) = lower(?1) AND error IS NOT NULL AND polled >= {LIVE_SINCE}
                   AND NOT EXISTS (SELECT 1 FROM intake_repos AS clean
                     WHERE lower(clean.repo) = lower(?1) AND clean.error IS NULL
                     AND clean.polled >= {LIVE_SINCE})
                 ORDER BY failing_since LIMIT 1"
            ),
            [repo],
            |row| row.get(0),
        )
        .optional()?;
    Ok(why.map(|why| why.split_whitespace().collect::<Vec<_>>().join(" ")))
}

/// The intake's banner: when no source polled in the last 5 minutes, or else which fail, on which
/// host and why. A source that has not reported yet reads `retries`. A tick records every source it
/// polls, so a row 5 minutes behind the newest is one no intake polls any more, and is left out.
pub fn intake_banner(db: &Connection) -> rusqlite::Result<Option<String>> {
    db.query_row(
        &format!(
            "SELECT CASE WHEN newest < strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-5 minutes')
           THEN 'the intake has not polled since ' || newest
             || ': waits on GitHub, Linear and Slack cannot fire'
           ELSE (SELECT group_concat('the intake on ' || host || CASE WHEN report IS NULL
               THEN ' retries ' ELSE ' fails to poll ' END || source || ' since ' || failing_since
               || ': ' || error, '; ') FROM intake_sources WHERE error IS NOT NULL
               AND polled >= {LIVE_SINCE})
           END
         FROM (SELECT max(polled) AS newest FROM intake_sources)"
        ),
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

/// Whether this machine only views: `priory inbox read` then sends its `ReadLine` to the daemon,
/// which sends the read of a note on the factory's log.
pub fn view_only(db: &Connection) -> Result<bool, String> {
    crate::runners::local_consumer(db)
        .map(|(_, viewing)| viewing)
        .map_err(|error| error.to_string())
}

/// `priory inbox read SEQ` on a runner: marks report `seq` read. A runner of several also sends the
/// read of a note of its own to the log, so the copies on view-only machines leave their desks.
pub fn read_by_person(db: &mut Connection, seq: i64) -> Result<String, String> {
    let error = |error: rusqlite::Error| error.to_string();
    let me = crate::runners::me(db).map_err(error)?;
    crate::notes::read(db, seq, me.as_deref()).map_err(error)?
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

    /// The error and poll time recorded for `github` by the intake on `a`, and how many reports
    /// were posted.
    fn github(db: &Connection) -> (Option<String>, String, i64) {
        db.query_row(
            "SELECT error, polled, (SELECT count(*) FROM inbox WHERE type = ?1)
             FROM intake_sources WHERE host = 'a' AND source = 'github'",
            [REPORT],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap()
    }

    /// The unread reports' lines.
    fn unread(db: &Connection) -> Vec<String> {
        let mut statement = db
            .prepare(
                "SELECT json_extract(data, '$.line') FROM inbox WHERE type = ?1 AND read IS NULL",
            )
            .unwrap();
        statement
            .query_map([REPORT], |row| row.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    }

    #[test]
    fn a_posted_line_keeps_4000_characters_and_one_past_is_refused() {
        let db = crate::state::memory();
        let full = "a".repeat(LINE_MAX);

        post(&db, "backup", &full, None).unwrap();
        let refused = post(&db, "backup", &format!("{full}b"), None).unwrap_err();

        assert_eq!(unread(&db), [full]);
        assert!(refused.contains("4001 characters"), "{refused}");
    }

    #[test]
    fn priorys_own_long_line_is_cut_with_an_ellipsis() {
        let db = crate::state::memory();

        report(&db, "priory", &"a".repeat(LINE_MAX + 10)).unwrap();

        let line = unread(&db).remove(0);
        assert_eq!(line.chars().count(), LINE_MAX);
        assert!(line.ends_with("a…"), "{line}");
    }

    #[test]
    fn a_poll_older_than_the_recorded_one_changes_nothing() {
        let mut db = crate::state::memory();
        let poll = |db: &mut Connection, error, at| {
            polled(db, "a", "github", error, at, Duration::ZERO).unwrap();
        };
        poll(&mut db, None, "2026-12-03T08:00:10Z");

        poll(&mut db, Some("HTTP 502"), "2026-12-03T08:00:05Z");

        assert_eq!(github(&db), (None, "2026-12-03T08:00:10Z".to_owned(), 0));
    }

    #[test]
    fn two_polls_in_the_same_second_both_apply_in_their_order() {
        let mut db = crate::state::memory();
        let at = "2026-12-03T08:00:10Z";
        polled(&mut db, "a", "github", Some("HTTP 502"), at, Duration::ZERO).unwrap();
        assert_eq!(github(&db), (Some("HTTP 502".to_owned()), at.to_owned(), 1));

        polled(&mut db, "a", "github", None, at, Duration::ZERO).unwrap();

        assert_eq!(github(&db), (None, at.to_owned(), 1));
        assert!(
            unread(&db).is_empty(),
            "the clean poll marks the report read"
        );
    }

    #[test]
    fn two_hosts_polling_one_source_keep_their_own_health_and_the_banner_names_the_failing_one() {
        let mut db = crate::state::memory();
        let now = priory_runtime::clock::wall();
        let at = |seconds: i64| {
            (now - jiff::SignedDuration::from_secs(seconds))
                .strftime("%Y-%m-%dT%H:%M:%SZ")
                .to_string()
        };
        let alarm = Duration::from_secs(15 * 60);
        // The two intakes poll in turn, as a runner's stray intake and the diocese's do.
        for seconds in [1200, 900, 600, 300, 60] {
            polled(
                &mut db,
                "runner",
                "github",
                Some("HTTP 401"),
                &at(seconds),
                alarm,
            )
            .unwrap();
            polled(&mut db, "diocese", "github", None, &at(seconds - 1), alarm).unwrap();
        }

        assert_eq!(
            intake_banner(&db).unwrap().as_deref(),
            Some(
                format!(
                    "the intake on runner fails to poll github since {}: HTTP 401",
                    at(1200)
                )
                .as_str()
            ),
            "the good polls of another host neither clear the failure nor reset its start"
        );
        assert_eq!(unread(&db), ["github on runner: HTTP 401"]);
    }

    #[test]
    fn a_stopped_intake_s_failure_leaves_the_desk_5_minutes_after_another_intake_polls() {
        let mut db = crate::state::memory();
        polled(
            &mut db,
            "runner",
            "github",
            Some("HTTP 401"),
            "2026-12-03T08:00:00Z",
            Duration::ZERO,
        )
        .unwrap();
        polled(
            &mut db,
            "diocese",
            "github",
            None,
            "2026-12-03T08:04:59Z",
            Duration::ZERO,
        )
        .unwrap();
        assert_eq!(unread(&db), ["github on runner: HTTP 401"]);

        polled(
            &mut db,
            "diocese",
            "github",
            None,
            "2026-12-03T08:05:01Z",
            Duration::ZERO,
        )
        .unwrap();

        assert!(unread(&db).is_empty(), "{:?}", unread(&db));
    }

    #[test]
    fn a_polled_message_without_a_host_records_under_a_question_mark() {
        let mut db = crate::state::memory();
        let factory = priory_factory::factory::Factory::default();
        let message = Message::new(
            POLLED,
            serde_json::json!({ "sources": { "github": "HTTP 502" } }),
        )
        .subject("intake")
        .time("2026-12-03T08:00:00Z".parse().unwrap());
        let tx = db.transaction().unwrap();

        assert!(heard(&tx, &message, &factory).unwrap());

        let host: String = tx
            .query_row(
                "SELECT host FROM intake_sources WHERE source = 'github'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(host, "?");
    }

    /// Each `intake_repos` row as host, repo, error and failing since.
    fn repos(db: &Connection) -> Vec<(String, String, Option<String>, Option<String>)> {
        let mut statement = db
            .prepare(
                "SELECT host, repo, error, failing_since FROM intake_repos ORDER BY host, repo",
            )
            .unwrap();
        statement
            .query_map([], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    }

    #[test]
    fn a_polled_message_records_each_repo_and_keeps_when_it_began_to_fail() {
        let mut db = crate::state::memory();
        let factory = priory_factory::factory::Factory::default();
        let hear = |db: &mut Connection, at: &str, repos: serde_json::Value| {
            let message = Message::new(
                POLLED,
                serde_json::json!({ "host": "a", "sources": { "github": null }, "repos": repos }),
            )
            .subject("intake")
            .time(at.parse().unwrap());
            let tx = db.transaction().unwrap();
            assert!(heard(&tx, &message, &factory).unwrap());
            tx.commit().unwrap();
        };
        let (first, second) = ("2026-12-03T08:00:00Z", "2026-12-03T08:01:00Z");
        hear(
            &mut db,
            first,
            serde_json::json!({ "owner/a": "HTTP 404", "owner/b": null, "owner/c": null }),
        );

        hear(
            &mut db,
            second,
            serde_json::json!({ "owner/a": "HTTP 404", "owner/b": "HTTP 502" }),
        );

        let failing = |since: &str| Some(since.to_owned());
        assert_eq!(
            repos(&db),
            [
                (
                    "a".into(),
                    "owner/a".into(),
                    failing("HTTP 404"),
                    failing(first)
                ),
                (
                    "a".into(),
                    "owner/b".into(),
                    failing("HTTP 502"),
                    failing(second)
                ),
            ]
        );

        polled_repos(&mut db, "a", [("owner/a", None)], "2026-12-03T08:02:00Z").unwrap();

        assert_eq!(repos(&db), [("a".into(), "owner/a".into(), None, None)]);
    }

    #[test]
    fn a_polled_message_without_repos_leaves_them_as_they_were() {
        let mut db = crate::state::memory();
        let factory = priory_factory::factory::Factory::default();
        polled_repos(
            &mut db,
            "a",
            [("owner/a", Some("HTTP 404"))],
            "2026-12-03T08:00:00Z",
        )
        .unwrap();
        let message = Message::new(
            POLLED,
            serde_json::json!({ "host": "a", "sources": { "github": null } }),
        )
        .subject("intake")
        .time("2026-12-03T08:01:00Z".parse().unwrap());
        let tx = db.transaction().unwrap();

        assert!(heard(&tx, &message, &factory).unwrap());

        assert_eq!(repos(&tx).len(), 1);
    }

    #[test]
    fn the_banner_leaves_out_a_source_no_intake_polls_any_more() {
        let db = crate::state::memory();
        db.execute_batch(
            "INSERT INTO intake_sources (host, source, polled, error, failing_since)
             VALUES ('a', 'github', strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-30 seconds'), 'HTTP 502',
                 '2026-12-03T07:00:00Z'),
               ('a', 'slack', '2026-12-02T08:11:27Z', 'not_authed', '2026-12-02T08:00:00Z');",
        )
        .unwrap();

        assert_eq!(
            intake_banner(&db).unwrap().as_deref(),
            Some("the intake on a retries github since 2026-12-03T07:00:00Z: HTTP 502")
        );
    }
}
