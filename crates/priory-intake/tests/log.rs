use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use herdr_bus::{Bus, Message, Output, Seq, Stored, Timestamp};
use priory_factory::factory::{Backend, EventLog};
use priory_intake::log::{self, Compact, Delivery, Log, Result};

#[cfg(feature = "postgres")]
#[path = "../../priory/tests/proxy/mod.rs"]
mod proxy;

const OUTPUT: &str = "test.events";

/// Opens handles on one log, as each process start does.
trait Store {
    fn open(&self) -> Box<dyn Log>;
}

/// A herdr-bus file in a folder of its own, removed when dropped.
struct Herdr(PathBuf);

impl Herdr {
    fn new(test: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("priory-log-{}-{test}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        Herdr(dir)
    }
}

impl Drop for Herdr {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl Store for Herdr {
    fn open(&self) -> Box<dyn Log> {
        Box::new(Bus::open(&self.0.join("bus.db")).unwrap())
    }
}

/// A log in memory, shared by every handle opened on it: proof the contract names no herdr-bus
/// behaviour.
#[derive(Default)]
struct Memory(Arc<Mutex<Logged>>);

#[derive(Default)]
struct Logged {
    messages: Vec<Stored>,
    cursors: BTreeMap<(String, String), Seq>,
}

impl Memory {
    fn new(_test: &str) -> Self {
        Memory::default()
    }
}

impl Store for Memory {
    fn open(&self) -> Box<dyn Log> {
        Box::new(Memory(Arc::clone(&self.0)))
    }
}

impl Log for Memory {
    fn declare(&self, _output: &Output) -> Result<()> {
        Ok(())
    }

    fn publish(&self, output: &str, message: &Message) -> Result<Seq> {
        let mut logged = self.0.lock().unwrap();
        let held = logged
            .messages
            .iter()
            .find(|stored| stored.output == output && stored.message.id == message.id);
        if let Some(stored) = held {
            return Ok(stored.seq);
        }
        let seq = Seq(logged.messages.len() as i64 + 1);
        logged.messages.push(Stored {
            seq,
            output: output.into(),
            published: Timestamp::now(),
            message: message.clone(),
            request: None,
        });
        Ok(seq)
    }

    fn message(&self, seq: Seq) -> Result<Stored> {
        let logged = self.0.lock().unwrap();
        let stored = logged.messages.iter().find(|stored| stored.seq == seq);
        stored
            .cloned()
            .ok_or_else(|| format!("no message {seq:?}").into())
    }

    fn messages(&self, output: &str, before: Option<Seq>, limit: usize) -> Result<Vec<Stored>> {
        let logged = self.0.lock().unwrap();
        Ok(logged
            .messages
            .iter()
            .rev()
            .filter(|stored| stored.output == output && before.is_none_or(|seq| stored.seq < seq))
            .take(limit)
            .cloned()
            .collect())
    }

    fn read(&self, consumer: &str, output: &str, limit: usize) -> Result<Vec<Delivery>> {
        let logged = self.0.lock().unwrap();
        let cursor = logged.cursors.get(&(consumer.into(), output.into()));
        let cursor = cursor.copied().unwrap_or(Seq(0));
        Ok(logged
            .messages
            .iter()
            .filter(|stored| stored.output == output && stored.seq > cursor)
            .take(limit)
            .map(|stored| Delivery {
                output: stored.output.clone(),
                seq: stored.seq,
                message: stored.message.clone(),
                logged: None,
            })
            .collect())
    }

    fn ack(&self, consumer: &str, delivery: &Delivery) -> Result<()> {
        let mut logged = self.0.lock().unwrap();
        let key = (consumer.to_owned(), delivery.output.clone());
        let cursor = logged.cursors.entry(key).or_insert(Seq(0));
        *cursor = (*cursor).max(delivery.seq);
        Ok(())
    }

