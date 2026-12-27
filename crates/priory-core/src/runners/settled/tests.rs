use crate::runners::tests::{COMMENTED, PULL_REQUEST, Pair, Published, TASK_REQUESTED, feedback};
use crate::runners::{flush, tick, waits};
use herdr_bus::Message;
use jiff::Timestamp;
use serde_json::{Value, json};

/// Runner `b`'s filter keeps `project=oss` tasks off it; `a` takes them.
const B_REFUSES_OSS: &str =
    "platform = { os = \"linux\" }\n\n[[filters]]\nmatch = \"!project=oss\"\n";

const POOL_TRIGGER: &str = "source = \"linear.view\"\nview = \"6b3c2f9a1d4e\"\non = \"issue.entered\"\n\
    repo = \"owner/repo\"\nworkflow = \"implement\"\nkey = \"issue.identifier\"\n";

fn oss() -> Value {
    json!({ "project": "oss" })
}

/// Runners whose factory copies match but for `extra` files on both.
fn pair(extra: &[(&str, &str)]) -> Pair {
    let trigger = feedback("");
    let mut files = vec![
        ("runners/b.toml", B_REFUSES_OSS),
        ("triggers/feedback.toml", trigger.as_str()),
    ];
    files.extend_from_slice(extra);
    Pair::split(&files, &files)
}

/// Puts on the log a task request of `key` from `trigger`, with `labels`, and returns its id.
fn request(pair: &mut Pair, key: &str, trigger: &str, source: &str, labels: Value) -> String {
    let data = json!({ "workflow": "implement", "key": key, "trigger": trigger, "source": source,
        "labels": labels });
    let message = Message::new(TASK_REQUESTED, data).subject(key);
    let id = message.id.to_string();
    pair.publish(message, 0);
    id
}

/// `a` owns task `cli:7`, which subscribed to pull request #3. `b` has no posting of it.
fn owns_the_pull_request(pair: &mut Pair) {
    request(pair, "cli:7", "cli", "", json!({}));
    assert_eq!(pair.keyed("cli:7"), [1, 0]);
    pair.dbs[0]
        .execute(
            "INSERT INTO subscriptions (task, resource) SELECT id, ?1 FROM tasks",
            [PULL_REQUEST],
        )
        .unwrap();
}

/// A comment on pull request #3, and the `project=oss` task request its trigger makes.
fn comment(pair: &mut Pair) -> String {
    let data = json!({
        "repo": "owner/name", "pull_request": 3, "head_branch": "fix", "open": true,
        "author": "sam", "commenter": "sam", "url": "https://github.com/owner/name/pull/3#c1",
    });
    let comment = Message::new(COMMENTED, data);
    let source = comment.id.to_string();
    pair.publish(comment, 0);
    request(pair, PULL_REQUEST, "feedback", &source, oss())
}

fn outcome(pair: &Pair, runner: usize, id: &str) -> String {
    pair.dbs[runner]
        .query_row("SELECT outcome FROM inbox WHERE id = ?1", [id], |row| {
            row.get(0)
        })
        .unwrap()
}

/// Runs `a`'s daemon tick and puts what it queued on the log, as its own messages.
fn tick_a(pair: &mut Pair) -> Vec<Message> {
    tick_runner(pair, 0)
}

/// Runs the daemon tick of runner `index`, `a` or `b`, and puts what it queued on the log.
fn tick_runner(pair: &mut Pair, index: usize) -> Vec<Message> {
    let me = ["a", "b"][index];
    tick(
        &mut pair.dbs[index],
        me,
        &pair.factories[index],
        Timestamp::now(),
        &mut None,
    )
    .unwrap();
    let published = Published::default();
    flush(&pair.dbs[index], &published).unwrap();
    let messages = published.0.into_inner();
    for message in messages.clone() {
        pair.publish(message, index);
    }
    messages
}

fn settles(messages: &[Message]) -> usize {
    messages
        .iter()
        .filter(|message| message.kind == "priory.request.settled")
        .count()
}

