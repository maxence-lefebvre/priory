use super::*;
use priory_runtime::ticks::Wait;
use rusqlite::trace::{TraceEvent, TraceEventCodes};

pub(super) const NOW: &str = "strftime('%Y-%m-%dT%H:%M:%SZ', 'now')";

/// To the millisecond, so a wait's catch-up never takes an event of the prompt's second as later.
pub(crate) const CONFIRMED: &str = "strftime('%Y-%m-%dT%H:%M:%fZ', 'now')";

/// Runs `work` in a Deferred transaction, so a pass with nothing to write takes no write lock. When
/// another writer went first, so its first write cannot take the lock, it runs `work` again in an
/// Immediate one, which waits for the lock. `work` acts only on the state file.
pub(crate) fn read_first<T>(
    db: &Connection,
    mut work: impl FnMut(&Transaction) -> rusqlite::Result<T>,
) -> rusqlite::Result<T> {
    {
        let tx = Transaction::new_unchecked(db, TransactionBehavior::Deferred)?;
        match work(&tx).and_then(|done| tx.commit().map(|()| done)) {
            Err(error) if error.sqlite_error_code() == Some(rusqlite::ErrorCode::DatabaseBusy) => {}
            done => return done,
        }
    }
    let tx = Transaction::new_unchecked(db, TransactionBehavior::Immediate)?;
    let done = work(&tx)?;
    tx.commit()?;
    Ok(done)
}

/// Runs `DELETE FROM {from}` only when it matches a row, so a pass with nothing to delete takes
/// no write lock. `from` is a table and its `WHERE` clause. Returns the rows deleted.
pub(crate) fn delete_any(
    db: &Connection,
    from: &str,
    params: &[&dyn rusqlite::ToSql],
) -> rusqlite::Result<usize> {
    let any: bool = db.query_row(
        &format!("SELECT EXISTS (SELECT 1 FROM {from})"),
        params,
        |row| row.get(0),
    )?;
    match any {
        true => db.execute(&format!("DELETE FROM {from}"), params),
        false => Ok(0),
    }
}

/// Runs `UPDATE {table} SET {set} WHERE {filter}` only when `filter` matches a row, so a pass with
/// nothing to change takes no write lock. `params` must all appear in `filter`. Returns the rows
/// changed.
pub(crate) fn update_any(
    db: &Connection,
    table: &str,
    set: &str,
    filter: &str,
    params: &[&dyn rusqlite::ToSql],
) -> rusqlite::Result<usize> {
    let any: bool = db.query_row(
        &format!("SELECT EXISTS (SELECT 1 FROM {table} WHERE {filter})"),
        params,
        |row| row.get(0),
    )?;
    match any {
        true => db.execute(&format!("UPDATE {table} SET {set} WHERE {filter}"), params),
        false => Ok(0),
    }
}

