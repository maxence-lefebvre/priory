use super::*;

/// A `risk` step's result with the verdict `verdict` on every dimension but `blast_radius`, which is low.
pub(crate) fn verdict(verdict: &str) -> serde_json::Value {
    json!({ "name": "result", "arguments": {
        "outcome": verdict,
        "summary": format!("Merge risk {verdict}"),
        "risk": {
            "ask": format!("{verdict}: does what the issue asks"),
            "blast_radius": "low: one widget",
            "verification": format!("{verdict}: a test draws the box"),
            "rollback": "low: one revert",
            "detection": "low: the widget test fails",
        },
    } })
}

pub(crate) const PROVED: &str = r#"
start = "implement"

[[steps]]
id = "implement"
decides = "model"
agent = "implementer"
prompt = "Implement the issue."
effect = "reversible"
next = { passed = "done", failed = "stop" }
proof = { passed = "gate-passed" }
"#;

impl Setup {
    /// Task 1 at a step whose `passed` needs a passing gate, its agent held before it sends
    /// `outcome`.
    pub(crate) fn proving(name: &str, gate: &str, outcome: &str) -> Self {
        let mut setup = Setup::with_workflow(name, PROVED);
        let factory = format!("name = \"demo\"\ngate = {gate:?}\n");
        fs::write(setup.dir.join("factory/factory.toml"), factory).unwrap();
        setup.calls(&[result(outcome)]);
        setup.hold("hold-call");
        setup.publish(&requested(42));
        setup.start();
        setup.written("fake/submitted");
        setup
    }

    /// Runs `priory gate` as the agent of task 1 would, from its pane.
    pub(crate) fn gate(&self) -> Exit {
        let session = &self.rows("runs")[0][4];
        self.command(env!("CARGO_BIN_EXE_priory"))
            .env("PRIORY_SESSION", session)
            .arg("gate")
            .output()
            .unwrap()
    }

    /// Lets the held agent send its result and returns the reply.
    pub(crate) fn proved(&self) -> (String, bool) {
        self.release("hold-call");
        self.written("fake/tools.log");
        reply(&self.replies()[0])
    }

    pub(crate) fn head(&self) -> String {
        let worktree = self.dir.join("home/worktrees/owner/repo/1");
        let head = git(&worktree).args(["rev-parse", "HEAD"]).output().unwrap();
        String::from_utf8(head.stdout).unwrap().trim().to_owned()
    }
}

pub(crate) const FIX: &str = r#"
start = "triage"

[[steps]]
id = "triage"
decides = "human"
effect = "none"
options = ["approved", "rejected"]
next = { approved = "done", rejected = "stop" }
"#;

/// The `support-day` schedule, whose fix tasks wait on a person, so the fake `claude` only
/// serves the scan's own calls.
pub(crate) fn scan(name: &str) -> Setup {
    let setup = support_day(name);
    let files = [
        (
            "factory/factory.toml",
            "name = \"demo\"\n\n[request]\nworkflow = \"fix\"\nband = \"today\"\n",
        ),
        ("factory/workflows/fix.toml", FIX),
    ];
    for (path, content) in files {
        fs::write(setup.dir.join(path), content).unwrap();
    }
    setup
}

pub(crate) fn finding(key: &str) -> serde_json::Value {
    json!({ "name": "finding", "arguments": {
        "key": key,
        "title": "The disk is full",
        "details": "df shows 100% on /var",
    } })
}

/// The scan's task row, whose prompts the typed log keeps: those that start with the schedule's own.
pub(crate) fn wakes(setup: &Setup) -> Vec<String> {
    setup
        .typed()
        .into_iter()
        .filter(|typed| typed.starts_with("Sweep the support queue."))
        .collect()
}

/// A review of pull request 7 that asks for changes.
pub(crate) fn changes_requested() -> Message {
    on_pull(
        "github.pull_request_review.submitted",
        json!({
            "state": "changes_requested", "actor": "ana", "body": "Two things.", "github_id": 301,
            "url": "https://github.com/owner/repo/pull/7#pullrequestreview-301"
        }),
    )
}

/// Answers task 1's first ask and waits for the answer to reach the run.
pub(crate) fn answer_the_ask(setup: &Setup) {
    let answered = setup.priory(&["answer", "1", "sqlite", "--revision", "1"]);
    assert!(answered.status.success(), "{answered:?}");
    setup.until("outbox", |rows| {
        rows.iter()
            .any(|row| row[4].starts_with("Answer to ask 1") && row[3] == "confirmed")
    });
}

