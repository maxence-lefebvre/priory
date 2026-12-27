//! `priory costs` per day: the lines merged, the tasks ended and requested, and the cost per 1,000
//! lines added. The sweep's count of the lines is tested beside it, in `merge_lines`.

#[allow(dead_code)]
mod harness;

use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const WORKFLOW: &str = r#"
start = "implement"

[[steps]]
id = "implement"
decides = "model"
agent = "implementer"
prompt = "Implement the issue."
effect = "reversible"
next = { passed = "done", failed = "stop" }
"#;

const AGENT: &str = "+++\ndescription = \"Implements one task.\"\nharness = \"claude-code\"\n+++\n";

const PRICES: &str = "[m1]\ninput = 1.0\noutput = 2.0\ncache_read = 0.1\ncache_write = 1.25\n";

/// Tuesday noon in Paris, where the week started on Monday 00:00, Sunday 23:00 UTC.
const NOW: &str = "2026-11-17T11:00:00Z";

/// A factory with prices and a state file under the test's own directory, on a clock fixed at
/// `NOW` in Paris.
struct Setup {
    dir: PathBuf,
}

impl Setup {
    fn new(name: &str) -> Self {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("costs_lines")
            .join(name);
        priory_runtime::runtime::remove_sealed(&dir);
        let files = [
            ("factory/factory.toml", "name = \"demo\"\n"),
            ("factory/prices.toml", PRICES),
            ("factory/agents/implementer/agent.md", AGENT),
            ("factory/workflows/implement.toml", WORKFLOW),
        ];
        for (path, content) in files {
            let file = dir.join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, content).unwrap();
        }
        let setup = Setup { dir };
        succeeded(&setup.command().arg("tasks").output().unwrap());
        setup
    }

    fn command(&self) -> Command {
        let mut command = harness::priory();
        command
            .env_remove("TMUX")
            .env("PRIORY_DB", self.dir.join("priory.db"))
            .env("PRIORY_HOME", self.dir.join("home"))
            .env("TZ", "Europe/Paris")
            .env("PRIORY_NOW", NOW);
        command
    }

    fn costs(&self, args: &[&str]) -> String {
        let factory = self.dir.join("factory");
        let output = self
            .command()
            .arg("costs")
            .arg(factory)
            .args(args)
            .output()
            .unwrap();
        succeeded(&output);
        String::from_utf8(output.stdout).unwrap()
    }

    /// The `--json` entry of `day`.
    fn day(&self, day: &str) -> Value {
        let costs: Value = serde_json::from_str(&self.costs(&["--json"])).unwrap();
        costs["days"]
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| entry["day"] == day)
            .cloned()
            .unwrap_or_else(|| panic!("no {day} in {costs}"))
    }

    /// The text row of `day`.
    fn row(&self, day: &str) -> String {
        let text = self.costs(&[]);
        assert!(
            text.contains(
                "day\tcost\tnotes\tmerges\tadded\tdeleted\tdone\tdropped\trequested\tper_1k_added\n"
            ),
            "{text}"
        );
        text.lines()
            .find(|line| line.starts_with(&format!("{day}\t")))
            .unwrap_or_else(|| panic!("no {day} in {text}"))
            .to_owned()
    }

    fn sql(&self, sql: &str) {
        let db = rusqlite::Connection::open(self.dir.join("priory.db")).unwrap();
        db.execute_batch(&format!("PRAGMA foreign_keys = OFF; {sql}"))
            .unwrap();
    }

    /// Appends a model step's record at `time` of `input` tokens of m1, a dollar a million.
    fn step(&self, time: &str, input: i64) {
        let data = json!({
            "workflow": "implement", "task": "1", "step": "implement", "decider": "model",
            "outcome": "passed", "model": "m1",
            "tokens": { "input": input, "output": 0, "cache_read": 0, "cache_write": 0 },
        });
        self.sql(&format!(
            "INSERT INTO trace (id, type, time, event) VALUES (lower(hex(randomblob(16))),
               'factory.step.ended', '{time}', json_object('data', json('{data}')));"
        ));
    }

    /// Task `id` that ended `state` at `ended`, requested two hours before.
    fn ended(&self, id: i64, state: &str, ended: &str) {
        self.sql(&format!(
            "INSERT INTO tasks (id, key, workflow, step, state, trigger, source)
               VALUES ({id}, 'cli:t{id}', 'implement', 'implement', '{state}', 'cli', 'x');
             INSERT INTO task_ends (task, generation, state, created, ended, run)
               VALUES ({id}, 1, '{state}', strftime('%Y-%m-%dT%H:%M:%SZ', '{ended}', '-2 hours'),
                 '{ended}', 0);"
        ));
    }

    /// The merged close of pull request `pull` at `time`, owned by task `task`.
    fn merged(&self, task: i64, pull: u64, time: &str) {
        let data = json!({ "repo": "o/r", "pull_request": pull, "merged": true,
                           "merge_commit": format!("{pull:040x}"), "base_branch": "main" });
        self.sql(&format!(
            "INSERT INTO inbox (id, type, subject, time, data, links, outcome)
               VALUES (lower(hex(randomblob(16))), 'github.pull_request.closed', 'o/r#{pull}',
                 '{time}', '{data}', '[]', 'stored');
             INSERT OR IGNORE INTO owns (task, resource) VALUES ({task}, 'github:o/r#{pull}');"
        ));
    }

    /// The lines the sweep counted for pull request `pull`.
    fn lines(&self, pull: u64, added: i64, deleted: i64) {
        self.sql(&format!(
            "INSERT INTO merge_lines (pull_request, added, deleted, generated, tried)
               VALUES ('o/r#{pull}', {added}, {deleted}, 0, '{NOW}');"
        ));
    }
}

