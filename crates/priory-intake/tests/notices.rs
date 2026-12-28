//! The log's notices: a listener wakes on each message another connection adds, so a daemon reads
//! the log at once rather than at its next pass.

use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use herdr_bus::{Bus, Message, Output};
use priory_factory::factory::EventLog;
use priory_intake::log::{self, Log};

#[cfg(feature = "postgres")]
#[path = "../../priory/tests/proxy/mod.rs"]
mod proxy;

const OUTPUT: &str = "test.events";

/// Long enough for a loaded machine, and far past a listener's own delay.
const WAIT: Duration = Duration::from_secs(10);

fn event(n: u32) -> Message {
    Message::new("test.happened", serde_json::json!({ "n": n }))
}

/// A listener's wakes, as a channel.
fn wakes() -> (impl Fn() + Send + 'static, Receiver<()>) {
    let (sender, wakes) = mpsc::channel();
    let wake = move || {
        let _ = sender.send(());
    };
    (wake, wakes)
}

/// Drops the wakes already sent, such as the one after a connect.
fn settled(wakes: &Receiver<()>) {
    while wakes.recv_timeout(Duration::from_millis(500)).is_ok() {}
}

#[test]
fn herdr_two_listeners_wake_on_a_message_another_connection_adds_and_not_on_an_ack() {
    let dir = std::env::temp_dir().join(format!("priory-notices-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("bus.db");
    // The only test of this binary that reads the variable.
    unsafe { std::env::set_var("HERDR_BUS_DB", &path) };
    let bus = Bus::open(&path).unwrap();
    bus.declare(&Output::new(OUTPUT)).unwrap();
    let (first, first_wakes) = wakes();
    let (second, second_wakes) = wakes();
    log::listen(&EventLog::default(), first).unwrap();
    log::listen(&EventLog::default(), second).unwrap();
    settled(&first_wakes);

    Log::publish(&bus, OUTPUT, &event(1)).unwrap();

    first_wakes
        .recv_timeout(WAIT)
        .expect("the first listener woke");
    second_wakes
        .recv_timeout(WAIT)
        .expect("the second listener woke");
    for delivery in Log::read(&bus, "daemon", OUTPUT, 10).unwrap() {
        Log::ack(&bus, "daemon", &delivery).unwrap();
    }
    assert!(
        first_wakes.recv_timeout(Duration::from_secs(1)).is_err(),
        "an acknowledgement adds no message"
    );
    Log::publish(&bus, OUTPUT, &event(2)).unwrap();
    first_wakes.recv_timeout(WAIT).expect("it wakes again");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The test database, with a schema of its own for the log's tables, dropped when dropped. The
/// notices reach every listener of the database, so a test only waits for one.
#[cfg(feature = "postgres")]
struct Postgres {
    url: String,
    schema: String,
}

#[cfg(feature = "postgres")]
impl Postgres {
    /// None when `PRIORY_TEST_POSTGRES_URL` is not set: the test skips.
    fn new(test: &str) -> Option<Self> {
        let Ok(url) = std::env::var("PRIORY_TEST_POSTGRES_URL") else {
            eprintln!("skipped: PRIORY_TEST_POSTGRES_URL is not set");
            return None;
        };
        let schema = format!("priory_notices_{}_{test}", std::process::id());
        let mut client = ::postgres::Client::connect(&url, ::postgres::NoTls).unwrap();
        client
            .batch_execute(&format!(
                "DROP SCHEMA IF EXISTS {schema} CASCADE; CREATE SCHEMA {schema}"
            ))
            .unwrap();
        Some(Postgres { url, schema })
    }

    fn log(&self) -> log::postgres::Postgres {
        let separator = if self.url.contains('?') { '&' } else { '?' };
        let url = format!(
            "{}{separator}options=-csearch_path%3D{}",
            self.url, self.schema
        );
        log::postgres::Postgres::connect(&url, TIMEOUT, false).unwrap()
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
const TIMEOUT: Duration = Duration::from_secs(2);

/// One test, since every listener of the database hears every publish: a second test's
/// publishes would wake this one's listeners.
#[cfg(feature = "postgres")]
#[test]
fn postgres_two_listeners_wake_on_a_publish_and_one_cut_off_wakes_once_its_link_is_back() {
    let Some(database) = Postgres::new("listen") else {
        return;
    };
    let proxy = proxy::Proxy::new(&database.url);
    let (first, first_wakes) = wakes();
    let (second, second_wakes) = wakes();
    log::postgres::listen(&database.url, TIMEOUT, first).unwrap();
    log::postgres::listen(&proxy.url, TIMEOUT, second).unwrap();
    first_wakes.recv_timeout(WAIT).expect("a connect wakes");
    second_wakes.recv_timeout(WAIT).expect("a connect wakes");
    let log = database.log();

    log.publish(OUTPUT, &event(1)).unwrap();

    first_wakes
        .recv_timeout(WAIT)
        .expect("the first listener woke");
    second_wakes
        .recv_timeout(WAIT)
        .expect("the second listener woke");
    settled(&first_wakes);
    log.publish_all(OUTPUT, &[event(2), event(3)]).unwrap();
    first_wakes.recv_timeout(WAIT).expect("a batch wakes");

    proxy.set(proxy::Link::Cut);
    settled(&second_wakes);
    log.publish(OUTPUT, &event(4)).unwrap();
    first_wakes
        .recv_timeout(WAIT)
        .expect("the first listener still wakes");
    assert!(
        second_wakes.recv_timeout(Duration::from_secs(1)).is_err(),
        "a cut link carries no notice"
    );
    proxy.set(proxy::Link::Up);
    // Its reconnect wakes, for what the cut hid; then each publish does again.
    second_wakes.recv_timeout(WAIT).expect("the reconnect woke");
    settled(&second_wakes);
    log.publish(OUTPUT, &event(5)).unwrap();
    second_wakes
        .recv_timeout(WAIT)
        .expect("a publish after the cut woke");
}
