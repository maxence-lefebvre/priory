//! The event log: what the intake publishes on and the daemon reads, whatever stores it.

use herdr_bus::{Bus, Message, Output, Seq, Start, Stored, Timestamp, Uuid};
use priory_factory::factory::{Backend, EventLog};
use std::collections::HashSet;

pub mod compact;
#[cfg(feature = "postgres")]
pub mod copy;
mod notices;
#[cfg(feature = "postgres")]
pub mod postgres;
pub mod sql;
mod timed;

/// The environment variable that, set to `1`, tells a Postgres log client its role may not create
/// tables, such as the intake's role on the diocese.
pub const RESTRICTED_ENV: &str = "PRIORY_LOG_RESTRICTED";

/// The counter of the rows a Postgres log's reader skipped, since they do not parse as a message.
pub const SKIPPED: &str = "priory.log.skipped";

pub type Error = Box<dyn std::error::Error>;
pub type Result<T, E = Error> = std::result::Result<T, E>;

/// The log did not answer: its link is down or hangs. A later call may reach it.
#[derive(Debug)]
pub struct Unreachable(pub String);

impl std::fmt::Display for Unreachable {
    fn fmt(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(formatter, "the log is unreachable: {}", self.0)
    }
}

impl std::error::Error for Unreachable {}

/// Whether `error` says the log is unreachable, so that retrying later may work.
pub fn unreachable(error: &(dyn std::error::Error + 'static)) -> bool {
    error.is::<Unreachable>()
}

/// What an `Unreachable` says when a call got no answer within the log's timeout, or was refused
/// because an earlier one still waits.
pub const NO_ANSWER: &str = "no answer within";

/// Whether `error` says the log gave no answer in time, rather than failing.
pub fn timed_out(error: &(dyn std::error::Error + 'static)) -> bool {
    error
        .downcast_ref::<Unreachable>()
        .is_some_and(|Unreachable(detail)| detail.contains(NO_ANSWER))
}

/// A message read as a consumer, to acknowledge once handled.
#[derive(Clone, Debug)]
pub struct Delivery {
    pub output: String,
    pub seq: Seq,
    pub message: Message,
    /// When the log stored the message, if one clock stamps every message, as a Postgres server
    /// does. herdr-bus stamps each with its publisher's clock, so it gives none.
    pub logged: Option<Timestamp>,
}

/// An append-only log of outputs, each a sequence of messages, with a cursor per consumer.
pub trait Log {
    /// Makes `output` ready to publish on. Declaring it again changes nothing.
    fn declare(&self, output: &Output) -> Result<()>;
    /// Appends `message` to `output` and returns its seq, or the seq it already has when the
    /// output holds its id: the log keeps the first message of each id.
    fn publish(&self, output: &str, message: &Message) -> Result<Seq>;
    /// Appends `messages` to `output` in order, as `publish` does each. A log across a network
    /// sends them in one transaction.
    fn publish_all(&self, output: &str, messages: &[Message]) -> Result<()> {
        for message in messages {
            self.publish(output, message)?;
        }
        Ok(())
    }
    /// The message at `seq`.
    fn message(&self, seq: Seq) -> Result<Stored>;
    /// At most `limit` messages of `output` before `before`, or the newest, newest first.
    fn messages(&self, output: &str, before: Option<Seq>, limit: usize) -> Result<Vec<Stored>>;
    /// At most `limit` messages of `output` past `consumer`'s cursor, oldest first. A consumer
    /// starts at the beginning. It moves no cursor, so a message comes back until acknowledged.
    /// An output nobody declared yet holds nothing.
    fn read(&self, consumer: &str, output: &str, limit: usize) -> Result<Vec<Delivery>>;
    /// Moves `consumer`'s cursor on the delivery's output to it, unless it is past it already.
    fn ack(&self, consumer: &str, delivery: &Delivery) -> Result<()>;
    /// Each consumer with a cursor on `output`, by the name it reads as, and how many messages of
    /// `output` are past that cursor.
    fn backlog(&self, output: &str) -> Result<Vec<(String, u64)>>;
    /// The messages of `kind` among the newest `depth` messages of `output` past `after`, that
    /// the log stored at or after `since`. This default pages back through `messages`.
    fn recent(
        &self,
        output: &str,
        kind: &str,
        after: Option<Seq>,
        depth: usize,
        since: Timestamp,
    ) -> Result<Recent> {
        let mut recent = Recent {
            newest: after,
            ..Recent::default()
        };
        // Pages grow from one row, so a read with nothing new reads one.
        let (mut before, mut size) = (None, 1);
        'pages: loop {
            let page = self.messages(output, before, size)?;
            let Some(oldest) = page.last() else {
                break;
            };
            before = Some(oldest.seq);
            for stored in page {
                let past = after.is_none_or(|after| stored.seq > after);
                if !past || recent.passed == depth || stored.published < since {
                    break 'pages;
                }
                if recent.passed == 0 {
                    recent.newest = Some(stored.seq);
                }
                if stored.message.kind == kind {
                    recent.messages.push((stored, recent.passed));
                }
                recent.passed += 1;
            }
            size = (size * 2).min(512);
        }
        recent.messages.reverse();
        Ok(recent)
    }
    /// Which of `ids` `output` holds among its messages past `after`. This default pages back
    /// through `messages`.
    fn holds(&self, output: &str, ids: &[Uuid], after: Seq) -> Result<HashSet<Uuid>> {
        let mut held = HashSet::new();
        let mut before = None;
        'pages: loop {
            let page = self.messages(output, before, 512)?;
            let Some(oldest) = page.last() else {
                break;
            };
            before = Some(oldest.seq);
            for stored in page {
                if stored.seq <= after {
                    break 'pages;
                }
                if ids.contains(&stored.message.id) {
                    held.insert(stored.message.id);
                }
            }
        }
        Ok(held)
    }
    /// A name every handle on this log shares, so a process can keep what it read of the log
    /// between handles. None keeps nothing.
    fn identity(&self) -> Option<String> {
        None
    }
}