pub(crate) const APPROVE: &str = r#"
start = "approve"

[[steps]]
id = "approve"
decides = "human"
effect = "none"
options = ["approved", "rejected"]
next = { approved = "done", rejected = "stop" }
"#;

pub(crate) const T0: &str = "2026-11-21T10:00:00Z";
pub(crate) const AN_HOUR_LATER: &str = "2026-11-21T11:00:00Z";

/// Runner `host` of a factory that has runners `a` and `b`, on the log of `bus` when given.
pub(crate) fn runner(test: &str, host: &str, bus: Option<&Setup>) -> Setup {
    let mut setup = Setup::new(&format!("{test}-{host}"));
    for (path, content) in [
        ("factory/runners/a.toml", "platform = { os = \"linux\" }\n"),
        ("factory/runners/b.toml", "platform = { os = \"linux\" }\n"),
        ("factory/workflows/approve.toml", APPROVE),
        ("proc/sys/kernel/hostname", &format!("{host}\n")),
    ] {
        let file = setup.dir.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, content).unwrap();
    }
    if let Some(other) = bus {
        setup.bus = other.bus.clone();
    }
    setup
}

/// Waits until the log holds a message of `kind` whose data has every field of `fields`.
pub(crate) fn logged(setup: &Setup, kind: &str, fields: serde_json::Value) {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let messages = setup
            .bus()
            .messages(&herdr_bus::MessageQuery {
                output: Some(OUTPUT.into()),
                limit: 1000,
                ..herdr_bus::MessageQuery::default()
            })
            .unwrap();
        let found = messages.iter().any(|stored| {
            stored.message.kind == kind
                && fields
                    .as_object()
                    .unwrap()
                    .iter()
                    .all(|(field, value)| &stored.message.data[field] == value)
        });
        if found {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "no {kind} {fields} in the log\ndaemon: {}",
            fs::read_to_string(setup.dir.join("daemon.log")).unwrap_or_default()
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// A Linear request for `issue` keyed by its identifier.
pub(crate) fn linear_requested(issue: &str, source: &str) -> Message {
    let key = format!("linear:{issue}");
    let mut request = requested(1);
    request.data["key"] = json!(key);
    request.data["source"] = json!(source);
    request.subject(key)
}

/// `from` moved to another Linear team, where it is `to`.
pub(crate) fn team_moved(from: &str, to: &str) -> Message {
    let mut moved = Message::new(
        "linear.issue.updated",
        json!({ "issue": to, "linear_id": "history-1", "team": "OPS", "state": "Todo",
                "changed": ["identifier"], "previous_issue": from }),
    )
    .subject(to);
    moved.data["description"] = json!(null);
    moved
}

pub(crate) fn mcp(tool: &str) -> serde_json::Value {
    json!({ "name": tool, "arguments": {} })
}

pub(crate) const PLAN_BATCH: &str = r#"
start = "plan"

[[steps]]
id = "plan"
decides = "model"
agent = "implementer"
effect = "read"
prompt = "Plan these issues into a batch."
next = { planned = "go" }

[[steps]]
id = "go"
decides = "human"
effect = "none"
options = ["go", "drop"]
approves = ["start"]
next = { go = "start", drop = "stop" }

[[steps]]
id = "start"
decides = "code"
action = "start-batch"
effect = "irreversible"
next = { started = "done", failed = "go" }
"#;

/// A factory whose `[batch]` plans with `plan-batch` and starts entries on `implement`.
pub(crate) fn batched(name: &str) -> Setup {
    let setup = Setup::new(name);
    let factory = setup.dir.join("factory");
    fs::write(
        factory.join("factory.toml"),
        "name = \"demo\"\n\n[batch]\nworkflow = \"plan-batch\"\nentries = \"implement\"\n",
    )
    .unwrap();
    fs::write(factory.join("workflows/plan-batch.toml"), PLAN_BATCH).unwrap();
    setup
}

/// Runs `priory batch add` on `issues` in `owner/repo`.
pub(crate) fn batch_add(setup: &Setup, issues: &[&str]) {
    let factory = setup.dir.join("factory");
    let factory = factory.to_str().unwrap();
    let args = [&["add", factory][..], issues, &["--repo", "owner/repo"]].concat();
    person(setup, "batch", &args);
}

/// The planner's result with `batch` as its plan.
pub(crate) fn planned(batch: serde_json::Value) -> serde_json::Value {
    json!({ "name": "result", "arguments": { "outcome": "planned", "summary": "Invoice exports", "batch": batch } })
}

/// An entry of a plan, waiting on `after` to merge.
pub(crate) fn entry(id: &str, issue: &str, after: &[&str]) -> serde_json::Value {
    let after: Vec<_> = after
        .iter()
        .map(|other| json!({ "entry": other, "moment": "merged" }))
        .collect();
    json!({ "id": id, "issue": issue, "title": format!("Do {issue}"), "brief": format!("Fix {issue}."), "after": after })
}

pub(crate) fn three_entries() -> Vec<serde_json::Value> {
    vec![
        entry("e1", "ENG-40", &[]),
        entry("e2", "ENG-41", &["e1"]),
        entry("e3", "ENG-43", &["e1"]),
    ]
}

/// A batch planned over `ENG-40`, `ENG-41` and `ENG-43`, with no room to start an entry, at its go
/// ask, whose id it returns.
pub(crate) fn at_the_go(name: &str, batch: serde_json::Value) -> (Setup, String) {
    let mut setup = batched(name);
    setup.calls(&[planned(batch)]);
    batch_add(&setup, &["ENG-40", "ENG-41", "ENG-43"]);
    setup.start();
    let asks = setup.until("asks", |rows| rows.len() == 1);
    setup.memory(0);
    (setup, asks[0][0].clone())
}

pub(crate) fn batch_json(setup: &Setup, args: &[&str]) -> serde_json::Value {
    let output = setup.priory(&[&["batch", "show"], args, &["--json"]].concat());
    assert!(output.status.success(), "{output:?}");
    serde_json::from_slice(&output.stdout).unwrap()
}

/// As `batched`, with `workflow` as the entries' workflow.
pub(crate) fn batched_with(name: &str, workflow: &str) -> Setup {
    let setup = batched(name);
    fs::write(setup.dir.join("factory/workflows/implement.toml"), workflow).unwrap();
    setup
}

/// Plans `ENG-40` and `ENG-41`, `ENG-41` after `ENG-40` merges, answers the go, then queues
/// `calls` for the entries' runs. Returns once both entries exist.
pub(crate) fn went(setup: &mut Setup, calls: &[serde_json::Value]) {
    let entries = [entry("e1", "ENG-40", &[]), entry("e2", "ENG-41", &["e1"])];
    setup.calls(&[planned(json!({ "title": "t", "entries": entries }))]);
    batch_add(setup, &["ENG-40", "ENG-41"]);
    setup.start();
    let asks = setup.until("asks", |rows| rows.len() == 1);
    setup.calls(calls);
    person(setup, "answer", &[&asks[0][0], "go", "--revision", "1"]);
    setup.until("tasks", |rows| rows.len() == 3);
}

/// An event of pull request 7 from task 2's branch.
pub(crate) fn on_pull_2(kind: &str, extra: serde_json::Value) -> Message {
    let mut message = on_pull(kind, extra);
    message.data["head_branch"] = json!("priory/2");
    message
}

pub(crate) fn entry_state(setup: &Setup, id: &str) -> String {
    held_as(setup, id)[0].clone()
}

pub(crate) fn desk_json(setup: &Setup) -> serde_json::Value {
    let output = setup.priory(&["desk", "--json"]);
    assert!(output.status.success(), "{output:?}");
    serde_json::from_slice(&output.stdout).unwrap()
}

pub(crate) const SERVE_TOKEN: &str = "s3cret-token";

/// `priory serve` on `setup`'s factory, beside its daemon, and the address it listens on.
// The caller kills and waits on the server it gets back.
#[allow(clippy::zombie_processes)]
pub(crate) fn served(setup: &Setup) -> (Child, String) {
    let factory = setup.dir.join("factory/factory.toml");
    let settings = fs::read_to_string(&factory).unwrap();
    fs::write(
        &factory,
        format!("{settings}\n[serve]\nlisten = \"127.0.0.1:0\"\ntoken_env = \"TEST_TOKEN\"\n"),
    )
    .unwrap();
    let mut child = setup
        .command(env!("CARGO_BIN_EXE_priory"))
        .args(["serve", setup.dir.join("factory").to_str().unwrap()])
        .env("TEST_TOKEN", SERVE_TOKEN)
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut stderr = std::io::BufReader::new(child.stderr.take().unwrap());
    loop {
        let mut line = String::new();
        assert!(
            std::io::BufRead::read_line(&mut stderr, &mut line).unwrap() > 0,
            "priory serve exited"
        );
        if let Some(address) = line.trim().strip_prefix("priory: serving on http://") {
            std::thread::spawn(move || std::io::copy(&mut stderr, &mut std::io::sink()));
            return (child, address.to_owned());
        }
    }
}

/// Sends `request` to `address` with the token unless `token` is false, and returns the status and
/// body.
pub(crate) fn http(
    address: &str,
    method: &str,
    path: &str,
    extra: &str,
    body: &str,
) -> (u16, String) {
    use std::io::{Read, Write};
    let mut stream = std::net::TcpStream::connect(address).unwrap();
    let auth = if extra.contains("Authorization") {
        String::new()
    } else {
        format!("Authorization: Bearer {SERVE_TOKEN}\r\n")
    };
    write!(
        stream,
        "{method} {path} HTTP/1.1\r\nHost: {address}\r\n{auth}{extra}Content-Type: application/json\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    let status = response[9..12].parse().unwrap();
    let body = response.split_once("\r\n\r\n").map_or("", |(_, body)| body);
    (status, body.to_owned())
}

pub(crate) const SKILL: &str = "---\nname: release-notes\ndescription: Writes release notes from merged pull requests.\n---\nList each change in one line.\n";

impl Setup {
    /// Gives the factory `instructions.md` and a skill, `release-notes`, with a template beside it.
    pub(crate) fn kit(&self, instructions: &str) {
        let factory = self.dir.join("factory");
        fs::write(factory.join("instructions.md"), instructions).unwrap();
        let skill = factory.join("skills/release-notes");
        fs::create_dir_all(skill.join("templates")).unwrap();
        fs::write(skill.join("SKILL.md"), SKILL).unwrap();
        fs::write(skill.join("templates/notes.md"), b"## Changes\n\xff\n").unwrap();
    }

    /// The fake `claude`'s arguments once it started the session in row `run` of `priory runs`.
    pub(crate) fn claude_args(&self, run: usize) -> Vec<String> {
        let runs = self.until("runs", |rows| rows.len() > run);
        let session = format!("\n{}\n", runs[run][4]);
        let file = self.dir.join("fake/args.log");
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let args = fs::read_to_string(&file).unwrap_or_default();
            if format!("\n{args}").contains(&session) {
                return args.lines().map(str::to_owned).collect();
            }
            assert!(
                Instant::now() < deadline,
                "no launch of {session} in {args}"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

/// The value after `flag` in `args`.
pub(crate) fn arg(args: &[String], flag: &str) -> Option<String> {
    args.windows(2)
        .find(|pair| pair[0] == flag)
        .map(|pair| pair[1].clone())
}

/// Every file under `dir`, by its path inside it, as bytes.
pub(crate) fn tree(dir: &Path) -> Vec<(String, Vec<u8>)> {
    let mut files = Vec::new();
    let mut folders = vec![dir.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(&folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else {
                let inside = path.strip_prefix(dir).unwrap().display().to_string();
                files.push((inside, fs::read(&path).unwrap()));
            }
        }
    }
    files.sort();
    files
}

/// Writes `text` over `file` as an agent with a shell can: it makes the file and its folder
/// writable first.
pub(crate) fn tamper(file: &Path, text: &str) {
    use std::os::unix::fs::PermissionsExt;
    let folder = file.parent().unwrap();
    fs::set_permissions(folder, fs::Permissions::from_mode(0o755)).unwrap();
    if file.exists() {
        fs::set_permissions(file, fs::Permissions::from_mode(0o644)).unwrap();
    }
    fs::write(file, text).unwrap();
}

/// Asserts that no file or folder under `dir`, `dir` included, has a write bit.
pub(crate) fn assert_read_only(dir: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let mut paths = vec![dir.to_path_buf()];
    while let Some(path) = paths.pop() {
        let mode = fs::symlink_metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o222, 0, "{} has mode {mode:o}", path.display());
        if path.is_dir() {
            paths.extend(
                fs::read_dir(&path)
                    .unwrap()
                    .map(|entry| entry.unwrap().path()),
            );
        }
    }
}

/// Gives `setup`'s daemon a `[serve]` on loopback, so it serves the web API once it starts.
pub(crate) fn with_serve(setup: &Setup) {
    let file = setup.dir.join("factory/factory.toml");
    let mut toml = fs::read_to_string(&file).unwrap();
    toml.push_str("\n[serve]\nlisten = \"127.0.0.1:0\"\ntoken_env = \"PRIORY_TEST_TOKEN\"\n");
    fs::write(file, toml).unwrap();
}

/// Starts `setup`'s daemon at `now` with its token and returns the address its server listens on.
pub(crate) fn start_serving(setup: &mut Setup, now: &str) -> String {
    let exe = Path::new(env!("CARGO_BIN_EXE_priory"));
    setup.start_with(
        exe,
        &[("PRIORY_NOW", now), ("PRIORY_TEST_TOKEN", SERVE_TOKEN)],
    );
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let log = fs::read_to_string(setup.dir.join("daemon.log")).unwrap_or_default();
        if let Some(address) = log
            .lines()
            .find_map(|line| line.trim().strip_prefix("priory: serving on http://"))
        {
            return address.to_owned();
        }
        assert!(Instant::now() < deadline, "the daemon never served: {log}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Sends one request with the token and returns its status and JSON body.
pub(crate) fn runner_http(
    address: &str,
    method: &str,
    path: &str,
    body: &str,
) -> (u16, serde_json::Value) {
    use std::io::{Read, Write};
    let mut stream = std::net::TcpStream::connect(address).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(60)))
        .unwrap();
    let head = format!(
        "{method} {path} HTTP/1.1\r\nHost: {address}\r\nAuthorization: Bearer {SERVE_TOKEN}\r\n\
         Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(head.as_bytes()).unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    let status = response[9..12].parse().unwrap();
    let body = response.split_once("\r\n\r\n").map_or("", |(_, body)| body);
    (status, serde_json::from_str(body).unwrap_or(json!(body)))
}

/// Waits until `/api/asks?all=1` on `address` lists ask `id` and `done` holds for it.
pub(crate) fn until_ask(
    address: &str,
    id: &str,
    done: impl Fn(&serde_json::Value) -> bool,
) -> serde_json::Value {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let (status, asks) = runner_http(address, "GET", "/api/asks?all=1", "");
        assert_eq!(status, 200, "{asks}");
        let found = asks["asks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|ask| ask["id"] == id)
            .cloned();
        if let Some(ask) = found.filter(&done) {
            return ask;
        }
        assert!(Instant::now() < deadline, "no ask {id} as wanted in {asks}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// The messages of `kind` on the log, oldest first.
pub(crate) fn on_log(setup: &Setup, kind: &str) -> Vec<Message> {
    let mut messages: Vec<Message> = setup
        .bus()
        .messages(&herdr_bus::MessageQuery {
            output: Some(OUTPUT.into()),
            limit: 1000,
            ..herdr_bus::MessageQuery::default()
        })
        .unwrap()
        .into_iter()
        .filter(|stored| stored.message.kind == kind)
        .map(|stored| stored.message)
        .collect();
    messages.reverse();
    messages
}

/// Runners `a` and `b` on one log, `a` asleep on an approve ask and `b` serving: returns both, the
/// ask's id on `a` and `b`'s address.
pub(crate) fn asked_on_a(test: &str) -> (Setup, Setup, String, String) {
    let mut a = runner(test, "a", None);
    let mut b = runner(test, "b", Some(&a));
    with_serve(&b);
    let mut asked = requested(1);
    asked.data["workflow"] = json!("approve");
    a.publish(&asked);
    a.start_with(
        Path::new(env!("CARGO_BIN_EXE_priory")),
        &[("PRIORY_NOW", T0)],
    );
    let asks = a.until("asks", |rows| rows.len() == 1);
    let address = start_serving(&mut b, T0);
    (a, b, asks[0][0].clone(), address)
}

/// `priory serve` on `setup`'s factory with `serve` as its `[serve]` table and `env` set, its log in
/// `serve.log`, and the address it listens on.
#[allow(clippy::zombie_processes)]
pub(crate) fn serving(setup: &Setup, serve: &str, env: &[(&str, &str)]) -> (Child, String) {
    let factory = setup.dir.join("factory/factory.toml");
    let settings = fs::read_to_string(&factory).unwrap();
    fs::write(&factory, format!("{settings}\n{serve}\n")).unwrap();
    let mut child = setup
        .command(env!("CARGO_BIN_EXE_priory"))
        .args(["serve", setup.dir.join("factory").to_str().unwrap()])
        .envs(env.iter().copied())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut stderr = std::io::BufReader::new(child.stderr.take().unwrap());
    let mut line = String::new();
    assert!(
        std::io::BufRead::read_line(&mut stderr, &mut line).unwrap() > 0,
        "priory serve exited"
    );
    let address = line
        .trim()
        .strip_prefix("priory: serving on http://")
        .expect(&line)
        .to_owned();
    let mut log = fs::File::create(setup.dir.join("serve.log")).unwrap();
    std::thread::spawn(move || std::io::copy(&mut stderr, &mut log));
    (child, address)
}

pub(crate) const WATCH: &str = "[serve]\nlisten = \"127.0.0.1:0\"\ntoken_env = \"TEST_TOKEN\"\n";

impl Setup {
    /// A run of task 1, live in tmux session `priory-1`, whose quiet pane shows only what the test
    /// writes: no daemon types into it and a `sleep` replaced the agent.
    pub(crate) fn running(name: &str) -> Setup {
        let mut setup = Setup::new(name);
        // A `Stop` after the crash is spooled, and the next daemon would nudge the pane for it.
        setup.hold("hold-stop");
        setup.publish(&requested(42));
        setup.start();
        setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);
        setup.crash();
        setup.tmux_out(&["respawn-pane", "-k", "-t", "=priory-1:", "sleep 600"]);
        setup
    }

    pub(crate) fn tmux_out(&self, args: &[&str]) -> String {
        let output = self.tmux(args);
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    }

    /// Clears the screen of `pane` and shows `text` on it, as a program in it would.
    pub(crate) fn shows(&self, pane: &str, text: &str) {
        let tty = self.tmux_out(&["display-message", "-p", "-t", pane, "#{pane_tty}"]);
        fs::write(tty.trim(), format!("\x1b[2J\x1b[H{text}")).unwrap();
    }
}

/// The screen of run 1 once `ready` holds for it, through `/api/runs/1/screen`.
pub(crate) fn screen_once(
    address: &str,
    ready: impl Fn(&serde_json::Value) -> bool,
) -> serde_json::Value {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let (status, body) = http(address, "GET", "/api/runs/1/screen", "", "");
        let screen = serde_json::from_str(&body).unwrap_or(serde_json::Value::Null);
        if status == 200 && ready(&screen) {
            return screen;
        }
        assert!(Instant::now() < deadline, "{status}: {body}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

pub(crate) const TYPE: &str =
    "[serve]\nlisten = \"127.0.0.1:0\"\ntoken_env = \"TEST_TOKEN\"\nterminal = \"type\"\n";

impl Setup {
    /// A run of task 1 whose pane runs `cat`, so its screen echoes what reaches it, under a daemon
    /// and a `priory serve` with `[serve] terminal = "type"`, and the server's address.
    pub(crate) fn typing(name: &str) -> (Setup, Child, String) {
        let mut setup = Setup::running(name);
        setup.tmux_out(&["respawn-pane", "-k", "-t", "=priory-1:", "cat"]);
        // A busy run with nothing left to type, so only what a test sends reaches `cat`.
        rusqlite::Connection::open(setup.dir.join("priory.db"))
            .unwrap()
            .execute_batch("UPDATE runs SET idle = 0; UPDATE outbox SET state = 'confirmed';")
            .unwrap();
        let served = serving(&setup, TYPE, &[("TEST_TOKEN", SERVE_TOKEN)]);
        setup.start_with(
            Path::new(env!("CARGO_BIN_EXE_priory")),
            &[("TEST_TOKEN", SERVE_TOKEN)],
        );
        answering(&served.1);
        (setup, served.0, served.1)
    }
}

/// Waits until the daemon behind `address` answers a write. It listens before it recovers what a
/// crash left, and serve gives up on a reply after 10 s, so a write to a slow start gets 504.
pub(crate) fn answering(address: &str) {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        // No grant has this secret, so the daemon refuses it and changes nothing.
        let (status, reply) = keys(address, "not-a-secret", "probe", json!({ "text": "x" }));
        if ![503, 504].contains(&status) {
            assert_eq!(status, 403, "{reply}");
            return;
        }
        assert!(
            Instant::now() < deadline,
            "the daemon never answered: {reply}"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// `POST` of `body` to `path`, its status and its body as JSON.
pub(crate) fn post(address: &str, path: &str, body: serde_json::Value) -> (u16, serde_json::Value) {
    let (status, reply) = http(address, "POST", path, "", &body.to_string());
    (status, serde_json::from_str(&reply).unwrap_or(json!(reply)))
}

/// Sends `input` under `secret` as request `request` to run 1.
pub(crate) fn keys(
    address: &str,
    secret: &str,
    request: &str,
    input: serde_json::Value,
) -> (u16, serde_json::Value) {
    let mut body = json!({ "secret": secret, "request": request });
    body.as_object_mut()
        .unwrap()
        .extend(input.as_object().unwrap().clone());
    post(address, "/api/runs/1/keys", body)
}

/// Waits until `/api/tasks` on `address` lists a task of `key` from runner `runner` and `done`
/// holds for it.
pub(crate) fn until_task(
    address: &str,
    key: &str,
    runner: &str,
    done: impl Fn(Option<&serde_json::Value>) -> bool,
) -> Option<serde_json::Value> {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let (status, tasks) = runner_http(address, "GET", "/api/tasks", "");
        assert_eq!(status, 200, "{tasks}");
        let found = tasks["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|task| task["key"] == key && task["runner"] == runner)
            .cloned();
        if done(found.as_ref()) {
            return found;
        }
        assert!(
            Instant::now() < deadline,
            "no task {key} as wanted in {tasks}"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// The key of the task `asked_on_a` gives runner `a`.
pub(crate) const ASKED_KEY: &str = "github:owner/repo#1";

/// `/api/tasks/<runner>:<key>/<act>`, with the key percent-encoded.
pub(crate) fn remote_act(runner: &str, key: &str, act: &str) -> String {
    let key = key
        .replace('%', "%25")
        .replace(':', "%3A")
        .replace('/', "%2F")
        .replace('#', "%23");
    format!("/api/tasks/{runner}:{key}/{act}")
}

impl Setup {
    /// Starts `priory daemon --view-only` at `now` with the serve token, and returns the address
    /// its server listens on.
    pub(crate) fn start_viewing(&mut self, now: &str) -> String {
        let factory = self.dir.join("factory");
        let log = fs::File::create(self.dir.join("daemon.log")).unwrap();
        self.daemon = Some(
            self.command(env!("CARGO_BIN_EXE_priory"))
                .args(["daemon", "--view-only", factory.to_str().unwrap()])
                .env("PRIORY_NOW", now)
                .env("PRIORY_TEST_TOKEN", SERVE_TOKEN)
                .stderr(log)
                .spawn()
                .unwrap(),
        );
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            let log = fs::read_to_string(self.dir.join("daemon.log")).unwrap_or_default();
            if let Some(address) = log
                .lines()
                .find_map(|line| line.trim().strip_prefix("priory: serving on http://"))
            {
                return address.to_owned();
            }
            assert!(Instant::now() < deadline, "the view never served: {log}");
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

/// Runner `a` asleep on an approve ask, and `laptop`, a machine of the same factory with no runner
/// file, serving with `--view-only` on `a`'s log: returns both, the ask's id on `a` and the view's
/// address.
pub(crate) fn asked_on_a_viewed(test: &str) -> (Setup, Setup, String, String) {
    let mut a = runner(test, "a", None);
    let mut laptop = runner(test, "laptop", Some(&a));
    with_serve(&laptop);
    let mut asked = requested(1);
    asked.data["workflow"] = json!("approve");
    a.publish(&asked);
    a.start_with(
        Path::new(env!("CARGO_BIN_EXE_priory")),
        &[("PRIORY_NOW", T0)],
    );
    let asks = a.until("asks", |rows| rows.len() == 1);
    let address = laptop.start_viewing(T0);
    (a, laptop, asks[0][0].clone(), address)
}
