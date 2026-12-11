//! A `pre` script that exits 3: the request is published held, with an ask to a person whose
//! answer releases or drops the task.

#[allow(dead_code)]
mod harness;
#[allow(dead_code)]
mod tmux_dir;

use serde_json::{Value, json};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};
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

const GITHUB: &str = r#"
source = "github"
repo = "owner/repo"
on = "issues.labeled"
filter = { label = "agent" }
workflow = "implement"
key = "issue.number"
band = "today"

[pre]
argv = ["scripts/pre"]
"#;

const CLI: &str = r#"
source = "cli"
repo = "owner/repo"
workflow = "implement"

[pre]
argv = ["scripts/pre"]
"#;

/// Asks a person, and moves the task to the band `later` as it does.
const ASKS: &str = "#!/bin/sh\ncat >/dev/null\nprintf '%s' '{\"reason\": \"Is this a duplicate of #12?\", \"band\": \"later\"}'\nexit 3\n";

const EVENTS_PATH: &str = "repos/owner/repo/issues/events?per_page=100&page=1";

/// A factory with a GitHub trigger and `triggers/cli.toml`, both running `ASKS` as their `pre`, a
/// fake `gh`, a machine with no memory free so no run starts, and a daemon once `start` runs.
struct Setup {
    dir: PathBuf,
    tmux: TmuxDir,
    daemon: Option<Child>,
}

impl Setup {
    fn new(name: &str) -> Self {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("pre-ask")
            .join(name);
        priory_runtime::runtime::remove_sealed(&dir);
        for (path, content) in [
            ("factory/factory.toml", "name = \"demo\""),
            ("factory/agents/implementer/agent.md", AGENT),
            ("factory/workflows/implement.toml", WORKFLOW),
            ("factory/triggers/agent-label.toml", GITHUB),
            ("factory/triggers/cli.toml", CLI),
            ("factory/scripts/pre", ASKS),
            (
                "proc/meminfo",
                "MemTotal:       67108864 kB\nMemFree:        0 kB\nMemAvailable:   0 kB\n",
            ),
            ("proc/loadavg", "0.00 0.00 0.00 1/100 1\n"),
            ("proc/sys/kernel/hostname", "runner\n"),
        ] {
            write(&dir.join(path), content);
        }
        fs::set_permissions(
            dir.join("factory/scripts/pre"),
            fs::Permissions::from_mode(0o755),
        )
        .unwrap();
        fs::create_dir_all(dir.join("home")).unwrap();
        let tmux = TmuxDir::new(&dir);
        let setup = Setup {
            dir,
            tmux,
            daemon: None,
        };
        setup.answer(&[]);
        setup
    }

    fn factory(&self) -> String {
        self.dir.join("factory").to_str().unwrap().to_owned()
    }

