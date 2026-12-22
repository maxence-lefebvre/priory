//! Helpers the tests of every file of this module share.

use super::{DOCUMENT_LIMIT, JOURNAL_LIMIT, documents, entries, handle, write};
use crate::tools::Call;
use crate::trace::Trace;
use herdr_bus::Message;
use priory_factory::factory::Factory;
use priory_intake::intake::{JOURNAL_APPENDED, JOURNAL_PUT};
use rusqlite::{Connection, params};
use serde_json::{Value, json};

pub(super) const KEY: &str = "github:owner/repo#1";

/// A factory with the triggers `daily` and `cli`, which `triggers/cli.toml` makes one.
pub(super) fn factory() -> Factory {
    factory_with("plain", "")
}

/// The factory of `factory()`, with `journal` after `daily`'s keys, and the triggers `weekly`,
/// which reads `daily`, and `other`. Its folder is `name`'s.
pub(super) fn factory_with(name: &str, journal: &str) -> Factory {
    // One folder per test thread, so no test reads another's half-written files.
    let thread = format!("{:?}", std::thread::current().id()).replace(['(', ')'], "");
    let dir = std::env::temp_dir().join(format!(
        "priory-journals-{}-{name}-{thread}",
        std::process::id()
    ));
    let trigger =
        "source = \"schedule\"\nrepo = \"owner/repo\"\nat = \"07:00\"\nworkflow = \"w\"\n";
    let daily = format!("{trigger}{journal}");
    let weekly = format!("{trigger}[journal]\nreads = [\"daily\"]\n");
    for (path, text) in [
        ("factory.toml", "name = \"demo\"\n"),
        ("triggers/daily.toml", daily.as_str()),
        ("triggers/cli.toml", trigger),
        ("triggers/weekly.toml", weekly.as_str()),
        ("triggers/other.toml", trigger),
    ] {
        let file = dir.join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }
    let factory = priory_factory::factory::load(&dir).0;
    assert!(factory.triggers.contains_key("daily") && factory.triggers.contains_key("cli"));
    factory
}

pub(super) fn request(trigger: &str) -> Message {
    Message::new(
        "factory.task.requested",
        json!({ "key": KEY, "trigger": trigger, "workflow": "w" }),
    )
}

/// A message another runner wrote, as the log carries it.
pub(super) fn written(kind: &str, label: &str, body: Value) -> Message {
    let field = if kind == JOURNAL_APPENDED {
        "kind"
    } else {
        "name"
    };
    Message::new(
        kind,
        json!({ "trigger": "daily", field: label, "body": body, "task": KEY, "runner": "b" }),
    )
}

/// A body of `bytes` bytes as JSON.
pub(super) fn sized(bytes: usize) -> Value {
    json!("x".repeat(bytes - 2))
}

/// A runner whose task of `KEY`, which trigger `trigger` requested, has the live run `s`.
pub(super) fn runner(trigger: &str) -> Connection {
    let mut db = crate::state::memory();
    db.execute(
        "INSERT INTO tasks (key, workflow, step, state, band, lane, lane_derived, trigger, source, entered)
         VALUES (?1, 'w', 'work', 'running', 'now', 'l', 0, ?2, 's', 'now')",
        params![KEY, trigger],
    )
    .unwrap();
    db.execute(
        "INSERT INTO runs (task, step, tmux, session) VALUES (1, 'work', 'priory-1', 's')",
        [],
    )
    .unwrap();
    fold(&mut db, &[request(trigger)]);
    db
}

/// Reads `log` in order, as a runner's tick does.
pub(super) fn fold(db: &mut Connection, log: &[Message]) {
    for message in log {
        let tx = db.transaction().unwrap();
        if handle(&tx, message).unwrap().is_none() {
            crate::state::record(&tx, message, None, "ignored", None).unwrap();
        }
        tx.commit().unwrap();
    }
}

/// The run's `tool` call with `arguments`, and the message it queued for the log, if any.
pub(super) fn call(
    db: &mut Connection,
    factory: &Factory,
    tool: &str,
    arguments: Value,
) -> (Result<String, String>, Option<Message>) {
    let trace = Trace {
        factory,
        revision: None,
        machine: None,
        runner: Some("a".to_owned()),
        usage: |_, _| None,
    };
    let call = Call {
        tool: tool.to_owned(),
        session: "s".to_owned(),
        arguments,
    };
    let count = |db: &Connection| -> i64 {
        db.query_row("SELECT count(*) FROM sends", [], |row| row.get(0))
            .unwrap()
    };
    let before = count(db);
    let reply = write(db, &call, &trace).unwrap();
    let queued: Option<String> = (count(db) > before).then(|| {
        db.query_row(
            "SELECT message FROM sends ORDER BY rowid DESC LIMIT 1",
            [],
            |row| row.get(0),
        )
        .unwrap()
    });
    (
        reply,
        queued.map(|text| serde_json::from_str(&text).unwrap()),
    )
}

/// The message of the run's write, which must succeed.
pub(super) fn own(db: &mut Connection, factory: &Factory, tool: &str, arguments: Value) -> Message {
    let (reply, queued) = call(db, factory, tool, arguments);
    assert!(reply.is_ok(), "{reply:?}");
    queued.unwrap()
}

/// What every runner must agree on: the applied entries and documents.
pub(super) fn tables(db: &Connection) -> (Vec<String>, Vec<(String, String)>) {
    let entries = db
        .prepare("SELECT id FROM journal_entries WHERE seq IS NOT NULL ORDER BY seq")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    let documents = db
        .prepare("SELECT name, id FROM journal_documents ORDER BY name")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    (entries, documents)
}

pub(super) fn document(db: &Connection, name: &str) -> Value {
    documents(db, "daily", Some(name)).unwrap().unwrap()["body"].clone()
}

/// Puts from another runner that leave `free` bytes of the journal.
pub(super) fn filled(free: usize) -> Vec<Message> {
    let mut log: Vec<Message> = (0..31)
        .map(|n| written(JOURNAL_PUT, &format!("doc-{n}"), sized(DOCUMENT_LIMIT)))
        .collect();
    log.push(written(
        JOURNAL_PUT,
        "rest",
        sized(JOURNAL_LIMIT - 31 * DOCUMENT_LIMIT - free),
    ));
    log
}

/// The bodies of trigger `trigger`'s entries, oldest first.
pub(super) fn bodies(db: &Connection, trigger: &str) -> Vec<Value> {
    entries(db, trigger, None, None, None).unwrap().unwrap()["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["body"].clone())
        .collect()
}

pub(super) fn at(text: &str) -> jiff::Timestamp {
    text.parse().unwrap()
}

/// `message` as a writer whose factory gives its trigger `keep` publishes it.
pub(super) fn keeping(mut message: Message, keep: Value) -> Message {
    message.data["keep"] = keep;
    message
}