    fn backlog(&self, output: &str) -> Result<Vec<(String, u64)>> {
        let logged = self.0.lock().unwrap();
        Ok(logged
            .cursors
            .iter()
            .filter(|((_, on), _)| on == output)
            .map(|((consumer, _), cursor)| {
                let past = logged
                    .messages
                    .iter()
                    .filter(|stored| stored.output == output && stored.seq > *cursor)
                    .count();
                (consumer.clone(), past as u64)
            })
            .collect())
    }
}

/// A schema of its own in the database `PRIORY_TEST_POSTGRES_URL` names, dropped when dropped.
#[cfg(feature = "postgres")]
struct Postgres {
    url: String,
    schema: String,
}

#[cfg(feature = "postgres")]
impl Postgres {
    /// None when `PRIORY_TEST_POSTGRES_URL` is not set: the case skips.
    fn new(test: &str) -> Option<Self> {
        let Ok(url) = std::env::var("PRIORY_TEST_POSTGRES_URL") else {
            eprintln!("skipped: PRIORY_TEST_POSTGRES_URL is not set");
            return None;
        };
        let schema = format!("priory_log_{}_{test}", std::process::id());
        let mut client = ::postgres::Client::connect(&url, ::postgres::NoTls).unwrap();
        client
            .batch_execute(&format!(
                "DROP SCHEMA IF EXISTS {schema} CASCADE; CREATE SCHEMA {schema}"
            ))
            .unwrap();
        Some(Postgres { url, schema })
    }
}

#[cfg(feature = "postgres")]
impl Drop for Postgres {
    fn drop(&mut self) {
        if let Ok(mut client) = ::postgres::Client::connect(&self.url, ::postgres::NoTls) {
            let _ = client.batch_execute(&format!("DROP SCHEMA {} CASCADE", self.schema));
        }
    }
}

#[cfg(feature = "postgres")]
impl Postgres {
    /// `base`, the test database's URL or one through a proxy, set to this test's schema.
    fn url(&self, base: &str) -> String {
        let separator = if base.contains('?') { '&' } else { '?' };
        format!(
            "{base}{separator}options=-csearch_path%3D{schema}&application_name={schema}",
            schema = self.schema
        )
    }
}

#[cfg(feature = "postgres")]
impl Store for Postgres {
    fn open(&self) -> Box<dyn Log> {
        let url = self.url(&self.url);
        Box::new(priory_intake::log::postgres::Postgres::connect(&url, TIMEOUT, false).unwrap())
    }
}

#[cfg(feature = "postgres")]
const TIMEOUT: std::time::Duration = std::time::Duration::from_secs(2);

fn declared(store: &dyn Store) -> Box<dyn Log> {
    let log = store.open();
    log.declare(&Output::new(OUTPUT)).unwrap();
    log
}

fn event(n: u32) -> Message {
    Message::new("test.happened", serde_json::json!({ "n": n }))
}

fn numbers(log: &dyn Log, consumer: &str) -> Vec<u64> {
    log.read(consumer, OUTPUT, 100)
        .unwrap()
        .iter()
        .map(|delivery| delivery.message.data["n"].as_u64().unwrap())
        .collect()
}

fn publish_and_read_in_order(store: &dyn Store) {
    let log = declared(store);
    for n in [1, 2, 3] {
        log.publish(OUTPUT, &event(n)).unwrap();
    }
    assert_eq!(numbers(&*log, "daemon"), [1, 2, 3]);
}

fn dedupe_by_event_id(store: &dyn Store) {
    let log = declared(store);
    let first = event(1);
    let seq = log.publish(OUTPUT, &first).unwrap();
    let retry = Message {
        data: serde_json::json!({ "n": 2 }),
        ..first
    };
    assert_eq!(log.publish(OUTPUT, &retry).unwrap(), seq);
    assert_eq!(numbers(&*log, "daemon"), [1]);
    assert_eq!(log.message(seq).unwrap().message.data["n"], 1);
}

fn read_back_newest_first(store: &dyn Store) {
    let log = declared(store);
    let seqs: Vec<Seq> = (1..=3)
        .map(|n| log.publish(OUTPUT, &event(n)).unwrap())
        .collect();
    let page = |before| -> Vec<u64> {
        let stored = log.messages(OUTPUT, before, 2).unwrap();
        stored
            .iter()
            .map(|stored| stored.message.data["n"].as_u64().unwrap())
            .collect()
    };
    assert_eq!(page(None), [3, 2]);
    assert_eq!(page(Some(seqs[1])), [1]);
}

/// Each message of `kind`'s `n`, and how many messages are newer, in the order `recent` read them.
fn found(recent: &log::Recent) -> Vec<(u64, usize)> {
    let found = recent.messages.iter();
    found
        .map(|(stored, newer)| (stored.message.data["n"].as_u64().unwrap(), *newer))
        .collect()
}

fn recent_reads_one_kind_past_a_cursor(store: &dyn Store) {
    let log = declared(store);
    let since = Timestamp::now() - std::time::Duration::from_secs(3600);
    let marked = |n: u32| Message::new("test.marked", serde_json::json!({ "n": n }));
    for n in 1..=6 {
        let message = if n % 3 == 0 { marked(n) } else { event(n) };
        log.publish(OUTPUT, &message).unwrap();
    }
    let all = log.recent(OUTPUT, "test.marked", None, 100, since).unwrap();
    assert_eq!(found(&all), [(3, 3), (6, 0)]);
    assert_eq!(all.passed, 6);
    let window = log.recent(OUTPUT, "test.marked", None, 2, since).unwrap();
    assert_eq!(
        (found(&window), window.passed),
        (vec![(6, 0)], 2),
        "the newest 2 only"
    );

    let cursor = all.newest;
    let idle = log
        .recent(OUTPUT, "test.marked", cursor, 100, since)
        .unwrap();
    assert_eq!(
        (found(&idle), idle.passed, idle.newest),
        (vec![], 0, cursor)
    );
    log.publish(OUTPUT, &event(7)).unwrap();
    log.publish(OUTPUT, &marked(8)).unwrap();
    let new = log
        .recent(OUTPUT, "test.marked", cursor, 100, since)
        .unwrap();
    assert_eq!((found(&new), new.passed), (vec![(8, 0)], 2));
    assert!(new.newest > cursor);
    let later = Timestamp::now() + std::time::Duration::from_secs(3600);
    let none = log.recent(OUTPUT, "test.marked", None, 100, later).unwrap();
    assert!(none.messages.is_empty(), "nothing is that recent");
}

fn holds_the_ids_past_a_seq(store: &dyn Store) {
    let log = declared(store);
    let messages: Vec<Message> = (1..=3).map(event).collect();
    let seqs: Vec<Seq> = messages
        .iter()
        .map(|message| log.publish(OUTPUT, message).unwrap())
        .collect();
    let ids: Vec<_> = messages.iter().map(|message| message.id).collect();
    let other = Message::new("test.happened", serde_json::json!({})).id;
    let asked = [ids[0], ids[2], other];
    let held = log.holds(OUTPUT, &asked, Seq(0)).unwrap();
    assert_eq!(held, [ids[0], ids[2]].into_iter().collect());
    let held = log.holds(OUTPUT, &asked, seqs[0]).unwrap();
    assert_eq!(held, [ids[2]].into_iter().collect());
}

fn ack_and_redelivery(store: &dyn Store) {
    let log = declared(store);
    for n in [1, 2, 3] {
        log.publish(OUTPUT, &event(n)).unwrap();
    }
    let deliveries = log.read("daemon", OUTPUT, 100).unwrap();
    assert_eq!(numbers(&*log, "daemon"), [1, 2, 3]);
    log.ack("daemon", &deliveries[0]).unwrap();
    assert_eq!(numbers(&*log, "daemon"), [2, 3]);
    log.ack("daemon", &deliveries[2]).unwrap();
    log.ack("daemon", &deliveries[1]).unwrap();
    assert_eq!(numbers(&*log, "daemon"), Vec::<u64>::new());
}

fn cursor_survives_a_reopen(store: &dyn Store) {
    let log = declared(store);
    for n in [1, 2] {
        log.publish(OUTPUT, &event(n)).unwrap();
    }
    let first = log.read("daemon", OUTPUT, 1).unwrap().remove(0);
    log.ack("daemon", &first).unwrap();
    drop(log);
    assert_eq!(numbers(&*store.open(), "daemon"), [2]);
}

fn consumers_keep_separate_cursors(store: &dyn Store) {
    let log = declared(store);
    for n in [1, 2] {
        log.publish(OUTPUT, &event(n)).unwrap();
    }
    for delivery in log.read("daemon", OUTPUT, 100).unwrap() {
        log.ack("daemon", &delivery).unwrap();
    }
    assert_eq!(numbers(&*log, "daemon"), Vec::<u64>::new());
    assert_eq!(numbers(&*log, "export"), [1, 2]);
}

fn crash_between_read_and_ack_redelivers_once(store: &dyn Store) {
    let log = declared(store);
    let published = event(1);
    let seq = log.publish(OUTPUT, &published).unwrap();
    assert_eq!(numbers(&*log, "daemon"), [1]);
    drop(log);
    let log = store.open();
    let redelivered = log.read("daemon", OUTPUT, 100).unwrap();
    assert_eq!(redelivered.len(), 1);
    assert_eq!(redelivered[0].seq, seq);
    assert_eq!(redelivered[0].message, published);
    log.ack("daemon", &redelivered[0]).unwrap();
    drop(log);
    assert_eq!(numbers(&*store.open(), "daemon"), Vec::<u64>::new());
}

fn undeclared_output_holds_nothing(store: &dyn Store) {
    assert!(store.open().read("daemon", OUTPUT, 100).unwrap().is_empty());
}

fn outputs_keep_separate_cursors(store: &dyn Store) {
    let log = declared(store);
    log.declare(&Output::new("other.events")).unwrap();
    log.publish("other.events", &event(1)).unwrap();
    log.publish(OUTPUT, &event(2)).unwrap();
    assert_eq!(log.read("daemon", "other.events", 1).unwrap().len(), 1);
    let ours = log.read("daemon", OUTPUT, 1).unwrap();
    assert_eq!(ours.len(), 1);
    assert_eq!(ours[0].message.data["n"], 2);
}

fn backlog_counts_each_consumer_past_its_cursor(store: &dyn Store) {
    let log = declared(store);
    log.declare(&Output::new("other.events")).unwrap();
    for n in [1, 2, 3] {
        log.publish(OUTPUT, &event(n)).unwrap();
    }
    let other = log.publish("other.events", &event(4)).unwrap();
    let deliveries = log.read("daemon", OUTPUT, 100).unwrap();
    log.ack("daemon", &deliveries[0]).unwrap();
    log.ack("export", &deliveries[2]).unwrap();
    let elsewhere = log.read("other", "other.events", 1).unwrap();
    assert_eq!(elsewhere[0].seq, other);
    log.ack("other", &elsewhere[0]).unwrap();

    let mut backlog = log.backlog(OUTPUT).unwrap();
    backlog.sort();
    assert_eq!(
        backlog,
        [("daemon".to_owned(), 2), ("export".to_owned(), 0)]
    );
    assert!(store.open().backlog("none.yet").unwrap().is_empty());
}

/// A tap of the same consumer, made with herdr-bus's own CLI, delivers the output's messages too.
#[test]
fn herdr_acks_through_the_output_despite_a_tap() {
    let store = Herdr::new("tap");
    let bus = Bus::open(&store.0.join("bus.db")).unwrap();
    bus.connect("daemon", herdr_bus::TAP, herdr_bus::Start::Beginning)
        .unwrap();
    let log = declared(&store);
    for n in [1, 2, 3] {
        log.publish(OUTPUT, &event(n)).unwrap();
    }
    let mut read = Vec::new();
    loop {
        let deliveries = log.read("daemon", OUTPUT, 2).unwrap();
        if deliveries.is_empty() {
            break;
        }
        for delivery in deliveries {
            read.push(delivery.message.data["n"].as_u64().unwrap());
            log.ack("daemon", &delivery).unwrap();
        }
    }
    assert_eq!(read, [1, 2, 3]);
}

#[test]
fn herdr_reads_nothing_through_a_disabled_connection_despite_a_tap() {
    let store = Herdr::new("disabled");
    let bus = Bus::open(&store.0.join("bus.db")).unwrap();
    bus.connect("daemon", herdr_bus::TAP, herdr_bus::Start::Beginning)
        .unwrap();
    let log = declared(&store);
    log.publish(OUTPUT, &event(1)).unwrap();
    let ours = bus
        .connect("daemon", OUTPUT, herdr_bus::Start::Beginning)
        .unwrap();
    bus.set_enabled(ours, false).unwrap();
    assert!(log.read("daemon", OUTPUT, 1).unwrap().is_empty());
}

/// Runs every case against one adapter, each on a store of its own, or skips without one.
macro_rules! contract {
    ($adapter:ident, $store:expr) => {
        contract!(@ $adapter, $store;
            publish_and_read_in_order,
            dedupe_by_event_id,
            read_back_newest_first,
            ack_and_redelivery,
            cursor_survives_a_reopen,
            consumers_keep_separate_cursors,
            crash_between_read_and_ack_redelivers_once,
            undeclared_output_holds_nothing,
            outputs_keep_separate_cursors,
            backlog_counts_each_consumer_past_its_cursor,
            recent_reads_one_kind_past_a_cursor,
            holds_the_ids_past_a_seq
        );
    };
    (@ $adapter:ident, $store:expr; $($case:ident),*) => {
        mod $adapter {
            use super::*;
            $(
                #[test]
                fn $case() {
                    if let Some(store) = $store(stringify!($case)) {
                        super::$case(&store);
                    }
                }
            )*
        }
    };
}

contract!(herdr, |test| Some(Herdr::new(test)));
contract!(memory, |test| Some(Memory::new(test)));
#[cfg(feature = "postgres")]
contract!(postgres, Postgres::new);

fn postgres_log(url_env: &str) -> EventLog {
    EventLog {
        backend: Backend::Postgres,
        url_env: Some(url_env.into()),
        timeout: None,
        ..EventLog::default()
    }
}

#[cfg(not(feature = "postgres"))]
#[test]
fn a_postgres_log_needs_a_build_with_the_postgres_feature() {
    let error = log::open(&postgres_log("PRIORY_LOG_URL")).err().unwrap();
    assert_eq!(
        error.to_string(),
        "[log] backend = \"postgres\" needs a priory built with `--features postgres`"
    );
}

#[cfg(feature = "postgres")]
#[test]
fn a_postgres_log_names_its_unset_url_variable() {
    let error = log::open(&postgres_log("PRIORY_TEST_UNSET_URL"))
        .err()
        .unwrap();
    assert_eq!(
        error.to_string(),
        "[log] backend = \"postgres\" reads its connection string from $PRIORY_TEST_UNSET_URL, which is not set"
    );
}

#[cfg(feature = "postgres")]
#[test]
fn a_postgres_log_opens_the_database_its_url_variable_names() {
    let Some(store) = Postgres::new("open") else {
        return;
    };
    let output = format!("{OUTPUT}.{}", store.schema);
    let log = log::open(&postgres_log("PRIORY_TEST_POSTGRES_URL")).unwrap();
    let seq = log.publish(&output, &event(1)).unwrap();
    let other =
        priory_intake::log::postgres::Postgres::connect(&store.url, TIMEOUT, false).unwrap();
    let read = other.read("daemon", &output, 100).unwrap();
    let mut client = ::postgres::Client::connect(&store.url, ::postgres::NoTls).unwrap();
    client
        .execute(
            "DELETE FROM priory_log_messages WHERE output = $1",
            &[&output],
        )
        .unwrap();
    assert_eq!(
        read.iter().map(|delivery| delivery.seq).collect::<Vec<_>>(),
        [seq]
    );
}

#[cfg(feature = "postgres")]
#[test]
fn postgres_stamps_each_delivery_with_the_servers_clock_not_the_publishers() {
    let Some(store) = Postgres::new("clock") else {
        return;
    };
    let log = declared(&store);
    let skewed = event(1).time("2000-01-01T00:00:00Z".parse().unwrap());
    log.publish(OUTPUT, &skewed).unwrap();
    let delivery = log.read("daemon", OUTPUT, 1).unwrap().remove(0);
    let logged = delivery.logged.unwrap();
    assert!(
        (logged.as_second() - Timestamp::now().as_second()).abs() < 300,
        "{logged}"
    );
}

#[cfg(feature = "postgres")]
#[test]
fn postgres_reads_at_most_a_megabyte_at_once_and_always_one_message() {
    let Some(store) = Postgres::new("bytes") else {
        return;
    };
    let log = declared(&store);
    let big = |n: u32, len: usize| {
        Message::new(
            "test.happened",
            serde_json::json!({ "n": n, "pad": "x".repeat(len) }),
        )
    };
    for n in 1..=3 {
        log.publish(OUTPUT, &big(n, 400 * 1024)).unwrap();
    }
    log.publish(OUTPUT, &big(4, 3 * 1024 * 1024)).unwrap();
    log.publish(OUTPUT, &event(5)).unwrap();

    let mut passes = Vec::new();
    loop {
        let read = log.read("daemon", OUTPUT, 100).unwrap();
        let Some(last) = read.last() else { break };
        log.ack("daemon", last).unwrap();
        passes.push(numbers_of(&read));
    }

    assert_eq!(passes, [vec![1, 2], vec![3], vec![4], vec![5]]);
}

#[cfg(feature = "postgres")]
#[test]
fn postgres_a_read_whose_bytes_end_after_a_skipped_row_reads_on() {
    let Some(store) = Postgres::new("skipped_bytes") else {
        return;
    };
    let log = declared(&store);
    log.publish(OUTPUT, &event(1)).unwrap();
    let mut client =
        ::postgres::Client::connect(&store.url(&store.url), ::postgres::NoTls).unwrap();
    client
        .execute(
            "INSERT INTO priory_log_messages (output, id, published, message)
             VALUES ($1, 'unparsed', now(), 'not a message')",
            &[&OUTPUT],
        )
        .unwrap();
    let big = Message::new(
        "test.happened",
        serde_json::json!({ "n": 2, "pad": "x".repeat(2 << 20) }),
    );
    log.publish(OUTPUT, &big).unwrap();
    let first = log.read("daemon", OUTPUT, 100).unwrap();
    log.ack("daemon", first.last().unwrap()).unwrap();

    let read = log.read("daemon", OUTPUT, 100).unwrap();

    assert_eq!(numbers_of(&first), [1]);
    assert_eq!(
        numbers_of(&read),
        [2],
        "an empty read would say the log is read to its end"
    );
}

#[cfg(feature = "postgres")]
fn numbers_of(read: &[priory_intake::log::Delivery]) -> Vec<u64> {
    read.iter()
        .map(|delivery| delivery.message.data["n"].as_u64().unwrap())
        .collect()
}

#[cfg(feature = "postgres")]
#[test]
fn postgres_reconnects_after_the_server_drops_its_connection() {
    let Some(store) = Postgres::new("reconnect") else {
        return;
    };
    let log = declared(&store);
    log.publish(OUTPUT, &event(1)).unwrap();
    let mut client = ::postgres::Client::connect(&store.url, ::postgres::NoTls).unwrap();
    client
        .execute(
            "SELECT pg_terminate_backend(pid) FROM pg_stat_activity WHERE application_name = $1",
            &[&store.schema],
        )
        .unwrap();
    log.publish(OUTPUT, &event(2)).unwrap();
    assert_eq!(numbers(&*log, "daemon"), [1, 2]);
}

#[cfg(feature = "postgres")]
#[test]
fn postgres_concurrent_publishers_leave_no_message_behind_a_cursor() {
    let Some(store) = Postgres::new("concurrent") else {
        return;
    };
    let (publishers, each) = (4, 50);
    let mut handled = Vec::new();
    std::thread::scope(|scope| {
        for publisher in 0..publishers {
            let store = &store;
            scope.spawn(move || {
                let log = declared(store);
                for n in 0..each {
                    log.publish(OUTPUT, &event(publisher * each + n)).unwrap();
                }
            });
        }
        let log = declared(&store);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while handled.len() < (publishers * each) as usize && std::time::Instant::now() < deadline {
            for delivery in log.read("daemon", OUTPUT, 7).unwrap() {
                handled.push(delivery.message.data["n"].as_u64().unwrap());
                log.ack("daemon", &delivery).unwrap();
            }
        }
    });
    handled.sort_unstable();
    assert_eq!(
        handled,
        (0..u64::from(publishers * each)).collect::<Vec<_>>()
    );
}

#[cfg(feature = "postgres")]
#[test]
fn postgres_reports_a_cut_link_as_unreachable_and_works_again_once_it_is_back() {
    let Some(store) = Postgres::new("cut") else {
        return;
    };
    let proxy = proxy::Proxy::new(&store.url);
    let url = store.url(&proxy.url);
    let log = priory_intake::log::postgres::Postgres::connect(&url, TIMEOUT, false).unwrap();
    log.publish(OUTPUT, &event(1)).unwrap();

    proxy.set(proxy::Link::Cut);
    let error = log.publish(OUTPUT, &event(2)).unwrap_err();
    assert!(log::unreachable(&*error), "{error}");
    let error = log.read("daemon", OUTPUT, 10).unwrap_err();
    assert!(log::unreachable(&*error), "{error}");

    proxy.set(proxy::Link::Up);
    log.publish(OUTPUT, &event(2)).unwrap();
    assert_eq!(numbers(&log, "daemon"), [1, 2]);
}

#[cfg(feature = "postgres")]
#[test]
fn postgres_gives_up_on_a_frozen_link_after_its_timeout_and_waits_on_one_call_at_a_time() {
    let Some(store) = Postgres::new("frozen") else {
        return;
    };
    let proxy = proxy::Proxy::new(&store.url);
    let url = store.url(&proxy.url);
    let log = priory_intake::log::postgres::Postgres::connect(&url, TIMEOUT, false).unwrap();
    log.publish(OUTPUT, &event(1)).unwrap();

    proxy.set(proxy::Link::Frozen);
    let started = std::time::Instant::now();
    let error = log.publish(OUTPUT, &event(2)).unwrap_err();
    assert!(log::unreachable(&*error), "{error}");
    let waited = started.elapsed();
    assert!(waited >= TIMEOUT && waited < TIMEOUT * 2, "{waited:?}");
    // The first call still waits on the frozen link: the next ones give up at once.
    for _ in 0..3 {
        let started = std::time::Instant::now();
        let error = log.read("daemon", OUTPUT, 10).unwrap_err();
        assert!(log::unreachable(&*error), "{error}");
        assert!(started.elapsed() < std::time::Duration::from_millis(200));
    }

    proxy.set(proxy::Link::Up);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let read = loop {
        match log.read("daemon", OUTPUT, 10) {
            Ok(read) => break read,
            Err(error) if log::unreachable(&*error) && std::time::Instant::now() < deadline => {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            Err(error) => panic!("{error}"),
        }
    };
    assert_eq!(
        read.len(),
        2,
        "the frozen publish landed once the link thawed"
    );
}

#[cfg(feature = "postgres")]
#[test]
fn postgres_frees_the_publish_lock_of_a_link_frozen_mid_publish_after_its_timeout() {
    let Some(store) = Postgres::new("frozen_lock") else {
        return;
    };
    // Short, so the lock this test holds delays the other tests on the database by under a second.
    let held = std::time::Duration::from_millis(600);
    let proxy = proxy::Proxy::new(&store.url);
    let frozen =
        priory_intake::log::postgres::Postgres::connect(&store.url(&proxy.url), held, false)
            .unwrap();
    let mut admin = ::postgres::Client::connect(&store.url(&store.url), ::postgres::NoTls).unwrap();
    admin
        .batch_execute(
            r#"CREATE FUNCTION slow() RETURNS trigger AS $$ BEGIN
                 IF NEW.message LIKE '%"n":1%' THEN PERFORM pg_sleep(0.4); END IF;
                 RETURN NEW;
               END $$ LANGUAGE plpgsql;
               CREATE TRIGGER slow BEFORE INSERT ON priory_log_messages
                 FOR EACH ROW EXECUTE FUNCTION slow()"#,
        )
        .unwrap();
    // The link freezes while the insert sleeps: the server holds the publish lock, idle in
    // transaction, waiting on a commit that never comes.
    let _publishing = std::thread::spawn(move || frozen.publish(OUTPUT, &event(1)).is_ok());
    std::thread::sleep(std::time::Duration::from_millis(100));
    proxy.set(proxy::Link::Frozen);
    let waiting = std::time::Instant::now() + std::time::Duration::from_secs(1);
    while admin
        .query_one(
            "SELECT count(*) FROM pg_stat_activity
             WHERE application_name = $1 AND state = 'idle in transaction'",
            &[&store.schema],
        )
        .unwrap()
        .get::<_, i64>(0)
        == 0
    {
        assert!(
            std::time::Instant::now() < waiting,
            "the frozen publish never held its transaction open"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }

    let other =
        priory_intake::log::postgres::Postgres::connect(&store.url(&store.url), TIMEOUT, false)
            .unwrap();
    let deadline = std::time::Instant::now() + TIMEOUT * 3;
    loop {
        match other.publish(OUTPUT, &event(2)) {
            Ok(_) => break,
            Err(error) if log::unreachable(&*error) && std::time::Instant::now() < deadline => {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            Err(error) => panic!("the frozen session still holds the publish lock: {error}"),
        }
    }
    assert_eq!(numbers(&other, "daemon"), [2]);
}

#[cfg(feature = "postgres")]
#[test]
fn postgres_opens_while_its_link_is_cut_and_connects_once_it_is_back() {
    let Some(store) = Postgres::new("open_cut") else {
        return;
    };
    let proxy = proxy::Proxy::new(&store.url);
    proxy.set(proxy::Link::Cut);
    let url = store.url(&proxy.url);
    let log = priory_intake::log::postgres::Postgres::connect(&url, TIMEOUT, false).unwrap();
    let error = log.publish(OUTPUT, &event(1)).unwrap_err();
    assert!(log::unreachable(&*error), "{error}");

    proxy.set(proxy::Link::Up);
    log.publish(OUTPUT, &event(1)).unwrap();
    assert_eq!(numbers(&log, "daemon"), [1]);
}

#[cfg(feature = "postgres")]
#[test]
fn postgres_refuses_a_wrong_password_as_an_error_not_a_lost_link() {
    let Some(store) = Postgres::new("password") else {
        return;
    };
    let (credentials, host) = store.url.split_once('@').unwrap();
    let (user, _) = credentials.rsplit_once(':').unwrap();
    let wrong = format!("{user}:wrong@{host}");
    let error = priory_intake::log::postgres::Postgres::connect(&store.url(&wrong), TIMEOUT, false)
        .err()
        .unwrap();
    assert!(!log::unreachable(&*error), "{error}");
}

/// A Postgres role, dropped with the privileges it holds when dropped: roles span databases.
#[cfg(feature = "postgres")]
struct Role {
    url: String,
    name: String,
}

#[cfg(feature = "postgres")]
impl Drop for Role {
    fn drop(&mut self) {
        if let Ok(mut client) = ::postgres::Client::connect(&self.url, ::postgres::NoTls) {
            let _ = client.batch_execute(&format!(
                "DROP OWNED BY {name}; DROP ROLE IF EXISTS {name}",
                name = self.name
            ));
        }
    }
}

#[cfg(feature = "postgres")]
impl Postgres {
    /// Runs the intake role's SQL twice in this test's schema, and returns the role and a URL
    /// that connects as it.
    fn intake_role(&self, test: &str) -> (Role, String) {
        let role = Role {
            url: self.url.clone(),
            name: format!("priory_intake_{test}_{}", std::process::id()),
        };
        let sql = log::sql::intake_role(&role.name).unwrap();
        let mut admin =
            ::postgres::Client::connect(&self.url(&self.url), ::postgres::NoTls).unwrap();
        admin.batch_execute(&sql).unwrap();
        admin.batch_execute(&sql).unwrap();
        admin
            .batch_execute(&format!("ALTER ROLE {} PASSWORD 'intake'", role.name))
            .unwrap();
        let (credentials, host) = self.url.split_once('@').unwrap();
        let (scheme, _) = credentials.split_once("://").unwrap();
        let url = self.url(&format!("{scheme}://{}:intake@{host}", role.name));
        (role, url)
    }
}

/// Asserts that `log`, as a restricted role, cannot publish either journal write.
#[cfg(feature = "postgres")]
fn refuses_journals(log: &dyn Log) {
    for kind in ["priory.journal.appended", "priory.journal.put"] {
        let write = Message::new(kind, serde_json::json!({ "trigger": "daily", "body": 1 }));
        let refused = format!("{:?}", log.publish(OUTPUT, &write).unwrap_err());
        assert!(refused.contains("row-level security"), "{kind}: {refused}");
    }
}

#[cfg(feature = "postgres")]
#[test]
fn postgres_intake_role_publishes_only_the_intakes_types_and_moves_only_its_cursor() {
    use priory_intake::log::postgres::Postgres as Log;
    let Some(store) = Postgres::new("intake_role") else {
        return;
    };
    let runner = declared(&store);
    let (_role, as_role) = store.intake_role("publishes");

    let error = Log::connect(&as_role, TIMEOUT, false).err().unwrap();
    assert!(!log::unreachable(&*error), "{error}");

    let intake = Log::connect(&as_role, TIMEOUT, true).unwrap();
    runner.publish(OUTPUT, &event(1)).unwrap();
    let first = intake.read("priory.intake", OUTPUT, 10).unwrap();
    assert_eq!(first.len(), 1);

    let labeled = Message::new("github.issues.labeled", serde_json::json!({ "n": 2 }));
    intake.publish(OUTPUT, &labeled).unwrap();
    let answer = Message::new("priory.ask.answered", serde_json::json!({ "n": 3 }));
    // Display says only "db error": Debug carries the server's message.
    let refused = format!("{:?}", intake.publish(OUTPUT, &answer).unwrap_err());
    assert!(refused.contains("row-level security"), "{refused}");
    refuses_journals(&intake);

    runner.ack("priory.runner", &first[0]).unwrap();
    let moved = format!("{:?}", intake.ack("priory.runner", &first[0]).unwrap_err());
    assert!(moved.contains("row-level security"), "{moved}");
    intake.ack("priory.intake", &first[0]).unwrap();
    let second = intake.read("priory.intake", OUTPUT, 10).unwrap();
    assert_eq!(second.len(), 1);
    intake.ack("priory.intake", &second[0]).unwrap();
    assert!(intake.read("priory.intake", OUTPUT, 10).unwrap().is_empty());

    runner.publish(OUTPUT, &answer).unwrap();
    runner.ack("priory.runner", &second[0]).unwrap();
    assert_eq!(numbers(&*runner, "priory.runner"), [3]);
}

#[cfg(feature = "postgres")]
#[test]
fn postgres_an_intake_role_from_before_debounce_refuses_its_records_and_names_the_sql_to_rerun() {
    use priory_intake::log::postgres::Postgres as Log;
    let Some(store) = Postgres::new("intake_role_old") else {
        return;
    };
    let _runner = declared(&store);
    let (role, as_role) = store.intake_role("old");
    let older = log::sql::intake_role(&role.name)
        .unwrap()
        .replace("'factory.intake.debounced', ", "");
    let mut admin = ::postgres::Client::connect(&store.url(&store.url), ::postgres::NoTls).unwrap();
    admin.batch_execute(&older).unwrap();

    let intake = Log::connect(&as_role, TIMEOUT, true).unwrap();
    let record = Message::new("factory.intake.debounced", serde_json::json!({ "n": 1 }));
    let error = intake.publish(OUTPUT, &record).unwrap_err();
    let said = priory_intake::intake::publish_error(&record.kind, &*error);
    assert!(said.contains("priory log intake-role ROLE"), "{said}");

    admin
        .batch_execute(&log::sql::intake_role(&role.name).unwrap())
        .unwrap();
    intake.publish(OUTPUT, &record).unwrap();
}

#[cfg(feature = "postgres")]
#[test]
fn postgres_an_intake_role_from_before_conflicts_refuses_them_and_the_intake_goes_on() {
    use priory_intake::intake::{publish_error, skips};
    use priory_intake::log::postgres::Postgres as Log;
    let Some(store) = Postgres::new("intake_role_conflicts") else {
        return;
    };
    let _runner = declared(&store);
    let (role, as_role) = store.intake_role("conflicts");
    let older = log::sql::intake_role(&role.name)
        .unwrap()
        .replace("'github.pull_request.conflict_ended', ", "")
        .replace("'github.pull_request.conflicted', ", "")
        .replace("'factory.intake.debounced', ", "");
    let mut admin = ::postgres::Client::connect(&store.url(&store.url), ::postgres::NoTls).unwrap();
    admin.batch_execute(&older).unwrap();
    let intake = Log::connect(&as_role, TIMEOUT, true).unwrap();
    let said = |kind: &str| {
        let message = Message::new(kind, serde_json::json!({ "n": 1 }));
        publish_error(kind, &*intake.publish(OUTPUT, &message).unwrap_err())
    };

    for kind in [
        "github.pull_request.conflicted",
        "github.pull_request.conflict_ended",
    ] {
        assert!(skips(kind, &said(kind)), "{kind}");
    }
    let debounced = "factory.intake.debounced";
    assert!(!skips(debounced, &said(debounced)));
}

#[cfg(feature = "postgres")]
#[test]
fn postgres_restricted_role_upgrades_to_never_pick_a_seq_and_cap_its_connections() {
    let Some(store) = Postgres::new("role_seq") else {
        return;
    };
    let _runner = declared(&store);
    let (role, as_role) = store.intake_role("seq");
    let mut admin = ::postgres::Client::connect(&store.url(&store.url), ::postgres::NoTls).unwrap();
    // A role made by an older version could insert into every column.
    admin
        .batch_execute(&format!(
            "GRANT INSERT ON priory_log_messages TO {0}; ALTER ROLE {0} CONNECTION LIMIT -1",
            role.name
        ))
        .unwrap();
    admin
        .batch_execute(&log::sql::intake_role(&role.name).unwrap())
        .unwrap();

    let mut intake = ::postgres::Client::connect(&as_role, ::postgres::NoTls).unwrap();
    let message = r#"{"type":"github.issues.labeled","data":{}}"#;
    let error = intake
        .execute(
            "INSERT INTO priory_log_messages (seq, output, id, published, message)
             VALUES (9223372036854775807, $1, 'far', now(), $2)",
            &[&OUTPUT, &message],
        )
        .unwrap_err();
    assert!(
        format!("{error:?}").contains("permission denied"),
        "{error:?}"
    );
    intake
        .execute(
            "INSERT INTO priory_log_messages (output, id, published, message)
             VALUES ($1, 'near', now(), $2)",
            &[&OUTPUT, &message],
        )
        .unwrap();
    let limit: i32 = admin
        .query_one(
            "SELECT rolconnlimit FROM pg_roles WHERE rolname = $1",
            &[&role.name],
        )
        .unwrap()
        .get(0);
    assert_eq!(limit, log::sql::INTAKE_CONNECTIONS as i32);
}

#[cfg(feature = "postgres")]
#[test]
fn postgres_a_connection_past_the_roles_limit_fails_the_open_instead_of_counting_as_an_outage() {
    use priory_intake::log::postgres::Postgres as Log;
    let Some(store) = Postgres::new("role_full") else {
        return;
    };
    let _runner = declared(&store);
    let (role, as_role) = store.intake_role("full");
    let mut admin = ::postgres::Client::connect(&store.url(&store.url), ::postgres::NoTls).unwrap();
    admin
        .batch_execute(&format!("ALTER ROLE {} CONNECTION LIMIT 1", role.name))
        .unwrap();
    let held = ::postgres::Client::connect(&as_role, ::postgres::NoTls).unwrap();

    let error = Log::connect(&as_role, TIMEOUT, true).err().unwrap();
    assert!(!log::unreachable(&*error), "{error}");
    assert!(format!("{error:?}").contains("53300"), "{error:?}");
    drop(held);
    // The server frees the slot once it sees the disconnect.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while Log::connect(&as_role, TIMEOUT, true).is_err() {
        assert!(std::time::Instant::now() < deadline, "the slot never freed");
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

#[cfg(feature = "postgres")]
#[test]
fn postgres_readers_skip_rows_a_restricted_role_wrote_that_do_not_parse() {
    let Some(store) = Postgres::new("poison") else {
        return;
    };
    let runner = declared(&store);
    let (_role, as_role) = store.intake_role("poison");
    runner.publish(OUTPUT, &event(1)).unwrap();
    let mut intake = ::postgres::Client::connect(&as_role, ::postgres::NoTls).unwrap();
    for (id, message) in [
        (
            "duplicate",
            r#"{"type":"priory.ask.answered","type":"github.issues.labeled","data":{}}"#,
        ),
        ("no-data", r#"{"type":"github.issues.labeled"}"#),
    ] {
        intake
            .execute(
                "INSERT INTO priory_log_messages (output, id, published, message)
                 VALUES ($1, $2, now(), $3)",
                &[&OUTPUT, &id, &message],
            )
            .unwrap();
    }
    runner.publish(OUTPUT, &event(4)).unwrap();

    let first = runner.read("priory.runner", OUTPUT, 100).unwrap();
    assert_eq!(first.len(), 1);
    runner.ack("priory.runner", &first[0]).unwrap();
    assert_eq!(numbers(&*runner, "priory.runner"), [4]);

    let one = runner.read("priory.one", OUTPUT, 1).unwrap();
    runner.ack("priory.one", &one[0]).unwrap();
    let next = runner.read("priory.one", OUTPUT, 1).unwrap();
    assert_eq!(next[0].message.data["n"], 4);

    let newest = runner.messages(OUTPUT, None, 10).unwrap();
    assert_eq!(newest.len(), 2);
}

#[cfg(feature = "postgres")]
#[test]
fn postgres_gateway_role_publishes_only_run_calls_and_moves_only_its_cursor() {
    use priory_intake::log::postgres::Postgres as Log;
    let Some(store) = Postgres::new("gateway_role") else {
        return;
    };
    let runner = declared(&store);
    let role = Role {
        url: store.url.clone(),
        name: format!("priory_gateway_{}", std::process::id()),
    };
    let mut admin = ::postgres::Client::connect(&store.url(&store.url), ::postgres::NoTls).unwrap();
    admin
        .batch_execute(&log::sql::gateway_role(&role.name).unwrap())
        .unwrap();
    admin
        .batch_execute(&format!("ALTER ROLE {} PASSWORD 'gateway'", role.name))
        .unwrap();
    let (credentials, host) = store.url.split_once('@').unwrap();
    let (scheme, _) = credentials.split_once("://").unwrap();
    let as_role = store.url(&format!("{scheme}://{}:gateway@{host}", role.name));
    let gateway = Log::connect(&as_role, TIMEOUT, true).unwrap();

    let called = Message::new("priory.run.called", serde_json::json!({ "n": 2 }));
    gateway.publish(OUTPUT, &called).unwrap();
    for refused in [
        "priory.ask.answered",
        "priory.run.granted",
        "priory.run.revoked",
        "github.issues.labeled",
    ] {
        let message = Message::new(refused, serde_json::json!({ "n": 3 }));
        let error = format!("{:?}", gateway.publish(OUTPUT, &message).unwrap_err());
        assert!(error.contains("row-level security"), "{refused}: {error}");
    }
    refuses_journals(&gateway);

    let first = gateway.read("priory.gateway", OUTPUT, 10).unwrap();
    assert_eq!(first.len(), 1);
    let moved = format!("{:?}", gateway.ack("priory.intake", &first[0]).unwrap_err());
    assert!(moved.contains("row-level security"), "{moved}");
    gateway.ack("priory.gateway", &first[0]).unwrap();
    assert!(
        gateway
            .read("priory.gateway", OUTPUT, 10)
            .unwrap()
            .is_empty()
    );
    assert_eq!(numbers(&*runner, "priory.runner"), [2]);
}

/// Publishes an event, three journal messages and an event; reader `fast` reads them all, and
/// `slow` the first three. Returns their seqs.
fn compactable(log: &dyn Log) -> Vec<Seq> {
    let journal = |kind: &str| Message::new(kind, serde_json::json!({ "trigger": "daily" }));
    let seqs: Vec<Seq> = [
        event(1),
        journal("priory.journal.appended"),
        journal("priory.journal.put"),
        journal("priory.journal.pruned"),
        event(2),
    ]
    .iter()
    .map(|message| log.publish(OUTPUT, message).unwrap())
    .collect();
    for (reader, read) in [("fast", 5), ("slow", 3)] {
        for delivery in log.read(reader, OUTPUT, read).unwrap() {
            log.ack(reader, &delivery).unwrap();
        }
    }
    seqs
}

/// A compaction deletes the listed journal messages that every cursor passed, and nothing else.
fn compact_deletes_only_listed_journal_messages_below_every_cursor(
    store: &dyn Store,
    compact: &dyn log::Compact,
) {
    let log = declared(store);
    let seqs = compactable(&*log);
    let mut cursors: Vec<Seq> = compact
        .cursors(OUTPUT)
        .unwrap()
        .into_iter()
        .map(|(_, seq)| seq)
        .collect();
    cursors.sort();
    assert_eq!(cursors, [seqs[2], seqs[4]]);
    // The event is no journal message, and `slow` has not read the prune.
    let listed = [seqs[0], seqs[1], seqs[3]];
    assert_eq!(compact.delete_journal(OUTPUT, &listed).unwrap(), 1);
    let left: Vec<Seq> = log
        .messages(OUTPUT, None, 10)
        .unwrap()
        .iter()
        .rev()
        .map(|stored| stored.seq)
        .collect();
    assert_eq!(left, [seqs[0], seqs[2], seqs[3], seqs[4]]);
}

#[test]
fn herdr_compact_deletes_only_listed_journal_messages_below_every_cursor() {
    let store = Herdr::new("compact");
    let file = log::compact::HerdrBus(store.0.join("bus.db"));
    compact_deletes_only_listed_journal_messages_below_every_cursor(&store, &file);
}

#[test]
fn herdr_compact_counts_a_tap_as_a_reader() {
    let store = Herdr::new("compact-tap");
    let bus = Bus::open(&store.0.join("bus.db")).unwrap();
    bus.connect("tap", herdr_bus::TAP, herdr_bus::Start::Beginning)
        .unwrap();
    let log = declared(&store);
    let seqs = compactable(&*log);
    let file = log::compact::HerdrBus(store.0.join("bus.db"));
    assert_eq!(file.delete_journal(OUTPUT, &seqs).unwrap(), 0);
}

#[test]
fn herdr_compact_names_a_consumer_without_its_bus_id_even_from_another_bus() {
    let store = Herdr::new("compact-names");
    let path = store.0.join("bus.db");
    let log = declared(&store);
    let seqs = compactable(&*log);
    drop(log);
    let sql = rusqlite::Connection::open(&path).unwrap();
    sql.execute(
        "INSERT INTO connections (consumer, output, cursor, created)
         VALUES ('priory.b@00000000-0000-0000-0000-000000000000', ?1, ?2, '2026-11-28T00:00:00Z')",
        rusqlite::params![OUTPUT, seqs[1].0],
    )
    .unwrap();
    let mut cursors = log::compact::HerdrBus(path).cursors(OUTPUT).unwrap();
    cursors.sort();
    let names: Vec<&str> = cursors.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["fast", "priory.b", "slow"]);
}

#[cfg(feature = "postgres")]
#[test]
fn postgres_compact_deletes_only_listed_journal_messages_below_every_cursor() {
    let Some(store) = Postgres::new("compact") else {
        return;
    };
    let url = store.url(&store.url);
    let compact = priory_intake::log::postgres::Postgres::connect(&url, TIMEOUT, false).unwrap();
    compact_deletes_only_listed_journal_messages_below_every_cursor(&store, &compact);
}

#[cfg(feature = "postgres")]
impl Postgres {
    /// Runs the SQL `sql` makes for role `name`, suffixed with this process's id, in this test's
    /// schema, and returns the role and a URL that connects as it.
    fn role(
        &self,
        name: &str,
        sql: fn(&str) -> std::result::Result<String, String>,
    ) -> (Role, String) {
        let role = Role {
            url: self.url.clone(),
            name: format!("{name}_{}", std::process::id()),
        };
        let sql = sql(&role.name).unwrap();
        let mut admin =
            ::postgres::Client::connect(&self.url(&self.url), ::postgres::NoTls).unwrap();
        admin.batch_execute(&sql).unwrap();
        admin
            .batch_execute(&format!("ALTER ROLE {} PASSWORD 'role'", role.name))
            .unwrap();
        let (credentials, host) = self.url.split_once('@').unwrap();
        let (scheme, _) = credentials.split_once("://").unwrap();
        let url = self.url(&format!("{scheme}://{}:role@{host}", role.name));
        (role, url)
    }
}

#[cfg(feature = "postgres")]
#[test]
fn postgres_compact_role_deletes_journal_messages_only_and_the_intake_and_gateway_cannot_delete() {
    let Some(store) = Postgres::new("compact_role") else {
        return;
    };
    let runner = declared(&store);
    let seqs = compactable(&*runner);
    let roles = [
        store.role("priory_compactor", log::sql::compact_role),
        store.role("priory_deleting_intake", log::sql::intake_role),
        store.role("priory_deleting_gateway", log::sql::gateway_role),
    ];
    let delete = |url: &str, seq: Seq| {
        let mut client = ::postgres::Client::connect(url, ::postgres::NoTls).unwrap();
        client.execute("DELETE FROM priory_log_messages WHERE seq = $1", &[&seq.0])
    };
    let compactor = &roles[0].1;
    assert_eq!(delete(compactor, seqs[0]).unwrap(), 0, "an event stays");
    for (_, as_role) in &roles[1..] {
        let refused = format!("{:?}", delete(as_role, seqs[1]).unwrap_err());
        assert!(refused.contains("permission denied"), "{refused}");
    }
    assert_eq!(delete(compactor, seqs[1]).unwrap(), 1);

    let compact =
        priory_intake::log::postgres::Postgres::connect(compactor, TIMEOUT, true).unwrap();
    assert_eq!(compact.cursors(OUTPUT).unwrap().len(), 2);
    assert_eq!(compact.delete_journal(OUTPUT, &seqs).unwrap(), 1);
    let published = format!("{:?}", compact.publish(OUTPUT, &event(3)).unwrap_err());
    assert!(published.contains("permission denied"), "{published}");
    assert_eq!(runner.messages(OUTPUT, None, 10).unwrap().len(), 3);
}