    /// Makes the fake `gh` answer the issue events with `events`, newest first, and `[]` otherwise.
    fn answer(&self, events: &[Value]) {
        let file = self.dir.join("events.json");
        write(&file, &Value::Array(events.to_vec()).to_string());
        let script = format!(
            "#!/bin/sh\ncase \"$*\" in\n  \"api {EVENTS_PATH}\"*) cat '{}' ;;\n  *) echo '[]' ;;\nesac\n",
            file.display()
        );
        let gh = self.dir.join("bin/gh");
        write(&gh, &script);
        fs::set_permissions(&gh, fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn command(&self) -> Command {
        let path = format!(
            "{}:{}",
            self.dir.join("bin").display(),
            std::env::var("PATH").unwrap()
        );
        let mut command = harness::priory();
        command
            .env_remove("TMUX")
            .env("PATH", path)
            .env("TMUX_TMPDIR", self.tmux.path())
            .env("XDG_RUNTIME_DIR", self.tmux.path())
            .env("HERDR_BUS_DB", self.dir.join("bus.db"))
            .env("PRIORY_DB", self.dir.join("priory.db"))
            .env("PRIORY_HOME", self.dir.join("home"))
            .env("PRIORY_PROC", self.dir.join("proc"))
            .env("USER", "sam")
            .current_dir(&self.dir);
        command
    }

    fn priory(&self, args: &[&str]) -> Output {
        self.command().args(args).output().unwrap()
    }

    /// Polls the GitHub trigger once with no events, so polling knows where it stands, then once
    /// more with `events`.
    fn polled(&self, events: &[Value]) {
        let base = labeled(100, 41, "bug");
        self.answer(std::slice::from_ref(&base));
        succeeded(&self.priory(&["intake", "--once", &self.factory()]));
        let mut answer = events.to_vec();
        answer.push(base);
        self.answer(&answer);
        succeeded(&self.priory(&["intake", "--once", &self.factory()]));
    }

    fn start(&mut self) {
        let log = fs::File::create(self.dir.join("daemon.log")).unwrap();
        self.daemon = Some(
            self.command()
                .args(["daemon", &self.factory()])
                .stdout(Stdio::null())
                .stderr(log)
                .spawn()
                .unwrap(),
        );
    }

    fn db(&self) -> rusqlite::Connection {
        rusqlite::Connection::open(self.dir.join("priory.db")).unwrap()
    }

    /// Each task's id, state, band and reason, oldest first, once `count` tasks have an open ask.
    fn asked(&self, count: usize) -> Vec<Ask> {
        let read = || -> Vec<Ask> {
            let Ok(db) = rusqlite::Connection::open(self.dir.join("priory.db")) else {
                return vec![];
            };
            let Ok(mut query) = db.prepare(
                "SELECT asks.id, asks.revision, asks.question, asks.options, tasks.state,
                   tasks.band, tasks.reason, tasks.id
                 FROM asks JOIN tasks ON tasks.id = asks.task ORDER BY asks.id",
            ) else {
                return vec![];
            };
            query
                .query_map([], |row| {
                    Ok(Ask {
                        id: row.get::<_, i64>(0)?.to_string(),
                        revision: row.get::<_, i64>(1)?.to_string(),
                        question: row.get(2)?,
                        options: row.get(3)?,
                        state: row.get(4)?,
                        band: row.get(5)?,
                        reason: row.get(6)?,
                        task: row.get(7)?,
                    })
                })
                .map(|rows| rows.filter_map(Result::ok).collect())
                .unwrap_or_default()
        };
        let mut asks = vec![];
        let found = until(Duration::from_secs(30), || {
            asks = read();
            asks.len() == count
        });
        assert!(found, "{asks:?}\n{}", self.log());
        asks
    }

    /// The person's answer `text` to `ask`.
    fn answers(&self, ask: &Ask, text: &str) {
        succeeded(&self.priory(&["answer", "--revision", &ask.revision, &ask.id, text]));
    }

    /// The task's state and reason once its state is `state`.
    fn settled(&self, task: i64, state: &str) -> String {
        let mut reason = String::new();
        let found = until(Duration::from_secs(30), || {
            let row: Option<(String, Option<String>)> = self
                .db()
                .query_row(
                    "SELECT state, reason FROM tasks WHERE id = ?1",
                    [task],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .ok();
            match row {
                Some((now, why)) if now == state => {
                    reason = why.unwrap_or_default();
                    true
                }
                _ => false,
            }
        });
        assert!(found, "task {task} never became {state}\n{}", self.log());
        reason
    }

    fn log(&self) -> String {
        fs::read_to_string(self.dir.join("daemon.log")).unwrap_or_default()
    }
}

impl Drop for Setup {
    fn drop(&mut self) {
        if let Some(mut daemon) = self.daemon.take() {
            let _ = daemon.kill();
            let _ = daemon.wait();
        }
    }
}

#[derive(Debug)]
struct Ask {
    id: String,
    revision: String,
    question: String,
    options: String,
    state: String,
    band: String,
    reason: String,
    task: i64,
}

fn write(file: &Path, content: &str) {
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, content).unwrap();
}

fn succeeded(output: &Output) {
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn labeled(id: u64, number: u64, label: &str) -> Value {
    json!({
        "id": id,
        "event": "labeled",
        "created_at": "2026-11-17T10:00:00Z",
        "actor": { "login": "sam" },
        "label": { "name": label, "color": "ededed" },
        "issue": {
            "id": 9000 + number,
            "number": number,
            "title": "Fix the thing",
            "html_url": format!("https://github.com/owner/repo/issues/{number}"),
            "user": { "login": "sam" },
            "created_at": "2026-11-17T09:00:00Z"
        }
    })
}

/// Waits until `done` holds, at most `limit`.
fn until(limit: Duration, mut done: impl FnMut() -> bool) -> bool {
    let start = Instant::now();
    while start.elapsed() < limit {
        if done() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    done()
}

const HELD: &str = "held: asked by scripts/pre: Is this a duplicate of #12?, until a person answers whether to start it";

#[test]
fn a_polled_event_whose_script_exits_3_is_held_on_an_ask_that_releases_or_drops_it() {
    let mut setup = Setup::new("polled");
    setup.polled(&[labeled(102, 43, "agent"), labeled(101, 42, "agent")]);
    setup.start();

    let asks = setup.asked(2);
    for ask in &asks {
        assert_eq!(ask.question, "Is this a duplicate of #12?");
        assert_eq!(ask.options, r#"["release","drop"]"#);
        assert_eq!(ask.state, "held");
        assert_eq!(ask.band, "later", "the script's rewrite still applies");
        assert_eq!(ask.reason, HELD);
    }

    setup.answers(&asks[0], "release");
    setup.answers(&asks[1], "drop");

    setup.settled(asks[0].task, "queued");
    assert_eq!(
        setup.settled(asks[1].task, "dropped"),
        "dropped by a person after its pre script asked"
    );
}

#[test]
fn a_cli_request_whose_script_exits_3_is_held_on_an_ask_that_releases_or_drops_it() {
    let mut setup = Setup::new("cli");
    for key in ["docs-1", "docs-2"] {
        let output = setup.priory(&[
            "request",
            &setup.factory(),
            "--workflow",
            "implement",
            "--key",
            key,
            "Fix the docs",
        ]);
        succeeded(&output);
        assert_eq!(
            String::from_utf8_lossy(&output.stderr),
            "priory request: held by scripts/pre: Is this a duplicate of #12?\n"
        );
    }
    setup.start();

    let asks = setup.asked(2);
    for ask in &asks {
        assert_eq!(ask.question, "Is this a duplicate of #12?");
        assert_eq!(ask.options, r#"["release","drop"]"#);
        assert_eq!(ask.state, "held");
        assert_eq!(ask.band, "later");
        assert_eq!(ask.reason, HELD);
    }

    setup.answers(&asks[0], "release");
    setup.answers(&asks[1], "drop");

    setup.settled(asks[0].task, "queued");
    assert_eq!(
        setup.settled(asks[1].task, "dropped"),
        "dropped by a person after its pre script asked"
    );
}

/// `priory intake pre agent-label` on an issue labeled `agent`, with `scripts/pre` printing `out`
/// and exiting 3.
fn tried(setup: &Setup, out: &str) -> Value {
    let script = setup.dir.join("factory/scripts/pre");
    write(&setup.dir.join("out"), out);
    write(
        &script,
        &format!(
            "#!/bin/sh\ncat >/dev/null\ncat '{}'\nexit 3\n",
            setup.dir.join("out").display()
        ),
    );
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    let event = json!({
        "id": "0196f2a8-0000-7000-8000-000000000042",
        "type": "github.issues.labeled",
        "subject": "owner/repo#42",
        "time": "2026-11-17T10:00:00Z",
        "data": { "repo": "owner/repo", "issue": 42, "title": "Fix the thing", "label": "agent",
                  "actor": "sam", "triggers": ["agent-label"] }
    });
    let mut child = setup
        .command()
        .args(["intake", "pre", &setup.factory(), "agent-label"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    std::io::Write::write_all(
        &mut child.stdin.take().unwrap(),
        event.to_string().as_bytes(),
    )
    .unwrap();
    let output = child.wait_with_output().unwrap();
    succeeded(&output);
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn priory_intake_pre_shows_a_script_that_exits_3_asking_even_when_its_output_fails_a_check() {
    let setup = Setup::new("tried");
    let default = "scripts/pre asks whether to start this task";
    for (out, question, failed) in [
        (
            r#"{"reason": "Start it?", "band": "tomorow"}"#,
            "Start it?",
            "band `tomorow` is not one of the factory's: blocker, now, today, later",
        ),
        (
            r#"{"reason": ["Start it?"]}"#,
            default,
            "`reason` is not a string",
        ),
        (
            "{bug} Crash on start: a duplicate?\n",
            "{bug} Crash on start: a duplicate?",
            "stdout is not JSON: key must be a string at line 1 column 2",
        ),
        (
            "\u{1b}[31mDuplicate of #12?\u{1b}[0m\u{7}\n",
            "Duplicate of #12?",
            "",
        ),
    ] {
        let printed = tried(&setup, out);

        assert_eq!(printed["outcome"], "asked", "{out}");
        let pre = &printed["message"]["data"]["pre"];
        assert_eq!(pre["asked"], question, "{out}");
        assert_eq!(printed["message"]["data"]["band"], "today", "{out}");
        match failed {
            "" => assert_eq!(printed["failed"], Value::Null),
            failed => {
                assert_eq!(pre["failed"], failed);
                assert_eq!(
                    printed["failed"],
                    format!("pre of trigger agent-label: {failed}")
                );
            }
        }
    }
}
