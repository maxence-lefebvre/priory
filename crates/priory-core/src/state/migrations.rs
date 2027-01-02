use super::*;
use rusqlite::fallible_iterator::FallibleIterator as _;
use std::sync::LazyLock;

/// Why `sql` is no additive change to the schema of `db`, which it is applied to.
fn not_additive(db: &Connection, sql: &str) -> Option<String> {
    let names = |kind: &str| -> Vec<String> {
        db.prepare("SELECT name FROM sqlite_schema WHERE type = ?1")
            .unwrap()
            .query_map([kind], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    };
    let old = names("table");
    let mut batch = rusqlite::Batch::new(db, sql);
    // What one statement leaves is what the next one starts from.
    let mut before = writes(db, &old);
    while let Some(mut statement) = batch.next().unwrap() {
        let text = statement.expanded_sql().unwrap();
        let words: Vec<_> = text.split_whitespace().map(str::to_uppercase).collect();
        let words: Vec<_> = words.iter().map(String::as_str).collect();
        let allowed = matches!(
            words[..],
            ["CREATE", "TABLE" | "INDEX" | "TRIGGER", ..]
                | ["CREATE", "VIRTUAL", "TABLE", ..]
                | ["ALTER", "TABLE", _, "ADD", "COLUMN", ..]
                | ["CREATE", "UNIQUE", "INDEX", ..]
                | ["PRAGMA", "USER_VERSION", ..]
        ) || matches!(words[..], ["INSERT", "INTO", ..])
            && text
                .split_whitespace()
                .nth(2)
                .is_some_and(|table| !old.contains(&unquoted(table)));
        if !allowed || text.to_uppercase().contains(" AS SELECT ") {
            return Some(format!("it runs {text}"));
        }
        statement.raw_execute().unwrap();
        let after = writes(db, &old);
        let quiet = |fact: &str| {
            fact.strip_prefix("trigger ")
                .and_then(|fact| fact.split_once(" on "))
                .is_some_and(|(name, _)| writes_only_new(db, name, &old))
        };
        if let Some(change) = after
            .iter()
            .find(|fact| !before.contains(fact) && !quiet(fact))
        {
            return Some(format!(
                "it runs {text}, which adds {change}: it changes writes to an old table"
            ));
        }
        before = after;
    }
    for table in names("table").iter().filter(|table| !old.contains(table)) {
        let refers: Vec<String> = db
            .prepare("SELECT \"table\" FROM pragma_foreign_key_list(?1)")
            .unwrap()
            .query_map([table], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        if let Some(to) = refers.iter().find(|to| old.contains(to)) {
            return Some(format!("its table {table} refers to {to}"));
        }
    }
    None
}

/// `name` as SQLite stores it: without quotes or a column list, in lower case.
fn unquoted(name: &str) -> String {
    name.split('(')
        .next()
        .unwrap_or_default()
        .trim_matches(['"', '`', '[', ']'])
        .to_lowercase()
}

/// The tables a trigger may count changes into on a write to an old table: a release that reads
/// one only compares its counts, so one more change it counts only makes it read again.
const COUNTS: [&str; 1] = ["table_revisions"];

/// Whether trigger `name` leaves a release that knows only the tables `old` as it was: it runs
/// after the write, raises no error, and writes only tables that release does not know, or
/// `COUNTS`. Its columns must still accept every row an old write gives them, which this does not
/// check.
fn writes_only_new(db: &Connection, name: &str, old: &[String]) -> bool {
    static BEGIN: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"(?i)\bBEGIN\b").unwrap());
    static AFTER: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"(?i)\bAFTER\b").unwrap());
    static RAISE: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"(?i)\bRAISE\b").unwrap());
    static WRITE: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(
            r#"(?i)\b(?:(?:INSERT|REPLACE)(?:\s+OR\s+\w+)?\s+INTO|UPDATE(?:\s+OR\s+\w+)?|DELETE\s+FROM)\s+([\w"`\[\]]+)"#,
        )
        .unwrap()
    });
    let sql: String = db
        .query_row(
            "SELECT sql FROM sqlite_schema WHERE type = 'trigger' AND name = ?1",
            [name],
            |row| row.get(0),
        )
        .unwrap();
    let Some(begin) = BEGIN.find(&sql) else {
        return false;
    };
    let (head, body) = sql.split_at(begin.start());
    let written: Vec<String> = WRITE
        .captures_iter(body)
        .map(|found| unquoted(&found[1]))
        .collect();
    AFTER.is_match(head)
        && !RAISE.is_match(body)
        && !written.is_empty()
        && written
            .iter()
            .all(|table| !old.contains(table) || COUNTS.contains(&table.as_str()))
}

