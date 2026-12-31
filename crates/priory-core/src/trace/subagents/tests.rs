use super::super::{account, begin};
use super::*;
use rusqlite::Connection;
use std::io::Write;
use std::path::PathBuf;

/// A factory that prices a 1 hour cache write of the big model at ten times its 5 minute one, and
/// leaves the small model's unset.
fn factory(dir: &Path) -> priory_factory::factory::Factory {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join("factory.toml"), "name = \"demo\"\n").unwrap();
    std::fs::write(
        dir.join("prices.toml"),
        "[claude-big-5]\ninput = 1.0\noutput = 0.0\ncache_read = 0.0\ncache_write = 1.0\n\
         cache_write_1h = 10.0\n\n[claude-small-5]\ninput = 2.0\noutput = 0.0\ncache_read = 0.0\n\
         cache_write = 2.0\n",
    )
    .unwrap();
    priory_factory::factory::load(dir).0
}

fn trace(factory: &priory_factory::factory::Factory) -> Trace<'_> {
    Trace {
        factory,
        revision: None,
        machine: None,
        runner: None,
        usage: transcript::usage,
    }
}

/// A model call that wrote `write` tokens to the cache, a tenth of them for 1 hour.
fn call(id: &str, model: &str, input: u64, write: u64) -> String {
    json!({"type": "assistant", "requestId": id, "message": {"id": id, "model": model,
        "usage": {"input_tokens": input, "output_tokens": 1, "cache_read_input_tokens": 0,
            "cache_creation_input_tokens": write, "cache_creation": {
                "ephemeral_5m_input_tokens": write - write / 10,
                "ephemeral_1h_input_tokens": write / 10}}}})
    .to_string()
        + "\n"
}

/// A side call's request line, whose model is `model`, and the line below it.
fn side_sent(n: u8, model: &str) -> String {
    let sent = json!({"uuid": format!("s{n}"), "parentUuid": null, "type": "attachment",
        "attachment": {"type": "model_call", "source": "compact", "sent": {"model": model}}});
    let below = json!({"uuid": format!("u{n}"), "parentUuid": format!("s{n}"), "type": "user"});
    format!("{sent}\n{below}\n")
}

/// The answer to the side call `side_sent(n, ..)`, with usage as `call` writes it.
fn side_came(n: u8, input: u64, write: u64) -> String {
    let turn: Value = serde_json::from_str(&call("x", "x", input, write)).unwrap();
    let came = json!({"uuid": format!("c{n}"), "parentUuid": format!("u{n}"), "type": "attachment",
        "attachment": {"type": "model_call", "source": "compact", "came": {
            "requestId": format!("r{n}"), "usage": turn["message"]["usage"]}}});
    format!("{came}\n")
}

fn append_to(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .unwrap();
    file.write_all(text.as_bytes()).unwrap();
}

/// A session transcript in a new folder, with task 1 at `implement` and its run 1.
fn session(name: &str) -> (PathBuf, PathBuf, Connection) {
    let dir = std::env::temp_dir().join(format!("priory-{name}-{}", uuid::Uuid::new_v4()));
    let main = dir.join("project/s.jsonl");
    append_to(&main, &call("m0", "claude-big-5", 1, 0));
    let db = crate::state::memory();
    db.execute_batch(
        "INSERT INTO tasks (id, key, workflow, step, state, trigger, source)
           VALUES (1, 'cli:a', 'build', 'implement', 'running', 'cli', 'a');
         INSERT INTO runs (id, task, step, tmux, session) VALUES (1, 1, 'implement', 't', 's');",
    )
    .unwrap();
    (dir, main, db)
}

fn step_tokens(db: &Connection) -> Value {
    let text: String = db
        .query_row("SELECT tokens FROM tasks WHERE id = 1", [], |row| {
            row.get(0)
        })
        .unwrap();
    serde_json::from_str(&text).unwrap()
}

