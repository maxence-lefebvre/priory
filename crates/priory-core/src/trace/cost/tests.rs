use crate::trace::{Handled, Trace, handled};
use herdr_bus::Message;
use rusqlite::Connection;
use serde_json::json;

fn factory() -> priory_factory::factory::Factory {
    let dir = std::env::temp_dir().join(format!("priory-cost-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("factory.toml"), "name = \"costs\"\n").unwrap();
    let (factory, problems) = priory_factory::factory::load(&dir);
    assert!(problems.is_empty(), "{problems:?}");
    std::fs::remove_dir_all(dir).unwrap();
    factory
}

/// A handler call on run 1 of task `cli:7`, recorded by a daemon that is `runner`, if any.
fn handler_call(db: &mut Connection, runner: Option<&str>) {
    db.execute_batch(
        "INSERT INTO tasks (id, key, workflow, step, state, trigger, source, repo, lane)
           VALUES (1, 'cli:7', 'implement', 'build', 'running', 'cli', '', 'owner/name', 'oss');
         INSERT INTO runs (id, task, step, tmux, session) VALUES (1, 1, 'build', 'priory-1', 's');",
    )
    .unwrap();
    let factory = factory();
    let trace = Trace {
        factory: &factory,
        revision: None,
        machine: Some("desk".to_owned()),
        runner: runner.map(str::to_owned),
        usage: |_, _| None,
    };
    let tx = db.transaction().unwrap();
    let call = Handled {
        run: 1,
        action: "nudge",
        text: "go on",
        model: "m1",
        tokens: Some(json!({ "input": 10, "output": 2, "cache_read": 0, "cache_write": 0 })),
        cost_usd: None,
    };
    handled(&tx, &trace, &call).unwrap();
    tx.commit().unwrap();
}

fn sent(db: &Connection) -> Vec<Message> {
    db.prepare("SELECT message FROM sends ORDER BY id")
        .unwrap()
        .query_map([], |row| row.get::<_, String>(0))
        .unwrap()
        .map(|message| serde_json::from_str(&message.unwrap()).unwrap())
        .collect()
}

#[test]
fn a_priced_record_on_a_runner_queues_one_cost_message_under_the_records_id() {
    let mut db = crate::state::memory();

    handler_call(&mut db, Some("a"));

    let (id, time): (String, String) = db
        .query_row("SELECT id, time FROM trace", [], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .unwrap();
    let sent = sent(&db);
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].kind, "priory.step.cost");
    assert_eq!(sent[0].id.to_string(), id);
    assert_eq!(
        sent[0].data,
        json!({
            "runner": "a", "type": "factory.handler.called", "time": time, "key": "cli:7",
            "workflow": "implement", "step": "build", "agent": "handler", "model": "m1",
            "machine": "desk", "repo": "owner/name", "lane": "oss",
            "tokens": { "input": 10, "output": 2, "cache_read": 0, "cache_write": 0 },
        })
    );
}

#[test]
fn a_factory_with_no_runner_files_sends_no_cost() {
    let mut db = crate::state::memory();

    handler_call(&mut db, None);

    let records: i64 = db
        .query_row("SELECT count(*) FROM trace", [], |row| row.get(0))
        .unwrap();
    assert_eq!((records, sent(&db).len()), (1, 0));
}
