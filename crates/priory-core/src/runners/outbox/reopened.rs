use crate::runners::tests::{Pair, Published};
use crate::runners::{CLAIMING, cleared, flush, tick};
use jiff::Timestamp;
use priory_intake::intake::TASK_HELD as HELD;

const KEY: &str = "linear:ENG-1";

/// Runner `b` holds two tasks of one key: the older task 1 is back at `ready`, generation 2, after
/// a run, and the newer task 2 ended at generation 1. Both runners read the claim as `owner` left
/// it, at `hold`.
fn reopened(owner: &str, hold: &str) -> Pair {
    let runner = [("runners/b.toml", "platform = { os = \"linux\" }\n")];
    let pair = Pair::split(&runner, &runner);
    pair.dbs[1]
        .execute_batch(&format!(
            "INSERT INTO tasks (id, key, workflow, step, state, trigger, source, generation, reason)
               VALUES (1, '{KEY}', 'implement', 's', 'ready', 'intake', 'r1', 2, '{CLAIMING}'),
                      (2, '{KEY}', 'implement', 's', 'done', 'pool', 'r2', 1, NULL);
             INSERT INTO runs (id, task, step, tmux, session, started, ended)
               VALUES (1, 1, 's', 't1', 's1', '2026-12-20T10:00:00Z', '2026-12-20T11:00:00Z'),
                      (2, 2, 's', 't2', 's2', '2026-12-22T10:00:00Z', '2026-12-23T10:00:00Z');
             INSERT INTO inbox (id, type, subject, time, data, links, outcome, task)
               VALUES ('r1', 'factory.task.requested', '{KEY}', '2026-12-20T09:00:00Z', '{{}}',
                         '[]', 'created', 1),
                      ('r2', 'factory.task.requested', '{KEY}', '2026-12-22T09:00:00Z', '{{}}',
                         '[]', 'created', 2);"
        ))
        .unwrap();
    for db in &pair.dbs {
        db.execute(
            "INSERT INTO claims (key, runner, request, won, hold, generation, published,
               published_generation) VALUES (?1, ?2, 'r2', 1, ?3, 1, ?3, 1)",
            [KEY, owner, hold],
        )
        .unwrap();
    }
    pair
}

/// One daemon pass on `b`: the start's check, the tick, then what both runners read back.
/// Returns whether task 1 may start, and how many held messages `b` published.
fn pass(pair: &mut Pair, said: &mut Option<i64>) -> (Option<bool>, usize) {
    // Admission offers only a task that waits to start.
    let cleared = match task_one(pair).0.as_str() {
        "ready" => cleared(&mut pair.dbs[1], "b", 1).unwrap(),
        _ => None,
    };
    tick(
        &mut pair.dbs[1],
        "b",
        &pair.factories[1],
        Timestamp::now(),
        said,
    )
    .unwrap();
    let published = Published::default();
    flush(&pair.dbs[1], &published).unwrap();
    let messages = published.0.into_inner();
    let sent = messages
        .iter()
        .filter(|message| message.kind == HELD)
        .count();
    for message in messages {
        pair.publish(message, 1);
    }
    (cleared, sent)
}

fn passes(pair: &mut Pair) -> Vec<(Option<bool>, usize)> {
    let mut said = None;
    (0..4).map(|_| pass(pair, &mut said)).collect()
}

fn task_one(pair: &Pair) -> (String, Option<String>) {
    pair.dbs[1]
        .query_row("SELECT state, reason FROM tasks WHERE id = 1", [], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .unwrap()
}

#[test]
fn an_older_task_left_waiting_for_its_claim_after_the_newer_task_of_its_key_ended_starts() {
    let mut pair = reopened("b", "ended");

    let passes = passes(&mut pair);

    assert_eq!(passes.last().unwrap(), &(Some(true), 0), "{passes:?}");
    assert_eq!(task_one(&pair), ("ready".to_owned(), None));
    for db in &pair.dbs {
        let claim: (String, i64) = db
            .query_row("SELECT hold, generation FROM claims", [], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .unwrap();
        assert_eq!(
            claim,
            ("kept".to_owned(), 2),
            "each runner reads task 1's claim"
        );
    }
}

#[test]
fn an_older_task_restarted_while_another_runner_holds_its_key_is_dropped_for_that_runner() {
    let mut pair = reopened("a", "kept");

    let passes = passes(&mut pair);

    assert_eq!(passes[0].0, None, "{passes:?}");
    assert_eq!(
        task_one(&pair),
        ("dropped".to_owned(), Some("owned by runner a".to_owned()))
    );
}

#[test]
fn another_machines_cancel_at_the_claims_generation_reaches_the_older_task_that_holds_the_key() {
    let mut pair = reopened("b", "kept");
    let data = serde_json::json!({ "key": KEY, "generation": 2, "act": "cancel", "by": "cli" });
    let cancel = crate::runners::asks::addressed(
        priory_intake::intake::TASK_ACTED,
        "b",
        &format!("b:{KEY}"),
        data,
        None,
    );

    pair.publish(cancel, 0);

    let replies: Vec<&serde_json::Value> = pair
        .log
        .iter()
        .filter(|message| message.kind == priory_intake::intake::TASK_APPLIED)
        .map(|message| &message.data)
        .collect();
    assert_eq!(replies.len(), 1);
    assert_ne!(replies[0]["outcome"], "refused", "{}", replies[0]);
    let states: Vec<String> = pair.dbs[1]
        .prepare("SELECT state FROM tasks ORDER BY id")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(states, ["dropped", "done"]);
}
