use super::*;
use priory_factory::factory::{Factory, Loaded};

const START: &str = "2026-12-27T10:00:00Z";

fn at(seconds: i64) -> Timestamp {
    let start: Timestamp = START.parse().unwrap();
    Timestamp::from_second(start.as_second() + seconds).unwrap()
}

/// Runner `desktop`'s state: its running task `cli:a`, posted once, doing `text`.
fn runner(text: &str) -> Connection {
    let db = crate::state::memory();
    db.execute_batch(
        "INSERT INTO tasks (id, key, workflow, step, state, trigger, source)
           VALUES (1, 'cli:a', 'build', 'code', 'running', 'cli', 'e1');
         INSERT INTO claims (key, runner, request) VALUES ('cli:a', 'desktop', '{}');
         INSERT INTO task_posts (task, said, version) VALUES (1, 'x', 7);",
    )
    .unwrap();
    doing(&db, text, START);
    db
}

fn doing(db: &Connection, text: &str, time: &str) {
    db.execute(
        "INSERT OR REPLACE INTO doings (task, source, text, time) VALUES (1, 'tool', ?1, ?2)",
        params![text, time],
    )
    .unwrap();
}

/// The `priory.task.posted` messages queued for the log, newest last.
fn sent(db: &Connection) -> Vec<Value> {
    db.prepare("SELECT message FROM sends ORDER BY id")
        .unwrap()
        .query_map([], |row| row.get::<_, String>(0))
        .unwrap()
        .map(|message| serde_json::from_str::<Value>(&message.unwrap()).unwrap())
        .filter(|message| message["type"] == TASK_POSTED)
        .collect()
}

fn post_doings(db: &mut Connection, seconds: i64) {
    let tx = db.transaction().unwrap();
    doings(&tx, "desktop", at(seconds)).unwrap();
    tx.commit().unwrap();
}

#[test]
fn a_runner_posts_doing_at_most_every_5_minutes_and_only_when_it_changed() {
    let mut db = runner("Running `cargo test`");
    post_doings(&mut db, 0);
    let posts = sent(&db);
    assert_eq!(posts.len(), 1);
    let data = &posts[0]["data"];
    assert_eq!(
        *data,
        json!({ "runner": "desktop", "key": "cli:a", "version": 7, "doing": {
            "text": "Running `cargo test`", "source": "tool", "time": START } })
    );
    assert!(
        data.get("task").is_none(),
        "an older reader skips a post with no task"
    );

    doing(&db, "Editing `src/a.rs`", "2026-12-27T10:01:00Z");
    post_doings(&mut db, 60);
    post_doings(&mut db, DOING_EVERY - 1);
    assert_eq!(sent(&db).len(), 1, "a change within 5 minutes waits");
    post_doings(&mut db, DOING_EVERY);
    assert_eq!(sent(&db).len(), 2);
    assert_eq!(sent(&db)[1]["data"]["doing"]["text"], "Editing `src/a.rs`");

    post_doings(&mut db, 3 * DOING_EVERY);
    assert_eq!(
        sent(&db).len(),
        2,
        "the same sentence at the same time is no change"
    );
    // The same sentence said later posts its later time, so another machine sees no false quiet.
    doing(&db, "Editing `src/a.rs`", "2026-12-27T10:20:00Z");
    post_doings(&mut db, 4 * DOING_EVERY);
    assert_eq!(sent(&db).len(), 3);
    assert_eq!(
        sent(&db)[2]["data"]["doing"]["time"],
        "2026-12-27T10:20:00Z"
    );
}

#[test]
fn a_task_post_carries_doing_and_counts_as_its_post() {
    let mut db = runner("Running `cargo test`");
    db.execute("DELETE FROM task_posts", []).unwrap();
    crate::runners::tick(&mut db, "desktop", &Default::default(), at(0), &mut Some(0)).unwrap();
    let posts = sent(&db);
    assert_eq!(posts.len(), 1, "{posts:?}");
    assert_eq!(
        posts[0]["data"]["task"]["doing"]["text"],
        "Running `cargo test`"
    );
    post_doings(&mut db, DOING_EVERY);
    assert_eq!(sent(&db).len(), 1, "the task post said it already");
}

/// Machine `viewer`'s state and a factory with runner `desktop`.
fn viewer() -> (Connection, Factory) {
    let mut factory = Factory::default();
    let runner = serde_json::from_value(json!({ "platform": { "os": "linux" } })).unwrap();
    let loaded = Loaded {
        file: "runners/desktop.toml".into(),
        value: runner,
        lines: Default::default(),
    };
    factory.runners.insert("desktop".into(), loaded);
    (crate::state::memory(), factory)
}

fn read(db: &mut Connection, factory: &Factory, data: Value) {
    let trace = Trace {
        factory,
        revision: None,
        machine: None,
        runner: Some("viewer".into()),
        usage: priory_runtime::transcript::usage,
    };
    let message = Message::new(TASK_POSTED, data).time(at(3600));
    let tx = db.transaction().unwrap();
    mirror(&tx, &message, &trace).unwrap();
    tx.commit().unwrap();
}

fn doing_of(time: &str, text: &str) -> Value {
    json!({ "text": text, "source": "message", "time": time })
}

