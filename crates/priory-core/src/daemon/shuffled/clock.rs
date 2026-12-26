//! A clock the test moves, which every SQL `'now'` of a connection opened on its thread reads.
//!
//! The default VFS is replaced once by a copy whose time functions read this thread's clock, and
//! fall back to the real ones on any thread that never set it, so other tests see the real time.

use rusqlite::ffi;
use std::cell::Cell;
use std::ffi::c_int;
use std::sync::Once;

thread_local! {
    /// This thread's time, in Unix milliseconds, when a test set one.
    static NOW: Cell<Option<i64>> = const { Cell::new(None) };
}

/// The VFS this one copies, whose own clock answers every thread with no test clock.
static mut REAL: *mut ffi::sqlite3_vfs = std::ptr::null_mut();
static INSTALLED: Once = Once::new();

/// Milliseconds from the Julian day 0 to the Unix epoch, as `xCurrentTimeInt64` counts them.
const JULIAN_EPOCH_MS: i64 = 210_866_760_000_000;

/// Makes the test clock the default VFS's, once in the process.
pub(super) fn install() {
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

/// Sets this thread's time, or gives it back the real one with None.
pub(super) fn set(now: Option<jiff::Timestamp>) {
    NOW.set(now.map(|now| now.as_millisecond()));
}

unsafe extern "C" fn current_time_int64(
    _vfs: *mut ffi::sqlite3_vfs,
    out: *mut ffi::sqlite3_int64,
) -> c_int {
    match NOW.get() {
        Some(now) => {
            unsafe { *out = now + JULIAN_EPOCH_MS };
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