#[test]
fn a_request_coalesced_into_a_task_of_one_runner_waits_on_no_other() {
    let mut pair = pair(&[]);
    owns_the_pull_request(&mut pair);

    let id = comment(&mut pair);

    assert_eq!(outcome(&pair, 0, &id), "coalesced");
    assert_eq!(outcome(&pair, 1, &id), "elsewhere");
    assert!(!waits(&pair.dbs[1], PULL_REQUEST).unwrap());
}

#[test]
fn a_request_one_runner_pooled_waits_on_no_other_whose_factory_copy_lacks_the_pool() {
    let pooled = format!("{POOL_TRIGGER}pool = \"backlog\"\n");
    let keep_busy = "depth = 1\n\n[[pools]]\nname = \"backlog\"\nrunner = \"a\"\n";
    let trigger = feedback("");
    let a = [
        ("runners/b.toml", B_REFUSES_OSS),
        ("triggers/feedback.toml", trigger.as_str()),
        ("triggers/backlog.toml", pooled.as_str()),
        ("keep-busy.toml", keep_busy),
    ];
    let b = [
        ("runners/b.toml", B_REFUSES_OSS),
        ("triggers/feedback.toml", trigger.as_str()),
        ("triggers/backlog.toml", POOL_TRIGGER),
    ];
    let mut pair = Pair::split(&a, &b);

    let id = request(&mut pair, "linear:ENG-7", "backlog", "", oss());

    assert_eq!(outcome(&pair, 0, &id), "pooled");
    assert_eq!(outcome(&pair, 1, &id), "elsewhere");
    assert!(!waits(&pair.dbs[1], "linear:ENG-7").unwrap());
}