/// What `Log::recent` read of an output.
#[derive(Debug, Default)]
pub struct Recent {
    /// The messages of the kind asked for, oldest first, each with how many messages of the
    /// output are newer.
    pub messages: Vec<(Stored, usize)>,
    /// How many messages of the output it passed.
    pub passed: usize,
    /// The newest seq it passed, or `after` when it passed none.
    pub newest: Option<Seq>,
}

/// The log the factory's `[log]` table names: herdr-bus's SQLite file on this machine unless it
/// names Postgres.
pub fn open(log: &EventLog) -> Result<Box<dyn Log>> {
    priory_runtime::upgrade::barrier()?;
    let opened: Box<dyn Log> = match log.backend {
        Backend::HerdrBus => Box::new(Bus::open_default()?),
        Backend::Postgres => open_postgres(log)?,
    };
    Ok(Box::new(timed::Timed(opened)))
}

/// Calls `wake` on a thread of its own soon after the log `log` names gets a message from another
/// connection: a Postgres log notifies a connection of its own, and a herdr-bus file is checked
/// every 100 ms. A notice can be lost, so the caller still reads the log on its own.
pub fn listen(log: &EventLog, wake: impl Fn() + Send + 'static) -> Result<()> {
    match log.backend {
        Backend::HerdrBus => notices::watch_file(Bus::default_path()?, wake),
        Backend::Postgres => listen_postgres(log, wake)?,
    }
    Ok(())
}

#[cfg(feature = "postgres")]
fn listen_postgres(log: &EventLog, wake: impl Fn() + Send + 'static) -> Result<()> {
    notices::listen(&url(log)?, log.timeout(), wake)
}

#[cfg(not(feature = "postgres"))]
fn listen_postgres(_log: &EventLog, _wake: impl Fn() + Send + 'static) -> Result<()> {
    Err(NO_POSTGRES.into())
}

#[cfg(feature = "postgres")]
fn open_postgres(log: &EventLog) -> Result<Box<dyn Log>> {
    Ok(Box::new(connect_postgres(log)?))
}

#[cfg(not(feature = "postgres"))]
fn open_postgres(_log: &EventLog) -> Result<Box<dyn Log>> {
    Err(NO_POSTGRES.into())
}

#[cfg(feature = "postgres")]
fn connect_postgres(log: &EventLog) -> Result<postgres::Postgres> {
    let restricted = std::env::var(RESTRICTED_ENV).is_ok_and(|value| value == "1");
    postgres::Postgres::connect(&url(log)?, log.timeout(), restricted)
}

/// What `priory log compact` needs of a log beyond reading it: where every reader stands, a
/// delete that reaches journal messages alone, and the removal of a reader that never returns.
pub trait Compact {
    /// Each consumer's cursor on `output`, disabled ones and herdr-bus's taps included.
    fn cursors(&self, output: &str) -> Result<Vec<(String, Seq)>>;
    /// Deletes in one transaction the messages of `output` at `seqs` whose type is one of
    /// `compact::JOURNAL_TYPES` and that every cursor on `output` has passed, and returns how many.
    fn delete_journal(&self, output: &str, seqs: &[Seq]) -> Result<usize>;
    /// Removes `consumer`'s cursor on `output`, never a herdr-bus tap, and returns whether it had one.
    fn retire(&self, consumer: &str, output: &str) -> Result<bool>;
}

/// The log the factory's `[log]` table names, opened to compact.
pub fn open_compact(log: &EventLog) -> Result<Box<dyn Compact>> {
    priory_runtime::upgrade::barrier()?;
    match log.backend {
        Backend::HerdrBus => Ok(Box::new(compact::HerdrBus(Bus::default_path()?))),
        Backend::Postgres => compact_postgres(log),
    }
}

#[cfg(feature = "postgres")]
fn compact_postgres(log: &EventLog) -> Result<Box<dyn Compact>> {
    Ok(Box::new(connect_postgres(log)?))
}

#[cfg(not(feature = "postgres"))]
fn compact_postgres(_log: &EventLog) -> Result<Box<dyn Compact>> {
    Err(NO_POSTGRES.into())
}

