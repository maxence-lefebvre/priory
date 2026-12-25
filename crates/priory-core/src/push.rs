//! Web Push: the VAPID key pair, the subscriptions, and the notifications the daemon sends for a new
//! ask or an alarm, encrypted as RFC 8291 asks.

mod keys;
mod notices;
mod senders;
mod sending;
mod subscriptions;
#[cfg(test)]
mod testing;

pub(crate) use keys::{keys, public_key};
pub(crate) use senders::announced;
#[cfg(test)]
pub(crate) use senders::diocese_pushes_notes;
pub(crate) use sending::{Sending, tick};
pub(crate) use subscriptions::{Change, Line, Subscription, change};