/// `a` drops task `cli:7` and says so: its claim ends on both runners.
fn drop_the_task(pair: &mut Pair) {
    let tx = pair.dbs[0].transaction().unwrap();
    let task: i64 = tx
        .query_row("SELECT id FROM tasks WHERE key = 'cli:7'", [], |row| {
            row.get(0)
        })
        .unwrap();
    crate::tools::cancel(&tx, task, "dropped by a person").unwrap();
    tx.commit().unwrap();
    tick_a(pair);
    for db in &pair.dbs {
        let hold: String = db
            .query_row("SELECT hold FROM claims WHERE key = 'cli:7'", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(hold, "ended");
    }
}

#[test]
fn a_new_request_after_a_claim_ended_is_claimed_again() {
    let mut pair = pair(&[]);
    owns_the_pull_request(&mut pair);
    comment(&mut pair);
    drop_the_task(&mut pair);

    let id = request(&mut pair, "cli:7", "cli", "", oss());

    assert_eq!(pair.keyed("cli:7"), [2, 0]);
    assert_eq!(outcome(&pair, 1, &id), "elsewhere");
    let active: i64 = pair.dbs[0]
        .query_row(
            "SELECT count(*) FROM tasks WHERE key = 'cli:7' AND state NOT IN ('done', 'failed', 'dropped')",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(active, 1);
}

#[test]
fn a_request_no_runner_accepts_yet_still_waits_on_every_runner() {
    let a_refuses_night = "platform = { os = \"linux\" }\n\n[[filters]]\nmatch = \"!tier=night\"\n";
    let mut pair = pair(&[("runners/a.toml", a_refuses_night)]);
    owns_the_pull_request(&mut pair);
    comment(&mut pair);

    request(
        &mut pair,
        "cli:9",
        "cli",
        "",
        json!({ "project": "oss", "tier": "night" }),
    );

    assert_eq!(
        [&pair.dbs[0], &pair.dbs[1]].map(|db| waits(db, "cli:9").unwrap()),
        [true, true]
    );
}

#[test]
fn the_first_tick_after_the_upgrade_settles_what_a_runner_served_before_once() {
    let mut pair = pair(&[]);
    owns_the_pull_request(&mut pair);
    let id = comment(&mut pair);
    // As a build before settles left it: `b` never heard that `a` served the request.
    pair.dbs[1]
        .execute(
            "UPDATE inbox SET outcome = 'unaccepted' WHERE id = ?1",
            [&id],
        )
        .unwrap();
    assert!(waits(&pair.dbs[1], PULL_REQUEST).unwrap());

    let first = tick_a(&mut pair);
    let second = tick_a(&mut pair);

    assert!(!waits(&pair.dbs[1], PULL_REQUEST).unwrap());
    assert_eq!((settles(&first), settles(&second)), (1, 0));
}

#[test]
fn a_runner_that_upgrades_last_applies_the_settles_its_older_build_ignored() {
    let mut pair = pair(&[]);
    // `b` is still on a build before settles: it has no catch-up of its own to send yet.
    pair.dbs[1]
        .execute("DELETE FROM settle_backfill", [])
        .unwrap();
    owns_the_pull_request(&mut pair);
    let before = comment(&mut pair);
    let catch_up = tick_a(&mut pair);
    let live = comment(&mut pair);
    // As that build left them: each settle `ignored`, and both requests waiting.
    pair.dbs[1]
        .execute(
            "UPDATE inbox SET outcome = 'ignored' WHERE type = 'priory.request.settled'",
            [],
        )
        .unwrap();
    for id in [&before, &live] {
        pair.dbs[1]
            .execute(
                "UPDATE inbox SET outcome = 'unaccepted' WHERE id = ?1",
                [id],
            )
            .unwrap();
    }
    assert_eq!(settles(&catch_up), 1);
    assert!(waits(&pair.dbs[1], PULL_REQUEST).unwrap());

    pair.dbs[1]
        .execute("INSERT INTO settle_backfill (pending) VALUES (1)", [])
        .unwrap();
    tick_runner(&mut pair, 1);

    assert_eq!(
        [&before, &live].map(|id| outcome(&pair, 1, id)),
        ["elsewhere", "elsewhere"]
    );
    assert!(!waits(&pair.dbs[1], PULL_REQUEST).unwrap());
}

/// A view-only machine, `v`, that read every message on the pair's log so far.
fn view_only(pair: &Pair) -> rusqlite::Connection {
    let mut db = crate::state::memory();
    crate::runners::name(&db, Some("v"), true).unwrap();
    let trace = crate::trace::Trace {
        factory: &pair.factories[1],
        revision: None,
        machine: None,
        runner: None,
        usage: |_, _| None,
    };
    for message in &pair.log {
        crate::runners::view(&mut db, None, message, "v", &trace).unwrap();
    }
    db
}

fn view_outcome(db: &rusqlite::Connection, id: &str) -> String {
    db.query_row("SELECT outcome FROM inbox WHERE id = ?1", [id], |row| {
        row.get(0)
    })
    .unwrap()
}

#[test]
fn a_view_only_machine_applies_the_settles_its_older_build_ignored_on_start() {
    let mut pair = pair(&[]);
    owns_the_pull_request(&mut pair);
    let id = comment(&mut pair);
    let mut view = view_only(&pair);
    assert_eq!(view_outcome(&view, &id), "elsewhere");
    // As a build before settles left it: the settle `ignored`, and the request waiting.
    view.execute(
        "UPDATE inbox SET outcome = 'ignored' WHERE type = 'priory.request.settled'",
        [],
    )
    .unwrap();
    view.execute(
        "UPDATE inbox SET outcome = 'unaccepted' WHERE id = ?1",
        [&id],
    )
    .unwrap();
    assert!(waits(&view, PULL_REQUEST).unwrap());

    crate::runners::replay_ignored(&mut view, "v", &pair.factories[1]).unwrap();

    assert_eq!(view_outcome(&view, &id), "elsewhere");
    assert!(!waits(&view, PULL_REQUEST).unwrap());
    let sends = |db: &rusqlite::Connection| -> i64 {
        db.query_row("SELECT count(*) FROM sends", [], |row| row.get(0))
            .unwrap()
    };
    assert_eq!(sends(&view), 0);

    // A second start finds nothing left to replay, even a request that waits again.
    view.execute(
        "UPDATE inbox SET outcome = 'unaccepted' WHERE id = ?1",
        [&id],
    )
    .unwrap();
    crate::runners::replay_ignored(&mut view, "v", &pair.factories[1]).unwrap();
    assert_eq!(
        (view_outcome(&view, &id), sends(&view)),
        ("unaccepted".to_owned(), 0)
    );
}
