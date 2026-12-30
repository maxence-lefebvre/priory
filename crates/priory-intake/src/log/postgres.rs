//! The event log in a Postgres database that several machines share.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use herdr_bus::{Message, Output, Seq, Stored, Timestamp, Uuid};
use postgres::{Client, Config, Row};
use std::collections::HashSet;
use tokio_postgres_rustls::MakeRustlsConnect;

use super::compact::JOURNAL_TYPES;
use super::sql::SCHEMA;
use super::{Compact, Delivery, Log, NO_ANSWER, Recent, Result, Unreachable};

/// The Postgres client, for the tests that set up the database a log lives in.
pub use postgres as client;

pub use super::notices::listen;

/// A connection to the database that holds the log, made again when the server drops it.
pub struct Postgres {
    config: Config,
    timeout: Duration,
    /// Connected as a role that may not create tables, so it skips creating them.
    restricted: bool,
    client: Mutex<Option<Client>>,
    /// Set while a call runs, and left set by one that outlived its timeout until it ends.
    busy: Arc<AtomicBool>,
    /// A hash of the URL, the same for every handle on this database and schema.
    identity: String,
}

/// What a call fails with on its own thread.
type Failure = Box<dyn std::error::Error + Send + Sync>;

impl Postgres {
    /// Connects to `url`, a libpq connection string or URL, over TLS when the server offers it,
    /// and creates the log's tables when they are missing, unless `restricted`. Each call waits on
    /// the database at most `timeout`. A database it cannot reach yet is no error: a later call
    /// connects.
    pub fn connect(url: &str, timeout: Duration, restricted: bool) -> Result<Self> {
        let config = config(url, timeout)?;
        let identity = {
            use std::hash::{Hash, Hasher};
            let mut hasher = std::hash::DefaultHasher::new();
            url.hash(&mut hasher);
            format!("postgres:{:x}", hasher.finish())
        };
        let log = Postgres {
            config,
            timeout,
            restricted,
            client: Mutex::new(None),
            busy: Arc::new(AtomicBool::new(false)),
            identity,
        };
        match log.run(|_| Ok(())) {
            Err(error) if !super::unreachable(&*error) => Err(error),
            _ => Ok(log),
        }
    }

    /// Runs `operation` on a thread of its own, and gives up on it past the timeout: a link that
    /// hangs, such as a stopped ssh tunnel, keeps the socket open and never fails it. Until a call
    /// given up on ends, the next ones give up at once rather than pile up threads. A call runs
    /// again on a new connection when the server dropped this one: every operation of the log is
    /// idempotent, so running it twice changes nothing.
    fn run<T: Send + 'static>(
        &self,
        operation: impl Fn(&mut Client) -> Result<T, Failure> + Send + 'static,
    ) -> Result<T> {
        let waiting = Instant::now();
        let mut slot = self
            .client
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        priory_runtime::ticks::time("priory.log.connection.wait", waiting.elapsed());
        if self.busy.swap(true, Ordering::SeqCst) {
            return Err(Box::new(Unreachable(format!(
                "a call got {NO_ANSWER} {}s and still waits",
                self.timeout.as_secs_f64()
            ))));
        }
        let (client, config, busy) = (slot.take(), self.config.clone(), Arc::clone(&self.busy));
        let restricted = self.restricted;
        let (sender, receiver) = mpsc::channel();
        // Retries end by half the timeout, so the last try still answers within it.
        let retries_until = Instant::now() + self.timeout / 2;
        std::thread::spawn(move || {
            let outcome = call(client, &config, restricted, retries_until, &operation);
            busy.store(false, Ordering::SeqCst);
            let _ = sender.send(outcome);
        });
        let Ok((client, result)) = receiver.recv_timeout(self.timeout) else {
            return Err(Box::new(Unreachable(format!(
                "{NO_ANSWER} {}s",
                self.timeout.as_secs_f64()
            ))));
        };
        *slot = client;
        result.map_err(|error| error as super::Error)
    }
}

/// The channel each publish notifies on, which a daemon listens to so it reads the log at once.
pub(super) const CHANNEL: &str = "priory_log";

/// Takes the publish lock and notifies `CHANNEL`, in one statement so a publish costs no more
/// round trips. Postgres sends the notice once the transaction commits.
const LOCK_AND_NOTIFY: &str =
    "SELECT pg_advisory_xact_lock(hashtext('priory_log_publish')), pg_notify('priory_log', '')";

