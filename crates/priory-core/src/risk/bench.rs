use super::*;

/// Run it with `cargo test --release -p priory-core --lib the_risk_of_20_pages -- --ignored --nocapture`.
#[test]
#[ignore = "a benchmark: run it with --release --ignored --nocapture"]
fn the_risk_of_20_pages_on_7600_tasks_with_5_ended_steps_each() {
    let path = std::env::temp_dir().join(format!("priory-risk-{}.db", std::process::id()));
    let db = crate::state::open_at(&path).unwrap();
    db.execute_batch(
        "WITH RECURSIVE n (n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM n WHERE n < 7600)
         INSERT INTO tasks (id, key, workflow, step, state, trigger, source)
           SELECT n, 'cli:task-' || n, 'build', 'merge', 'done', 'cli', 'e' || n FROM n;
         WITH RECURSIVE n (n) AS (SELECT 0 UNION ALL SELECT n + 1 FROM n WHERE n < 37999)
         INSERT INTO trace (id, type, time, event)
           SELECT 'e' || n, 'factory.step.ended', '2026-12-01T00:00:00Z', json_object('data',
             json_object('task', CAST(n / 5 + 1 AS TEXT), 'workflow', 'build',
               'step', 's' || (n % 5), 'effect', iif(n % 5 = 4, 'irreversible', 'reversible'),
               'outcome', 'done')) FROM n",
    )
    .unwrap();
    let now: Timestamp = "2026-12-23T00:00:00Z".parse().unwrap();

    let began = priory_runtime::clock::stopwatch();
    let once = recent(&db, &Gates::default(), now).unwrap();
    let read = began.elapsed();
    let began = priory_runtime::clock::stopwatch();
    for _ in 0..20 {
        kept(&db, now).unwrap();
    }
    let pages = began.elapsed();

    eprintln!("the risk history: {read:?} to read once, {pages:?} for 20 pages");
    drop(db);
    for suffix in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
    }
    assert_eq!(once.json()["targets"][0]["reached"], 7600);
}