/// What SQLite checks or runs on a write to one of the tables `old`: its unique indexes,
/// its triggers and the tables it refers to.
fn writes(db: &Connection, old: &[String]) -> Vec<String> {
    let old = serde_json::to_string(old).unwrap();
    db.prepare(
        "SELECT 'unique index ' || i.name || ' on ' || t.value
           FROM json_each(?1) AS t, pragma_index_list(t.value) AS i WHERE i.\"unique\"
         UNION ALL SELECT 'trigger ' || s.name || ' on ' || t.value
           FROM json_each(?1) AS t JOIN sqlite_schema AS s
             ON s.type = 'trigger' AND s.tbl_name = t.value
         UNION ALL SELECT 'a reference from ' || f.\"from\" || ' to ' || f.\"table\" || ' on ' || t.value
           FROM json_each(?1) AS t, pragma_foreign_key_list(t.value) AS f",
    )
    .unwrap()
    .query_map([old], |row| row.get(0))
    .unwrap()
    .collect::<Result<_, _>>()
    .unwrap()
}

fn at(version: usize) -> Connection {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch(&MIGRATIONS[..version].concat()).unwrap();
    db
}

#[test]
fn each_declared_additive_migration_only_adds() {
    // One file moves through every schema, as `at(version)` would rebuild each from scratch.
    let db = at(UNDECLARED);
    for (index, kind) in KINDS.iter().enumerate() {
        let version = UNDECLARED + index;
        if *kind == Kind::Additive {
            let refused = not_additive(&db, MIGRATIONS[version]);
            assert_eq!(refused, None, "schema {}", version + 1);
        } else {
            db.execute_batch(MIGRATIONS[version]).unwrap();
        }
    }
    let objects = |db: &Connection| -> Vec<(String, Option<String>)> {
        db.prepare("SELECT name, sql FROM sqlite_schema ORDER BY name")
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    };
    assert_eq!(objects(&db), objects(&at(VERSION as usize)));
}

#[test]
fn the_check_of_an_additive_migration_refuses_every_other_change() {
    for (sql, additive) in [
        ("CREATE TABLE x (id INTEGER PRIMARY KEY)", true),
        ("CREATE INDEX x ON tasks (key)", true),
        ("ALTER TABLE inbox ADD COLUMN x TEXT", true),
        ("ALTER TABLE inbox ADD COLUMN x INTEGER NOT NULL DEFAULT 0", true),
        (
            "CREATE TABLE x (id INTEGER); CREATE UNIQUE INDEX y ON x (id);
                 CREATE TRIGGER z AFTER INSERT ON x BEGIN UPDATE revision SET value = value + 1; END",
            true,
        ),
        ("CREATE UNIQUE INDEX x ON tasks (key)", false),
        ("CREATE UNIQUE INDEX x ON \"tasks\" (workflow)", false),
        ("CREATE UNIQUE INDEX main.x ON [tasks](workflow)", false),
        ("CREATE TRIGGER x AFTER INSERT ON tasks BEGIN SELECT 1; END", false),
        ("CREATE TRIGGER x AFTER INSERT ON `tasks` BEGIN SELECT 1; END", false),
        (
            "CREATE TABLE x (id INTEGER); INSERT INTO x (id) SELECT id FROM tasks;
                 CREATE TRIGGER y AFTER UPDATE ON tasks BEGIN INSERT INTO x VALUES (NEW.id);
                 UPDATE x SET id = NEW.id WHERE id = OLD.id; END",
            true,
        ),
        ("INSERT INTO inbox (id) VALUES (1)", false),
        (
            "CREATE TABLE x (id INTEGER);
                 CREATE TRIGGER y BEFORE UPDATE ON tasks BEGIN INSERT INTO x VALUES (1); END",
            false,
        ),
        (
            "CREATE TABLE x (id INTEGER); CREATE TRIGGER y AFTER UPDATE ON tasks
                 BEGIN INSERT INTO x SELECT RAISE(ABORT, 'no'); END",
            false,
        ),
        (
            "CREATE TABLE x (id INTEGER); CREATE TRIGGER y AFTER UPDATE ON tasks
                 BEGIN INSERT INTO x VALUES (1); UPDATE inbox SET read = 1; END",
            false,
        ),
        (
            "ALTER TABLE inbox ADD COLUMN x INTEGER CONSTRAINT y REFERENCES \"tasks\"",
            false,
        ),
        ("CREATE TABLE x (task INTEGER REFERENCES tasks (id))", false),
        ("ALTER TABLE inbox ADD COLUMN x INTEGER REFERENCES tasks (id)", false),
        ("ALTER TABLE inbox RENAME COLUMN read TO seen", false),
        ("ALTER TABLE inbox DROP COLUMN read", false),
        ("DROP TABLE lapses", false),
        ("CREATE TABLE x AS SELECT * FROM tasks", false),
        ("CREATE VIEW x AS SELECT 1", false),
        ("UPDATE inbox SET read = 1", false),
        ("DELETE FROM inbox", false),
    ] {
        let refused = not_additive(&at(UNDECLARED), sql);
        assert_eq!(refused.is_none(), additive, "{sql}: {refused:?}");
    }
}