#[cfg(not(feature = "postgres"))]
const NO_POSTGRES: &str =
    "[log] backend = \"postgres\" needs a priory built with `--features postgres`";

/// The connection string of the Postgres log `log` names, from its `url_env`.
#[cfg(feature = "postgres")]
fn url(log: &EventLog) -> Result<String> {
    let url_env = log.url_env();
    Ok(std::env::var(url_env).map_err(|_| {
        format!("[log] backend = \"postgres\" reads its connection string from ${url_env}, which is not set")
    })?)
}

/// Copies the herdr-bus file at `from` into the empty Postgres log that `log` names, or with
/// `dry_run` only counts what it would copy, and returns the counts to print.
pub fn copy(log: &EventLog, from: &std::path::Path, dry_run: bool) -> Result<String> {
    if log.backend != Backend::Postgres {
        return Err("priory log copy fills the Postgres log: set [log] backend = \"postgres\" in factory.toml first".into());
    }
    copy_postgres(log, from, dry_run)
}

#[cfg(feature = "postgres")]
fn copy_postgres(log: &EventLog, from: &std::path::Path, dry_run: bool) -> Result<String> {
    // One transaction moves the whole log, so it gets minutes where a call gets `[log]`'s timeout.
    let target = postgres::Postgres::connect(&url(log)?, copy::TIMEOUT, false)?;
    copy::from_herdr_bus(from, &target, dry_run)
}

#[cfg(not(feature = "postgres"))]
fn copy_postgres(_log: &EventLog, _from: &std::path::Path, _dry_run: bool) -> Result<String> {
    Err(NO_POSTGRES.into())
}

impl Log for Bus {
    fn declare(&self, output: &Output) -> Result<()> {
        Bus::declare(self, output)?;
        Ok(())
    }

    fn publish(&self, output: &str, message: &Message) -> Result<Seq> {
        Ok(Bus::publish(self, output, message)?)
    }

    fn message(&self, seq: Seq) -> Result<Stored> {
        Ok(Bus::message(self, seq)?)
    }

    fn messages(&self, output: &str, before: Option<Seq>, limit: usize) -> Result<Vec<Stored>> {
        Ok(Bus::messages(
            self,
            &herdr_bus::MessageQuery {
                output: Some(output.into()),
                before,
                limit,
                ..herdr_bus::MessageQuery::default()
            },
        )?)
    }

    fn read(&self, consumer: &str, output: &str, limit: usize) -> Result<Vec<Delivery>> {
        let connection = match self.connect(consumer, output, Start::Beginning) {
            Err(herdr_bus::Error::UnknownOutput(_)) => return Ok(Vec::new()),
            connected => connected?,
        };
        // A pull reads every connection of the consumer, such as a tap made with herdr-bus's CLI.
        let deliveries = self.pull(consumer, limit)?;
        let full = deliveries.len() == limit;
        let ours: Vec<Delivery> = deliveries
            .into_iter()
            .filter(|delivery| delivery.connection == connection)
            .map(|delivery| Delivery {
                output: delivery.output,
                seq: delivery.seq,
                message: delivery.message,
                logged: None,
            })
            .collect();
        if !full || !ours.is_empty() || limit == 0 {
            return Ok(ours);
        }
        // The other connections filled the pull: page the output back to this cursor instead.
        let connection = self.connection(connection)?;
        if !connection.enabled {
            return Ok(Vec::new());
        }
        let cursor = connection.cursor;
        let mut past = Vec::new();
        let mut before = None;
        loop {
            let page = Log::messages(self, output, before, 500)?;
            let reached = page.last().is_none_or(|oldest| oldest.seq <= cursor);
            before = page.last().map(|oldest| oldest.seq);
            past.extend(page.into_iter().filter(|stored| stored.seq > cursor));
            // Newest first: keep only the oldest `limit`.
            past.drain(..past.len().saturating_sub(limit));
            if reached {
                break;
            }
        }
        Ok(past
            .into_iter()
            .rev()
            .map(|stored| Delivery {
                output: stored.output,
                seq: stored.seq,
                message: stored.message,
                logged: None,
            })
            .collect())
    }

    fn ack(&self, consumer: &str, delivery: &Delivery) -> Result<()> {
        // shortcut: looks the connection up on each ack, a second write; cache it if acks get hot.
        let connection = self.connect(consumer, &delivery.output, Start::Beginning)?;
        Ok(Bus::ack(self, connection, delivery.seq)?)
    }

    fn identity(&self) -> Option<String> {
        Some(format!("herdr-bus:{}", self.id()))
    }

    fn backlog(&self, output: &str) -> Result<Vec<(String, u64)>> {
        // This machine's consumers go by their bare name, as they read; another's keeps its id.
        let here = format!("@{}", self.id());
        Ok(self
            .connections()?
            .into_iter()
            .filter(|connection| connection.output == output && connection.enabled)
            .map(|connection| {
                let name = connection.consumer.strip_suffix(&here).map(str::to_owned);
                (name.unwrap_or(connection.consumer), connection.lag)
            })
            .collect())
    }
}
