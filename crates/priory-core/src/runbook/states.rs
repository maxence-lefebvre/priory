//! The runbook fold on whole states: an older build's ignored messages, and ids that never collide.

use super::fold::{self, minted};
use crate::trace::Trace;
use herdr_bus::Message;
use priory_factory::factory::Factory;
use rusqlite::Connection;
use serde_json::{Value, json};
use std::path::PathBuf;
use uuid::Uuid;

const BATCH: &str = "batch:2026-11-21-1";

/// A factory of runners `a` and `b`, in a folder removed on drop.
struct Folder {
    dir: PathBuf,
    factory: Factory,
}

impl Folder {
    fn new() -> Folder {
        let dir = std::env::temp_dir().join(format!("priory-runbook-{}", Uuid::new_v4()));
        for (path, text) in [
            ("factory.toml", "name = \"runbook\"\n"),
            ("runners/a.toml", "platform = { os = \"linux\" }\n"),
            ("runners/b.toml", "platform = { os = \"linux\" }\n"),
        ] {
            let file = dir.join(path);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text).unwrap();
        }
        let (factory, problems) = priory_factory::factory::load(&dir);
        assert!(problems.is_empty(), "{problems:?}");
        Folder { dir, factory }
    }

    fn trace(&self, runner: Option<&str>) -> Trace<'_> {
        Trace {
            factory: &self.factory,
            revision: None,
            machine: None,
            runner: runner.map(str::to_owned),
            usage: |_, _| None,
        }
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// A runbook message by ana on `BATCH`, from runner `a`.
fn said(kind: &str, mut data: Value) -> Message {
    data["batch"] = json!(BATCH);
    data["by"] = json!("ana");
    data["runner"] = json!("a");
    Message::new(kind, data).subject(BATCH)
}

fn step(title: &str) -> Value {
    json!({ "kind": "apply", "title": title })
}

/// A runbook's life: adds, a gate, a done, a note, a removed step and a gate on it, a move and an
/// edit.
fn writes() -> Vec<Message> {
    let first = said("priory.runbook.step", step("Apply the quota table"));
    let x = minted("s", first.id);
    let second = said("priory.runbook.step", step("Turn the quota flag on"));
    let y = minted("s", second.id);
    let third = said("priory.runbook.step", step("Run the backfill"));
    let z = minted("s", third.id);
    vec![
        first,
        second,
        said(
            "priory.runbook.gate",
            json!({ "step": y, "after": x, "moment": "start" }),
        ),
        said(
            "priory.runbook.done",
            json!({ "step": x, "version": "v2026.11.21" }),
        ),
        said(
            "priory.runbook.note",
            json!({ "text": "Apply it in the morning." }),
        ),
        third,
        said("priory.runbook.step", json!({ "step": z, "remove": true })),
        said(
            "priory.runbook.gate",
            json!({ "step": y, "after": z, "moment": "merge" }),
        ),
        said("priory.runbook.order", json!({ "steps": [y, x] })),
        said(
            "priory.runbook.step",
            json!({ "step": y, "kind": "flag", "title": "Turn the flag on" }),
        ),
    ]
}

/// Every runbook row this state holds, and each runbook message's outcome, in a fixed order.
fn tables(db: &Connection) -> Vec<String> {
    [
        "SELECT json_array(batch, id, kind, title, environment, command, by, written, done_by,
           done_at, version) FROM runbook_steps ORDER BY batch, id",
        "SELECT json_array(batch, step, after, moment, by) FROM runbook_gates
         ORDER BY batch, step, after",
        "SELECT json_array(batch, id, text, by, written) FROM runbook_notes ORDER BY batch, id",
        "SELECT json_array(batch, steps) FROM runbook_orders ORDER BY batch",
        "SELECT json_array(id, outcome) FROM inbox WHERE type LIKE 'priory.runbook.%' ORDER BY seq",
    ]
    .iter()
    .flat_map(|sql| {
        db.prepare(sql)
            .unwrap()
            .query_map([], |row| row.get::<_, String>(0))
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap()
    })
    .collect()
}

/// As a build before runbooks leaves a state that read `log`: each message `ignored`, no row.
fn as_an_older_build_left_it(db: &Connection) {
    db.execute_batch(
        "UPDATE inbox SET outcome = 'ignored' WHERE type LIKE 'priory.runbook.%';
         DELETE FROM runbook_steps; DELETE FROM runbook_gates; DELETE FROM runbook_notes;
         DELETE FROM runbook_orders;",
    )
    .unwrap();
}