fn subagent_records(db: &Connection) -> Vec<(Value, Value)> {
    db.prepare("SELECT event FROM trace WHERE type = ?1 ORDER BY seq")
        .unwrap()
        .query_map([SUBAGENT], |row| row.get::<_, String>(0))
        .unwrap()
        .map(|event| {
            let event: Value = serde_json::from_str(&event.unwrap()).unwrap();
            (
                event["data"]["model"].clone(),
                event["data"]["tokens"].clone(),
            )
        })
        .collect()
}

#[test]
fn a_step_counts_its_runs_subagent_turns_once_and_records_another_models_apart() {
    let (dir, main, mut db) = session("subagents");
    let folder = dir.join("project/s/subagents");
    // A subagent of an earlier run of the session, which this run's step does not count.
    append_to(
        &folder.join("agent-old.jsonl"),
        &call("o1", "claude-big-5", 5000, 0),
    );
    let factory = factory(&dir.join("factory"));
    let trace = trace(&factory);
    let path = main.to_str().unwrap();
    let tx = db.transaction().unwrap();
    begin(&tx, &trace, 1, Some(path)).unwrap();
    append_to(&main, &call("m1", "claude-big-5", 10, 100));
    append_to(
        &folder.join("agent-old.jsonl"),
        &call("o2", "claude-big-5", 20, 200),
    );
    append_to(
        &folder.join("agent-a.jsonl"),
        &call("a1", "claude-big-5", 30, 300),
    );
    append_to(
        &folder.join("agent-b.jsonl"),
        &call("b1", "claude-small-5", 40, 400),
    );
    append_to(
        &folder.join("agent-b.jsonl"),
        &call("b2", "claude-small-5", 50, 500),
    );
    append_to(
        &folder.join("notes.jsonl"),
        &call("n1", "claude-big-5", 60, 600),
    );
    account(&tx, &trace, 1, None).unwrap();
    // A second read finds nothing new, so it counts nothing twice.
    account(&tx, &trace, 1, None).unwrap();
    tx.commit().unwrap();
    std::fs::remove_dir_all(&dir).unwrap();

    assert_eq!(
        step_tokens(&db),
        json!({"input": 60, "output": 3, "cache_read": 0, "cache_write": 600, "cache_write_1h": 60})
    );
    assert_eq!(
        subagent_records(&db),
        [(
            json!("claude-small-5"),
            json!({"input": 90, "output": 2, "cache_read": 0, "cache_write": 900, "cache_write_1h": 90})
        )]
    );
    // The step: 60 input, 540 5 minute writes and 60 1 hour writes at ten times the price. The
    // small model's record: 90 input and 900 writes at its one write price.
    let spent = crate::spend::spent_by_task(&db, &crate::spend::Book::new(&factory), 1).unwrap();
    let expected = (60.0 + 540.0 + 600.0 + 180.0 + 1800.0) / 1_000_000.0;
    assert!((spent - expected).abs() < 1e-12, "{spent} != {expected}");
}

#[test]
fn a_run_from_before_subagents_were_read_starts_counting_them_at_its_next_read() {
    let (dir, main, mut db) = session("subagents-upgrade");
    let folder = dir.join("project/s/subagents");
    let factory = factory(&dir.join("factory"));
    let trace = trace(&factory);
    let path = main.to_str().unwrap();
    let tx = db.transaction().unwrap();
    begin(&tx, &trace, 1, Some(path)).unwrap();
    tx.execute("DELETE FROM subagent_reads WHERE run = 1", [])
        .unwrap();
    append_to(
        &folder.join("agent-a.jsonl"),
        &call("a1", "claude-big-5", 30, 300),
    );
    append_to(&main, &call("m1", "claude-big-5", 10, 100));
    account(&tx, &trace, 1, None).unwrap();
    append_to(
        &folder.join("agent-a.jsonl"),
        &call("a2", "claude-big-5", 7, 70),
    );
    account(&tx, &trace, 1, None).unwrap();
    tx.commit().unwrap();
    std::fs::remove_dir_all(&dir).unwrap();

    assert_eq!(
        step_tokens(&db),
        json!({"input": 17, "output": 2, "cache_read": 0, "cache_write": 170, "cache_write_1h": 17})
    );
}