/// Sets the reason of `task` when it differs, reading first, so a pass that sets the reason a task
/// has already takes no write lock. Returns the rows changed.
pub(crate) fn set_reason(db: &Connection, task: i64, reason: &str) -> rusqlite::Result<usize> {
    let differs: bool = db
        .query_row(
            "SELECT reason IS NOT ?2 FROM tasks WHERE id = ?1",
            params![task, reason],
            |row| row.get(0),
        )
        .optional()?
        .unwrap_or(false);
    match differs {
        true => db.execute(
            "UPDATE tasks SET reason = ?2 WHERE id = ?1 AND reason IS NOT ?2",
            params![task, reason],
        ),
        false => Ok(0),
    }
}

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
        update_any(
            db,
            "revision",
            "value = value + 1",
            "EXISTS (SELECT 1 FROM tasks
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
                    priory_runtime::clock::stopwatch() + MIGRATES_WITHIN
                });
                if priory_runtime::clock::stopwatch() >= by {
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
pub(crate) fn migrate_at(path: &std::path::Path) -> Result<Connection, String> {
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

/// How long a statement waits for another connection's lock before it fails.
const BUSY: Duration = Duration::from_secs(5);

/// Gives `db` SQLite's own busy timeout of `BUSY`, and has the loop's tick count its waits for a
/// lock and its time in COMMIT.
fn timed(db: &Connection) -> rusqlite::Result<()> {
    db.busy_handler(Some(busy))?;
    db.trace_v2(TraceEventCodes::SQLITE_TRACE_PROFILE, Some(profiled));
    Ok(())
}

/// The sleeps of SQLite's `sqliteDefaultBusyCallback` until `BUSY` has passed.
fn busy(count: i32) -> bool {
    const DELAYS: [u64; 12] = [1, 2, 5, 10, 15, 20, 25, 25, 25, 50, 50, 100];
    let count = usize::try_from(count).unwrap_or_default();
    let slept: u64 =
        DELAYS.iter().take(count).sum::<u64>() + 100 * count.saturating_sub(DELAYS.len()) as u64;
    let left = (BUSY.as_millis() as u64).saturating_sub(slept);
    if left == 0 {
        return false;
    }
    let delay = Duration::from_millis(DELAYS.get(count).copied().unwrap_or(100).min(left));
    std::thread::sleep(delay);
    priory_runtime::ticks::waited(Wait::Lock, delay);
    true
}

/// Whether each statement of 2 ms or more goes to stderr, for a benchmark.
#[cfg(test)]
pub(crate) static SLOW: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn profiled(event: TraceEvent<'_>) {
    let TraceEvent::Profile(statement, took) = event else {
        return;
    };
    priory_runtime::ticks::profiled_statement();
    let sql = statement.sql();
    #[cfg(test)]
    if SLOW.load(std::sync::atomic::Ordering::Relaxed) && took >= Duration::from_millis(2) {
        let short: String = sql.split_whitespace().collect::<Vec<_>>().join(" ");
        let short: String = short.chars().take(400).collect();
        eprintln!(
            "slow {took:.1?} in {:?}: {short}",
            priory_runtime::ticks::phase_now()
        );
    }
    if sql.starts_with("COMMIT") {
        priory_runtime::ticks::waited(Wait::Commit, took);
    }
    if took >= SLOW_STATEMENT {
        priory_runtime::ticks::statement(short_name(&sql), took);
    }
    if cfg!(debug_assertions)
        && probing()
        && writes(&sql)
        && let Some(phase) = priory_runtime::ticks::phase_now()
    {
        let head: String = sql.split_whitespace().collect::<Vec<_>>().join(" ");
        let head: String = head.chars().take(160).collect();
        // The first function of the crate's own that ran it, past this hook and rusqlite.
        let trace = std::backtrace::Backtrace::force_capture().to_string();
        let caller = trace
            .lines()
            .filter_map(|line| line.trim().split_once(": ").map(|(_, name)| name))
            .find(|name| name.starts_with("priory_core::") && !name.contains("state::open::"))
            .unwrap_or("?");
        eprintln!("priory probe: a write in {phase} from {caller}: {head}");
    }
}

/// A statement that takes this long is a part of its tick's line.
const SLOW_STATEMENT: Duration = Duration::from_millis(100);

/// A statement's verb and first table, such as `SELECT inbox`, which holds none of its values.
fn short_name(sql: &str) -> String {
    let mut words = Vec::new();
    let mut chars = sql.chars().peekable();
    while let Some(char) = chars.next() {
        if matches!(char, '\'' | '"' | '`') {
            chars.by_ref().find(|next| *next == char);
        } else if char.is_ascii_alphanumeric() || char == '_' {
            let mut word = String::from(char);
            while let Some(next) =
                chars.next_if(|next| next.is_ascii_alphanumeric() || *next == '_')
            {
                word.push(next);
            }
            words.push(word);
        }
    }
    let upper = |word: &String| word.to_ascii_uppercase();
    let verbs = ["INSERT", "UPDATE", "DELETE", "REPLACE"];
    let verb = match words.first().map(upper) {
        Some(first) if first == "WITH" => (words.iter().map(upper))
            .find(|word| verbs.contains(&word.as_str()))
            .unwrap_or_else(|| "SELECT".to_owned()),
        Some(first) => first,
        None => return "?".to_owned(),
    };
    // A common table expression's own reads come before the write it serves.
    let from = (words.iter())
        .position(|word| verbs.contains(&upper(word).as_str()))
        .unwrap_or_default();
    let table = words[from..].windows(2).find_map(|pair| {
        let before = upper(&pair[0]);
        let named = ["FROM", "INTO", "UPDATE", "JOIN", "PRAGMA"].contains(&before.as_str());
        let table = &pair[1];
        let identifier = table.len() <= 40
            && table.starts_with(|first: char| first.is_ascii_alphabetic() || first == '_')
            && !["SELECT", "WITH", "VALUES"].contains(&upper(table).as_str());
        (named && identifier).then_some(table)
    });
    match table {
        Some(table) => format!("{verb} {table}"),
        None => verb,
    }
}

/// Whether a debug build names each statement of the loop that takes the write lock, for the test
/// that checks an idle pass takes none.
fn probing() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("PRIORY_PROBE_WRITES").is_some())
}

