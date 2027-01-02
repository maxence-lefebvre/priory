#[allow(dead_code)]
#[path = "../harness/mod.rs"]
mod harness;

#[path = "../conform/mod.rs"]
mod conform;
#[path = "../tmux_dir/mod.rs"]
mod tmux_dir;

use herdr_bus::{Bus, Output as BusOutput};
use serde_json::{Value, json};
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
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

const SERVE: &str =
    "name = \"demo\"\n\n[serve]\nlisten = \"127.0.0.1:0\"\ntoken_env = \"TEST_TOKEN\"\n";

const TOKEN: &str = "s3cret-token";

const HOOKS: &str = "name = \"demo\"\n\n[serve]\nlisten = \"127.0.0.1:0\"\ntoken_env = \"TEST_TOKEN\"\n\n[webhooks.github]\nsecret_env = \"TEST_SECRET\"\n";

/// A factory, a bus, a state file and Priory home under the test's own directory. Dropping it kills
/// the server it started and the tmux server of its daemon.
struct Setup {
    dir: PathBuf,
    server: Option<Child>,
    /// The thread that copies the server's stderr to `server.log`.
    copy: Option<std::thread::JoinHandle<std::io::Result<u64>>>,
    /// The GitHub webhook secret, generated for this test.
    secret: String,
    tmux: TmuxDir,
}

impl Setup {
    fn new(name: &str, settings: &str) -> Self {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("serve")
            .join(name);
        priory_runtime::runtime::remove_sealed(&dir);
        let files = [
            ("factory/factory.toml", settings),
            ("factory/agents/implementer/agent.md", AGENT),
            ("factory/workflows/implement.toml", WORKFLOW),
        ];
        for (path, content) in files {
            let file = dir.join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, content).unwrap();
        }
        fs::create_dir_all(dir.join("fake")).unwrap();
        let setup = Setup {
            tmux: TmuxDir::new(&dir),
            dir,
            server: None,
            copy: None,
            secret: uuid::Uuid::new_v4().to_string(),
        };
        setup
            .bus()
            .declare(&BusOutput::new("factory.intake"))
            .unwrap();
        succeeded(&setup.priory(&["tasks"]));
        setup
    }

    fn bus(&self) -> Bus {
        Bus::open(&self.dir.join("bus.db")).unwrap()
    }

    fn factory(&self) -> String {
        self.dir.join("factory").to_str().unwrap().to_owned()
    }

    fn command(&self) -> Command {
        let fake = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fake");
        let path = std::env::join_paths(
            std::iter::once(fake).chain(std::env::split_paths(&std::env::var_os("PATH").unwrap())),
        )
        .unwrap();
        let mut command = harness::priory();
        command
            .env_remove("TMUX")
            .env("PATH", path)
            .env("TMUX_TMPDIR", self.tmux.path())
            .env("XDG_RUNTIME_DIR", self.tmux.path())
            .env("HERDR_BUS_DB", self.dir.join("bus.db"))
            .env("PRIORY_DB", self.dir.join("priory.db"))
            .env("PRIORY_HOME", self.dir.join("home"))
            .env("FAKE_DIR", self.dir.join("fake"))
            .env("TEST_TOKEN", TOKEN)
            .env("TEST_SECRET", &self.secret)
            .env("PRIORY_NOW", "2026-11-17T12:00:00Z");
        command
    }

    fn priory(&self, args: &[&str]) -> Output {
        self.command().args(args).output().unwrap()
    }

    /// Two tasks, the second queued, and an open ask on the first.
    fn seed(&self) {
        for (key, text) in [("docs-1", "Fix the docs"), ("docs-2", "Fix the\nreadme")] {
            let factory = self.factory();
            let output = self.priory(&[
                "request",
                &factory,
                "--repo",
                "owner/repo",
                "--workflow",
                "implement",
                "--key",
                key,
                text,
            ]);
            succeeded(&output);
        }
        succeeded(&self.priory(&["daemon", &self.factory(), "--once"]));
        let db = rusqlite::Connection::open(self.dir.join("priory.db")).unwrap();
        db.execute(
            "INSERT INTO asks (task, step, kind, revision, question, options)
             VALUES (1, 'implement', 'agent', 2, 'Which way?\nPick one.', '[\"left\",\"right\"]')",
            [],
        )
        .unwrap();
    }

    /// Starts `priory <args>` and returns the address it prints once it listens.
    fn start(&mut self, args: &[&str]) -> String {
        let mut command = self.command();
        command.args(args);
        self.listen(command)
    }

    /// Starts `command` and returns the address it prints once it listens.
    fn listen(&mut self, mut command: Command) -> String {
        let args: Vec<_> = command.get_args().map(|arg| arg.to_owned()).collect();
        // A server it replaced would outlive the test.
        self.stop();
        let mut child = command.stderr(Stdio::piped()).spawn().unwrap();
        let mut stderr = BufReader::new(child.stderr.take().unwrap());
        self.server = Some(child);
        let mut said = String::new();
        loop {
            let mut line = String::new();
            assert!(
                stderr.read_line(&mut line).unwrap() > 0,
                "priory {args:?} exited before it listened: {said}"
            );
            if let Some(address) = line.trim().strip_prefix("priory: serving on http://") {
                let mut log = fs::File::create(self.dir.join("server.log")).unwrap();
                log.write_all(said.as_bytes()).unwrap();
                self.copy = Some(std::thread::spawn(move || {
                    std::io::copy(&mut stderr, &mut log)
                }));
                return address.to_owned();
            }
            said.push_str(&line);
        }
    }
}