/// The most bytes of messages one read carries past the first: a 4 Mbit/s link carries them in
/// about 2 seconds, well within the default timeout of 10.
const READ_BYTES: i64 = 1024 * 1024;

/// The connection settings of `url`: each call waits on the database at most `timeout`.
pub(super) fn config(url: &str, timeout: Duration) -> Result<Config> {
    let mut config: Config = url.parse()?;
    // A session whose link hangs mid-transaction ends after the timeout too, so it frees the
    // publish lock rather than stall every other publisher on the log.
    let options = format!(
        "{} -c statement_timeout={ms} -c idle_in_transaction_session_timeout={ms}",
        config.get_options().unwrap_or_default(),
        ms = timeout.as_millis()
    );
    config
        .options(options.trim_start())
        .connect_timeout(timeout)
        .tcp_user_timeout(timeout)
        .keepalives(true)
        .keepalives_idle(KEEPALIVE)
        .keepalives_interval(KEEPALIVE)
        .keepalives_retries(3);
    Ok(config)
}

/// How long a quiet connection waits before TCP checks the server is there, and between checks.
const KEEPALIVE: Duration = Duration::from_secs(10);

/// Runs `operation` on `client`, or on a new connection when there is none or the server dropped
/// it, and returns the connection to keep. A refusal that passes, such as a full role, runs it
/// again until `retries_until`.
fn call<T>(
    mut client: Option<Client>,
    config: &Config,
    restricted: bool,
    retries_until: Instant,
    operation: &impl Fn(&mut Client) -> Result<T, Failure>,
) -> (Option<Client>, Result<T, Failure>) {
    let mut pause = FIRST_RETRY;
    loop {
        let (kept, result) = once(client, config, restricted, operation);
        match result {
            Err(error) if passing(&*error) && Instant::now() + pause < retries_until => {
                std::thread::sleep(pause);
                pause *= 2;
                client = kept;
            }
            result => return (kept, result.map_err(lost)),
        }
    }
}

/// The first wait before a call that the server refused for now runs again, doubled after each.
const FIRST_RETRY: Duration = Duration::from_millis(50);

/// Runs `operation` as `call` says, without its retries.
fn once<T>(
    client: Option<Client>,
    config: &Config,
    restricted: bool,
    operation: &impl Fn(&mut Client) -> Result<T, Failure>,
) -> (Option<Client>, Result<T, Failure>) {
    let open = |client: Option<Client>| match client.filter(|client| !client.is_closed()) {
        Some(client) => Ok(client),
        None => connected(config, restricted),
    };
    let mut client = match open(client) {
        Ok(client) => client,
        Err(error) => return (None, Err(error)),
    };
    let result = match operation(&mut client) {
        Err(_) if client.is_closed() => match open(None) {
            Ok(fresh) => {
                client = fresh;
                operation(&mut client)
            }
            Err(error) => return (None, Err(error)),
        },
        done => done,
    };
    (Some(client).filter(|client| !client.is_closed()), result)
}

/// Whether the server refused `error`'s call only for now: the role holds all its connections,
/// or the transaction lost a deadlock or a serialization conflict. Every operation of the log is
/// idempotent, so running it again is safe.
fn passing(error: &(dyn std::error::Error + Send + Sync + 'static)) -> bool {
    let code = error
        .downcast_ref::<postgres::Error>()
        .and_then(postgres::Error::code)
        .map(postgres::error::SqlState::code);
    matches!(code, Some("53300" | "40001" | "40P01"))
}

/// A call the server refused, such as a bad statement or a full role. Its Display names the
/// SQLSTATE and the server's message, where `postgres::Error` says only `db error`.
#[derive(Debug)]
struct Refused(postgres::Error);

impl std::fmt::Display for Refused {
    fn fmt(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
        formatter.write_str(&described(&self.0))
    }
}

impl std::error::Error for Refused {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.0)
    }
}

/// What `error` says, with the SQLSTATE, message and hint of a server error. It leaves out the
/// server's DETAIL, which can quote the row a statement wrote, so a message's payload.
pub(super) fn described(error: &postgres::Error) -> String {
    if let Some(server) = error.as_db_error() {
        let hint = server
            .hint()
            .map(|hint| format!(" (hint: {hint})"))
            .unwrap_or_default();
        return format!(
            "{error}: SQLSTATE {}: {}{hint}",
            server.code().code(),
            server.message()
        );
    }
    std::error::Error::source(error)
        .map_or_else(|| error.to_string(), |source| format!("{error}: {source}"))
}

