//! The helpers the tests of every topic share: a home, a fake push service and the queue.

use super::keys::{keys, public_text};
use super::notices::notice;
use super::sending::{Sending, send};
use base64ct::{Base64UrlUnpadded, Encoding};
use p256::SecretKey;
use p256::elliptic_curve::Generate;
use rusqlite::{Connection, params};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// A home with a key pair, a state with one subscription and one blocked task, and `rows`
/// notifications queued for that task.
pub(super) fn setup(name: &str, rows: usize) -> (PathBuf, Connection) {
    let home = std::env::temp_dir().join(format!("priory-push-{name}-{}", std::process::id()));
    priory_runtime::runtime::remove_sealed(&home);
    keys(&home).unwrap();
    let db = crate::state::memory();
    let to = SecretKey::generate().public_key();
    db.execute(
        "INSERT INTO push_subscriptions (endpoint, p256dh, auth) VALUES (?1, ?2, ?3)",
        params![
            "https://fcm.googleapis.com/fcm/send/one",
            public_text(&to),
            Base64UrlUnpadded::encode_string(&[7; 16])
        ],
    )
    .unwrap();
    db.execute(
        "INSERT INTO tasks
           (key, workflow, step, state, band, lane, lane_derived, trigger, source, entered)
         VALUES ('cli:a', 'build', 'code', 'blocked', 'now', 'cli', 0, 'cli', 'a',
           strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))",
        [],
    )
    .unwrap();
    for _ in 0..rows {
        db.execute(
            "INSERT INTO push_queue (kind, item, state) VALUES ('alarm', 1, 'blocked')",
            [],
        )
        .unwrap();
    }
    (home, db)
}

/// A push service that answers each post with the next code, and counts the posts.
pub(super) struct Service {
    codes: RefCell<Vec<&'static str>>,
    pub(super) posts: RefCell<usize>,
}

impl Service {
    pub(super) fn new(codes: &[&'static str]) -> Self {
        Self {
            codes: RefCell::new(codes.iter().rev().copied().collect()),
            posts: RefCell::new(0),
        }
    }

    fn post(&self, _url: &str, _headers: &Path, _body: &Path) -> std::io::Result<Child> {
        *self.posts.borrow_mut() += 1;
        let code = self.codes.borrow_mut().pop().unwrap_or("201");
        Command::new("printf")
            .arg(code)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
    }
}

/// Ticks at `now` until no request is in flight.
pub(super) fn settle(
    db: &Connection,
    home: &Path,
    sending: &mut Sending,
    now: Instant,
    service: &Service,
) {
    let post = |url: &str, headers: &Path, body: &Path| service.post(url, headers, body);
    send(db, home, sending, now, &post).unwrap();
    while !sending.requests.is_empty() {
        std::thread::sleep(Duration::from_millis(5));
        send(db, home, sending, now, &post).unwrap();
    }
}

pub(super) fn queued(db: &Connection) -> Vec<i64> {
    let mut statement = db.prepare("SELECT id FROM push_queue ORDER BY id").unwrap();
    statement
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
}

/// Row `row`'s notification as JSON.
pub(super) fn read(db: &Connection, row: i64) -> serde_json::Value {
    serde_json::from_str(&notice(db, row).unwrap().unwrap()).unwrap()
}

/// The link the web view's Asks list gives the ask whose question is `question`.
pub(super) fn listed(db: &Connection, question: &str) -> String {
    let asks = crate::listing::asks(db, &[], &[]).unwrap();
    let ask = asks["asks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|ask| ask["question"] == question)
        .unwrap();
    match &ask["id"] {
        serde_json::Value::String(id) => format!("/asks/{id}"),
        id => format!("/asks/{id}"),
    }
}
