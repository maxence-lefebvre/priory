//! A pool that runs jobs beside the thread that queues them: at most a bound of jobs at once, and
//! one job of a key at a time, in the order queued. The intake and the server run `pre` scripts
//! in one, keyed by trigger, so a slow script holds back only its own trigger's later events.

use std::collections::{BTreeSet, VecDeque};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};

/// A job's work. An error it returns is kept for `take_errors`.
pub type Job = Box<dyn FnOnce() -> Result<(), String> + Send>;

pub struct Pool {
    shared: Arc<Shared>,
}

struct Shared {
    state: Mutex<State>,
    changed: Condvar,
}

#[derive(Default)]
struct State {
    queued: VecDeque<(String, Job)>,
    running: BTreeSet<String>,
    errors: Vec<String>,
}

impl Pool {
    /// Starts `workers` threads, at least one.
    pub fn new(workers: usize) -> Self {
        let shared = Arc::new(Shared {
            state: Mutex::new(State::default()),
            changed: Condvar::new(),
        });
        for _ in 0..workers.max(1) {
            let shared = Arc::clone(&shared);
            std::thread::spawn(move || work(&shared));
        }
        Pool { shared }
    }

    /// Queues `job` under `key`: it runs after every job queued before it under the same key.
    pub fn submit(&self, key: &str, job: Job) {
        self.shared.lock().queued.push_back((key.to_owned(), job));
        self.shared.changed.notify_all();
    }

    /// Waits until no job is queued or running.
    pub fn wait(&self) {
        let mut state = self.shared.lock();
        while !state.queued.is_empty() || !state.running.is_empty() {
            state = self.shared.wait(state);
        }
    }

    /// Forgets the jobs that have not started, and waits for the running ones to end.
    pub fn finish(&self) {
        let mut state = self.shared.lock();
        state.queued.clear();
        while !state.running.is_empty() {
            state = self.shared.wait(state);
        }
    }

    /// The errors the jobs that ended returned since the last call, oldest first.
    pub fn take_errors(&self) -> Vec<String> {
        std::mem::take(&mut self.shared.lock().errors)
    }
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn wait<'a>(&self, state: MutexGuard<'a, State>) -> MutexGuard<'a, State> {
        self.changed
            .wait(state)
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

fn work(shared: &Shared) {
    let mut state = shared.lock();
    loop {
        let next = state
            .queued
            .iter()
            .position(|(key, _)| !state.running.contains(key));
        let Some(next) = next else {
            state = shared.wait(state);
            continue;
        };
        let (key, job) = state.queued.remove(next).expect("a queued job");
        state.running.insert(key.clone());
        drop(state);
        let ended = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job))
            .unwrap_or_else(|_| Err(format!("a job of {key} panicked")));
        state = shared.lock();
        state.running.remove(&key);
        if let Err(error) = ended {
            state.errors.push(error);
        }
        shared.changed.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    #[test]
    fn at_most_the_bound_runs_at_once_and_one_key_runs_in_order() {
        let pool = Pool::new(2);
        let (now, most) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let order = Arc::new(Mutex::new(Vec::new()));
        for (key, index) in [("a", 0), ("b", 0), ("c", 0), ("a", 1), ("a", 2), ("b", 1)] {
            let (now, most, order) = (now.clone(), most.clone(), order.clone());
            pool.submit(
                key,
                Box::new(move || {
                    most.fetch_max(now.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
                    // The first job of a key sleeps longest, so a reorder would show.
                    std::thread::sleep(Duration::from_millis(30 - index * 10));
                    order.lock().unwrap().push(format!("{key}{index}"));
                    now.fetch_sub(1, Ordering::SeqCst);
                    Ok(())
                }),
            );
        }
        pool.wait();
        assert_eq!(most.load(Ordering::SeqCst), 2);
        let order = order.lock().unwrap();
        let of = |key: &str| -> Vec<&String> {
            order.iter().filter(|done| done.starts_with(key)).collect()
        };
        assert_eq!(of("a"), ["a0", "a1", "a2"]);
        assert_eq!(of("b"), ["b0", "b1"]);
        assert_eq!(order.len(), 6);
    }

    #[test]
    fn a_slow_key_does_not_hold_back_another_key() {
        let pool = Pool::new(2);
        let (tx, rx) = std::sync::mpsc::channel();
        let slow = tx.clone();
        pool.submit(
            "slow",
            Box::new(move || {
                std::thread::sleep(Duration::from_millis(500));
                slow.send("slow").unwrap();
                Ok(())
            }),
        );
        pool.submit(
            "fast",
            Box::new(move || {
                tx.send("fast").unwrap();
                Ok(())
            }),
        );
        assert_eq!(rx.recv().unwrap(), "fast");
        pool.wait();
    }

    #[test]
    fn errors_and_panics_are_kept_and_finish_forgets_what_did_not_start() {
        let pool = Pool::new(1);
        pool.submit("a", Box::new(|| Err("broke".to_owned())));
        pool.submit("b", Box::new(|| panic!("boom")));
        pool.wait();
        assert_eq!(pool.take_errors(), ["broke", "a job of b panicked"]);
        assert!(pool.take_errors().is_empty());

        let ran = Arc::new(AtomicUsize::new(0));
        let started = Arc::new((Mutex::new(false), Condvar::new()));
        let signal = started.clone();
        pool.submit(
            "a",
            Box::new(move || {
                *signal.0.lock().unwrap() = true;
                signal.1.notify_all();
                std::thread::sleep(Duration::from_millis(100));
                Ok(())
            }),
        );
        let counted = ran.clone();
        pool.submit(
            "a",
            Box::new(move || {
                counted.fetch_add(1, Ordering::SeqCst);
                Ok(())
            }),
        );
        let mut began = started.0.lock().unwrap();
        while !*began {
            began = started.1.wait(began).unwrap();
        }
        drop(began);
        pool.finish();
        pool.wait();
        assert_eq!(ran.load(Ordering::SeqCst), 0);
    }
}