/// `error` as `Unreachable` when it says the link is down or the server cannot serve now, as
/// opposed to a refused password or a bad statement, which retrying does not fix. Either way a
/// server error names its SQLSTATE and message.
fn lost(error: Failure) -> Failure {
    let Some(postgres) = error.downcast_ref::<postgres::Error>() else {
        return error;
    };
    let gone = match postgres.code().map(postgres::error::SqlState::code) {
        Some(code) => {
            // Too many connections for the role is no outage: its caller opens again later.
            ["08", "53", "57P"]
                .iter()
                .any(|class| code.starts_with(class))
                && code != "53300"
                || code == "57014"
        }
        None => {
            postgres.is_closed()
                || std::error::Error::source(postgres)
                    .is_some_and(|source| source.is::<std::io::Error>())
                || postgres.to_string() == "timeout waiting for server"
        }
    };
    if gone {
        return Box::new(Unreachable(described(postgres)));
    }
    match error.downcast::<postgres::Error>() {
        Ok(postgres) if postgres.as_db_error().is_some() => Box::new(Refused(*postgres)),
        Ok(postgres) => postgres,
        Err(error) => error,
    }
}

pub(super) fn connected(config: &Config, restricted: bool) -> Result<Client, Failure> {
    // No native roots, such as in a bare container: plain connections still work.
    let tls = MakeRustlsConnect::with_native_certs().map_or_else(
        |_| {
            MakeRustlsConnect::new(
                rustls::ClientConfig::builder()
                    .with_root_certificates(rustls::RootCertStore::empty())
                    .with_no_client_auth(),
            )
        },
        |(tls, _)| tls,
    );
    let mut client = config.connect(tls)?;
    if restricted {
        return Ok(client);
    }
    let mut tx = client.transaction()?;
    tx.batch_execute(SCHEMA)?;
    tx.commit()?;
    Ok(client)
}

fn stored(row: &Row) -> Result<Stored> {
    Ok(Stored {
        seq: Seq(row.get("seq")),
        output: row.get("output"),
        published: row.get::<_, Timestamp>("published"),
        message: serde_json::from_str(row.get("message"))?,
        request: None,
    })
}

impl Log for Postgres {
    /// The tables hold every output: declaring one adds nothing.
    fn declare(&self, _output: &Output) -> Result<()> {
        Ok(())
    }

    fn publish(&self, output: &str, message: &Message) -> Result<Seq> {
        let (output, id) = (output.to_owned(), message.id.to_string());
        let message = serde_json::to_string(message)?;
        self.run(move |client| {
            let mut tx = client.transaction()?;
            // One publisher at a time, so seqs commit in order and no reader skips a later commit.
            tx.execute(LOCK_AND_NOTIFY, &[])?;
            let inserted = tx.query_opt(
                "INSERT INTO priory_log_messages (output, id, published, message)
                 VALUES ($1, $2, now(), $3) ON CONFLICT (output, id) DO NOTHING RETURNING seq",
                &[&output, &id, &message],
            )?;
            let row = match inserted {
                Some(row) => row,
                None => tx.query_one(
                    "SELECT seq FROM priory_log_messages WHERE output = $1 AND id = $2",
                    &[&output, &id],
                )?,
            };
            tx.commit()?;
            Ok(Seq(row.get("seq")))
        })
    }

    fn publish_all(&self, output: &str, messages: &[Message]) -> Result<()> {
        let output = output.to_owned();
        let ids: Vec<String> = messages
            .iter()
            .map(|message| message.id.to_string())
            .collect();
        let bodies = messages
            .iter()
            .map(serde_json::to_string)
            .collect::<std::result::Result<Vec<_>, _>>()?;
        // One statement, so the batch costs the round trips of one publish.
        self.run(move |client| {
            let mut tx = client.transaction()?;
            tx.execute(LOCK_AND_NOTIFY, &[])?;
            tx.execute(
                "INSERT INTO priory_log_messages (output, id, published, message)
                 SELECT $1, batch.id, now(), batch.message
                 FROM unnest($2::text[], $3::text[]) WITH ORDINALITY AS batch (id, message, at)
                 ORDER BY batch.at
                 ON CONFLICT (output, id) DO NOTHING",
                &[&output, &ids, &bodies],
            )?;
            tx.commit()?;
            Ok(())
        })
    }

