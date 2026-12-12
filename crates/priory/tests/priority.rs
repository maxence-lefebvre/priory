//! Each desk item's priority in the desk alerts model, and how the desk ranks by it.

#[allow(dead_code)]
mod harness;
#[allow(dead_code)]
mod tmux_dir;

use serde_json::{Value, json};
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use tmux_dir::TmuxDir;

const FACTORY: &str =
    "name = \"demo\"\n\n[serve]\nlisten = \"127.0.0.1:0\"\ntoken_env = \"TEST_TOKEN\"\n";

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

const TOKEN: &str = "s3cret-token";

/// One item of every kind the desk lists, each at its own minute.
const MIXED: &str = "
INSERT INTO tasks (id, key, workflow, step, state, trigger, source, reason, changed) VALUES
  (1, 'blocked-1', 'w', 'build', 'blocked', 't', 'e', 'tests fail', '2026-11-17T10:01:00Z'),
  (2, 'failed-2', 'w', 'build', 'failed', 't', 'e', 'crashed', '2026-11-17T10:02:00Z'),
  (3, 'prompt-3', 'w', 'build', 'running', 't', 'e', NULL, '2026-11-17T09:00:00Z'),
  (4, 'command-4', 'w', 'build', 'running', 't', 'e', NULL, '2026-11-17T09:00:00Z'),
  (5, 'held-5', 'w', 'build', 'held', 't', 'e', 'held by a person', '2026-11-17T09:00:00Z'),
  (6, 'batch-6', 'w', 'build', 'running', 't', 'e', NULL, '2026-11-17T09:00:00Z'),
  (7, 'sweep-7', 'w', 'build', 'running', 't', 'e', NULL, '2026-11-17T09:00:00Z'),
  (8, 'retired-8', 'w', 'build', 'asleep', 't', 'e', NULL, '2026-11-17T09:00:00Z'),
  (9, 'ask-9', 'w', 'build', 'running', 't', 'e', NULL, '2026-11-17T09:00:00Z'),
  (10, 'base-10', 'w', 'build', 'asleep', 't', 'e', NULL, '2026-11-17T09:00:00Z'),
  (11, 'queued-11', 'w', 'build', 'queued', 't', 'e', NULL, '2026-11-17T09:00:00Z');
UPDATE tasks SET retired = '2026-11-17T10:09:00Z', branch = 'priory/retired-8' WHERE id = 8;
INSERT INTO runs (id, task, step, tmux, session) VALUES (1, 3, 'build', 't', 's1'), (2, 10, 'build', 't', 's2');
INSERT INTO asks (id, task, step, kind, question, options, created) VALUES
  (1, 9, 'build', 'agent', 'Which way?', '[\"left\",\"right\"]', '2026-11-17T10:12:00Z'),
  (2, 9, 'plan', 'step', 'Approve the plan?', '[\"yes\",\"no\"]', '2026-11-17T10:13:00Z');
INSERT INTO asks (id, kind, question, options, name, session, answer, answered, created) VALUES
  (3, 'outside', 'Go on?', '[\"yes\"]', 'outside-3', 'sess', 'yes', '2026-11-17T10:03:00Z', '2026-11-17T09:00:00Z');
INSERT INTO deliveries (ask, revision, session, answer, state, tries, ended) VALUES
  (3, 1, 'sess', 'yes', 'failed', 2, '2026-11-17T10:03:00Z');
INSERT INTO outbox (task, run, text, state, attempted) VALUES (3, 1, 'go on', 'uncertain', '2026-11-17T10:04:00Z');
INSERT INTO asks (id, task, step, kind, question, options, answer, answered, created) VALUES
  (4, 4, 'build', 'agent', 'Run it?', '[\"yes\"]', 'yes', '2026-11-17T10:00:00Z', '2026-11-17T09:00:00Z');
INSERT INTO actions (task, step, action, status, ask, command, ended) VALUES
  (4, 'build', 'answer', 'uncertain', 4, '{\"argv\":[\"make\"],\"dir\":\"/w\"}', '2026-11-17T10:05:00Z');