#[test]
fn a_migration_leaves_the_oldest_schema_that_may_open_the_file() {
    let db = memory();
    let found = schema(&db).unwrap();
    assert_eq!(found.floor, floor_after(0, 0));
    assert!(found.floor >= UNDECLARED as i64);
    assert_eq!(floor_after(VERSION, 0), VERSION);
    assert_eq!(floor_after(VERSION, 123), 123);
}

/// The other writers wait up to 5 seconds, which an additive migration must leave them.
#[test]
fn an_additive_migration_holds_the_write_lock_briefly_on_a_large_inbox() {
    let additive = KINDS.iter().enumerate();
    let mut sql: Vec<String> = additive
        .filter(|(_, kind)| **kind == Kind::Additive)
        .map(|(index, _)| MIGRATIONS[UNDECLARED + index].to_owned())
        .collect();
    sql.push("CREATE TABLE sample_table (id INTEGER PRIMARY KEY, note TEXT)".to_owned());
    sql.push("ALTER TABLE inbox ADD COLUMN sample TEXT DEFAULT 'x'".to_owned());
    sql.push("CREATE INDEX sample_index ON inbox (json_extract(data, '$.repo'))".to_owned());
    let path = std::env::temp_dir().join(format!("priory-lock-{}.db", std::process::id()));
    let mut db = open_at(&path).unwrap();
    let data = serde_json::json!({ "repo": "owner/repo", "body": "x".repeat(700) }).to_string();
    db.execute(
        "WITH RECURSIVE n (n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM n WHERE n < 30000)
             INSERT INTO inbox (seq, id, type, subject, time, data, links, outcome)
             SELECT n, 'm' || n, 'github.check_run.completed', 'owner/repo',
               '2026-11-25T00:00:00Z', ?1, '[]', 'ignored' FROM n",
        [data],
    )
    .unwrap();
    for sql in sql.iter().map(String::as_str) {
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .unwrap();
        let began = priory_runtime::clock::stopwatch();
        tx.execute_batch(sql).unwrap();
        tx.query_row("SELECT count(*) FROM pragma_foreign_key_check", [], |_| {
            Ok(())
        })
        .unwrap();
        tx.commit().unwrap();
        let held = began.elapsed();
        println!(
            "held the write lock {held:?}: {}",
            sql.lines().next().unwrap_or_default()
        );
        assert!(held < Duration::from_secs(5), "{held:?}: {sql}");
    }
    drop(db);
    for suffix in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
    }
}

/// Run it with `cargo test --release -p priory-core --lib the_inbox_indexes_of_213 -- --ignored --nocapture`.
#[test]
#[ignore = "a benchmark: run it with --release --ignored --nocapture"]
fn the_inbox_indexes_of_213_build_on_300000_inbox_rows() {
    let path = std::env::temp_dir().join(format!("priory-213-{}.db", std::process::id()));
    let mut db = open_at(&path).unwrap();
    db.execute_batch(
        "DROP INDEX inbox_deciding; DROP INDEX inbox_unread_reports; DROP INDEX inbox_offered;
         WITH RECURSIVE n (n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM n WHERE n < 300000)
         INSERT INTO inbox (seq, id, type, subject, time, data, links, outcome)
           SELECT n, 'm' || n, iif(n % 1000 = 0, 'priory.report', 'github.check_run.completed'),
             'owner/repo#' || (n % 30), '2026-11-25T00:00:00Z',
             json_object('repo', 'owner/repo', 'head_sha', 'sha' || n), '[]',
             CASE n % 30 WHEN 0 THEN 'elsewhere' WHEN 1 THEN 'skipped' ELSE 'ignored' END FROM n",
    )
    .unwrap();

    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .unwrap();
    let began = priory_runtime::clock::stopwatch();
    tx.execute_batch(SCHEMA_213).unwrap();
    tx.commit().unwrap();
    let took = began.elapsed();

    eprintln!("migration 213 on 300,000 inbox rows: {took:?}");
    drop(db);
    for suffix in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
    }
    assert!(took < Duration::from_secs(5), "{took:?}");
}

