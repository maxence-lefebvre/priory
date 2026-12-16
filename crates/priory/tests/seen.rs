#[allow(dead_code)]
mod harness;

use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Output;
use std::time::Duration;

struct Setup {
    dir: PathBuf,
}

impl Setup {
    fn new(name: &str) -> Self {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("seen")
            .join(name);
        priory_runtime::runtime::remove_sealed(&dir);
        fs::create_dir_all(&dir).unwrap();
        Setup { dir }
    }

    fn priory(&self, args: &[&str]) -> Output {
        harness::priory()
            .args(args)
            .env("PRIORY_DB", self.dir.join("priory.db"))
            .env("HERDR_BUS_DB", self.dir.join("bus.db"))
            .env("PRIORY_HOME", self.dir.join("home"))
            .output()
            .unwrap()
    }

    fn stdout(&self, args: &[&str]) -> String {
        let output = self.priory(args);
        assert!(
            output.status.success(),
            "priory {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    }

    fn post(&self, line: &str) {
        self.stdout(&["post", "systemd", line]);
    }

    fn db(&self) -> rusqlite::Connection {
        rusqlite::Connection::open(self.dir.join("priory.db")).unwrap()
    }

    /// Adds tasks `ids`, each asleep at step `work`.
    fn tasks(&self, ids: &[i64]) {
        self.stdout(&["tasks", "--json"]);
        for id in ids {
            self.db()
                .execute(
                    "INSERT INTO tasks (id, key, workflow, step, state, lane, trigger, source)
                     VALUES (?1, 'issue-' || ?1, 'implement', 'work', 'asleep', 'default', 'cli',
                       'cli-' || ?1)",
                    [id],
                )
                .unwrap();
        }
    }

    /// Each task's `changed` in `tasks --all --json`, by id.
    fn changed(&self) -> Vec<(i64, bool)> {
        let tasks: Value =
            serde_json::from_str(&self.stdout(&["tasks", "--all", "--json"])).unwrap();
        let tasks = tasks["tasks"].as_array().expect("tasks lists tasks");
        tasks
            .iter()
            .map(|task| (task["id"].as_i64().unwrap(), task["changed"].is_string()))
            .collect()
    }

    /// What `since_you_looked` lists for `args` added to `desk --json`.
    fn looked(&self, args: &[&str]) -> Vec<String> {
        let desk: Value =
            serde_json::from_str(&self.stdout(&[&["desk", "--json"], args].concat())).unwrap();
        desk["since_you_looked"]
            .as_array()
            .expect("the desk lists since_you_looked")
            .iter()
            .map(|event| event["what"].as_str().unwrap().to_owned())
            .collect()
    }
}

/// Inbox times have whole seconds, so a later event must come in a later second.
fn next_second() {
    std::thread::sleep(Duration::from_millis(1100));
}

#[test]
fn without_a_visit_since_you_looked_lists_the_latest_50_events_newest_first() {
    let setup = Setup::new("cap");
    for n in 1..=55 {
        setup.post(&format!("line {n}"));
    }

    let looked = setup.looked(&[]);

    assert_eq!(looked.len(), 50);
    assert_eq!(looked[0], "systemd: line 55");
    assert_eq!(looked[49], "systemd: line 6");
}

#[test]
fn since_you_looked_leaves_out_the_events_no_task_took() {
    let setup = Setup::new("ignored");
    setup.post("kept");
    next_second();
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    for n in 1..=60 {
        db.execute(
            "INSERT INTO inbox (id, type, subject, time, data, links, outcome)
             VALUES (?1, 'github.issues.labeled', 'owner/repo#1',
               strftime('%Y-%m-%dT%H:%M:%SZ', 'now'), '{}', '[]', 'ignored')",
            [format!("ignored-{n}")],
        )
        .unwrap();
    }

    let looked = setup.looked(&[]);

    assert_eq!(looked, ["systemd: kept"]);
}

#[test]
fn since_you_looked_leaves_out_the_runners_heartbeats_and_claim_bookkeeping() {
    let setup = Setup::new("noted");
    setup.post("kept");
    next_second();
    let db = setup.db();
    for (n, (kind, outcome)) in [
        ("priory.runner.alive", "noted"),
        ("priory.diocese.alive", "noted"),
        ("priory.step.cost", "noted"),
        ("factory.task.requested", "elsewhere"),
        ("factory.task.requested", "pooled elsewhere"),
        ("factory.task.requested", "claiming"),
        ("factory.task.requested", "unaccepted"),
        ("priory.task.claimed", "claimed"),
        ("priory.task.claimed", "refused"),
        ("factory.task.requested", "created"),
        ("priory.ask.answered", "refused"),
    ]
    .iter()
    .enumerate()
    {
        db.execute(
            "INSERT INTO inbox (id, type, subject, time, data, links, outcome)
             VALUES (?1, ?2, 'schedule:dev-break', strftime('%Y-%m-%dT%H:%M:%SZ', 'now'), '{}',
               '[]', ?3)",
            [format!("noted-{n}"), kind.to_string(), outcome.to_string()],
        )
        .unwrap();
    }

    let mut looked = setup.looked(&[]);
    looked.sort();

    assert_eq!(
        looked,
        [
            "factory.task.requested schedule:dev-break: created",
            "priory.ask.answered schedule:dev-break: refused",
            "systemd: kept",
        ]
    );
}

#[test]
fn after_seen_since_you_looked_lists_only_later_events() {
    let setup = Setup::new("later");
    setup.post("before");
    next_second();
    setup.stdout(&["seen"]);
    setup.post("after");

    assert_eq!(setup.looked(&[]), ["systemd: after"]);
}

#[test]
fn an_event_in_the_second_of_the_visit_still_shows() {
    let setup = Setup::new("boundary");
    let now = jiff::Timestamp::now();
    let at = format!("{}.999Z", now.strftime("%Y-%m-%dT%H:%M:%S"));
    setup.stdout(&["seen", "--at", &at]);
    setup.post("same second");

    assert!(
        setup
            .looked(&[])
            .contains(&"systemd: same second".to_owned())
    );
}

#[test]
fn two_persons_keep_separate_visits() {
    let setup = Setup::new("persons");
    setup.post("old");
    next_second();
    let middle = jiff::Timestamp::now().to_string();
    next_second();
    setup.post("new");
    next_second();
    setup.stdout(&["seen", "--person", "Ana Li"]);
    setup.stdout(&["seen", "--person", "bob", "--at", &middle]);

    assert_eq!(setup.looked(&["--person", "Ana Li"]), Vec::<String>::new());
    assert_eq!(setup.looked(&["--person", "bob"]), ["systemd: new"]);
    assert_eq!(setup.looked(&[]), ["systemd: new", "systemd: old"]);
}

#[test]
fn an_older_visit_leaves_the_later_one() {
    let setup = Setup::new("older");
    setup.tasks(&[1]);
    setup.post("old");
    next_second();
    let middle = jiff::Timestamp::now().to_string();
    next_second();
    setup.post("new");
    next_second();
    setup.stdout(&["seen"]);
    setup.stdout(&["seen", "--task", "1"]);
    let revision = || {
        let desk: Value = serde_json::from_str(&setup.stdout(&["desk", "--json"])).unwrap();
        desk["revision"].clone()
    };
    let before = revision();

    setup.stdout(&["seen", "--at", &middle]);
    setup.stdout(&["seen", "--task", "1", "--at", &an_hour_ago()]);

    assert_eq!(setup.looked(&[]), Vec::<String>::new());
    assert_eq!(setup.changed(), [(1, false)]);
    assert_eq!(revision(), before, "an older visit bumps no revision");
}

#[test]
fn the_text_desk_lists_since_you_looked_after_its_items() {
    let setup = Setup::new("text");
    setup.post("before");
    next_second();
    setup.stdout(&["seen"]);
    setup.post("after");

    let text = setup.stdout(&["desk"]);

    let (_, since) = text
        .split_once("since you looked")
        .unwrap_or_else(|| panic!("no since you looked section:\n{text}"));
    assert!(since.contains("systemd: after"), "{text}");
    assert!(!since.contains("systemd: before"), "{text}");
}

/// A time an hour ago, for a visit before every change of the test.
fn an_hour_ago() -> String {
    (jiff::Timestamp::now() - jiff::SignedDuration::from_hours(1)).to_string()
}

#[test]
fn changed_marks_a_new_state_step_routed_event_or_ask_and_not_a_lone_run_or_ignored_event() {
    let setup = Setup::new("changed-kinds");
    setup.tasks(&[1, 2, 3, 4, 5, 6]);
    next_second();
    setup.stdout(&["seen"]);
    next_second();

    setup
        .db()
        .execute_batch(
            "UPDATE tasks SET state = 'blocked' WHERE id = 1;
             UPDATE tasks SET step = 'review' WHERE id = 2;
             INSERT INTO inbox (id, type, subject, task, time, data, links, outcome)
               VALUES ('kept', 'github.issue_comment.created', 'owner/repo#3', 3,
                 strftime('%Y-%m-%dT%H:%M:%SZ', 'now'), '{}', '[]', 'kept');
             INSERT INTO asks (id, task, step, kind, question, options, created)
               VALUES (1, 4, 'work', 'agent', 'Which?', '[]',
                 strftime('%Y-%m-%dT%H:%M:%SZ', 'now'));
             INSERT INTO runs (id, task, step, tmux, session, started)
               VALUES (1, 5, 'work', 't', 's', strftime('%Y-%m-%dT%H:%M:%SZ', 'now'));
             UPDATE tasks SET state = 'running' WHERE id = 5;
             UPDATE tasks SET state = 'asleep' WHERE id = 5;
             INSERT INTO inbox (id, type, subject, task, time, data, links, outcome)
               VALUES ('ignored', 'github.issues.labeled', 'owner/repo#6', 6,
                 strftime('%Y-%m-%dT%H:%M:%SZ', 'now'), '{}', '[]', 'ignored');",
        )
        .unwrap();

    assert_eq!(
        setup.changed(),
        [
            (1, true),
            (2, true),
            (3, true),
            (4, true),
            (5, false),
            (6, false)
        ]
    );
    let asks: Value = serde_json::from_str(&setup.stdout(&["asks", "--json"])).unwrap();
    assert!(asks["asks"][0]["changed"].is_string(), "{asks}");
    assert!(asks["last_visit"].is_string(), "{asks}");
}

#[test]
fn changed_leaves_a_wake_through_ready_and_a_preempted_rerun() {
    let setup = Setup::new("changed-ready");
    setup.tasks(&[1, 2]);
    next_second();
    setup.stdout(&["seen"]);
    next_second();

    setup
        .db()
        .execute_batch(
            "UPDATE tasks SET state = 'ready' WHERE id = 1;
             UPDATE tasks SET state = 'running' WHERE id = 1;
             UPDATE tasks SET state = 'ready' WHERE id = 1;
             UPDATE tasks SET state = 'running' WHERE id = 1;
             UPDATE tasks SET state = 'asleep' WHERE id = 1;
             UPDATE tasks SET state = 'held' WHERE id = 2;",
        )
        .unwrap();

    assert_eq!(setup.changed(), [(1, false), (2, true)]);
}

#[test]
fn changed_is_null_on_every_task_without_a_visit() {
    let setup = Setup::new("changed-unvisited");
    setup.tasks(&[1, 2]);

    assert_eq!(setup.changed(), [(1, false), (2, false)]);
}

#[test]
fn a_task_visit_clears_only_that_tasks_changed_mark_until_its_next_change() {
    let setup = Setup::new("changed-task-visit");
    setup.tasks(&[1, 2]);
    setup.stdout(&["seen", "--at", &an_hour_ago()]);
    assert_eq!(setup.changed(), [(1, true), (2, true)]);

    next_second();
    setup.stdout(&["seen", "--task", "1"]);
    assert_eq!(setup.changed(), [(1, false), (2, true)]);

    next_second();
    setup
        .db()
        .execute("UPDATE tasks SET step = 'review' WHERE id = 1", [])
        .unwrap();
    assert_eq!(setup.changed(), [(1, true), (2, true)]);
}

#[test]
fn another_persons_visits_leave_the_changed_marks() {
    let setup = Setup::new("changed-persons");
    setup.tasks(&[1]);
    setup.stdout(&["seen", "--at", &an_hour_ago()]);
    next_second();

    setup.stdout(&["seen", "--person", "bob"]);
    setup.stdout(&["seen", "--person", "bob", "--task", "1"]);

    assert_eq!(setup.changed(), [(1, true)]);
}

impl Setup {
    /// Records an inbox event routed to task `task`, kept, in the current second.
    fn event(&self, id: &str, task: i64) {
        self.db()
            .execute(
                "INSERT INTO inbox (id, type, subject, task, time, data, links, outcome)
                 VALUES (?1, 'github.issue_comment.created', 'owner/repo#1', ?2,
                   strftime('%Y-%m-%dT%H:%M:%SZ', 'now'), '{}', '[]', 'kept')",
                rusqlite::params![id, task],
            )
            .unwrap();
    }

    /// `since_tasks` in `desk --json`.
    fn since_tasks(&self) -> Vec<Value> {
        let desk: Value = serde_json::from_str(&self.stdout(&["desk", "--json"])).unwrap();
        desk["since_tasks"]
            .as_array()
            .expect("the desk lists since_tasks")
            .clone()
    }
}

#[test]
fn since_tasks_carries_the_latest_change_and_the_open_ask() {
    let setup = Setup::new("since-tasks-ask");
    setup.tasks(&[1]);
    setup
        .db()
        .execute_batch(
            r#"UPDATE tasks SET state = 'blocked',
                 progress = '{"latestChange": "Opened the pull request", "nextAction": "Merge"}'
               WHERE id = 1;
               INSERT INTO asks (id, task, step, kind, question, options, created)
                 VALUES (7, 1, 'work', 'agent', 'Which base branch?', '[]',
                   '2026-12-09T10:00:00Z');"#,
        )
        .unwrap();
    setup.event("e1", 1);

    let tasks = setup.since_tasks();

    assert_eq!(
        tasks,
        [serde_json::json!({
            "task": 1,
            "key": "issue-1",
            "state": "blocked",
            "latest_change": "Opened the pull request",
            "waits": {
                "kind": "ask",
                "ask": 7,
                "on": "Which base branch?",
                "since": "2026-12-09T10:00:00Z",
            },
        })]
    );
}

#[test]
fn since_tasks_carries_an_open_wait_of_a_task_with_no_progress() {
    let setup = Setup::new("since-tasks-wait");
    setup.tasks(&[1]);
    setup
        .db()
        .execute_batch(
            "INSERT INTO runs (id, task, step, tmux, session, started)
               VALUES (1, 1, 'work', 't', 's', '2026-12-09T09:00:00Z');
             INSERT INTO waits (task, run, kind, resource, created)
               VALUES (1, 1, 'review', 'github:owner/repo#7', '2026-12-09T09:30:00Z');",
        )
        .unwrap();
    setup.event("e1", 1);

    let tasks = setup.since_tasks();

    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0]["state"], "asleep");
    assert!(tasks[0]["latest_change"].is_null(), "{tasks:?}");
    assert_eq!(
        tasks[0]["waits"],
        serde_json::json!({
            "kind": "review",
            "on": "github:owner/repo#7",
            "since": "2026-12-09T09:30:00Z",
        })
    );
}

