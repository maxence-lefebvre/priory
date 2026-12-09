//! `priory ack` and `POST /api/ack`: a person acknowledges one desk alarm or warning at a time.

#[allow(dead_code)]
mod harness;
#[allow(dead_code)]
mod tmux_dir;

use serde_json::{Value, json};
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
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

/// Two failed tasks, the older first, a held task and an ask of a sleeping task.
const SEED: &str = "
INSERT INTO tasks (id, key, workflow, step, state, trigger, source, reason, changed) VALUES
  (1, 'failed-1', 'w', 'build', 'failed', 't', 'e', 'crashed', '2026-11-17T10:01:00Z'),
  (2, 'failed-2', 'w', 'build', 'failed', 't', 'e', 'crashed', '2026-11-17T10:02:00Z'),
  (3, 'held-3', 'w', 'build', 'held', 't', 'e', 'held by a person', '2026-11-17T09:00:00Z'),
  (4, 'ask-4', 'w', 'build', 'asleep', 't', 'e', NULL, '2026-11-17T09:00:00Z');
INSERT INTO holds (id, task, reason, kind, resume, created)
  VALUES (1, 3, 'why', 'person', 'ready', '2026-11-17T10:03:00Z');
INSERT INTO asks (id, task, step, kind, question, options, created)
  VALUES (1, 4, 'build', 'agent', 'Which way?', '[\"left\",\"right\"]', '2026-11-17T10:04:00Z');
";

/// A factory, a state file with `SEED`, and a running daemon that serves, killed on drop.
struct Setup {
    dir: PathBuf,
    address: String,
    server: Child,
    tmux: TmuxDir,
}

impl Setup {
    fn new(name: &str) -> Self {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("ack")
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
        fs::create_dir_all(dir.join("home")).unwrap();
        let tmux = TmuxDir::new(&dir);
        let command = || command(&dir, &tmux);
        assert!(command().arg("tasks").output().unwrap().status.success());
        rusqlite::Connection::open(dir.join("priory.db"))
            .unwrap()
            .execute_batch(SEED)
            .unwrap();
        let mut server = command()
            .arg("daemon")
            .arg(dir.join("factory"))
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut stderr = BufReader::new(server.stderr.take().unwrap());
        let address = loop {
            let mut line = String::new();
            assert!(stderr.read_line(&mut line).unwrap() > 0, "serve exited");
            if let Some(address) = line.trim().strip_prefix("priory: serving on http://") {
                break address.to_owned();
            }
        };
        std::thread::spawn(move || std::io::copy(&mut stderr, &mut std::io::sink()));
        Setup {
            dir,
            address,
            server,
            tmux,
        }
    }

    fn priory(&self, args: &[&str]) -> Output {
        command(&self.dir, &self.tmux).args(args).output().unwrap()
    }

