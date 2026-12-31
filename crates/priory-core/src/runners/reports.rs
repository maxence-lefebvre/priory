//! A runner posts each report of its tasks on the log, and every other machine keeps the newest
//! post, so every view shows every runner's reports. A person's pick or comment verb on another
//! runner's report goes to that runner, which applies it and says so (docs/daemon/runners.md).

use super::{Error, send, stamped, submission};
use crate::sections::anchors::Anchor;
use crate::sections::{self, Choice, Comment, Remark};
use crate::trace::Trace;
use herdr_bus::Message;
use priory_factory::factory::Factory;
use priory_intake::intake::{REPORT_APPLIED, REPORT_COMMENTED, REPORT_POSTED};
use rusqlite::{OptionalExtension, Transaction, params};
use serde_json::{Value, json};

/// How many reports one tick posts.
const CHUNK: i64 = 20;
/// The most bytes of report one post holds, as JSON text in its `body`, which keeps the post
/// under 64 KB like the log's other posts. A longer report goes in numbered parts.
const PART: usize = 60 * 1024;
/// The most bytes a report posts whole, in parts: past that its sections stay on its runner.
const WHOLE: usize = 512 * 1024;
/// The most parts a machine reading the log puts back together.
const PARTS: i64 = 16;
/// How old a report from before this runner began posting may be to post.
const BACKFILL: &str = "-30 days";
/// How many of those reports post at most, the newest first.
const HISTORY: i64 = 30;
/// How many of them post in one minute, so the log and older runners' inboxes take them slowly.
const PACE: i64 = 3;
/// How long the parts of a revision that never completes wait, in seconds.
const STALE: i64 = 3600;

/// Posts each report of runner `me` whose revision moved since it last posted it. A report
/// written before this runner began posting is history: the 30 newest of the last 30 days post,
/// 3 a minute, newest first.
pub(super) fn post(tx: &Transaction, me: &str, factory: &Factory) -> rusqlite::Result<()> {
    if tx.execute("DELETE FROM report_replay", [])? > 0 {
        replay(tx, Some(me), factory)?;
    }
    prune(tx)?;
    let changed = due(tx)?;
    for (task, key, revision, written, put) in changed {
        let Some(mut report) = sections::show_local(tx, Some(task))? else {
            continue;
        };
        let text = report.to_string();
        let data = json!({
            "runner": me, "task": task, "key": key, "revision": revision, "written": written,
            "put": put,
        });
        let mut posts = Vec::new();
        if text.len() > WHOLE {
            report["sections"] = json!([]);
            posts.push((json!({"report": report, "cut": text.len()}), String::new()));
        } else if escaped(&text) <= PART {
            posts.push((json!({"report": report}), String::new()));
        } else {
            let parts = pieces(&text, PART);
            for (part, body) in parts.iter().enumerate() {
                let fields = json!({"part": part, "parts": parts.len(), "body": body});
                posts.push((fields, format!("/{part}")));
            }
        }
        for (fields, suffix) in posts {
            let mut data = data.clone();
            for (field, value) in fields.as_object().into_iter().flatten() {
                data[field] = value.clone();
            }
            let message = stamped(
                REPORT_POSTED,
                data,
                &format!("report/{me}/{task}/{revision}{suffix}"),
            );
            send(tx, &message.subject(&key))?;
        }
        tx.execute(
            "INSERT INTO report_posts (task, revision) VALUES (?1, ?2)
             ON CONFLICT (task) DO UPDATE SET revision = excluded.revision",
            params![task, revision],
        )?;
    }
    Ok(())
}

/// A report to post: its task, key, revision, the revision its agent wrote last, and when it was
/// written.
type Due = (i64, String, i64, i64, String);

