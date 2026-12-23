//! Planned holds: held tasks that wait only on another task, a merge or a time fold into one
//! line per chain, and every hold that needs a person keeps its own row.

#[allow(dead_code)]
mod harness;
#[allow(dead_code)]
mod tmux_dir;

use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use tmux_dir::TmuxDir;

const TASKS: &str =
    "INSERT INTO tasks (id, key, workflow, step, state, trigger, source, reason) VALUES";

/// A state file seeded with `seed`, read as of 2026-11-17T12:00:00Z.
struct Setup {
    dir: PathBuf,
    tmux: TmuxDir,
}

impl Setup {
    fn new(name: &str, seed: &str) -> Self {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("planned")
            .join(name);
        priory_runtime::runtime::remove_sealed(&dir);
        fs::create_dir_all(dir.join("home")).unwrap();
        let setup = Setup {
            tmux: TmuxDir::new(&dir),
            dir,
        };
        setup.stdout(&["tasks"]);
        let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
        db.execute_batch(seed).unwrap();
        setup
    }

    fn command(&self) -> Command {
        let mut command = harness::priory();
        command
            .env_remove("TMUX")
            .env("TMUX_TMPDIR", self.tmux.path())
            .env("XDG_RUNTIME_DIR", self.tmux.path())
            .env("PRIORY_DB", self.dir.join("priory.db"))
            .env("PRIORY_HOME", self.dir.join("home"))
            .env("PRIORY_NOW", "2026-11-17T12:00:00Z");
        command
    }

    fn stdout(&self, args: &[&str]) -> String {
        let output = self.command().args(args).output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    }

    fn desk(&self) -> Value {
        serde_json::from_str(&self.stdout(&["desk", "--json"])).unwrap()
    }
}

/// The tasks of the desk's `held` items, in `list` (`items` or `ranked`).
fn held(desk: &Value, list: &str) -> Vec<i64> {
    desk[list]
        .as_array()
        .unwrap()
        .iter()
        .filter(|item| item["kind"] == "held")
        .map(|item| item["task"].as_i64().unwrap())
        .collect()
}

/// A hold on `task` with one condition `kind`, its other columns given as SQL values.
fn hold(task: i64, kind: &str, target: &str, resource: &str, until: &str) -> String {
    format!(
        "INSERT INTO holds (task, reason, kind, target, resource, until, if_closed, resume, created)
         VALUES ({task}, 'why', '{kind}', {target}, {resource}, {until},
           iif('{kind}' = 'merge', 'ask', NULL), 'ready', '2026-11-17T10:0{task}:00Z');"
    )
}

