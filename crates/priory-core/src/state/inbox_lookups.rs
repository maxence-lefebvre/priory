use super::*;
use rusqlite::StatementStatus;
use rusqlite::trace::{TraceEvent, TraceEventCodes};
use serde_json::{Value, json};
use std::cell::Cell;

thread_local! {
    static SCANNED: Cell<i64> = const { Cell::new(0) };
}

fn count(event: TraceEvent<'_>) {
    if let TraceEvent::Profile(statement, _) = event {
        let rows = statement.get_status(StatementStatus::FullscanStep);
        SCANNED.set(SCANNED.get() + i64::from(rows));
    }
}

/// 199 done tasks, one at its checks gate and one running, and `events` inbox entries about their pull requests and
/// issues.
fn synthetic(events: i64) -> Connection {
    let mut db = memory();
    let tx = db.transaction().unwrap();
    tx.execute_batch(
        "WITH RECURSIVE n (i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 201)
             INSERT INTO tasks (id, key, workflow, step, state, trigger, source, changed)
               SELECT i, 'linear:ENG-' || i, 'w', 's', CASE i WHEN 201 THEN 'running' WHEN 200 THEN 'asleep' ELSE 'done' END, 'cli', 'm' || i,
                 '2026-01-01T00:00:00Z' FROM n;
             INSERT INTO owns (task, resource) SELECT id, key FROM tasks;
             INSERT INTO owns (task, resource)
               SELECT id, 'github:owner/repo@priory/' || id FROM tasks;
             INSERT INTO subscriptions (task, resource)
               SELECT id, 'github:owner/repo#' || id FROM tasks;
             INSERT INTO pull_requests (task, resource, branch, base, state)
               SELECT id, 'github:owner/repo#' || id, 'priory/' || id, 'main',
                 iif(id >= 200, 'open', 'closed') FROM tasks;
             INSERT INTO runs (id, task, step, tmux, session, ended)
               VALUES (1, 200, 's', 't', 's', '2026-01-01T00:00:00Z');
             INSERT INTO results (run, task, step, outcome, summary, commit_sha)
               VALUES (1, 200, 's', 'done', 'x', 'old');
             INSERT INTO waits (task, run, kind, resource, head_sha, daemon)
               VALUES (200, 1, 'checks', 'github:owner/repo#200', 'old', 1);",
    )
    .unwrap();
    let pad = "x".repeat(1300);
    let mut insert = tx
        .prepare(
            "INSERT INTO inbox (id, type, subject, time, data, links, task, outcome)
                 VALUES (?1, ?2, 's', strftime('%Y-%m-%dT%H:%M:%SZ', '2025-12-01', '+' || ?3 || ' seconds'),
                   ?4, '[]', ?5, 'kept')",
        )
        .unwrap();
    for i in 0..events {
        let (kind, extra) = match i % 20 {
            0..=9 => (
                CHECKED,
                json!({"conclusion": "success", "pending": 0, "open": true}),
            ),
            10..=12 => (
                "github.pull_request.comment",
                json!({"body": "b", "open": true}),
            ),
            13 => (
                "github.pull_request_review.submitted",
                json!({"state": "commented", "actor": "a", "commit": "old", "open": true}),
            ),
            14 => (
                CLOSED,
                json!({"merged": false, "merge_commit": format!("c{i}")}),
            ),
            15..=17 => ("linear.issue.updated", json!({"state": "In Progress"})),
            _ => ("priory.other", json!({})),
        };
        // The close is the newest event of a pull request, from the last lap over the tasks.
        let number = 1 + i / 20 % 200;
        let mut data = extra;
        data["pad"] = json!(pad);
        if kind.starts_with("github.") {
            data["repo"] = json!("owner/repo");
            data["pull_request"] = json!(number);
            data["head_branch"] = json!(format!("priory/{number}"));
            data["head_sha"] = json!("old");
        } else if kind.starts_with("linear.") {
            data["issue"] = json!(format!("ENG-{number}"));
        }
        // A task keeps as many entries whatever the size of the inbox.
        let task = (i < 4000).then_some(number);
        insert
            .execute(params![format!("m{i}"), kind, i, data.to_string(), task])
            .unwrap();
    }
    // What the review and the merge of the running task's pull request are judged on.
    insert
        .execute(params![
            "reviewed",
            "github.pull_request_review.submitted",
            events,
            json!({"repo": "owner/repo", "pull_request": 201, "actor": "a", "commit": "old"})
                .to_string(),
            201
        ])
        .unwrap();
    drop(insert);
    tx.commit().unwrap();
    db
}

