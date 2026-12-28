//! Every statement a pass runs reads the tables that grow without bound through an index.

use super::pass_costs::{pass, ran};
use super::test_support::{Counts, seed, workflow};
use super::*;
use std::collections::BTreeSet;
use std::fs;

/// The tables that keep a row for each event, prompt, run or ask.
const GROWING: [&str; 4] = ["inbox", "outbox", "runs", "asks"];

/// Scans left for later, each as its plan line and a piece of its statement.
const KNOWN: [(&str, &str); 3] = [
    // `owned` is a view built once a statement, and `watches::post` reads it only after a change.
    (
        "SEARCH held USING AUTOMATIC PARTIAL COVERING INDEX (task=?)",
        "FROM owned AS held",
    ),
    // Only for a deployed hold that went unreadable: an index on the deploy events would end it.
    ("SCAN failed", "FROM inbox AS failed"),
    // Only once analyzed with an empty `run_scopes`: with no statistics it reads `run_scopes` first.
    ("SCAN runs", "FROM run_scopes JOIN runs"),
];

/// Words that can follow a table's name in place of an alias.
const KEYWORDS: [&str; 22] = [
    "AS",
    "WHERE",
    "JOIN",
    "LEFT",
    "INNER",
    "CROSS",
    "ON",
    "USING",
    "SET",
    "GROUP",
    "ORDER",
    "LIMIT",
    "UNION",
    "EXCEPT",
    "INTERSECT",
    "WINDOW",
    "VALUES",
    "SELECT",
    "DEFAULT",
    "RETURNING",
    "NOT",
    "INDEXED",
];

/// The names `sql` gives the growing tables: their own, and each alias.
fn names(sql: &str) -> BTreeSet<String> {
    let words: Vec<&str> = sql
        .split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .filter(|word| !word.is_empty())
        .collect();
    let mut names: BTreeSet<String> = GROWING.iter().map(|table| table.to_string()).collect();
    for (at, word) in words.iter().enumerate() {
        if !GROWING.contains(word) {
            continue;
        }
        let mut next = words.get(at + 1);
        if next.is_some_and(|next| next.eq_ignore_ascii_case("AS")) {
            next = words.get(at + 2);
        }
        if let Some(alias) = next.filter(|next| {
            !KEYWORDS
                .iter()
                .any(|keyword| keyword.eq_ignore_ascii_case(next))
        }) {
            names.insert(alias.to_string());
        }
    }
    names
}

/// Each line of the plans of `statements` that reads a growing table whole, through no index or
/// a full one, or that builds an index for one run of a statement.
fn scans(db: &Connection, statements: &BTreeSet<String>) -> BTreeSet<String> {
    let partial: BTreeSet<String> = db
        .prepare("SELECT name FROM sqlite_schema WHERE type = 'index' AND sql LIKE '% WHERE %'")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    let mut found = BTreeSet::new();
    for sql in statements {
        let Ok(mut plan) = db.prepare(&format!("EXPLAIN QUERY PLAN {sql}")) else {
            continue;
        };
        let nulls = vec![rusqlite::types::Null; plan.parameter_count()];
        let lines: Vec<String> = plan
            .query_map(rusqlite::params_from_iter(nulls), |row| row.get(3))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        let names = names(sql);
        for line in lines {
            let mut words = line.split(' ');
            let whole = words.next() == Some("SCAN")
                && words.next().is_some_and(|table| names.contains(table))
                && !line
                    .rsplit(' ')
                    .next()
                    .is_some_and(|index| partial.contains(index));
            let known = KNOWN
                .iter()
                .any(|(known, piece)| line == *known && sql.contains(piece));
            if (whole || line.contains("AUTOMATIC")) && !known {
                let short = sql.split_whitespace().collect::<Vec<_>>().join(" ");
                found.insert(format!("{line} in: {short}"));
            }
        }
    }
    found
}

/// The scans of a pass on a small seed with `done_lately` tasks just done, before and after
/// `ANALYZE`.
fn pass_scans(done_lately: i64) -> BTreeSet<String> {
    let dir = std::env::temp_dir().join(format!(
        "priory-pass-scans-{}-{done_lately}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("workflows")).unwrap();
    fs::write(dir.join("factory.toml"), "name = \"t\"\n").unwrap();
    fs::write(dir.join("workflows/w.toml"), workflow(&["a"])).unwrap();
    let factory = priory_factory::rules::validated(&dir).unwrap();
    let path = dir.join("state.db");
    let mut db = state::open_at(&path).unwrap();
    let counts = Counts {
        tasks: 200,
        runs: 400,
        actions: 1_000,
        waits: 400,
        inbox: 3_000,
        outbox: 300,
        // No live run, so the runs phase asks tmux nothing.
        live: 0,
        done_lately,
    };
    seed(&db, &counts);
    ran();
    pass(&mut db, &path, &dir, &factory);
    let statements = ran();
    let mut found = scans(&db, &statements);
    db.execute_batch("ANALYZE").unwrap();
    found.extend(scans(&db, &statements));
    drop(db);
    fs::remove_dir_all(&dir).unwrap();
    found
}

#[test]
fn a_quiet_pass_reads_no_growing_table_whole() {
    assert_eq!(pass_scans(0), BTreeSet::new());
}

#[test]
fn a_pass_after_a_task_is_done_reads_no_growing_table_whole() {
    assert_eq!(pass_scans(2), BTreeSet::new());
}
