#[allow(dead_code)]
mod harness;

mod tmux_dir;

use serde_json::{Value, json};
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::Duration;
use tmux_dir::TmuxDir;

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

const SERVE: &str =
    "name = \"demo\"\n\n[serve]\nlisten = \"127.0.0.1:0\"\ntoken_env = \"TEST_TOKEN\"\n";

/// $1 per million input tokens.
const PRICES: &str = "[m1]\ninput = 1.0\noutput = 0.0\ncache_read = 0.0\ncache_write = 0.0\n";

const TOKEN: &str = "s3cret-token";

/// Tuesday noon in Paris. This week started on Monday 00:00, Sunday 23:00 UTC, and the previous
/// window on Monday 9 November.
const NOW: &str = "2026-11-17T11:00:00Z";

/// A factory of three runners, `box`, this machine, `laptop` and `server`, on a clock fixed at
/// `NOW` in Paris. Dropping it kills the server it started.
struct Setup {
    dir: PathBuf,
    server: Option<Child>,
    tmux: TmuxDir,
}

impl Setup {
    fn new(name: &str) -> Self {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("costs-machines")
            .join(name);
        priory_runtime::runtime::remove_sealed(&dir);
        let mut files = vec![
            ("factory/factory.toml", SERVE),
            ("factory/prices.toml", PRICES),
            ("factory/agents/implementer/agent.md", AGENT),
            ("factory/workflows/implement.toml", WORKFLOW),
        ];
        let runner = "platform = { os = \"linux\" }\n";
        for path in [
            "factory/runners/box.toml",
            "factory/runners/laptop.toml",
            "factory/runners/server.toml",
        ] {
            files.push((path, runner));
        }
        for (path, content) in files {
            let file = dir.join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, content).unwrap();
        }
        let setup = Setup {
            tmux: TmuxDir::new(&dir),
            dir,
            server: None,
        };
        succeeded(&setup.priory(&["tasks"]));
        // `server` is live unless a test says otherwise, so only the runner under test is missing.
        setup.sql(&format!(
            "INSERT INTO runner (id, name) VALUES (1, 'box');
             INSERT INTO leases (runner, alive) VALUES ('server', unixepoch('{NOW}'));"
        ));
        setup
    }

    fn factory(&self) -> String {
        self.dir.join("factory").to_str().unwrap().to_owned()
    }

    fn command(&self) -> Command {
        let mut command = harness::priory();
        command
            .env_remove("TMUX")
            .env("TMUX_TMPDIR", self.tmux.path())
            .env("HERDR_BUS_DB", self.dir.join("bus.db"))
            .env("PRIORY_DB", self.dir.join("priory.db"))
            .env("PRIORY_HOME", self.dir.join("home"))
            .env("TEST_TOKEN", TOKEN)
            .env("TZ", "Europe/Paris")
            .env("PRIORY_NOW", NOW);
        command
    }

    fn priory(&self, args: &[&str]) -> Output {
        self.command().args(args).output().unwrap()
    }

    fn costs(&self, args: &[&str]) -> Value {
        let factory = self.factory();
        let output = self.priory(&[&["costs", &factory, "--json"][..], args].concat());
        succeeded(&output);
        serde_json::from_slice(&output.stdout).unwrap()
    }

    fn sql(&self, sql: &str) {
        rusqlite::Connection::open(self.dir.join("priory.db"))
            .unwrap()
            .execute_batch(sql)
            .unwrap();
    }

    /// A model step of this machine at `time` on task `task`, of `millions` input tokens.
    fn step(&self, task: i64, time: &str, millions: i64) {
        let data = json!({
            "workflow": "implement", "task": task.to_string(), "step": "implement",
            "decider": "model", "model": "m1", "machine": "box",
            "tokens": { "input": millions * 1_000_000, "output": 0, "cache_read": 0, "cache_write": 0 },
        });
        self.sql(&format!(
            "INSERT INTO trace (id, type, time, event) VALUES (lower(hex(randomblob(16))),
               'factory.step.ended', '{time}', json_object('data', json('{data}')))"
        ));
    }

    /// The cost message `runner` sent for its record at `time` of task `key`, of `cents` cents.
    fn sent(&self, runner: &str, key: &str, time: &str, cents: i64) {
        let data = json!({
            "runner": runner, "type": "factory.step.ended", "time": time, "key": key,
            "workflow": "implement", "step": "implement", "agent": "implementer", "model": "m1",
            "machine": null, "repo": null, "lane": null,
            "tokens": { "input": cents * 10_000, "output": 0, "cache_read": 0, "cache_write": 0 },
        });
        self.sql(&format!(
            "INSERT INTO inbox (id, type, subject, time, data, links, outcome)
             VALUES (lower(hex(randomblob(16))), 'priory.step.cost', '{key}', '{NOW}', '{data}',
               '[]', 'noted')"
        ));
    }

    /// Runner `runner`'s lease, last renewed at `time`.
    fn seen(&self, runner: &str, time: &str) {
        self.sql(&format!(
            "INSERT OR REPLACE INTO leases (runner, alive) VALUES ('{runner}', unixepoch('{time}'))"
        ));
    }

    /// The merged close of pull request `pull`, titled `title`, which task 1 owns.
    fn merged(&self, pull: u64, time: &str, title: &str) {
        let data = json!({ "repo": "o/r", "pull_request": pull, "merged": true, "title": title });
        self.sql(&format!(
            "PRAGMA foreign_keys = OFF;
             INSERT INTO inbox (id, type, subject, time, data, links, outcome)
               VALUES (lower(hex(randomblob(16))), 'github.pull_request.closed', 'o/r#{pull}',
                 '{time}', '{data}', '[]', 'stored');
             INSERT OR IGNORE INTO owns (task, resource) VALUES (1, 'github:o/r#{pull}');"
        ));
    }

    /// Starts `priory serve` and returns the address it prints once it listens.
    fn serve(&mut self) -> String {
        let mut child = self
            .command()
            .args(["serve", &self.factory()])
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut stderr = BufReader::new(child.stderr.take().unwrap());
        self.server = Some(child);
        loop {
            let mut line = String::new();
            assert!(stderr.read_line(&mut line).unwrap() > 0, "serve exited");
            if let Some(address) = line.trim().strip_prefix("priory: serving on http://") {
                return address.to_owned();
            }
        }
    }
}

