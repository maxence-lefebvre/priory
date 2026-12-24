//! What each part of a daemon pass costs on a large state, statement by statement. Run it with:
//!
//! ```sh
//! cargo test -p priory-core --release --lib pass_costs -- --ignored --nocapture
//! ```
//!
//! It seeds the state that `test_support::seed` describes, runs the pass's database steps once
//! with SQLite's profile hook on, and prints each statement that took at least a millisecond in
//! all, with its query plan. `LOAD_SCALE` multiplies the seeded counts.

use super::test_support::{Counts, seed, workflow};
use super::*;
use rusqlite::trace::{TraceEvent, TraceEventCodes};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs;
use std::sync::mpsc::channel;

thread_local! {
    /// Each statement's SQL, with how often it ran and its time in all.
    static PROFILED: RefCell<BTreeMap<String, (u32, Duration)>> = RefCell::default();
}

fn profiled(event: TraceEvent<'_>) {
    if let TraceEvent::Profile(statement, took) = event {
        let sql = statement.sql().to_string();
        PROFILED.with_borrow_mut(|profiled| {
            let entry = profiled.entry(sql).or_default();
            entry.0 += 1;
            entry.1 += took;
        });
    }
}

/// Runs `step` with the profile hook on, and prints its time and its statements over 1 ms.
fn timed(db: &mut Connection, name: &str, step: impl FnOnce(&mut Connection)) {
    PROFILED.with_borrow_mut(BTreeMap::clear);
    db.trace_v2(TraceEventCodes::SQLITE_TRACE_PROFILE, Some(profiled));
    let started = Instant::now();
    step(db);
    let took = started.elapsed();
    db.trace_v2(TraceEventCodes::empty(), None);
    println!("== {name}: {took:.1?}");
    let mut slow: Vec<_> = PROFILED.with_borrow(|profiled| {
        profiled
            .iter()
            .filter(|(_, (_, took))| *took >= Duration::from_millis(1))
            .map(|(sql, (count, took))| (sql.clone(), *count, *took))
            .collect()
    });
    slow.sort_by_key(|(_, _, took)| std::cmp::Reverse(*took));
    for (sql, count, took) in slow {
        let short: String = sql.split_whitespace().collect::<Vec<_>>().join(" ");
        println!("-- {took:.1?} in {count} runs: {short}");
        let plan = db
            .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
            .and_then(|mut plan| {
                // Bound as nulls: the plan depends on the SQL, not on the values.
                let nulls = vec![rusqlite::types::Null; plan.parameter_count()];
                plan.query_map(rusqlite::params_from_iter(nulls), |row| {
                    row.get::<_, String>(3)
                })?
                .collect::<Result<Vec<_>, _>>()
            })
            .unwrap_or_else(|error| vec![format!("(no plan: {error})")]);
        for line in plan {
            println!("     {line}");
        }
    }
}

#[test]
#[ignore = "seeds 300,000 inbox rows: run it by name, in a release build"]
fn pass_costs() {
    let dir = std::env::temp_dir().join(format!("priory-pass-costs-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("workflows")).unwrap();
    fs::write(dir.join("factory.toml"), "name = \"t\"\n").unwrap();
    fs::write(dir.join("workflows/w.toml"), workflow(&["a"])).unwrap();
    let factory = priory_factory::rules::validated(&dir).unwrap();
    let mut db = state::open_at(&dir.join("state.db")).unwrap();
    let counts = Counts::scaled();
    let started = Instant::now();
    seed(&db, &counts);
    println!(
        "seeded {} tasks, {} runs, {} actions, {} waits and {} inbox rows in {:.1?}",
        counts.tasks,
        counts.runs,
        counts.actions,
        counts.waits,
        counts.inbox,
        started.elapsed()
    );
    db.execute_batch("ANALYZE").unwrap();
    let trace = Trace {
        factory: &factory,
        revision: None,
        machine: None,
        runner: None,
        usage: |_, _| None,
    };
    let share = Share::of(&factory, None);
    let kit = crate::kit::Fetchers::new(&db, &factory, &dir).unwrap();
    let (_sender, socket) = channel();
    let mut lines = Lines {
        socket: &socket,
        waiting: VecDeque::new(),
        again: None,
    };
    let head = |_: &Path, _: &str| None;
    let now = intake::now().unwrap();

    timed(&mut db, "runners::prune", |db| {
        runners::prune(db).unwrap();
    });
    timed(&mut db, "tend (the runs phase)", |db| {
        tend(
            db,
            &trace,
            &share,
            &dir,
            &[],
            &Ok(()),
            &mut Vec::new(),
            &mut crate::recipe::Running::default(),
            &mut crate::connectors::Probes::default(),
            kit.current(),
            &mut Entering::default(),
            &mut Vec::new(),
            &mut HashMap::new(),
            &mut std::collections::HashSet::new(),
            &mut sweep::Sweeping::default(),
            &mut runners::wants::Wanting::default(),
            &mut lines,
            true,
        )
        .unwrap();
    });
    timed(&mut db, "autopilot::tick", |db| {
        crate::autopilot::tick(db, &trace, &head).unwrap();
    });
    timed(&mut db, "tools::heard_all", |db| {
        tools::heard_all(db, &trace).unwrap();
    });
    timed(&mut db, "gauge::time_out", |db| {
        crate::gauge::time_out(db, &trace).unwrap();
    });
    timed(&mut db, "snooze::tick", |db| {
        snooze::tick(db, &trace).unwrap();
    });
    timed(&mut db, "held::tick", |db| {
        crate::held::tick(db, &trace, now).unwrap();
    });
    timed(&mut db, "report::attention::notice", |db| {
        crate::report::attention::notice(db, &factory, &now.to_string()).unwrap();
    });
    timed(&mut db, "routing a check run", |db| {
        let message = herdr_bus::Message::new(
            "github.check_run.completed",
            serde_json::json!({"repo": "acme/shop", "pull_request": 40, "head_sha": "28",
                "name": "test (1)", "conclusion": "success", "status": "completed"}),
        );
        let tx = db.transaction().unwrap();
        state::handle_in(&tx, &message, &trace, None).unwrap();
        tx.commit().unwrap();
    });
    drop(db);
    fs::remove_dir_all(&dir).unwrap();
}