impl Setup {
    /// Everything the server wrote to stderr. It stops the server, which writes nothing after a
    /// reply, and waits for the copy thread to reach the end of its stderr.
    fn server_log(&mut self) -> String {
        self.stop();
        if let Some(copy) = self.copy.take() {
            copy.join().unwrap().unwrap();
        }
        fs::read_to_string(self.dir.join("server.log")).unwrap()
    }
}

impl Setup {
    /// Kills the server, if one runs.
    fn stop(&mut self) {
        if let Some(mut server) = self.server.take() {
            let _ = server.kill();
            let _ = server.wait();
        }
    }
}

impl Drop for Setup {
    fn drop(&mut self) {
        self.stop();
    }
}

fn succeeded(output: &Output) {
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// Runs `command`, killed if it still runs after `limit`, so a server that starts fails the test.
fn within(mut command: Command, limit: Duration) -> Output {
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + limit;
    while child.try_wait().unwrap().is_none() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    let _ = child.kill();
    child.wait_with_output().unwrap()
}

/// Sends `head` as a whole request head and returns the status code and body.
fn raw(address: &str, head: &str) -> (u16, String) {
    let mut stream = TcpStream::connect(address).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(60)))
        .unwrap();
    stream.write_all(head.as_bytes()).unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    let status = response[9..12].parse().unwrap();
    let body = response.split_once("\r\n\r\n").map_or("", |(_, body)| body);
    (status, body.to_owned())
}

fn get(address: &str, path: &str, token: Option<&str>) -> (u16, String) {
    let auth = token.map_or(String::new(), |token| {
        format!("Authorization: Bearer {token}\r\n")
    });
    raw(
        address,
        &format!("GET {path} HTTP/1.1\r\nHost: {address}\r\n{auth}Connection: close\r\n\r\n"),
    )
}

