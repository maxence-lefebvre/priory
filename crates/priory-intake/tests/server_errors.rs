//! What a Postgres log says when the server refuses a call, and which refusals it tries again.
//! The cases run only when `PRIORY_TEST_POSTGRES_URL` names a database.
#![cfg(feature = "postgres")]

use std::time::{Duration, Instant};

use herdr_bus::{Message, Output};
use priory_intake::log::postgres::{Postgres, client};
use priory_intake::log::{self, Log};

const OUTPUT: &str = "factory.intake";
const PASSWORD: &str = "intake-secret-7d3f";

/// A schema of its own, and an intake role on it with `PASSWORD`, both dropped when dropped.
struct Database {
    url: String,
    schema: String,
    role: String,
}

impl Database {
    /// None when `PRIORY_TEST_POSTGRES_URL` is not set: the case skips.
    fn new(test: &str) -> Option<Self> {
        let Ok(url) = std::env::var("PRIORY_TEST_POSTGRES_URL") else {
            eprintln!("skipped: PRIORY_TEST_POSTGRES_URL is not set");
            return None;
        };
        let schema = format!("priory_errors_{}_{test}", std::process::id());
        let role = format!("priory_errors_{test}_{}", std::process::id());
        let database = Database { url, schema, role };
        let mut admin = client::Client::connect(&database.url, client::NoTls).unwrap();
        admin
            .batch_execute(&format!(
                "DROP SCHEMA IF EXISTS {0} CASCADE; CREATE SCHEMA {0}",
                database.schema
            ))
            .unwrap();
        let mut admin =
            client::Client::connect(&database.in_schema(&database.url), client::NoTls).unwrap();
        admin
            .batch_execute(&log::sql::intake_role(&database.role).unwrap())
            .unwrap();
        admin
            .batch_execute(&format!(
                "ALTER ROLE {} PASSWORD '{PASSWORD}' CONNECTION LIMIT 1",
                database.role
            ))
            .unwrap();
        Some(database)
    }

    fn in_schema(&self, base: &str) -> String {
        let separator = if base.contains('?') { '&' } else { '?' };
        format!("{base}{separator}options=-csearch_path%3D{}", self.schema)
    }

    /// The URL of the intake role, which holds at most one connection.
    fn intake(&self) -> String {
        let (credentials, host) = self.url.split_once('@').unwrap();
        let (scheme, _) = credentials.split_once("://").unwrap();
        self.in_schema(&format!("{scheme}://{}:{PASSWORD}@{host}", self.role))
    }
}

impl Drop for Database {
    fn drop(&mut self) {
        if let Ok(mut admin) = client::Client::connect(&self.url, client::NoTls) {
            let _ = admin.batch_execute(&format!(
                "DROP SCHEMA {} CASCADE; DROP OWNED BY {1}; DROP ROLE IF EXISTS {1}",
                self.schema, self.role
            ));
        }
    }
}

#[test]
fn postgres_a_refused_open_names_its_sqlstate_and_message_and_not_the_password() {
    let Some(database) = Database::new("full") else {
        return;
    };
    let _held = client::Client::connect(&database.intake(), client::NoTls).unwrap();

    let error = Postgres::connect(&database.intake(), Duration::from_secs(2), true)
        .err()
        .unwrap()
        .to_string();

    assert!(error.contains("SQLSTATE 53300"), "{error}");
    assert!(error.contains("too many connections"), "{error}");
    assert!(!error.contains(PASSWORD), "{error}");
}

#[test]
fn postgres_a_refused_publish_names_its_sqlstate_and_message_and_not_the_message() {
    let Some(database) = Database::new("refused") else {
        return;
    };
    let intake = Postgres::connect(&database.intake(), Duration::from_secs(10), true).unwrap();
    intake.declare(&Output::new(OUTPUT)).unwrap();
    let marker = "payload-marker-51c2";
    let journal = Message::new("priory.journal.put", serde_json::json!({ "body": marker }));

    let error = intake.publish(OUTPUT, &journal).unwrap_err().to_string();

    assert!(error.contains("SQLSTATE 42501"), "{error}");
    assert!(error.contains("row-level security"), "{error}");
    assert!(!error.contains(marker), "{error}");
}

#[test]
fn postgres_an_open_past_the_roles_limit_succeeds_once_the_slot_frees_within_its_timeout() {
    let Some(database) = Database::new("freed") else {
        return;
    };
    let held = client::Client::connect(&database.intake(), client::NoTls).unwrap();
    let freed = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        drop(held);
    });
    let start = Instant::now();

    let opened = Postgres::connect(&database.intake(), Duration::from_secs(10), true);

    freed.join().unwrap();
    let error = opened.as_ref().err().map(ToString::to_string);
    assert!(opened.is_ok(), "after {:?}: {error:?}", start.elapsed());
    opened.unwrap().declare(&Output::new(OUTPUT)).unwrap();
}
