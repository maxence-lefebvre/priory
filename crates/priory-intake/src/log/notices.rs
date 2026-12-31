//! Notices that the log got a message, so a daemon reads it at once rather than at its next pass.
//! A notice can be lost: the daemon's regular pass still reads the log.

use std::path::PathBuf;
use std::time::Duration;

use rusqlite::{Connection, OpenFlags};

/// How often a herdr-bus file is checked for a commit by another connection.
const POLL: Duration = Duration::from_millis(100);

/// Calls `wake` on a thread of its own each time another connection adds a message to the
/// herdr-bus file at `path`. Each check reads a counter in memory the file shares, and reads the
/// newest seq only once that counter moved, so an acknowledgement wakes no one.
pub(super) fn watch_file(path: PathBuf, wake: impl Fn() + Send + 'static) {
    std::thread::spawn(move || {
        let (mut connection, mut version, mut newest) = (None, None, None);
        loop {
            std::thread::sleep(POLL);
            if connection.is_none() {
                connection =
                    Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY).ok();
            }
            let Some(open) = &connection else {
                continue;
            };
            let read = open
                .prepare_cached("PRAGMA data_version")
                .and_then(|mut statement| statement.query_row([], |row| row.get::<_, i64>(0)));
            let Ok(read) = read else {
                connection = None;
                continue;
            };
            if version.replace(read) == Some(read) {
                continue;
            }
            let Ok(seq) = open.query_row("SELECT coalesce(max(seq), 0) FROM messages", [], |row| {
                row.get::<_, i64>(0)
            }) else {
                continue;
            };
            if newest.is_some_and(|newest| seq > newest) {
                wake();
            }
            newest = Some(seq);
        }
    });
}

#[cfg(feature = "postgres")]
pub use listening::listen;

#[cfg(feature = "postgres")]
mod listening {
    use super::super::postgres::{CHANNEL, config, connected, described};
    use postgres::Client;
    use postgres::fallible_iterator::FallibleIterator;
    use std::time::Duration;

    /// The first wait after the listener loses its connection, doubled after each failed try up to
    /// `LONGEST`.
    const FIRST: Duration = Duration::from_secs(2);
    const LONGEST: Duration = Duration::from_secs(60);
    /// How long a quiet listener waits before it checks its connection with a statement.
    const PING: Duration = Duration::from_secs(60);
    /// How long the listener waits to try again after its own notice did not come back.
    const SILENT: Duration = Duration::from_secs(3600);

    /// How a listening connection ended.
    enum Ended {
        /// Its own notice never came back, as behind a pooler that drops notices.
        Silent,
        /// The link or the server failed.
        Lost(String),
    }

    /// Calls `wake` on a thread of its own on each notice that the log at `url` got a message,
    /// and once after each connect, for what a lost link missed. It says once when the notices
    /// stop and once when they are back.
    pub fn listen(
        url: &str,
        timeout: Duration,
        wake: impl Fn() + Send + 'static,
    ) -> super::super::Result<()> {
        let config = config(url, timeout)?;
        std::thread::spawn(move || {
            let (mut wait, mut off) = (Duration::ZERO, false);
            loop {
                let mut heard = false;
                let ended = match connected(&config, true) {
                    Ok(mut client) => session(&mut client, timeout, &wake, &mut heard),
                    Err(error) => Ended::Lost(
                        error
                            .downcast_ref::<postgres::Error>()
                            .map_or_else(|| error.to_string(), described),
                    ),
                };
                if heard && off {
                    eprintln!("priory daemon: the log's notices are back");
                    off = false;
                }
                let (why, pause) = match ended {
                    Ended::Silent => ("its own notice did not come back".to_owned(), SILENT),
                    Ended::Lost(error) => {
                        wait = match heard {
                            true => FIRST,
                            false => (wait * 2).clamp(FIRST, LONGEST),
                        };
                        (error, wait)
                    }
                };
                if !off {
                    eprintln!(
                        "priory daemon: the log's notices are off: {why}; it reads the log every \
                         second until they are back"
                    );
                    off = true;
                }
                std::thread::sleep(pause);
            }
        });
        Ok(())
    }

    /// Listens on `client` until its connection ends. `heard` turns true once its own notice
    /// came back.
    fn session(
        client: &mut Client,
        timeout: Duration,
        wake: &impl Fn(),
        heard: &mut bool,
    ) -> Ended {
        let lost = |error: postgres::Error| Ended::Lost(described(&error));
        // Apart, so the listen is in place before its own notice commits.
        for statement in [format!("LISTEN {CHANNEL}"), format!("NOTIFY {CHANNEL}")] {
            if let Err(error) = client.batch_execute(&statement) {
                return lost(error);
            }
        }
        let probe = client.notifications().timeout_iter(timeout).next();
        match probe {
            Ok(Some(_)) => *heard = true,
            Ok(None) if !client.is_closed() => return Ended::Silent,
            Ok(None) => return Ended::Lost("the server closed the connection".to_owned()),
            Err(error) => return lost(error),
        }
        wake();
        loop {
            let notice = client.notifications().timeout_iter(PING).next();
            match notice {
                Ok(Some(_)) => {
                    // A burst of notices wakes the pass once.
                    while let Ok(Some(_)) = client.notifications().iter().next() {}
                    wake();
                }
                Ok(None) if client.is_closed() => {
                    return Ended::Lost("the server closed the connection".to_owned());
                }
                Ok(None) => {
                    if let Err(error) = client.batch_execute("SELECT 1") {
                        return lost(error);
                    }
                }
                Err(error) => return lost(error),
            }
        }
    }
}
