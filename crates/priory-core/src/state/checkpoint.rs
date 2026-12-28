//! Times the WAL checkpoint that follows the daemon's commits, and counts the pages they wrote.
//! SQLite runs that checkpoint after the commit's profile event, so the COMMIT time leaves it out.

use rusqlite::Connection;
use rusqlite::hooks::Wal;
use std::os::raw::c_int;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

/// The WAL's frames after the loop connection's last commit, which another process's commits add to.
static FRAMES: AtomicU64 = AtomicU64::new(0);

/// The frames past which a commit checkpoints: SQLite's own `wal_autocheckpoint`.
const DUE: c_int = 1_000;

/// Replaces `db`'s automatic checkpoint, which shares this hook, with the same checkpoint, timed
/// for the tick in progress.
pub(crate) fn timed(db: &Connection) {
    db.wal_hook(Some(committed));
}

fn committed(wal: &Wal, frames: c_int) -> rusqlite::Result<()> {
    let now = u64::try_from(frames).unwrap_or_default();
    let before = FRAMES.swap(now, Ordering::Relaxed);
    // A WAL that started again holds only this commit's frames.
    priory_runtime::ticks::committed(now.checked_sub(before).unwrap_or(now));
    if frames >= DUE {
        let started = Instant::now();
        // As SQLite's own hook does, a checkpoint that meets a lock leaves the rest for the next commit.
        let _ = wal.checkpoint();
        priory_runtime::ticks::checkpointed(started.elapsed());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::open::connect;
    use super::*;
    use std::fs;
    use std::time::Duration;

    #[test]
    fn the_loops_commits_keep_sqlites_checkpoint_timed_and_a_crash_keeps_every_row() {
        let folder = std::env::temp_dir().join(format!("priory-checkpoint-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(folder.join("crash")).unwrap();
        let path = folder.join("priory.db");
        let db = connect(&path).unwrap();
        // The test is about the checkpoint, not the sync: on a disk, 1,500 syncs take seconds.
        db.pragma_update(None, "synchronous", "OFF").unwrap();
        db.execute("CREATE TABLE rows (n INTEGER PRIMARY KEY)", [])
            .unwrap();
        timed(&db);

        priory_runtime::ticks::begin();
        for n in 1..=1_500 {
            db.execute("INSERT INTO rows (n) VALUES (?1)", [n]).unwrap();
        }
        let said = priory_runtime::ticks::end(Duration::ZERO).unwrap();

        assert!(
            said.contains(" checkpoint"),
            "a checkpoint ran untimed: {said}"
        );
        let frames = FRAMES.load(Ordering::Relaxed);
        assert!(frames < 1_000, "the WAL kept growing: {frames} frames");
        for file in ["priory.db", "priory.db-wal"] {
            fs::copy(folder.join(file), folder.join("crash").join(file)).unwrap();
        }
        let crashed = connect(&folder.join("crash/priory.db")).unwrap();
        let kept: Vec<i64> = crashed
            .prepare("SELECT n FROM rows ORDER BY rowid")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert!(
            kept.into_iter().eq(1..=1_500),
            "a crash lost or moved a row"
        );

        drop((db, crashed));
        fs::remove_dir_all(&folder).unwrap();
    }
}