    fn stdout(&self, args: &[&str]) -> String {
        let output = self.priory(args);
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

    fn db(&self) -> rusqlite::Connection {
        rusqlite::Connection::open(self.dir.join("priory.db")).unwrap()
    }

    fn http(&self, request: &str) -> (u16, String) {
        let mut stream = TcpStream::connect(&self.address).unwrap();
        stream.write_all(request.as_bytes()).unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        let status = response[9..12].parse().unwrap();
        (
            status,
            response.split_once("\r\n\r\n").unwrap().1.to_owned(),
        )
    }

    fn get(&self, path: &str) -> Value {
        let (status, body) = self.http(&format!(
            "GET {path} HTTP/1.1\r\nHost: {}\r\nAuthorization: Bearer {TOKEN}\r\n\
             Connection: close\r\n\r\n",
            self.address
        ));
        assert_eq!(status, 200, "{body}");
        serde_json::from_str(&body).unwrap()
    }

    fn post(&self, path: &str, body: &str) -> (u16, String) {
        self.http(&format!(
            "POST {path} HTTP/1.1\r\nHost: {}\r\nAuthorization: Bearer {TOKEN}\r\n\
             Content-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
            self.address,
            body.len()
        ))
    }
}

impl Drop for Setup {
    fn drop(&mut self) {
        let _ = self.server.kill();
        let _ = self.server.wait();
    }
}

fn command(dir: &Path, tmux: &TmuxDir) -> Command {
    let mut command = harness::priory();
    command
        .env_remove("TMUX")
        .env("TMUX_TMPDIR", tmux.path())
        .env("XDG_RUNTIME_DIR", tmux.path())
        .env("PRIORY_DB", dir.join("priory.db"))
        .env("PRIORY_HOME", dir.join("home"))
        .env("TEST_TOKEN", TOKEN);
    command
}

/// The desk's item of `kind` and `id`.
fn item(desk: &Value, kind: &str, id: Value) -> Value {
    desk["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["kind"] == kind && item["id"] == id)
        .unwrap_or_else(|| panic!("no {kind} {id} on {desk:#}"))
        .clone()
}

/// Each ranked item as `kind id`, best first.
fn ranked(desk: &Value) -> Vec<String> {
    desk["ranked"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| format!("{} {}", item["kind"].as_str().unwrap(), item["id"]))
        .collect()
}

#[test]
fn an_acknowledged_alarm_sorts_after_an_unacknowledged_one() {
    let setup = Setup::new("sorts");
    assert_eq!(ranked(&setup.desk())[..2], ["failed 1", "failed 2"]);

    let said = setup.stdout(&["ack", "failed", "1"]);

    assert!(
        said.starts_with("failed 1 is acknowledged by me at "),
        "{said}"
    );
    let desk = setup.desk();
    assert_eq!(ranked(&desk)[..2], ["failed 2", "failed 1"]);
    let acked = item(&desk, "failed", json!(1));
    assert_eq!(acked["acknowledged_by"], "me");
    assert!(acked["acknowledged_at"].is_string(), "{acked:#}");
    assert_eq!(
        item(&desk, "failed", json!(2))["acknowledged_by"],
        Value::Null
    );
    let again = setup.stdout(&["ack", "failed", "1", "--person", "ana"]);
    assert!(
        again.starts_with("failed 1 was acknowledged by me at "),
        "{again}"
    );
}

#[test]
fn an_unknown_item_and_a_caution_are_refused() {
    let setup = Setup::new("refused");

    let unknown = setup.priory(&["ack", "failed", "99"]);
    let caution = setup.priory(&["ack", "held", "1"]);
    let (status, body) = setup.post("/api/ack", r#"{"kind": "ask", "id": 99}"#);

    assert!(!unknown.status.success());
    let stderr = String::from_utf8_lossy(&unknown.stderr);
    assert!(stderr.contains("failed 99 is not on the desk"), "{stderr}");
    assert!(!caution.status.success());
    let stderr = String::from_utf8_lossy(&caution.stderr);
    assert!(
        stderr.contains("held 1 is a caution: it needs no acknowledgement"),
        "{stderr}"
    );
    assert_ne!(status, 200, "{body}");
    assert!(body.contains("ask 99 is not on the desk"), "{body}");
    let acks: i64 = setup
        .db()
        .query_row("SELECT count(*) FROM acks", [], |row| row.get(0))
        .unwrap();
    assert_eq!(acks, 0);
}

#[test]
fn the_cli_and_the_endpoint_agree() {
    let setup = Setup::new("agree");

    setup.stdout(&["ack", "failed", "1"]);
    let (status, body) = setup.post("/api/ack", r#"{"kind": "ask", "id": 1, "person": "ana"}"#);

    assert_eq!(status, 200, "{body}");
    let cli = setup.desk();
    let served = setup.get("/api/desk");
    for (kind, id, by) in [("failed", 1, "me"), ("ask", 1, "ana")] {
        let (cli, served) = (item(&cli, kind, json!(id)), item(&served, kind, json!(id)));
        assert_eq!(cli["acknowledged_by"], by, "{cli:#}");
        assert_eq!(served["acknowledged_by"], by, "{served:#}");
        assert_eq!(cli["acknowledged_at"], served["acknowledged_at"]);
    }
    assert_eq!(ranked(&cli), ranked(&served));
}

#[test]
fn an_acknowledgement_writes_a_trace_record() {
    let setup = Setup::new("trace");

    setup.stdout(&["ack", "failed", "2", "--person", "ana"]);

    let data: Vec<Value> = setup
        .db()
        .prepare(
            "SELECT json_extract(event, '$.data') FROM trace
             WHERE type = 'factory.desk.acknowledged'",
        )
        .unwrap()
        .query_map([], |row| row.get::<_, String>(0))
        .unwrap()
        .map(|data| serde_json::from_str(&data.unwrap()).unwrap())
        .collect();
    assert_eq!(data.len(), 1, "{data:#?}");
    assert_eq!(data[0]["item"], json!({ "kind": "failed", "id": "2" }));
    assert_eq!(data[0]["by"], "ana");
    assert_eq!(data[0]["priority"], "alarm");
    assert_eq!(data[0]["task"], "2");
    assert_eq!(data[0]["key"], "failed-2");
}

#[test]
fn an_ask_asked_again_is_unacknowledged() {
    let setup = Setup::new("again");
    setup.stdout(&["ack", "ask", "1"]);
    assert_eq!(
        item(&setup.desk(), "ask", json!(1))["acknowledged_by"],
        "me"
    );

    setup
        .db()
        .execute("UPDATE asks SET revision = revision + 1 WHERE id = 1", [])
        .unwrap();

    let ask = item(&setup.desk(), "ask", json!(1));
    assert_eq!(ask["acknowledged_by"], Value::Null, "{ask:#}");
    assert_eq!(ask["acknowledged_at"], Value::Null, "{ask:#}");
}

#[test]
fn a_task_revived_and_failed_again_is_unacknowledged() {
    let setup = Setup::new("refailed");
    setup.stdout(&["ack", "failed", "1"]);
    assert_eq!(
        item(&setup.desk(), "failed", json!(1))["acknowledged_by"],
        "me"
    );

    // Revived and failed again inside the second it was acknowledged, so `changed` reads the same.
    setup
        .db()
        .execute_batch(
            "BEGIN IMMEDIATE;
             UPDATE tasks SET state = 'ready' WHERE id = 1;
             UPDATE tasks SET state = 'failed' WHERE id = 1;
             UPDATE tasks SET changed = '2026-11-17T10:01:00Z' WHERE id = 1;
             COMMIT;",
        )
        .unwrap();

    let failed = item(&setup.desk(), "failed", json!(1));
    assert_eq!(failed["acknowledged_by"], Value::Null, "{failed:#}");
    assert_eq!(failed["acknowledged_at"], Value::Null, "{failed:#}");
    assert_eq!(
        item(&setup.desk(), "failed", json!(2))["acknowledged_by"],
        Value::Null
    );
}

#[test]
fn a_remote_ask_is_refused_as_not_yet_acknowledgeable() {
    let setup = Setup::new("remote");
    setup
        .db()
        .execute_batch(
            r#"INSERT INTO runner (id, name) VALUES (1, 'here');
             INSERT INTO remote_asks (runner, ask, version, data) VALUES ('there', 7, 1,
               '{"state": "open", "since": "2026-11-17T10:05:00Z", "question": "Ship it?",
                 "options": ["yes", "no"], "key": "cli:9", "step": "build"}');"#,
        )
        .unwrap();
    item(&setup.desk(), "ask", json!("there:7"));

    let refused = setup.priory(&["ack", "ask", "there:7"]);

    assert!(!refused.status.success());
    let stderr = String::from_utf8_lossy(&refused.stderr);
    assert!(
        stderr.contains("ask there:7 is another runner's: remote asks cannot be acknowledged yet"),
        "{stderr}"
    );
}
