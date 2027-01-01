use super::*;

/// How long the state file may stay locked across passes before the daemon ends.
pub(super) const LOCKED_FOR_LONGEST: Duration = Duration::from_secs(120);

/// `?` for a step of the daemon's pass. An error that a locked state file caused ends the pass,
/// which the next one tries again; any other error ends the daemon. Inside an inner loop, name the
/// pass's loop first, so the lock ends the pass and not only the inner loop.
macro_rules! pass {
    ($pass:lifetime, $locked:expr, $result:expr) => {
        match $result {
            Ok(value) => value,
            Err(error) => {
                let error: Error = error.into();
                if !$locked.met(&error, priory_runtime::clock::instant()) {
                    return Err(error);
                }
                $locked.end_pass();
                continue $pass;
            }
        }
    };
    ($locked:expr, $result:expr) => {
        match $result {
            Ok(value) => value,
            Err(error) => {
                let error: Error = error.into();
                if !$locked.met(&error, priory_runtime::clock::instant()) {
                    return Err(error);
                }
                $locked.end_pass();
                continue;
            }
        }
    };
}
pub(super) use pass;

/// Since when the passes keep meeting a locked state file, if they do.
pub(super) struct Locked {
    since: Option<Instant>,
    home: std::path::PathBuf,
}

impl Locked {
    pub(super) fn new(home: &Path) -> Self {
        Locked {
            since: None,
            home: home.to_path_buf(),
        }
    }

    /// Ends the tick of a pass that met the lock, and reports it when it was long.
    pub(super) fn end_pass(&self) {
        crate::watchdog::ended(&self.home);
    }

    /// Whether the pass that met `error` at `now` may end and leave the next pass to try again.
    /// Says so once for each lock.
    pub(super) fn met(&mut self, error: &Error, now: Instant) -> bool {
        if !locked(error) {
            return false;
        }
        let since = *self.since.get_or_insert_with(|| {
            eprintln!(
                "priory daemon: {error}: another process held the state file past the busy \
                 timeout; the next pass tries again"
            );
            now
        });
        now.duration_since(since) < LOCKED_FOR_LONGEST
    }

    /// Notes a pass that ended without a lock.
    pub(super) fn passed(&mut self) {
        if self.since.take().is_some() {
            eprintln!("priory daemon: the state file is free again");
        }
    }
}

/// Whether `error` says another connection held the state file.
pub(super) fn locked(error: &Error) -> bool {
    if let Some(error) = error.downcast_ref::<rusqlite::Error>() {
        return matches!(
            error.sqlite_error_code(),
            Some(rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked)
        );
    }
    // Many steps carry a rusqlite error as its text.
    error.to_string().contains("database is locked")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn busy() -> Error {
        let failure = rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_BUSY);
        Box::new(rusqlite::Error::SqliteFailure(failure, None))
    }

    #[test]
    fn a_lock_ends_the_pass_until_it_lasts_two_minutes_and_any_other_error_ends_the_daemon() {
        let mut locked = Locked::new(Path::new("/nonexistent"));
        let start = priory_runtime::clock::stopwatch();
        let at = |seconds: u64| start + Duration::from_secs(seconds);

        let retried = [0, 5, 60, 119].map(|seconds| locked.met(&busy(), at(seconds)));
        let past = locked.met(&busy(), at(120));
        locked.passed();
        let again = locked.met(&"/state.db: database is locked".into(), at(600));
        let other = locked.met(&"no such table: tasks".into(), at(601));

        assert_eq!(retried, [true; 4]);
        assert!(!past, "a lock that lasts two minutes ends the daemon");
        assert!(again, "a pass without the lock starts the count again");
        assert!(!other);
    }
}