impl Drop for Setup {
    fn drop(&mut self) {
        if let Some(mut server) = self.server.take() {
            let _ = server.kill();
            let _ = server.wait();
        }
    }
}

fn succeeded(output: &Output) {
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// `GET path` with the token, as the status code and the body as JSON, or null.
fn get(address: &str, path: &str) -> (u16, Value) {
    let mut stream = TcpStream::connect(address).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    write!(
        stream,
        "GET {path} HTTP/1.1\r\nHost: {address}\r\nAuthorization: Bearer {TOKEN}\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    let status = response[9..12].parse().unwrap();
    let body = response.split_once("\r\n\r\n").map_or("", |(_, body)| body);
    (status, serde_json::from_str(body).unwrap_or(Value::Null))
}

/// Each day as its date, cost and the runners it lacks.
fn days(costs: &Value) -> Vec<(String, Value, Value)> {
    costs["days"]
        .as_array()
        .unwrap()
        .iter()
        .map(|day| {
            let date = day["day"].as_str().unwrap().to_owned();
            (date, day["cost_usd"].clone(), day["missing"].clone())
        })
        .collect()
}

fn day<'a>(costs: &'a Value, date: &str) -> &'a Value {
    let days = costs["days"].as_array().unwrap();
    days.iter().find(|day| day["day"] == date).unwrap()
}