    fn message(&self, seq: Seq) -> Result<Stored> {
        let row = self.run(move |client| {
            Ok(client.query_opt(
                "SELECT * FROM priory_log_messages WHERE seq = $1",
                &[&seq.0],
            )?)
        })?;
        stored(&row.ok_or_else(|| format!("the log holds no message {}", seq.0))?)
    }

    fn messages(&self, output: &str, before: Option<Seq>, limit: usize) -> Result<Vec<Stored>> {
        let (output, limit) = (output.to_owned(), i64::try_from(limit)?);
        let rows = self.run(move |client| {
            Ok(client.query(
                "SELECT * FROM priory_log_messages
                 WHERE output = $1 AND ($2::BIGINT IS NULL OR seq < $2)
                 ORDER BY seq DESC LIMIT $3",
                &[&output, &before.map(|seq| seq.0), &limit],
            )?)
        })?;
        // `read` reports a row that does not parse; a listing only leaves it out.
        Ok(rows.iter().filter_map(|row| stored(row).ok()).collect())
    }

    /// Reads at most `limit` messages and `READ_BYTES` of them, and always the first, so a reader
    /// that is behind moves on a slow link too. Skips a row that does not parse as a message, such
    /// as one a restricted role wrote with a duplicate `type`: it reports the row once and moves
    /// `consumer`'s cursor past it, so one bad row never stops a reader.
    fn read(&self, consumer: &str, output: &str, limit: usize) -> Result<Vec<Delivery>> {
        loop {
            let (owned_consumer, owned_output) = (consumer.to_owned(), output.to_owned());
            let query_limit = i64::try_from(limit)?;
            let rows = self.run(move |client| {
                Ok(client.query(
                    "SELECT * FROM (
                       SELECT head.*, sum(octet_length(head.message)) OVER (ORDER BY head.seq)
                         AS through, row_number() OVER (ORDER BY head.seq) AS place
                       FROM (SELECT * FROM priory_log_messages WHERE output = $1 AND seq > COALESCE(
                           (SELECT seq FROM priory_log_cursors WHERE consumer = $2 AND output = $1),
                           0)
                         ORDER BY seq LIMIT $3) AS head) AS sized
                     WHERE place = 1 OR through <= $4 ORDER BY seq",
                    &[&owned_output, &owned_consumer, &query_limit, &READ_BYTES],
                )?)
            })?;
            let mut deliveries = Vec::new();
            let mut skipped = None;
            for row in &rows {
                match stored(row) {
                    Ok(stored) => deliveries.push(Delivery {
                        output: stored.output,
                        seq: stored.seq,
                        message: stored.message,
                        logged: Some(stored.published),
                    }),
                    // The next read meets it first, and skips it then.
                    Err(_) if !deliveries.is_empty() => break,
                    Err(error) => {
                        let seq: i64 = row.get("seq");
                        eprintln!("the log skips message {seq} of {output}: {error}");
                        priory_runtime::ticks::count(super::SKIPPED, &[]);
                        skipped = Some(seq);
                    }
                }
            }
            let Some(seq) = skipped else {
                return Ok(deliveries);
            };
            self.advance(consumer, output, seq)?;
            // A read cut short by its bytes may leave messages past a skipped row: read again
            // until it finds a message or no row at all.
            if !deliveries.is_empty() {
                return Ok(deliveries);
            }
        }
    }

    fn ack(&self, consumer: &str, delivery: &Delivery) -> Result<()> {
        self.advance(consumer, &delivery.output, delivery.seq.0)
    }

    fn backlog(&self, output: &str) -> Result<Vec<(String, u64)>> {
        let output = output.to_owned();
        let rows = self.run(move |client| {
            Ok(client.query(
                "SELECT c.consumer, (SELECT count(*) FROM priory_log_messages m
                   WHERE m.output = c.output AND m.seq > c.seq) AS past
                 FROM priory_log_cursors c WHERE c.output = $1 ORDER BY c.consumer",
                &[&output],
            )?)
        })?;
        Ok(rows
            .iter()
            .map(|row| {
                let past: i64 = row.get("past");
                (row.get("consumer"), u64::try_from(past).unwrap_or_default())
            })
            .collect())
    }

    /// Filters on the type in SQL, so only rows of `kind` cross the link.
    fn recent(
        &self,
        output: &str,
        kind: &str,
        after: Option<Seq>,
        depth: usize,
        since: Timestamp,
    ) -> Result<Recent> {
        let (output, kind) = (output.to_owned(), kind.to_owned());
        let (after, depth) = (after.map_or(0, |seq| seq.0), i64::try_from(depth)?);
        let (passed, newest, rows) = self.run(move |client| {
            let window = "SELECT * FROM priory_log_messages
                 WHERE output = $1 AND seq > $2 AND seq <= $3 AND published >= $4
                 ORDER BY seq DESC LIMIT $5";
            let top = client.query_one(
                "SELECT max(seq) AS newest FROM priory_log_messages WHERE output = $1",
                &[&output],
            )?;
            let top: i64 = top.get::<_, Option<i64>>("newest").unwrap_or(0);
            let passed = client.query_one(
                &format!("SELECT count(*) AS passed, max(seq) AS newest FROM ({window}) w"),
                &[&output, &after, &top, &since, &depth],
            )?;
            let rows = client.query(
                &format!(
                    "SELECT * FROM (SELECT w.*, row_number() OVER (ORDER BY seq DESC) - 1 AS depth
                     FROM ({window}) w) d WHERE (message::jsonb ->> 'type') = $6 ORDER BY seq"
                ),
                &[&output, &after, &top, &since, &depth, &kind],
            )?;
            let newest: Option<i64> = passed.get("newest");
            Ok((passed.get::<_, i64>("passed"), newest, rows))
        })?;
        let mut messages = Vec::with_capacity(rows.len());
        for row in &rows {
            let depth: i64 = row.get("depth");
            // `read` reports a row that does not parse; a listing only leaves it out.
            if let Ok(stored) = stored(row) {
                messages.push((stored, usize::try_from(depth)?));
            }
        }
        Ok(Recent {
            messages,
            passed: usize::try_from(passed)?,
            newest: newest.map(Seq).or((after > 0).then_some(Seq(after))),
        })
    }

    fn holds(&self, output: &str, ids: &[Uuid], after: Seq) -> Result<HashSet<Uuid>> {
        let output = output.to_owned();
        let ids: Vec<String> = ids.iter().map(Uuid::to_string).collect();
        let rows = self.run(move |client| {
            Ok(client.query(
                "SELECT id FROM priory_log_messages WHERE output = $1 AND id = ANY($2) AND seq > $3",
                &[&output, &ids, &after.0],
            )?)
        })?;
        Ok(rows
            .iter()
            .filter_map(|row| row.get::<_, String>("id").parse().ok())
            .collect())
    }

    fn identity(&self) -> Option<String> {
        Some(self.identity.clone())
    }
}

