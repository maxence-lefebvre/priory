//! A crash before a read's one acknowledgement hands the whole read again.

use super::super::test_support::{backlog, workflow};
use super::tests::Counted;
use super::*;
use herdr_bus::Message;
use serde_json::json;
use std::fs;

/// A factory of workflow `w`, whose `factory.toml` holds `toml`, in a folder named after `name`.
fn factory(name: &str, toml: &str) -> priory_factory::factory::Factory {
    let dir = std::env::temp_dir().join(format!("priory-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("workflows")).unwrap();
    fs::write(dir.join("factory.toml"), toml).unwrap();
    fs::write(dir.join("workflows/w.toml"), workflow(&["a"])).unwrap();
    let labels = ["nothing-to-do", "trivial", "persons-call"];
    let cases: String = (0..12)
        .map(|at| {
            let label = labels[at % 3];
            format!("[[cases]]\nname = \"c{at}\"\nbody = \"b{at}\"\nlabel = \"{label}\"\n\n")
        })
        .collect();
    fs::write(dir.join("triage.eval.toml"), cases).unwrap();
    let factory = priory_factory::rules::validated(&dir).unwrap();
    let _ = fs::remove_dir_all(&dir);
    factory
}

/// A task request for pull request `pull` of owner/repo, with its source.
fn requested(pull: u64) -> [Message; 2] {
    let key = format!("github:owner/repo#{pull}");
    let source = Message::new(
        priory_intake::request::REQUESTED,
        json!({ "text": "Fix it" }),
    )
    .subject(&key);
    let request = json!({ "key": key, "workflow": "w", "trigger": "cli", "source": "s" });
    [
        source,
        Message::new("factory.task.requested", request).subject(&key),
    ]
}

/// A comment from ana on pull request `pull` of owner/repo.
fn comment(pull: u64, id: u64) -> Message {
    Message::new(
        "github.pull_request.comment",
        json!({ "repo": "owner/repo", "pull_request": pull, "actor": "ana", "body": "Thanks!",
            "github_id": id, "head_branch": "priory/1", "base_branch": "main",
            "url": format!("https://github.com/owner/repo/pull/{pull}#issuecomment-{id}") }),
    )
    .subject(format!("owner/repo#{pull}"))
}

/// Requests, comments and check runs of three pull requests, interleaved.
fn mixed() -> Vec<Message> {
    let mut messages = Vec::new();
    for pull in 1..=3 {
        messages.extend(requested(pull));
        messages.push(comment(pull, 700 + pull));
        messages.push(Message::new(
            "github.check_run.completed",
            json!({ "repo": "owner/repo", "pull_request": pull, "head_sha": format!("{pull:x}"),
                "name": "test", "conclusion": "failure", "status": "completed" }),
        ));
    }
    messages.push(requested(1)[1].clone());
    messages
}

/// What the state holds that a message changes, without its clock.
fn kept(db: &Connection) -> Vec<String> {
    [
        "SELECT id, type, subject, outcome, task FROM inbox ORDER BY seq",
        "SELECT id, key, workflow, step, state FROM tasks ORDER BY id",
        "SELECT id, task, name FROM asks ORDER BY id",
        "SELECT task, resource FROM owns ORDER BY task, resource",
        "SELECT type FROM trace WHERE type = 'factory.decision.answered'",
        "SELECT count(*) FROM drained",
    ]
    .iter()
    .flat_map(|sql| {
        let mut statement = db.prepare(sql).unwrap();
        let columns = statement.column_count();
        statement
            .query_map([], |row| {
                (0..columns)
                    .map(|at| row.get::<_, rusqlite::types::Value>(at))
                    .collect::<rusqlite::Result<Vec<_>>>()
                    .map(|row| format!("{sql}: {row:?}"))
            })
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap()
    })
    .collect()
}

/// Drains `messages` on a fresh state of `factory`: when `crash` holds, the daemon stops after
/// handling `crash` of them, before the read's acknowledgement, and starts again.
fn drained(
    name: &str,
    factory: &Factory,
    messages: &[Message],
    crash: Option<usize>,
) -> Connection {
    let bus = Counted::new(backlog(name, 0));
    for message in messages {
        Log::publish(&bus.bus, OUTPUT, message).unwrap();
    }
    let trace = Trace {
        factory,
        revision: None,
        machine: None,
        runner: None,
        usage: |_, _| None,
    };
    let mut db = state::memory();
    let consumer = runners::consumer(None);
    if let Some(crash) = crash {
        bus.cut.set(true);
        let mut handled = 0;
        let stopped = drain_some(&bus, &consumer, &mut db, &trace, None, false, &mut |_| {
            handled += 1;
            match handled > crash {
                true => Err("the daemon stops".into()),
                false => Ok(()),
            }
        });
        assert!(stopped.is_err());
        bus.cut.set(false);
        assert_eq!(
            bus.acks.get(),
            0,
            "the crash came before any acknowledgement"
        );
    }
    while !drain_some(&bus, &consumer, &mut db, &trace, None, false, &mut |_| {
        Ok(())
    })
    .unwrap()
    {}
    db
}

#[test]
fn a_crash_after_any_count_of_a_reads_messages_ends_as_one_clean_drain() {
    let factory = factory("redelivered", "name = \"t\"\n");
    let messages = mixed();
    let clean = kept(&drained("redelivered-clean", &factory, &messages, None));
    assert!(
        clean.iter().any(|row| row.contains("FROM tasks")),
        "{clean:?}"
    );

    for crash in 0..=messages.len() {
        let after = kept(&drained(
            "redelivered-crash",
            &factory,
            &messages,
            Some(crash),
        ));
        assert_eq!(
            after,
            clean,
            "a crash after {crash} of {} messages",
            messages.len()
        );
    }
}

#[test]
fn a_comment_handed_again_after_a_crash_is_triaged_once() {
    let factory = factory(
        "triaged-once",
        "name = \"t\"\n\n[decisions.triage]\nrun = \"decision\"\nkey_env = \"TRIAGE_KEY\"\n\
         evaluation = \"triage.eval.toml\"\ntimeout = \"10s\"\n",
    );
    let mut messages = requested(7).to_vec();
    messages.push(comment(7, 701));

    let db = drained("triaged-once", &factory, &messages, Some(messages.len()));

    let triaged: i64 = db
        .query_row(
            "SELECT count(*) FROM trace WHERE type = 'factory.decision.answered'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(triaged, 1);
}
