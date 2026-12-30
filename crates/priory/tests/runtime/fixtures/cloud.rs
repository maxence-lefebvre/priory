use super::*;

pub(crate) const CLOUD_AGENT: &str = "+++\ndescription = \"Implements one task in a cloud session.\"\nharness = \"claude-cloud\"\n+++\nYou implement one issue.\n";

pub(crate) const CLOUD: &str = r#"
start = "implement"

[[steps]]
id = "implement"
decides = "model"
agent = "implementer"
prompt = "Implement the issue."
effect = "reversible"
next = { pushed = "approve-pr", failed = "stop" }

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

/// A setup whose implementer runs in a cloud session, on `workflow`.
pub(crate) fn cloud(name: &str, workflow: &str) -> Setup {
    let setup = Setup::with_workflow(name, workflow);
    fs::write(
        setup.dir.join("factory/agents/implementer/agent.md"),
        CLOUD_AGENT,
    )
    .unwrap();
    setup.settings(CLOUD_ON);
    setup
}

/// How long the ask after a cloud push may take: the daemon polls the branch every 60 s and takes a
/// push 15 s after it first saw it, so one missed poll costs 75 s on top of a loaded start.
const TAKEN: u64 = 150;

impl Setup {
    /// Waits until `done` holds for the rows of `priory asks`, which a taken cloud push adds to.
    #[track_caller]
    pub(crate) fn until_taken(&self, done: impl Fn(&[Vec<String>]) -> bool) -> Vec<Vec<String>> {
        self.within(TAKEN, "asks", done)
    }

    /// The prompts the fake `claude --cloud` got, in order.
    pub(crate) fn cloud_prompts(&self) -> Vec<String> {
        self.faked("cloud.log")
            .split_terminator("---\n")
            .map(str::to_owned)
            .collect()
    }
}

/// A `cloud` setup whose local `plan` step, before the cloud implement step, results with a brief
/// of two lines.
pub(crate) fn cloud_after_a_brief(name: &str) -> Setup {
    let workflow = CLOUD.replace(
        "start = \"implement\"\n",
        "start = \"plan\"\n\n[[steps]]\nid = \"plan\"\ndecides = \"model\"\nagent = \"planner\"\nprompt = \"Plan the change.\"\neffect = \"reversible\"\nnext = { planned = \"implement\", failed = \"stop\" }\n",
    );
    let setup = cloud(name, &workflow);
    fs::create_dir_all(setup.dir.join("factory/agents/planner")).unwrap();
    fs::write(setup.dir.join("factory/agents/planner/agent.md"), AGENT).unwrap();
    setup.calls(&[json!({ "name": "result", "arguments": {
        "outcome": "planned", "summary": "Plan: add a flag",
        "brief": BRIEF
    } })]);
    setup
}

/// The brief `cloud_after_a_brief` stores.
pub(crate) const BRIEF: &str = "Add --dry-run to sweep.\nList what it would delete.";

/// `CLOUD` whose pushed implement step leads to a cloud step `fix` of the same agent, and whose
/// failed one runs again.
pub(crate) fn cloud_then_fix() -> String {
    let again = CLOUD.replace(
        "pushed = \"approve-pr\", failed = \"stop\"",
        "pushed = \"fix\", failed = \"implement\"",
    );
    format!(
        "{again}\n[[steps]]\nid = \"fix\"\ndecides = \"model\"\nagent = \"implementer\"\nprompt = \"Fix the review.\"\neffect = \"reversible\"\nnext = {{ pushed = \"approve-pr\", failed = \"stop\" }}\n"
    )
}

impl Setup {
    /// What each `claude --cloud` saw: its folder, heads, dirty files and CCR_FORCE_BUNDLE.
    pub(crate) fn cloud_seen(&self) -> Vec<String> {
        self.faked("cloud-seen.log")
            .lines()
            .map(str::to_owned)
            .collect()
    }

    pub(crate) fn settings(&self, text: &str) {
        fs::write(
            self.dir.join("factory/factory.toml"),
            format!("name = \"demo\"\n{text}"),
        )
        .unwrap();
    }

    /// Requests a task whose source is issue 42's label event.
    pub(crate) fn request_with_issue(&self) {
        let source = labeled(42);
        let mut request = requested(42);
        request.data["source"] = json!(source.id.to_string());
        self.publish(&source);
        self.publish(&request);
    }

