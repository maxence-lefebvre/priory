//! `priory handover` and `POST /api/asks/{id}/handover`: a person hands one open ask to the lead
//! its task's trigger names, under the `hands-off` rules.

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
use std::time::{Duration, Instant};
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
next = { passed = "review", failed = "stop" }

[[steps]]
id = "review"
decides = "human"
effect = "none"
options = ["ship", "rework"]
next = { ship = "approve-pr", rework = "implement" }

[[steps]]
id = "approve-pr"
decides = "human"
effect = "none"
approves = ["open-pr"]
options = ["open", "stop"]
next = { open = "open-pr", stop = "stop" }

[[steps]]
id = "open-pr"
decides = "code"
action = "open-pr"
effect = "irreversible"
next = { opened = "done", failed = "stop" }
"#;

const TRIGGER: &str =
    "source = \"cli\"\nrepo = \"owner/repo\"\nworkflow = \"implement\"\nlead = \"lead\"\n";

const AGENT: &str = "+++\ndescription = \"Implements one task.\"\nharness = \"claude-code\"\n+++\n";

// The lead needs more memory than the machine has free, so its task stays queued.
const LEAD: &str = "+++\ndescription = \"Answers asks.\"\nharness = \"claude-code\"\nsession = \"shared\"\nmemory = \"8GB\"\n+++\n";

const TOKEN: &str = "s3cret-token";

/// One task per rule: each with an open ask, but for task 6, whose ask is answered.
const SEED: &str = "
INSERT INTO tasks (id, key, workflow, step, state, trigger, source, lead, changed) VALUES
  (1, 'cli:1', 'implement', 'review', 'asleep', 'cli', 'e1', 'lead', '2026-11-17T09:00:00Z'),
  (2, 'cli:2', 'implement', 'review', 'asleep', 'cli', 'e2', NULL, '2026-11-17T09:00:00Z'),
  (3, 'cli:3', 'implement', 'review', 'asleep', 'cli', 'e3', 'gone', '2026-11-17T09:00:00Z'),
  (4, 'cli:4', 'implement', 'approve-pr', 'asleep', 'cli', 'e4', 'lead', '2026-11-17T09:00:00Z'),
  (5, 'cli:5', 'implement', 'implement', 'asleep', 'cli', 'e5', 'lead', '2026-11-17T09:00:00Z'),
  (6, 'cli:6', 'implement', 'review', 'asleep', 'cli', 'e6', 'lead', '2026-11-17T09:00:00Z');
INSERT INTO runs (id, task, step, tmux, session, started, ended) VALUES
  (1, 5, 'implement', 't', 's1', '2026-11-17T09:00:00Z', '2026-11-17T09:10:00Z');
INSERT INTO asks (id, task, run, step, kind, question, options, confidence, answer, created) VALUES
  (1, 1, NULL, 'review', 'step', 'Ship it?', '[\"ship\",\"rework\"]', NULL, NULL, '2026-11-17T10:01:00Z'),
  (2, 2, NULL, 'review', 'step', 'Ship it?', '[\"ship\",\"rework\"]', NULL, NULL, '2026-11-17T10:02:00Z'),
  (3, 3, NULL, 'review', 'step', 'Ship it?', '[\"ship\",\"rework\"]', NULL, NULL, '2026-11-17T10:03:00Z'),
  (4, 4, NULL, 'approve-pr', 'step', 'Open it?', '[\"open\",\"stop\"]', NULL, NULL, '2026-11-17T10:04:00Z'),
  (5, 5, NULL, 'implement', 'agent', 'Raise the cap?', '[\"yes\",\"no\"]', NULL, NULL, '2026-11-17T10:05:00Z'),
  (6, 5, 1, 'implement', 'agent', 'Which way?', '[\"left\",\"right\"]', 'low', NULL, '2026-11-17T10:06:00Z'),
  (9, 5, 1, 'implement', 'agent', 'Does the design read well?', '[\"yes\",\"no\"]', 'high', NULL, '2026-11-17T10:09:00Z'),
  (7, 6, NULL, 'review', 'step', 'Ship it?', '[\"ship\",\"rework\"]', NULL, 'ship', '2026-11-17T10:07:00Z');
INSERT INTO asks (id, kind, question, options, name, session, created) VALUES
  (8, 'outside', 'Go on?', '[\"yes\"]', 'outside-8', 'sess', '2026-11-17T10:08:00Z');
