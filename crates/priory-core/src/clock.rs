//! SQL's side of `priory_runtime::clock`: every `'now'` of a connection reads its thread's time.
//!
//! The default VFS is replaced by a copy whose time functions read the thread's time, and fall
//! back to the real ones on any thread that set none. It is installed the first time a thread sets
//! a time through [`set`], so a process that never sets one keeps SQLite's own VFS.

use rusqlite::ffi;
use std::ffi::c_int;
use std::sync::Once;

/// The VFS this one copies, whose own clock answers every thread with no time set.
static mut REAL: *mut ffi::sqlite3_vfs = std::ptr::null_mut();
static INSTALLED: Once = Once::new();

/// Milliseconds from the Julian day 0 to the Unix epoch, as `xCurrentTimeInt64` counts them.
const JULIAN_EPOCH_MS: i64 = 210_866_760_000_000;

/// Makes the thread clock the default VFS's, once in the process. A connection opened before it
/// keeps the real clock.
pub fn install() {
    INSTALLED.call_once(|| unsafe {
        let real = ffi::sqlite3_vfs_find(std::ptr::null());
        assert!(!real.is_null(), "SQLite has a default VFS");
        assert!(
            (*real).iVersion >= 2,
            "the default VFS has xCurrentTimeInt64"
        );
        REAL = real;
        let mut copy = std::ptr::read(real);
        copy.zName = c"priory-test-clock".as_ptr();
        copy.pNext = std::ptr::null_mut();
        copy.xCurrentTime = Some(current_time);
        copy.xCurrentTimeInt64 = Some(current_time_int64);
        let copy = Box::leak(Box::new(copy));
        let registered = ffi::sqlite3_vfs_register(copy, 1);
        assert_eq!(registered, ffi::SQLITE_OK, "the test clock registers");
    });
}

/// Sets this thread's time for Rust and SQL, or gives it back the real one with None.
pub fn set(now: Option<jiff::Timestamp>) {
    if now.is_some() {
        install();
    }
    priory_runtime::clock::set(now);
}

unsafe extern "C" fn current_time_int64(
    _vfs: *mut ffi::sqlite3_vfs,
    out: *mut ffi::sqlite3_int64,
) -> c_int {
    match priory_runtime::clock::get() {
        Some(now) => {
            unsafe { *out = now.as_millisecond() + JULIAN_EPOCH_MS };
            ffi::SQLITE_OK
        }
        None => unsafe {
            let real = REAL;
            (*real).xCurrentTimeInt64.expect("checked at install")(real, out)
        },
    }
}

unsafe extern "C" fn current_time(vfs: *mut ffi::sqlite3_vfs, out: *mut f64) -> c_int {
    let mut ms: ffi::sqlite3_int64 = 0;
    let status = unsafe { current_time_int64(vfs, &raw mut ms) };
    unsafe { *out = ms as f64 / 86_400_000.0 };
    status
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::Connection;

    fn sql_now(db: &Connection) -> String {
        db.query_row("SELECT strftime('%Y-%m-%dT%H:%M:%SZ', 'now')", [], |row| {
            row.get(0)
        })
        .expect("SQL reads the time")
    }

    #[test]
    fn two_threads_read_their_own_times_in_rust_and_sql() {
        let at = |text: &'static str| {
            priory_runtime::clock::spawn(move || {
                set(Some(text.parse().expect("a time")));
                let db = Connection::open_in_memory().expect("a connection");
                let read = (priory_runtime::clock::wall().to_string(), sql_now(&db));
                set(None);
                read
            })
        };
        let first = at("2026-01-01T00:00:00Z");
        let second = at("2031-07-08T09:10:11Z");
        let (rust, sql) = first.join().expect("the first thread");
        assert_eq!(
            (rust.as_str(), sql.as_str()),
            ("2026-01-01T00:00:00Z", "2026-01-01T00:00:00Z")
        );
        let (rust, sql) = second.join().expect("the second thread");
        assert_eq!(
            (rust.as_str(), sql.as_str()),
            ("2031-07-08T09:10:11Z", "2031-07-08T09:10:11Z")
        );
    }
}