/// Whether `sql` takes the write lock when it runs, even when it changes no row.
fn writes(sql: &str) -> bool {
    let words: Vec<String> = sql
        .split_whitespace()
        .take(2)
        .map(str::to_ascii_uppercase)
        .collect();
    match words.first().map(String::as_str) {
        Some("INSERT" | "UPDATE" | "DELETE" | "REPLACE") => true,
        Some("BEGIN") => matches!(
            words.get(1).map(String::as_str),
            Some("IMMEDIATE" | "EXCLUSIVE")
        ),
        // A common table expression ahead of a write.
        Some("WITH") => sql.split_whitespace().any(|word| {
            ["INSERT", "UPDATE", "DELETE", "REPLACE"].contains(&word.to_ascii_uppercase().as_str())
        }),
        _ => false,
    }
}

/// Opens the file `path` in WAL mode, with foreign keys off and immediate transactions, whatever
/// its schema.
pub(super) fn connect(path: &std::path::Path) -> Result<Connection, String> {
    let at = |error: rusqlite::Error| format!("{}: {error}", path.display());
    let mut db = Connection::open(path).map_err(at)?;
    timed(&db).map_err(at)?;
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

/// A state in memory with every migration applied, for unit tests: a copy of the template.
#[cfg(test)]
pub(crate) fn memory() -> Connection {
    let mut db = Connection::open_in_memory().expect("an in-memory state opens");
    let copied = db.restore(
        rusqlite::MAIN_DB,
        template(),
        None::<fn(rusqlite::backup::Progress)>,
    );
    // A run of another build may have removed a template it judged a day old.
    if copied.is_err() {
        return in_memory().expect("an in-memory state opens and migrates");
    }
    db.set_transaction_behavior(TransactionBehavior::Immediate);
    db
}

/// A new state file with every migration applied, which the first test process of this schema
/// makes and every later one copies, so a test pays only for its own work.
#[cfg(test)]
pub(crate) fn template() -> &'static std::path::Path {
    static TEMPLATE: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();
    TEMPLATE.get_or_init(|| {
        use std::hash::{Hash, Hasher};
        let mut schema = std::hash::DefaultHasher::new();
        (VERSION, MIGRATIONS).hash(&mut schema);
        let name = format!("{TEMPLATE_PREFIX}{:016x}.db", schema.finish());
        template_in(&std::env::temp_dir(), &name)
    })
}

#[cfg(test)]
const TEMPLATE_PREFIX: &str = "priory-state-template-";

/// The template `name` in `dir`: the one there, touched, or a new one. Making one removes another
/// schema's template that no run touched for a day, a build long gone.
#[cfg(test)]
fn template_in(dir: &std::path::Path, name: &str) -> std::path::PathBuf {
    // A file's age is the real one, whatever time this thread's test stands at.
    #[expect(clippy::disallowed_methods, reason = "file times are real")]
    let now = std::time::SystemTime::now();
    let path = dir.join(name);
    if Connection::open_with_flags(&path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        .and_then(|db| db.pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0)))
        .is_ok_and(|version| version != 0)
    {
        let _ = std::fs::File::options()
            .append(true)
            .open(&path)
            .and_then(|file| file.set_modified(now));
        return path;
    }
    let made = path.with_extension(format!("{}.new", std::process::id()));
    let _ = std::fs::remove_file(&made);
    let mut db = Connection::open(&made).expect("the template opens");
    apply(&mut db, true).expect("the template migrates");
    drop(db);
    std::fs::rename(&made, &path).expect("the template takes its name");
    let day = Duration::from_secs(86_400);
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let old = entry
            .metadata()
            .and_then(|file| file.modified())
            .is_ok_and(|at| now.duration_since(at).unwrap_or_default() > day);
        if old
            && entry
                .file_name()
                .to_string_lossy()
                .starts_with(TEMPLATE_PREFIX)
        {
            let _ = std::fs::remove_file(entry.path());
        }
    }
    path
}

