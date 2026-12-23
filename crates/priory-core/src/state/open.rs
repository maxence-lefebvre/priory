use super::*;

pub(super) const NOW: &str = "strftime('%Y-%m-%dT%H:%M:%SZ', 'now')";

/// To the millisecond, so a wait's catch-up never takes an event of the prompt's second as later.
pub(crate) const CONFIRMED: &str = "strftime('%Y-%m-%dT%H:%M:%fZ', 'now')";

/// Marks the state as a replay's, whose daemon never runs an irreversible step.
pub fn mark_replay(db: &Connection) -> rusqlite::Result<()> {
    db.execute(
        &format!("INSERT OR IGNORE INTO replay (id, started) VALUES (1, {NOW})"),
        [],
    )
    .map(drop)
}

/// Whether the state is a replay's.
pub(crate) fn replaying(db: &Connection) -> rusqlite::Result<bool> {
    db.query_row("SELECT EXISTS (SELECT 1 FROM replay)", [], |row| row.get(0))
}

/// Stores `base` as the commit the task started from, unless it already has one. An `.envrc` is
/// checked against it only when `vouched`: read with `trust_worktrees` on, outside the clone.
pub(crate) fn set_base(
    db: &Connection,
    task: i64,
    base: Option<&str>,
    vouched: bool,
) -> rusqlite::Result<()> {
    if let Some(base) = base {
        if vouched {
            db.execute(
                "INSERT INTO envrc_bases (task, sha)
                 SELECT id, ?2 FROM tasks WHERE id = ?1 AND base_sha IS NULL",
                rusqlite::params![task, base],
            )?;
        }
        db.execute(
            "UPDATE tasks SET base_sha = ?2 WHERE id = ?1 AND base_sha IS NULL",
            rusqlite::params![task, base],
        )?;
    }
    Ok(())
}

/// The commit that the bottom of `task`'s stack started from, or `task` itself when it stacks on
/// none, if it vouches for an `.envrc`. A stacked task's own base is another agent's branch.
pub(crate) fn root_base(db: &Connection, task: i64) -> rusqlite::Result<Option<String>> {
    db.query_row(
        "WITH RECURSIVE below (id) AS (
           SELECT ?1
           UNION SELECT tasks.base_task FROM tasks JOIN below ON tasks.id = below.id
             WHERE tasks.base_task IS NOT NULL)
         SELECT sha FROM tasks JOIN below ON tasks.id = below.id
           JOIN envrc_bases ON envrc_bases.task = tasks.id WHERE base_task IS NULL",
        [task],
        |row| row.get(0),
    )
    .optional()
    .map(Option::flatten)
}

/// Bumps the revision when a task ended over a day ago left the queue's `ended` list since the
/// last call at `since`, which no write marks. The first call only notes the time.
pub(crate) fn age_queue(db: &Connection, since: &mut Option<String>) -> rusqlite::Result<()> {
    let now: String = db.query_row(&format!("SELECT {NOW}"), [], |row| row.get(0))?;
    if let Some(since) = since {
        db.execute(
            "UPDATE revision SET value = value + 1 WHERE EXISTS (SELECT 1 FROM tasks
               WHERE state IN ('done', 'failed', 'dropped')
                 AND changed < strftime('%Y-%m-%dT%H:%M:%SZ', ?2, '-1 day')
                 AND changed >= strftime('%Y-%m-%dT%H:%M:%SZ', ?1, '-1 day'))",
            params![*since, now],
        )?;
    }
    *since = Some(now);
    Ok(())
}

pub(crate) struct Task {
    pub id: i64,
}

/// Opens the state file `PRIORY_DB`, creating its schema in a new file. A file of an older schema
/// waits for the daemon to migrate it.
pub fn open() -> Result<Connection, String> {
    priory_runtime::upgrade::barrier()?;
    open_at(&path()?)
}

/// Opens the state file `PRIORY_DB` and migrates it: for the daemon, which holds its lock.
pub fn migrate() -> Result<Connection, String> {
    priory_runtime::upgrade::barrier()?;
    migrate_at(&path()?)
}

/// Whether `PRIORY_DB` names a file that is there.
pub fn exists() -> bool {
    path().is_ok_and(|path| path.exists())
}