fn messages() -> Vec<Message> {
    let on = |kind: &str, number: i64, extra: Value| {
        let mut data = json!({
            "repo": "owner/repo", "pull_request": number, "base_branch": "main", "url": "u",
            "head_branch": format!("priory/{number}"), "head_sha": "new", "open": true,
        });
        for (name, value) in extra.as_object().unwrap() {
            data[name] = value.clone();
        }
        Message::new(kind, data).subject("s")
    };
    let review = json!({"state": "commented", "actor": "a", "own": false, "commit": "new"});
    vec![
        on(
            CHECKED,
            200,
            json!({"conclusion": "success", "head_sha": "old"}),
        ),
        on(CHECKED, 201, json!({"conclusion": "success"})),
        on(
            CHECKED,
            9999,
            json!({"conclusion": "success", "head_branch": "priory/201"}),
        ),
        on(
            CHECKED,
            201,
            json!({"conclusion": "failure", "head_sha": "c14"}),
        ),
        on("github.pull_request_review.submitted", 201, review.clone()),
        on("github.pull_request_review.submitted", 100, review),
        on(
            "github.pull_request.comment",
            100,
            json!({"body": "b", "own": false, "open": null}),
        ),
        on(
            CLOSED,
            201,
            json!({"merged": true, "open": false, "merge_commit": "z", "title": "t"}),
        ),
        Message::new(
            "linear.issue.updated",
            json!({"issue": "ENG-201", "changed": ["title"]}),
        ),
    ]
}

/// For each message, the rows its routing scans, and what it did.
fn routed(db: &mut Connection) -> Vec<(i64, String)> {
    let factory = Factory::default();
    let trace = Trace {
        factory: &factory,
        revision: None,
        machine: None,
        runner: None,
        usage: |_, _| None,
    };
    db.trace_v2(TraceEventCodes::SQLITE_TRACE_PROFILE, Some(count));
    messages()
        .iter()
        .map(|message| {
            let tx = db.transaction().unwrap();
            SCANNED.set(0);
            handle_in(&tx, message, &trace, None).unwrap();
            let scanned = SCANNED.get();
            let did: String = tx
                .query_row(
                    "SELECT (SELECT coalesce(task, '-') || ' ' || outcome FROM inbox WHERE id = ?1)
                           || ' | ' || coalesce((SELECT group_concat(state, ',') FROM
                             (SELECT state FROM tasks WHERE id IN (100, 200, 201) ORDER BY id)), '')
                           || ' | ' || coalesce((SELECT group_concat(json_extract(event, '$.data.label')
                             || ' ' || json_extract(event, '$.data.evidence'), ',') FROM trace
                             WHERE type = 'factory.step.labeled'), '')
                           || ' | ' || coalesce((SELECT group_concat(text, ',') FROM outbox), '')",
                    [message.id.to_string()],
                    |row| row.get(0),
                )
                .unwrap();
            tx.rollback().unwrap();
            (scanned, did)
        })
        .collect()
}

#[test]
fn routing_a_message_scans_no_more_of_a_larger_inbox() {
    let small = routed(&mut synthetic(4_000));
    let large = routed(&mut synthetic(28_000));

    let scans = |routed: &[(i64, String)]| -> Vec<i64> {
        routed.iter().map(|(scanned, _)| *scanned).collect()
    };
    assert_eq!(scans(&large), scans(&small));
}