INSERT INTO holds (task, reason, kind, resume, created) VALUES (5, 'why', 'person', 'ready', '2026-11-17T10:06:00Z');
INSERT INTO batches (key, task, issues, entries_workflow, state, went) VALUES ('b', 6, '[]', 'w', 'going', '2026-11-17T10:07:00Z');
INSERT INTO stalls (id, resource, missing, task, since) VALUES (1, 'r', 'm', 7, '2026-11-17T10:00:00Z');
INSERT INTO sweeps (stall, script, started) VALUES (1, 'unstick', '2026-11-17T10:08:00Z');
INSERT INTO sweeps (script, started, status) VALUES ('tidy', '2026-11-17T10:08:30Z', 'exit 1');
INSERT INTO grants (bytes, pid, started, command, state, created, granted) VALUES
  (4294967296, 1, 1, 'cargo test', 'held', '2026-01-01T00:00:00Z', '2026-11-17T10:10:00Z'),
  (2147483648, 2, 2, 'cargo build', 'waiting', '2026-11-17T10:11:00Z', NULL);
INSERT INTO inbox (id, type, subject, time, data, links, outcome) VALUES
  ('r1', 'priory.report', 'intake', '2026-11-17T10:14:00Z', '{\"line\":\"github: boom\"}', '[]', 'ok'),
  ('r2', 'priory.report', 'priory', '2026-11-17T10:15:00Z', '{\"line\":\"landed wrong: #7\"}', '[]', 'ok'),
  ('r3', 'priory.report', 'stall', '2026-11-17T10:16:00Z', '{\"line\":\"run 1 stalled\"}', '[]', 'ok'),
  ('r4', 'priory.report', 'nightly', '2026-11-17T10:17:00Z', '{\"line\":\"all green\"}', '[]', 'ok');
INSERT INTO todos (text, created) VALUES ('call back', '2026-11-17T10:18:00Z');
INSERT INTO memory_candidates (id, name, key, written, logged) VALUES (1, 'tip', 'k', '2026-11-17T10:19:00Z', '2026-11-17T10:19:00Z');
INSERT INTO trace (id, type, time, event) VALUES
  ('p1', 'factory.pattern.matched', '2026-11-17T10:20:00Z', '{\"data\":{\"pattern\":\"p-1\",\"happened\":\"2026-11-17T10:20:00Z\",\"workflow\":\"w\",\"step\":\"build\",\"text\":\"oom\",\"task\":1}}'),
  ('p2', 'factory.pattern.matched', '2026-11-17T10:20:00Z', '{\"data\":{\"pattern\":\"p-1\",\"happened\":\"2026-11-17T10:20:00Z\",\"workflow\":\"w\",\"step\":\"build\",\"text\":\"oom\",\"task\":2}}');
INSERT INTO waits (id, task, run, kind) VALUES (1, 10, 2, 'checks');
INSERT INTO parked_gates (wait, repo, branch, checks, since) VALUES (1, 'owner/repo', 'main', '[]', '2026-11-17T10:21:00Z');
";

/// A factory, a state file and a home with one item of every kind on the desk. Dropping it kills
/// the server it started.
struct Setup {
    dir: PathBuf,
    server: Option<Child>,
    tmux: TmuxDir,
}

impl Setup {
    fn new(name: &str) -> Self {
        Setup::seeded(name, MIXED)
    }