#[cfg(test)]
#[test]
fn a_test_that_stands_years_ahead_keeps_another_schemas_fresh_template() {
    let dir = std::env::temp_dir().join(format!("priory-templates-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a folder");
    let fresh = dir.join(format!("{TEMPLATE_PREFIX}fresh.db"));
    let gone = dir.join(format!("{TEMPLATE_PREFIX}gone.db"));
    std::fs::write(&fresh, "").expect("a fresh template");
    let two_days = Duration::from_secs(2 * 86_400);
    std::fs::File::create(&gone)
        .and_then(|file| file.set_modified(std::time::UNIX_EPOCH + two_days))
        .expect("an old template");
    let ahead = priory_runtime::clock::spawn({
        let dir = dir.clone();
        move || {
            let years = jiff::SignedDuration::from_hours(5 * 365 * 24);
            crate::clock::set(Some(priory_runtime::clock::wall() + years));
            template_in(&dir, &format!("{TEMPLATE_PREFIX}mine.db"))
        }
    });
    let mine = ahead.join().expect("the thread ahead");
    assert!(mine.exists() && fresh.exists(), "a fresh template stays");
    assert!(!gone.exists(), "a template no run touched for a day goes");
    std::fs::remove_dir_all(&dir).expect("the folder goes");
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
#[test]
fn a_slow_statement_is_named_by_its_verb_and_first_table_and_none_of_its_values() {
    for (sql, name) in [
        (
            "SELECT body FROM inbox WHERE text = 'FROM secret' AND n = 7",
            "SELECT inbox",
        ),
        (
            "UPDATE tasks SET state = 'done' WHERE id = ?1",
            "UPDATE tasks",
        ),
        ("insert into outbox (body) values ('x')", "INSERT outbox"),
        ("SELECT n FROM (SELECT 42 AS n FROM runs)", "SELECT runs"),
        (
            "WITH last AS (SELECT 1 FROM waits) DELETE FROM asks WHERE id IN last",
            "DELETE asks",
        ),
        ("COMMIT", "COMMIT"),
        ("PRAGMA wal_checkpoint(PASSIVE)", "PRAGMA wal_checkpoint"),
        ("'only a value'", "?"),
    ] {
        assert_eq!(short_name(sql), name, "{sql}");
    }
}

#[cfg(test)]
thread_local! {
    static COUNTED: std::cell::Cell<(rusqlite::StatementStatus, i64)> =
        const { std::cell::Cell::new((rusqlite::StatementStatus::FullscanStep, 0)) };
}

/// What `run` returns, and the rows SQLite stepped through in full scans while it ran on `db`,
/// for unit tests.
#[cfg(test)]
pub(crate) fn full_scans<T>(
    db: &mut Connection,
    run: impl FnOnce(&mut Connection) -> T,
) -> (T, i64) {
    counted(db, rusqlite::StatementStatus::FullscanStep, run)
}

/// What `run` returns, and the virtual machine steps SQLite took while it ran on `db`, for unit
/// tests: a read of more rows takes more steps, whichever index it reads them through.
#[cfg(test)]
pub(crate) fn vm_steps<T>(db: &mut Connection, run: impl FnOnce(&mut Connection) -> T) -> (T, i64) {
    counted(db, rusqlite::StatementStatus::VmStep, run)
}

#[cfg(test)]
fn counted<T>(
    db: &mut Connection,
    status: rusqlite::StatementStatus,
    run: impl FnOnce(&mut Connection) -> T,
) -> (T, i64) {
    use rusqlite::trace::{TraceEvent, TraceEventCodes};
    fn count(event: TraceEvent<'_>) {
        if let TraceEvent::Profile(statement, _) = event {
            let (status, counted) = COUNTED.get();
            COUNTED.set((status, counted + i64::from(statement.get_status(status))));
        }
    }
    COUNTED.set((status, 0));
    db.trace_v2(TraceEventCodes::SQLITE_TRACE_PROFILE, Some(count));
    let found = run(db);
    db.trace_v2(TraceEventCodes::empty(), None);
    (found, COUNTED.get().1)
}

/// Applies the migrations the file lacks in one transaction, which a broken reference rolls back.
/// With `new`, only to a file that has no schema yet.
pub(super) fn apply(db: &mut Connection, new: bool) -> Result<(), String> {
    let at = |error: rusqlite::Error| error.to_string();
    // Immediate, so two processes opening a new file do not both create its schema. The other's
    // creation can pass the busy timeout on a loaded machine, so it gets as long as a migration.
    let until = priory_runtime::clock::stopwatch() + MIGRATES_WITHIN;
    let tx = loop {
        match db.transaction_with_behavior(TransactionBehavior::Immediate) {
            Err(error)
                if error.sqlite_error_code() == Some(rusqlite::ErrorCode::DatabaseBusy)
                    && priory_runtime::clock::stopwatch() < until => {}
            begun => break begun.map_err(at)?,
        }
    };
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
    timed(&db).map_err(at)?;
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
            priory_runtime::clock::spawn(move || {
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
    fn a_daemon_waits_for_another_process_that_creates_a_new_files_schema_past_the_busy_timeout() {
        let dir = std::env::temp_dir().join(format!("priory-new-schema-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("state.db");
        let _ = std::fs::remove_file(&path);
        let (began, begun) = mpsc::channel();
        let holder = {
            let path = path.clone();
            priory_runtime::clock::spawn(move || {
                let db = Connection::open(&path).unwrap();
                db.pragma_update(None, "journal_mode", "WAL").unwrap();
                db.execute_batch("BEGIN IMMEDIATE").unwrap();
                began.send(()).unwrap();
                std::thread::sleep(BUSY + Duration::from_secs(1));
                db.execute_batch("COMMIT").unwrap();
            })
        };
        begun.recv().unwrap();

        let migrated = migrate_at(&path).map(|db| schema(&db).unwrap().version);

        holder.join().unwrap();
        assert_eq!(migrated, Ok(VERSION));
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