#[test]
fn a_chain_of_five_holds_folds_into_one_line_that_never_ranks() {
    let mut seed = format!(
        "{TASKS} (1, 'cli:base', 'w', 'build', 'running', 't', 'e', NULL),
           (2, 'cli:two', 'w', 'build', 'held', 't', 'e', 'held: why, until task 1 ends'),
           (3, 'cli:three', 'w', 'build', 'held', 't', 'e', 'held: why, until task 2 ends'),
           (4, 'cli:four', 'w', 'build', 'held', 't', 'e', 'held: why, until task 3 ends'),
           (5, 'cli:five', 'w', 'build', 'held', 't', 'e', 'held: why, until task 4 ends'),
           (6, 'cli:six', 'w', 'build', 'held', 't', 'e', 'held: why, until task 5 ends');"
    );
    for task in 2..=6 {
        seed += &hold(task, "task", &(task - 1).to_string(), "NULL", "NULL");
    }
    let setup = Setup::new("chain", &seed);

    let desk = setup.desk();

    assert_eq!(
        desk["planned"],
        json!([{ "root": "cli:base", "task": 1, "line": "5 tasks wait on cli:base",
                 "since": "2026-11-17T10:02:00Z", "tasks": [2, 3, 4, 5, 6] }])
    );
    assert_eq!(held(&desk, "items"), [2, 3, 4, 5, 6]);
    assert!(
        desk["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|item| item["kind"] == "held")
            .all(|item| item["planned"] == "cli:base")
    );
    assert_eq!(held(&desk, "ranked"), [] as [i64; 0]);
    let table = setup.stdout(&["desk"]);
    let rows: Vec<&str> = table
        .lines()
        .filter(|line| line.contains("planned"))
        .collect();
    assert_eq!(rows.len(), 1, "{table}");
    assert!(
        rows[0].contains(
            "5 tasks wait on cli:base; release one with `priory release <task>`: 2, 3, 4, 5, 6"
        ),
        "{table}"
    );
    assert!(!table.contains("held: why"), "{table}");
}

#[test]
fn a_hold_whose_blocker_ended_or_whose_merge_or_time_is_lost_keeps_its_row() {
    let mut seed = format!(
        "{TASKS} (1, 'cli:base', 'w', 'build', 'failed', 't', 'e', 'crashed'),
           (2, 'cli:after', 'w', 'build', 'held', 't', 'e', 'held: why, until task 1 ends'),
           (3, 'cli:closed', 'w', 'build', 'held', 't', 'e', 'held: why, until o/r#7 merges'),
           (4, 'cli:asked', 'w', 'build', 'held', 't', 'e', 'held: why, until o/r#8 merges'),
           (5, 'cli:passed', 'w', 'build', 'held', 't', 'e', 'held: why, until 11:00'),
           (6, 'cli:open', 'w', 'build', 'held', 't', 'e', 'held: why, until o/r#9 merges');
         INSERT INTO asks (id, task, step, kind, question, options, created) VALUES
           (1, 4, 'build', 'agent', 'Release the task, or drop it?', '[\"release\",\"drop\"]',
            '2026-11-17T11:00:00Z');
         INSERT INTO inbox (id, type, subject, time, data, links, outcome) VALUES
           ('c7', 'github.pull_request.closed', 'o/r#7', '2026-11-17T11:00:00Z',
            '{{\"repo\":\"o/r\",\"pull_request\":7,\"merged\":false}}', '[]', 'ok');"
    );
    seed += &hold(2, "task", "1", "NULL", "NULL");
    seed += &hold(3, "merge", "NULL", "'github:o/r#7'", "NULL");
    seed += &hold(4, "merge", "NULL", "'github:o/r#8'", "NULL");
    seed += "UPDATE holds SET ask = 1 WHERE task = 4;";
    seed += &hold(5, "time", "NULL", "NULL", "'2026-11-17T11:00:00Z'");
    seed += &hold(6, "merge", "NULL", "'github:o/r#9'", "NULL");
    let setup = Setup::new("lost", &seed);

    let desk = setup.desk();

    assert_eq!(held(&desk, "ranked"), [2, 3, 4, 5]);
    assert_eq!(
        desk["planned"],
        json!([{ "root": "o/r#9", "task": null, "line": "1 task waits on o/r#9 to merge",
                 "since": "2026-11-17T10:06:00Z", "tasks": [6] }])
    );
}

#[test]
fn a_hold_with_no_condition_or_a_persons_condition_keeps_its_row() {
    let mut seed = format!(
        "{TASKS} (1, 'cli:base', 'w', 'build', 'running', 't', 'e', NULL),
           (2, 'cli:person', 'w', 'build', 'held', 't', 'e', 'held: why, until a person releases it'),
           (3, 'cli:mixed', 'w', 'build', 'held', 't', 'e', 'held: why, until task 1 ends'),
           (4, 'cli:later', 'w', 'build', 'held', 't', 'e', 'held: why, until 2026-11-18');"
    );
    seed += &hold(2, "person", "NULL", "NULL", "NULL");
    seed += &hold(3, "task", "1", "NULL", "NULL");
    seed += &hold(3, "person", "NULL", "NULL", "NULL");
    seed += &hold(4, "time", "NULL", "NULL", "'2026-11-18T09:00:00Z'");
    let setup = Setup::new("person", &seed);

    let desk = setup.desk();

    assert_eq!(held(&desk, "ranked"), [2, 3]);
    assert_eq!(
        desk["planned"],
        json!([{ "root": "time", "task": null, "line": "1 task waits until 2026-11-18T09:00:00Z",
                 "since": "2026-11-17T10:04:00Z", "tasks": [4] }])
    );
}