    /// Makes each cloud session push a commit with `message`.
    pub(crate) fn cloud_pushes(&self, message: &str) {
        fs::write(self.dir.join("fake/cloud-push"), message).unwrap();
    }

    /// Commits to the branch of the `nth` prompt's session, as it does, from `priory/1`.
    pub(crate) fn cloud_push(&self, nth: usize) {
        self.cloud_commit(nth, "Add the widget", Some("Priory-Result: pushed"));
    }

    /// Commits `message`, with the `nth` prompt's `Priory-Run` trailer and `trailer`, on top of
    /// that session's branch, or of `priory/1` while it has none, and pushes it there as the
    /// session does. Returns its SHA.
    pub(crate) fn cloud_commit(&self, nth: usize, message: &str, trailer: Option<&str>) -> String {
        let prompt = &self.cloud_prompts()[nth];
        let run = format!("Priory-Run: {}", run_token(prompt));
        let mut trailers = vec![run.as_str()];
        trailers.extend(trailer);
        self.cloud_commit_on(&pushed_branch(prompt), message, &trailers)
    }

    /// Commits `message`, with `trailers`, on top of `branch` on origin, or of `priory/1` while it
    /// has none, and pushes it to `branch`. Returns its SHA.
    pub(crate) fn cloud_commit_on(&self, branch: &str, message: &str, trailers: &[&str]) -> String {
        let bare = self.dir.join("origin/owner/repo.git");
        let mut work = self.dir.join("session-push");
        for n in 1.. {
            if !work.exists() {
                break;
            }
            work = self.dir.join(format!("session-push-{n}"));
        }
        let from = match git(&self.dir)
            .args(["ls-remote", "--exit-code"])
            .arg(&bare)
            .arg(format!("refs/heads/{branch}"))
            .output()
            .unwrap()
            .status
            .success()
        {
            true => branch.to_owned(),
            false => "priory/1".to_owned(),
        };
        let clone = [
            "clone",
            "-q",
            "-b",
            &from,
            bare.to_str().unwrap(),
            work.to_str().unwrap(),
        ];
        run_git(&self.dir, &clone);
        let content = match from == branch {
            true => format!("{message}\n"),
            false => "cloud\n".to_owned(),
        };
        fs::write(work.join("cloud.txt"), content).unwrap();
        let mut commit = vec![
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit",
            "-qm",
            message,
        ];
        for trailer in trailers {
            commit.extend(["--trailer", trailer]);
        }
        for args in [
            &["add", "cloud.txt"][..],
            &commit,
            &["push", "-q", "origin", &format!("HEAD:refs/heads/{branch}")],
        ] {
            run_git(&work, args);
        }
        run_git(&work, &["rev-parse", "HEAD"]).trim().to_owned()
    }

    /// Waits until run `1`'s cloud session started.
    pub(crate) fn cloud_started(&self) {
        self.until("runs", |rows| {
            rows.first().is_some_and(|row| row[4] == "session_01Fake1")
        });
    }