/// The state file `PRIORY_DB` at once, unless it is missing, held by an upgrade or of another schema.
pub fn current() -> Option<Connection> {
    (exists() && older() == Ok(false))
        .then(open)
        .and_then(Result::ok)
}

/// Whether `PRIORY_DB` is a state file that waits for a migration.
pub fn older() -> Result<bool, String> {
    priory_runtime::upgrade::barrier()?;
    let path = path()?;
    if !path.exists() {
        return Ok(false);
    }
    let found = schema(&connect(&path)?).map_err(|error| format!("{}: {error}", path.display()))?;
    Ok(found.version != 0 && found.version < VERSION)
}

/// How long a process waits for the daemon to migrate a file, as after an install.
const MIGRATES_WITHIN: Duration = Duration::from_secs(30);

/// When this process stops waiting for a migration: set by its first wait, for every open after it.
static MIGRATED_BY: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();

/// Opens the state file `path`, as `open` does.
pub fn open_at(path: &std::path::Path) -> Result<Connection, String> {
    let at = |error: rusqlite::Error| format!("{}: {error}", path.display());
    let mut db = connect(path)?;
    loop {
        let found = schema(&db).map_err(at)?;
        match found.version {
            0 => apply(&mut db, true).map_err(|error| format!("{}: {error}", path.display()))?,
            version if version < VERSION => {
                let older = format!(
                    "{}: the state is at schema {version} and this priory uses {VERSION}",
                    path.display()
                );
                let by = *MIGRATED_BY.get_or_init(|| {
                    eprintln!("priory: {older}: waiting up to 30 s for the daemon to migrate it");
                    std::time::Instant::now() + MIGRATES_WITHIN
                });
                if std::time::Instant::now() >= by {
                    return Err(format!(
                        "{older}: restart the daemon on this binary, or run `priory daemon --once` when no daemon runs"
                    ));
                }
                std::thread::sleep(Duration::from_millis(200));
            }
            _ if found.opens(VERSION) => break,
            _ => return Err(format!("{}: {}", path.display(), found.newer())),
        }
    }
    db.pragma_update(None, "foreign_keys", true).map_err(at)?;
    Ok(db)
}

/// Opens the state file `path` and migrates it.
pub(super) fn migrate_at(path: &std::path::Path) -> Result<Connection, String> {
    let at = |error: rusqlite::Error| format!("{}: {error}", path.display());
    let mut db = connect(path)?;
    let found = schema(&db).map_err(at)?;
    if !found.opens(VERSION) {
        apply(&mut db, false).map_err(|error| format!("{}: {error}", path.display()))?;
    }
    db.pragma_update(None, "foreign_keys", true).map_err(at)?;
    Ok(db)
}

/// A state file's schema, and the oldest one whose binaries may still open it; 0 for its own alone.
#[derive(Debug, Clone, Copy)]
pub(super) struct Schema {
    pub(super) version: i64,
    pub(super) floor: i64,
}

impl Schema {
    /// Whether a binary of schema `own` reads and writes this file as it is.
    fn opens(self, own: i64) -> bool {
        self.version == own || (self.version > own && self.floor > 0 && self.floor <= own)
    }

    fn newer(self) -> String {
        format!(
            "state schema {} is newer than this priory knows ({VERSION})",
            self.version
        )
    }
}

pub(super) fn schema(db: &Connection) -> rusqlite::Result<Schema> {
    // One statement, so a migration cannot commit between the two.
    db.query_row(
        "SELECT user_version, application_id FROM pragma_user_version, pragma_application_id",
        [],
        |row| {
            Ok(Schema {
                version: row.get(0)?,
                floor: row.get(1)?,
            })
        },
    )
}

/// Opens the file `path` in WAL mode, with foreign keys off and immediate transactions, whatever
/// its schema.
fn connect(path: &std::path::Path) -> Result<Connection, String> {
    let at = |error: rusqlite::Error| format!("{}: {error}", path.display());
    let mut db = Connection::open(path).map_err(at)?;
    db.busy_timeout(Duration::from_secs(5)).map_err(at)?;
    // A deferred transaction that reads, then writes, fails at once when another writer went first.
    db.set_transaction_behavior(TransactionBehavior::Immediate);
    // Setting the mode takes a lock that a crashed daemon's WAL recovery can hold past the timeout.
    let mode: String = db
        .pragma_query_value(None, "journal_mode", |row| row.get(0))
        .map_err(at)?;
    if mode != "wal" {
        db.pragma_update(None, "journal_mode", "WAL").map_err(at)?;
    }
    // A table rebuild needs foreign keys off, or its rename rewrites the references to it.
    db.pragma_update(None, "foreign_keys", false).map_err(at)?;
    Ok(db)
}