#[test]
fn a_step_counts_the_turns_of_its_workflows_agents_with_an_offset_for_each_file() {
    let (dir, main, mut db) = session("workflow-subagents");
    let folder = dir.join("project/s/subagents");
    let (one, two) = (folder.join("workflows/wf_1"), folder.join("workflows/wf_2"));
    // An agent of a workflow of an earlier run of the session, which this run does not count.
    append_to(
        &one.join("agent-a.jsonl"),
        &call("o1", "claude-big-5", 5000, 0),
    );
    let factory = factory(&dir.join("factory"));
    let trace = trace(&factory);
    let path = main.to_str().unwrap();
    let tx = db.transaction().unwrap();
    begin(&tx, &trace, 1, Some(path)).unwrap();
    append_to(&main, &call("m1", "claude-big-5", 10, 100));
    append_to(
        &folder.join("agent-a.jsonl"),
        &call("d1", "claude-big-5", 1, 10),
    );
    append_to(
        &one.join("agent-a.jsonl"),
        &call("a1", "claude-big-5", 20, 200),
    );
    // Another workflow's file of the same name starts at its own offset.
    append_to(
        &two.join("agent-a.jsonl"),
        &call("a2", "claude-big-5", 30, 300),
    );
    append_to(
        &two.join("agent-b.jsonl"),
        &call("b1", "claude-small-5", 40, 400),
    );
    account(&tx, &trace, 1, None).unwrap();
    append_to(
        &two.join("agent-a.jsonl"),
        &call("a3", "claude-big-5", 3, 30),
    );
    account(&tx, &trace, 1, None).unwrap();
    // A third read finds nothing new, so it counts nothing twice.
    account(&tx, &trace, 1, None).unwrap();
    let offsets: String = tx
        .query_row(
            "SELECT offsets FROM subagent_reads WHERE run = 1",
            [],
            |row| row.get(0),
        )
        .unwrap();
    tx.commit().unwrap();
    std::fs::remove_dir_all(&dir).unwrap();

    assert_eq!(
        step_tokens(&db),
        json!({"input": 64, "output": 5, "cache_read": 0, "cache_write": 640, "cache_write_1h": 64})
    );
    assert_eq!(
        subagent_records(&db),
        [(
            json!("claude-small-5"),
            json!({"input": 40, "output": 1, "cache_read": 0, "cache_write": 400, "cache_write_1h": 40})
        )]
    );
    let offsets: Value = serde_json::from_str(&offsets).unwrap();
    let keys: Vec<&String> = offsets.as_object().unwrap().keys().collect();
    assert_eq!(
        keys,
        [
            "agent-a.jsonl",
            "model-calls/",
            "workflows/",
            "workflows/wf_1/agent-a.jsonl",
            "workflows/wf_2/agent-a.jsonl",
            "workflows/wf_2/agent-b.jsonl",
        ]
    );
}

#[test]
fn a_run_from_before_workflow_agents_were_read_starts_counting_them_at_its_next_read() {
    let (dir, main, mut db) = session("workflow-subagents-upgrade");
    let folder = dir.join("project/s/subagents");
    let factory = factory(&dir.join("factory"));
    let trace = trace(&factory);
    let path = main.to_str().unwrap();
    let tx = db.transaction().unwrap();
    begin(&tx, &trace, 1, Some(path)).unwrap();
    append_to(
        &folder.join("agent-d.jsonl"),
        &call("d1", "claude-big-5", 1, 10),
    );
    append_to(
        &folder.join("workflows/wf_1/agent-a.jsonl"),
        &call("a1", "claude-big-5", 30, 300),
    );
    // The offsets a daemon from before this change saved: direct files only, with no marker.
    tx.execute(
        "UPDATE subagent_reads SET offsets = '{\"agent-d.jsonl\":0}' WHERE run = 1",
        [],
    )
    .unwrap();
    append_to(&main, &call("m1", "claude-big-5", 10, 100));
    account(&tx, &trace, 1, None).unwrap();
    append_to(
        &folder.join("workflows/wf_1/agent-a.jsonl"),
        &call("a2", "claude-big-5", 7, 70),
    );
    append_to(
        &folder.join("workflows/wf_2/agent-a.jsonl"),
        &call("a3", "claude-big-5", 2, 20),
    );
    account(&tx, &trace, 1, None).unwrap();
    tx.commit().unwrap();
    std::fs::remove_dir_all(&dir).unwrap();

    // The direct turn counts from its saved offset; the workflow turns from before the first
    // read do not; those after it do.
    assert_eq!(
        step_tokens(&db),
        json!({"input": 20, "output": 4, "cache_read": 0, "cache_write": 200, "cache_write_1h": 20})
    );
}