fn outcomes(db: &Connection) -> Vec<String> {
    db.prepare("SELECT outcome FROM inbox WHERE type LIKE 'priory.runbook.%' ORDER BY seq")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
}

/// A runner `b`'s state, which read `log`.
fn runner(folder: &Folder, log: &[Message]) -> Connection {
    let mut db = crate::state::memory();
    crate::runners::name(&db, Some("b"), false).unwrap();
    for message in log {
        crate::state::handle(&mut db, message, &folder.trace(Some("b")), None).unwrap();
    }
    db
}

/// A view-only machine `v`'s state, which read `log`.
fn view_only(folder: &Folder, log: &[Message]) -> Connection {
    let mut db = crate::state::memory();
    crate::runners::name(&db, Some("v"), true).unwrap();
    for message in log {
        crate::runners::view(&mut db, message, "v", &folder.trace(None)).unwrap();
    }
    db
}

#[test]
fn a_runner_whose_older_build_ignored_the_runbook_shows_the_same_runbook_after_its_first_start() {
    let folder = Folder::new();
    let log = writes();
    let current = runner(&folder, &log);
    let mut upgraded = runner(&folder, &log);
    as_an_older_build_left_it(&upgraded);

    fold::replay(&mut upgraded, &folder.factory).unwrap();

    let expected = [
        "noted", "noted", "noted", "noted", "noted", "noted", "noted", "refused", "noted", "noted",
    ];
    assert_eq!(outcomes(&current), expected);
    assert_eq!(tables(&upgraded), tables(&current));

    // A second start finds nothing left to replay, even with a row gone since.
    upgraded.execute("DELETE FROM runbook_notes", []).unwrap();
    fold::replay(&mut upgraded, &folder.factory).unwrap();
    let notes: i64 = upgraded
        .query_row("SELECT count(*) FROM runbook_notes", [], |row| row.get(0))
        .unwrap();
    assert_eq!(
        (notes, outcomes(&upgraded)),
        (0, expected.map(String::from).to_vec())
    );
}

#[test]
fn a_view_only_machine_whose_older_build_ignored_the_runbook_shows_the_same_runbook_on_start() {
    let folder = Folder::new();
    let log = writes();
    let current = view_only(&folder, &log);
    let mut upgraded = view_only(&folder, &log);
    as_an_older_build_left_it(&upgraded);

    crate::runners::replay_ignored(&mut upgraded, "v", &folder.factory).unwrap();

    assert_eq!(tables(&upgraded), tables(&current));
    let before = tables(&upgraded);
    crate::runners::replay_ignored(&mut upgraded, "v", &folder.factory).unwrap();
    assert_eq!(tables(&upgraded), before);
}

#[test]
fn a_trial_flagged_runbook_message_folds_the_same_on_a_runner_and_a_view_only_machine() {
    let folder = Folder::new();
    let mut trial = said("priory.runbook.step", step("Rotate the signing key"));
    trial.data["trial"] = json!(true);
    let log = [writes(), vec![trial]].concat();
    let mut on_runner = runner(&folder, &log);
    let mut on_view = view_only(&folder, &log);
    assert_eq!(outcomes(&on_runner).last().unwrap(), "noted");
    assert_eq!(tables(&on_runner), tables(&on_view));

    // A restart replays only what an older build ignored, which neither machine has.
    let before = tables(&on_runner);
    fold::replay(&mut on_runner, &folder.factory).unwrap();
    crate::runners::replay_ignored(&mut on_view, "v", &folder.factory).unwrap();
    assert_eq!(tables(&on_runner), before);
    assert_eq!(tables(&on_view), before);
}

#[test]
fn a_gate_on_a_removed_step_and_an_add_whose_id_exists_are_refused() {
    let folder = Folder::new();
    let log = writes();
    let db = runner(&folder, &log);
    let (x, y) = (minted("s", log[0].id), minted("s", log[1].id));
    let gates: Vec<(String, String)> = fold::gates(&db, BATCH).unwrap();
    assert_eq!(gates, [(y, x.clone())]);

    // Another add whose message id ends in the same 6 hex digits as the done step's.
    let mut twin = said("priory.runbook.step", step("Drop the old table"));
    twin.id = Uuid::from_u128(log[0].id.as_u128() ^ (1 << 100));
    let db = runner(&folder, &[log, vec![twin]].concat());

    assert_eq!(outcomes(&db).last().unwrap(), "refused");
    let kept: (String, Option<String>) = db
        .query_row(
            "SELECT title, done_by FROM runbook_steps WHERE id = ?1",
            [&x],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(
        kept,
        ("Apply the quota table".to_owned(), Some("ana".to_owned()))
    );
}