#[test]
fn routing_does_the_same_without_the_indexes() {
    let mut db = synthetic(4_000);
    let indexed = routed(&mut db);

    db.execute_batch(
        "DROP INDEX inbox_by_pull; DROP INDEX inbox_by_issue; DROP INDEX inbox_by_task;
             DROP INDEX inbox_merges;",
    )
    .unwrap();
    let scanned = routed(&mut db);

    let did = |routed: Vec<(i64, String)>| -> Vec<String> {
        routed.into_iter().map(|(_, did)| did).collect()
    };
    assert!(
        scanned.iter().zip(&indexed).any(|(a, b)| a.0 > b.0 + 4_000),
        "the scans count nothing"
    );
    assert_eq!(did(scanned), did(indexed));
}

#[test]
fn a_share_window_looks_up_the_picks_of_its_pools_by_pool() {
    let db = memory();

    let plan = query_plan(&db, &crate::keep_busy::window(2));

    assert!(plan.contains("INDEX pool_claims_by_pool "), "{plan}");
}

#[test]
fn a_pick_looks_up_the_claims_of_its_subjects_by_subject() {
    let db = memory();

    let plan = query_plan(&db, crate::keep_busy::ELSEWHERE);

    assert!(plan.contains("INDEX claim_subjects_by_subject "), "{plan}");
    assert!(!plan.contains("SCAN claims"), "{plan}");
}

#[test]
fn a_wait_looks_up_the_ignored_events_by_day_and_a_task_its_events_by_task() {
    let db = memory();
    let plan = |sql: &str| -> String {
        db.prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
            .unwrap()
            .raw_query()
            .mapped(|row| row.get::<_, String>(3))
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap()
            .join("; ")
    };

    let ignored = plan(crate::tools::KEEP_IGNORED);
    let of_task = plan("SELECT data FROM inbox WHERE task = ?1 ORDER BY seq LIMIT 1");

    assert!(ignored.contains("INDEX inbox_by_day "), "{ignored}");
    assert!(of_task.contains("INDEX inbox_by_task "), "{of_task}");
}

#[test]
fn a_result_looks_up_the_pull_request_a_commit_headed_by_head() {
    let db = memory();
    let plan: String = db
        .prepare(&format!(
            "EXPLAIN QUERY PLAN {}",
            crate::tools::other_pull_request_of_head()
        ))
        .unwrap()
        .raw_query()
        .mapped(|row| row.get::<_, String>(3))
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap()
        .join("; ");

    assert!(plan.contains("INDEX inbox_by_head "), "{plan}");
}

#[test]
fn an_adoption_looks_up_a_head_by_the_head_index_and_a_commit_by_the_results_index() {
    let db = memory();
    let plan = |sql: &str| -> String {
        db.prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
            .unwrap()
            .raw_query()
            .mapped(|row| row.get::<_, String>(3))
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap()
            .join("; ")
    };

    let at_head = plan(crate::adopt::AT_HEAD);
    let named = plan(crate::adopt::NAMED);

    assert!(at_head.contains("INDEX inbox_by_head "), "{at_head}");
    assert!(named.contains("INDEX results_by_commit "), "{named}");
    assert!(!named.contains("SCAN results"), "{named}");
}