#[test]
fn another_runners_doing_follows_its_task_post_and_a_new_task_starts_with_none() {
    let (mut db, factory) = viewer();
    let light = |version: i64, time: &str, text: &str| json!({ "runner": "desktop", "key": "cli:a", "version": version, "doing": doing_of(time, text) });
    let full = |version: i64, doing: Option<Value>| {
        let mut task = json!({ "key": "cli:a", "state": "running" });
        if let Some(doing) = doing {
            task["doing"] = doing;
        }
        json!({ "runner": "desktop", "key": "cli:a", "version": version, "task": task })
    };
    let kept = |db: &Connection| posted(db, "desktop", "cli:a").unwrap();
    read(
        &mut db,
        &factory,
        light(1, "2026-12-27T10:00:00Z", "Before any post."),
    );
    assert_eq!(kept(&db), None, "a light post makes no task");

    // An older runner's task post has no doing.
    read(&mut db, &factory, full(1, None));
    assert!(kept(&db).unwrap().get("doing").is_none());

    read(
        &mut db,
        &factory,
        light(1, "2026-12-27T10:05:00Z", "Tests\x1b[2J pass.\u{202E}"),
    );
    let task = kept(&db).unwrap();
    assert_eq!(
        task["doing"],
        doing_of("2026-12-27T10:05:00Z", "Tests pass.")
    );
    assert_eq!(task["state"], "running", "the light post keeps the task");
    read(
        &mut db,
        &factory,
        light(1, "2026-12-27T10:04:00Z", "Older."),
    );
    assert_eq!(
        kept(&db).unwrap()["doing"]["text"],
        "Tests pass.",
        "an older light post loses"
    );

    // Generation 2 is a new task post: its doing as it is, absent too.
    read(&mut db, &factory, full(2, None));
    assert!(
        kept(&db).unwrap().get("doing").is_none(),
        "no sentence of the old task"
    );
    read(
        &mut db,
        &factory,
        light(1, "2026-12-27T10:30:00Z", "Late from the old task."),
    );
    assert!(
        kept(&db).unwrap().get("doing").is_none(),
        "a light post of an older post"
    );

    read(
        &mut db,
        &factory,
        full(3, Some(doing_of("2026-12-27T10:09:00Z", "Newest."))),
    );
    assert_eq!(kept(&db).unwrap()["doing"]["text"], "Newest.");
    read(
        &mut db,
        &factory,
        light(4, "2026-12-27T10:11:00Z", "Of a post not here yet."),
    );
    assert_eq!(
        kept(&db).unwrap()["doing"]["text"],
        "Newest.",
        "a light post goes on its own version only"
    );
    read(
        &mut db,
        &factory,
        light(3, "2026-12-27T10:10:00Z", "\x1b[0m"),
    );
    read(
        &mut db,
        &factory,
        json!({ "runner": "desktop", "key": "cli:a", "version": 3 }),
    );
    assert_eq!(
        kept(&db).unwrap()["doing"]["text"],
        "Newest.",
        "an empty or missing doing changes nothing"
    );
}

#[test]
fn the_task_list_carries_doing_for_this_runners_tasks_and_anothers() {
    let (mut db, factory) = viewer();
    db.execute_batch(
        "INSERT INTO runner (id, name) VALUES (1, 'viewer');
         INSERT INTO tasks (id, key, workflow, step, state, trigger, source)
           VALUES (1, 'cli:mine', 'build', 'code', 'running', 'cli', 'e1'),
                  (2, 'cli:quiet', 'build', 'code', 'running', 'cli', 'e2');
         INSERT INTO claims (key, runner, request) VALUES ('cli:mine', 'viewer', '{}'),
           ('cli:quiet', 'viewer', '{}'), ('cli:a', 'desktop', '{}');
         INSERT INTO doings (task, source, text, time)
           VALUES (1, 'tool', 'Running `cargo test`', '2026-12-27T10:00:00Z');",
    )
    .unwrap();
    let task = json!({ "key": "cli:a", "state": "running",
        "doing": doing_of("2026-12-27T10:01:00Z", "Tests pass.") });
    read(
        &mut db,
        &factory,
        json!({ "runner": "desktop", "key": "cli:a", "version": 1, "task": task }),
    );

    let listed = crate::listing::recent_tasks(&db, None).unwrap();
    let doing = |key: &str| {
        listed["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|task| task["key"] == key)
            .unwrap_or_else(|| panic!("{key} in {listed}"))
            .get("doing")
            .cloned()
    };
    assert_eq!(doing("cli:mine").unwrap()["text"], "Running `cargo test`");
    assert_eq!(doing("cli:quiet"), None, "no source, no doing");
    assert_eq!(
        doing("cli:a"),
        Some(doing_of("2026-12-27T10:01:00Z", "Tests pass."))
    );
}

#[test]
fn a_revived_task_beside_a_newer_done_one_posts_its_doing() {
    let mut db = runner("Running `cargo test`");
    db.execute(
        "INSERT INTO tasks (id, key, workflow, step, state, trigger, source)
           VALUES (2, 'cli:a', 'build', 'code', 'done', 'cli', 'e2')",
        [],
    )
    .unwrap();
    post_doings(&mut db, 0);
    assert_eq!(sent(&db).len(), 1);
}
