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

const PRICES: &str = "[m1]\ninput = 1.0\noutput = 2.0\ncache_read = 0.1\ncache_write = 1.25\n";

const TOKEN: &str = "s3cret-token";

/// Tuesday noon in Paris, where the week started on Monday 00:00, Sunday 23:00 UTC.
const NOW: &str = "2026-11-17T11:00:00Z";

/// A factory with prices, a state file and Priory home under the test's own directory, on a clock
/// fixed at `NOW` in Paris. Dropping it kills the server it started.
struct Setup {
    dir: PathBuf,
    server: Option<Child>,
    tmux: TmuxDir,
}

impl Setup {
    fn new(name: &str) -> Self {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("costs")
            .join(name);
        priory_runtime::runtime::remove_sealed(&dir);
        let files = [
            ("factory/factory.toml", SERVE),
            ("factory/prices.toml", PRICES),
            ("factory/agents/implementer/agent.md", AGENT),
            ("factory/workflows/implement.toml", WORKFLOW),
        ];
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

    /// `priory costs FACTORY <args>`, which must succeed, as its standard output.
    fn costs(&self, args: &[&str]) -> String {
        let factory = self.factory();
        let output = self.priory(&[&["costs", &factory][..], args].concat());
        succeeded(&output);
        String::from_utf8(output.stdout).unwrap()
    }

    fn costs_json(&self, args: &[&str]) -> Value {
        serde_json::from_str(&self.costs(&[args, &["--json"]].concat())).unwrap()
    }

    fn db(&self) -> rusqlite::Connection {
        rusqlite::Connection::open(self.dir.join("priory.db")).unwrap()
    }

    /// Appends a model step's record at `time`, with `tokens` of `model`, or none.
    fn step(&self, time: &str, model: &str, tokens: Option<[i64; 4]>) {
        let mut data = json!({
            "workflow": "implement", "task": "1", "step": "implement", "decider": "model",
            "outcome": "passed", "model": model, "machine": "box",
        });
        if let Some([input, output, cache_read, cache_write]) = tokens {
            data["tokens"] = json!({
                "input": input, "output": output, "cache_read": cache_read,
                "cache_write": cache_write,
            });
        }
        self.db()
            .execute(
                "INSERT INTO trace (id, type, time, event) VALUES
                 (lower(hex(randomblob(16))), 'factory.step.ended', ?1, json_object('data', json(?2)))",
                [time, &data.to_string()],
            )
            .unwrap();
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

#[test]
fn costs_compare_this_week_from_monday_in_the_local_timezone_with_last_week() {
    let setup = Setup::new("weeks");
    // Monday 00:30 in Paris, so this week; then Sunday 23:30 in Paris, so last week.
    setup.step(
        "2026-11-15T23:30:00.000Z",
        "m1",
        Some([1_000_000, 500_000, 0, 0]),
    );
    setup.step("2026-11-15T22:30:00.000Z", "m1", Some([3_000_000, 0, 0, 0]));
    setup.step("2026-11-14T10:00:00.000Z", "m1", Some([0, 1_000_000, 0, 0]));
    // The week before last, and a record after now, count in neither.
    setup.step("2026-11-08T22:30:00.000Z", "m1", Some([9_000_000, 0, 0, 0]));
    setup.step("2026-11-17T12:00:00.000Z", "m1", Some([9_000_000, 0, 0, 0]));

    let costs = setup.costs_json(&[]);

    assert_eq!(
        [&costs["current"], &costs["previous"]],
        [
            &json!({ "since": "2026-11-15T23:00:00.000Z", "since_day": "2026-11-16",
                     "until": "2026-11-17T11:00:00.000Z",
                     "cost_usd": 2.0, "tokens": { "input": 1_000_000, "output": 500_000,
                     "cache_read": 0, "cache_write": 0 }, "unpriced": [], "unknown": 0,
                     "merges": 0, "missing": [] }),
            &json!({ "since": "2026-11-08T23:00:00.000Z", "since_day": "2026-11-09",
                     "until": "2026-11-15T23:00:00.000Z",
                     "cost_usd": 5.0, "tokens": { "input": 3_000_000, "output": 1_000_000,
                     "cache_read": 0, "cache_write": 0 }, "unpriced": [], "unknown": 0,
                     "merges": 0, "missing": [] }),
        ]
    );
    let days: Vec<_> = costs["days"]
        .as_array()
        .unwrap()
        .iter()
        .map(|day| {
            (
                day["day"].as_str().unwrap(),
                day["cost_usd"].as_f64().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        days,
        [
            ("2026-11-14", 2.0),
            ("2026-11-15", 3.0),
            ("2026-11-16", 2.0)
        ]
    );
    let text = setup.costs(&[]);
    assert!(
        text.contains(
            "current\t2026-11-15T23:00:00.000Z\t2026-11-17T11:00:00.000Z\t$2.000000\t-\t0\n"
        ),
        "{text}"
    );
    assert!(
        text.contains(
            "previous\t2026-11-08T23:00:00.000Z\t2026-11-15T23:00:00.000Z\t$5.000000\t-\t0\n"
        ),
        "{text}"
    );
    assert!(
        text.contains("2026-11-15\t$3.000000\t-\t0\t0\t0\t0\t0\t0\t-\n"),
        "{text}"
    );
}

#[test]
fn since_takes_only_an_rfc_3339_instant_or_a_duration() {
    let setup = Setup::new("since-forms");
    let factory = setup.factory();

    for since in ["12:00", "2026-11-16", "now", "2461000", "-7 days", "7"] {
        let output = setup.priory(&["costs", &factory, "--since", since]);
        assert!(!output.status.success(), "{since} was taken");
        assert_eq!(
            String::from_utf8(output.stderr).unwrap(),
            format!(
                "priory costs: --since {since:?} is neither an RFC 3339 instant nor a duration such as 7 days\n"
            )
        );
    }
    for (since, start) in [
        ("3 days", "2026-11-14T11:00:00.000Z"),
        ("36h", "2026-11-15T23:00:00.000Z"),
        ("2026-11-16T00:00:00+01:00", "2026-11-15T23:00:00.000Z"),
    ] {
        let costs = setup.costs_json(&["--since", since]);
        assert_eq!(costs["current"]["since"], start, "{since}");
    }
}

#[test]
fn a_window_names_the_local_date_it_starts_on() {
    let setup = Setup::new("since-day");

    let costs = setup.costs_json(&[]);

    // Monday 00:00 in Paris is Sunday 23:00 UTC.
    assert_eq!(costs["current"]["since"], "2026-11-15T23:00:00.000Z");
    assert_eq!(costs["current"]["since_day"], "2026-11-16");
    assert_eq!(costs["previous"]["since_day"], "2026-11-09");
}

#[test]
fn costs_by_model_price_each_model_and_list_unpriced_tokens_apart() {
    let setup = Setup::new("by-model");
    setup.step(
        "2026-11-16T09:00:00.000Z",
        "m1",
        Some([1_000_000, 0, 1_000_000, 0]),
    );
    setup.step("2026-11-16T10:00:00.000Z", "m2", Some([1_000, 500, 0, 0]));
    setup.step("2026-11-16T11:00:00.000Z", "m1", None);

    let costs = setup.costs_json(&["--by", "model"]);

    let tokens = |input, output, cache_read| json!({ "input": input, "output": output, "cache_read": cache_read, "cache_write": 0 });
    assert_eq!(
        costs["split"],
        json!([
            { "model": "m1", "cost_usd": 1.1, "tokens": tokens(1_000_000, 0, 1_000_000),
              "unpriced": [], "unknown": 1 },
            { "model": "m2", "cost_usd": null, "tokens": tokens(1_000, 500, 0),
              "unpriced": [{ "model": "m2", "tokens": tokens(1_000, 500, 0) }], "unknown": 0 },
        ])
    );
    assert_eq!(costs["current"]["cost_usd"], 1.1);
    assert_eq!(
        costs["current"]["unpriced"],
        json!([{ "model": "m2", "tokens": tokens(1_000, 500, 0) }])
    );
    let text = setup.costs(&["--by", "model"]);
    assert!(
        text.contains("model\tcost\tnotes\nm1\t$1.100000\ttokens unknown for 1 record\nm2\t-\tprice missing for m2: 1500 tokens\n"),
        "{text}"
    );
}

#[test]
fn merges_per_day_count_only_the_merged_pull_requests_a_task_owned() {
    let setup = Setup::new("merges");
    let db = setup.db();
    // The owning tasks matter only through `owns`, so they are left out. Task 3 owns its branch,
    // as a worker's task does, and #1's second merged close is the same merge.
    db.execute_batch(
        "PRAGMA foreign_keys = OFF;
         INSERT INTO owns (task, resource) VALUES (1, 'github:o/r#1'), (1, 'github:o/r#2'),
           (2, 'github:o/r#4'), (3, 'github:o/r@priory/x');
         INSERT INTO inbox (id, type, subject, time, data, links, outcome) VALUES
           ('m1', 'github.pull_request.closed', 'o/r#1', '2026-11-16T09:00:00Z',
            '{\"merged\":true}', '[]', 'stored'),
           ('m2', 'github.pull_request.closed', 'o/r#2', '2026-11-16T09:00:00Z',
            '{\"merged\":false}', '[]', 'stored'),
           ('m3', 'github.pull_request.closed', 'o/r#3', '2026-11-16T09:00:00Z',
            '{\"merged\":true}', '[]', 'stored'),
           ('m4', 'github.pull_request.closed', 'o/r#4', '2026-11-15T22:30:00Z',
            '{\"merged\":true}', '[]', 'stored'),
           ('m5', 'github.pull_request.closed', 'o/r#5', '2026-11-16T10:00:00Z',
            '{\"merged\":true,\"repo\":\"o/r\",\"head_branch\":\"priory/x\"}', '[]', 'stored'),
           ('m6', 'github.pull_request.closed', 'o/r#1', '2026-11-17T08:00:00Z',
            '{\"merged\":true}', '[]', 'stored');",
    )
    .unwrap();

    let costs = setup.costs_json(&[]);

    assert_eq!(
        [&costs["current"]["merges"], &costs["previous"]["merges"]],
        [2, 1]
    );
    let days: Vec<_> = costs["days"]
        .as_array()
        .unwrap()
        .iter()
        .map(|day| {
            (
                day["day"].as_str().unwrap(),
                day["merges"].as_i64().unwrap(),
            )
        })
        .collect();
    assert_eq!(days, [("2026-11-15", 1), ("2026-11-16", 2)]);
    assert_eq!(costs["days"][0]["cost_usd"], 0.0);
}

/// `GET path` with the token, as the status code and body.
fn get(address: &str, path: &str) -> (u16, String) {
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
    (status, body.to_owned())
}

#[test]
fn the_costs_endpoint_answers_what_costs_json_prints() {
    let mut setup = Setup::new("endpoint");
    setup.step("2026-11-16T09:00:00.000Z", "m1", Some([1_000_000, 0, 0, 0]));
    setup.step("2026-11-10T09:00:00.000Z", "m2", Some([1_000, 0, 0, 0]));
    let address = setup.serve();

    for (path, args) in [
        ("/api/costs", vec![]),
        (
            "/api/costs?since=3%20days&by=machine",
            vec!["--since", "3 days", "--by", "machine"],
        ),
    ] {
        let (status, body) = get(&address, path);
        assert_eq!(status, 200, "{path}: {body}");
        let served: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(served, setup.costs_json(&args), "{path}");
    }
    for path in [
        "/api/costs?by=colour",
        "/api/costs?since=soon",
        "/api/costs?who=me",
        "/api/costs?since=%zz",
        "/api/costs?since=2026-11-18T00:00:00Z",
        "/api/costs?since=2026",
    ] {
        assert_eq!(get(&address, path).0, 400, "{path}");
    }
}

#[test]
fn at_monday_midnight_this_week_is_empty_and_last_week_is_whole() {
    let setup = Setup::new("monday");
    setup.step("2026-11-15T22:30:00.000Z", "m1", Some([3_000_000, 0, 0, 0]));

    let output = setup
        .command()
        .env("PRIORY_NOW", "2026-11-15T23:00:00Z")
        .args(["costs", &setup.factory(), "--json"])
        .output()
        .unwrap();

    succeeded(&output);
    let costs: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        [
            &costs["current"]["cost_usd"],
            &costs["previous"]["cost_usd"]
        ],
        [0.0, 3.0]
    );
}

#[test]
fn costs_count_each_scorers_verdicts_in_the_window_by_the_split() {
    let setup = Setup::new("scores");
    let score = |time: &str, run: &str, machine: &str, scorer: &str, verdict: &str| {
        let data = json!({
            "workflow": "implement", "task": "1", "run": run, "step": "implement",
            "machine": machine, "scorer": scorer, "kind": "outcome", "verdict": verdict,
            "reason": "why",
        });
        setup
            .db()
            .execute(
                "INSERT INTO trace (id, type, time, event) VALUES
                 (lower(hex(randomblob(16))), 'factory.run.scored', ?1, json_object('data', json(?2)))",
                [time, &data.to_string()],
            )
            .unwrap();
    };
    score("2026-11-16T09:00:00.000Z", "1", "box", "gate", "fail");
    // Scored again, so the run counts once, as its latest score.
    score("2026-11-16T10:00:00.000Z", "1", "box", "gate", "pass");
    score("2026-11-16T10:00:00.000Z", "2", "box", "gate", "error");
    score(
        "2026-11-16T10:00:00.000Z",
        "3",
        "rig",
        "gate",
        "not applicable",
    );
    score("2026-11-16T10:00:00.000Z", "3", "rig", "passed", "fail");
    // Last week counts in neither split.
    score("2026-11-10T10:00:00.000Z", "4", "box", "gate", "pass");

    let by_machine = setup.costs_json(&["--by", "machine"]);

    let counts = |pass, fail, error, not_applicable| json!({ "pass": pass, "fail": fail, "error": error, "not_applicable": not_applicable });
    let expected = vec![
        ("box", "gate", counts(1, 0, 1, 0)),
        ("rig", "gate", counts(0, 0, 0, 1)),
        ("rig", "passed", counts(0, 1, 0, 0)),
    ]
    .into_iter()
    .map(|(machine, scorer, mut row)| {
        row["machine"] = json!(machine);
        row["scorer"] = json!(scorer);
        row
    })
    .collect::<Vec<_>>();
    assert_eq!(by_machine["scores"], json!(expected));
    // A score takes the model of its run's step record.
    setup
        .db()
        .execute(
            "INSERT INTO trace (id, type, time, event) VALUES ('s3', 'factory.step.ended',
             '2026-11-16T09:30:00.000Z', json_object('data', json_object('run', '3', 'model', 'm1')))",
            [],
        )
        .unwrap();
    let models: Vec<_> = setup.costs_json(&["--by", "model"])["scores"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| format!("{} {}", row["model"], row["scorer"]))
        .collect();
    assert_eq!(
        models,
        [r#""-" "gate""#, r#""m1" "gate""#, r#""m1" "passed""#]
    );
    assert_eq!(
        setup.costs_json(&[])["scores"],
        json!([
            { "workflow": "implement", "scorer": "gate", "pass": 1, "fail": 0, "error": 1, "not_applicable": 1 },
            { "workflow": "implement", "scorer": "passed", "pass": 0, "fail": 1, "error": 0, "not_applicable": 0 },
        ])
    );
    let text = setup.costs(&[]);
    assert!(
        text.ends_with(
            "workflow\tcost\tnotes\n\nworkflow\tscorer\tpass\tfail\terror\tnot_applicable\n\
             implement\tgate\t1\t0\t1\t1\nimplement\tpassed\t0\t1\t0\t0\n"
        ),
        "{text}"
    );
}

#[test]
fn costs_by_lane_split_by_each_tasks_lane() {
    let setup = Setup::new("by-lane");
    let db = setup.db();
    for (id, lane) in [(1, Some("web")), (2, None)] {
        db.execute(
            "INSERT INTO tasks (id, key, workflow, step, state, lane, trigger, source)
             VALUES (?1, 'cli:' || ?1, 'implement', 'implement', 'done', ?2, 'cli', '-')",
            rusqlite::params![id, lane],
        )
        .unwrap();
    }
    setup.step("2026-11-16T09:00:00.000Z", "m1", Some([1_000_000, 0, 0, 0]));
    db.execute(
        "UPDATE trace SET event = json_set(event, '$.data.task', '2')
         WHERE time = '2026-11-16T09:00:00.000Z'",
        [],
    )
    .unwrap();
    setup.step("2026-11-16T10:00:00.000Z", "m1", Some([0, 1_000_000, 0, 0]));

    let costs = setup.costs_json(&["--by", "lane"]);

    let split: Vec<_> = costs["split"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| (row["lane"].clone(), row["cost_usd"].clone()))
        .collect();
    assert_eq!(
        split,
        [(json!("-"), json!(1.0)), (json!("web"), json!(2.0))]
    );
    let text = setup.costs(&["--by", "lane"]);
    assert!(
        text.contains("lane\tcost\tnotes\n-\t$1.000000\t-\nweb\t$2.000000\t-\n"),
        "{text}"
    );
}

#[test]
fn costs_by_repo_count_a_guide_no_task_holds_under_the_repository_it_names() {
    let setup = Setup::new("by-repo");
    let db = setup.db();
    db.execute(
        "INSERT INTO tasks (id, key, workflow, step, state, repo, trigger, source)
         VALUES (1, 'cli:1', 'implement', 'implement', 'done', 'owner/ours', 'cli', '-')",
        [],
    )
    .unwrap();
    setup.step("2026-11-16T09:00:00.000Z", "m1", Some([0, 1_000_000, 0, 0]));
    let guide = json!({
        "repo": "owner/theirs", "pull_request": 12, "status": "written", "model": "m1",
        "machine": "box",
        "tokens": { "input": 1_000_000, "output": 0, "cache_read": 0, "cache_write": 0 },
    });
    db.execute(
        "INSERT INTO trace (id, type, time, event) VALUES
         ('guide', 'factory.guide.called', '2026-11-16T10:00:00.000Z', json_object('data', json(?1)))",
        [guide.to_string()],
    )
    .unwrap();

    let costs = setup.costs_json(&["--by", "repo"]);

    let split: Vec<_> = costs["split"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| (row["repo"].clone(), row["cost_usd"].clone()))
        .collect();
    assert_eq!(
        split,
        [
            (json!("owner/ours"), json!(2.0)),
            (json!("owner/theirs"), json!(1.0))
        ],
        "{costs}"
    );
}

#[test]
fn costs_show_each_spend_cap_with_what_its_window_spent() {
    let setup = Setup::new("caps");
    fs::write(
        setup.dir.join("factory/factory.toml"),
        format!("{SERVE}\n[caps]\ntask = 5.0\nday = 1.0\nweek = 100.0\n"),
    )
    .unwrap();
    // Monday morning and last Friday: the week counts Monday's, the day neither.
    setup.step("2026-11-16T08:00:00Z", "m1", Some([2_000_000, 0, 0, 0]));
    setup.step("2026-11-14T08:00:00Z", "m1", Some([5_000_000, 0, 0, 0]));
    setup.step("2026-11-17T08:00:00Z", "m1", Some([500_000, 0, 0, 0]));

    let text = setup.costs(&[]);
    let json = setup.costs_json(&[]);

    assert!(
        text.ends_with(
            "\ncap\tperiod\tlimit\tspent\n\
             factory\ttask\t$5.00\t-\n\
             factory\tday\t$1.00\t$0.50\n\
             factory\tweek\t$100.00\t$2.50\n"
        ),
        "{text}"
    );
    assert_eq!(
        json["caps"],
        json!([
            { "scope": "factory", "period": "task", "cap_usd": 5.0, "spent_usd": null, "task": null },
            { "scope": "factory", "period": "day", "cap_usd": 1.0, "spent_usd": 0.5, "task": null },
            { "scope": "factory", "period": "week", "cap_usd": 100.0, "spent_usd": 2.5, "task": null },
        ])
    );
}

#[test]
fn costs_list_each_task_held_at_a_spend_cap() {
    let setup = Setup::new("held");
    let db = setup.db();
    for (id, state) in [(1, "held"), (2, "held"), (3, "ready"), (4, "held")] {
        db.execute(
            "INSERT INTO tasks (id, key, workflow, step, state, trigger, source)
             VALUES (?1, 'cli:' || ?1, 'implement', 'implement', ?2, 'cli', '-')",
            rusqlite::params![id, state],
        )
        .unwrap();
    }
    // Task 1 at a lane's task cap; task 2 held by a person, not a cap; task 3 raised and let go;
    // task 4 at the factory's week cap.
    for (hold, task, cap, met) in [
        (1, 1, Some(("lane:core/intake.task", 5.0, 5.2)), None),
        (2, 2, None, None),
        (
            3,
            3,
            Some(("factory.task", 5.0, 6.0)),
            Some("2026-11-17T10:00:00Z"),
        ),
        (4, 4, Some(("factory.week", 200.0, 203.0)), None),
    ] {
        db.execute(
            "INSERT INTO holds (id, task, reason, kind, resume, met) VALUES (?1, ?2, 'why', 'person', 'ready', ?3)",
            rusqlite::params![hold, task, met],
        )
        .unwrap();
        if let Some((cap, cap_usd, spent_usd)) = cap {
            db.execute(
                "INSERT INTO spend_holds (hold, task, cap, cap_usd, spent_usd) VALUES (?1, ?2, ?3, ?4, ?5)",
                rusqlite::params![hold, task, cap, cap_usd, spent_usd],
            )
            .unwrap();
        }
    }

    let json = setup.costs_json(&[]);

    assert_eq!(
        json["held"],
        json!([
            { "task": 1, "key": "cli:1", "scope": "lane core/intake", "period": "task", "cap_usd": 5.0, "spent_usd": 5.2 },
            { "task": 4, "key": "cli:4", "scope": "factory", "period": "week", "cap_usd": 200.0, "spent_usd": 203.0 },
        ])
    );
}

/// Keeps the cost message runner `runner` sent at `sent` for a record at `time`, as a view-only
/// machine does.
fn sent_cost(
    setup: &Setup,
    runner: &str,
    machine: Option<&str>,
    time: &str,
    sent: &str,
    input: i64,
) {
    let data = json!({
        "runner": runner, "type": "factory.handler.called", "time": time, "key": "cli:7",
        "workflow": "implement", "step": "implement", "agent": "handler", "model": "m1",
        "machine": machine, "repo": null, "lane": null,
        "tokens": { "input": input, "output": 0, "cache_read": 0, "cache_write": 0 },
    });
    setup
        .db()
        .execute(
            "INSERT INTO inbox (id, type, subject, time, data, links, outcome)
             VALUES (lower(hex(randomblob(16))), 'priory.step.cost', 'cli:7', ?1, ?2, '[]', 'noted')",
            [sent, &data.to_string()],
        )
        .unwrap();
}

#[test]
fn a_view_only_machine_counts_each_runners_costs_on_the_day_of_their_record() {
    let setup = Setup::new("runners");
    for runner in ["a", "b"] {
        let file = setup.dir.join(format!("factory/runners/{runner}.toml"));
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, "platform = { os = \"linux\" }\n").unwrap();
    }
    // `a` upgraded on Tuesday and sent its Monday and last-week records then.
    let tuesday = "2026-11-17T10:00:00.000Z";
    sent_cost(
        &setup,
        "a",
        None,
        "2026-11-16T09:00:00.000Z",
        tuesday,
        1_000_000,
    );
    sent_cost(
        &setup,
        "a",
        None,
        "2026-11-10T09:00:00.000Z",
        tuesday,
        4_000_000,
    );
    sent_cost(
        &setup,
        "b",
        Some("box"),
        "2026-11-17T08:00:00.000Z",
        tuesday,
        2_000_000,
    );

    let costs = setup.costs_json(&["--by", "machine"]);

    let usd = |rows: &Value, field: &str| -> Vec<(String, f64)> {
        rows.as_array()
            .unwrap()
            .iter()
            .map(|row| {
                (
                    row[field].as_str().unwrap().to_owned(),
                    row["cost_usd"].as_f64().unwrap(),
                )
            })
            .collect()
    };
    assert_eq!(
        (
            &costs["current"]["cost_usd"],
            &costs["previous"]["cost_usd"]
        ),
        (&json!(3.0), &json!(4.0))
    );
    assert_eq!(
        usd(&costs["days"], "day"),
        [
            ("2026-11-10".to_owned(), 4.0),
            ("2026-11-16".to_owned(), 1.0),
            ("2026-11-17".to_owned(), 2.0)
        ]
    );
    assert_eq!(
        usd(&costs["split"], "machine"),
        [("a".to_owned(), 1.0), ("box".to_owned(), 2.0)]
    );
    assert_eq!(
        costs["runners"],
        json!([
            { "runner": "a", "last_seen": null, "last_cost": "2026-11-16T09:00:00.000Z" },
            { "runner": "b", "last_seen": null, "last_cost": "2026-11-17T08:00:00.000Z" },
        ])
    );
}