#[test]
fn a_step_counts_its_sessions_side_calls_once_across_reads_apart_from_its_context() {
    let (dir, main, mut db) = session("side-calls");
    let calls = dir.join("project/s/subagents/model-calls/calls.jsonl.record");
    // A side call of an earlier run of the session, which this run's step does not count.
    append_to(
        &calls,
        &(side_sent(0, "claude-big-5") + &side_came(0, 5000, 0)),
    );
    let factory = factory(&dir.join("factory"));
    let trace = trace(&factory);
    let path = main.to_str().unwrap();
    let tx = db.transaction().unwrap();
    begin(&tx, &trace, 1, Some(path)).unwrap();
    append_to(&main, &call("m1", "claude-big-5", 10, 100));
    append_to(&calls, &side_sent(1, "claude-big-5"));
    let first = account(&tx, &trace, 1, None).unwrap();
    // The answer comes after the read that saw its request.
    append_to(&calls, &side_came(1, 30, 300));
    append_to(
        &calls,
        &(side_sent(2, "claude-small-5") + &side_came(2, 40, 400)),
    );
    let second = account(&tx, &trace, 1, None).unwrap();
    account(&tx, &trace, 1, None).unwrap();
    tx.commit().unwrap();
    std::fs::remove_dir_all(&dir).unwrap();

    assert_eq!(first, (Some(111), Some("claude-big-5".to_owned())));
    assert_eq!(second, (None, None));
    assert_eq!(
        step_tokens(&db),
        json!({"input": 40, "output": 2, "cache_read": 0, "cache_write": 400, "cache_write_1h": 40})
    );
    assert_eq!(
        subagent_records(&db),
        [(
            json!("claude-small-5"),
            json!({"input": 40, "output": 1, "cache_read": 0, "cache_write": 400, "cache_write_1h": 40})
        )]
    );
}

#[test]
fn a_run_from_before_side_calls_were_read_starts_counting_them_at_its_next_read() {
    let (dir, main, mut db) = session("side-calls-upgrade");
    let calls = dir.join("project/s/subagents/model-calls/calls.jsonl.record");
    let factory = factory(&dir.join("factory"));
    let trace = trace(&factory);
    let path = main.to_str().unwrap();
    let tx = db.transaction().unwrap();
    begin(&tx, &trace, 1, Some(path)).unwrap();
    append_to(
        &calls,
        &(side_sent(1, "claude-big-5") + &side_came(1, 30, 300)),
    );
    // The offsets a daemon from before this change saved, with no side call marker.
    tx.execute(
        "UPDATE subagent_reads SET offsets = '{\"workflows/\":0}' WHERE run = 1",
        [],
    )
    .unwrap();
    append_to(&main, &call("m1", "claude-big-5", 10, 100));
    account(&tx, &trace, 1, None).unwrap();
    append_to(
        &calls,
        &(side_sent(2, "claude-big-5") + &side_came(2, 7, 70)),
    );
    account(&tx, &trace, 1, None).unwrap();
    tx.commit().unwrap();
    std::fs::remove_dir_all(&dir).unwrap();

    assert_eq!(
        step_tokens(&db),
        json!({"input": 17, "output": 2, "cache_read": 0, "cache_write": 170, "cache_write_1h": 17})
    );
}