#[test]
fn a_machine_counts_only_that_runners_costs_and_merges_and_another_runners_tasks_are_unknown() {
    let mut setup = Setup::new("per-machine");
    setup.seen("laptop", NOW);
    setup.step(1, "2026-11-16T09:00:00.000Z", 1);
    setup.sent("laptop", "cli:7", "2026-11-16T10:00:00.000Z", 200);
    setup.sent("laptop", "cli:7", "2026-11-17T08:00:00.000Z", 400);
    setup.merged(1, "2026-11-16T12:00:00Z", "Show the VAT");
    setup.sql(
        "INSERT INTO remote_merges (pull_request, runner, key, time)
           VALUES ('o/r#2', 'laptop', 'cli:7', '2026-11-16T13:00:00.000Z')",
    );

    let all = setup.costs(&[]);
    let laptop = setup.costs(&["--machine", "laptop"]);
    let own = setup.costs(&["--machine", "box"]);

    let no = json!([]);
    assert_eq!(
        days(&all),
        [
            ("2026-11-16".to_owned(), json!(3.0), no.clone()),
            ("2026-11-17".to_owned(), json!(4.0), no.clone())
        ]
    );
    assert_eq!(
        days(&laptop),
        [
            ("2026-11-16".to_owned(), json!(2.0), no.clone()),
            ("2026-11-17".to_owned(), json!(4.0), no.clone())
        ]
    );
    assert_eq!(
        days(&own),
        [("2026-11-16".to_owned(), json!(1.0), no.clone())]
    );
    let merges = |costs: &Value| day(costs, "2026-11-16")["merges"].clone();
    assert_eq!([merges(&all), merges(&laptop), merges(&own)], [2, 1, 1]);
    // Only this machine knows its tasks ended and requested: another runner's read null, never 0.
    let done = |costs: &Value| day(costs, "2026-11-16")["done"].clone();
    assert_eq!(
        [done(&all), done(&laptop), done(&own)],
        [json!(0), Value::Null, json!(0)]
    );

    let address = setup.serve();
    assert_eq!(get(&address, "/api/costs?machine=laptop"), (200, laptop));
    for path in [
        "/api/costs?machine=desktop",
        "/api/costs?machine=",
        "/api/attention?machine=laptop",
    ] {
        assert_eq!(get(&address, path).0, 400, "{path}");
    }
}

#[test]
fn an_away_runners_days_after_its_last_cost_are_unknown_until_its_late_costs_fill_them() {
    let mut setup = Setup::new("late");
    // The laptop went offline on Friday, after its Thursday costs reached this machine.
    setup.seen("laptop", "2026-11-13T08:00:00Z");
    setup.sent("laptop", "cli:7", "2026-11-12T10:00:00.000Z", 100);

    let all = setup.costs(&[]);
    let laptop = setup.costs(&["--machine", "laptop"]);

    let lacks = json!(["laptop"]);
    let unknown: Vec<_> = [
        "2026-11-13",
        "2026-11-14",
        "2026-11-15",
        "2026-11-16",
        "2026-11-17",
    ]
    .map(|date| (date.to_owned(), Value::Null, lacks.clone()))
    .into_iter()
    .collect();
    let known = ("2026-11-12".to_owned(), json!(1.0), json!([]));
    assert_eq!(days(&laptop), [&[known][..], &unknown].concat());
    let text = setup.priory(&["costs", &setup.factory(), "--machine", "laptop"]);
    let text = String::from_utf8(text.stdout).unwrap();
    assert!(
        text.contains("2026-11-13\t-\tno costs here yet from laptop\t0\t0\t0\t-\t-\t-\t-\n"),
        "{text}"
    );
    // Across machines the day is not unknown: it names the machine its cost leaves out.
    assert_eq!(day(&all, "2026-11-16")["cost_usd"], 0.0);
    assert_eq!(day(&all, "2026-11-16")["missing"], lacks);
    assert_eq!(
        [&all["current"]["missing"], &all["previous"]["missing"]],
        [&lacks, &lacks]
    );

    let address = setup.serve();
    let (_, revision) = get(&address, "/api/events?since=0&timeout=0");
    let revision = revision["revision"].as_i64().unwrap();
    // The laptop is back, and sends Monday's cost.
    setup.seen("laptop", NOW);
    setup.sent("laptop", "cli:7", "2026-11-16T09:00:00.000Z", 300);

    let (_, moved) = get(&address, &format!("/api/events?since={revision}&timeout=0"));
    assert_ne!(moved["revision"].as_i64().unwrap(), revision);
    let (_, laptop) = get(&address, "/api/costs?machine=laptop");
    assert_eq!(
        days(&laptop),
        [
            ("2026-11-12".to_owned(), json!(1.0), json!([])),
            ("2026-11-16".to_owned(), json!(3.0), json!([]))
        ]
    );
    assert_eq!(laptop["current"]["missing"], json!([]));
}