/// `api` of `path`, read again while its diff answers busy, as the review page does. A task's or a
/// pull request's read waits 2 s for a fetch, and a first fetch can take longer on a loaded machine.
fn fetched(address: &str, path: &str) -> Value {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let read = api(address, path);
        let diff = read.get("diff").unwrap_or(&read);
        if diff["state"] != "busy" {
            return read;
        }
        assert!(Instant::now() < deadline, "{path} stayed busy: {read}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn api(address: &str, path: &str) -> Value {
    let (status, body) = get(address, path, Some(TOKEN));
    assert_eq!(status, 200, "{path}: {body}");
    serde_json::from_str(&body).unwrap()
}

/// `desk` without each ask's `lead` and `lead_refusal`, which only `/api/desk` gives.
fn without_leads(desk: &mut Value) {
    for list in ["items", "ranked"] {
        let items = desk.get_mut(list).and_then(Value::as_array_mut);
        for item in items.into_iter().flatten() {
            if let Some(item) = item.as_object_mut() {
                item.remove("lead");
                item.remove("lead_refusal");
            }
        }
    }
}

fn json_of(setup: &Setup, verb: &str) -> Value {
    // `serve` reads the factory, and the queue lists its workflows only when given it too.
    let factory = setup.factory();
    let output = match verb {
        "queue" => setup.priory(&[verb, &factory, "--json"]),
        _ => setup.priory(&[verb, "--json"]),
    };
    succeeded(&output);
    serde_json::from_slice(&output.stdout).unwrap()
}

/// Whether process `pid` holds a listening TCP socket, or `None` when this host's `/proc` shows
/// neither its descriptors nor a TCP table to read them against.
fn listening(pid: u32) -> Option<bool> {
    let sockets: Vec<String> = fs::read_dir(format!("/proc/{pid}/fd"))
        .ok()?
        .filter_map(|fd| fs::read_link(fd.ok()?.path()).ok())
        .filter_map(|link| {
            let link = link.to_string_lossy().into_owned();
            Some(link.strip_prefix("socket:[")?.strip_suffix(']')?.to_owned())
        })
        .collect();
    // A kernel built without IPv6 has no tcp6 table, and so no IPv6 socket to listen on.
    let tables: Vec<String> = ["tcp", "tcp6"]
        .iter()
        .filter_map(|table| fs::read_to_string(format!("/proc/{pid}/net/{table}")).ok())
        .collect();
    if tables.is_empty() {
        return None;
    }
    Some(tables.iter().any(|table| {
        table
            .lines()
            .skip(1)
            .map(|line| line.split_whitespace().collect::<Vec<_>>())
            // State 0A is LISTEN; column 9 is the socket's inode.
            .any(|cells| cells[3] == "0A" && sockets.contains(&cells[9].to_owned()))
    }))
}

impl Setup {
    /// `seed`'s asks on band `later`, an ask on a third task in band `now`, and an outside ask.
    fn seed_bands(&self) {
        self.seed();
        let factory = self.factory();
        succeeded(&self.priory(&[
            "request",
            &factory,
            "--repo",
            "owner/repo",
            "--workflow",
            "implement",
            "--key",
            "docs-3",
            "--band",
            "now",
            "Fix the index",
        ]));
        succeeded(&self.priory(&["daemon", &factory, "--once"]));
        let db = rusqlite::Connection::open(self.dir.join("priory.db")).unwrap();
        db.execute(
            "INSERT INTO asks (task, step, kind, revision, question, options)
             VALUES (3, 'implement', 'agent', 1, 'Now?', '[\"yes\",\"no\"]')",
            [],
        )
        .unwrap();
        let outside = json!({ "title": "Ship it?", "options": ["ship", "wait"], "key": "REL-7" });
        succeeded(&self.priory(&["ask", "review-7", &outside.to_string()]));
    }
}

fn ids(asks: &Value) -> Vec<Value> {
    asks["asks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|ask| ask["id"].clone())
        .collect()
}

/// Answering `approve-pr` lets `open-pr` run; answering `approve-plan` waits for `approve-pr`.
const GATED: &str = r#"
start = "implement"

[[steps]]
id = "implement"
decides = "model"
agent = "implementer"
prompt = "Implement the issue."
effect = "reversible"
next = { passed = "approve-plan", failed = "stop" }

[[steps]]
id = "approve-plan"
decides = "human"
effect = "none"
options = ["approved", "rejected"]
next = { approved = "approve-pr", rejected = "stop" }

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

impl Setup {
    /// Tasks 1 to 3 graded red, green and none; asks 1 to 4 and the outside ask `review-7`.
    fn seed_risks(&self) {
        fs::write(self.dir.join("factory/workflows/implement.toml"), GATED).unwrap();
        let factory = self.factory();
        for key in ["docs-1", "docs-2", "docs-3"] {
            succeeded(&self.priory(&[
                "request",
                &factory,
                "--repo",
                "owner/repo",
                "--workflow",
                "implement",
                "--key",
                key,
                "Fix the docs",
            ]));
        }
        succeeded(&self.priory(&["daemon", &factory, "--once"]));
        let db = rusqlite::Connection::open(self.dir.join("priory.db")).unwrap();
        db.execute_batch(
            r#"UPDATE tasks SET grade = 'red' WHERE id = 1;
            UPDATE tasks SET grade = 'green' WHERE id = 2;
            INSERT INTO asks (task, step, kind, question, options)
              VALUES (1, 'approve-pr', 'step', 'Open the PR?', '["open","stop"]');
            INSERT INTO asks (task, step, kind, question, options)
              VALUES (2, 'approve-plan', 'step', 'Plan ok?', '["approved","rejected"]');
            INSERT INTO asks (task, step, kind, question, options, command)
              VALUES (3, 'implement', 'agent', 'Deploy?', '["deploy","wait"]',
                '{"argv":["make","deploy"],"target":"worktree","dir":"/tmp","runs":["deploy"]}');
            INSERT INTO asks (task, step, kind, question, options)
              VALUES (3, 'implement', 'agent', 'Which way?', '["left","right"]');"#,
        )
        .unwrap();
        let outside =
            json!({ "title": "Ship it?", "options": ["ship", "wait"], "command": "make ship" });
        succeeded(&self.priory(&["ask", "review-7", &outside.to_string()]));
    }
}

fn ranked(desk: &Value) -> Vec<(Value, Value)> {
    desk["ranked"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| (item["kind"].clone(), item["id"].clone()))
        .collect()
}

fn header<'a>(head: &'a str, name: &str) -> Option<&'a str> {
    head.lines()
        .find_map(|line| line.strip_prefix(&format!("{name}: ")))
}