#[test]
fn since_tasks_is_null_for_a_task_with_no_progress_or_wait() {
    let setup = Setup::new("since-tasks-neither");
    setup.tasks(&[1]);
    setup.event("e1", 1);

    let tasks = setup.since_tasks();

    assert_eq!(tasks.len(), 1);
    assert!(tasks[0]["latest_change"].is_null(), "{tasks:?}");
    assert!(tasks[0]["waits"].is_null(), "{tasks:?}");
}

#[test]
fn since_tasks_leaves_out_an_answered_ask_a_fired_wait_and_a_broken_progress() {
    let setup = Setup::new("since-tasks-closed");
    setup.tasks(&[1]);
    setup
        .db()
        .execute_batch(
            "UPDATE tasks SET progress = 'not json' WHERE id = 1;
             INSERT INTO asks (id, task, step, kind, question, options, answer, answered)
               VALUES (1, 1, 'work', 'agent', 'Which?', '[]', 'a', '2026-12-09T10:00:00Z');
             INSERT INTO asks (id, task, step, kind, question, options, withdrawn)
               VALUES (2, 1, 'work', 'agent', 'Gone?', '[]', 1);
             INSERT INTO runs (id, task, step, tmux, session, started)
               VALUES (1, 1, 'work', 't', 's', '2026-12-09T09:00:00Z');
             INSERT INTO waits (task, run, kind, resource, fired)
               VALUES (1, 1, 'review', 'github:owner/repo#7', '2026-12-09T10:00:00Z');",
        )
        .unwrap();
    setup.event("e1", 1);

    let tasks = setup.since_tasks();

    assert_eq!(tasks.len(), 1);
    assert!(tasks[0]["latest_change"].is_null(), "{tasks:?}");
    assert!(tasks[0]["waits"].is_null(), "{tasks:?}");
}

