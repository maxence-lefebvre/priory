//! The inbox reads of a quiet pass: each finds the rows its old SQL found, and steps through no
//! full scan of the inbox.

use super::*;
use crate::state::{full_scans, query_plan, vm_steps};
use jiff::Timestamp;
use rusqlite::params;
use serde_json::Value;

/// The inbox rows that fill a busy factory's inbox, which no pass should read.
const NOISE: i64 = 5_000;

/// 40 tasks, the first 20 active; claims of the keys of tasks 1 to 9, the first 5 and the 9th
/// by `desktop`, the 9th ended failed; and in the inbox, `NOISE` ignored rows, a created request
/// per task, 24 unaccepted requests over the keys of tasks 1 to 12, waiting and skipped requests
/// whose claims are active or ended, and two intake reports, one of them read.
fn busy() -> Connection {
    let db = crate::state::memory();
    db.execute_batch(&format!(
        "WITH RECURSIVE n (i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 40)
         INSERT INTO tasks (id, key, workflow, step, state, trigger, source)
           SELECT i, 'cli:t' || i, 'build', 'code', iif(i <= 20, 'asleep', 'done'), 'cli', 'c' || i
           FROM n;
         WITH RECURSIVE n (i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 9)
         INSERT INTO claims (key, runner, request, hold)
           SELECT 'cli:t' || i, iif(i <= 5 OR i = 9, 'desktop', 'laptop'), 'c' || i,
             iif(i = 9, 'ended', 'waiting') FROM n;
         INSERT INTO claim_subjects (key, subject, workflow) SELECT key, 'github:o/r#' || substr(key, 6),
           'build' FROM claims;
         INSERT INTO claim_ends (key, outcome) VALUES ('cli:t9', 'failed');
         WITH RECURSIVE n (i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < {NOISE})
         INSERT INTO inbox (id, type, subject, time, data, links, outcome)
           SELECT 'f' || i, 'github.check_run.completed', 'github:o/r#1', '2026-12-01T00:00:00Z',
             '{{}}', '[]', 'ignored' FROM n;
         INSERT INTO inbox (id, type, subject, time, data, links, outcome, task)
           SELECT source, 'factory.task.requested', key, '2026-12-01T00:00:00Z', '{{}}', '[]',
             'created', id FROM tasks;
         WITH RECURSIVE n (i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 24)
         INSERT INTO inbox (id, type, subject, time, data, links, outcome)
           SELECT 'u' || i, 'factory.task.requested', 'cli:t' || ((i - 1) % 12 + 1),
             '2026-12-01T00:00:00Z', json_object('title', 'request ' || i), '[]', 'unaccepted'
           FROM n;
         INSERT INTO inbox (id, type, subject, time, data, links, outcome, reason) VALUES
           ('w1', 'factory.task.requested', 'cli:w1', '2026-12-01T00:00:00Z', '{{}}', '[]',
             'elsewhere', 'waiting: github:o/r#1 is active as cli:t1'),
           ('w9', 'factory.task.requested', 'cli:w9', '2026-12-01T00:00:00Z', '{{}}', '[]',
             'elsewhere', 'waiting: github:o/r#9 is active as cli:t9'),
           ('s1', 'factory.task.requested', 'cli:s1', '2026-12-01T00:00:00Z', '{{}}', '[]',
             'skipped', 'skipped: github:o/r#1 is held by cli:t1 in workflow build'),
           ('s9', 'factory.task.requested', 'cli:s9', '2026-12-01T00:00:00Z', '{{}}', '[]',
             'skipped', 'skipped: github:o/r#9 is held by cli:t9 in workflow build');
         INSERT INTO inbox (id, type, subject, time, data, links, outcome, read) VALUES
           ('r1', 'priory.report', 'intake', '2026-12-01T00:00:00Z', '{{\"line\": \"cannot poll\"}}',
             '[]', 'report', NULL),
           ('r2', 'priory.report', 'intake', '2026-12-01T00:00:00Z', '{{\"line\": \"read\"}}',
             '[]', 'report', '2026-12-01T00:00:00Z');"
    ))
    .unwrap();
    db
}

