//! The wants a page's reads of another runner start: its pictures' bytes, its task's detail and its
//! run's screen. One thread publishes them, so no request waits on the log.

use crate::runners::Unsent;
use herdr_bus::Message;
use priory_factory::factory::EventLog;
use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

/// When this server last asked for each thing, how long that ask stands, and why it failed.
type Wants = Mutex<HashMap<String, (Instant, Duration, Option<Unsent>)>>;

static WANTS: std::sync::LazyLock<Wants> = std::sync::LazyLock::new(Default::default);

/// A want that a page's read starts: the message to publish, named by `key` for the time `again`.
pub(super) struct Wanting {
    pub(super) log: EventLog,
    pub(super) key: String,
    pub(super) again: Duration,
    pub(super) message: Message,
}

type Wanter = Mutex<Sender<Wanting>>;

static WANTER: std::sync::LazyLock<Wanter> = std::sync::LazyLock::new(|| {
    let (sender, wanted) = std::sync::mpsc::channel::<Wanting>();
    priory_runtime::clock::spawn(move || drain(&wanted, &WANTS, publish));
    Mutex::new(sender)
});

const STOPPED: &str = "the server's wants stopped";

/// Publishes the wants that waited together, in one publish, until the queue closes. When it
/// ends, a panic included, every want still waiting fails with why.
fn drain(
    wanted: &Receiver<Wanting>,
    wants: &Wants,
    publish: impl Fn(&[Wanting]) -> Result<(), Unsent>,
) {
    struct Stopped<'a>(&'a Wants);
    impl Drop for Stopped<'_> {
        fn drop(&mut self) {
            let mut asked = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            for (_, _, why) in asked.values_mut().filter(|(_, _, why)| why.is_none()) {
                *why = Some(Unsent::Nothing(STOPPED.into()));
            }
        }
    }
    let _stopped = Stopped(wants);
    while let Ok(first) = wanted.recv() {
        let batch: Vec<Wanting> = std::iter::once(first).chain(wanted.try_iter()).collect();
        let Err(why) = publish(&batch) else {
            continue;
        };
        let mut asked = wants.lock().unwrap_or_else(PoisonError::into_inner);
        for wanting in batch {
            if let Some(entry) = asked.get_mut(&wanting.key) {
                entry.2 = Some(why.clone());
            }
        }
    }
}

/// Publishes `batch`, the wants of one server, which share its log.
fn publish(batch: &[Wanting]) -> Result<(), Unsent> {
    crate::runners::reachable()?;
    let messages: Vec<Message> = batch.iter().map(|each| each.message.clone()).collect();
    crate::runners::publish_together(&batch[0].log, &messages)
}

impl Wanting {
    /// Queues the want for the publishing thread, at most once per `again` for its key. A want
    /// that failed fails the next read, which asks again.
    pub(super) fn start(self) -> Result<(), Unsent> {
        self.start_in(&WANTS, &WANTER)
    }

    fn start_in(self, wants: &Wants, wanter: &Wanter) -> Result<(), Unsent> {
        let key = self.key.clone();
        let mut asked = wants.lock().unwrap_or_else(PoisonError::into_inner);
        asked.retain(|_, (at, again, _)| at.elapsed() < *again);
        match asked.remove(&key) {
            Some((_, _, Some(why))) => return Err(why),
            Some(pending) => {
                asked.insert(key, pending);
                return Ok(());
            }
            None => {}
        }
        asked.insert(
            key.clone(),
            (priory_runtime::clock::stopwatch(), self.again, None),
        );
        drop(asked);
        let queued = wanter
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .send(self);
        if queued.is_ok() {
            return Ok(());
        }
        let why = Unsent::Nothing(STOPPED.into());
        let mut asked = wants.lock().unwrap_or_else(PoisonError::into_inner);
        asked.insert(
            key,
            (
                priory_runtime::clock::stopwatch(),
                Duration::from_secs(60),
                Some(why.clone()),
            ),
        );
        Err(why)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wanting(n: i64) -> Wanting {
        Wanting {
            log: Default::default(),
            key: format!("picture a {n:064x}"),
            again: Duration::from_secs(60),
            message: Message::new("priory.ask.picture.wanted", serde_json::json!({ "n": n })),
        }
    }

    #[test]
    fn the_wants_of_40_reads_that_waited_go_in_one_publish() {
        let wants = Wants::default();
        let (sender, wanted) = std::sync::mpsc::channel();
        let wanter = Mutex::new(sender);
        for n in 0..40 {
            wanting(n).start_in(&wants, &wanter).unwrap();
        }
        wanting(7).start_in(&wants, &wanter).unwrap();
        drop(wanter);
        let batches = Mutex::new(Vec::new());
        drain(&wanted, &wants, |batch| {
            batches.lock().unwrap().push(batch.len());
            Ok(())
        });
        assert_eq!(*batches.lock().unwrap(), [40], "a second read asks once");
    }

    #[test]
    fn once_the_publishing_thread_dies_every_read_fails_at_once_with_why() {
        let wants = Wants::default();
        let (sender, wanted) = std::sync::mpsc::channel();
        let wanter = Mutex::new(sender);
        wanting(0).start_in(&wants, &wanter).unwrap();
        wanting(1).start_in(&wants, &wanter).unwrap();
        let died = std::thread::scope(|scope| {
            let wants = &wants;
            let publishing = scope.spawn(move || drain(&wanted, wants, |_| panic!("lost")));
            publishing.join()
        });
        assert!(died.is_err());

        for n in [0, 1, 2, 0, 2] {
            let read = wanting(n).start_in(&wants, &wanter);
            assert!(
                matches!(&read, Err(Unsent::Nothing(why)) if why == STOPPED),
                "read {n}: {read:?}"
            );
        }
    }
}
