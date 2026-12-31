use crate::runners::tests::{Pair, Published};
use crate::runners::{flush, tick};
use herdr_bus::Message;
use jiff::Timestamp;
use priory_intake::intake::TASK_HELD as HELD;
use serde_json::{Value, json};

const KEY: &str = "linear:ENG-1";

/// Runner `b` holds task 1, blocked at `implement`, which an agent runs, before `open-pr`, which
/// code runs. Both runners read the claim as `b` kept it.
fn blocked() -> Pair {
    let files = [
        ("runners/b.toml", "platform = { os = \"linux\" }\n"),
        (
            "agents/implementer/agent.md",
            "+++\ndescription = \"Implements.\"\nharness = \"claude-code\"\n+++\nWork.\n",
        ),
        (
            "workflows/build.toml",
            "start = \"implement\"\n\n[[steps]]\nid = \"implement\"\ndecides = \"model\"\n\
             agent = \"implementer\"\nprompt = \"Implement.\"\neffect = \"reversible\"\n\
             next = { passed = \"open-pr\", failed = \"stop\" }\n\n[[steps]]\nid = \"open-pr\"\n\
             decides = \"code\"\naction = \"open-pr\"\neffect = \"irreversible\"\n\
             next = { opened = \"done\", failed = \"stop\" }\n",
        ),
    ];
    let pair = Pair::split(&files, &files);
    pair.dbs[1]
        .execute_batch(&format!(
            "INSERT INTO tasks (id, key, workflow, step, state, trigger, source, generation)
               VALUES (1, '{KEY}', 'build', 'implement', 'blocked', 'intake', 'r1', 1);
             INSERT INTO runs (id, task, step, tmux, session, started, ended)
               VALUES (1, 1, 'implement', 't1', 's1', '2026-12-20T10:00:00Z',
                 '2026-12-20T11:00:00Z');"
        ))
        .unwrap();
    for db in &pair.dbs {
        db.execute(
            "INSERT INTO claims (key, runner, request, won, hold, generation, published,
               published_generation) VALUES (?1, 'b', 'r1', 1, 'kept', 1, 'kept', 1)",
            [KEY],
        )
        .unwrap();
    }
    pair
}

/// One tick on `b`, then both runners read what it published. Returns its held messages' data.
fn pass(pair: &mut Pair, said: &mut Option<i64>) -> Vec<Value> {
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
    let held = messages
        .iter()
        .filter(|message| message.kind == HELD)
        .map(|message| message.data.clone())
        .collect();
    for message in messages {
        pair.publish(message, 1);
    }
    held
}

/// The refusal runner `a` keeps for the key.
fn kept_on_a(pair: &Pair) -> Option<String> {
    pair.dbs[0]
        .query_row(
            "SELECT refusal FROM claim_say_refusals WHERE key = ?1 AND runner = 'b'",
            [KEY],
            |row| row.get(0),
        )
        .ok()
        .flatten()
}

const REFUSED: &str = "task 1 is at step open-pr, which no agent runs";

#[test]
fn a_held_says_why_a_say_is_refused_again_when_it_changes_and_an_older_held_clears_it() {
    let mut pair = blocked();
    let mut said = None;
    let first = pass(&mut pair, &mut said);
    assert_eq!(first.len(), 1, "{first:?}");
    assert_eq!(first[0]["say_refusal"], Value::Null, "{}", first[0]);
    assert_eq!(kept_on_a(&pair), None);

    pair.dbs[1]
        .execute("UPDATE tasks SET step = 'open-pr' WHERE id = 1", [])
        .unwrap();
    let moved = pass(&mut pair, &mut said);
    assert_eq!(moved.len(), 1, "{moved:?}");
    assert_eq!(moved[0]["say_refusal"], json!(REFUSED));
    assert_eq!(kept_on_a(&pair).as_deref(), Some(REFUSED));
    assert!(pass(&mut pair, &mut said).is_empty(), "nothing changed");

    // An open step ask takes the say, so the same step now offers it.
    pair.dbs[1]
        .execute(
            "INSERT INTO asks (task, step, kind, question, options)
             VALUES (1, 'open-pr', 'step', 'Open it?', '[\"yes\",\"no\"]')",
            [],
        )
        .unwrap();
    let asked = pass(&mut pair, &mut said);
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert_eq!(asked[0]["say_refusal"], Value::Null);
    assert_eq!(kept_on_a(&pair), None);

    pair.dbs[1]
        .execute("UPDATE asks SET withdrawn = 1", [])
        .unwrap();
    pass(&mut pair, &mut said);
    assert_eq!(kept_on_a(&pair).as_deref(), Some(REFUSED));
    // A release before refusals sends a held without one: its task's page keeps Say.
    let mut older = moved[0].clone();
    older.as_object_mut().unwrap().remove("say_refusal");
    pair.publish(Message::new(HELD, older), 1);
    assert_eq!(kept_on_a(&pair), None);
}