#[test]
fn the_overlap_backfill_takes_only_holds_in_the_shape_the_overlap_check_writes() {
    let db = at(178);
    db.execute_batch(
        "INSERT INTO tasks (id, key, workflow, step, state, trigger, source)
           SELECT value, 'k' || value, 'w', 's', 'held', 't', 's' FROM json_each('[1, 2, 3, 4]');
         INSERT INTO holds (task, reason, kind, target, resume)
           VALUES (2, 'overlaps task 1 on a.rs', 'task', 1, 'queued');
         INSERT INTO holds (task, reason, kind, until, resume)
           VALUES (3, 'overlaps task 1 on a.rs', 'time', '2030-01-01T00:00:00Z', 'queued');
         INSERT INTO holds (task, reason, kind, target, resume)
           VALUES (4, 'overlaps task 1 on a.rs', 'task', 2, 'queued');",
    )
    .unwrap();

    db.execute_batch(MIGRATIONS[178]).unwrap();
    db.execute_batch(MIGRATIONS[178]).unwrap();

    let taken: Vec<(i64, i64)> = db
        .prepare("SELECT holds.task, other FROM overlap_holds JOIN holds ON holds.id = hold")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(taken, [(2, 1)]);
}

#[test]
fn a_file_at_203_upgrades_to_the_subjects_and_again_from_202() {
    let mut db = at(203);
    db.execute_batch(
        "INSERT INTO abbot_states (abbot, retired, at, message) VALUES ('a', 1, 't', 'm')",
    )
    .unwrap();
    let version = |db: &Connection| -> i64 {
        db.query_row("PRAGMA user_version", [], |row| row.get(0))
            .unwrap()
    };
    let tables = |db: &Connection| -> Vec<String> {
        db.prepare(
            "SELECT name FROM sqlite_schema WHERE type = 'table'
               AND name IN ('abbot_states', 'task_subjects', 'claim_subjects', 'claim_ends')
             ORDER BY name",
        )
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
    };
    let all = [
        "abbot_states",
        "claim_ends",
        "claim_subjects",
        "task_subjects",
    ];

    apply(&mut db, false).unwrap();
    assert_eq!(
        (version(&db), tables(&db)),
        (VERSION, all.map(str::to_owned).to_vec())
    );

    db.execute_batch("PRAGMA user_version = 202").unwrap();
    apply(&mut db, false).unwrap();

    assert_eq!(
        (version(&db), tables(&db)),
        (VERSION, all.map(str::to_owned).to_vec())
    );
    let retired: i64 = db
        .query_row(
            "SELECT retired FROM abbot_states WHERE abbot = 'a'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(retired, 1);
}

#[test]
fn a_file_at_211_upgrades_to_212_with_the_runners_features_and_wants() {
    let mut db = at(211);
    db.execute_batch("INSERT INTO leases (runner, alive) VALUES ('a', 1)")
        .unwrap();

    apply(&mut db, false).unwrap();

    let version: i64 = db
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    let tables: Vec<String> = db
        .prepare(
            "SELECT name FROM sqlite_schema WHERE type = 'table'
               AND name IN ('runner_features', 'runner_wants') ORDER BY name",
        )
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    let indexes: i64 = db
        .query_row(
            "SELECT count(*) FROM sqlite_schema
             WHERE type = 'index' AND name IN ('results_by_task', 'tasks_by_key')",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(version, VERSION);
    assert_eq!(tables, ["runner_features", "runner_wants"]);
    assert_eq!(indexes, 2);
    let leases: i64 = db
        .query_row("SELECT count(*) FROM leases", [], |row| row.get(0))
        .unwrap();
    assert_eq!(leases, 1);
}

#[test]
fn a_file_at_215_upgrades_to_216_and_moving_a_prompts_messages_reads_no_whole_inbox() {
    let mut db = at(215);

    apply(&mut db, false).unwrap();
    db.pragma_update(None, "foreign_keys", true).unwrap();

    let plan = |sql: &str| -> String {
        db.prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
            .unwrap()
            .query_map([1, 2], |row| row.get::<_, String>(3))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap()
            .join("; ")
    };
    let moved = plan("UPDATE inbox SET outbox = ?1 WHERE outbox = ?2");
    let deleted = plan("DELETE FROM outbox WHERE id = ?1 AND ?2 = ?2");
    assert_eq!(
        moved,
        "SEARCH inbox USING COVERING INDEX inbox_by_outbox (outbox=?)"
    );
    assert_eq!(
        deleted,
        "SEARCH outbox USING INTEGER PRIMARY KEY (rowid=?); \
         SEARCH inbox USING COVERING INDEX inbox_by_outbox (outbox=?)"
    );
}

#[test]
fn a_file_at_213_dates_its_open_steps_tokens_at_their_start_and_214_dates_each_read() {
    let mut db = at(213);
    db.execute_batch(
        "INSERT INTO tasks (id, key, workflow, step, state, band, trigger, source, entered, tokens)
         VALUES (1, 'a', 'w', 's', 'asleep', 'now', 'cli', 's', '2026-12-23T06:02:10.083Z',
           '{\"input\":100,\"output\":20,\"cache_read\":3,\"cache_write\":4}'),
           (2, 'b', 'w', 's', 'done', 'now', 'cli', 's', '2026-12-23T05:00:00.000Z',
           '{\"input\":7}')",
    )
    .unwrap();
    let rows = |db: &Connection| -> Vec<(i64, String, [i64; 4])> {
        db.prepare(
            "SELECT task, time, input, output, cache_read, cache_write FROM step_tokens
             ORDER BY rowid",
        )
        .unwrap()
        .query_map([], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                [row.get(2)?, row.get(3)?, row.get(4)?, row.get(5)?],
            ))
        })
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
    };

    apply(&mut db, false).unwrap();

    let start = "2026-12-23T06:02:10.083Z".to_owned();
    assert_eq!(rows(&db), [(1, start.clone(), [100, 20, 3, 4])]);
    db.execute(
        "UPDATE tasks SET tokens = json_object('input', 150, 'output', 20, 'cache_read', 3,
           'cache_write', 4) WHERE id = 1",
        [],
    )
    .unwrap();
    db.execute("UPDATE tasks SET tokens = tokens WHERE id = 1", [])
        .unwrap();
    let added = rows(&db);
    assert_eq!(added.len(), 2, "{added:?}");
    assert_eq!((added[1].0, added[1].2), (1, [50, 0, 0, 0]));
    assert!(added[1].1 > start, "{added:?}");

    db.execute("UPDATE tasks SET tokens = NULL WHERE id = 1", [])
        .unwrap();
    assert_eq!(rows(&db), []);
}

