//! The load test's state: a factory, a seed of hundreds of tasks, thousands of inbox events,
//! hundreds of asks and thousands of trace records, and the commands and reads that time it.
//! `LOAD_SCALE` multiplies every count.

use super::harness;

use herdr_bus::{Bus, Message, Output};
use serde_json::json;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output as Exit, Stdio};
use std::time::{Duration, Instant};

pub const NEW_ISSUES: u64 = 100;

pub struct Counts {
    pub tasks: i64,
    pub inbox_events: i64,
    pub asks: i64,
    pub trace_records: i64,
}

pub fn counts() -> Counts {
    let scale = std::env::var("LOAD_SCALE")
        .map(|scale| scale.parse().expect("LOAD_SCALE is a whole number"))
        .unwrap_or(1);
    Counts {
        tasks: 500 * scale,
        inbox_events: 5_000 * scale,
        asks: 300 * scale,
        trace_records: 2_000 * scale,
    }
}

pub const FACTORY: &str =
    "name = \"demo\"\n\n[serve]\nlisten = \"127.0.0.1:0\"\ntoken_env = \"TEST_TOKEN\"\n";
pub const WORKFLOW: &str = r#"
start = "implement"

[[steps]]
id = "implement"
decides = "model"
agent = "implementer"
prompt = "Implement the issue."
effect = "reversible"
next = { passed = "done", failed = "stop" }
"#;
pub const AGENT: &str =
    "+++\ndescription = \"Implements one task.\"\nharness = \"claude-code\"\n+++\n";
pub const TRIGGER: &str = r#"
source = "github"
repo = "owner/repo"
on = "issues.labeled"
filter = { label = "agent" }
workflow = "implement"
key = "issue.number"
band = "today"
"#;
/// A wake's workflow: a triage step first, as every abbot's trigger needs.
pub const WAKE: &str = r#"
start = "triage"

[[steps]]
id = "triage"
decides = "model"
agent = "triager"
prompt = "Sort the wake."
effect = "read"
next = { ignore = "done", note = "done", act = "done", ask = "done" }
"#;
pub const TRIAGER: &str =
    "+++\ndescription = \"Sorts wakes.\"\nharness = \"claude-code\"\nmodel = \"m1\"\n+++\n";
/// How many abbots the factory has; the seed labels every task for one of them.
pub const ABBOTS: i64 = 3;
pub const PRICES: &str = "[m1]\ninput = 1.0\noutput = 2.0\ncache_read = 0.1\ncache_write = 1.25\n";
pub const OUTPUT: &str = "factory.intake";
pub const TOKEN: &str = "s3cret-token";
pub const NOW: &str = "2026-11-17T11:00:00Z";

pub struct Load {
    pub dir: PathBuf,
    pub server: Option<Child>,
}

