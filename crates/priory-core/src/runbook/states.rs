//! The runbook fold on whole states: an older build's ignored messages, ids that never collide, and
//! runbooks that belong to no batch.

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
        "SELECT json_array(batch, id, pull_request) FROM runbook_pull_requests ORDER BY batch, id",
        "SELECT json_array(key, title, issue, task, by, opened, closed, closed_by, reason)
         FROM runbooks ORDER BY key",
        "SELECT json_array(key, runner) FROM runbook_holders ORDER BY key",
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

/// As a build before runbooks leaves a state that read `log`, once migrated: each message
/// `ignored`, no row, and the mark at 0.
fn as_an_older_build_left_it(db: &Connection) {
    db.execute_batch(
        "UPDATE inbox SET outcome = 'ignored' WHERE type LIKE 'priory.runbook.%';
         DELETE FROM runbook_steps; DELETE FROM runbook_gates; DELETE FROM runbook_notes;
         DELETE FROM runbook_orders; UPDATE runbook_backfill SET until = 0;",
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
        crate::runners::view(&mut db, None, message, "v", &folder.trace(None)).unwrap();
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

const RUNBOOK: &str = "runbook:invoice-review";

/// A message by ana on the standalone runbook `RUNBOOK`, from runner `a`.
fn on_runbook(kind: &str, mut data: Value) -> Message {
    data["runbook"] = json!(RUNBOOK);
    data["by"] = json!("ana");
    data["runner"] = json!("a");
    Message::new(kind, data).subject(RUNBOOK)
}

/// A standalone runbook opened with two steps, then a third added, the first done, and a close.
fn standalone() -> Vec<Message> {
    let opened = on_runbook(
        "priory.runbook.opened",
        json!({ "title": "Review the invoice API", "issue": "linear:ENG-412",
                "steps": [step("Run the backfill"), step("Turn the flag on")] }),
    );
    let first = format!("{}-1", minted("s", opened.id));
    vec![
        opened,
        on_runbook("priory.runbook.step", step("Watch the error rate")),
        on_runbook("priory.runbook.done", json!({ "step": first })),
        on_runbook("priory.runbook.closed", json!({ "reason": "shipped" })),
    ]
}

fn ids(db: &Connection) -> Vec<String> {
    crate::runbook::show(db, RUNBOOK).unwrap()["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|step| step["id"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn a_standalone_runbook_folds_to_the_same_steps_and_ids_on_a_runner_and_a_view_only_machine() {
    let folder = Folder::new();
    let log = standalone();
    let open = &log[..3];
    let on_runner = runner(&folder, open);
    let on_view = view_only(&folder, open);

    assert_eq!(outcomes(&on_runner), ["noted", "noted", "noted"]);
    assert_eq!(tables(&on_runner), tables(&on_view));
    let opened = minted("s", log[0].id);
    let expected = [
        format!("{opened}-1"),
        format!("{opened}-2"),
        minted("s", log[1].id),
    ];
    assert_eq!(ids(&on_view), expected);
    let listed = crate::runbook::list(&on_view).unwrap();
    assert_eq!(
        (
            &listed["runbooks"][0]["runbook"]["key"],
            &listed["runbooks"][0]["runbook"]["issue"],
            &listed["runbooks"][0]["done"],
            &listed["runbooks"][0]["total"],
        ),
        (
            &json!(RUNBOOK),
            &json!("linear:ENG-412"),
            &json!(1),
            &json!(3)
        )
    );

    let closed = view_only(&folder, &log);
    assert_eq!(
        crate::runbook::list(&closed).unwrap()["runbooks"],
        json!([])
    );
    assert_eq!(
        crate::runbook::show(&closed, RUNBOOK).unwrap()["runbook"]["reason"],
        "shipped"
    );
}

#[test]
fn a_batch_keyed_open_and_writes_to_a_closed_or_unknown_runbook_are_refused_and_a_reopen_keeps_steps()
 {
    let folder = Folder::new();
    let mut log = vec![
        said("priory.runbook.opened", json!({ "title": "A batch's" })),
        on_runbook("priory.runbook.step", step("Too early")),
    ];
    log.extend(standalone());
    log.push(on_runbook("priory.runbook.step", step("Too late")));
    log.push(on_runbook("priory.runbook.closed", json!({})));
    log.push(on_runbook(
        "priory.runbook.opened",
        json!({ "title": "Review it again", "known": true, "steps": [step("Ignored on a reopen")] }),
    ));
    log.push(on_runbook("priory.runbook.step", step("After the reopen")));
    let db = runner(&folder, &log);

    assert_eq!(
        outcomes(&db),
        [
            "refused", "refused", "noted", "noted", "noted", "noted", "refused", "refused",
            "noted", "noted"
        ]
    );
    let shown = crate::runbook::show(&db, RUNBOOK).unwrap();
    let titles: Vec<&str> = shown["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|step| step["title"].as_str().unwrap())
        .collect();
    assert_eq!(
        titles,
        [
            "Run the backfill",
            "Turn the flag on",
            "Watch the error rate",
            "After the reopen"
        ]
    );
    assert_eq!(
        (&shown["runbook"]["title"], &shown["runbook"]["closed"]),
        (&json!("Review it again"), &Value::Null)
    );
}

#[test]
fn a_state_whose_older_build_ignored_the_open_and_refused_the_writes_matches_after_its_first_start()
{
    let folder = Folder::new();
    let log = standalone();
    let current = runner(&folder, &log[..3]);
    let mut upgraded = runner(&folder, &log[..3]);
    let mut viewer = view_only(&folder, &log[..3]);
    for db in [&upgraded, &viewer] {
        db.execute_batch(
            "UPDATE inbox SET outcome = 'ignored' WHERE type = 'priory.runbook.opened';
             UPDATE inbox SET outcome = 'refused' WHERE type IN ('priory.runbook.step', 'priory.runbook.done');
             DELETE FROM runbooks; DELETE FROM runbook_steps; DELETE FROM runbook_orders;
             UPDATE runbook_backfill SET until = 0;",
        )
        .unwrap();
    }

    fold::replay(&mut upgraded, &folder.factory).unwrap();
    crate::runners::replay_ignored(&mut viewer, "v", &folder.factory).unwrap();

    assert_eq!(tables(&upgraded), tables(&current));
    assert_eq!(ids(&viewer), ids(&current));
    // A second start replays nothing: a write refused after the first stays refused.
    upgraded
        .execute(
            "UPDATE inbox SET outcome = 'refused' WHERE type = 'priory.runbook.done'",
            [],
        )
        .unwrap();
    fold::replay(&mut upgraded, &folder.factory).unwrap();
    assert_eq!(outcomes(&upgraded), ["noted", "noted", "refused"]);
}

#[test]
fn a_rollback_s_refused_writes_apply_on_the_next_upgrade_as_on_a_machine_that_never_rolled_back() {
    let folder = Folder::new();
    let log = standalone();
    let current = runner(&folder, &log[..3]);
    let mut rolled = runner(&folder, &log[..1]);
    fold::replay(&mut rolled, &folder.factory).unwrap();
    // The release before 222 opens the file and refuses the add and the done: they name no batch.
    for message in &log[1..3] {
        let tx = rolled.transaction().unwrap();
        crate::state::record(&tx, message, None, "refused", None).unwrap();
        tx.commit().unwrap();
    }

    fold::replay(&mut rolled, &folder.factory).unwrap();

    assert_eq!(tables(&rolled), tables(&current));
    let mark: i64 = rolled
        .query_row("SELECT until FROM runbook_backfill", [], |row| row.get(0))
        .unwrap();
    let last: i64 = rolled
        .query_row("SELECT max(seq) FROM inbox", [], |row| row.get(0))
        .unwrap();
    assert_eq!(mark, last);
}

#[test]
fn a_second_open_of_a_taken_key_is_refused_and_a_known_open_of_a_new_key_too() {
    let folder = Folder::new();
    let log = [
        on_runbook(
            "priory.runbook.opened",
            json!({ "title": "Review", "issue": "linear:ENG-1" }),
        ),
        on_runbook(
            "priory.runbook.opened",
            json!({ "title": "Review", "issue": "linear:ENG-2" }),
        ),
        on_runbook(
            "priory.runbook.opened",
            json!({ "title": "Review it", "known": true }),
        ),
    ];
    let mut other = on_runbook(
        "priory.runbook.opened",
        json!({ "title": "Other", "known": true }),
    );
    other.data["runbook"] = json!("runbook:other");
    let db = runner(&folder, &[&log[..], &[other]].concat());

    assert_eq!(outcomes(&db), ["noted", "refused", "noted", "refused"]);
    let shown = crate::runbook::show(&db, RUNBOOK).unwrap();
    assert_eq!(
        (&shown["runbook"]["title"], &shown["runbook"]["issue"]),
        (&json!("Review it"), &json!("linear:ENG-1"))
    );
}

#[test]
fn a_gate_on_a_step_a_standalone_runbook_lacks_is_refused_and_an_add_after_one_goes_last() {
    let folder = Folder::new();
    let log = standalone();
    let first = format!("{}-1", minted("s", log[0].id));
    let writes = [
        on_runbook(
            "priory.runbook.gate",
            json!({ "step": first, "after": "e1", "moment": "start" }),
        ),
        on_runbook(
            "priory.runbook.step",
            json!({ "kind": "apply", "title": "Last", "after": "e9" }),
        ),
    ];
    let db = runner(&folder, &[&log[..1], &writes[..]].concat());

    assert_eq!(outcomes(&db), ["noted", "refused", "noted"]);
    assert_eq!(fold::order(&db, RUNBOOK).unwrap().len(), 3);
    assert_eq!(ids(&db).len(), 3);
}

#[test]
fn a_pull_request_step_a_release_before_223_refused_applies_on_the_next_start() {
    let folder = Folder::new();
    let mut log = standalone()[..1].to_vec();
    log.push(on_runbook(
        "priory.runbook.step",
        json!({ "kind": "pull_request", "pull_request": "github:acme/shop#7" }),
    ));
    let current = runner(&folder, &log);
    let mut older = runner(&folder, &log[..1]);
    fold::replay(&mut older, &folder.factory).unwrap();
    // A rollback to fold 1 refuses the step and moves the mark past it.
    as_folded_by(1, &mut older, &log[1..], &[true]);

    fold::replay(&mut older, &folder.factory).unwrap();

    assert_eq!(tables(&older), tables(&current));
    assert_eq!(outcomes(&older), ["noted", "noted"]);
}

#[test]
fn a_batch_s_runbook_rebuilt_after_a_rollback_keeps_its_gates_and_order_on_stack_steps() {
    let folder = Folder::new();
    let first = said("priory.runbook.step", step("Apply the quota table"));
    let x = minted("s", first.id);
    let log = vec![
        first,
        said(
            "priory.runbook.gate",
            json!({ "step": "e2", "after": x, "moment": "merge" }),
        ),
        said("priory.runbook.order", json!({ "steps": ["e1", x, "e2"] })),
        said("priory.runbook.note", json!({ "text": "In the morning." })),
    ];
    let current = runner(&folder, &log);
    let mut rolled = runner(&folder, &log[..2]);
    fold::replay(&mut rolled, &folder.factory).unwrap();
    // An older release refuses the order and the note: the rebuild folds every message again.
    for message in &log[2..] {
        let tx = rolled.transaction().unwrap();
        crate::state::record(&tx, message, None, "refused", None).unwrap();
        tx.commit().unwrap();
    }

    fold::replay(&mut rolled, &folder.factory).unwrap();

    assert_eq!(tables(&rolled), tables(&current));
}

/// Records `log` as a release of fold version `fold` leaves it after it started: each message
/// `refused` where `refused` says so, else `noted`, the mark past them and its fold version. It
/// writes no rows, since a rebuild deletes the runbook's rows first.
fn as_folded_by(fold: i64, db: &mut Connection, log: &[Message], refused: &[bool]) {
    let tx = db.transaction().unwrap();
    for (message, refused) in log.iter().zip(refused) {
        let outcome = if *refused { "refused" } else { "noted" };
        let seq = crate::state::record(&tx, message, None, outcome, None).unwrap();
        tx.execute(
            "UPDATE runbook_backfill SET until = ?1, fold = ?2",
            [seq, fold],
        )
        .unwrap();
    }
    tx.commit().unwrap();
}

#[test]
fn a_runbook_a_fold_1_release_folded_around_pull_request_steps_matches_after_the_upgrade() {
    let folder = Folder::new();
    let pull = |number: i64| json!({ "kind": "pull_request", "pull_request": format!("github:acme/shop#{number}") });
    let id = |message: &Message| minted("s", message.id);
    let open = || {
        on_runbook(
            "priory.runbook.opened",
            json!({ "title": "T", "steps": [step("Backfill")] }),
        )
    };
    // Opened with a pull request step, which fold 1 refuses, so it refuses every write after.
    let a = on_runbook(
        "priory.runbook.opened",
        json!({ "title": "T", "steps": [pull(7), step("Backfill")] }),
    );
    let opened_with_a_pull = vec![
        a.clone(),
        on_runbook(
            "priory.runbook.done",
            json!({ "step": format!("{}-1", id(&a)) }),
        ),
        on_runbook("priory.runbook.step", step("Added later")),
        on_runbook("priory.runbook.note", json!({ "text": "n" })),
        on_runbook("priory.runbook.closed", json!({})),
    ];
    let added = on_runbook("priory.runbook.step", pull(8));
    let added_then_removed = vec![
        open(),
        added.clone(),
        on_runbook(
            "priory.runbook.step",
            json!({ "step": id(&added), "remove": true }),
        ),
    ];
    let b = open();
    let moved = on_runbook("priory.runbook.step", pull(9));
    let added_then_moved_first = vec![
        b.clone(),
        moved.clone(),
        on_runbook(
            "priory.runbook.order",
            json!({ "steps": [id(&moved), format!("{}-1", id(&b))] }),
        ),
    ];
    let c = open();
    let first = format!("{}-1", id(&c));
    let mut to_pull = pull(10);
    to_pull["step"] = json!(first);
    let mut back = step("Final title");
    back["step"] = json!(first);
    let edited_to_a_pull_and_back = vec![
        c,
        on_runbook("priory.runbook.step", to_pull),
        on_runbook("priory.runbook.step", back),
    ];
    for (log, refused) in [
        (opened_with_a_pull, vec![true, true, true, true, true]),
        (added_then_removed, vec![false, true, true]),
        (added_then_moved_first, vec![false, true, false]),
        (edited_to_a_pull_and_back, vec![false, true, false]),
    ] {
        let current = runner(&folder, &log);
        let mut upgraded = crate::state::memory();
        crate::runners::name(&upgraded, Some("b"), false).unwrap();
        as_folded_by(1, &mut upgraded, &log, &refused);

        fold::replay(&mut upgraded, &folder.factory).unwrap();

        assert_eq!(tables(&upgraded), tables(&current), "{refused:?}");
    }
}

#[test]
fn a_rebuild_keeps_the_writes_of_a_runner_whose_file_left_since() {
    let folder = Folder::new();
    for log in [writes(), standalone()[..3].to_vec()] {
        let mut db = runner(&folder, &log);
        let before = tables(&db);
        let file = folder.dir.join("runners/a.toml");
        std::fs::remove_file(&file).unwrap();
        let (later, problems) = priory_factory::factory::load(&folder.dir);
        assert!(problems.is_empty(), "{problems:?}");
        db.execute("UPDATE runbook_backfill SET until = 0, fold = 0", [])
            .unwrap();

        fold::replay(&mut db, &later).unwrap();

        assert_eq!(tables(&db), before);
        std::fs::write(file, "platform = { os = \"linux\" }\n").unwrap();
    }
}

/// A log of 40 runbook messages over two standalone runbooks and `BATCH`, valid and invalid
/// writes mixed, from runners `a`, `b` and one with no file, drawn from `seed`.
fn random_log(seed: u64) -> Vec<Message> {
    let mut x = seed;
    let mut draw = move |n: usize| {
        x = x
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((x >> 33) as usize) % n
    };
    let keys = ["runbook:one", "runbook:two", BATCH];
    let mut steps: Vec<Vec<String>> = vec![vec![], vec![], vec!["e1".into(), "e2".into()]];
    let mut notes: Vec<Vec<String>> = vec![vec![], vec![], vec![]];
    let mut log = vec![];
    for n in 0..40 {
        let k = draw(3);
        let pick = |of: &[String], draw: &mut dyn FnMut(usize) -> usize| {
            if of.is_empty() || draw(12) == 0 {
                "sdead00".to_owned()
            } else {
                of[draw(of.len())].clone()
            }
        };
        let new_step = |draw: &mut dyn FnMut(usize) -> usize| {
            if draw(3) == 0 {
                json!({ "kind": "pull_request", "pull_request": format!("github:acme/shop#{}", 1 + draw(9)) })
            } else {
                json!({ "kind": "command", "title": format!("Step {n}") })
            }
        };
        let (kind, mut data) = match draw(14) {
            0 | 1 => {
                let opened: Vec<Value> = (0..draw(4)).map(|_| new_step(&mut draw)).collect();
                let known = draw(2) == 0;
                (
                    "opened",
                    json!({ "title": format!("T{n}"), "steps": opened, "known": known }),
                )
            }
            2 => ("closed", json!({ "reason": "r" })),
            3..=6 => {
                let mut data = new_step(&mut draw);
                match draw(3) {
                    0 => data["after"] = Value::Null,
                    1 => data["after"] = json!(pick(&steps[k], &mut draw)),
                    _ => {}
                }
                ("step", data)
            }
            7 => {
                let mut data = new_step(&mut draw);
                data["step"] = json!(pick(&steps[k], &mut draw));
                ("step", data)
            }
            8 => (
                "step",
                json!({ "step": pick(&steps[k], &mut draw), "remove": true }),
            ),
            9 => {
                let (step, after) = (pick(&steps[k], &mut draw), pick(&steps[k], &mut draw));
                let mut data = json!({ "step": step, "after": after });
                if draw(4) == 0 {
                    data["remove"] = json!(true);
                } else {
                    data["moment"] = json!("start");
                }
                ("gate", data)
            }
            10 => ("done", json!({ "step": pick(&steps[k], &mut draw) })),
            11 => ("note", json!({ "text": format!("note {n}") })),
            12 => (
                "note",
                json!({ "note": pick(&notes[k], &mut draw), "remove": true }),
            ),
            _ => {
                let mut order = steps[k].clone();
                if order.len() > 1 {
                    let moved = order.remove(draw(order.len()));
                    order.insert(0, moved);
                }
                ("order", json!({ "steps": order }))
            }
        };
        let field = if kind == "opened" || kind == "closed" || k < 2 {
            "runbook"
        } else {
            "batch"
        };
        data[field] = json!(keys[k]);
        data["by"] = json!("ana");
        data["runner"] = json!(if draw(15) == 0 {
            "gone"
        } else {
            ["a", "b"][draw(2)]
        });
        let message = Message::new(format!("priory.runbook.{kind}"), data.clone()).subject(keys[k]);
        let id = minted("s", message.id);
        match kind {
            "opened" => {
                let count = data["steps"].as_array().unwrap().len();
                steps[k].extend((1..=count).map(|place| format!("{id}-{place}")));
            }
            "step" if data.get("step").is_none() => steps[k].push(id),
            "note" if data.get("note").is_none() => notes[k].push(minted("n", message.id)),
            _ => {}
        }
        log.push(message);
    }
    log
}

#[test]
fn any_log_an_older_build_folded_in_part_rebuilds_to_the_current_build_s_runbooks() {
    let folder = Folder::new();
    // Two states migrated once, and cleared before each log, as a migration takes about a second.
    let (mut current, mut older) = (crate::state::memory(), crate::state::memory());
    for db in [&current, &older] {
        crate::runners::name(db, Some("b"), false).unwrap();
    }
    let clear = |db: &Connection| {
        db.execute_batch(
            "DELETE FROM inbox; DELETE FROM runbooks; DELETE FROM runbook_steps;
             DELETE FROM runbook_gates; DELETE FROM runbook_notes; DELETE FROM runbook_orders;
             DELETE FROM runbook_pull_requests; DELETE FROM runbook_holders;
             UPDATE runbook_backfill SET until = 0, fold = 0;",
        )
        .unwrap();
    };
    for seed in 0..60 {
        let log = random_log(seed);
        clear(&current);
        for message in &log {
            crate::state::handle(&mut current, message, &folder.trace(Some("b")), None).unwrap();
        }
        // An older build noted fewer messages, and kept none of their rows.
        clear(&older);
        let tx = older.transaction().unwrap();
        for (at, (message, outcome)) in log.iter().zip(outcomes(&current)).enumerate() {
            let outcome = match (outcome.as_str(), (seed as usize + at) % 3) {
                ("noted", 0) => "refused",
                ("noted", 1) => "ignored",
                (outcome, _) => outcome,
            };
            crate::state::record(&tx, message, None, outcome, None).unwrap();
        }
        tx.commit().unwrap();

        fold::replay(&mut older, &folder.factory).unwrap();

        assert_eq!(tables(&older), tables(&current), "seed {seed}");
        assert_eq!(outcomes(&older), outcomes(&current), "seed {seed}");
        let changes = older.total_changes();
        fold::replay(&mut older, &folder.factory).unwrap();
        assert!(
            older.total_changes() - changes <= 1,
            "seed {seed}: a later start rebuilt again"
        );
    }
}

#[test]
fn a_runbook_whose_messages_an_older_build_noted_but_applied_in_part_is_rebuilt() {
    let folder = Folder::new();
    let log = standalone()[..3].to_vec();
    let current = runner(&folder, &log);
    // The older build noted the done and left out what it did not know: here, all of it.
    let mut older = runner(&folder, &log[..2]);
    let tx = older.transaction().unwrap();
    crate::state::record(&tx, &log[2], None, "noted", None).unwrap();
    tx.execute("UPDATE runbook_backfill SET until = 0, fold = 0", [])
        .unwrap();
    tx.commit().unwrap();

    fold::replay(&mut older, &folder.factory).unwrap();

    assert_eq!(tables(&older), tables(&current));
}

#[test]
fn a_pull_request_step_a_fold_1_release_edited_into_a_command_names_no_pull_request_after_the_upgrade()
 {
    let folder = Folder::new();
    let added = on_runbook(
        "priory.runbook.step",
        json!({ "kind": "pull_request", "pull_request": "github:acme/shop#7" }),
    );
    let mut edit = step("Run the backfill");
    edit["step"] = json!(minted("s", added.id));
    let log = vec![
        standalone().remove(0),
        added,
        on_runbook("priory.runbook.step", edit),
    ];
    let current = runner(&folder, &log);
    // After a rollback, fold 1 notes the edit and keeps the pull request it does not know of.
    let mut rolled = runner(&folder, &log);
    rolled
        .execute_batch(&format!(
            "INSERT INTO runbook_pull_requests (batch, id, pull_request)
             VALUES ('{RUNBOOK}', '{}', 'github:acme/shop#7');
             UPDATE runbook_backfill SET fold = 1;",
            minted("s", log[1].id)
        ))
        .unwrap();

    fold::replay(&mut rolled, &folder.factory).unwrap();

    assert_eq!(tables(&rolled), tables(&current));
}

#[test]
fn two_moves_made_on_one_order_both_keep_their_place() {
    let folder = Folder::new();
    let opened = on_runbook(
        "priory.runbook.opened",
        json!({ "title": "T", "steps": [step("A"), step("B"), step("C"), step("D")] }),
    );
    let [a, b, c, d] = [1, 2, 3, 4].map(|at| format!("{}-{at}", minted("s", opened.id)));
    let seen = json!([a, b, c, d]);
    // Both people saw A B C D: one moves D to the top, the other moves A after C.
    let moves = [
        on_runbook(
            "priory.runbook.order",
            json!({ "steps": seen, "step": d, "top": true }),
        ),
        on_runbook(
            "priory.runbook.order",
            json!({ "steps": seen, "step": a, "after": c }),
        ),
    ];
    let db = runner(&folder, &[&[opened][..], &moves[..]].concat());

    assert_eq!(outcomes(&db), ["noted", "noted", "noted"]);
    assert_eq!(ids(&db), [d, b, c, a]);
}

#[test]
fn a_step_done_then_undone_is_to_do_again_with_no_one_who_did_it() {
    let folder = Folder::new();
    let log = standalone();
    let first = format!("{}-1", minted("s", log[0].id));
    let undo = on_runbook(
        "priory.runbook.done",
        json!({ "step": first, "undo": true }),
    );
    let db = runner(&folder, &[&log[..3], &[undo][..]].concat());

    assert_eq!(outcomes(&db), ["noted", "noted", "noted", "noted"]);
    let shown = crate::runbook::show(&db, RUNBOOK).unwrap();
    let step = &shown["steps"][0];
    assert_eq!(
        (&step["id"], &step["status"], &step["done_by"]),
        (&json!(first), &json!("to do"), &Value::Null)
    );
}

#[test]
fn three_people_who_move_and_remove_on_one_order_all_keep_their_change() {
    let folder = Folder::new();
    let opened = on_runbook(
        "priory.runbook.opened",
        json!({ "title": "T", "steps": [step("A"), step("B"), step("C"), step("D")] }),
    );
    let [a, b, c, d] = [1, 2, 3, 4].map(|at| format!("{}-{at}", minted("s", opened.id)));
    let seen = json!([a, b, c, d]);
    // All three saw A B C D: one moves D to the top, one removes B, one moves A after C.
    let writes = [
        on_runbook(
            "priory.runbook.order",
            json!({ "steps": seen, "step": d, "top": true }),
        ),
        on_runbook("priory.runbook.step", json!({ "step": b, "remove": true })),
        on_runbook(
            "priory.runbook.order",
            json!({ "steps": seen, "step": a, "after": c }),
        ),
    ];
    let db = runner(&folder, &[&[opened][..], &writes[..]].concat());

    assert_eq!(outcomes(&db), ["noted", "noted", "noted", "noted"]);
    assert_eq!(ids(&db), [d, c, a]);
}

#[test]
fn a_move_of_or_next_to_a_removed_step_is_refused_and_leaves_the_order() {
    let folder = Folder::new();
    let opened = on_runbook(
        "priory.runbook.opened",
        json!({ "title": "T", "steps": [step("A"), step("B"), step("C")] }),
    );
    let [a, b, c] = [1, 2, 3].map(|at| format!("{}-{at}", minted("s", opened.id)));
    let seen = json!([a, b, c]);
    let writes = [
        on_runbook("priory.runbook.step", json!({ "step": b, "remove": true })),
        on_runbook(
            "priory.runbook.order",
            json!({ "steps": seen, "step": b, "top": true }),
        ),
        on_runbook(
            "priory.runbook.order",
            json!({ "steps": seen, "step": c, "before": b }),
        ),
    ];
    let db = runner(&folder, &[&[opened][..], &writes[..]].concat());

    assert_eq!(outcomes(&db), ["noted", "noted", "refused", "refused"]);
    assert_eq!(ids(&db), [a.clone(), c.clone()]);
    assert_eq!(fold::order(&db, RUNBOOK).unwrap(), [a, c]);
}

#[test]
fn a_runbook_a_fold_3_release_folded_with_moves_and_an_undo_matches_after_the_upgrade() {
    let folder = Folder::new();
    let opened = on_runbook(
        "priory.runbook.opened",
        json!({ "title": "T", "steps": [step("A"), step("B"), step("C")] }),
    );
    let [a, b, c] = [1, 2, 3].map(|at| format!("{}-{at}", minted("s", opened.id)));
    let seen = json!([a, b, c]);
    // Fold 3, the holder's release, applies `steps` and reads the undo as a done.
    let log = vec![
        opened,
        on_runbook(
            "priory.runbook.order",
            json!({ "steps": seen, "step": c, "top": true }),
        ),
        on_runbook(
            "priory.runbook.order",
            json!({ "steps": seen, "step": a, "after": b }),
        ),
        on_runbook("priory.runbook.done", json!({ "step": b })),
        on_runbook("priory.runbook.done", json!({ "step": b, "undo": true })),
    ];
    let current = runner(&folder, &log);
    let mut upgraded = crate::state::memory();
    crate::runners::name(&upgraded, Some("b"), false).unwrap();
    as_folded_by(3, &mut upgraded, &log, &[false; 5]);

    fold::replay(&mut upgraded, &folder.factory).unwrap();

    assert_eq!(ids(&current), [c, b, a]);
    assert_eq!(tables(&upgraded), tables(&current));
}

#[test]
fn a_step_an_older_build_noted_with_a_dot_repository_is_refused_and_the_next_still_applies() {
    let folder = Folder::new();
    let standalone = |kind: &str, mut data: Value| {
        data["runbook"] = json!("runbook:review");
        data["by"] = json!("ana");
        data["runner"] = json!("b");
        Message::new(kind, data).subject("runbook:review")
    };
    let pull = |resource: &str| json!({ "kind": "pull_request", "pull_request": resource });
    let log = [
        standalone("priory.runbook.opened", json!({ "title": "Review" })),
        standalone("priory.runbook.step", pull("github:../..#9")),
        standalone("priory.runbook.step", pull("github:o/n#1")),
    ];
    let mut db = runner(&folder, &log);
    assert_eq!(outcomes(&db), ["noted", "refused", "noted"]);

    db.execute_batch(
        "UPDATE inbox SET outcome = 'noted' WHERE type LIKE 'priory.runbook.%';
         UPDATE runbook_backfill SET fold = 2;",
    )
    .unwrap();
    fold::replay(&mut db, &folder.factory).unwrap();

    assert_eq!(outcomes(&db), ["noted", "refused", "noted"]);
    let pulls: Vec<String> = db
        .prepare("SELECT pull_request FROM runbook_pull_requests")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(pulls, ["github:o/n#1"]);
}
