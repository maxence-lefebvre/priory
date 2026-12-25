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
        let mut stream = TcpStream::connect(&self.address).unwrap();
        stream
            .write_all(
                format!(
                    "POST {path} HTTP/1.1\r\nHost: {}\r\nAuthorization: Bearer {TOKEN}\r\n\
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

#[test]
fn an_ask_the_hands_off_rules_keep_for_a_person_is_refused() {
    let setup = Setup::new("refused");

    for (ask, why) in [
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
    ] {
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