/// A state in memory with every migration applied, as a replay of the log folds into.
pub(crate) fn in_memory() -> Result<Connection, String> {
    let mut db = Connection::open_in_memory().map_err(|error| error.to_string())?;
    db.set_transaction_behavior(TransactionBehavior::Immediate);
    apply(&mut db, false)?;
    Ok(db)
}

/// A state in memory with every migration applied, for unit tests.
#[cfg(test)]
pub(crate) fn memory() -> Connection {
    in_memory().expect("an in-memory state opens and migrates")
}

/// The steps of SQLite's plan for `sql`, for unit tests.
#[cfg(test)]
pub(crate) fn query_plan(db: &Connection, sql: &str) -> String {
    let mut statement = db
        .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
        .expect("the query parses");
    let steps = statement
        .raw_query()
        .mapped(|row| row.get::<_, String>("detail"))
        .collect::<rusqlite::Result<Vec<_>>>()
        .expect("SQLite explains the query");
    steps.join("\n")
}

#[cfg(test)]
thread_local! {
    static FULL_SCAN_STEPS: std::cell::Cell<i64> = const { std::cell::Cell::new(0) };
}

/// What `run` returns, and the rows SQLite stepped through in full scans while it ran on `db`,
/// for unit tests.
#[cfg(test)]
pub(crate) fn full_scans<T>(
    db: &mut Connection,
    run: impl FnOnce(&mut Connection) -> T,
) -> (T, i64) {
    use rusqlite::trace::{TraceEvent, TraceEventCodes};
    fn count(event: TraceEvent<'_>) {
        if let TraceEvent::Profile(statement, _) = event {
            let steps = statement.get_status(rusqlite::StatementStatus::FullscanStep);
            FULL_SCAN_STEPS.set(FULL_SCAN_STEPS.get() + i64::from(steps));
        }
    }
    FULL_SCAN_STEPS.set(0);
    db.trace_v2(TraceEventCodes::SQLITE_TRACE_PROFILE, Some(count));
    let found = run(db);
    db.trace_v2(TraceEventCodes::empty(), None);
    (found, FULL_SCAN_STEPS.get())
}

/// Applies the migrations the file lacks in one transaction, which a broken reference rolls back.
/// With `new`, only to a file that has no schema yet.
pub(super) fn apply(db: &mut Connection, new: bool) -> Result<(), String> {
    let at = |error: rusqlite::Error| error.to_string();
    // Immediate, so two processes opening a new file do not both create its schema.
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(at)?;
    let found = schema(&tx).map_err(at)?;
    if new && found.version != 0 {
        return Ok(());
    }
    let Some(pending) = usize::try_from(found.version)
        .ok()
        .and_then(|done| MIGRATIONS.get(done..))
    else {
        return Err(found.newer());
    };
    tx.execute_batch(&pending.concat()).map_err(at)?;
    // An older daemon recorded journal messages it could not read: fold them now, in log order.
    if (1..132).contains(&found.version) {
        crate::journals::backfill(&tx).map_err(at)?;
    }
    // A file older than the journal clock, or than its bounded first value, sets it as a runner
    // reading the whole log would.
    if (1..161).contains(&found.version) {
        crate::journals::replay_clock(&tx).map_err(at)?;
    }
    let broken: i64 = tx
        .query_row("SELECT count(*) FROM pragma_foreign_key_check", [], |row| {
            row.get(0)
        })
        .map_err(at)?;
    if broken > 0 {
        return Err(format!(
            "the migration to schema {VERSION} left {broken} broken references"
        ));
    }
    let floor = floor_after(found.version, found.floor);
    tx.pragma_update(None, "application_id", floor)
        .map_err(at)?;
    tx.commit().map_err(at)
}