impl Compact for Postgres {
    fn cursors(&self, output: &str) -> Result<Vec<(String, Seq)>> {
        let output = output.to_owned();
        let rows = self.run(move |client| {
            Ok(client.query(
                "SELECT consumer, seq FROM priory_log_cursors WHERE output = $1 ORDER BY consumer",
                &[&output],
            )?)
        })?;
        Ok(rows
            .iter()
            .map(|row| (row.get("consumer"), Seq(row.get("seq"))))
            .collect())
    }

    fn delete_journal(&self, output: &str, seqs: &[Seq]) -> Result<usize> {
        let output = output.to_owned();
        let seqs: Vec<i64> = seqs.iter().map(|seq| seq.0).collect();
        let types: Vec<String> = JOURNAL_TYPES
            .iter()
            .map(|kind| (*kind).to_owned())
            .collect();
        let deleted = self.run(move |client| {
            Ok(client.execute(
                "DELETE FROM priory_log_messages WHERE output = $1 AND seq = ANY($2)
                   AND (message::jsonb ->> 'type') = ANY($3)
                   AND seq <= (SELECT min(seq) FROM priory_log_cursors WHERE output = $1)",
                &[&output, &seqs, &types],
            )?)
        })?;
        Ok(usize::try_from(deleted)?)
    }
    fn retire(&self, consumer: &str, output: &str) -> Result<bool> {
        let (consumer, output) = (consumer.to_owned(), output.to_owned());
        let deleted = self.run(move |client| {
            Ok(client.execute(
                "DELETE FROM priory_log_cursors WHERE consumer = $1 AND output = $2",
                &[&consumer, &output],
            )?)
        })?;
        Ok(deleted > 0)
    }
}