    /// Waits until the daemon's log holds `text`.
    pub(crate) fn logged(&self, text: &str) {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            let log = fs::read_to_string(self.dir.join("daemon.log")).unwrap_or_default();
            if log.contains(text) {
                return;
            }
            assert!(Instant::now() < deadline, "no {text:?} in: {log}");
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// Waits until the daemon's sweep of a task's cloud branches ended.
    pub(crate) fn until_cloud_swept(&self) {
        let deadline = Instant::now() + Duration::from_secs(60);
        let db = rusqlite::Connection::open(self.dir.join("priory.db")).unwrap();
        let swept = || -> i64 {
            db.query_row("SELECT count(*) FROM cloud_sweeps", [], |row| row.get(0))
                .unwrap()
        };
        while swept() == 0 {
            assert!(Instant::now() < deadline, "the sweep never ran");
            std::thread::sleep(Duration::from_millis(300));
        }
    }

    /// Adds a workflow whose one local step runs the reviewer, and a request for it.
    pub(crate) fn local_task(&self, issue: u64) {
        fs::write(
            self.dir.join("factory/workflows/local.toml"),
            "start = \"look\"\n\n[[steps]]\nid = \"look\"\ndecides = \"model\"\nagent = \"reviewer\"\nprompt = \"Look.\"\neffect = \"reversible\"\nnext = { passed = \"done\", failed = \"stop\" }\n",
        )
        .unwrap();
        let mut message = requested(issue);
        message.data["workflow"] = json!("local");
        self.publish(&message);
    }
}

/// The token of the run whose rules `prompt` ends with.
pub(crate) fn run_token(prompt: &str) -> String {
    prompt
        .rsplit("`Priory-Run: ")
        .next()
        .and_then(|rest| rest.split('`').next())
        .unwrap()
        .to_owned()
}

/// The branch the fake session of `prompt` pushes to: one of its own, which the prompt never names.
pub(crate) fn pushed_branch(prompt: &str) -> String {
    format!("claude/session-{}", run_token(prompt))
}

/// The branch older prompts named for the run of task 1 whose rules `prompt` ends with.
pub(crate) fn legacy_branch(prompt: &str) -> String {
    format!("claude/priory-1-{}", run_token(prompt))
}

pub(crate) const COMMITS: &str = "git -c user.name=t -c user.email=t@t commit -qm";

impl Setup {
    /// What Priory's clone sets `remote.origin.prune` to.
    pub(crate) fn prune(&self) -> String {
        let output = git(&self.dir.join("home/repos/owner/repo"))
            .args(["config", "--local", "--get", "remote.origin.prune"])
            .output()
            .unwrap();
        String::from_utf8(output.stdout).unwrap()
    }
}

/// The `factory.toml` lines that let a task's repository start cloud sessions.
pub(crate) const CLOUD_ON: &str = "[repos.\"owner/repo\"]\ncloud = true\n";

/// A runner file whose filter keeps tasks labelled `project=oss` off it on weekdays, 08:00 to 18:00 UTC.
pub(crate) const OSS_OFF_BY_DAY: &str = r#"platform = { os = "linux" }

[[filters]]
match = "!project=oss"
when = { days = ["mon", "tue", "wed", "thu", "fri"], hours = "08:00-18:00", timezone = "UTC" }
"#;

/// A runner file whose filter keeps tasks labelled `project=oss` off it at every hour.
pub(crate) const NO_OSS: &str = r#"platform = { os = "linux" }

[[filters]]
match = "!project=oss"
"#;

/// A Tuesday inside the work hours of `OSS_OFF_BY_DAY`, and a minute after they end.
pub(crate) const WORK_HOURS: &str = "2026-11-24T10:00:00Z";
pub(crate) const EVENING: &str = "2026-11-24T18:01:00Z";

/// Runner `host` of a factory with runners `desktop` and `server` of those runner files.
pub(crate) fn placed(
    test: &str,
    host: &str,
    desktop: &str,
    server: &str,
    bus: Option<&Setup>,
) -> Setup {
    let mut setup = Setup::new(&format!("{test}-{host}"));
    for (path, content) in [
        ("factory/runners/desktop.toml", desktop),
        ("factory/runners/server.toml", server),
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

pub(crate) fn oss(issue: u64) -> Message {
    let mut message = requested(issue);
    message.data["labels"] = json!({ "project": "oss" });
    message
}

/// The runners that claimed `key` on the log, in log order.
pub(crate) fn claimants(setup: &Setup, key: &str) -> Vec<String> {
    setup
        .bus()
        .messages(&herdr_bus::MessageQuery {
            output: Some(OUTPUT.into()),
            limit: 1000,
            ..herdr_bus::MessageQuery::default()
        })
        .unwrap()
        .into_iter()
        .rev()
        .filter(|stored| stored.message.kind == "priory.task.claimed")
        .filter(|stored| stored.message.data["key"] == key)
        .map(|stored| stored.message.data["runner"].as_str().unwrap().to_owned())
        .collect()
}

/// Waits until `setup`'s inbox holds a message of `kind` about `subject` with `outcome`.
pub(crate) fn until_outcome(setup: &Setup, kind: &str, subject: &str, outcome: &str) {
    setup.until("inbox", |rows| {
        rows.iter()
            .any(|row| row[1] == kind && row[2] == subject && row[4] == outcome)
    });
}

/// Waits until an alive message of `runner` is in `setup`'s inbox.
pub(crate) fn until_alive(setup: &Setup, runner: &str) {
    until_outcome(setup, "priory.runner.alive", runner, "noted");
}

/// The key, reason and runner of each task `setup` lists.
pub(crate) fn listed_tasks(setup: &Setup) -> Vec<[serde_json::Value; 3]> {
    let tasks: serde_json::Value =
        serde_json::from_slice(&setup.priory(&["tasks", "--json"]).stdout).unwrap();
    tasks["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|task| ["key", "reason", "runner"].map(|field| task[field].clone()))
        .collect()
}

/// The lines the attach command wrote, sorted, once each of `runs` has one.
pub(crate) fn attached(setup: &Setup, runs: &[i64]) -> Vec<String> {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let text = fs::read_to_string(setup.dir.join("factory/attached")).unwrap_or_default();
        let mut lines: Vec<_> = text.lines().map(str::to_owned).collect();
        lines.sort();
        let has = |run: &i64| {
            lines
                .iter()
                .any(|line| line.starts_with(&format!("1 {run} ")))
        };
        if runs.iter().all(has) {
            return lines;
        }
        assert!(
            Instant::now() < deadline,
            "{lines:?}\ndaemon: {}",
            fs::read_to_string(setup.dir.join("daemon.log")).unwrap_or_default()
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// A comment on `owner/repo#1`, written now.
pub(crate) fn comment_on_one() -> Message {
    Message::new(
        "github.issues.comment",
        json!({ "repo": "owner/repo", "issue": 1, "actor": "ana", "body": "Still broken.",
            "url": "u", "github_id": 901 }),
    )
    .subject("owner/repo#1")
    .time(herdr_bus::Timestamp::now())
}

/// The cloud key the gateway, the cloud environment and a screening runner hold.
pub(crate) const CLOUD_KEY: &str = "5e55105e55105e55105e55105e55105e";

/// A cloud step that may also end `nothing`, which only a `result` through the gateway reaches.
pub(crate) const GATEWAY: &str =
    "[cloud]\ngateway = true\ngateway_url = \"https://diocese.example/mcp\"\n";

/// A setup whose cloud runs get a run grant at the diocese's gateway.
pub(crate) fn gateway_cloud(name: &str) -> Setup {
    let workflow = CLOUD.replace(
        "next = { pushed = \"approve-pr\", failed = \"stop\" }",
        "next = { pushed = \"approve-pr\", nothing = \"stop\", failed = \"stop\" }",
    );
    let setup = cloud(name, &workflow);
    setup.settings(&format!("{GATEWAY}{CLOUD_ON}"));
    setup
}

/// A diocese gateway on this setup's log, which the test stops when it drops it.
pub(crate) struct Gateway {
    pub(crate) child: Child,
    pub(crate) address: String,
}

impl Gateway {
    pub(crate) fn start(setup: &Setup) -> Self {
        let factory = setup.dir.join("factory");
        let child = setup
            .command(env!("CARGO_BIN_EXE_priory"))
            .env("PRIORY_CLOUD_KEY", CLOUD_KEY)
            .args([
                "gateway",
                factory.to_str().unwrap(),
                "--listen",
                "127.0.0.1:0",
            ])
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        // The guard holds the child first, so a failed start still kills and reaps it.
        let mut gateway = Gateway {
            child,
            address: String::new(),
        };
        let mut stderr = std::io::BufReader::new(gateway.child.stderr.take().unwrap());
        loop {
            let mut line = String::new();
            use std::io::BufRead;
            assert!(
                stderr.read_line(&mut line).unwrap() > 0,
                "the gateway exited"
            );
            if let Some(address) = line.trim().strip_prefix("priory: serving on http://") {
                gateway.address = address.to_owned();
                std::thread::spawn(move || std::io::copy(&mut stderr, &mut std::io::sink()));
                return gateway;
            }
        }
    }

    /// Calls `tool` with `arguments` as cloud session `session`, `cse_<id>`, does with the cloud
    /// key, or with `session` as a grant's token when it is no session, and returns the HTTP status
    /// and the tool's result.
    pub(crate) fn call(
        &self,
        session: &str,
        tool: &str,
        arguments: serde_json::Value,
    ) -> (u16, serde_json::Value) {
        use std::io::{Read, Write};
        let body = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": { "name": tool, "arguments": arguments } })
        .to_string();
        let auth = match session.starts_with("cse_") {
            true => format!("Bearer {CLOUD_KEY}\r\nX-Priory-Session: {session}"),
            false => format!("Bearer {session}"),
        };
        let mut stream = std::net::TcpStream::connect(&self.address).unwrap();
        write!(
            stream,
            "POST /mcp HTTP/1.1\r\nHost: {}\r\nAuthorization: {auth}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            self.address,
            body.len()
        )
        .unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        let status = response[9..12].parse().unwrap();
        let body = response.split_once("\r\n\r\n").map_or("", |(_, body)| body);
        let reply: serde_json::Value = serde_json::from_str(body).unwrap_or_default();
        (status, reply["result"].clone())
    }

    /// Waits until the gateway read the grant of cloud session `session` from the log.
    pub(crate) fn until_granted(&self, session: &str) {
        let deadline = Instant::now() + Duration::from_secs(60);
        while self.call(session, "whoami", json!({})).0 != 200 {
            assert!(
                Instant::now() < deadline,
                "the gateway never read the grant"
            );
            std::thread::sleep(Duration::from_millis(200));
        }
    }
}

impl Drop for Gateway {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The text of a tool's result.
pub(crate) fn said(result: &serde_json::Value) -> &str {
    result["content"][0]["text"].as_str().unwrap_or_default()
}

impl Setup {
    /// The cloud session each run grant on the log binds, in order, as the session names itself:
    /// `cse_<id>` for `session_<id>`.
    pub(crate) fn cloud_sessions(&self) -> Vec<String> {
        self.grants()
            .iter()
            .map(|granted| {
                let session = granted["session"].as_str().unwrap();
                format!("cse_{}", session.strip_prefix("session_").unwrap())
            })
            .collect()
    }

    /// The data of each run grant on the log, oldest first.
    pub(crate) fn grants(&self) -> Vec<serde_json::Value> {
        let mut grants = self.data_on_log("priory.run.granted");
        grants.reverse();
        grants
    }

    /// The data of the first run grant, once the runner made it as its session started.
    pub(crate) fn first_grant(&self) -> serde_json::Value {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            if let Some(grant) = self.grants().into_iter().next() {
                return grant;
            }
            assert!(Instant::now() < deadline, "no run grant");
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// The cloud session of the first run grant, once the runner made it.
    pub(crate) fn cloud_session(&self) -> String {
        let session = self.first_grant()["session"].as_str().unwrap().to_owned();
        format!("cse_{}", session.strip_prefix("session_").unwrap())
    }

    /// What each `claude -p MSG --cloud ID` sent: the session's id, then the message.
    pub(crate) fn cloud_wakes(&self) -> Vec<String> {
        self.faked("cloud-wake.log")
            .split_terminator("---\n")
            .map(str::to_owned)
            .collect()
    }

    /// Waits until `claude -p --cloud` sent `count` messages after the sessions' prompts, and returns
    /// them.
    pub(crate) fn until_wakes(&self, count: usize) -> Vec<String> {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            let wakes = self.cloud_wakes();
            if wakes.len() >= count {
                return wakes;
            }
            assert!(Instant::now() < deadline, "{wakes:?}");
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// Whether the test's origin has `branch`.
    pub(crate) fn on_bare(&self, branch: &str) -> bool {
        let bare = self.dir.join("origin/owner/repo.git");
        let name = format!("refs/heads/{branch}");
        git(&bare)
            .args(["rev-parse", "--verify", "-q", &name])
            .output()
            .unwrap()
            .status
            .success()
    }

    /// The number of messages of `kind` on the log.
    pub(crate) fn on_log(&self, kind: &str) -> usize {
        self.bus()
            .messages(&herdr_bus::MessageQuery {
                output: Some(OUTPUT.into()),
                limit: 10_000,
                ..herdr_bus::MessageQuery::default()
            })
            .unwrap()
            .iter()
            .filter(|stored| stored.message.kind == kind)
            .count()
    }
}

pub(crate) fn an_ask() -> serde_json::Value {
    json!({ "question": "Ship the widget?", "options": ["yes", "no"], "recommendation": "yes",
        "tradeoff": "It adds a box.", "rationale": "The person knows the page." })
}

impl Setup {
    /// The data of each message of `kind` on the log, in order.
    pub(crate) fn data_on_log(&self, kind: &str) -> Vec<serde_json::Value> {
        self.bus()
            .messages(&herdr_bus::MessageQuery {
                output: Some(OUTPUT.into()),
                limit: 10_000,
                ..herdr_bus::MessageQuery::default()
            })
            .unwrap()
            .into_iter()
            .filter(|stored| stored.message.kind == kind)
            .map(|stored| stored.message.data)
            .collect()
    }

    /// Waits until the fake file `file` exists.
    pub(crate) fn until_faked(&self, file: &str) {
        let deadline = Instant::now() + Duration::from_secs(120);
        while !self.dir.join("fake").join(file).exists() {
            assert!(Instant::now() < deadline, "no {file}");
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}