const TRIGGER: &str = r#"
source = "github"
repo = "owner/repo"
on = "issues.labeled"
filter = { label = "agent" }
workflow = "implement"
key = "issue.number"
band = "today"
"#;

/// `sha256=` and the hex HMAC-SHA256 of `body` under `secret`, as GitHub signs a delivery.
fn sign(secret: &str, body: &[u8]) -> String {
    use hmac::{KeyInit, Mac};
    let mut mac = hmac::Hmac::<sha2::Sha256>::new_from_slice(secret.as_bytes()).unwrap();
    mac.update(body);
    let hex: String = mac
        .finalize()
        .into_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("sha256={hex}")
}

impl Setup {
    /// A factory with `[serve]`, the GitHub webhook and a trigger on `agent` labels.
    fn hooks(name: &str) -> Self {
        let setup = Setup::new(name, HOOKS);
        fs::create_dir_all(setup.dir.join("factory/triggers")).unwrap();
        fs::write(setup.dir.join("factory/triggers/agent-label.toml"), TRIGGER).unwrap();
        setup
    }

    /// Everything on `factory.intake`, oldest first, each checked against its schema.
    fn published(&self) -> Vec<herdr_bus::Message> {
        let mut messages = self
            .bus()
            .messages(&herdr_bus::MessageQuery {
                output: Some("factory.intake".into()),
                limit: 1000,
                ..herdr_bus::MessageQuery::default()
            })
            .unwrap();
        messages.reverse();
        for stored in &messages {
            conform::conforms(&serde_json::to_value(&stored.message).unwrap());
        }
        messages.into_iter().map(|stored| stored.message).collect()
    }
}

const EVENTS_PATH: &str = "repos/owner/repo/issues/events?per_page=100&page=1";

impl Setup {
    /// Runs `priory intake --once` with `gh api <path>` answering `events` for the issue events
    /// and `[]` for anything else.
    fn poll(&self, events: Value) {
        self.poll_answering(&[(EVENTS_PATH, events)]);
    }

    /// Polls once with a fake `gh` that answers each `gh api <path>...` from `answers`.
    fn poll_answering(&self, answers: &[(&str, Value)]) {
        self.poll_at(answers, "2026-11-17T12:00:00Z");
    }

