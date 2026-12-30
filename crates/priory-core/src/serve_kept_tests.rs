//! The listings a body kept by its tables answers: every table their read uses counts its changes.

use super::*;
use crate::shared::tables::Marks;
use crate::shared::tables::{self, Catalog};
use std::collections::BTreeSet;
use std::path::Path;

/// What the server serves for an empty factory.
fn served() -> Served {
    let snapshots = Arc::new(AtomicUsize::new(0));
    Served::of(
        &Factory::default(),
        Terminal::default(),
        snapshots.clone(),
        Tails::new(snapshots),
    )
}

/// The tables the read of `path` uses on `db`.
fn read_tables(db: &Result<rusqlite::Connection, String>, path: &str) -> BTreeSet<String> {
    let request = Request::get(path, priory_runtime::clock::stopwatch());
    let served = served();
    let (reply, tables) = tables::recorded(db.as_ref().unwrap(), || {
        route(db, Path::new("/nonexistent"), &served, false, &request)
    });
    assert_eq!(
        reply.status,
        200,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    tables.unwrap()
}

/// The kept listings' paths.
const PATHS: [&str; 4] = [
    "/api/desk",
    "/api/asks",
    "/api/tasks",
    "/api/tasks?pr=github%3Ao%2Fr%231",
];

/// One row or two of what each listing shows, so the listings take their rarer branches too: a
/// running and a held task, open, held and answered asks, a prompt in doubt, a stall, a dialog,
/// the day's events, and another runner's open ask with its writes.
const SEED: &str = "
INSERT INTO tasks (id, key, workflow, step, state, lane, trigger, source)
  VALUES (1, 'k1', 'w', 's', 'running', 'l', 'cli', 'e1'),
         (2, 'k2', 'w', 's', 'queued', 'l', 'cli', 'e2'),
         (3, 'k3', 'w', 's', 'done', 'l', 'cli', 'e3');
INSERT INTO owns (task, resource) VALUES (1, 'github:o/r#1'), (3, 'github:o/r#1');
INSERT INTO asks (id, task, step, kind, question, options) VALUES
  (1, 1, 's', 'agent', 'Which?', '[\"a\",\"b\"]'),
  (2, 3, 's', 'agent', 'Ship?', '[\"yes\"]');
UPDATE asks SET answer = 'yes', answered = strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-1 hour') WHERE id = 2;
INSERT INTO runs (id, task, step, tmux, session) VALUES (1, 1, 's', 't', 's');
INSERT INTO outbox (task, run, text, state) VALUES (1, 1, 'go on', 'uncertain');
INSERT INTO inbox (id, type, subject, time, data, links, outcome) VALUES
  ('e9', 'github.issues.opened', 'o/r#1', strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-1 hour'),
   '{\"repo\":\"o/r\",\"issue\":1}', '[]', 'ignored'),
  ('e10', 'github.issue_comment.created', 'o/r#1', strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-1 hour'),
   '{\"repo\":\"o/r\",\"issue\":1,\"actor\":\"someone\"}', '[]', 'outsider');
INSERT INTO snoozes (kind, item, task, snoozed, until) VALUES
  ('task', 2, 2, '2026-12-20T10:00:00Z', '2099-01-01T00:00:00Z');
INSERT INTO holds (task, reason, kind, until, resume) VALUES
  (2, 'later', 'time', '2099-01-01T00:00:00Z', 'queued');
INSERT INTO pending_answers (call, ask, revision, answer, by, due, ended, outcome) VALUES
  ('c1', 1, 1, 'a', 'me', '2099-01-01T00:00:00Z', '2026-12-20T10:00:00Z', 'withdrawn');
INSERT INTO stalls (resource, missing, task) VALUES ('github:o/r#1', 'checks', 1);
INSERT INTO stall_alarms (stall, at) SELECT id, since FROM stalls;
INSERT INTO run_dialogs (run, since) VALUES (1, '2026-12-20T10:00:00Z');
INSERT INTO todos (text) VALUES ('Write it down.');
INSERT INTO runner (id, name) VALUES (1, 'here');
INSERT INTO leases (runner, alive) VALUES ('there', 1800000000);
INSERT INTO remote_asks (runner, ask, version, data) VALUES ('there', 7, 1,
  '{\"id\":7,\"state\":\"open\",\"since\":\"2026-12-20T10:00:00Z\",\"question\":\"Merge?\",\"options\":[\"yes\"],\"risk\":[]}'),
  ('there', 8, 1,
  '{\"id\":8,\"state\":\"answered\",\"since\":\"2026-12-20T10:00:00Z\",\"answered_at\":\"2026-12-20T11:00:00Z\",\"question\":\"Old?\",\"options\":[\"yes\"],\"risk\":[]}');
INSERT INTO remote_submissions (submission, runner, ask, revision, verb, text, sent) VALUES
  ('s1', 'there', 7, 1, 'answer', 'yes', '2026-12-20T10:30:00Z');
INSERT INTO remote_comment_submissions (submission, runner, ask, revision, verb, body, sent)
  VALUES ('s2', 'there', 7, 1, 'comment', 'Why?', '2026-12-20T10:31:00Z');
";

/// A state with `SEED` in it.
fn seeded() -> Result<rusqlite::Connection, String> {
    let db = crate::state::memory();
    db.execute_batch(SEED).unwrap();
    Ok(db)
}

/// The tables of the schema whose rows `tables` names.
fn stored(db: &rusqlite::Connection, tables: &BTreeSet<String>) -> BTreeSet<String> {
    let catalog = Catalog::read(db).unwrap();
    tables
        .iter()
        .filter(|table| catalog.tables.contains(*table) && *table != "revision")
        .cloned()
        .collect()
}

#[test]
fn every_table_a_kept_listing_reads_counts_each_insert_update_and_delete() {
    let mut read = BTreeSet::new();
    for state in [Ok(crate::state::memory()), seeded()] {
        let db = state.as_ref().unwrap();
        let counted = Catalog::read(db).unwrap().counted;
        for path in PATHS {
            let tables = stored(db, &read_tables(&state, path));
            let uncounted: Vec<_> = tables.difference(&counted).collect();
            assert!(
                uncounted.is_empty(),
                "{path} reads tables that count no changes: {uncounted:?}"
            );
            read.extend(tables);
        }
    }
    let state = seeded();
    let db = state.as_ref().unwrap();
    db.pragma_update(None, "foreign_keys", false).unwrap();
    let mut written = 0;
    for table in &read {
        let rows: i64 = db
            .query_row(&format!("SELECT count(*) FROM \"{table}\""), [], |row| {
                row.get(0)
            })
            .unwrap();
        if rows == 0 {
            continue;
        }
        let column: String = db
            .query_row(
                &format!("SELECT name FROM pragma_table_info('{table}')"),
                [],
                |row| row.get(0),
            )
            .unwrap();
        for write in [
            format!("UPDATE \"{table}\" SET \"{column}\" = \"{column}\""),
            format!(
                "CREATE TEMP TABLE kept AS SELECT * FROM main.\"{table}\"; DELETE FROM main.\"{table}\""
            ),
            format!(
                "INSERT OR IGNORE INTO main.\"{table}\" SELECT * FROM temp.kept; DROP TABLE temp.kept"
            ),
        ] {
            let marks = Marks::read(db).unwrap();
            let used = marks
                .used(db, &BTreeSet::from([table.clone()]))
                .unwrap()
                .unwrap();
            db.execute_batch(&write).unwrap();
            assert!(
                !Marks::read(db).unwrap().stand(&used),
                "{write} left {table}'s count still"
            );
        }
        written += 1;
    }
    assert!(
        written >= 20,
        "only {written} of the tables read hold a row of the seed"
    );
}

/// A step of a run on the state: a write on the server's connection or another one, the next
/// minute, or a change of the schema.
#[derive(Clone, Debug)]
enum Step {
    /// Every row of a table read goes, or comes back as the seed had it.
    Clear(usize, bool),
    Restore(usize, bool),
    /// A write that leaves every value as it was.
    Touch(usize, bool),
    /// One of `EDITS`.
    Edit(usize, bool),
    Minute,
    Schema,
}

/// Writes that change what a listing shows.
const EDITS: [&str; 8] = [
    "UPDATE tasks SET lane = lane || 'x' WHERE id = 2",
    "UPDATE asks SET question = question || '?' WHERE id = 1",
    "UPDATE remote_asks SET data = json_set(data, '$.question', 'Q' || abs(random() % 9)) WHERE ask = 7",
    "UPDATE leases SET alive = alive + 60",
    "UPDATE pending_answers SET outcome = CASE WHEN outcome IS NULL THEN 'withdrawn' END, ended = NULL",
    "UPDATE snoozes SET until = CASE WHEN until > '2050' THEN '2000-01-01T00:00:00Z' ELSE '2099-01-01T00:00:00Z' END",
    "UPDATE remote_submissions SET outcome = CASE WHEN outcome IS NULL THEN 'answered' END",
    "UPDATE inbox SET outcome = CASE outcome WHEN 'ignored' THEN 'outsider' ELSE 'ignored' END WHERE id = 'e9'",
];

fn step() -> impl proptest::strategy::Strategy<Value = Step> {
    use proptest::prelude::*;
    prop_oneof![
        (any::<usize>(), any::<bool>()).prop_map(|(table, other)| Step::Clear(table, other)),
        (any::<usize>(), any::<bool>()).prop_map(|(table, other)| Step::Restore(table, other)),
        (any::<usize>(), any::<bool>()).prop_map(|(table, other)| Step::Touch(table, other)),
        (0..EDITS.len(), any::<bool>()).prop_map(|(edit, other)| Step::Edit(edit, other)),
        Just(Step::Minute),
        Just(Step::Schema),
    ]
}

/// A table's rows as the seed had them.
struct Stash {
    table: String,
    columns: usize,
    rows: Vec<Vec<rusqlite::types::Value>>,
}

impl Stash {
    fn of(db: &rusqlite::Connection, table: &str) -> Stash {
        let mut statement = db.prepare(&format!("SELECT * FROM \"{table}\"")).unwrap();
        let columns = statement.column_count();
        let rows = statement
            .query_map([], |row| (0..columns).map(|i| row.get(i)).collect())
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        Stash {
            table: table.to_owned(),
            columns,
            rows,
        }
    }

    fn restore(&self, db: &rusqlite::Connection) {
        let marks = vec!["?"; self.columns].join(", ");
        let insert = format!("INSERT OR IGNORE INTO \"{}\" VALUES ({marks})", self.table);
        for row in &self.rows {
            db.execute(&insert, rusqlite::params_from_iter(row))
                .unwrap();
        }
    }
}

/// A reply's body without the milliseconds left of a held answer, which every read counts anew.
fn comparable(reply: &Reply) -> String {
    let left = regex::Regex::new(r#""left_ms":\d+"#).unwrap();
    left.replace_all(&String::from_utf8_lossy(&reply.body), r#""left_ms":0"#)
        .into_owned()
}

/// Runs `steps` on a seeded state file, and after each one reads every kept listing through the
/// server's cache and afresh, which must give the same body.
fn kept_bodies_match_fresh_ones(steps: &[Step]) {
    let dir = std::env::temp_dir().join(format!(
        "priory-kept-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("state.db");
    let _ = std::fs::remove_file(&path);
    let server = crate::state::open_at(&path).unwrap();
    server.execute_batch(SEED).unwrap();
    let other = crate::state::open_at(&path).unwrap();
    for db in [&server, &other] {
        db.pragma_update(None, "foreign_keys", false).unwrap();
    }
    let state = Ok(server);
    let mut read = BTreeSet::new();
    for path in PATHS {
        read.extend(stored(state.as_ref().unwrap(), &read_tables(&state, path)));
    }
    let server = state.as_ref().unwrap();
    let stashes: Vec<Stash> = read
        .iter()
        .map(|table| Stash::of(server, table))
        .filter(|stash| !stash.rows.is_empty())
        .collect();
    let served = Arc::new(served());
    let shared = crate::shared::Shared::default();
    let mut now: jiff::Timestamp = "2026-12-28T10:00:00Z".parse().unwrap();
    let mut scratch = false;
    for (at, step) in steps.iter().enumerate() {
        let on = |other_one: bool| if other_one { &other } else { server };
        match step {
            Step::Clear(table, other_one) => {
                let stash = &stashes[table % stashes.len()];
                on(*other_one)
                    .execute(&format!("DELETE FROM \"{}\"", stash.table), [])
                    .unwrap();
            }
            Step::Restore(table, other_one) => {
                stashes[table % stashes.len()].restore(on(*other_one))
            }
            Step::Touch(table, other_one) => {
                let stash = &stashes[table % stashes.len()];
                on(*other_one)
                    .execute(
                        &format!("UPDATE \"{0}\" SET rowid = rowid", stash.table),
                        [],
                    )
                    .ok();
            }
            Step::Edit(edit, other_one) => {
                on(*other_one).execute_batch(EDITS[*edit]).unwrap();
            }
            Step::Minute => now += jiff::SignedDuration::from_mins(1),
            Step::Schema => {
                let change = match scratch {
                    false => "CREATE TABLE scratch (x)",
                    true => "DROP TABLE scratch",
                };
                other.execute_batch(change).unwrap();
                scratch = !scratch;
            }
        }
        // A page reads again only once the revision moves, as each write a page shows makes it
        // move. Some tables move it only beside another's write, which a step leaves out: a body
        // with a countdown, kept by the revision, would then stand for 2 s.
        if !matches!(step, Step::Minute | Step::Schema) {
            on(at % 2 == 0)
                .execute("UPDATE revision SET value = value + 1", [])
                .unwrap();
        }
        for path in PATHS {
            let request = Request::get(path, priory_runtime::clock::stopwatch());
            let route = || route(&state, Path::new("/nonexistent"), &served, false, &request);
            let (key, kept) = shared_key(&request, now).unwrap();
            let kept = shared.read(server, &served, (&key, kept), &request, route);
            let (kept, fresh) = (comparable(&kept), comparable(&route()));
            let differs = kept.bytes().zip(fresh.bytes()).position(|(a, b)| a != b);
            if let Some(at_byte) =
                differs.or((kept.len() != fresh.len()).then_some(kept.len().min(fresh.len())))
            {
                let around = |body: &str| {
                    body.get(at_byte.saturating_sub(200)..(at_byte + 200).min(body.len()))
                        .unwrap_or_default()
                        .to_owned()
                };
                let names: Vec<_> = stashes.iter().map(|stash| &stash.table).collect();
                panic!(
                    "{path} after step {at}, {step:?} of {names:?}: kept\n{}\nfresh\n{}",
                    around(&kept),
                    around(&fresh)
                );
            }
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

proptest::proptest! {
    #![proptest_config(proptest::prelude::ProptestConfig::with_cases(2))]

    #[test]
    fn a_kept_body_is_the_one_a_fresh_read_gives_after_any_write(
        steps in proptest::collection::vec(step(), 12..20)
    ) {
        kept_bodies_match_fresh_ones(&steps);
    }
}

#[test]
fn a_write_to_a_table_the_asks_never_read_keeps_their_body_and_one_they_read_does_not() {
    let state = seeded();
    let db = state.as_ref().unwrap();
    let served = Arc::new(served());
    let shared = crate::shared::Shared::default();
    let now: jiff::Timestamp = "2026-12-28T10:00:00Z".parse().unwrap();
    let computed = std::sync::atomic::AtomicUsize::new(0);
    let read = || {
        let request = Request::get("/api/asks", priory_runtime::clock::stopwatch());
        let (key, kept) = shared_key(&request, now).unwrap();
        shared.read(db, &served, (&key, kept), &request, || {
            computed.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            route(&state, Path::new("/nonexistent"), &served, false, &request)
        })
    };
    let first = read();
    db.execute("UPDATE outbox SET state = 'confirmed'", [])
        .unwrap();
    let after_outbox = read();
    db.execute("UPDATE asks SET question = 'Which one?' WHERE id = 1", [])
        .unwrap();
    let after_asks = read();

    assert_eq!(computed.load(std::sync::atomic::Ordering::SeqCst), 2);
    let revision = |reply: &Reply| {
        serde_json::from_slice::<serde_json::Value>(&reply.body).unwrap()["revision"].clone()
    };
    assert_ne!(
        revision(&first),
        revision(&after_outbox),
        "a kept body takes the revision of now"
    );
    assert!(String::from_utf8_lossy(&after_asks.body).contains("Which one?"));
}

#[test]
fn a_body_a_request_waited_for_keeps_its_own_revision_when_its_tables_moved_since() {
    let state = seeded();
    let db = state.as_ref().unwrap();
    let served = Arc::new(served());
    let shared = crate::shared::Shared::default();
    let now: jiff::Timestamp = "2026-12-28T10:00:00Z".parse().unwrap();
    // Requests A and B arrive together and queue; A computes, then a write opens an ask.
    let arrived = priory_runtime::clock::stopwatch();
    let read = || {
        let request = Request::get("/api/asks", arrived);
        let (key, kept) = shared_key(&request, now).unwrap();
        shared.read(db, &served, (&key, kept), &request, || {
            route(&state, Path::new("/nonexistent"), &served, false, &request)
        })
    };
    let revision = |reply: &Reply| {
        serde_json::from_slice::<serde_json::Value>(&reply.body).unwrap()["revision"]
            .as_i64()
            .unwrap()
    };
    let a = read();
    db.execute(
        "INSERT INTO asks (id, task, step, kind, question, options)
           VALUES (3, 2, 's', 'agent', 'Newer?', '[\"yes\"]')",
        [],
    )
    .unwrap();
    let b = read();

    assert!(!String::from_utf8_lossy(&b.body).contains("Newer?"));
    assert_eq!(
        revision(&b),
        revision(&a),
        "B shows the revision A was read at"
    );
    assert!(
        state::expect_revision(db, Some(revision(&b))).is_err(),
        "an act sent at B's revision is refused"
    );
    assert!(read_fresh(&state, &served).contains("Newer?"));
}

/// The asks a request arriving now gets.
fn read_fresh(state: &Result<rusqlite::Connection, String>, served: &Served) -> String {
    let request = Request::get("/api/asks", priory_runtime::clock::stopwatch());
    String::from_utf8_lossy(&route(state, Path::new("/nonexistent"), served, false, &request).body)
        .into_owned()
}

#[test]
fn a_stall_the_daemon_records_as_an_alarm_is_one_on_the_kept_desk_in_the_same_minute() {
    let state = seeded();
    let db = state.as_ref().unwrap();
    db.execute("DELETE FROM stall_alarms", []).unwrap();
    let served = Arc::new(served());
    let shared = crate::shared::Shared::default();
    let now: jiff::Timestamp = "2026-12-28T10:00:00Z".parse().unwrap();
    let stall = || {
        let request = Request::get("/api/desk", priory_runtime::clock::stopwatch());
        let (key, kept) = shared_key(&request, now).unwrap();
        let reply = shared.read(db, &served, (&key, kept), &request, || {
            route(&state, Path::new("/nonexistent"), &served, false, &request)
        });
        let desk: serde_json::Value = serde_json::from_slice(&reply.body).unwrap();
        desk["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["kind"] == "stall")
            .unwrap()["priority"]
            .clone()
    };
    assert_eq!(stall(), "warning", "the stall began just now");
    // The daemon's pass five minutes on: the page reads again at the revision this moved.
    crate::stall::alarm(
        db,
        priory_runtime::clock::wall() + jiff::SignedDuration::from_mins(6),
    )
    .unwrap();
    assert_eq!(stall(), "alarm");
}
