//! Which pull requests no task holds keep their commits in the mirror. A read of a pull request's
//! diff marks its record read, at most once an hour. The prune after each fetch keeps the records,
//! and so the commits, of the `MOST` pull requests read last, each read within `KEPT_FOR`. So a
//! mirror holds the repository's history and the commits of at most `MOST` pull requests besides.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::time::{Duration, SystemTime};

/// The start of a pull request's record's file name, before its number.
pub(super) const RECORD: &str = "pull-";
/// How long after its last read a pull request's commits stay.
pub(super) const KEPT_FOR: Duration = Duration::from_secs(24 * 60 * 60);
/// The most pull requests a mirror keeps the commits of.
pub(super) const MOST: usize = 32;
/// How often a read marks a record read again.
const TOUCH_EVERY: Duration = Duration::from_secs(60 * 60);

/// Marks the record at `path` read now, unless a read marked it within `TOUCH_EVERY`.
pub(super) fn touch(path: &Path) {
    touch_at(path, priory_runtime::clock::system());
}

fn touch_at(path: &Path, now: SystemTime) {
    let Ok(file) = fs::File::options().write(true).open(path) else {
        return;
    };
    let read = file.metadata().and_then(|meta| meta.modified());
    let due = read.map_or(true, |read| {
        now.duration_since(read).unwrap_or_default() >= TOUCH_EVERY
    });
    if due && let Err(error) = file.set_modified(now) {
        eprintln!("priory: {}: {error}", path.display());
    }
}

/// The pull requests whose records in `records` the prune keeps at `now`: the `MOST` read last,
/// each read within `KEPT_FOR`.
pub(super) fn kept(records: &Path, now: SystemTime) -> BTreeSet<u64> {
    let mut read: Vec<(SystemTime, u64)> = fs::read_dir(records)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name();
            let number = name.to_str()?.strip_prefix(RECORD)?.strip_suffix(".json")?;
            let at = entry.metadata().ok()?.modified().ok()?;
            Some((at, number.parse().ok()?))
        })
        .filter(|(at, _)| now.duration_since(*at).unwrap_or_default() < KEPT_FOR)
        .collect();
    read.sort_by(|a, b| b.cmp(a));
    read.into_iter()
        .take(MOST)
        .map(|(_, number)| number)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("priory-pulls-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn record(dir: &Path, number: u64, at: SystemTime) -> PathBuf {
        let path = dir.join(format!("{RECORD}{number}.json"));
        fs::write(&path, "{}").unwrap();
        fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(at)
            .unwrap();
        path
    }

    #[test]
    fn the_prune_keeps_the_32_pull_requests_read_last_within_a_day() {
        let dir = scratch("kept");
        let now = priory_runtime::clock::system();
        // 40 read in the last 40 minutes, one read 25 h ago, and a task's record.
        for number in 1..=40 {
            record(&dir, number, now - Duration::from_secs(60 * number));
        }
        record(&dir, 99, now - Duration::from_secs(25 * 60 * 60));
        fs::write(dir.join("7.json"), "{}").unwrap();

        let kept = kept(&dir, now);

        assert_eq!(kept, (1..=32).collect::<BTreeSet<u64>>());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_read_marks_a_record_once_an_hour() {
        let dir = scratch("touch");
        let now = priory_runtime::clock::system();
        let old = now - Duration::from_secs(2 * 60 * 60);
        let path = record(&dir, 5, old);
        let modified = || fs::metadata(&path).unwrap().modified().unwrap();

        touch_at(&path, now);
        assert_eq!(modified(), now);
        touch_at(&path, now + Duration::from_secs(60));
        assert_eq!(modified(), now, "marked once within the hour");
        touch_at(&dir.join("pull-6.json"), now);
        assert!(!dir.join("pull-6.json").exists(), "a read makes no record");
        let _ = fs::remove_dir_all(&dir);
    }
}