/// The reports to post now: those posted before whose revision moved and those written since
/// this runner began posting, then the history `PACE` allows this minute.
fn due(tx: &Transaction) -> rusqlite::Result<Vec<Due>> {
    let select = "SELECT reports.task, tasks.key, reports.revision,
           coalesce(report_writes.revision, reports.revision), reports.put
         FROM reports JOIN tasks ON tasks.id = reports.task
         LEFT JOIN report_writes ON report_writes.task = reports.task
         LEFT JOIN report_posts ON report_posts.task = reports.task";
    let row = |row: &rusqlite::Row| -> rusqlite::Result<Due> {
        Ok((
            row.get(0)?,
            row.get(1)?,
            row.get(2)?,
            row.get(3)?,
            row.get(4)?,
        ))
    };
    let mut due = tx
        .prepare(&format!(
            "{select}
             WHERE reports.revision IS NOT report_posts.revision
               AND (report_posts.task IS NOT NULL
                 OR reports.put >= (SELECT since FROM report_history))
             ORDER BY reports.put, reports.task LIMIT ?1"
        ))?
        .query_map([CHUNK], row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let history = tx
        .prepare(&format!(
            "{select}
             WHERE reports.task IN (SELECT task FROM reports
                 WHERE put < (SELECT since FROM report_history)
                   AND put >= strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '{BACKFILL}')
                 ORDER BY put DESC, task DESC LIMIT ?1)
               AND report_posts.task IS NULL
               AND unixepoch('now') >= (SELECT next FROM report_history)
             ORDER BY reports.put DESC, reports.task DESC LIMIT ?2"
        ))?
        .query_map([HISTORY, PACE], row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    if !history.is_empty() {
        tx.execute("UPDATE report_history SET next = unixepoch('now') + 60", [])?;
    }
    due.extend(history);
    Ok(due)
}

/// Drops the parts of a revision that waited longer than `STALE` to complete.
fn prune(tx: &Transaction) -> rusqlite::Result<()> {
    tx.execute(
        "DELETE FROM report_parts WHERE received < unixepoch('now') - ?1",
        [STALE],
    )?;
    Ok(())
}

/// How many bytes `text` takes as a JSON string, without its quotes.
fn escaped(text: &str) -> usize {
    text.chars().map(escaped_char).sum()
}

fn escaped_char(c: char) -> usize {
    match c {
        '"' | '\\' | '\n' | '\r' | '\t' | '\u{8}' | '\u{c}' => 2,
        c if c < ' ' => 6,
        c => c.len_utf8(),
    }
}

/// Cuts `text` at character boundaries into pieces that each take at most `max` bytes as JSON
/// strings.
fn pieces(text: &str, max: usize) -> Vec<&str> {
    let mut pieces = Vec::new();
    let (mut start, mut size) = (0, 0);
    for (at, c) in text.char_indices() {
        let width = escaped_char(c);
        if size + width > max {
            pieces.push(&text[start..at]);
            (start, size) = (at, 0);
        }
        size += width;
    }
    pieces.push(&text[start..]);
    pieces
}

/// Keeps another runner's report post, its newest revision over the older. A report in parts
/// waits in `report_parts` until every part of its revision is there, and the older revision
/// shows until then. The inbox keeps no report post, so a post read again changes nothing.
pub(crate) fn mirror(
    tx: &Transaction,
    data: &Value,
    me: Option<&str>,
    factory: &Factory,
) -> rusqlite::Result<()> {
    let runner = data["runner"]
        .as_str()
        .filter(|runner| me != Some(*runner) && factory.runners.contains_key(*runner));
    let (Some(runner), Some(task), Some(key), Some(revision), Some(written), Some(put)) = (
        runner,
        data["task"].as_i64(),
        data["key"].as_str(),
        data["revision"].as_i64(),
        data["written"].as_i64(),
        data["put"].as_str(),
    ) else {
        return Ok(());
    };
    let report = match (
        data["part"].as_i64(),
        data["parts"].as_i64(),
        data["body"].as_str(),
    ) {
        (Some(part), Some(parts), Some(body)) if (0..parts).contains(&part) && parts <= PARTS => {
            let Some(report) = assembled(tx, runner, task, revision, part, parts, body)? else {
                return Ok(());
            };
            report
        }
        _ => data["report"].clone(),
    };
    if !report.is_object() || report.to_string().len() > WHOLE {
        return Ok(());
    }
    tx.execute(
        "INSERT INTO remote_reports (runner, task, key, revision, written, put, report, cut)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
         ON CONFLICT (runner, task) DO UPDATE SET key = excluded.key,
           revision = excluded.revision, written = excluded.written, put = excluded.put,
           report = excluded.report, cut = excluded.cut
         WHERE excluded.revision > remote_reports.revision",
        params![
            runner,
            task,
            key,
            revision,
            written,
            put,
            report.to_string(),
            data["cut"].as_i64()
        ],
    )?;
    tx.execute(
        "DELETE FROM report_parts WHERE runner = ?1 AND task = ?2 AND revision <=
           (SELECT revision FROM remote_reports WHERE runner = ?1 AND task = ?2)",
        params![runner, task],
    )?;
    Ok(())
}

/// Keeps one part of a report's revision, and returns the report once all `parts` are there. A
/// part of a revision older than the one shown or another part's is dropped, as is one bigger than
/// a runner posts and every part of a revision past `WHOLE` in all.
fn assembled(
    tx: &Transaction,
    runner: &str,
    task: i64,
    revision: i64,
    part: i64,
    parts: i64,
    body: &str,
) -> rusqlite::Result<Option<Value>> {
    let shown: Option<i64> = tx
        .query_row(
            "SELECT revision FROM remote_reports WHERE runner = ?1 AND task = ?2",
            params![runner, task],
            |row| row.get(0),
        )
        .optional()?;
    let newer: bool = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM report_parts
           WHERE runner = ?1 AND task = ?2 AND revision > ?3)",
        params![runner, task, revision],
        |row| row.get(0),
    )?;
    if shown.is_some_and(|shown| shown >= revision) || newer || escaped(body) > PART {
        return Ok(None);
    }
    prune(tx)?;
    tx.execute(
        "DELETE FROM report_parts WHERE runner = ?1 AND task = ?2 AND revision < ?3",
        params![runner, task, revision],
    )?;
    let held: i64 = tx.query_row(
        "SELECT coalesce(sum(length(CAST(body AS BLOB))), 0) FROM report_parts
         WHERE runner = ?1 AND task = ?2 AND revision = ?3 AND part != ?4",
        params![runner, task, revision, part],
        |row| row.get(0),
    )?;
    if held as usize + body.len() > WHOLE {
        tx.execute(
            "DELETE FROM report_parts WHERE runner = ?1 AND task = ?2 AND revision = ?3",
            params![runner, task, revision],
        )?;
        return Ok(None);
    }
    tx.execute(
        "INSERT OR IGNORE INTO report_parts (runner, task, revision, part, parts, body, received)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, unixepoch('now'))",
        params![runner, task, revision, part, parts, body],
    )?;
    let bodies = tx
        .prepare(
            "SELECT body FROM report_parts
             WHERE runner = ?1 AND task = ?2 AND revision = ?3 AND parts = ?4 ORDER BY part",
        )?
        .query_map(params![runner, task, revision, parts], |row| {
            row.get::<_, String>(0)
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    if bodies.len() as i64 != parts {
        return Ok(None);
    }
    Ok(serde_json::from_str(&bodies.concat()).ok())
}

/// Mirrors every report post that a build before report posts recorded as `ignored`, in log
/// order, and removes it from the inbox, which keeps none.
pub(crate) fn replay(
    tx: &Transaction,
    me: Option<&str>,
    factory: &Factory,
) -> rusqlite::Result<()> {
    let read = tx
        .prepare(
            "SELECT seq, data FROM inbox WHERE type = ?1 AND outcome = 'ignored' ORDER BY seq",
        )?
        .query_map([REPORT_POSTED], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<Vec<(i64, String)>>>()?;
    for (seq, data) in read {
        mirror(
            tx,
            &serde_json::from_str(&data).unwrap_or_default(),
            me,
            factory,
        )?;
        tx.execute("DELETE FROM inbox WHERE seq = ?1", [seq])?;
    }
    Ok(())
}

/// Applies a pick or comment verb another machine sent to a report of runner `me`, through the
/// checks of the local verb, and queues its outcome for the log. Returns the inbox outcome.
pub(super) fn apply(
    tx: &Transaction,
    message: &Message,
    me: &str,
    trace: &Trace,
) -> Result<&'static str, Error> {
    let data = &message.data;
    let task = data["task"].as_i64().unwrap_or_default();
    // A refused write leaves nothing behind, while the message itself is still recorded.
    tx.execute_batch("SAVEPOINT reported")?;
    let done = match message.kind.as_str() {
        // Several comments say `several`, which a release before them refuses as malformed.
        REPORT_COMMENTED if data["comment"] == "several" => {
            match sections::comments::from_message(data) {
                Ok(sent) => sections::comments::send_in(tx, &sent, trace.factory)?,
                Err(why) => Err(why),
            }
        }
        // A comment on a part other than a row by its id says `anchor`, which a release before
        // anchors refuses as malformed rather than storing it on a row.
        REPORT_COMMENTED if data["comment"] == "anchor" => {
            match serde_json::from_value::<Anchor>(data["anchor"].clone()) {
                Ok(anchor) => {
                    let comment = Comment {
                        comment: Remark::Comment,
                        on: String::new(),
                        anchor: Some(anchor),
                        text: data["text"].as_str().map(str::to_owned),
                        expected: data["expected"].as_i64(),
                        session: None,
                        report: Some(task.to_string()),
                    };
                    sections::comment_in(tx, &comment, None, trace.factory)?
                }
                Err(error) => Err(format!("a malformed anchor: {error}")),
            }
        }
        REPORT_COMMENTED => match serde_json::from_value::<Remark>(data["comment"].clone()) {
            Ok(remark) => {
                let comment = Comment {
                    comment: remark,
                    on: data["on"].as_str().unwrap_or_default().to_owned(),
                    anchor: None,
                    text: data["text"].as_str().map(str::to_owned),
                    expected: data["expected"].as_i64(),
                    session: None,
                    report: Some(task.to_string()),
                };
                sections::comment_in(tx, &comment, None, trace.factory)?
            }
            Err(_) => Err(format!(
                "a malformed comment: {} is none of comment, reply, resolve and reopen",
                data["comment"]
            )),
        },
        _ => match (
            data["pick"].as_str(),
            data["option"].as_str(),
            data["expected"].as_i64(),
        ) {
            (Some(pick), Some(option), Some(expected)) => {
                let choice = Choice {
                    pick: pick.to_owned(),
                    option: option.to_owned(),
                    expected,
                    report: Some(task.to_string()),
                };
                sections::pick_in(tx, &choice, trace)?
            }
            _ => Err("a malformed pick: it needs a pick, an option and expected".to_owned()),
        },
    };
    match &done {
        Ok(_) => tx.execute_batch("RELEASE reported")?,
        Err(_) => tx.execute_batch("ROLLBACK TO reported; RELEASE reported")?,
    }
    let submission = submission(message);
    let (outcome, line, why) = match &done {
        Ok(line) => ("applied", Some(line.as_str()), None),
        Err(why) => ("refused", None, Some(why.as_str())),
    };
    let data = json!({
        "runner": me, "task": task, "submission": submission, "outcome": outcome,
        "line": line, "why": why,
    });
    let applied = stamped(
        REPORT_APPLIED,
        data,
        &format!("report-applied/{submission}"),
    );
    send(tx, &applied.subject(format!("{me}:{task}")))?;
    Ok(outcome)
}

/// Records what a runner made of a pick or comment verb sent to one of its reports.
pub(super) fn outcome(tx: &Transaction, message: &Message) -> rusqlite::Result<()> {
    let data = &message.data;
    let outcome = data["outcome"].as_str();
    if !matches!(outcome, Some("applied" | "refused")) {
        return Ok(());
    }
    tx.execute(
        "INSERT OR IGNORE INTO report_outcomes (submission, runner, outcome, line, why)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            data["submission"].as_str(),
            data["runner"].as_str(),
            outcome,
            data["line"].as_str(),
            data["why"].as_str()
        ],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pieces_join_back_to_the_text_and_each_stays_under_its_size_as_a_json_string() {
        let text = "a \"quote\", é, a \\ and a \u{1} control ".repeat(40);
        let pieces = pieces(&text, 64);
        assert_eq!(pieces.concat(), text);
        assert!(pieces.len() > 1);
        for piece in &pieces {
            let json = serde_json::to_string(piece).unwrap();
            assert!(json.len() - 2 <= 64, "{json}");
        }
    }

    #[test]
    fn a_report_in_parts_shows_once_every_part_is_there_and_the_older_revision_until_then() {
        let mut db = crate::state::memory();
        let tx = db.transaction().unwrap();
        tx.execute(
            "INSERT INTO remote_reports (runner, task, key, revision, written, put, report)
             VALUES ('a', 1, 'cli:1', 1, 1, 'now', '{\"greeting\":\"old\"}')",
            [],
        )
        .unwrap();
        let text = json!({"greeting": "new"}).to_string();
        let (head, tail) = text.split_at(5);

        let first = assembled(&tx, "a", 1, 2, 1, 2, tail).unwrap();
        let shown: String = tx
            .query_row("SELECT report FROM remote_reports", [], |row| row.get(0))
            .unwrap();
        let second = assembled(&tx, "a", 1, 2, 0, 2, head).unwrap();
        let stale = assembled(&tx, "a", 1, 1, 0, 2, head).unwrap();

        assert_eq!(
            (first, shown.as_str(), second, stale),
            (
                None,
                "{\"greeting\":\"old\"}",
                Some(json!({"greeting": "new"})),
                None
            )
        );
    }

    /// `count` reports of this runner written before it began posting, the newest an hour old
    /// and each an hour older than the one before.
    fn history(tx: &Transaction, count: i64) {
        for task in 1..=count {
            tx.execute(
                "INSERT INTO tasks (id, key, workflow, step, state, trigger, source)
                 VALUES (?1, 'cli:' || ?1, 'w', 's', 'done', 't', 'e')",
                [task],
            )
            .unwrap();
            tx.execute(
                "INSERT INTO reports (task, revision, report, put)
                 VALUES (?1, 1, '{}', strftime('%Y-%m-%dT%H:%M:%fZ', 'now', -?1 || ' hours'))",
                [task],
            )
            .unwrap();
        }
    }

    /// The tasks `due` posts in one tick, marked posted as `post` marks them.
    fn tick(tx: &Transaction) -> Vec<i64> {
        let due = due(tx).unwrap();
        for (task, _, revision, ..) in &due {
            tx.execute(
                "INSERT INTO report_posts (task, revision) VALUES (?1, ?2)",
                params![task, revision],
            )
            .unwrap();
        }
        due.into_iter().map(|(task, ..)| task).collect()
    }

    #[test]
    fn history_posts_3_reports_a_minute_newest_first_and_30_in_all() {
        let mut db = crate::state::memory();
        let tx = db.transaction().unwrap();
        history(&tx, 40);

        let first = tick(&tx);
        let again = tick(&tx);
        let mut ticks = vec![first.clone()];
        loop {
            tx.execute("UPDATE report_history SET next = 0", [])
                .unwrap();
            let posted = tick(&tx);
            if posted.is_empty() {
                break;
            }
            ticks.push(posted);
        }

        assert_eq!((first, again), (vec![1, 2, 3], vec![]));
        assert!(ticks.iter().all(|posted| posted.len() <= 3), "{ticks:?}");
        assert_eq!(ticks.concat(), (1..=30).collect::<Vec<_>>());
    }

    #[test]
    fn a_report_written_after_posting_began_posts_at_once_beside_the_paced_history() {
        let mut db = crate::state::memory();
        let tx = db.transaction().unwrap();
        history(&tx, 5);
        tx.execute("UPDATE report_history SET next = unixepoch('now') + 60", [])
            .unwrap();
        tx.execute(
            "INSERT INTO tasks (id, key, workflow, step, state, trigger, source)
             VALUES (9, 'cli:9', 'w', 's', 'done', 't', 'e')",
            [],
        )
        .unwrap();
        tx.execute(
            "INSERT INTO reports (task, revision, report, put)
             VALUES (9, 1, '{}', strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '+1 second'))",
            [],
        )
        .unwrap();

        assert_eq!(tick(&tx), [9]);
    }

    /// How many parts wait in `report_parts`, by revision.
    fn waiting(tx: &Transaction) -> Vec<(i64, i64)> {
        tx.prepare(
            "SELECT revision, count(*) FROM report_parts GROUP BY revision ORDER BY revision",
        )
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
    }

    #[test]
    fn a_part_bigger_than_a_runner_posts_and_parts_past_512_kb_in_all_are_dropped() {
        let mut db = crate::state::memory();
        let tx = db.transaction().unwrap();
        let full = "x".repeat(PART);

        let oversize = assembled(&tx, "a", 1, 1, 0, 2, &"x".repeat(PART + 1)).unwrap();
        let kept = waiting(&tx);
        for part in 0..8 {
            assembled(&tx, "a", 1, 2, part, 16, &full).unwrap();
        }
        let eight = waiting(&tx);
        let ninth = assembled(&tx, "a", 1, 2, 8, 16, &full).unwrap();

        assert_eq!(
            (oversize, kept, eight, ninth, waiting(&tx)),
            (None, vec![], vec![(2, 8)], None, vec![])
        );
    }

    #[test]
    fn parts_of_a_revision_that_never_completes_go_after_an_hour_or_at_a_newer_revision() {
        let mut db = crate::state::memory();
        let tx = db.transaction().unwrap();

        assembled(&tx, "a", 1, 2, 0, 2, "{").unwrap();
        assembled(&tx, "a", 1, 3, 0, 2, "{").unwrap();
        let superseded = waiting(&tx);
        let older = assembled(&tx, "a", 1, 2, 1, 2, "}").unwrap();
        tx.execute(
            "UPDATE report_parts SET received = received - ?1 - 1",
            [STALE],
        )
        .unwrap();
        prune(&tx).unwrap();

        assert_eq!(
            (superseded, older, waiting(&tx)),
            (vec![(3, 1)], None, vec![])
        );
    }

    #[test]
    fn several_comments_from_another_machine_apply_together_and_an_unknown_kind_stores_nothing() {
        let factory = sections::comments::tests::factory();
        let mut db = sections::comments::tests::reported(&factory);
        let trace = Trace {
            factory: &factory,
            revision: None,
            machine: None,
            runner: Some("a".into()),
            usage: |_, _| None,
        };
        let comments = json!([{ "row": "r1", "text": "One" }, { "row": "r2", "text": "Two" }]);
        let sent = |comment: &str, submission: &str| {
            let data = json!({ "task": 1, "comment": comment, "comments": comments,
                               "expected": 1, "submission": submission });
            Message::new(REPORT_COMMENTED, data)
        };
        let threads = |tx: &Transaction| -> (i64, i64) {
            tx.query_row(
                "SELECT (SELECT count(*) FROM row_comments), revision FROM reports",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap()
        };
        let tx = db.transaction().unwrap();

        // A release before several comments reads `several` as it reads this unknown kind.
        let unknown = apply(&tx, &sent("plural", "s1"), "a", &trace).unwrap();
        let before = threads(&tx);
        let several = apply(&tx, &sent("several", "s2"), "a", &trace).unwrap();

        assert_eq!((unknown, before), ("refused", (0, 1)));
        assert_eq!((several, threads(&tx)), ("applied", (2, 2)));
    }
}