fn succeeded(output: &Output) {
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn a_day_counts_the_lines_of_its_merged_tasks_and_its_ended_and_requested_tasks() {
    let setup = Setup::new("day");
    setup.step("2026-11-16T08:00:00.000Z", 2_000_000);
    setup.ended(1, "done", "2026-11-16T10:00:00.000Z");
    setup.ended(2, "done", "2026-11-16T11:00:00.000Z");
    setup.ended(3, "dropped", "2026-11-16T12:00:00.000Z");
    setup.merged(1, 1, "2026-11-16T09:55:00Z");
    setup.merged(2, 2, "2026-11-16T10:55:00Z");
    setup.lines(1, 120, 30);
    setup.lines(2, 80, 10);

    assert_eq!(
        setup.day("2026-11-16"),
        json!({
            "day": "2026-11-16", "cost_usd": 2.0,
            "tokens": { "input": 2_000_000, "output": 0, "cache_read": 0, "cache_write": 0 },
            "unpriced": [], "unknown": 0, "merges": 2, "added": 200, "deleted": 40,
            "lines_unknown": 0, "done": 2, "dropped": 1, "requested": 3, "missing": [],
            "landed": [
                { "pull_request": "o/r#1", "title": null }, { "pull_request": "o/r#2", "title": null },
            ],
            "landed_more": 0,
            "cost_per_1k_added_usd": 10.0,
        })
    );
    assert_eq!(
        setup.row("2026-11-16"),
        "2026-11-16\t$2.000000\t-\t2\t200\t40\t2\t1\t3\t$10.000000"
    );
}

#[test]
fn a_stack_counts_each_pull_request_once_however_often_it_closed() {
    let setup = Setup::new("stack");
    setup.ended(1, "done", "2026-11-16T12:00:00.000Z");
    setup.merged(1, 1, "2026-11-16T09:00:00Z");
    setup.merged(1, 2, "2026-11-16T10:00:00Z");
    // The poll stored the second merge's close again.
    setup.merged(1, 2, "2026-11-16T10:00:00Z");
    setup.lines(1, 50, 5);
    setup.lines(2, 30, 0);

    let day = setup.day("2026-11-16");

    assert_eq!(
        [&day["merges"], &day["added"], &day["deleted"], &day["done"]],
        [2, 80, 5, 1]
    );
}

#[test]
fn unknown_lines_read_unknown_and_the_ratio_says_which_part_it_left_out() {
    let setup = Setup::new("unknown");
    // Monday: one merge counted and one the clone lacked. Tuesday: no merge counted.
    setup.step("2026-11-16T08:00:00.000Z", 1_000_000);
    setup.merged(1, 1, "2026-11-16T09:00:00Z");
    setup.merged(2, 2, "2026-11-16T10:00:00Z");
    setup.lines(1, 100, 20);
    setup.sql(
        "INSERT INTO merge_lines (pull_request, added, deleted, generated, tried)
           VALUES ('o/r#2', NULL, NULL, NULL, '2026-11-17T10:00:00Z');",
    );
    setup.step("2026-11-17T08:00:00.000Z", 1_000_000);
    setup.merged(3, 3, "2026-11-17T09:00:00Z");

    let monday = setup.day("2026-11-16");
    let tuesday = setup.day("2026-11-17");

    assert_eq!(
        [
            &monday["added"],
            &monday["lines_unknown"],
            &monday["cost_per_1k_added_usd"]
        ],
        [&json!(100), &json!(1), &json!(10.0)]
    );
    assert_eq!(
        [
            &tuesday["added"],
            &tuesday["deleted"],
            &tuesday["lines_unknown"],
            &tuesday["cost_per_1k_added_usd"]
        ],
        [&Value::Null, &Value::Null, &json!(1), &Value::Null]
    );
    assert_eq!(
        setup.row("2026-11-16"),
        "2026-11-16\t$1.000000\tlines unknown for 1 merge\t2\t100\t20\t0\t0\t0\t$10.000000"
    );
    assert_eq!(
        setup.row("2026-11-17"),
        "2026-11-17\t$1.000000\tlines unknown for 1 merge\t1\t-\t-\t0\t0\t0\t-"
    );
}