#[test]
fn a_file_at_216_gets_an_empty_daemon_factory_that_holds_one_row() {
    let mut db = at(216);

    apply(&mut db, false).unwrap();

    let rows: i64 = db
        .query_row("SELECT count(*) FROM daemon_factory", [], |row| row.get(0))
        .unwrap();
    assert_eq!(rows, 0);
    db.execute(
        "INSERT INTO daemon_factory (id, folder, home) VALUES (1, '/f', '/h')",
        [],
    )
    .unwrap();
    let second = db.execute(
        "INSERT INTO daemon_factory (id, folder, home) VALUES (2, '/g', '/h')",
        [],
    );
    assert!(second.is_err(), "{second:?}");
}

#[test]
fn a_file_at_217_upgrades_to_218_with_its_repairs() {
    let mut db = at(217);

    apply(&mut db, false).unwrap();

    let version: i64 = db
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(version, VERSION);
    db.execute(
        "INSERT INTO repairs (task, resource, kind, head_sha, base_sha, wait, created)
         VALUES (1, 'github:o/r#7', 'conflict', 'abc', 'bbb', 2, 'now')",
        [],
    )
    .unwrap();
    let again = db.execute(
        "INSERT INTO repairs (task, resource, kind, head_sha, base_sha, wait, created)
         VALUES (1, 'github:o/r#7', 'conflict', 'abc', 'ccc', 3, 'now')",
        [],
    );
    assert!(again.is_err(), "one attempt per head");
}

