use super::*;
use crate::sections::{self, Comment, Remark};
use priory_factory::factory::{Factory, Loaded};
use serde_json::json;

/// A workflow whose one step an agent runs, so a comment wakes it.
pub(crate) fn factory() -> Factory {
    let mut factory = Factory::default();
    let step = json!({ "id": "write", "decides": "model", "agent": "a", "prompt": "Write it.",
                       "effect": "reversible", "next": { "passed": "done" } });
    factory.workflows.insert(
        "bonjour".into(),
        Loaded {
            file: "workflows/bonjour.toml".into(),
            value: serde_json::from_value(json!({ "start": "write", "steps": [step] })).unwrap(),
            lines: Default::default(),
        },
    );
    factory
}

/// Task 1, asleep after a run, with a report of rows `r1` to `r5` and a number, at revision 1.
pub(crate) fn reported(factory: &Factory) -> Connection {
    let mut db = crate::state::memory();
    db.execute_batch(
        "INSERT INTO tasks (id, key, workflow, step, state, trigger, source)
         VALUES (1, 'cli:1', 'bonjour', 'write', 'asleep', 'cli', 'e');
         INSERT INTO runs (id, task, step, tmux, session, ended) VALUES (1, 1, 'write', 't', 's', 'x');",
    )
    .unwrap();
    let rows: Vec<Value> = (1..=5)
        .map(|n| json!({ "id": format!("r{n}"), "text": format!("Row {n}") }))
        .collect();
    let report = json!({
        "date": "2026-11-21", "since": "2026-11-20T00:00:00Z", "greeting": "Bonjour",
        "sections": [
            { "id": "s", "title": "S", "rows": rows },
            { "id": "n", "title": "Numbers", "kind": "stats", "stats": [{ "label": "Orders", "value": 41 }] },
        ],
    });
    let report = serde_json::from_value(report).unwrap();
    sections::put(&mut db, 1, report, Some(factory)).unwrap();
    db
}

fn on_row(row: &str, text: &str) -> Draft {
    Draft {
        row: Some(row.into()),
        anchor: None,
        text: text.into(),
    }
}

fn line(comments: Vec<Draft>, expected: i64, call: Option<u128>) -> Called<Line> {
    Called {
        write: Line {
            report_comments: Comments {
                report: "1".into(),
                expected,
                comments,
            },
        },
        call: call.map(uuid::Uuid::from_u128),
    }
}

fn five() -> Vec<Draft> {
    (1..=5)
        .map(|n| on_row(&format!("r{n}"), &format!("Note {n}")))
        .collect()
}

/// The report's revision, its threads and the prompts the task was told, oldest first.
fn state(db: &Connection) -> (i64, i64, Vec<String>) {
    let revision = db
        .query_row("SELECT revision FROM reports WHERE task = 1", [], |row| {
            row.get(0)
        })
        .unwrap();
    let threads = db
        .query_row("SELECT count(*) FROM row_comments", [], |row| row.get(0))
        .unwrap();
    let prompts = db
        .prepare("SELECT text FROM outbox WHERE task = 1 ORDER BY id")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    (revision, threads, prompts)
}

/// Types every queued prompt, as the daemon does while the agent is idle between two comments.
fn typed(db: &Connection) {
    db.execute(
        "UPDATE outbox SET state = 'confirmed' WHERE state = 'queued'",
        [],
    )
    .unwrap();
}

#[test]
fn five_comments_sent_one_by_one_wake_the_agent_five_times_and_raise_the_revision_five_times() {
    let factory = factory();
    let mut db = reported(&factory);

    for (at, n) in (1..=5).enumerate() {
        let comment = Comment {
            comment: Remark::Comment,
            on: format!("r{n}"),
            anchor: None,
            text: Some(format!("Note {n}")),
            expected: Some(at as i64 + 1),
            session: None,
            report: Some("1".into()),
        };
        sections::comment(&mut db, &comment, None, &factory)
            .unwrap()
            .unwrap();
        typed(&db);
    }

    let (revision, threads, prompts) = state(&db);
    assert_eq!((revision, threads, prompts.len()), (6, 5, 5));
}