    fn seeded(name: &str, seed: &str) -> Self {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("priority")
            .join(name);
        priory_runtime::runtime::remove_sealed(&dir);
        for (path, content) in [
            ("factory/factory.toml", FACTORY),
            ("factory/agents/implementer/agent.md", AGENT),
            ("factory/workflows/implement.toml", WORKFLOW),
        ] {
            let file = dir.join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, content).unwrap();
        }
        fs::create_dir_all(dir.join("home/trash/old-worktree")).unwrap();
        let setup = Setup {
            tmux: TmuxDir::new(&dir),
            dir,
            server: None,
        };
        assert!(
            setup
                .command()
                .arg("tasks")
                .output()
                .unwrap()
                .status
                .success()
        );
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
            .env("TEST_TOKEN", TOKEN)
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
        serde_json::from_str(&self.stdout(&["desk", "--json", "--all"])).unwrap()
    }

    /// Starts `priory serve` and returns the address it listens on.
    fn serve(&mut self) -> String {
        let factory = self.dir.join("factory");
        let mut child = self
            .command()
            .arg("serve")
            .arg(&factory)
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut stderr = BufReader::new(child.stderr.take().unwrap());
        self.server = Some(child);
        loop {
            let mut line = String::new();
            assert!(stderr.read_line(&mut line).unwrap() > 0, "serve exited");
            if let Some(address) = line.trim().strip_prefix("priory: serving on http://") {
                std::thread::spawn(move || std::io::copy(&mut stderr, &mut std::io::sink()));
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

fn api(address: &str, path: &str) -> Value {
    let mut stream = TcpStream::connect(address).unwrap();
    write!(
        stream,
        "GET {path} HTTP/1.1\r\nHost: {address}\r\nAuthorization: Bearer {TOKEN}\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    serde_json::from_str(response.split_once("\r\n\r\n").unwrap().1).unwrap()
}

/// The priority of the item of `kind` and `id`.
fn priority(desk: &Value, kind: &str, id: Value) -> Value {
    desk["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["kind"] == kind && item["id"] == id)
        .unwrap_or_else(|| panic!("no {kind} {id} on {desk:#}"))["priority"]
        .clone()
}

#[test]
fn each_kind_of_desk_item_carries_the_priority_the_model_gives_it() {
    let desk = Setup::new("kinds").desk();

    assert_eq!(priority(&desk, "blocked", json!(1)), "alarm");
    assert_eq!(priority(&desk, "failed", json!(2)), "alarm");
    assert_eq!(priority(&desk, "prompt", json!(1)), "alarm");
    assert_eq!(priority(&desk, "command", json!(1)), "alarm");
    assert_eq!(priority(&desk, "delivery", json!("outside-3")), "alarm");
    assert_eq!(priority(&desk, "base", json!("owner/repo@main")), "alarm");
    assert_eq!(
        priority(&desk, "report", json!(1)),
        "alarm",
        "an intake report"
    );
    assert_eq!(
        priority(&desk, "report", json!(2)),
        "alarm",
        "a landed wrong report"
    );
    assert_eq!(
        priority(&desk, "report", json!(3)),
        "alarm",
        "a stall report"
    );
    assert_eq!(
        priority(&desk, "stall", json!(1)),
        "alarm",
        "a queue stalled for 2 hours"
    );
    assert_eq!(priority(&desk, "ask", json!(1)), "warning");
    assert_eq!(priority(&desk, "ask", json!(2)), "warning", "a plan");
    assert_eq!(priority(&desk, "pattern", json!("p-1")), "warning");
    assert_eq!(
        priority(&desk, "memory", json!(1)),
        "warning",
        "held past an hour"
    );
    assert_eq!(
        priority(&desk, "memory", json!(2)),
        "caution",
        "waits for room"
    );
    assert_eq!(priority(&desk, "held", json!(1)), "caution");
    assert_eq!(priority(&desk, "retired", json!(8)), "caution");
    assert_eq!(
        priority(&desk, "report", json!(4)),
        "info",
        "another report"
    );
    assert_eq!(priority(&desk, "todo", json!(1)), "info");
    assert_eq!(priority(&desk, "memories", json!("memories")), "info");
    assert_eq!(priority(&desk, "sweep", json!(1)), "info");
    assert_eq!(priority(&desk, "sweep", json!(2)), "info");
    assert_eq!(priority(&desk, "batch", json!(1)), "info");
    assert_eq!(priority(&desk, "queue", json!(1)), "info");
    let worktree = desk["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["kind"] == "worktree")
        .unwrap();
    assert_eq!(worktree["priority"], "info");
    assert_eq!(desk["next"]["priority"], "alarm");
}

/// The kind and id of each ranked item, first to last.
fn ranked(desk: &Value) -> Vec<(Value, Value)> {
    desk["ranked"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| (item["kind"].clone(), item["id"].clone()))
        .collect()
}

#[test]
fn the_desk_ranks_alarms_then_warnings_cautions_and_info_oldest_first() {
    let desk = Setup::new("ranking").desk();

    assert_eq!(
        ranked(&desk),
        [
            (json!("stall"), json!(1)),
            (json!("blocked"), json!(1)),
            (json!("failed"), json!(2)),
            (json!("delivery"), json!("outside-3")),
            (json!("prompt"), json!(1)),
            (json!("command"), json!(1)),
            (json!("report"), json!(1)),
            (json!("report"), json!(2)),
            (json!("report"), json!(3)),
            (json!("base"), json!("owner/repo@main")),
            (json!("ask"), json!(2)),
            (json!("ask"), json!(1)),
            (json!("memory"), json!(1)),
            (json!("pattern"), json!("p-1")),
            (json!("held"), json!(1)),
            (json!("retired"), json!(8)),
            (json!("memory"), json!(2)),
            (json!("sweep"), json!(1)),
            (json!("sweep"), json!(2)),
            (json!("report"), json!(4)),
            (json!("todo"), json!(1)),
            (json!("memories"), json!("memories")),
        ]
    );
    assert_eq!(
        (&desk["next"]["kind"], &desk["next"]["id"]),
        (&json!("stall"), &json!(1))
    );
}

#[test]
fn a_delivery_ranks_as_an_alarm_before_an_older_ask() {
    let desk = Setup::seeded(
        "delivery",
        "
INSERT INTO tasks (id, key, workflow, step, state, trigger, source, changed) VALUES
  (9, 'ask-9', 'w', 'build', 'running', 't', 'e', '2026-11-17T09:00:00Z');
INSERT INTO asks (id, task, step, kind, question, options, created) VALUES
  (1, 9, 'build', 'agent', 'Which way?', '[\"left\"]', '2026-11-17T10:00:00Z');
INSERT INTO asks (id, kind, question, options, name, session, answer, answered, created) VALUES
  (3, 'outside', 'Go on?', '[\"yes\"]', 'outside-3', 'sess', 'yes', '2026-11-17T10:03:00Z', '2026-11-17T09:00:00Z');
INSERT INTO deliveries (ask, revision, session, answer, state, tries, ended) VALUES
  (3, 1, 'sess', 'yes', 'failed', 2, '2026-11-17T10:03:00Z');
",
    )
    .desk();

    assert_eq!(
        ranked(&desk),
        [
            (json!("delivery"), json!("outside-3")),
            (json!("ask"), json!(1)),
        ]
    );
    assert_eq!(desk["next"]["kind"], "delivery");
    assert_eq!(desk["next"]["why"], "work stopped and waits on a person");
}

/// Only cautions and info items: a held task, a retired task, a sweep, a memory grant that waits
/// for room, another report and memory candidates.
const QUIET: &str = "
INSERT INTO tasks (id, key, workflow, step, state, trigger, source, reason, changed) VALUES
  (5, 'held-5', 'w', 'build', 'held', 't', 'e', 'held by a person', '2026-11-17T09:00:00Z'),
  (7, 'sweep-7', 'w', 'build', 'running', 't', 'e', NULL, '2026-11-17T09:00:00Z'),
  (8, 'retired-8', 'w', 'build', 'asleep', 't', 'e', NULL, '2026-11-17T09:00:00Z');
UPDATE tasks SET retired = '2026-11-17T10:09:00Z', branch = 'priory/retired-8' WHERE id = 8;
INSERT INTO holds (task, reason, kind, resume, created) VALUES (5, 'why', 'person', 'ready', '2026-11-17T10:06:00Z');
INSERT INTO sweeps (script, started, status) VALUES ('tidy', '2026-11-17T10:08:30Z', 'exit 1');
INSERT INTO grants (bytes, pid, started, command, state, created, granted) VALUES
  (2147483648, 2, 2, 'cargo build', 'waiting', '2026-11-17T10:11:00Z', NULL);
INSERT INTO inbox (id, type, subject, time, data, links, outcome) VALUES
  ('r4', 'priory.report', 'nightly', '2026-11-17T10:17:00Z', '{\"line\":\"all green\"}', '[]', 'ok');
INSERT INTO memory_candidates (id, name, key, written, logged) VALUES (1, 'tip', 'k', '2026-11-17T10:19:00Z', '2026-11-17T10:19:00Z');
";

#[test]
fn a_caution_or_info_item_ranks_but_is_never_next_and_a_to_do_is() {
    let setup = Setup::seeded("quiet", QUIET);

    let desk = setup.desk();
    let priorities: Vec<_> = desk["ranked"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["priority"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(
        priorities,
        ["caution", "caution", "caution", "info", "info", "info"],
        "{desk:#}"
    );
    assert_eq!(desk["next"], Value::Null);

    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.execute(
        "INSERT INTO todos (text, created) VALUES ('call back', '2026-11-17T10:18:00Z')",
        [],
    )
    .unwrap();
    let desk = setup.desk();
    assert_eq!(
        (&desk["next"]["kind"], &desk["next"]["priority"]),
        (&json!("todo"), &json!("info"))
    );
}

#[test]
fn the_desk_prints_the_priority_before_the_kind() {
    let text = Setup::new("text").stdout(&["desk"]);

    let mut rows = text.lines().filter(|line| line.contains('\t'));
    assert_eq!(
        rows.next(),
        Some(
            "since\tpriority\tkind\tid\ttask\tlane\twhat\tgeneration\tsnoozed_until\tback_early\tacknowledged_by"
        )
    );
    assert_eq!(
        rows.next(),
        Some(
            "2026-11-17T10:00:00Z\talarm\tstall\t1\t7\t-\tshort of r by m; task 7 waits for room\t1\t-\t-\t-"
        )
    );
    assert_eq!(
        rows.next(),
        Some("2026-11-17T10:01:00Z\talarm\tblocked\t1\t1\t-\ttests fail\t1\t-\t-\t-")
    );
}

/// A task that waits for room behind a stall that began at 11:56, 4 minutes before `PRIORY_NOW`.
const STALLED: &str = "
INSERT INTO tasks (id, key, workflow, step, state, trigger, source, changed) VALUES
  (7, 'waits-7', 'w', 'build', 'queued', 't', 'e', '2026-11-17T09:00:00Z');
INSERT INTO stalls (id, resource, missing, task, since) VALUES (1, 'disk', '3.0 GB', 7, '2026-11-17T11:56:00Z');
";

/// The `stall` row of `desk`, if any.
fn stall(desk: &Value) -> Option<Value> {
    desk["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["kind"] == "stall")
        .cloned()
}

#[test]
fn a_stalled_queue_is_a_warning_row_that_turns_an_alarm_after_5_minutes() {
    let setup = Setup::seeded("stall", STALLED);
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();

    let desk = setup.desk();
    let row = stall(&desk).unwrap();
    assert_eq!(
        (&row["priority"], &row["what"], &desk["next"]["kind"]),
        (
            &json!("warning"),
            &json!("short of disk by 3.0 GB; task 7 waits for room"),
            &json!("stall")
        )
    );
    let text = setup.stdout(&["desk"]);
    assert!(!text.contains("stalled since"), "{text}");
    assert!(text.contains("\twarning\tstall\t1\t7\t"), "{text}");

    db.execute("UPDATE stalls SET since = '2026-11-17T11:55:00Z'", [])
        .unwrap();
    let desk = setup.desk();
    assert_eq!(stall(&desk).unwrap()["priority"], "alarm");
    assert_eq!(
        (&desk["next"]["kind"], &desk["next"]["why"]),
        (
            &json!("stall"),
            &json!("work stopped and waits on a person")
        )
    );

    db.execute("UPDATE stalls SET ended = '2026-11-17T12:00:00Z'", [])
        .unwrap();
    let desk = setup.desk();
    assert_eq!(stall(&desk), None);
    assert_eq!(desk["next"], Value::Null);
}

#[test]
fn the_desk_endpoint_gives_each_item_the_priority_the_cli_gives_it() {
    let mut setup = Setup::new("api");
    let cli = setup.desk();
    let address = setup.serve();

    let served = api(&address, "/api/desk");

    let priorities = |desk: &Value| -> Vec<(Value, Value, Value)> {
        desk["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|item| item["snoozed_until"].is_null())
            .map(|item| {
                (
                    item["kind"].clone(),
                    item["id"].clone(),
                    item["priority"].clone(),
                )
            })
            .collect()
    };
    assert_eq!(priorities(&served), priorities(&cli));
    assert!(
        priorities(&served)
            .iter()
            .all(|(.., priority)| priority.is_string())
    );
}

#[test]
fn the_desk_prints_one_aggregate_row_with_each_plan_and_its_question() {
    let setup = Setup::seeded(
        "aggregate",
        "INSERT INTO tasks (id, key, workflow, step, state, trigger, source) VALUES
           (1, 'plan-1', 'w', 'approve-plan', 'running', 't', 'e'),
           (2, 'plan-2', 'w', 'approve-plan', 'running', 't', 'e');
         INSERT INTO asks (id, task, step, kind, question, options, created) VALUES
           (1, 1, 'approve-plan', 'step', 'Approve plan one?', '[\"yes\"]', '2026-11-17T10:00:00Z'),
           (2, 2, 'approve-plan', 'step', 'Approve plan two?', '[\"yes\"]', '2026-11-17T10:01:00Z');",
    );

    let desk = setup.stdout(&["desk"]);
    let asks = setup.stdout(&["asks"]);

    let rows: Vec<&str> = desk
        .lines()
        .filter(|line| line.contains("warning"))
        .collect();
    assert_eq!(rows.len(), 1, "{desk}");
    assert!(
        rows[0].contains(
            "aggregate\tw/approve-plan\t-\t-\t2 plans wait at approve-plan: 1 Approve plan one?; 2 Approve plan two?; answer each with `priory answer`"
        ),
        "{desk}"
    );
    assert!(
        asks.contains("Approve plan one?") && asks.contains("Approve plan two?"),
        "{asks}"
    );
    assert_eq!(
        setup.desk()["aggregates"][0]["members"],
        json!([1, 2]),
        "the JSON lists the members"
    );
}