    /// Polls once as `poll_answering` does, with the intake's clock at `now`.
    fn poll_at(&self, answers: &[(&str, Value)], now: &str) {
        let mut script = String::from("#!/bin/sh\ncase \"$*\" in\n");
        for (at, (path, answer)) in answers.iter().enumerate() {
            let file = self.dir.join(format!("answer-{at}.json"));
            fs::write(&file, answer.to_string()).unwrap();
            script.push_str(&format!("  \"api {path}\"*) cat '{}' ;;\n", file.display()));
        }
        script.push_str("  *) echo '[]' ;;\nesac\n");
        let gh = self.dir.join("bin/gh");
        fs::create_dir_all(gh.parent().unwrap()).unwrap();
        fs::write(&gh, script).unwrap();
        fs::set_permissions(&gh, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        let path = format!(
            "{}:{}",
            gh.parent().unwrap().display(),
            std::env::var("PATH").unwrap()
        );
        let mut command = self.command();
        command
            .args(["intake", "--once", &self.factory()])
            .env("PATH", path)
            .env("PRIORY_NOW", now);
        succeeded(&command.output().unwrap());
    }

    fn kinds(&self) -> Vec<String> {
        self.published().into_iter().map(|m| m.kind).collect()
    }
}

/// A GitHub `pull_request` payload's pull request 43 of `owner/repo`.
fn pull() -> Value {
    json!({
        "id": 555,
        "number": 43,
        "title": "Add the thing",
        "html_url": "https://github.com/owner/repo/pull/43",
        "user": { "login": "sam" },
        "created_at": "2026-11-17T09:00:00Z",
        "updated_at": "2026-11-17T10:00:00Z",
        "closed_at": "2026-11-17T11:00:00Z",
        "merged": true,
        "merge_commit_sha": "def456",
        "body": "Reverts owner/repo#7",
        "head": { "ref": "priory/3", "sha": "abc123" },
        "base": { "ref": "main" }
    })
}

/// A report with its sections out of alphabetical order, so a read in any other order shows.
fn report() -> Value {
    json!({
        "date": "2026-11-20",
        "since": "2026-11-19T18:00:00+01:00",
        "greeting": "Bonjour, Sam",
        "sections": [
            {
                "id": "sentry",
                "title": "Sentry",
                "count": 1,
                "rows": [{
                    "id": "eng-2409",
                    "key": "ENG-2409",
                    "text": "Release build pauses on a DWARF breakpoint",
                    "meta": "41 events",
                    "state": null,
                    "owner": null,
                    "time": null,
                    "pick": {
                        "id": "2026-11-20_sentry_eng-2409",
                        "options": ["Take", "Later", "Drop"],
                        "recommended": "Take",
                        "chosen": null,
                        "applied": null
                    },
                    "comments": []
                }]
            },
            {
                "id": "backlog",
                "title": "Backlog",
                "count": null,
                "rows": [
                    { "id": null, "key": null, "text": "Second", "meta": null, "state": null,
                      "owner": null, "time": null, "pick": null, "comments": [] },
                    { "id": null, "key": null, "text": "First", "meta": null, "state": null,
                      "owner": "on Sam", "time": "09:00", "pick": null, "comments": [] }
                ]
            }
        ]
    })
}

impl Setup {
    /// Runs `priory report put TASK -` with `report` on stdin.
    fn put(&self, task: &str, report: &Value) -> Output {
        let mut child = self
            .command()
            .args(["report", "put", task, "-"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(report.to_string().as_bytes())
            .unwrap();
        child.wait_with_output().unwrap()
    }

    fn shown(&self, args: &[&str]) -> Value {
        let mut all = vec!["report", "show"];
        all.extend(args);
        all.push("--json");
        let output = self.priory(&all);
        succeeded(&output);
        serde_json::from_slice(&output.stdout).unwrap()
    }
}

impl Setup {
    fn schedule(&self, name: &str, trigger: &str) {
        fs::create_dir_all(self.dir.join("factory/triggers")).unwrap();
        fs::write(
            self.dir.join(format!("factory/triggers/{name}.toml")),
            trigger,
        )
        .unwrap();
    }

    fn json_at(&self, now: &str, args: &[&str]) -> Value {
        let output = self
            .command()
            .env("PRIORY_NOW", now)
            .args(args)
            .output()
            .unwrap();
        succeeded(&output);
        serde_json::from_slice(&output.stdout).unwrap()
    }
}

/// Posts `body` as JSON with the token and `extra` header lines, and returns the status and body.
fn post(address: &str, path: &str, extra: &str, body: &str) -> (u16, String) {
    raw(
        address,
        &format!(
            "POST {path} HTTP/1.1\r\nHost: {address}\r\nAuthorization: Bearer {TOKEN}\r\n\
             Content-Type: application/json\r\n{extra}Content-Length: {}\r\n\r\n{body}",
            body.len()
        ),
    )
}

impl Setup {
    /// `seed`, with task 1 asleep on its open ask, as an agent's ask leaves it.
    fn asleep_on_ask(&self) {
        self.seed();
        self.db()
            .execute("UPDATE tasks SET state = 'asleep' WHERE id = 1", [])
            .unwrap();
    }

    fn db(&self) -> rusqlite::Connection {
        rusqlite::Connection::open(self.dir.join("priory.db")).unwrap()
    }

    /// Ask 1 as `priory asks --json` lists it.
    fn ask(&self) -> Value {
        json_of(self, "asks")["asks"][0].clone()
    }
}

/// Polls `done` until it holds, for at most 20 seconds, which covers a reload's poll and settle.
fn eventually(what: &str, done: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

const DEFAULTS: &str = "name = \"demo\"\n\n[serve]\nlisten = \"127.0.0.1:0\"\ntoken_env = \"TEST_TOKEN\"\n\n[request]\nworkflow = \"implement\"\nband = \"today\"\n";

/// A browser's `PushSubscription.toJSON()` for a fresh key pair, at `endpoint`.
fn subscription(endpoint: &str) -> (Value, p256::SecretKey) {
    use base64ct::{Base64UrlUnpadded, Encoding};
    use p256::elliptic_curve::Generate;
    let key = p256::SecretKey::generate();
    let public = key.public_key().to_sec1_bytes();
    let auth: [u8; 16] = *uuid::Uuid::new_v4().as_bytes();
    let json = json!({
        "endpoint": endpoint,
        "expirationTime": null,
        "keys": {
            "p256dh": Base64UrlUnpadded::encode_string(&public),
            "auth": Base64UrlUnpadded::encode_string(&auth),
        },
    });
    (json, key)
}

/// The plaintext of an RFC 8291 `body` sent to the subscription whose private key is `key`.
fn decrypt(body: &[u8], key: &p256::SecretKey, auth: &[u8]) -> Vec<u8> {
    use aes_gcm::aead::{Aead, KeyInit};
    let expand = |salt: &[u8], secret: &[u8], info: &[u8], out: &mut [u8]| {
        hkdf::Hkdf::<sha2::Sha256>::new(Some(salt), secret)
            .expand(info, out)
            .unwrap();
    };
    let (salt, rest) = body.split_at(16);
    let length = usize::from(rest[4]);
    let (from, sealed) = rest[5..].split_at(length);
    let server = p256::PublicKey::from_sec1_bytes(from).unwrap();
    let shared = p256::ecdh::diffie_hellman(key.to_nonzero_scalar(), server.as_affine());
    let to = key.public_key().to_sec1_bytes();
    let info = [b"WebPush: info\0".as_slice(), &to, from].concat();
    let mut ikm = [0; 32];
    expand(auth, shared.raw_secret_bytes(), &info, &mut ikm);
    let (mut cek, mut nonce) = ([0; 16], [0; 12]);
    expand(salt, &ikm, b"Content-Encoding: aes128gcm\0", &mut cek);
    expand(salt, &ikm, b"Content-Encoding: nonce\0", &mut nonce);
    let mut plain = aes_gcm::Aes128Gcm::new(&cek.into())
        .decrypt(&nonce.into(), sealed)
        .unwrap();
    assert_eq!(
        plain.pop(),
        Some(2),
        "one record, ending in the last-record delimiter"
    );
    plain
}

impl Setup {
    /// Subscribes a browser at `endpoint` through the API, and returns its private key and auth.
    fn subscribe(&self, address: &str, endpoint: &str) -> (p256::SecretKey, Vec<u8>) {
        self.subscribe_to(address, endpoint, None)
    }

    /// As `subscribe`, with the kinds the browser chose.
    fn subscribe_to(
        &self,
        address: &str,
        endpoint: &str,
        kinds: Option<Value>,
    ) -> (p256::SecretKey, Vec<u8>) {
        use base64ct::{Base64UrlUnpadded, Encoding};
        let (mut browser, key) = subscription(endpoint);
        if let Some(kinds) = kinds {
            browser["kinds"] = kinds;
        }
        let (status, body) = post(address, "/api/push/subscribe", "", &browser.to_string());
        assert_eq!(status, 200, "{body}");
        let auth = Base64UrlUnpadded::decode_vec(browser["keys"]["auth"].as_str().unwrap());
        (key, auth.unwrap())
    }

    /// The Web Push requests the fake `curl` received, oldest first.
    fn pushes(&self) -> Vec<Value> {
        fs::read_to_string(self.dir.join("fake/push.jsonl"))
            .unwrap_or_default()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    /// Waits until the fake `curl` received `count` pushes, and returns them.
    fn until_pushes(&self, count: usize) -> Vec<Value> {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            let pushes = self.pushes();
            if pushes.len() >= count {
                return pushes;
            }
            assert!(
                Instant::now() < deadline,
                "{} pushes: {pushes:?}\n{}",
                pushes.len(),
                fs::read_to_string(self.dir.join("server.log")).unwrap_or_default()
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// Adds an open ask to task 1, with a brief and a command that must never reach a phone.
    fn ask_more(&self, db: &rusqlite::Connection, title: &str) -> i64 {
        db.execute(
            "INSERT INTO asks (task, step, kind, question, options, title, text, command)
             VALUES (1, 'implement', 'agent', 'Merge it?', '[\"yes\",\"no\"]', ?1,
                     'the brief: private plan', '{\"argv\":[\"rm\",\"-rf\",\"/tmp/x\"]}')",
            [title],
        )
        .unwrap();
        db.last_insert_rowid()
    }
}

fn base64(text: &Value) -> Vec<u8> {
    use base64ct::{Base64, Encoding};
    Base64::decode_vec(text.as_str().unwrap()).unwrap()
}

/// A notification's payload without its `id`, once the id is the time the notification was queued
/// and its queue row, which names nothing a lock screen shows.
fn without_id(mut payload: Value) -> Value {
    let id = payload
        .as_object_mut()
        .and_then(|fields| fields.remove("id"))
        .expect("each notification carries an id");
    let (queued, row) = id.as_str().unwrap().split_once('/').unwrap();
    assert!(queued.parse::<jiff::Timestamp>().is_ok(), "{id}");
    assert!(row.parse::<u64>().is_ok(), "{id}");
    payload
}

fn linear_signature(secret: &str, body: &str) -> String {
    sign(secret, body.as_bytes()).replace("sha256=", "")
}

const SENTRY_HOOKS: &str = "name = \"demo\"\n\n[serve]\nlisten = \"127.0.0.1:0\"\ntoken_env = \"TEST_TOKEN\"\n\n[webhooks.sentry]\nsecret_env = \"TEST_SECRET\"\n";

/// POSTs `body` to `/hooks/sentry` as Sentry would: `resource` in `Sentry-Hook-Resource`, and
/// `signature`, the bare hex HMAC-SHA256 of the body, when given.
fn deliver_sentry(
    address: &str,
    resource: &str,
    request_id: &str,
    signature: Option<&str>,
    body: &str,
) -> (u16, String) {
    let signature = signature.map_or(String::new(), |signature| {
        format!("Sentry-Hook-Signature: {signature}\r\n")
    });
    raw(
        address,
        &format!(
            "POST /hooks/sentry HTTP/1.1\r\nHost: {address}\r\nContent-Type: application/json\r\n\
             Request-ID: {request_id}\r\nSentry-Hook-Resource: {resource}\r\n\
             Sentry-Hook-Timestamp: 1794916800\r\n{signature}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        ),
    )
}

impl Setup {
    /// A factory with `[serve]`, the Sentry webhook and a `sentry` trigger on project `python`.
    fn sentry_hooks(name: &str) -> Self {
        let setup = Setup::new(name, SENTRY_HOOKS);
        fs::create_dir_all(setup.dir.join("factory/triggers")).unwrap();
        fs::write(
            setup.dir.join("factory/triggers/sentry-errors.toml"),
            "source = \"sentry\"\non = \"issue.created\"\nfilter = { project = \"python\", level = \"error\" }\nrepo = \"owner/repo\"\nworkflow = \"implement\"\nkey = \"issue.id\"\n",
        )
        .unwrap();
        setup
    }

    fn send_sentry(&self, address: &str, resource: &str, body: &Value) -> (u16, String) {
        let body = body.to_string();
        let signature = linear_signature(&self.secret, &body);
        deliver_sentry(address, resource, "req-1", Some(&signature), &body)
    }
}

impl Setup {
    /// The Sentry factory with a `pre` script on its trigger that waits for the file `go` in the
    /// factory folder, counts its runs in `runs`, then prints a key in GitHub's shape.
    fn sentry_pre(name: &str) -> Self {
        use std::os::unix::fs::PermissionsExt;
        let setup = Setup::sentry_hooks(name);
        let trigger = setup.dir.join("factory/triggers/sentry-errors.toml");
        let mut text = fs::read_to_string(&trigger).unwrap();
        text.push_str("\n[pre]\nargv = [\"scripts/pre\"]\ntimeout = \"60s\"\n");
        fs::write(&trigger, text).unwrap();
        let script = setup.dir.join("factory/scripts/pre");
        fs::create_dir_all(script.parent().unwrap()).unwrap();
        fs::write(
            &script,
            "#!/bin/sh\ncat >/dev/null\necho run >> \"$PRIORY_FACTORY/runs\"\nwhile [ ! -e \"$PRIORY_FACTORY/go\" ]; do sleep 0.05; done\necho '{\"key\": \"github:owner/name#42\"}'\n",
        )
        .unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
        setup
    }

    /// Waits until the log holds `count` task requests, and returns them.
    fn until_requests(&self, count: usize) -> Vec<herdr_bus::Message> {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let requests: Vec<_> = self
                .published()
                .into_iter()
                .filter(|message| message.kind == "factory.task.requested")
                .collect();
            if requests.len() >= count {
                return requests;
            }
            // What the server said so far, so a failure names its cause.
            let said = fs::read_to_string(self.dir.join("server.log")).unwrap_or_default();
            if Instant::now() >= deadline {
                let (pending, threads) = (self.pending(), self.threads());
                panic!("{requests:?}\npending: {pending}\nserver: {said}\nthreads:\n{threads}");
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// What the running server waits on, to name a silent stall.
    fn threads(&self) -> String {
        stall::dump(self.server.as_ref().map_or(0, Child::id))
    }

    fn pending(&self) -> i64 {
        rusqlite::Connection::open(self.dir.join("priory.db"))
            .unwrap()
            .query_row("SELECT count(*) FROM pending_requests", [], |row| {
                row.get(0)
            })
            .unwrap()
    }
}

mod abbot_about;
mod abbot_changes;
mod abbots;
mod access;
mod answers;
mod asks;
mod cloudwatch;
mod counts;
mod description;
mod desk;
mod desktop;
mod diff_repairs;
mod diff_sources;
mod diffs;
mod endpoints;
mod figma;
mod github;
mod guides;
mod honeycomb;
mod http;
mod intercom;
mod linear;
mod links;
mod pull_guides;
mod pull_reviews;
mod pulls;
mod push;
mod queue;
mod reports;
mod requests;
mod reviews;
mod revisions;
mod runbook_pulls;
mod runbooks;
mod schedules;
mod search;
mod sentry;
mod stall;
mod startup;
mod tasks;
mod undo;
mod unrouted;
mod usage;
mod views;
mod web;
mod writes;
