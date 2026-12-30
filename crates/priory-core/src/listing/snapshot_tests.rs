use super::*;
use std::time::Duration;

#[test]
fn a_write_waits_for_no_listing_that_reads_a_large_state() {
    let dir = std::env::temp_dir().join(format!("priory-listing-lock-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("state.db");
    let _ = std::fs::remove_file(&path);
    let db = state::open_at(&path).unwrap();
    db.execute_batch(
        "WITH RECURSIVE n (n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM n WHERE n < 30000)
         INSERT INTO inbox (seq, id, type, subject, time, data, links, outcome)
           SELECT n, 'm' || n, 'github.check_run.completed', 'owner/repo#' || (n % 30),
             '2026-11-25T00:00:00Z', json_object('head_sha', 'sha' || n), '[]', 'ignored' FROM n",
    )
    .unwrap();
    let (reading, read) = std::sync::mpsc::channel();

    let writer = priory_runtime::clock::spawn(move || {
        let other = state::open_at(&path).unwrap();
        read.recv().unwrap();
        let began = priory_runtime::clock::stopwatch();
        other.execute_batch("BEGIN IMMEDIATE; COMMIT").unwrap();
        began.elapsed()
    });
    let began = priory_runtime::clock::stopwatch();
    let listed = revised(&db, "inbox", |db| {
        reading.send(()).unwrap();
        let listed = inbox(db, 0)?;
        // However fast the machine, the write starts while this listing still reads.
        std::thread::sleep(Duration::from_millis(400));
        Ok(Some(listed))
    })
    .unwrap()
    .unwrap();
    let listing = began.elapsed();
    let waited = writer.join().unwrap();

    assert_eq!(listed["inbox"].as_array().map(Vec::len), Some(30000));
    assert!(listing >= Duration::from_millis(400), "{listing:?}");
    assert!(
        waited < Duration::from_millis(100),
        "a write waited {waited:?} for a listing of {listing:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