INSERT INTO asks (id, task, run, step, kind, question, options, recommendation, confidence, created) VALUES
  (10, 5, 1, 'implement', 'agent', 'Go on?', '[\"I closed #8\",\"wait\"]', 'I closed #8', 'high', '2026-11-17T10:10:00Z');
INSERT INTO ask_reviews (ask) VALUES (9);
";

/// A factory whose trigger names lead `lead`, a state file with `SEED`, and a running daemon
/// that serves, killed on drop.
struct Setup {
    dir: PathBuf,
    address: String,
    server: Child,
    tmux: TmuxDir,
}

impl Setup {
    fn new(name: &str) -> Self {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("handover")
            .join(name);
        priory_runtime::runtime::remove_sealed(&dir);
        for (path, content) in [
            ("factory/factory.toml", FACTORY),
            ("factory/agents/implementer/agent.md", AGENT),
            ("factory/agents/lead/agent.md", LEAD),
            ("factory/workflows/implement.toml", WORKFLOW),
            ("factory/triggers/cli.toml", TRIGGER),
            (
                "proc/meminfo",
                "MemTotal:       67108864 kB\nMemFree:        1024 kB\nMemAvailable:   1048576 kB\n",
            ),
            ("proc/loadavg", "0.00 0.00 0.00 1/100 1\n"),
            ("proc/sys/kernel/hostname", "runner\n"),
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

    /// What `priory ARGS` printed on stderr, which must fail.
    fn refused(&self, args: &[&str]) -> String {
        let output = self.priory(args);
        assert!(!output.status.success(), "{output:?}");
        String::from_utf8(output.stderr).unwrap()
    }

    fn db(&self) -> rusqlite::Connection {
        rusqlite::Connection::open(self.dir.join("priory.db")).unwrap()
    }

    /// The ask's `routed`, `revision` and `question`.
    fn ask(&self, id: i64) -> (Option<String>, i64, String) {
        self.db()
            .query_row(
                "SELECT routed, revision, question FROM asks WHERE id = ?1",
                [id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap()
    }

    /// Each lead task as its key and state, oldest first.
    fn leads(&self) -> Vec<(String, String)> {
        self.db()
            .prepare("SELECT key, state FROM tasks WHERE trigger = 'priory/lead' ORDER BY id")
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    }

    fn post(&self, path: &str, body: &str) -> (u16, String) {
        self.send(
            "POST",
            path,
            &format!("Authorization: Bearer {TOKEN}\r\n"),
            body,
        )
    }

    fn delete(&self, path: &str) -> (u16, String) {
        self.send(
            "DELETE",
            path,
            &format!("Authorization: Bearer {TOKEN}\r\n"),
            "",
        )
    }

    fn desk(&self) -> Value {
        let (status, body) = self.send(
            "GET",
            "/api/desk",
            &format!("Authorization: Bearer {TOKEN}\r\n"),
            "",
        );
        assert_eq!(status, 200, "{body}");
        serde_json::from_str(&body).unwrap()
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

    /// A request with the `headers` lines, each ending in CRLF.
    fn send(&self, method: &str, path: &str, headers: &str, body: &str) -> (u16, String) {
        let mut stream = TcpStream::connect(&self.address).unwrap();
        stream
            .write_all(
                format!(
                    "{method} {path} HTTP/1.1\r\nHost: {}\r\n{headers}\
                     Content-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
                    self.address,
                    body.len()
                )
                .as_bytes(),
            )
            .unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        let status = response[9..12].parse().unwrap();
        (
            status,
            response.split_once("\r\n\r\n").unwrap().1.to_owned(),
        )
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
        .env("PRIORY_PROC", dir.join("proc"))
        .env("TEST_TOKEN", TOKEN);
    command
}

#[test]
fn a_handed_over_ask_goes_to_its_lead_and_is_traced() {
    let setup = Setup::new("accepted");

    let said = setup.stdout(&["handover", "1", "--person", "ana"]);

    assert_eq!(
        said,
        "ask 1 is with lead lead: it answers in your place, and you can still answer first\n"
    );
    assert_eq!(setup.ask(1).0.as_deref(), Some("lead"));
    assert_eq!(
        setup.leads(),
        [("priory:ask:1:1".to_owned(), "queued".to_owned())]
    );
    let desk: Value = serde_json::from_str(&setup.stdout(&["desk", "--json"])).unwrap();
    let item = desk["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["kind"] == "ask" && item["id"] == 1)
        .unwrap();
    assert_eq!(item["routed_to"], "lead", "{item:#}");
    let data: String = setup
        .db()
        .query_row(
            "SELECT json_extract(event, '$.data') FROM trace WHERE type = 'factory.desk.handed_over'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let data: Value = serde_json::from_str(&data).unwrap();
    assert_eq!(
        [
            &data["ask"],
            &data["revision"],
            &data["lead"],
            &data["by"],
            &data["task"],
            &data["key"]
        ],
        [
            &json!("1"),
            &json!(1),
            &json!("lead"),
            &json!("ana"),
            &json!("1"),
            &json!("cli:1")
        ]
    );
    assert_eq!(
        setup.refused(&["handover", "1"]),
        "priory handover: ask 1 is already with lead lead\n"
    );
}

/// Each seeded ask's refusal, as `priory handover` gives it, but for one no desk lists.
const REFUSALS: [(&str, &str); 10] = [
    ("99", "there is no ask 99"),
    ("7", "ask 7 is already answered: ship"),
    (
        "outside-8",
        "ask outside-8 cannot go to a lead: it is an outside ask, and no trigger names a lead for it",
    ),
    (
        "2",
        "ask 2 cannot go to a lead: its task's trigger names no lead",
    ),
    (
        "3",
        "ask 3 cannot go to a lead: no trigger names lead gone any more",
    ),
    (
        "4",
        "ask 4 cannot go to a lead: step approve-pr approves irreversible step open-pr",
    ),
    (
        "5",
        "ask 5 cannot go to a lead: Priory asked it, not an agent",
    ),
    (
        "6",
        "ask 6 cannot go to a lead: its agent asked it at low confidence, so a person answers",
    ),
    (
        "9",
        "ask 9 cannot go to a lead: it asks a person to review something",
    ),
    (
        "10",
        "ask 10 cannot go to a lead: its recommended option says a person did something",
    ),
];

#[test]
fn an_ask_the_hands_off_rules_keep_for_a_person_is_refused() {
    let setup = Setup::new("refused");

    for (ask, why) in REFUSALS {
        assert_eq!(
            setup.refused(&["handover", ask]),
            format!("priory handover: {why}\n")
        );
    }
    assert!(setup.leads().is_empty());
}

#[test]
fn a_runs_shell_cannot_hand_an_ask_over() {
    let setup = Setup::new("run-shell");

    let output = command(&setup.dir, &setup.tmux)
        .args(["handover", "1"])
        .env("PRIORY_SESSION", "run-1")
        .output()
        .unwrap();

    assert!(!output.status.success());
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        "priory handover: only a person runs it, and this shell is a run's (PRIORY_SESSION is set)\n"
    );
    assert_eq!(setup.ask(1).0, None);
}

#[test]
fn the_endpoint_hands_over_and_refuses_as_the_cli_does() {
    let setup = Setup::new("endpoint");

    let bad = setup.post("/api/asks/1/handover", "{}");
    let stale = setup.post("/api/asks/1/handover", r#"{"revision": 2}"#);
    let refused = setup.post("/api/asks/2/handover", r#"{"revision": 1}"#);
    let accepted = setup.post(
        "/api/asks/1/handover",
        r#"{"revision": 1, "person": "ana"}"#,
    );

    assert_eq!(bad.0, 400, "{}", bad.1);
    assert_eq!(stale.0, 409, "{}", stale.1);
    assert_eq!(refused.0, 422, "{}", refused.1);
    let error: Value = serde_json::from_str(&refused.1).unwrap();
    assert_eq!(
        error["error"],
        "ask 2 cannot go to a lead: its task's trigger names no lead"
    );
    assert_eq!(accepted.0, 200, "{}", accepted.1);
    let ok: Value = serde_json::from_str(&accepted.1).unwrap();
    assert_eq!(
        ok["ok"],
        "ask 1 is with lead lead: it answers in your place, and you can still answer first"
    );
    assert_eq!(setup.ask(1).0.as_deref(), Some("lead"));
    assert_eq!(setup.leads().len(), 1);
}

#[test]
fn an_ask_its_lead_gave_back_can_be_handed_over_again() {
    let setup = Setup::new("again");
    setup.stdout(&["handover", "1"]);
    let lead: String = setup
        .db()
        .query_row(
            "SELECT id FROM tasks WHERE trigger = 'priory/lead'",
            [],
            |row| row.get::<_, i64>(0),
        )
        .unwrap()
        .to_string();

    setup.stdout(&["cancel", &lead]);
    let deadline = Instant::now() + Duration::from_secs(20);
    while setup.ask(1).0.is_some() {
        assert!(Instant::now() < deadline, "the ask never came back");
        std::thread::sleep(Duration::from_millis(100));
    }
    let (_, revision, question) = setup.ask(1);
    assert_eq!(revision, 2);
    assert_eq!(
        question,
        "Ship it? (lead did not answer: its task is dropped)"
    );

    let said = setup.stdout(&["handover", "--revision", "2", "1"]);

    assert!(said.starts_with("ask 1 is with lead lead"), "{said}");
    assert_eq!(setup.ask(1).0.as_deref(), Some("lead"));
    assert_eq!(
        setup.leads(),
        [
            ("priory:ask:1:1".to_owned(), "dropped".to_owned()),
            ("priory:ask:1:2".to_owned(), "queued".to_owned()),
        ]
    );
}

const CALL: &str = "0a1b2c3d-0000-4000-8000-0000000000a1";
const OTHER: &str = "0a1b2c3d-0000-4000-8000-0000000000b2";

fn held(revision: i64, hold_ms: u64, call: &str) -> String {
    json!({ "revision": revision, "hold_ms": hold_ms, "call": call, "person": "ana" }).to_string()
}

fn ok(reply: &str) -> Value {
    serde_json::from_str::<Value>(reply).unwrap()["ok"].clone()
}

fn error(reply: &str) -> Value {
    serde_json::from_str::<Value>(reply).unwrap()["error"].clone()
}

/// The desk's ask with id `id`.
fn ask(desk: &Value, id: Value) -> Value {
    desk["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["kind"] == "ask" && item["id"] == id)
        .unwrap_or_else(|| panic!("no ask {id} on {desk:#}"))
        .clone()
}

fn eventually(what: &str, done: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !done() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn the_desk_says_why_an_ask_cannot_go_to_its_lead_as_the_hand_over_refuses_it() {
    let setup = Setup::new("lead-refusal");
    let desk = setup.desk();

    let one = ask(&desk, json!(1));
    assert_eq!(
        (&one["lead"], &one["lead_refusal"]),
        (&json!("lead"), &Value::Null)
    );
    for (id, why) in &REFUSALS[2..] {
        let id = id.parse::<i64>().map_or_else(|_| json!(id), Value::from);
        let listed = ask(&desk, id.clone());
        assert_eq!(listed["lead_refusal"], *why, "ask {id}");
    }
    // A held hand-over, an answer held to send, and a routed ask each refuse the next press.
    setup.post("/api/asks/1/handover", &held(1, 5000, CALL));
    let pending = ask(&setup.desk(), json!(1));
    assert_eq!(pending["pending_handover"]["call"], CALL, "{pending:#}");
    let refused = setup.post("/api/asks/1/handover", &held(1, 5000, OTHER));
    assert_eq!(refused.0, 409, "{}", refused.1);
    assert!(
        error(&refused.1)
            .as_str()
            .unwrap()
            .contains("held for its lead by ana"),
        "{}",
        refused.1
    );
    setup.delete(&format!("/api/asks/1/handover/{CALL}"));
    setup.stdout(&["handover", "1"]);
    let routed = ask(&setup.desk(), json!(1));
    assert_eq!(routed["lead_refusal"], "ask 1 is already with lead lead");
    assert_eq!(
        setup.refused(&["handover", "1"]),
        "priory handover: ask 1 is already with lead lead\n"
    );
}

#[test]
fn a_held_hand_over_shows_on_every_device_and_applies_once_at_its_deadline() {
    let setup = Setup::new("held");

    let first = setup.post("/api/asks/1/handover", &held(1, 1500, CALL));
    let resent = setup.post("/api/asks/1/handover", &held(1, 1500, CALL));
    let other_device = setup.post("/api/asks/1/handover", &held(1, 1500, OTHER));
    let shown = ask(&setup.desk(), json!(1));

    assert_eq!(first.0, 200, "{}", first.1);
    assert!(
        ok(&first.1)
            .as_str()
            .unwrap()
            .starts_with("ask 1 goes to its lead at "),
        "{}",
        first.1
    );
    assert_eq!((resent.0, ok(&resent.1)), (200, ok(&first.1)));
    assert_eq!(other_device.0, 409, "{}", other_device.1);
    assert_eq!(shown["pending_handover"]["person"], "ana", "{shown:#}");
    assert_eq!(setup.ask(1).0, None);
    eventually("the held hand-over to apply", || setup.ask(1).0.is_some());
    assert_eq!(setup.outcome(CALL), Some(Some("applied".to_owned())));
    assert_eq!(setup.leads().len(), 1);
    assert!(
        ask(&setup.desk(), json!(1))
            .get("pending_handover")
            .is_none()
    );
    let late = setup.delete(&format!("/api/asks/1/handover/{CALL}"));
    assert_eq!(late.0, 409, "{}", late.1);
    assert!(
        error(&late.1)
            .as_str()
            .unwrap()
            .starts_with("ask 1 goes to its lead since "),
        "{}",
        late.1
    );
}

#[test]
fn an_undone_hand_over_sends_nothing_and_an_undo_before_it_arrives_refuses_it() {
    let setup = Setup::new("undone");

    let sent = setup.post("/api/asks/1/handover", &held(1, 10_000, CALL));
    let undone = setup.delete(&format!("/api/asks/1/handover/{CALL}"));
    let again = setup.delete(&format!("/api/asks/1/handover/{CALL}"));
    let early = setup.delete(&format!("/api/asks/1/handover/{OTHER}"));
    let delayed = setup.post("/api/asks/1/handover", &held(1, 500, OTHER));
    let wrong = setup.delete(&format!("/api/asks/2/handover/{CALL}"));

    assert_eq!(sent.0, 200, "{}", sent.1);
    assert_eq!(
        (undone.0, ok(&undone.1)),
        (
            200,
            json!("undone: ask 1 stays with you, and nothing was sent")
        )
    );
    assert_eq!((again.0, ok(&again.1)), (200, ok(&undone.1)));
    assert_eq!(early.0, 200, "{}", early.1);
    assert_eq!(delayed.0, 422, "{}", delayed.1);
    assert_eq!(wrong.0, 409, "{}", wrong.1);
    std::thread::sleep(Duration::from_millis(800));
    assert_eq!(setup.ask(1).0, None);
    assert!(setup.leads().is_empty());
}

#[test]
fn a_held_hand_over_of_an_ask_withdrawn_meanwhile_is_refused_and_reported() {
    let setup = Setup::new("withdrawn");

    let sent = setup.post("/api/asks/1/handover", &held(1, 1500, CALL));
    setup
        .db()
        .execute(
            "UPDATE asks SET withdrawn = 1, withdrawn_reason = 'moved-on' WHERE id = 1",
            [],
        )
        .unwrap();

    assert_eq!(sent.0, 200, "{}", sent.1);
    eventually("the held hand-over to end", || {
        setup.outcome(CALL).is_some_and(|outcome| outcome.is_some())
    });
    assert_eq!(setup.outcome(CALL), Some(Some("refused".to_owned())));
    assert!(setup.leads().is_empty());
    let reported: i64 = setup
        .db()
        .query_row(
            "SELECT count(*) FROM inbox WHERE outcome = 'report'
               AND json_extract(data, '$.line') LIKE 'a held handover was refused at its deadline: %'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(reported, 1);
}

#[test]
fn a_held_hand_over_outlives_a_killed_daemon_and_applies_once_after_its_restart() {
    let mut setup = Setup::new("restart");

    let sent = setup.post("/api/asks/1/handover", &held(1, 3000, CALL));
    setup.restart();

    assert_eq!(sent.0, 200, "{}", sent.1);
    eventually("the held hand-over to apply", || {
        setup.outcome(CALL) == Some(Some("applied".to_owned()))
    });
    assert_eq!(setup.ask(1).0.as_deref(), Some("lead"));
    assert_eq!(setup.leads().len(), 1);
}

#[test]
fn a_taken_back_ask_stays_at_its_revision_and_its_lead_task_ends() {
    let setup = Setup::new("take-back");
    setup.stdout(&["handover", "1"]);
    let body = json!({ "revision": 1, "call": CALL }).to_string();

    let stale = setup.post("/api/asks/1/takeback", r#"{"revision": 2}"#);
    let taken = setup.post("/api/asks/1/takeback", &body);
    let resent = setup.post("/api/asks/1/takeback", &body);
    let again = setup.post("/api/asks/1/takeback", r#"{"revision": 1}"#);

    assert_eq!(stale.0, 409, "{}", stale.1);
    assert_eq!(
        (taken.0, ok(&taken.1)),
        (
            200,
            json!("ask 1 is back with you: lead lead no longer answers it")
        )
    );
    assert_eq!((resent.0, ok(&resent.1)), (200, ok(&taken.1)));
    assert_eq!(again.0, 422, "{}", again.1);
    assert_eq!(error(&again.1), "ask 1 is with no lead");
    let (routed, revision, question) = setup.ask(1);
    assert_eq!((routed, revision, question.as_str()), (None, 1, "Ship it?"));
    assert_eq!(
        setup.leads(),
        [("priory:ask:1:1".to_owned(), "dropped".to_owned())]
    );
    let traced: i64 = setup
        .db()
        .query_row(
            "SELECT count(*) FROM trace WHERE type = 'factory.desk.taken_back'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(traced, 1);
    // A new hand-over waits for no lead task: the old one has ended.
    let handed = setup.post("/api/asks/1/handover", r#"{"revision": 1}"#);
    assert_eq!(handed.0, 200, "{}", handed.1);
    assert_eq!(setup.leads().len(), 2);
}

#[test]
fn a_bulk_hand_over_answers_each_ask_alone() {
    let setup = Setup::new("bulk");
    let body = json!({ "asks": [
        { "id": 1, "revision": 1 },
        { "id": 2, "revision": 1 },
        { "id": 99, "revision": 1 },
        { "id": "there:7", "revision": 1 },
    ], "person": "ana" })
    .to_string();

    let (status, reply) = setup.post("/api/handovers", &body);
    let empty = setup.post("/api/handovers", r#"{"asks": []}"#);

    assert_eq!(status, 200, "{reply}");
    let reply: Value = serde_json::from_str(&reply).unwrap();
    assert_eq!(reply["handed"].as_array().unwrap().len(), 1, "{reply:#}");
    assert_eq!(reply["handed"][0]["id"], 1);
    let refused: Vec<_> = reply["refused"]
        .as_array()
        .unwrap()
        .iter()
        .map(|refused| (refused["id"].clone(), refused["status"].clone()))
        .collect();
    assert_eq!(
        refused,
        [
            (json!(2), json!(422)),
            (json!(99), json!(404)),
            (json!("there:7"), json!(422)),
        ]
    );
    assert_eq!(
        reply["refused"][0]["error"],
        "ask 2 cannot go to a lead: its task's trigger names no lead"
    );
    assert_eq!(
        reply["refused"][2]["error"],
        "ask there:7 is runner there's: only that runner hands it to a lead"
    );
    assert_eq!(empty.0, 400, "{}", empty.1);
    assert_eq!(setup.ask(1).0.as_deref(), Some("lead"));
}

#[test]
fn every_new_write_needs_the_token_and_the_origin_and_refuses_another_runners_ask() {
    let setup = Setup::new("guarded");
    setup
        .db()
        .execute_batch(
            r#"INSERT INTO runner (id, name) VALUES (1, 'here');
             INSERT INTO remote_asks (runner, ask, version, data) VALUES ('there', 7, 1,
               '{"state": "open", "since": "2026-11-17T10:05:00Z", "question": "Ship it?",
                 "options": ["yes", "no"], "key": "cli:9", "step": "build"}');"#,
        )
        .unwrap();
    let remote = |only: &str| format!("ask there:7 is runner there's: only that runner {only}");
    let routes = [
        (
            "POST",
            "/api/quiet".to_owned(),
            r#"{"for": "1h"}"#.to_owned(),
            None,
        ),
        (
            "POST",
            "/api/ack".to_owned(),
            json!({ "kind": "ask", "id": "there:7", "hold_ms": 1000, "call": CALL }).to_string(),
            Some(
                "ask there:7 is another runner's: remote asks cannot be acknowledged yet"
                    .to_owned(),
            ),
        ),
        ("DELETE", format!("/api/ack/{CALL}"), String::new(), None),
        (
            "POST",
            "/api/asks/there:7/handover".to_owned(),
            held(1, 1000, CALL),
            Some(remote("hands it to a lead")),
        ),
        (
            "DELETE",
            format!("/api/asks/there:7/handover/{CALL}"),
            String::new(),
            Some(remote("hands it to a lead")),
        ),
        (
            "POST",
            "/api/asks/there:7/takeback".to_owned(),
            r#"{"revision": 1}"#.to_owned(),
            Some(remote("takes it back from its lead")),
        ),
        (
            "POST",
            "/api/asks/there:7/overturn".to_owned(),
            r#"{"text": "wrong"}"#.to_owned(),
            Some(remote("overturns its auto answer")),
        ),
        (
            "POST",
            "/api/handovers".to_owned(),
            r#"{"asks": [{"id": 1, "revision": 1}]}"#.to_owned(),
            None,
        ),
    ];
    let before = setup.ask(1);
    for (method, path, body, refusal) in &routes {
        let anonymous = setup.send(method, path, "", body);
        let wrong = setup.send(method, path, "Authorization: Bearer nope\r\n", body);
        let foreign = setup.send(
            method,
            path,
            &format!("Authorization: Bearer {TOKEN}\r\nOrigin: http://evil.example\r\n"),
            body,
        );
        assert_eq!(anonymous.0, 401, "{method} {path}: {}", anonymous.1);
        assert_eq!(wrong.0, 401, "{method} {path}: {}", wrong.1);
        assert_eq!(foreign.0, 403, "{method} {path}: {}", foreign.1);
        if let Some(refusal) = refusal {
            let refused = setup.send(
                method,
                path,
                &format!("Authorization: Bearer {TOKEN}\r\n"),
                body,
            );
            assert_eq!(refused.0, 422, "{method} {path}: {}", refused.1);
            assert_eq!(error(&refused.1), *refusal, "{method} {path}");
        }
    }
    assert_eq!(setup.ask(1), before);
    let quiet: i64 = setup
        .db()
        .query_row("SELECT count(*) FROM quiet", [], |row| row.get(0))
        .unwrap_or(0);
    assert_eq!(quiet, 0);
    let quieted = setup.post("/api/quiet", r#"{"for": "1h"}"#);
    assert_eq!(quieted.0, 200, "{}", quieted.1);
    let reply: Value = serde_json::from_str(&quieted.1).unwrap();
    assert!(reply["quiet_until"].is_string(), "{reply}");
    let off = setup.post("/api/quiet", r#"{"off": true}"#);
    assert_eq!(off.0, 200, "{}", off.1);
    assert_eq!(
        serde_json::from_str::<Value>(&off.1).unwrap()["quiet_until"],
        Value::Null
    );
    let both = setup.post("/api/quiet", r#"{"for": "1h", "off": true}"#);
    assert_eq!(both.0, 400, "{}", both.1);
}

#[test]
fn the_endpoint_overturns_an_auto_answer_once_and_refuses_any_other() {
    let setup = Setup::new("overturn");
    setup
        .db()
        .execute(
            "INSERT INTO asks (id, task, run, step, kind, question, options, answer, answered,
               answered_by, created)
             VALUES (11, 5, 1, 'implement', 'agent', 'Retry?', '[\"yes\",\"no\"]', 'yes',
               '2026-11-17T10:12:00Z', 'auto', '2026-11-17T10:11:00Z')",
            [],
        )
        .unwrap();
    let body = r#"{"text": "Do not retry: the cause is the config."}"#;

    let overturned = setup.post("/api/asks/11/overturn", body);
    let again = setup.post("/api/asks/11/overturn", body);
    let by_a_person = setup.post("/api/asks/7/overturn", body);
    let empty = setup.post("/api/asks/11/overturn", "{}");

    assert_eq!(overturned.0, 200, "{}", overturned.1);
    assert!(
        ok(&overturned.1)
            .as_str()
            .unwrap()
            .starts_with("ask 11 overturned: "),
        "{}",
        overturned.1
    );
    assert_eq!(again.0, 422, "{}", again.1);
    assert_eq!(error(&again.1), "ask 11 is already overturned");
    assert_eq!(by_a_person.0, 422, "{}", by_a_person.1);
    assert_eq!(
        error(&by_a_person.1),
        "ask 7 was answered by a person, not auto: only an auto answer can be overturned"
    );
    assert_eq!(empty.0, 400, "{}", empty.1);
    let (status, history) = setup.send(
        "GET",
        "/api/history?since=2026-11-17T00:00:00Z",
        &format!("Authorization: Bearer {TOKEN}\r\n"),
        "",
    );
    assert_eq!(status, 200, "{history}");
    let history: Value = serde_json::from_str(&history).unwrap();
    let auto = history["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["ask"] == 11)
        .unwrap_or_else(|| panic!("{history:#}"));
    assert_eq!(auto["overturn_refusal"], error(&again.1));
}

#[test]
fn a_direct_hand_over_or_a_take_back_ends_a_hand_over_held_on_the_ask() {
    let setup = Setup::new("ends-held");

    let held_a = setup.post("/api/asks/1/handover", &held(1, 3000, CALL));
    setup.stdout(&["handover", "1"]);
    let after_direct = setup.outcome(CALL);
    // Another hold waits while the ask is routed, as a second device's could.
    setup
        .db()
        .execute(
            "INSERT INTO pending_acts (call, act, kind, item, revision, person, due)
             VALUES (?1, 'handover', 'ask', '1', 1, 'bo',
               strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '+3 seconds'))",
            [OTHER],
        )
        .unwrap();
    let taken = setup.post("/api/asks/1/takeback", r#"{"revision": 1}"#);
    std::thread::sleep(Duration::from_millis(3500));

    assert_eq!(held_a.0, 200, "{}", held_a.1);
    assert_eq!(after_direct, Some(Some("refused".to_owned())));
    assert_eq!(taken.0, 200, "{}", taken.1);
    assert_eq!(setup.outcome(OTHER), Some(Some("refused".to_owned())));
    let why: String = setup
        .db()
        .query_row(
            "SELECT why FROM pending_acts WHERE call = ?1",
            [OTHER],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(why, "ask 1 was taken back by me");
    assert_eq!(setup.ask(1).0, None, "the ask stays with the person");
}

#[test]
fn a_take_back_drops_every_lead_task_with_no_live_run_and_leaves_a_running_one() {
    let setup = Setup::new("drops-idle");
    setup.stdout(&["handover", "1"]);
    let db = setup.db();
    // The lead task waits held, which a take-back of a queued task alone left alive.
    db.execute_batch(
        "UPDATE tasks SET state = 'held' WHERE key = 'priory:ask:1:1';
         INSERT INTO holds (task, reason, kind, resume)
           SELECT id, 'b', 'person', 'ready' FROM tasks WHERE key = 'priory:ask:1:1';",
    )
    .unwrap();

    let taken = setup.post("/api/asks/1/takeback", r#"{"revision": 1}"#);

    assert_eq!(taken.0, 200, "{}", taken.1);
    assert_eq!(
        setup.leads()[0],
        ("priory:ask:1:1".to_owned(), "dropped".to_owned())
    );
    let open_holds: i64 = db
        .query_row(
            "SELECT count(*) FROM holds WHERE released IS NULL AND task =
               (SELECT id FROM tasks WHERE key = 'priory:ask:1:1')",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(open_holds, 0);
    // A lead task with a live run goes on: only its answer is refused.
    setup.stdout(&["handover", "1"]);
    db.execute_batch(
        "UPDATE tasks SET state = 'running' WHERE key = 'priory:ask:1:1' AND state = 'queued';
         INSERT INTO runs (task, step, tmux, session, started)
           SELECT id, 'answer', 't', 'lead-run', '2026-11-17T10:30:00Z' FROM tasks
           WHERE key = 'priory:ask:1:1' AND state = 'running';",
    )
    .unwrap();
    let again = setup.post("/api/asks/1/takeback", r#"{"revision": 1}"#);
    assert_eq!(again.0, 200, "{}", again.1);
    assert_eq!(
        setup.leads().last().unwrap(),
        &("priory:ask:1:1".to_owned(), "running".to_owned())
    );
}

#[test]
fn history_offers_an_overturn_only_where_the_route_takes_it() {
    let setup = Setup::new("overturn-done");
    setup
        .db()
        .execute_batch(
            "INSERT INTO tasks (id, key, workflow, step, state, trigger, source, changed)
               VALUES (7, 'cli:7', 'implement', 'implement', 'done', 'cli', 'e7',
                 '2026-11-17T09:00:00Z');
             INSERT INTO asks (id, task, step, kind, question, options, answer, answered,
               answered_by, created)
               VALUES (12, 7, 'implement', 'agent', 'Retry?', '[\"yes\",\"no\"]', 'yes',
                 '2026-11-17T10:12:00Z', 'auto', '2026-11-17T10:11:00Z');",
        )
        .unwrap();

    let refused = setup.post("/api/asks/12/overturn", r#"{"text": "No."}"#);
    let (_, history) = setup.send(
        "GET",
        "/api/history?since=2026-11-17T00:00:00Z",
        &format!("Authorization: Bearer {TOKEN}\r\n"),
        "",
    );

    assert_eq!(refused.0, 422, "{}", refused.1);
    assert!(
        error(&refused.1)
            .as_str()
            .unwrap()
            .starts_with("task 7 is done and "),
        "{}",
        refused.1
    );
    let history: Value = serde_json::from_str(&history).unwrap();
    let auto = history["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["ask"] == 12)
        .unwrap_or_else(|| panic!("{history:#}"));
    assert_eq!(auto["overturn_refusal"], error(&refused.1));
}