#[test]
fn an_upgrade_from_128_keeps_old_runs_with_no_usage() {
    let mut db = Connection::open_in_memory().unwrap();
    db.execute_batch(&MIGRATIONS[..128].concat()).unwrap();
    db.execute_batch(
        "INSERT INTO tasks (id, key, workflow, step, state, trigger, source)
               VALUES (1, 'k', 'w', 's', 'done', 't', 'e');
             INSERT INTO runs (id, task, step, tmux, session, ended)
               VALUES (7, 1, 's', 'm', 'n', '2026-11-26T10:00:00Z');",
    )
    .unwrap();

    apply(&mut db, false).unwrap();

    let found: (i64, i64, i64) = db
        .query_row(
            "SELECT id, (SELECT count(*) FROM run_usage),
                   (SELECT user_version FROM pragma_user_version) FROM runs",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    assert_eq!(found, (7, 0, VERSION));
}

#[test]
fn an_upgrade_from_131_folds_the_journal_messages_an_older_daemon_recorded() {
    let mut db = Connection::open_in_memory().unwrap();
    db.execute_batch(&MIGRATIONS[..131].concat()).unwrap();
    let row = |seq: i64, kind: &str, data: serde_json::Value| {
        db.execute(
            "INSERT INTO inbox (seq, id, type, time, data, links, outcome)
                 VALUES (?1, ?2, ?3, '2026-11-26T10:00:00Z', ?4, '[]', 'ignored')",
            params![seq, format!("m{seq}"), kind, data.to_string()],
        )
        .unwrap();
    };
    let key = "github:owner/repo#1";
    let write = |field: &str, label: &str| serde_json::json!({ "trigger": "daily", field: label, "body": 1, "task": key, "runner": "a" });
    row(
        1,
        "factory.task.requested",
        serde_json::json!({ "key": key, "trigger": "daily" }),
    );
    row(2, "priory.journal.appended", write("kind", "run"));
    row(3, "priory.journal.put", write("name", "history"));
    let mut foreign = write("kind", "run");
    foreign["trigger"] = serde_json::json!("weekly");
    row(4, "priory.journal.appended", foreign);
    let pruned = serde_json::json!({ "trigger": "weekly", "person": "a-person", "keep": 1 });
    row(5, "priory.journal.pruned", pruned);

    apply(&mut db, false).unwrap();

    let outcomes: Vec<String> = db
        .prepare("SELECT outcome FROM inbox WHERE seq > 1 ORDER BY seq")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(outcomes, ["noted", "noted", "refused", "noted"]);
    let found: (String, i64, String) = db
        .query_row(
            "SELECT (SELECT id FROM journal_entries WHERE seq = 2),
                   (SELECT count(*) FROM journal_entries), (SELECT id FROM journal_documents)",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    assert_eq!(found, ("m2".to_owned(), 1, "m3".to_owned()));
}

#[test]
fn an_upgrade_from_132_sets_the_journal_clock_from_every_journal_message_that_applied() {
    let mut db = Connection::open_in_memory().unwrap();
    db.execute_batch(&MIGRATIONS[..132].concat()).unwrap();
    for (seq, kind, time, outcome) in [
        (0, "factory.task.requested", "2026-11-26T09:00:00Z", "noted"),
        (
            1,
            "priory.journal.appended",
            "2026-11-26T10:00:00Z",
            "noted",
        ),
        (2, "priory.journal.put", "2026-11-26T12:00:00Z", "noted"),
        (
            3,
            "priory.journal.appended",
            "2026-11-26T13:00:00Z",
            "refused",
        ),
    ] {
        db.execute(
            "INSERT INTO inbox (seq, id, type, time, data, links, outcome)
                 VALUES (?1, ?2, ?3, ?4, '{}', '[]', ?5)",
            params![seq, format!("m{seq}"), kind, time, outcome],
        )
        .unwrap();
    }

    apply(&mut db, false).unwrap();

    let clock: i64 = db
        .query_row("SELECT at FROM journal_clock", [], |row| row.get(0))
        .unwrap();
    let put: jiff::Timestamp = "2026-11-26T12:00:00Z".parse().unwrap();
    assert_eq!(
        clock,
        put.as_millisecond(),
        "a put moves it, a refused write does not"
    );
}

#[test]
fn an_upgrade_from_161_keeps_a_pause_with_no_end() {
    let mut db = Connection::open_in_memory().unwrap();
    db.execute_batch(&MIGRATIONS[..161].concat()).unwrap();
    db.execute(
        "INSERT INTO pause (id, reason, since) VALUES (1, 'cap', '2026-12-01T10:00:00Z')",
        [],
    )
    .unwrap();

    apply(&mut db, false).unwrap();
    db.execute_batch("PRAGMA user_version = 161;").unwrap();
    apply(&mut db, false).unwrap();

    assert_eq!(
        pause_banner(&db).unwrap(),
        Some(("paused since 2026-12-01T10:00:00Z: cap".to_owned(), None))
    );
}

#[test]
fn a_second_pause_keeps_the_start_and_takes_the_new_reason_and_end() {
    let mut db = Connection::open_in_memory().unwrap();
    apply(&mut db, false).unwrap();
    pause(&db, Some("cap"), Some("2999-01-01T10:00:00Z")).unwrap();
    db.execute("UPDATE pause SET since = '2026-12-01T10:00:00Z'", [])
        .unwrap();

    pause(&db, Some("lunch"), None).unwrap();

    assert_eq!(
        pause_banner(&db).unwrap(),
        Some(("paused since 2026-12-01T10:00:00Z: lunch".to_owned(), None))
    );
    pause(&db, None, Some("2999-01-01T11:00:00Z")).unwrap();
    assert_eq!(
        paused(&db).unwrap().as_deref(),
        Some("waits: priory is paused until 2999-01-01T11:00:00Z")
    );
}

#[test]
fn a_pause_whose_end_passed_holds_nothing_and_its_row_goes() {
    let mut db = Connection::open_in_memory().unwrap();
    apply(&mut db, false).unwrap();
    db.execute_batch(
        "INSERT INTO pause (id, reason, since) VALUES (1, 'cap', '2000-01-01T10:00:00Z');
             INSERT INTO pause_ends (id, since, until)
             VALUES (1, '2000-01-01T10:00:00Z', '2000-01-01T11:00:00Z');",
    )
    .unwrap();

    assert_eq!(pause_banner(&db).unwrap(), None);
    assert_eq!(paused(&db).unwrap(), None);
    assert!(!is_paused(&db).unwrap());
    lift_pause(&db).unwrap();
    let rows: i64 = db
        .query_row("SELECT count(*) FROM pause", [], |row| row.get(0))
        .unwrap();
    assert_eq!(rows, 0);
    assert_eq!(unpause(&db).unwrap(), "priory was not paused");
}

thread_local! {
    static CLI: std::cell::RefCell<Option<(Connection, rusqlite::Result<String>)>> =
        const { std::cell::RefCell::new(None) };
}

/// Runs the CLI's `pause` on its own connection just as the daemon's statement `sql` starts.
fn pause_from_the_cli(event: rusqlite::trace::TraceEvent<'_>) {
    let rusqlite::trace::TraceEvent::Stmt(_, sql) = event else {
        return;
    };
    if sql
        .trim_start()
        .starts_with("DELETE FROM pause WHERE since")
    {
        CLI.with_borrow_mut(|cli| {
            if let Some((db, outcome)) = cli {
                *outcome = pause(db, Some("new"), None);
            }
        });
    }
}

#[test]
fn a_pause_the_cli_sets_while_the_daemon_lifts_an_ended_one_holds() {
    let dir = std::env::temp_dir().join(format!("priory-pause-race-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("state.db");
    let _ = std::fs::remove_file(&path);
    let daemon = migrate_at(&path).unwrap();
    daemon
        .execute_batch(
            "INSERT INTO pause (id, reason, since) VALUES (1, 'old', '2000-01-01T10:00:00Z');
                 INSERT INTO pause_ends (id, since, until)
                 VALUES (1, '2000-01-01T10:00:00Z', '2000-01-01T11:00:00Z');",
        )
        .unwrap();
    let cli = open_at(&path).unwrap();
    cli.busy_timeout(Duration::ZERO).unwrap();
    CLI.set(Some((cli, Ok(String::new()))));
    daemon.trace_v2(
        rusqlite::trace::TraceEventCodes::SQLITE_TRACE_STMT,
        Some(pause_from_the_cli),
    );

    lift_pause(&daemon).unwrap();

    daemon.trace_v2(rusqlite::trace::TraceEventCodes::empty(), None);
    let (cli, during) = CLI.take().unwrap();
    // A CLI that found the daemon writing waits for its busy timeout and pauses after it.
    if during.is_err() {
        pause(&cli, Some("new"), None).unwrap();
    }
    assert_eq!(
        paused(&daemon).unwrap().as_deref(),
        Some("waits: priory is paused: new")
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn an_upgrade_from_160_replays_a_journal_clock_the_old_rule_set_ahead() {
    let mut db = Connection::open_in_memory().unwrap();
    db.execute_batch(&MIGRATIONS[..160].concat()).unwrap();
    for (seq, kind, time) in [
        (1, "factory.task.requested", "2026-11-26T09:00:00Z"),
        (2, "priory.journal.appended", "2026-12-26T09:00:00Z"),
        (3, "priory.journal.appended", "2026-11-26T10:00:00Z"),
    ] {
        db.execute(
            "INSERT INTO inbox (seq, id, type, time, data, links, outcome)
                 VALUES (?1, ?2, ?3, ?4, '{}', '[]', 'noted')",
            params![seq, format!("m{seq}"), kind, time],
        )
        .unwrap();
    }
    let ahead: jiff::Timestamp = "2026-12-26T09:00:00Z".parse().unwrap();
    db.execute(
        "INSERT INTO journal_clock (one, at) VALUES (1, ?1)",
        [ahead.as_millisecond()],
    )
    .unwrap();

    apply(&mut db, false).unwrap();

    let clock: i64 = db
        .query_row("SELECT at FROM journal_clock", [], |row| row.get(0))
        .unwrap();
    let bound: jiff::Timestamp = "2026-11-27T09:00:00Z".parse().unwrap();
    assert_eq!(
        clock,
        bound.as_millisecond(),
        "the clock moves back to a day after the request"
    );
}

#[test]
fn an_upgrade_from_127_adds_the_start_commit_over_the_runs_it_keeps() {
    let mut db = Connection::open_in_memory().unwrap();
    db.execute_batch(&MIGRATIONS[..127].concat()).unwrap();
    db.execute_batch(
        "INSERT INTO tasks (id, key, workflow, step, state, trigger, source)
               VALUES (1, 'k', 'w', 's', 'running', 't', 'e');
             INSERT INTO runs (id, task, step, tmux, session) VALUES (7, 1, 's', 'm', 'n');",
    )
    .unwrap();

    apply(&mut db, false).unwrap();

    let found: (i64, Option<String>, i64) = db
        .query_row(
            "SELECT id, (SELECT head FROM cloud_heads WHERE run = runs.id),
                   (SELECT user_version FROM pragma_user_version) FROM runs",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    assert_eq!(found, (7, None, VERSION));
    db.prepare("SELECT 1 FROM inbox INDEXED BY inbox_by_task WHERE task = 1")
        .unwrap();
}

#[test]
fn an_upgrade_from_136_takes_each_reports_revision_as_its_last_write() {
    let mut db = Connection::open_in_memory().unwrap();
    db.execute_batch(&MIGRATIONS[..136].concat()).unwrap();
    db.execute_batch(
        "INSERT INTO tasks (id, key, workflow, step, state, trigger, source)
               VALUES (1, 'k', 'w', 's', 'running', 't', 'e');
             INSERT INTO reports (task, revision, report, put) VALUES (1, 4, '{}', 'now');",
    )
    .unwrap();

    apply(&mut db, false).unwrap();

    let written: i64 = db
        .query_row(
            "SELECT revision FROM report_writes WHERE task = 1",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(written, 4);
}

#[test]
fn an_upgrade_from_152_keeps_each_intake_source_under_the_host_question_mark() {
    let mut db = Connection::open_in_memory().unwrap();
    db.execute_batch(&MIGRATIONS[..152].concat()).unwrap();
    db.execute_batch(
        "INSERT INTO intake_sources (source, polled, error, failing_since, report)
               VALUES ('github', '2026-12-03T08:00:00Z', 'HTTP 502', '2026-12-03T07:00:00Z', 7);",
    )
    .unwrap();

    apply(&mut db, false).unwrap();

    let row: (String, String, String, i64) = db
        .query_row(
            "SELECT host, source, error, report FROM intake_sources",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .unwrap();
    assert_eq!(row, ("?".into(), "github".into(), "HTTP 502".into(), 7));
    let before: i64 = db
        .query_row("SELECT value FROM revision", [], |row| row.get(0))
        .unwrap();
    db.execute(
        "INSERT INTO intake_sources (host, source, polled) VALUES ('a', 'github', 'now')",
        [],
    )
    .unwrap();
    let after: i64 = db
        .query_row("SELECT value FROM revision", [], |row| row.get(0))
        .unwrap();
    assert_eq!(after, before + 1, "the revision triggers follow the table");
}

#[test]
fn an_upgrade_from_122_adds_the_indexes_over_the_rows_it_keeps() {
    let mut db = Connection::open_in_memory().unwrap();
    db.execute_batch(&MIGRATIONS[..122].concat()).unwrap();
    db.execute_batch(
        r#"INSERT INTO inbox (id, type, time, data, links, outcome) VALUES
                 ('e', 'github.pull_request.closed', 'x',
                   '{"repo":"owner/repo","pull_request":1,"merge_commit":"c"}', '[]', 'ignored'),
                 ('f', 'linear.issue.updated', 'x', '{"issue":"ENG-1"}', '[]', 'ignored'),
                 ('g', 'priory.other', 'x', '{}', '[]', 'ignored');"#,
    )
    .unwrap();

    apply(&mut db, false).unwrap();

    let found: (i64, i64, i64) = db
        .query_row(
            "SELECT count(*),
                   (SELECT count(*) FROM inbox INDEXED BY inbox_by_pull
                    WHERE 'github:' || json_extract(data, '$.repo') || '#'
                      || coalesce(json_extract(data, '$.pull_request'), json_extract(data, '$.issue'))
                      = 'github:owner/repo#1'),
                   (SELECT count(*) FROM inbox INDEXED BY inbox_by_issue
                    WHERE 'linear:' || json_extract(data, '$.issue') = 'linear:ENG-1')
                 FROM inbox",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    assert_eq!(found, (3, 1, 1));
}

#[test]
fn an_upgrade_to_197_reads_merges_and_step_ends_from_8_days_back() {
    let mut db = Connection::open_in_memory().unwrap();
    db.execute_batch(&MIGRATIONS[..196].concat()).unwrap();
    db.execute_batch(
        "INSERT INTO inbox (id, type, subject, time, data, links, outcome) VALUES
           ('old', 'github.pull_request.closed', 'owner/repo#1',
            strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-9 days'), '{\"merged\":true}', '[]', 'stored'),
           ('new', 'github.pull_request.closed', 'owner/repo#2',
            strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-7 days'), '{\"merged\":true}', '[]', 'stored');
         INSERT INTO trace (id, type, time, event) VALUES
           ('old', 'factory.step.ended', strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-9 days'), '{}'),
           ('new', 'factory.step.ended', strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-7 days'), '{}');",
    )
    .unwrap();

    apply(&mut db, false).unwrap();

    let read = |sql: &str| db.query_row(sql, [], |row| row.get::<_, i64>(0)).unwrap();
    assert_eq!(
        read("SELECT next FROM merge_posts"),
        read("SELECT seq FROM inbox WHERE id = 'old'")
    );
    assert_eq!(
        read("SELECT next FROM run_reads"),
        read("SELECT seq FROM trace WHERE id = 'old'")
    );
}