#[test]
fn a_file_at_230_keeps_its_paste_failures_and_gains_the_comment_index_the_head_reads_and_the_pending_answers_at_233()
 {
    let mut db = at(230);
    db.execute(
        "INSERT INTO outbox_failures (outbox, why, at) VALUES (7, 'tmux refused the paste', 'now')",
        [],
    )
    .unwrap();

    apply(&mut db, false).unwrap();

    let version: i64 = db
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(version, VERSION);
    let index: i64 = db
        .query_row(
            "SELECT count(*) FROM sqlite_schema WHERE name = 'inbox_pull_comments'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(index, 1, "231's index");
    let why: String = db
        .query_row(
            "SELECT why FROM outbox_failures WHERE outbox = 7",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(why, "tmux refused the paste");
    db.execute(
        "INSERT INTO head_reads (resource, head_sha, seq) VALUES ('github:o/r#7', 'abc', 3)",
        [],
    )
    .unwrap();
    let again = db.execute(
        "INSERT INTO head_reads (resource, head_sha, seq) VALUES ('github:o/r#7', 'abc', 4)",
        [],
    );
    assert!(again.is_err(), "one read per red head");
    let pending = |call: &str| {
        db.execute(
            "INSERT INTO pending_answers (call, ask, revision, answer, by, due)
             VALUES (?1, 1, 1, 'yes', 'serve', '2026-12-25T10:00:05Z')",
            [call],
        )
    };
    pending("a").unwrap();
    assert!(pending("b").is_err(), "one waiting answer per revision");
    db.execute(
        "UPDATE pending_answers SET outcome = 'withdrawn' WHERE call = 'a'",
        [],
    )
    .unwrap();
    pending("b").unwrap();
}

#[test]
fn a_file_at_243_gains_one_guide_per_head_and_the_release_before_still_opens_it() {
    let mut db = at(243);

    apply(&mut db, false).unwrap();

    assert_eq!(
        floor_after(243, 230),
        230,
        "244 keeps the oldest schema that opens it"
    );
    let guide = |head: &str| {
        db.execute(
            "INSERT INTO guides (repo, pr, head, source, state) VALUES ('o/r', 7, ?1, 'run', 'queued')",
            [head],
        )
    };
    guide("abc").unwrap();
    assert!(guide("abc").is_err(), "one guide per head");
    guide("def").unwrap();
}

#[test]
fn a_file_at_274_gains_the_head_of_each_report_it_holds() {
    let mut db = at(274);
    db.execute_batch(
        r#"INSERT INTO tasks (id, key, workflow, step, state, trigger, source, labels) VALUES
             (1, 'schedule:morning@2026-11-20T09:00:00Z', 'bonjour', 'write', 'done', 'morning', 'e', '{"abbot":"wren"}'),
             (2, 'cli:fix', 'bonjour', 'write', 'done', 'cli', 'e', NULL);
           INSERT INTO reports (task, revision, report, put) VALUES
             (1, 3, '{"date":"2026-11-20","greeting":"Hi","sections":[{"rows":[
               {"id":"a","pick":{"id":"a","chosen":"Take"}},{"id":"b","pick":{"id":"b","chosen":null}}]}]}', 'now'),
             (2, 1, '{"date":"2026-11-19","greeting":"Yo","sections":[]}', 'now');
           INSERT INTO row_comments (task, row, author, text) VALUES (1, 'b', 'person', 'Why?'), (1, 'gone', 'person', 'Old');
           INSERT INTO remote_reports (runner, task, key, revision, written, put, report) VALUES
             ('a', 7, 'schedule:evening@2026-11-20T18:00:00Z', 1, 1, 'now', '{"date":"2026-11-20","sections":[]}');"#,
    )
    .unwrap();

    apply(&mut db, false).unwrap();

    type Head = (i64, i64, i64, Option<String>, Option<String>);
    let heads: Vec<Head> = db
        .prepare(
            "SELECT picks_open, picks_total, comments_open, writer, series FROM report_heads
             UNION ALL SELECT picks_open, picks_total, comments_open, writer, series
             FROM remote_report_heads",
        )
        .unwrap()
        .query_map([], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
            ))
        })
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    let writer = |abbot: &str, trigger: &str| {
        Some(format!(
            r#"{{"abbot":{abbot},"trigger":"{trigger}","source":null,"workflow":"bonjour"}}"#
        ))
    };
    assert_eq!(
        heads,
        [
            (
                1,
                2,
                1,
                writer(r#"{"id":"wren","name":null}"#, "morning"),
                Some("trigger/morning".into())
            ),
            (0, 0, 0, writer("null", "cli"), None),
            (0, 0, 0, None, Some("trigger/evening".into())),
        ]
    );
}

