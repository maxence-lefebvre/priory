//! What the desk, the asks and the tasks cost on a state file, branch by branch and caller by
//! caller. Make the state with `scripts/bench/desk.py`, then run, in a release build:
//!
//! ```sh
//! DESK_DB=DIR/made.db DESK_HOME=DIR/home/priory \
//!   cargo test -p priory-core --release --lib desk_costs -- --ignored --nocapture
//! ```
//!
//! It opens the file read-only, prints the best of 3 times of each branch of the desk's union, the
//! best of 5 of each caller in wall and CPU time, and each caller's statements that took 2 ms or
//! more. `PRIORY_NOW` sets the time it reads at, as the speed benchmark's seed needs.

use super::*;
use rusqlite::OpenFlags;
use rusqlite::trace::{TraceEvent, TraceEventCodes};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::time::Duration;

thread_local! {
    /// Each statement's SQL, with how often it ran and its time in all.
    static PROFILED: RefCell<BTreeMap<String, (u32, Duration)>> = RefCell::default();
}

fn profiled(event: TraceEvent<'_>) {
    if let TraceEvent::Profile(statement, took) = event {
        let sql: String = statement
            .sql()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        PROFILED.with_borrow_mut(|profiled| {
            let entry = profiled.entry(sql).or_default();
            entry.0 += 1;
            entry.1 += took;
        });
    }
}

/// The time this thread has run on a CPU, which a loaded machine stretches less than wall time.
fn cpu() -> Duration {
    let stat = std::fs::read_to_string("/proc/thread-self/schedstat").unwrap_or_default();
    let nanos = stat
        .split_whitespace()
        .next()
        .and_then(|ns| ns.parse().ok());
    Duration::from_nanos(nanos.unwrap_or(0))
}

/// The best of 5 runs of `read`, in wall and CPU time, then the statements of one more, traced,
/// run over 2 ms.
fn timed(db: &Connection, name: &str, read: impl Fn(&Connection)) {
    let (mut best, mut best_cpu) = (Duration::MAX, Duration::MAX);
    for _ in 0..5 {
        let (started, on_cpu) = (priory_runtime::clock::stopwatch(), cpu());
        read(db);
        best = best.min(started.elapsed());
        best_cpu = best_cpu.min(cpu() - on_cpu);
    }
    PROFILED.with_borrow_mut(BTreeMap::clear);
    db.trace_v2(TraceEventCodes::SQLITE_TRACE_PROFILE, Some(profiled));
    read(db);
    db.trace_v2(TraceEventCodes::empty(), None);
    println!("== {name}: {best:.1?}, {best_cpu:.1?} on a CPU");
    let mut slow: Vec<_> = PROFILED.with_borrow(|profiled| {
        profiled
            .iter()
            .filter(|(_, (_, took))| *took >= Duration::from_millis(2))
            .map(|(sql, (count, took))| (sql.chars().take(220).collect::<String>(), *count, *took))
            .collect()
    });
    slow.sort_by_key(|(_, _, took)| std::cmp::Reverse(*took));
    for (sql, count, took) in slow {
        println!("   {took:.1?} in {count} runs: {sql}");
    }
}

#[test]
#[ignore = "reads a state file: run it by name, in a release build"]
fn desk_costs() {
    let path = std::env::var("DESK_DB").expect("DESK_DB names the state file");
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let home = std::path::PathBuf::from(std::env::var("DESK_HOME").expect("DESK_HOME is set"));
    let now = priory_intake::intake::now().unwrap_or_else(|_| priory_runtime::clock::wall());
    for (number, branch) in DESK.split("UNION ALL").enumerate() {
        let head: String = branch
            .split_whitespace()
            .take(8)
            .collect::<Vec<_>>()
            .join(" ");
        let count = format!("SELECT count(*) FROM ({branch})");
        let mut best = Duration::MAX;
        let mut rows = 0i64;
        for _ in 0..3 {
            let started = priory_runtime::clock::stopwatch();
            // The queue's branch reads a CTE of `desk_items`, so alone it counts -1.
            rows = db.query_row(&count, [], |row| row.get(0)).unwrap_or(-1);
            best = best.min(started.elapsed());
        }
        println!("branch {number:2} {best:>10.1?} rows {rows:5}: {head}");
    }
    timed(&db, "desk_items", |db| {
        rows(db, &desk_items(), []).unwrap();
    });
    timed(&db, "desk", |db| {
        desk(db, &home, false, now).unwrap();
    });
    timed(&db, "unseen", |db| {
        unseen(db, now).unwrap();
    });
    timed(&db, "next", |db| {
        next(db, now).unwrap();
    });
    let window = crate::report::window(&db, None, &now.to_string()).unwrap();
    timed(&db, "attention", |db| {
        crate::report::attention::attention(db, &window, "lane").unwrap();
    });
    timed(&db, "aggregate::title", |db| {
        crate::aggregate::title(db, 1).unwrap();
    });
    let week_ago = (now - jiff::SignedDuration::from_hours(24 * 7)).to_string();
    timed(&db, "recent_asks", |db| {
        recent_asks(db, &[], &[], Some(&week_ago)).unwrap();
    });
    timed(&db, "recent_tasks", |db| {
        recent_tasks(db, Some(&week_ago)).unwrap();
    });
}