const HELD: &str = "SELECT EXISTS (SELECT 1 FROM priory_log_messages)
    OR EXISTS (SELECT 1 FROM priory_log_cursors)";

const REFUSED: &str =
    "the Postgres log already holds messages or cursors: priory log copy only fills an empty log";

/// One consumer's cursor on one output, as `copy_in` writes it.
pub struct Cursor {
    pub consumer: String,
    pub output: String,
    pub seq: i64,
}

impl Postgres {
    /// Refuses a log that holds any message or cursor, before a copy reads its source.
    pub fn refuse_held(&self) -> Result<()> {
        if self.run(|client| Ok(client.query_one(HELD, &[])?.get::<_, bool>(0)))? {
            return Err(REFUSED.into());
        }
        Ok(())
    }

    /// Writes `messages`, oldest first, with their seqs, and `cursors` into this log in one
    /// transaction, and refuses a log that holds any message or cursor already, so a copy never
    /// mixes two histories. Later publishes get seqs past the last copied. `dry_run` rolls back.
    pub fn copy_in(&self, messages: &[Stored], cursors: &[Cursor], dry_run: bool) -> Result<()> {
        // A cursor past the last message means a reader acked during the copy: Postgres would
        // hand its next seqs to new messages, and that reader would skip them.
        let last = messages
            .iter()
            .map(|stored| stored.seq.0)
            .max()
            .unwrap_or(0);
        if let Some(cursor) = cursors.iter().find(|cursor| cursor.seq > last) {
            return Err(format!(
                "{} on {} read up to {}, past the last copied message {last}: \
                 stop the daemon and the intake, then copy again",
                cursor.consumer, cursor.output, cursor.seq
            )
            .into());
        }
        let mut rows = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
        for stored in messages {
            rows.0.push(stored.seq.0);
            rows.1.push(stored.output.clone());
            rows.2.push(stored.message.id.to_string());
            rows.3.push(stored.published);
            rows.4.push(serde_json::to_string(&stored.message)?);
        }
        let cursors: (Vec<_>, Vec<_>, Vec<_>) = (
            cursors
                .iter()
                .map(|cursor| cursor.consumer.clone())
                .collect(),
            cursors.iter().map(|cursor| cursor.output.clone()).collect(),
            cursors.iter().map(|cursor| cursor.seq).collect(),
        );
        self.run(move |client| {
            let mut tx = client.transaction()?;
            tx.execute(
                "SELECT pg_advisory_xact_lock(hashtext('priory_log_publish'))",
                &[],
            )?;
            if tx.query_one(HELD, &[])?.get(0) {
                return Err(REFUSED.into());
            }
            tx.execute(
                "INSERT INTO priory_log_messages (seq, output, id, published, message)
                 SELECT * FROM unnest($1::BIGINT[], $2::TEXT[], $3::TEXT[], $4::TIMESTAMPTZ[], $5::TEXT[])",
                &[&rows.0, &rows.1, &rows.2, &rows.3, &rows.4],
            )?;
            tx.execute(
                "SELECT setval(pg_get_serial_sequence('priory_log_messages', 'seq'),
                     GREATEST(max(seq), 1), max(seq) IS NOT NULL) FROM priory_log_messages",
                &[],
            )?;
            tx.execute(
                "INSERT INTO priory_log_cursors (consumer, output, seq)
                 SELECT * FROM unnest($1::TEXT[], $2::TEXT[], $3::BIGINT[])",
                &[&cursors.0, &cursors.1, &cursors.2],
            )?;
            if dry_run {
                tx.rollback()?;
            } else {
                tx.commit()?;
            }
            Ok(())
        })
    }

    /// Moves `consumer`'s cursor on `output` to `seq`, unless it is past it already.
    fn advance(&self, consumer: &str, output: &str, seq: i64) -> Result<()> {
        let (consumer, output) = (consumer.to_owned(), output.to_owned());
        self.run(move |client| {
            client.execute(
                "INSERT INTO priory_log_cursors (consumer, output, seq) VALUES ($1, $2, $3)
                 ON CONFLICT (consumer, output)
                 DO UPDATE SET seq = GREATEST(priory_log_cursors.seq, EXCLUDED.seq)",
                &[&consumer, &output, &seq],
            )?;
            Ok(())
        })
    }
}
