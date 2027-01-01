//! The one clock the daemon reads, which a test sets per thread.
//!
//! A thread that set no time reads the real one: one thread-local read and one `OnceLock` load,
//! with no lock. SQL's `'now'` reads the same thread time through `priory_core::clock`.
//!
//! Which read to use:
//! - [`now`] for a time a test may pin with `PRIORY_NOW`, as `priory_intake::intake::now` gives.
//! - [`wall`], [`system`] and [`zoned`] for the wall clock, which `PRIORY_NOW` never moves.
//! - [`instant`] for an `Instant` that judges whether work is due, such as a timer or a backoff.
//!   Measure from it with [`since`], never with `Instant::elapsed`, which reads the real clock.
//! - [`stopwatch`] for an `Instant` that times a real wait on a process, a socket, a lock or a
//!   sleep, or a duration a metric reports. A thread time never moves it.
//!
//! A thread started with [`spawn`] or [`carried`] reads the time of the thread that started it.

use jiff::Timestamp;
use std::cell::Cell;
use std::sync::OnceLock;
use std::time::{Duration, Instant, SystemTime};

thread_local! {
    /// This thread's time, when a test set one.
    static SET: Cell<Option<Timestamp>> = const { Cell::new(None) };
}

/// The real `Instant` and wall time at the first time any thread set, from which a thread's time
/// becomes an `Instant`.
static ANCHOR: OnceLock<(Instant, Timestamp)> = OnceLock::new();

/// `PRIORY_NOW`, read once: nothing in the process sets it after it starts.
static PINNED: OnceLock<Option<Result<Timestamp, String>>> = OnceLock::new();

/// Sets this thread's time, or gives it back the real one with None.
pub fn set(now: Option<Timestamp>) {
    if let Some(now) = now {
        #[expect(clippy::disallowed_methods, reason = "the anchor is the real clock")]
        ANCHOR.get_or_init(|| (Instant::now(), now));
    }
    SET.set(now);
}

/// This thread's time, when a test set one.
pub fn get() -> Option<Timestamp> {
    SET.get()
}

/// The time: this thread's, else `PRIORY_NOW` when set, so a test can stand at any time, else the
/// real one.
pub fn now() -> Result<Timestamp, String> {
    if let Some(now) = SET.get() {
        return Ok(now);
    }
    let pinned = PINNED.get_or_init(|| {
        let now = std::env::var("PRIORY_NOW").ok()?;
        Some(
            now.parse()
                .map_err(|error| format!("PRIORY_NOW `{now}`: {error}")),
        )
    });
    match pinned {
        Some(pinned) => pinned.clone(),
        None => Ok(real()),
    }
}

/// The wall clock: this thread's time, else the real one.
pub fn wall() -> Timestamp {
    SET.get().unwrap_or_else(real)
}

/// The wall clock as a `SystemTime`.
pub fn system() -> SystemTime {
    match SET.get() {
        Some(now) => SystemTime::from(now),
        #[expect(clippy::disallowed_methods, reason = "the clock's own real read")]
        None => SystemTime::now(),
    }
}

/// The wall clock in the system's time zone.
pub fn zoned() -> jiff::Zoned {
    match SET.get() {
        Some(now) => now.to_zoned(jiff::tz::TimeZone::system()),
        #[expect(clippy::disallowed_methods, reason = "the clock's own real read")]
        None => jiff::Zoned::now(),
    }
}

/// An `Instant` that judges whether work is due: this thread's time, else the real one.
pub fn instant() -> Instant {
    let (Some(now), Some(&(at, then))) = (SET.get(), ANCHOR.get()) else {
        return stopwatch();
    };
    let ahead = now.duration_since(then);
    match Duration::try_from(ahead) {
        Ok(ahead) => at + ahead,
        Err(_) => at
            .checked_sub(Duration::try_from(-ahead).unwrap_or_default())
            .unwrap_or(at),
    }
}

/// How long ago `earlier`, an [`instant`], was.
pub fn since(earlier: Instant) -> Duration {
    instant().saturating_duration_since(earlier)
}

/// The real `Instant`, for a real wait, which no thread time moves.
pub fn stopwatch() -> Instant {
    #[expect(clippy::disallowed_methods, reason = "the clock's own real read")]
    Instant::now()
}

fn real() -> Timestamp {
    #[expect(clippy::disallowed_methods, reason = "the clock's own real read")]
    Timestamp::now()
}

/// `run`, set to run at this thread's time on the thread that calls it.
pub fn carried<T>(run: impl FnOnce() -> T) -> impl FnOnce() -> T {
    let now = SET.get();
    move || {
        SET.set(now);
        run()
    }
}

/// Starts a thread that reads this thread's time.
pub fn spawn<T: Send + 'static>(
    run: impl FnOnce() -> T + Send + 'static,
) -> std::thread::JoinHandle<T> {
    #[expect(clippy::disallowed_methods, reason = "the clock's own thread start")]
    std::thread::spawn(carried(run))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> Timestamp {
        text.parse().expect("a time")
    }

    #[test]
    fn two_threads_stand_at_two_times() {
        let first = spawn(|| {
            set(Some(at("2026-01-01T00:00:00Z")));
            (wall(), now())
        });
        let second = spawn(|| {
            set(Some(at("2030-06-01T12:00:00Z")));
            (wall(), now())
        });
        let first = first.join().expect("the first thread");
        let second = second.join().expect("the second thread");
        assert_eq!(first.0, at("2026-01-01T00:00:00Z"));
        assert_eq!(first.1, Ok(at("2026-01-01T00:00:00Z")));
        assert_eq!(second.0, at("2030-06-01T12:00:00Z"));
        assert_eq!(second.1, Ok(at("2030-06-01T12:00:00Z")));
    }

    #[test]
    fn a_thread_started_with_spawn_reads_its_parents_time() {
        let parent = spawn(|| {
            set(Some(at("2027-03-04T05:06:07Z")));
            let child = spawn(|| (wall(), get())).join().expect("the child");
            set(None);
            child
        });
        let (wall, got) = parent.join().expect("the parent");
        assert_eq!(wall, at("2027-03-04T05:06:07Z"));
        assert_eq!(got, Some(at("2027-03-04T05:06:07Z")));
    }

    #[test]
    fn an_instant_moves_with_the_threads_time_and_a_stopwatch_does_not() {
        spawn(|| {
            set(Some(at("2027-03-04T05:06:07Z")));
            let due = instant();
            let timed = stopwatch();
            set(Some(at("2027-03-04T05:07:07Z")));
            assert_eq!(since(due), Duration::from_secs(60));
            assert!(stopwatch().duration_since(timed) < Duration::from_secs(60));
        })
        .join()
        .expect("the thread");
    }

    #[test]
    fn a_thread_with_no_time_reads_the_real_one() {
        spawn(|| {
            let before = real();
            let read = wall();
            let after = real();
            assert!(before <= read && read <= after);
            let system = Timestamp::try_from(system()).expect("a system time");
            assert!(before <= system && system <= real());
            assert!(get().is_none());
        })
        .join()
        .expect("the thread");
    }
}