#[test]
fn since_tasks_is_empty_without_events_since_the_visit() {
    let setup = Setup::new("since-tasks-empty");
    setup.tasks(&[1]);
    setup.event("e1", 1);
    setup.post("no task");
    next_second();
    setup.stdout(&["seen"]);

    assert_eq!(setup.since_tasks(), Vec::<Value>::new());
}

#[test]
fn since_tasks_lists_each_task_once_the_newest_event_first() {
    let setup = Setup::new("since-tasks-order");
    setup.tasks(&[1, 2]);
    setup.event("e1", 2);
    next_second();
    setup.event("e2", 1);
    next_second();
    setup.event("e3", 2);
    setup.post("no task");

    let order: Vec<i64> = setup
        .since_tasks()
        .iter()
        .map(|task| task["task"].as_i64().unwrap())
        .collect();

    assert_eq!(order, [2, 1]);
}

#[test]
fn since_tasks_prefers_an_open_ask_to_an_open_wait() {
    let setup = Setup::new("since-tasks-ask-first");
    setup.tasks(&[1]);
    setup
        .db()
        .execute_batch(
            "INSERT INTO runs (id, task, step, tmux, session, started)
               VALUES (1, 1, 'work', 't', 's', '2026-12-09T09:00:00Z');
             INSERT INTO waits (task, run, kind, resource, created)
               VALUES (1, 1, 'review', 'github:owner/repo#7', '2026-12-09T08:00:00Z');
             INSERT INTO asks (id, task, step, kind, question, options, created)
               VALUES (3, 1, 'work', 'agent', 'Which?', '[]', '2026-12-09T09:00:00Z');",
        )
        .unwrap();
    setup.event("e1", 1);

    let tasks = setup.since_tasks();

    assert_eq!(tasks[0]["waits"]["kind"], "ask", "{tasks:?}");
    assert_eq!(tasks[0]["waits"]["ask"], 3, "{tasks:?}");
}

#[test]
fn since_tasks_takes_the_open_ask_with_the_lowest_id() {
    let setup = Setup::new("since-tasks-lowest-ask");
    setup.tasks(&[1]);
    setup
        .db()
        .execute_batch(
            "INSERT INTO asks (id, task, step, kind, question, options, created)
               VALUES (9, 1, 'work', 'agent', 'Later ask?', '[]', '2026-12-09T09:00:00Z');
             INSERT INTO asks (id, task, step, kind, question, options, created)
               VALUES (4, 1, 'work', 'agent', 'First ask?', '[]', '2026-12-09T10:00:00Z');",
        )
        .unwrap();
    setup.event("e1", 1);

    let tasks = setup.since_tasks();

    assert_eq!(tasks[0]["waits"]["ask"], 4, "{tasks:?}");
    assert_eq!(tasks[0]["waits"]["on"], "First ask?", "{tasks:?}");
}