#[test]
fn a_runner_that_never_sent_a_cost_lacks_every_day_while_away_and_none_while_live() {
    let setup = Setup::new("never");
    setup.sql("DELETE FROM leases WHERE runner = 'server'");

    let away = setup.costs(&["--machine", "server"]);
    setup.seen("server", NOW);
    let live = setup.costs(&["--machine", "server"]);

    let dates: Vec<_> = days(&away).into_iter().map(|(date, ..)| date).collect();
    assert_eq!(dates.first().map(String::as_str), Some("2026-11-09"));
    assert_eq!(dates.last().map(String::as_str), Some("2026-11-17"));
    assert_eq!(dates.len(), 9);
    assert!(
        days(&away)
            .iter()
            .all(|(_, cost, missing)| cost.is_null() && *missing == json!(["server"]))
    );
    assert_eq!(days(&live), []);
    assert_eq!(live["current"]["cost_usd"], 0.0);
}

#[test]
fn the_costliest_tasks_sum_a_task_that_ran_on_two_machines() {
    let setup = Setup::new("tasks");
    setup.seen("laptop", NOW);
    setup.sql(
        "INSERT INTO tasks (id, key, workflow, step, state, trigger, source, tldr)
           VALUES (1, 'cli:1', 'implement', 'implement', 'running', 'cli', 'm1',
             'Fix the bill' || char(10) || 'Then the totals')",
    );
    setup.step(1, "2026-11-16T09:00:00.000Z", 1);
    setup.sent("laptop", "cli:1", "2026-11-16T10:00:00.000Z", 200);
    for task in 2..=22 {
        setup.sent(
            "laptop",
            &format!("cli:{task}"),
            "2026-11-16T11:00:00.000Z",
            task,
        );
    }

    let costs = setup.costs(&["--by", "task"]);

    let split = costs["split"].as_array().unwrap();
    assert_eq!(split.len(), 20);
    assert_eq!(
        [
            &split[0]["task"],
            &split[0]["cost_usd"],
            &split[0]["title"],
            &split[0]["machines"]
        ],
        [
            &json!("cli:1"),
            &json!(3.0),
            &json!("Fix the bill"),
            &json!(["box", "laptop"])
        ]
    );
    assert_eq!(
        [&split[1]["task"], &split[1]["title"], &split[19]["task"]],
        [&json!("cli:22"), &Value::Null, &json!("cli:4")]
    );
    assert_eq!(
        [
            &costs["split_rest"]["tasks"],
            &costs["split_rest"]["cost_usd"]
        ],
        [&json!(2), &json!(0.05)]
    );
}

#[test]
fn a_day_is_the_local_date_of_its_records_merges_and_missing_costs() {
    let setup = Setup::new("local-day");
    // Monday 00:30 in Paris: the laptop's last cost is on Monday, so only Tuesday is unknown.
    setup.seen("laptop", "2026-11-16T00:00:00Z");
    setup.sent("laptop", "cli:7", "2026-11-15T23:30:00.000Z", 100);
    // Sunday 23:30 in Paris, and Monday 00:10.
    setup.merged(1, "2026-11-15T22:30:00Z", "Show the VAT");
    for (pull, minute) in [(2, 10), (3, 20), (4, 30), (5, 40)] {
        let title = format!("Merge {pull}\nwith a body");
        setup.merged(pull, &format!("2026-11-15T23:{minute}:00Z"), &title);
    }

    let costs = setup.costs(&[]);

    let missing: Vec<_> = days(&costs)
        .into_iter()
        .map(|(date, _, missing)| (date, missing))
        .collect();
    assert_eq!(
        missing,
        [
            ("2026-11-15".to_owned(), json!([])),
            ("2026-11-16".to_owned(), json!([])),
            ("2026-11-17".to_owned(), json!(["laptop"]))
        ]
    );
    assert_eq!(day(&costs, "2026-11-16")["cost_usd"], 1.0);
    assert_eq!(
        [&costs["previous"]["merges"], &costs["current"]["merges"]],
        [1, 4]
    );
    assert_eq!(
        day(&costs, "2026-11-15")["landed"],
        json!([{ "pull_request": "o/r#1", "title": "Show the VAT" }])
    );
    let monday = day(&costs, "2026-11-16");
    assert_eq!(
        [&monday["landed"], &monday["landed_more"]],
        [
            &json!([
                { "pull_request": "o/r#2", "title": "Merge 2" },
                { "pull_request": "o/r#3", "title": "Merge 3" },
                { "pull_request": "o/r#4", "title": "Merge 4" }
            ]),
            &json!(1)
        ]
    );
}
