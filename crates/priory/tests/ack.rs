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
        let (server, address) = serve(&dir, &tmux);
        Setup {
            dir,
            address,
            server,
            tmux,
        }
    }

    /// Kills the daemon, as a crash would, and starts it again.
    fn restart(&mut self) {
        let _ = self.server.kill();
        let _ = self.server.wait();
        (self.server, self.address) = serve(&self.dir, &self.tmux);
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

    fn delete(&self, path: &str) -> (u16, String) {
        self.http(&format!(
            "DELETE {path} HTTP/1.1\r\nHost: {}\r\nAuthorization: Bearer {TOKEN}\r\n\
             Connection: close\r\n\r\n",
            self.address
        ))
    }

    /// The `outcome` of held act `call`, null while it waits, none when no act has it.
    fn outcome(&self, call: &str) -> Option<Option<String>> {
        self.db()
            .query_row(
                "SELECT outcome FROM pending_acts WHERE call = ?1",
                [call],
                |row| row.get(0),
            )
            .ok()
    }

    /// The `factory.desk.acknowledged` records.
    fn acknowledged(&self) -> i64 {
        self.db()
            .query_row(
                "SELECT count(*) FROM trace WHERE type = 'factory.desk.acknowledged'",
                [],
                |row| row.get(0),
            )
            .unwrap()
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

/// A daemon that serves the factory in `dir`, and the address it serves on.
fn serve(dir: &Path, tmux: &TmuxDir) -> (Child, String) {
    let mut server = command(dir, tmux)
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
    (server, address)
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

const CALL: &str = "0a1b2c3d-0000-4000-8000-0000000000a1";
const OTHER: &str = "0a1b2c3d-0000-4000-8000-0000000000b2";

fn seen(kind: &str, id: i64, hold_ms: u64, call: &str) -> String {
    json!({ "kind": kind, "id": id, "hold_ms": hold_ms, "call": call }).to_string()
}

fn ok(reply: &str) -> Value {
    serde_json::from_str::<Value>(reply).unwrap()["ok"].clone()
}

fn eventually(what: &str, done: impl Fn() -> bool) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while !done() {
        assert!(
            std::time::Instant::now() < deadline,
            "{what} never happened"
        );
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

#[test]
fn a_held_seen_shows_on_every_device_and_applies_once_at_its_deadline() {
    let setup = Setup::new("held");

    let first = setup.post("/api/ack", &seen("failed", 1, 1500, CALL));
    let resent = setup.post("/api/ack", &seen("failed", 1, 1500, CALL));
    let other_device = setup.post("/api/ack", &seen("failed", 1, 1500, OTHER));
    let shown = item(&setup.get("/api/desk"), "failed", json!(1));

    assert_eq!(first.0, 200, "{}", first.1);
    assert!(
        ok(&first.1)
            .as_str()
            .unwrap()
            .starts_with("failed 1 is seen by me at "),
        "{}",
        first.1
    );
    assert_eq!((resent.0, ok(&resent.1)), (200, ok(&first.1)));
    assert_eq!(other_device.0, 409, "{}", other_device.1);
    assert!(
        other_device.1.contains("failed 1 is held as seen by me"),
        "{}",
        other_device.1
    );
    assert_eq!(shown["pending_seen"]["call"], CALL, "{shown:#}");
    assert!(shown["pending_seen"]["left_ms"].as_i64().unwrap() <= 1500);
    assert_eq!(shown["acknowledged_by"], Value::Null);
    assert_eq!(setup.acknowledged(), 0);
    // The page sends nothing more: the daemon applies it at its deadline.
    eventually("the held Seen to apply", || {
        setup.outcome(CALL) == Some(Some("applied".to_owned()))
    });
    let shown = item(&setup.get("/api/desk"), "failed", json!(1));
    assert_eq!(shown["acknowledged_by"], "me", "{shown:#}");
    assert!(shown.get("pending_seen").is_none(), "{shown:#}");
    assert_eq!(setup.acknowledged(), 1);
    let late = setup.delete(&format!("/api/ack/{CALL}"));
    assert_eq!(late.0, 409, "{}", late.1);
    assert!(
        late.1.contains("failed 1 is seen by me since "),
        "{}",
        late.1
    );
}

#[test]
fn an_undone_seen_writes_nothing_and_an_undo_before_it_arrives_refuses_it() {
    let setup = Setup::new("undone");

    let sent = setup.post("/api/ack", &seen("failed", 1, 10_000, CALL));
    let undone = setup.delete(&format!("/api/ack/{CALL}"));
    let again = setup.delete(&format!("/api/ack/{CALL}"));
    let early = setup.delete(&format!("/api/ack/{OTHER}"));
    let delayed = setup.post("/api/ack", &seen("failed", 1, 500, OTHER));
    let unknown = setup.delete("/api/ack/not-a-call");

    assert_eq!(sent.0, 200, "{}", sent.1);
    assert_eq!(undone.0, 200, "{}", undone.1);
    assert_eq!(
        ok(&undone.1),
        "undone: failed 1 is not seen by me, and nothing was sent"
    );
    assert_eq!((again.0, ok(&again.1)), (200, ok(&undone.1)));
    assert_eq!(early.0, 200, "{}", early.1);
    assert_eq!(delayed.0, 422, "{}", delayed.1);
    assert!(
        delayed.1.contains("undone before its act arrived"),
        "{}",
        delayed.1
    );
    assert_eq!(unknown.0, 400, "{}", unknown.1);
    std::thread::sleep(std::time::Duration::from_millis(800));
    let shown = item(&setup.get("/api/desk"), "failed", json!(1));
    assert_eq!(shown["acknowledged_by"], Value::Null, "{shown:#}");
    assert!(shown.get("pending_seen").is_none(), "{shown:#}");
    assert_eq!(setup.acknowledged(), 0);
}

#[test]
fn a_held_seen_outlives_a_killed_daemon_and_applies_once_after_its_restart() {
    let mut setup = Setup::new("restart");

    let sent = setup.post("/api/ack", &seen("failed", 2, 3000, CALL));
    setup.restart();

    assert_eq!(sent.0, 200, "{}", sent.1);
    eventually("the held Seen to apply", || {
        setup.outcome(CALL) == Some(Some("applied".to_owned()))
    });
    assert_eq!(
        item(&setup.desk(), "failed", json!(2))["acknowledged_by"],
        "me"
    );
    assert_eq!(setup.acknowledged(), 1);
}

#[test]
fn a_held_seen_of_an_item_that_left_the_desk_is_refused_and_reported() {
    let setup = Setup::new("left");

    let sent = setup.post("/api/ack", &seen("failed", 2, 1500, CALL));
    setup
        .db()
        .execute("UPDATE tasks SET state = 'done' WHERE id = 2", [])
        .unwrap();

    assert_eq!(sent.0, 200, "{}", sent.1);
    eventually("the held Seen to end", || {
        setup.outcome(CALL).is_some_and(|outcome| outcome.is_some())
    });
    assert_eq!(setup.outcome(CALL), Some(Some("refused".to_owned())));
    assert_eq!(setup.acknowledged(), 0);
    let reported: i64 = setup
        .db()
        .query_row(
            "SELECT count(*) FROM inbox WHERE outcome = 'report'
               AND json_extract(data, '$.line') LIKE 'a held ack was refused at its deadline: failed 2 is not on the desk'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(reported, 1);
}

#[test]
fn a_held_seen_that_cannot_apply_now_takes_no_hold() {
    let setup = Setup::new("held-refused");

    let caution = setup.post("/api/ack", &seen("held", 1, 1500, CALL));
    let no_call = setup.post(
        "/api/ack",
        r#"{"kind": "failed", "id": 1, "hold_ms": 1500}"#,
    );
    let too_long = setup.post("/api/ack", &seen("failed", 1, 60_000, CALL));

    assert_eq!(caution.0, 422, "{}", caution.1);
    assert!(
        caution.1.contains("needs no acknowledgement"),
        "{}",
        caution.1
    );
    assert_eq!(no_call.0, 400, "{}", no_call.1);
    assert_eq!(too_long.0, 400, "{}", too_long.1);
    assert_eq!(setup.outcome(CALL), None);
}

#[test]
fn a_held_seen_of_an_alarm_that_came_back_as_a_new_one_is_refused_at_its_deadline() {
    let setup = Setup::new("held-new");
    let shown = item(&setup.get("/api/desk"), "failed", json!(1));
    let mark = shown["mark"].as_str().unwrap().to_owned();

    let sent = setup.post("/api/ack", &seen("failed", 1, 1500, CALL));
    // The task is revived and fails again, for another reason, inside the hold.
    setup
        .db()
        .execute_batch(
            "UPDATE tasks SET state = 'ready' WHERE id = 1;
             UPDATE tasks SET state = 'failed', reason = 'out of disk' WHERE id = 1;",
        )
        .unwrap();
    let again = item(&setup.get("/api/desk"), "failed", json!(1));

    assert_eq!(sent.0, 200, "{}", sent.1);
    assert_ne!(again["mark"], json!(mark), "{again:#}");
    eventually("the held Seen to end", || {
        setup.outcome(CALL).is_some_and(|outcome| outcome.is_some())
    });
    assert_eq!(setup.outcome(CALL), Some(Some("refused".to_owned())));
    // A page that still shows the old alarm acknowledges only what it shows.
    let stale = setup.post(
        "/api/ack",
        &json!({ "kind": "failed", "id": 1, "mark": mark }).to_string(),
    );
    assert_eq!(stale.0, 422, "{}", stale.1);
    assert!(
        stale
            .1
            .contains("failed 1 is a new alarm since it was seen"),
        "{}",
        stale.1
    );
    let current = json!({ "kind": "failed", "id": 2,
        "mark": item(&setup.desk(), "failed", json!(2))["mark"] });
    let fresh = setup.post("/api/ack", &current.to_string());
    assert_eq!(fresh.0, 200, "{}", fresh.1);
    let failed = item(&setup.desk(), "failed", json!(1));
    assert_eq!(failed["acknowledged_by"], Value::Null, "{failed:#}");
    assert_eq!(setup.acknowledged(), 1);
}