/// The state file `PRIORY_DB` names.
pub fn path() -> Result<std::path::PathBuf, String> {
    std::env::var_os("PRIORY_DB")
        // SQLite keeps nothing on disk for "", ":memory:" or a URI such as "file::memory:".
        .filter(|path| {
            let name = path.to_string_lossy();
            !name.is_empty() && name != ":memory:" && !name.starts_with("file:")
        })
        .map(Into::into)
        .ok_or_else(|| "PRIORY_DB is not set to a file: name the state file".to_owned())
}

/// Opens `PRIORY_DB` for reading only. It refuses a file whose schema this priory cannot read,
/// such as one no `open` has created yet.
pub fn read_only() -> Result<Connection, String> {
    priory_runtime::upgrade::barrier()?;
    let path = path()?;
    let at = |error: rusqlite::Error| format!("{}: {error}", path.display());
    let db = Connection::open_with_flags(&path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(at)?;
    db.busy_timeout(Duration::from_secs(5)).map_err(at)?;
    let found = schema(&db).map_err(at)?;
    if found.version > VERSION && !found.opens(VERSION) {
        return Err(format!(
            "{}: {}: run the newer priory",
            path.display(),
            found.newer()
        ));
    }
    if !found.opens(VERSION) {
        return Err(format!(
            "{}: state schema {}, but this priory reads {VERSION}: start or restart `priory daemon` on this binary to create or migrate it",
            path.display(),
            found.version
        ));
    }
    Ok(db)
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, mpsc};

    use super::*;

    #[test]
    fn two_threads_that_open_and_close_one_wal_file_at_once_both_finish() {
        // A small file in memory opens and closes fast enough to meet the race of SQLite 3.51.1.
        let shm = std::path::Path::new("/dev/shm");
        let base = if shm.is_dir() {
            shm.to_owned()
        } else {
            std::env::temp_dir()
        };
        let dir = base.join(format!("priory-open-close-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("wal.db");
        let _ = std::fs::remove_file(&path);
        let wal: String = Connection::open(&path)
            .unwrap()
            .pragma_update_and_check(None, "journal_mode", "WAL", |row| row.get(0))
            .unwrap();
        assert_eq!(wal, "wal");
        let opened = Arc::new(AtomicUsize::new(0));
        let (done, finished) = mpsc::channel();
        for _ in 0..2 {
            let (path, done, opened) = (path.clone(), done.clone(), opened.clone());
            std::thread::spawn(move || {
                for _ in 0..2_000 {
                    let db = Connection::open(&path).unwrap();
                    // Retrying at once, where `connect` sleeps, meets the race more often.
                    db.busy_handler(Some(|_| {
                        std::thread::yield_now();
                        true
                    }))
                    .unwrap();
                    // A read opens the WAL, so the close takes the lock that deadlocked.
                    let _: String = db
                        .pragma_query_value(None, "journal_mode", |row| row.get(0))
                        .unwrap();
                    drop(db);
                    opened.fetch_add(1, Ordering::SeqCst);
                }
                done.send(()).unwrap();
            });
        }
        let (mut ended, mut before) = (0, 0);
        while ended < 2 {
            match finished.recv_timeout(Duration::from_secs(10)) {
                Ok(()) => ended += 1,
                Err(_) => {
                    let now = opened.load(Ordering::SeqCst);
                    assert_ne!(now, before, "the threads deadlocked after {now} opens");
                    before = now;
                }
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_write_connections_transaction_holds_the_write_lock_from_its_start() {
        let dir = std::env::temp_dir().join(format!("priory-immediate-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("state.db");
        let _ = std::fs::remove_file(&path);
        let mut daemon = migrate_at(&path).unwrap();
        let cli = open_at(&path).unwrap();
        cli.busy_timeout(Duration::ZERO).unwrap();

        let tx = daemon.transaction().unwrap();
        let read: i64 = tx
            .query_row("SELECT count(*) FROM tasks", [], |row| row.get(0))
            .unwrap();
        let other = cli.execute_batch("BEGIN IMMEDIATE");
        tx.execute(
            "INSERT INTO pause (id, reason, since) VALUES (1, 'held', 'now')",
            [],
        )
        .unwrap();
        tx.commit().unwrap();

        assert_eq!(read, 0);
        let code = other.unwrap_err().sqlite_error_code();
        assert_eq!(code, Some(rusqlite::ErrorCode::DatabaseBusy));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
