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
}

/// Inbox times have whole seconds, so a later event must come in a later second.
fn next_second() {
    std::thread::sleep(Duration::from_millis(1100));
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

    assert_eq!(setup.changed(), [(1, false)]);
    assert_eq!(revision(), before, "an older visit bumps no revision");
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