#[test]
fn a_file_at_278_gains_action_results_and_the_release_before_still_opens_it() {
    let mut db = at(278);
    db.execute_batch(
        "INSERT INTO tasks (id, key, workflow, step, state, trigger, source)
           VALUES (1, 'k', 'w', 'probe', 'ready', 'cli', 'e');
         INSERT INTO actions (id, task, step, action, status) VALUES (5, 1, 'probe', 'run', 'running');",
    )
    .unwrap();

    apply(&mut db, false).unwrap();

    assert_eq!(
        floor_after(278, 230),
        230,
        "279 keeps the oldest schema that opens it"
    );
    db.execute(
        "INSERT INTO action_results (action, generation, object) VALUES (5, 0, '{\"outcome\":\"found\"}')",
        [],
    )
    .unwrap();
    let object: String = db
        .query_row(
            "SELECT object FROM action_results WHERE action = 5",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(object, "{\"outcome\":\"found\"}");
    let actions: i64 = db
        .query_row("SELECT count(*) FROM actions", [], |row| row.get(0))
        .unwrap();
    assert_eq!(actions, 1, "the old rows stay");
}

#[test]
fn a_file_at_275_gains_the_headline_and_line_of_each_report_it_holds_and_keeps_them() {
    let mut db = at(275);
    db.execute_batch(
        r#"INSERT INTO tasks (id, key, workflow, step, state, trigger, source) VALUES
             (1, 'cli:a', 'bonjour', 'write', 'done', 'cli', 'e');
           INSERT INTO reports (task, revision, report, put) VALUES
             (1, 1, '{"date":"2026-11-20","greeting":"Hi","headline":"Ship","line":"One pick","sections":[]}', 'now');
           INSERT INTO remote_reports (runner, task, key, revision, written, put, report) VALUES
             ('a', 7, 'cli:b', 1, 1, 'now', '{"date":"2026-11-20","greeting":"Yo","sections":[]}');"#,
    )
    .unwrap();

    apply(&mut db, false).unwrap();
    db.execute(
        r#"UPDATE remote_reports SET report = '{"greeting":"Yo","headline":"Later"}'"#,
        [],
    )
    .unwrap();

    let titles: Vec<(Option<String>, Option<String>)> = db
        .prepare(
            "SELECT headline, line FROM report_titles
             UNION ALL SELECT headline, line FROM remote_report_titles",
        )
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(
        titles,
        [
            (Some("Ship".into()), Some("One pick".into())),
            (Some("Later".into()), None)
        ]
    );
}

#[test]
fn a_file_at_279_keeps_its_threads_and_replies_as_they_read_and_the_release_before_opens_it() {
    let mut db = at(279);
    db.execute_batch(
        r#"INSERT INTO tasks (id, key, workflow, step, state, trigger, source)
             VALUES (1, 'k', 'w', 'write', 'done', 'cli', 'e');
           INSERT INTO row_comments (id, task, row, reply_to, author, text, created, resolved) VALUES
             (1, 1, 'a', NULL, 'person', 'Why?', '2026-11-20T08:00:00Z', 0),
             (2, 1, 'a', 1, 'agent', 'Because', '2026-11-20T08:01:00Z', 0),
             (3, 1, 'gone', NULL, 'person', 'Old', '2026-11-20T08:02:00Z', 0);
           INSERT INTO reports (task, revision, report, put) VALUES (1, 4, '{"date":"2026-11-20",
             "since":"2026-11-19T18:00:00Z","greeting":"Hi","sections":[{"id":"s","title":"S",
             "rows":[{"id":"a","text":"Ship"}]}]}', 'now');"#,
    )
    .unwrap();

    apply(&mut db, false).unwrap();

    assert_eq!(
        floor_after(279, 230),
        230,
        "280 keeps the oldest schema that opens it"
    );
    let report = crate::sections::show_local(&db, Some(1)).unwrap().unwrap();
    let thread = serde_json::json!({
        "id": 1, "author": "person", "text": "Why?", "created": "2026-11-20T08:00:00Z",
        "resolved": false,
        "replies": [{ "id": 2, "author": "agent", "text": "Because", "created": "2026-11-20T08:01:00Z" }],
    });
    assert_eq!(
        report["sections"][0]["rows"][0]["comments"],
        serde_json::json!([thread])
    );
    let mut listed = thread;
    listed["anchor"] = serde_json::json!({ "kind": "row", "row": "a" });
    listed["quote"] = serde_json::Value::Null;
    listed["part"] = serde_json::json!("here");
    assert_eq!(
        report["comments"],
        serde_json::json!([listed]),
        "a thread on a gone row stays hidden"
    );
    assert_eq!(report["comments_open"], 1);
}

#[test]
fn a_file_at_281_counts_each_report_it_holds_as_read_and_the_release_before_still_opens_it() {
    let mut db = at(281);
    db.execute_batch(
        r#"INSERT INTO tasks (id, key, workflow, step, state, trigger, source) VALUES
             (1, 'cli:a', 'bonjour', 'write', 'done', 'cli', 'e'),
             (2, 'cli:b', 'bonjour', 'write', 'done', 'cli', 'e');
           INSERT INTO reports (task, revision, report, put) VALUES
             (1, 1, '{"date":"2026-11-20","greeting":"Hi","sections":[]}', '2026-11-20T08:00:00Z');
           INSERT INTO remote_reports (runner, task, key, revision, written, put, report) VALUES
             ('a', 7, 'cli:c', 1, 1, '2026-11-20T09:00:00Z', '{"date":"2026-11-20","greeting":"Yo","sections":[]}');"#,
    )
    .unwrap();

    apply(&mut db, false).unwrap();

    assert_eq!(
        floor_after(281, 230),
        230,
        "282 keeps the oldest schema that opens it"
    );
    db.execute_batch(
        r#"UPDATE reports SET revision = 2, put = '2026-11-21T08:00:00Z' WHERE task = 1;
           INSERT INTO reports (task, revision, report, put) VALUES
             (2, 1, '{"date":"2026-11-21","greeting":"New","sections":[]}', '2026-11-21T09:00:00Z');"#,
    )
    .unwrap();
    let listed = crate::sections::list(&db, &Default::default()).unwrap();
    let read: Vec<(String, bool)> = listed
        .as_array()
        .unwrap()
        .iter()
        .map(|head| (head["task"].to_string(), head["read_at"].is_string()))
        .collect();
    assert_eq!(
        read,
        [
            ("2".to_owned(), false),
            ("1".to_owned(), true),
            ("\"a:7\"".to_owned(), true)
        ],
        "a report written after the upgrade is unread, and a later write keeps one read"
    );
}

#[test]
fn a_file_at_284_keeps_its_runs_on_main_and_the_release_before_still_opens_it() {
    let mut db = at(284);
    db.execute_batch(
        r#"INSERT INTO tasks (id, key, workflow, step, state, trigger, source) VALUES
             (1, 'cli:a', 'bonjour', 'write', 'running', 'cli', 'e');
           INSERT INTO runs (id, task, step, tmux, session, ended) VALUES
             (1, 1, 'write', 'priory-1', 'old', '2027-01-01T00:00:00Z'),
             (2, 1, 'write', 'priory-1', 'new', NULL);"#,
    )
    .unwrap();

    apply(&mut db, false).unwrap();
    db.execute(
        "INSERT INTO run_accounts (run, name, identity) VALUES (2, 'second', 'acct-2')",
        [],
    )
    .unwrap();

    assert_eq!(
        floor_after(284, 230),
        230,
        "285 keeps the oldest schema that opens it"
    );
    assert_eq!(super::session_account(&db, "old").unwrap(), "main");
    assert_eq!(super::session_account(&db, "new").unwrap(), "second");
    assert_eq!(super::session_account(&db, "none").unwrap(), "main");
}

#[test]
fn a_file_at_285_resumes_its_sessions_until_a_person_drops_one() {
    let mut db = at(285);
    db.execute_batch(
        r#"INSERT INTO tasks (id, key, workflow, step, state, trigger, source) VALUES
             (1, 'cli:a', 'bonjour', 'write', 'asleep', 'cli', 'e');
           INSERT INTO runs (id, task, step, agent, tmux, session, ready, ended) VALUES
             (1, 1, 'write', 'writer', 'priory-1', 'kept', 1, '2027-01-01T00:00:00Z');"#,
    )
    .unwrap();

    apply(&mut db, false).unwrap();

    assert_eq!(
        floor_after(285, 230),
        230,
        "286 keeps the oldest schema that opens it"
    );
    assert_eq!(
        super::resumable(&db, 1, "writer").unwrap().as_deref(),
        Some("kept")
    );
    db.execute(
        "INSERT INTO dropped_sessions (session, task) VALUES ('kept', 1)",
        [],
    )
    .unwrap();
    assert_eq!(super::resumable(&db, 1, "writer").unwrap(), None);
}
