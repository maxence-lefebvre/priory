//! A log whose calls count toward the time a loop's tick spent in the log.

use super::{Delivery, Log, Recent, Result};
use herdr_bus::{Message, Output, Seq, Stored, Timestamp, Uuid};
use priory_runtime::ticks::{self, Wait};
use std::collections::HashSet;
use std::time::Instant;

pub(super) struct Timed(pub(super) Box<dyn Log>);

fn timed<T>(call: impl FnOnce() -> T) -> T {
    let began = Instant::now();
    let done = call();
    ticks::waited(Wait::Log, began.elapsed());
    done
}

impl Log for Timed {
    fn declare(&self, output: &Output) -> Result<()> {
        timed(|| self.0.declare(output))
    }
    fn publish(&self, output: &str, message: &Message) -> Result<Seq> {
        timed(|| self.0.publish(output, message))
    }
    fn publish_all(&self, output: &str, messages: &[Message]) -> Result<()> {
        timed(|| self.0.publish_all(output, messages))
    }
    fn message(&self, seq: Seq) -> Result<Stored> {
        timed(|| self.0.message(seq))
    }
    fn messages(&self, output: &str, before: Option<Seq>, limit: usize) -> Result<Vec<Stored>> {
        timed(|| self.0.messages(output, before, limit))
    }
    fn read(&self, consumer: &str, output: &str, limit: usize) -> Result<Vec<Delivery>> {
        timed(|| self.0.read(consumer, output, limit))
    }
    fn ack(&self, consumer: &str, delivery: &Delivery) -> Result<()> {
        timed(|| self.0.ack(consumer, delivery))
    }
    fn backlog(&self, output: &str) -> Result<Vec<(String, u64)>> {
        timed(|| self.0.backlog(output))
    }
    fn recent(
        &self,
        output: &str,
        kind: &str,
        after: Option<Seq>,
        depth: usize,
        since: Timestamp,
    ) -> Result<Recent> {
        timed(|| self.0.recent(output, kind, after, depth, since))
    }
    fn holds(&self, output: &str, ids: &[Uuid], after: Seq) -> Result<HashSet<Uuid>> {
        timed(|| self.0.holds(output, ids, after))
    }
    fn identity(&self) -> Option<String> {
        self.0.identity()
    }
}
