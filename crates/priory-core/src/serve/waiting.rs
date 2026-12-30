//! The requests `/api/events` holds until the state changes.

use super::{Slot, WAIT, WAITERS};
use crate::state;
use priory_runtime::http::{Reply, Request};
use rusqlite::Connection;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

/// The requests `/api/events` holds, which share one connection: each reads the revision alone.
pub(super) struct Waiting {
    db: Mutex<Result<Connection, String>>,
    /// The last revision read, and when: a read serves every request that waits.
    last: Mutex<Option<(Instant, i64)>>,
    held: AtomicUsize,
}

/// How often the requests that wait read the revision.
const LOOK: Duration = Duration::from_millis(100);

impl Waiting {
    pub(super) fn new() -> Self {
        Waiting {
            db: Mutex::new(state::read_only()),
            last: Mutex::new(None),
            held: AtomicUsize::new(0),
        }
    }

    /// The revision, as read at `after` or later.
    fn revision(&self, after: Instant) -> Result<i64, String> {
        let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, revision)) = last.filter(|(at, _)| *at >= after) {
            return Ok(revision);
        }
        let now = priory_runtime::clock::stopwatch();
        let db = self.db.lock().unwrap_or_else(PoisonError::into_inner);
        let db = db.as_ref().map_err(Clone::clone)?;
        let revision = state::revision(db).map_err(|error| error.to_string())?;
        *last = Some((now, revision));
        Ok(revision)
    }

    /// `/api/events?since=REV[&timeout=SECONDS]`: the revision once it differs from `since`, or the
    /// same one after the timeout. Refuses a request that would wait past `WAITERS` held at once
    /// with `503`.
    pub(super) fn events(&self, request: &Request) -> Reply {
        if request.method != "GET" {
            return Reply::error(405, "only GET is served");
        }
        let query = request.path.split_once('?').map_or("", |(_, query)| query);
        let (mut since, mut timeout) = (None, Some(WAIT));
        for pair in query.split('&').filter(|pair| !pair.is_empty()) {
            match pair.split_once('=') {
                Some(("since", value)) => since = value.parse::<i64>().ok(),
                Some(("timeout", value)) => {
                    timeout = value.parse().ok().filter(|seconds| *seconds <= WAIT)
                }
                _ => return Reply::error(400, "events takes since=REV and timeout=SECONDS"),
            }
        }
        let (Some(since), Some(timeout)) = (since, timeout) else {
            return Reply::error(
                400,
                "events needs since=REV, and timeout=SECONDS of at most 25",
            );
        };
        let answer = |revision: Result<i64, String>| match revision {
            Ok(revision) => {
                Reply::json(200, serde_json::json!({ "revision": revision }).to_string())
            }
            Err(error) => Reply::error(500, &error),
        };
        let deadline = priory_runtime::clock::stopwatch() + Duration::from_secs(timeout);
        match self.revision(request.arrived) {
            Ok(revision) if revision == since && timeout > 0 => {}
            ready => return answer(ready),
        }
        let held = self
            .held
            .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |held| {
                (held < WAITERS).then_some(held + 1)
            });
        if held.is_err() {
            return Reply::error(503, "too many requests wait on events: retry in a second");
        }
        let _slot = Slot(&self.held);
        loop {
            std::thread::sleep(LOOK);
            match self.revision(priory_runtime::clock::stopwatch() - LOOK / 2) {
                Ok(revision)
                    if revision == since && priory_runtime::clock::stopwatch() < deadline => {}
                ready => return answer(ready),
            }
        }
    }
}