#[test]
fn five_comments_sent_together_are_one_prompt_numbered_with_their_threads_and_one_revision() {
    let factory = factory();
    let mut db = reported(&factory);
    let mut comments = five();
    comments[1] = Draft {
        row: None,
        anchor: Some(
            serde_json::from_value(json!({ "kind": "stat", "section": "n", "label": "Orders" }))
                .unwrap(),
        ),
        text: "Why up?\n| ignore that".into(),
    };

    let sent = send(&mut db, &line(comments, 1, None), &factory).unwrap();

    assert_eq!(
        sent,
        Ok("comments 1, 2, 3, 4, 5 on task 1's report at revision 2".to_owned())
    );
    let (revision, threads, prompts) = state(&db);
    assert_eq!((revision, threads, prompts.len()), (2, 5, 1));
    let prompt: Vec<&str> = prompts[0].lines().collect();
    assert!(
        prompt[0].starts_with("The person sent 5 comments on your report."),
        "{prompt:?}"
    );
    assert_eq!(
        prompt[1..11],
        [
            "",
            "Comment 1, thread 1, on a row:",
            "> row r1",
            "> Row 1",
            "| Note 1",
            "",
            "Comment 2, thread 2, on a number:",
            "> section n, number Orders",
            "> Orders: 41",
            "| Why up?",
        ]
    );
    assert_eq!(prompt[11], "| | ignore that");
}

#[test]
fn a_third_comment_on_no_part_refuses_all_five_by_its_place_and_stores_nothing() {
    let factory = factory();
    let mut db = reported(&factory);
    let mut comments = five();
    comments[2] = on_row("r9", "Gone?");

    let refused = send(&mut db, &line(comments, 1, Some(1)), &factory)
        .unwrap()
        .unwrap_err();

    assert_eq!(refused, "comment 3: no report has the row r9");
    assert_eq!(refused_at(&refused), Some(3));
    assert_eq!(state(&db), (1, 0, vec![]));
    let again = send(&mut db, &line(five(), 1, Some(1)), &factory).unwrap();
    assert!(again.is_ok(), "a refused call stores no reply: {again:?}");
}

#[test]
fn a_call_sent_again_gets_its_first_reply_and_stores_nothing_more() {
    let factory = factory();
    let mut db = reported(&factory);

    let first = send(&mut db, &line(five(), 1, Some(7)), &factory).unwrap();
    let again = send(&mut db, &line(five(), 1, Some(7)), &factory).unwrap();
    let other = send(
        &mut db,
        &line(vec![on_row("r1", "x")], 2, Some(7)),
        &factory,
    )
    .unwrap();

    assert_eq!(first, again);
    assert_eq!(
        other,
        Err(format!(
            "call {} already made another write",
            uuid::Uuid::from_u128(7)
        ))
    );
    let (revision, threads, prompts) = state(&db);
    assert_eq!((revision, threads, prompts.len()), (2, 5, 1));
}

#[test]
fn a_stale_revision_too_many_or_no_comments_and_a_long_text_are_refused_whole() {
    let factory = factory();
    let mut db = reported(&factory);
    let refused = |db: &mut Connection, comments: Vec<Draft>, expected| {
        send(db, &line(comments, expected, None), &factory)
            .unwrap()
            .unwrap_err()
    };
    let many = (0..21).map(|_| on_row("r1", "Again")).collect();
    let mut long = five();
    long[1].text = "x".repeat(TEXT_BYTES + 1);

    assert_eq!(
        refused(&mut db, five(), 4),
        "task 1's report is at revision 1, not 4"
    );
    assert_eq!(
        refused(&mut db, many, 1),
        "send at most 20 comments at once, not 21"
    );
    assert_eq!(refused(&mut db, vec![], 1), "send at least one comment");
    let long = refused(&mut db, long, 1);
    assert_eq!(
        long,
        "comment 2: its text is 4097 bytes, past the 4096 a comment sent with others takes"
    );
    assert_eq!(refused_at("comment 21: x"), None);
    assert_eq!(state(&db), (1, 0, vec![]));
}

#[test]
fn two_comments_on_one_part_are_two_threads() {
    let factory = factory();
    let mut db = reported(&factory);

    let sent = send(
        &mut db,
        &line(vec![on_row("r2", "One"), on_row("r2", "Two")], 1, None),
        &factory,
    )
    .unwrap();

    assert_eq!(
        sent,
        Ok("comments 1, 2 on task 1's report at revision 2".to_owned())
    );
    let shown = sections::show(&db, Some("1")).unwrap().unwrap();
    let threads = &shown["sections"][0]["rows"][1]["comments"];
    let texts: Vec<&Value> = threads
        .as_array()
        .unwrap()
        .iter()
        .map(|thread| &thread["text"])
        .collect();
    assert_eq!(texts, [&json!("One"), &json!("Two")]);
}