impl Load {
    pub fn new() -> Self {
        let dir =
            Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("load-{}", std::process::id()));
        priory_runtime::runtime::remove_sealed(&dir);
        let files = [
            ("factory/factory.toml", FACTORY),
            ("factory/prices.toml", PRICES),
            ("factory/agents/implementer/agent.md", AGENT),
            ("factory/workflows/implement.toml", WORKFLOW),
            ("factory/triggers/agent-label.toml", TRIGGER),
        ];
        let mut files: Vec<(String, String)> = files
            .into_iter()
            .map(|(path, content)| (path.to_owned(), content.to_owned()))
            .collect();
        files.push(("factory/workflows/wake.toml".into(), WAKE.into()));
        files.push(("factory/agents/triager/agent.md".into(), TRIAGER.into()));
        for abbot in 0..ABBOTS {
            let trigger = TRIGGER
                .replace("\"implement\"", "\"wake\"")
                .replace("label = \"agent\"", &format!("label = \"abbot-{abbot}\""));
            files.push((format!("factory/triggers/watch-{abbot}.toml"), trigger));
            files.push((
                format!("factory/abbots/a{abbot}.toml"),
                format!(
                    "name = \"A{abbot}\"\nagent = \"implementer\"\nlane = \"me/a{abbot}\"\ntriggers = [\"watch-{abbot}\"]\nworkflows = [\"implement\"]\n\n[caps]\nwake = 5.0\nworkers = 2\nday = 500.0\nburn = 100.0\n"
                ),
            ));
        }
        for (path, content) in files {
            let file = dir.join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, content).unwrap();
        }
        let load = Load { dir, server: None };
        load.bus().declare(&Output::new(OUTPUT)).unwrap();
        succeeded(&load.priory(&["tasks"]));
        load
    }

    pub fn bus(&self) -> Bus {
        Bus::open(&self.dir.join("bus.db")).unwrap()
    }

    pub fn factory(&self) -> String {
        self.dir.join("factory").to_str().unwrap().to_owned()
    }

    pub fn db(&self) -> rusqlite::Connection {
        rusqlite::Connection::open(self.dir.join("priory.db")).unwrap()
    }

    pub fn command(&self) -> Command {
        let mut command = harness::priory();
        command
            .env_remove("TMUX")
            .env("HERDR_BUS_DB", self.dir.join("bus.db"))
            .env("PRIORY_DB", self.dir.join("priory.db"))
            .env("PRIORY_HOME", self.dir.join("home"))
            .env("TEST_TOKEN", TOKEN)
            .env("TZ", "UTC")
            .env("PRIORY_NOW", NOW);
        command
    }

    pub fn priory(&self, args: &[&str]) -> Exit {
        self.command().args(args).output().unwrap()
    }

    /// How long `priory <args>` takes, which must succeed.
    pub fn time(&self, args: &[&str]) -> Duration {
        let start = Instant::now();
        succeeded(&self.priory(args));
        start.elapsed()
    }

    pub fn seed(&self) {
        let Counts {
            tasks,
            inbox_events,
            asks,
            trace_records,
        } = counts();
        let mut db = self.db();
        let tx = db.transaction().unwrap();
        for id in 1..=tasks {
            let state = if id <= asks { "asleep" } else { "done" };
            tx.execute(
                "INSERT INTO tasks (id, key, workflow, step, state, lane, trigger, source, labels)
                 VALUES (?1, 'issue-' || ?1, 'implement', 'implement', ?2, 'lane-' || (?1 % 5),
                         'cli', 'cli-' || ?1, json_object('abbot', 'a' || (?1 % ?3)))",
                rusqlite::params![id, state, ABBOTS],
            )
            .unwrap();
        }
        tx.execute_batch(
            "UPDATE tasks SET created = '2026-11-16T08:00:00Z', changed = '2026-11-16T08:00:00Z',
               entered = '2026-11-16T08:00:00Z'",
        )
        .unwrap();
        for id in 1..=asks {
            let answered = id % 3 == 0;
            tx.execute(
                "INSERT INTO asks (id, task, step, kind, question, options, created)
                 VALUES (?1, ?1, 'implement', 'agent', 'Which?', '[]',
                         strftime('%Y-%m-%dT%H:%M:%SZ', '2026-11-16T08:00:00Z', ?2))",
                rusqlite::params![id, format!("+{id} minutes")],
            )
            .unwrap();
            if answered {
                tx.execute(
                    "UPDATE asks SET answer = 'yes', answered = '2026-11-16T20:00:00Z' WHERE id = ?1",
                    [id],
                )
                .unwrap();
            }
        }
        tx.execute_batch(
            "UPDATE ask_revisions SET created = (SELECT created FROM asks WHERE asks.id = ask)",
        )
        .unwrap();
        for seq in 1..=inbox_events {
            tx.execute(
                "INSERT INTO inbox (id, type, subject, time, data, links, task, outcome)
                 VALUES (lower(hex(randomblob(16))), 'github.issues.labeled', 'owner/repo#' || ?1,
                         '2026-11-16T09:00:00Z', json_object('issue', ?1), '[]', ?2, 'ignored')",
                rusqlite::params![seq, 1 + seq % tasks],
            )
            .unwrap();
        }
        for number in 1..=trace_records {
            let data = json!({
                "workflow": "implement", "task": (1 + number % tasks).to_string(),
                "step": "implement", "decider": "model", "outcome": "passed", "model": "m1",
                "machine": "box",
                "tokens": { "input": 1000, "output": 500, "cache_read": 0, "cache_write": 0 },
            });
            tx.execute(
                "INSERT INTO trace (id, type, time, event) VALUES
                 (lower(hex(randomblob(16))), 'factory.step.ended',
                  strftime('%Y-%m-%dT%H:%M:%S.000Z', '2026-11-16T00:00:00Z', ?1),
                  json_object('data', json(?2)))",
                rusqlite::params![
                    format!("+{} seconds", number * 100_000 / trace_records),
                    data.to_string()
                ],
            )
            .unwrap();
        }
        tx.commit().unwrap();
    }

    /// A standalone runbook `key` of `steps` pull request steps, on pull requests from `first` on,
    /// each with the intake's events: opened, 4 check runs and a review.
    pub fn seed_runbook(&self, key: &str, first: i64, steps: i64) {
        let mut db = self.db();
        let tx = db.transaction().unwrap();
        tx.execute(
            "INSERT INTO runbooks (key, title, by, opened) VALUES (?1, ?1, 'ana', ?2)",
            [key, NOW],
        )
        .unwrap();
        let mut ids = Vec::new();
        for number in first..first + steps {
            let id = format!("s{number:06x}-1");
            let subject = format!("owner/repo#{number}");
            tx.execute(
                "INSERT INTO runbook_steps (batch, id, kind, title, by, written)
                 VALUES (?1, ?2, 'pull_request', '', 'ana', ?3)",
                [key, &id, NOW],
            )
            .unwrap();
            tx.execute(
                "INSERT INTO runbook_pull_requests (batch, id, pull_request) VALUES (?1, ?2, ?3)",
                [key, &id, &format!("github:{subject}")],
            )
            .unwrap();
            let pull = json!({ "repo": "owner/repo", "pull_request": number, "head_sha": format!("h{number}") });
            let mut events = vec![(
                "github.pull_request.opened",
                json!({ "title": format!("Pull request {number}"), "head_branch": "b", "base_branch": "main" }),
            )];
            for check in ["test", "lint", "build", "docs"] {
                events.push((
                    "github.check_run.completed",
                    json!({ "name": check, "conclusion": "success" }),
                ));
            }
            events.push((
                "github.pull_request_review.submitted",
                json!({ "state": "approved" }),
            ));
            for (kind, extra) in events {
                let mut data = pull.clone();
                data.as_object_mut()
                    .unwrap()
                    .extend(extra.as_object().unwrap().clone());
                tx.execute(
                    "INSERT INTO inbox (id, type, subject, time, data, links, outcome)
                     VALUES (lower(hex(randomblob(16))), ?1, ?2, ?3, ?4, '[]', 'ignored')",
                    [kind, &subject, NOW, &data.to_string()],
                )
                .unwrap();
            }
            ids.push(id);
        }
        tx.execute(
            "INSERT INTO runbook_orders (batch, steps) VALUES (?1, ?2)",
            [key, &json!(ids).to_string()],
        )
        .unwrap();
        tx.commit().unwrap();
    }

    pub fn publish_new_issues(&self) {
        let bus = self.bus();
        for issue in 10_000..10_000 + NEW_ISSUES {
            let source = Message::new(
                "github.issues.labeled",
                json!({ "repo": "owner/repo", "issue": issue, "label": "agent",
                        "github_id": 100 + issue, "baseline": false,
                        "triggers": ["agent-label"] }),
            )
            .subject(format!("owner/repo#{issue}"));
            let key = format!("github:owner/repo#{issue}");
            let requested = Message::new(
                "factory.task.requested",
                json!({ "workflow": "implement", "key": key, "band": "today", "lane": null,
                        "trigger": "agent-label", "source": source.id.to_string() }),
            )
            .subject(key);
            bus.publish(OUTPUT, &source).unwrap();
            bus.publish(OUTPUT, &requested).unwrap();
        }
    }

    pub fn serve(&mut self) -> String {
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

impl Drop for Load {
    fn drop(&mut self) {
        if let Some(mut server) = self.server.take() {
            let _ = server.kill();
            let _ = server.wait();
        }
        // A seed at 10 times the load takes hundreds of MB.
        priory_runtime::runtime::remove_sealed(&self.dir);
    }
}

pub fn succeeded(output: &Exit) {
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

pub fn get(address: &str, path: &str) -> String {
    let mut stream = TcpStream::connect(address).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(30)))
        .unwrap();
    write!(
        stream,
        "GET {path} HTTP/1.1\r\nHost: {address}\r\nAuthorization: Bearer {TOKEN}\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    assert!(response.starts_with("HTTP/1.1 200"), "{path}: {response}");
    response
        .split_once("\r\n\r\n")
        .map_or("", |(_, body)| body)
        .to_owned()
}

pub fn timed_get(address: &str, path: &str) -> Duration {
    let start = Instant::now();
    get(address, path);
    start.elapsed()
}

/// The slowest of `runs` runs, which is what a budget guards.
pub fn slowest(runs: usize, mut run: impl FnMut() -> Duration) -> Duration {
    (0..runs).map(|_| run()).max().unwrap()
}

pub fn revision(load: &Load) -> i64 {
    load.db()
        .query_row("SELECT value FROM revision", [], |row| row.get(0))
        .unwrap()
}