/// The first column of each row `sql` returns with `params`, as text.
fn column(db: &Connection, sql: &str, params: impl rusqlite::Params) -> Vec<String> {
    db.prepare(sql)
        .unwrap()
        .query_map(params, |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

#[test]
fn settle_finds_the_requests_of_its_own_keys_through_the_unaccepted_index() {
    let mut db = busy();
    let old = OWN.replace("ORDER BY +seq", "ORDER BY seq");

    let (own, scanned) = full_scans(&mut db, |db| column(db, OWN, ["desktop"]));
    let (by_seq, scanned_by_seq) = full_scans(&mut db, |db| column(db, &old, ["desktop"]));

    let expected: Vec<String> = (1..=24)
        .filter(|i| (i - 1) % 12 < 5)
        .map(|i| format!("u{i}"))
        .collect();
    assert_eq!(own, expected);
    assert_eq!(own, by_seq);
    assert!(query_plan(&db, OWN).contains("INDEX inbox_unaccepted"));
    assert!(scanned < 100, "{scanned} full scan steps");
    assert!(scanned_by_seq >= NOISE, "{scanned_by_seq} full scan steps");
}

#[test]
fn offer_finds_the_requests_of_unheld_keys_through_the_unaccepted_index() {
    let mut db = busy();
    let old = UNHELD.replace("ORDER BY +seq", "ORDER BY seq");

    let (unheld, scanned) = full_scans(&mut db, |db| column(db, UNHELD, []));
    let (by_seq, scanned_by_seq) = full_scans(&mut db, |db| column(db, &old, []));

    let expected: Vec<String> = (1..=24)
        .filter(|i| (i - 1) % 12 + 1 >= 9)
        .map(|i| format!("u{i}"))
        .collect();
    assert_eq!(unheld, expected);
    assert_eq!(unheld, by_seq);
    assert!(scanned < 100, "{scanned} full scan steps");
    assert!(scanned_by_seq >= NOISE, "{scanned_by_seq} full scan steps");
}

#[test]
fn the_waiting_keys_are_listed_through_the_unaccepted_index() {
    let mut db = busy();
    let old = format!("SELECT subject FROM inbox WHERE {WAITING} ORDER BY seq");

    let (rows, scanned) = full_scans(&mut db, |db| unaccepted_rows(db).unwrap());
    let (by_seq, scanned_by_seq) = full_scans(&mut db, |db| column(db, &old, []));

    let keys: Vec<&str> = rows
        .iter()
        .map(|row| row["key"].as_str().unwrap())
        .collect();
    assert_eq!(keys, ["cli:t9", "cli:t10", "cli:t11", "cli:t12"]);
    assert_eq!(keys, by_seq);
    assert!(scanned < 100, "{scanned} full scan steps");
    assert!(scanned_by_seq >= NOISE, "{scanned_by_seq} full scan steps");
}

#[test]
fn adopt_reads_the_tasks_first_and_finds_the_requests_a_join_finds() {
    let db = busy();
    let old = UNCLAIMED.replace("CROSS JOIN", "JOIN");
    let keys = |db: &Connection, sql: &str| -> Vec<String> {
        db.prepare(sql)
            .unwrap()
            .query_map(params!["desktop", crate::tools::LEAD_TRIGGER], |row| {
                Ok(format!(
                    "{} {}",
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?
                ))
            })
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    };

    let unclaimed = keys(&db, UNCLAIMED);
    let joined = keys(&db, &old);

    let expected: Vec<String> = (6..=40)
        .filter(|i| *i != 9)
        .map(|i| format!("cli:t{i} c{i}"))
        .collect();
    assert_eq!(unclaimed, expected);
    assert_eq!(unclaimed, joined);
    let plan = query_plan(&db, UNCLAIMED);
    assert!(plan.starts_with("SCAN tasks"), "{plan}");
    assert!(query_plan(&db, &old).starts_with("SCAN inbox"));
}

#[test]
fn reoffer_reads_the_waiting_and_skipped_requests_through_the_offered_index() {
    let mut db = busy();
    let reoffered = |db: &mut Connection| -> (usize, Vec<String>, i64) {
        let ((count, rows), scanned) = full_scans(db, |db| {
            let tx = db.transaction().unwrap();
            let count = crate::subjects::reoffer(&tx).unwrap();
            let rows = column(
                &tx,
                "SELECT id || ' ' || outcome FROM inbox WHERE id IN ('w1', 'w9', 's1', 's9') ORDER BY id",
                [],
            );
            tx.rollback().unwrap();
            (count, rows)
        });
        (count, rows, scanned)
    };

    let (count, rows, scanned) = reoffered(&mut db);
    let plans = [
        query_plan(&db, crate::subjects::REOFFER_WAITED),
        query_plan(&db, crate::subjects::REOFFER_HELD),
    ];
    db.execute_batch("DROP INDEX inbox_offered").unwrap();
    let (unindexed_count, unindexed_rows, unindexed) = reoffered(&mut db);

    assert_eq!(count, 2);
    assert_eq!(
        rows,
        [
            "s1 skipped",
            "s9 unaccepted",
            "w1 elsewhere",
            "w9 unaccepted"
        ]
    );
    assert_eq!((count, &rows), (unindexed_count, &unindexed_rows));
    for plan in plans {
        assert!(plan.contains("INDEX inbox_offered"), "{plan}");
    }
    assert!(scanned < 100, "{scanned} full scan steps");
    assert!(unindexed >= NOISE, "{unindexed} full scan steps");
}

#[test]
fn the_desk_reads_the_unread_reports_through_their_index() {
    let mut db = busy();
    let now: Timestamp = "2026-12-23T00:00:00Z".parse().unwrap();
    let reports = |items: &[Value]| -> Vec<String> {
        items
            .iter()
            .filter(|item| item["kind"] == "report")
            .map(|item| item["what"].as_str().unwrap_or_default().to_owned())
            .collect()
    };

    let (items, scanned) = full_scans(&mut db, |db| crate::listing::unseen(db, now).unwrap());
    let plan = query_plan(&db, &crate::listing::desk_items());
    db.execute_batch("DROP INDEX inbox_unread_reports").unwrap();
    let (unindexed_items, unindexed) =
        full_scans(&mut db, |db| crate::listing::unseen(db, now).unwrap());

    assert_eq!(reports(&items), ["intake: cannot poll"]);
    assert_eq!(items, unindexed_items);
    assert!(plan.contains("INDEX inbox_unread_reports"), "{plan}");
    assert!(
        unindexed - scanned >= NOISE,
        "{scanned} full scan steps, {unindexed} without the index"
    );
}

#[test]
fn the_desk_reads_the_last_day_of_the_inbox_and_not_the_rest() {
    let day = |db: &Connection| {
        db.execute_batch(
            "UPDATE tasks SET state = 'held' WHERE id = 3;
             INSERT INTO holds (task, reason, kind, resource, resume, created)
               VALUES (3, 'waits for #7', 'merge', 'github:o/r#7', 'queued',
                 '2026-12-22T00:00:00Z');
             INSERT INTO owns (task, resource) VALUES (1, 'github:o/r#1');
             INSERT INTO inbox (id, type, subject, time, data, links, outcome, task) VALUES
               ('d1', 'github.pull_request.comment', NULL, '2026-12-22T12:00:00Z',
                 '{\"repo\": \"o/r\", \"pull_request\": 1, \"body\": \"unrouted\"}', '[]',
                 'ignored', NULL),
               ('d2', 'github.pull_request.comment', NULL, '2026-12-22T12:00:00Z',
                 '{\"repo\": \"o/r\", \"pull_request\": 1, \"actor\": \"a\"}', '[]',
                 'outsider', NULL),
               ('d3', 'github.pull_request.comment', NULL, '2026-12-22T12:00:00Z',
                 '{\"repo\": \"o/r\", \"pull_request\": 2, \"body\": \"unheard\"}', '[]',
                 'kept', 2),
               ('d4', 'factory.intake.dropped', NULL, '2026-12-22T12:00:00.5Z',
                 '{\"key\": \"cli:new\", \"script\": \"pre.sh\"}', '[]', 'dropped', NULL),
               ('d5', 'github.pull_request.closed', NULL, '2026-12-01T00:00:00Z',
                 '{\"repo\": \"o/r\", \"pull_request\": 7, \"merged\": false}', '[]',
                 'noted', NULL);",
        )
        .unwrap();
    };
    let home = std::env::temp_dir().join(format!("priory-desk-day-{}", std::process::id()));
    let now: Timestamp = "2026-12-23T00:00:00Z".parse().unwrap();
    let desk = |db: &mut Connection| crate::listing::desk(db, &home, true, now).unwrap();
    let mut small = busy();
    // The day's rows take the seqs they take after the noise of `large`, as listed rows show them.
    small
        .execute(
            "UPDATE sqlite_sequence SET seq = seq + ?1 WHERE name = 'inbox'",
            [NOISE],
        )
        .unwrap();
    day(&small);
    let mut large = busy();
    large
        .execute_batch(&format!(
            "WITH RECURSIVE n (i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < {NOISE})
             INSERT INTO inbox (id, type, subject, time, data, links, outcome)
               SELECT 'old' || i, 'github.pull_request.closed', NULL, '2026-12-01T00:00:00Z',
                 json_object('repo', 'o/r', 'pull_request', 1000 + i, 'merged', false), '[]',
                 'ignored' FROM n"
        ))
        .unwrap();
    day(&large);

    let (listed, steps) = vm_steps(&mut small, desk);
    let (listed_large, steps_large) = vm_steps(&mut large, desk);

    assert_eq!(
        listed["counts"],
        serde_json::json!({"asleep": 19, "snoozed": 0, "unrouted": 1, "unheard": 1,
            "dropped": 1, "outsider": 1})
    );
    assert_eq!(listed, listed_large);
    assert!(
        steps_large - steps < 1_000,
        "{steps} steps, {steps_large} with {NOISE} more rows before the day"
    );
    assert!(query_plan(&small, crate::listing::BEFORE_DAY).contains("INDEX inbox_by_day"));
}
