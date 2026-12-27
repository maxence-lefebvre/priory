//! The log of a shuffle on a runner: what a flush publishes, kept for the shuffle to read back.

use herdr_bus::{Message, Output, Seq, Stored};
use priory_intake::log::{Delivery, Log, Result};
use std::cell::RefCell;

/// A log that keeps what a flush publishes, for the shuffle to give back.
#[derive(Default)]
pub(super) struct Relayed(pub(super) RefCell<Vec<Message>>);

impl Log for Relayed {
    fn declare(&self, _: &Output) -> Result<()> {
        Ok(())
    }
    fn publish(&self, _: &str, message: &Message) -> Result<Seq> {
        self.0.borrow_mut().push(message.clone());
        Ok(Seq(self.0.borrow().len() as i64))
    }
    fn message(&self, _: Seq) -> Result<Stored> {
        unimplemented!()
    }
    fn messages(&self, _: &str, _: Option<Seq>, _: usize) -> Result<Vec<Stored>> {
        unimplemented!()
    }
    fn read(&self, _: &str, _: &str, _: usize) -> Result<Vec<Delivery>> {
        unimplemented!()
    }
    fn ack(&self, _: &str, _: &Delivery) -> Result<()> {
        unimplemented!()
    }
    fn backlog(&self, _: &str) -> Result<Vec<(String, u64)>> {
        unimplemented!()
    }
}
