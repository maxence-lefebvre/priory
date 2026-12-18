use super::*;

/// A `priory mcp --session` kept open, as Claude Code keeps one for its whole session.
pub(crate) struct Kept {
    pub(crate) child: Child,
    pub(crate) out: std::io::BufReader<std::process::ChildStdout>,
}

impl Kept {
    pub(crate) fn new(setup: &Setup, session: &str) -> Self {
        Self::on(setup, session, env!("CARGO_BIN_EXE_priory"))
    }

    /// The server of the binary at `exe`, as a run started on it keeps.
    pub(crate) fn on(setup: &Setup, session: &str, exe: &str) -> Self {
        let mut child = setup
            .command(exe)
            .args(["mcp", "--session", session])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let out = std::io::BufReader::new(child.stdout.take().unwrap());
        Kept { child, out }
    }

    /// Calls the tool `name` and returns its text and whether it is an error.
    pub(crate) fn call(&mut self, name: &str, arguments: serde_json::Value) -> (String, bool) {
        let line = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
                          "params": {"name": name, "arguments": arguments}});
        let stdin = self.child.stdin.as_mut().unwrap();
        std::io::Write::write_all(stdin, format!("{line}\n").as_bytes()).unwrap();
        let mut reply = String::new();
        std::io::BufRead::read_line(&mut self.out, &mut reply).unwrap();
        self::reply(&serde_json::from_str(&reply).unwrap())
    }
}

impl Drop for Kept {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Sends `signal` to the process `pid`.
pub(crate) fn send_signal(pid: u32, signal: &str) {
    let sent = harness::command("kill")
        .args([&format!("-{signal}"), &pid.to_string()])
        .status();
    assert!(sent.unwrap().success());
}

/// Sends `line` on the daemon's socket once a daemon other than a crashed one takes it, and
/// returns the connection, whose reply is the daemon's.
pub(crate) fn taken(setup: &Setup, line: &serde_json::Value) -> std::os::unix::net::UnixStream {
    use std::io::Write;
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        if let Ok(mut stream) = std::os::unix::net::UnixStream::connect(setup.socket()) {
            stream.write_all(format!("{line}\n").as_bytes()).unwrap();
            return stream;
        }
        assert!(Instant::now() < deadline, "the daemon never listened");
        std::thread::sleep(Duration::from_millis(20));
    }
}
impl Setup {
    /// Turns the OTLP exporter on in `factory.toml`, sending to `endpoint`.
    pub(crate) fn telemetry(&self, endpoint: &str) {
        let factory = format!("name = \"demo\"\n\n[telemetry]\notlp = \"{endpoint}\"\n");
        fs::write(self.dir.join("factory/factory.toml"), factory).unwrap();
    }

    /// The OTLP requests the fake `curl` received, each `{url, body}`, oldest first.
    pub(crate) fn posts(&self) -> Vec<serde_json::Value> {
        fs::read_to_string(self.dir.join("fake/otlp.jsonl"))
            .unwrap_or_default()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    /// As `posts`, without a last line the fake `curl` still writes, for a poll that retries.
    pub(crate) fn complete_posts(&self) -> Vec<serde_json::Value> {
        let written = fs::read_to_string(self.dir.join("fake/otlp.jsonl")).unwrap_or_default();
        written
            .split_inclusive('\n')
            .filter(|line| line.ends_with('\n'))
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    /// Waits until the requests hold `count` spans, and returns them.
    pub(crate) fn until_spans(&self, count: usize) -> Vec<serde_json::Value> {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            let spans = spans(&self.complete_posts());
            if spans.len() >= count {
                return spans;
            }
            assert!(
                Instant::now() < deadline,
                "only {} spans: {spans:?}\ndaemon: {}",
                spans.len(),
                fs::read_to_string(self.dir.join("daemon.log")).unwrap_or_default()
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

/// Every span in `posts`, in the order they were sent.
pub(crate) fn spans(posts: &[serde_json::Value]) -> Vec<serde_json::Value> {
    posts
        .iter()
        .flat_map(|post| post["body"]["resourceSpans"].as_array().unwrap().clone())
        .flat_map(|resource| resource["scopeSpans"].as_array().unwrap().clone())
        .flat_map(|scope| scope["spans"].as_array().unwrap().clone())
        .collect()
}

/// The value of attribute `key` in an OTLP attribute list, as JSON.
pub(crate) fn attribute(attributes: &serde_json::Value, key: &str) -> serde_json::Value {
    attributes
        .as_array()
        .unwrap()
        .iter()
        .find(|attribute| attribute["key"] == key)
        .map_or(serde_json::Value::Null, |attribute| {
            let value = &attribute["value"];
            value
                .get("stringValue")
                .cloned()
                .or_else(|| {
                    value
                        .get("intValue")
                        .and_then(|int| int.as_str())
                        .map(|int| json!(int.parse::<i64>().unwrap()))
                })
                .unwrap_or_else(|| value.clone())
        })
}

/// A task run to `done` through two model steps, its spans sent to `endpoint`.
pub(crate) fn exported(name: &str, endpoint: &str) -> (Setup, Vec<serde_json::Value>) {
    let mut setup = Setup::with_workflow(name, STEPS);
    setup.telemetry(endpoint);
    setup.calls(&[result("ready"), result("passed")]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "done")
    });
    let spans = setup.until_spans(5);
    (setup, spans)
}

/// The socket path of the test's tmux server, as tmux names it.
pub(crate) fn socket(setup: &Setup) -> String {
    let out = setup.tmux(&["display-message", "-p", "#{socket_path}"]);
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

/// Wakes task 1 with `priory attach`.
pub(crate) fn woken(setup: &Setup) {
    assert!(setup.priory(&["attach", "1", "--print"]).status.success());
}

pub(crate) const REVIEW_TRIGGER: &str = r#"
source = "github"
on = "pull_request.review_requested"
reviewer = "sam"
workflow = "implement"
"#;

pub(crate) const REVIEW_KEY: &str = "github:owner/repo:pulls/7:review:sam";

pub(crate) fn reviews(name: &str) -> Setup {
    let setup = Setup::new(name);
    fs::write(
        setup.dir.join("factory/triggers/review.toml"),
        REVIEW_TRIGGER,
    )
    .unwrap();
    setup
}

/// A review request event for pull request 7, as the intake publishes it at the `round`th poll.
pub(crate) fn review_event(kind: &str, round: u32) -> Message {
    Message::new(
        kind,
        json!({
            "repo": "owner/repo",
            "pull_request": 7,
            "title": "Tidy the parser",
            "url": "https://github.com/owner/repo/pull/7",
            "author": "alice",
            "since": "2026-11-20T09:00:00Z",
            "reviewer": "sam",
            "reviewed": false,
            "time": format!("2026-11-20T10:0{round}:00Z"),
            "baseline": false,
            "triggers": ["review"]
        }),
    )
    .subject("owner/repo#7")
}

/// A review request event and the intake's task request for it.
pub(crate) fn review_request(round: u32) -> [Message; 2] {
    let source = review_event("github.pull_request.review_requested", round);
    let request = Message::new(
        "factory.task.requested",
        json!({
            "workflow": "implement",
            "key": REVIEW_KEY,
            "band": null,
            "lane": null,
            "trigger": "review",
            "source": source.id.to_string(),
            "repo": "owner/repo"
        }),
    )
    .subject(REVIEW_KEY);
    [source, request]
}

impl Setup {
    pub(crate) fn publish_all(&self, messages: &[Message]) {
        messages.iter().for_each(|message| self.publish(message));
    }
}

impl Setup {
    /// A setup whose factory is the starter `examples/<starter>`, as a person copies it.
    pub(crate) fn starter(name: &str, starter: &str) -> Setup {
        let setup = Setup::new(name);
        let factory = setup.dir.join("factory");
        fs::remove_dir_all(&factory).unwrap();
        let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
        let copied = harness::command("cp")
            .arg("-r")
            .arg(examples.join(starter))
            .arg(&factory)
            .status()
            .unwrap();
        assert!(copied.success());
        setup
    }
}

pub(crate) const PICK: &str = "2026-11-20_sentry_eng-2409";

/// A report with one section and one pick, as the bonjour workflow writes it.
pub(crate) fn bonjour(requests: serde_json::Value) -> serde_json::Value {
    let mut report = json!({
        "date": "2026-11-20",
        "since": "2026-11-19T18:00:00+01:00",
        "greeting": "Bonjour, Sam",
        "sections": [
            { "id": "sentry", "title": "Sentry", "count": 1, "rows": [{
                "id": "eng-2409", "key": "ENG-2409", "text": "Release build pauses",
                "meta": null, "state": null, "owner": null, "time": null,
                "pick": { "id": PICK, "options": ["Take", "Later"], "recommended": "Take",
                          "chosen": null, "applied": null },
                "comments": []
            }] },
            { "id": "moved", "title": "Moved", "count": null, "rows": [] }
        ]
    });
    if !requests.is_null() {
        report["sections"][0]["rows"][0]["pick"]["requests"] = requests;
    }
    report
}

/// A task whose agent wrote `report` with the report tool, then slept on a wait.
pub(crate) fn asleep_on_a_report(name: &str, report: &serde_json::Value) -> Setup {
    asleep_on_a_labelled_report(name, report, json!({}))
}

/// As `asleep_on_a_report`, for a task that carries `labels`.
pub(crate) fn asleep_on_a_labelled_report(
    name: &str,
    report: &serde_json::Value,
    labels: serde_json::Value,
) -> Setup {
    let mut setup = Setup::with_workflow(name, STEPS);
    setup.calls(&[
        json!({ "name": "report", "arguments": report }),
        wait(json!({ "type": "time", "until": "2 hours" })),
    ]);
    let mut request = requested(42);
    request.data["labels"] = labels;
    setup.publish(&request);
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "asleep")
    });
    setup
}

pub(crate) fn shown(setup: &Setup) -> serde_json::Value {
    let output = setup.priory(&["report", "show", "--json"]);
    assert!(output.status.success(), "{output:?}");
    let shown: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    shown["report"].clone()
}

/// A report whose one section holds a pick on each of `rows`.
pub(crate) fn triage(rows: &[&str]) -> serde_json::Value {
    let rows: Vec<_> = rows
        .iter()
        .map(|row| json!({
            "id": row, "key": row, "text": "Release build pauses",
            "meta": null, "state": null, "owner": null, "time": null,
            "pick": { "id": format!("pick-{row}"), "options": ["In", "Out"], "recommended": "In",
                      "chosen": null, "applied": null },
            "comments": []
        }))
        .collect();
    json!({
        "date": "2026-11-26", "since": "2026-11-25T18:00:00+01:00", "greeting": "Bonjour, Sam",
        "sections": [{ "id": "sentry", "title": "Sentry", "count": rows.len(), "rows": rows }]
    })
}

pub(crate) fn subscribe(tool: &str) -> serde_json::Value {
    json!({ "name": tool, "arguments": { "on": on_pull_7("pull_request") } })
}

/// Task 1, subscribed to pull request 7 through the tool, asleep on a time wait an hour away.
pub(crate) fn subscribed(name: &str) -> Setup {
    let mut setup = Setup::new(name);
    setup.calls(&[json!([
        subscribe("subscribe"),
        wait(json!({ "type": "time", "until": "1 hour" }))
    ])]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("runs", |rows| rows.len() == 1 && rows[0][7] == "asleep");
    setup
}

/// Each event of `task`'s inbox, newest first, as its type, outcome and the state of the prompt
/// that carries it.
pub(crate) fn inbox_of(setup: &Setup, task: &str) -> Vec<[String; 3]> {
    let text = |value: &serde_json::Value| value.as_str().unwrap_or("-").to_owned();
    task_json(setup, task)["inbox"]
        .as_array()
        .unwrap()
        .iter()
        .map(|event| {
            [
                text(&event["type"]),
                text(&event["outcome"]),
                text(&event["prompt"]),
            ]
        })
        .collect()
}

/// `message` from a branch other than the task's, which it owns apart from any subscription.
pub(crate) fn off_branch(mut message: Message) -> Message {
    message.data["head_branch"] = json!("feature");
    message
}

/// The resources `task` subscribes to, its own key's among them, sorted.
pub(crate) fn subscriptions(setup: &Setup, task: &str) -> Vec<String> {
    let listed = task_json(setup, task)["subscriptions"].clone();
    let mut resources: Vec<String> = listed
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["resource"].as_str().unwrap().to_owned())
        .collect();
    resources.sort();
    resources
}

pub(crate) fn task_json(setup: &Setup, task: &str) -> serde_json::Value {
    let output = setup.priory(&["task", task, "--json"]);
    assert!(output.status.success());
    serde_json::from_slice(&output.stdout).unwrap()
}

/// The `withdrawn_reason` of each of task 1's `asks` or `waits`, in order.
pub(crate) fn withdrawn_reasons(setup: &Setup, list: &str) -> Vec<serde_json::Value> {
    task_json(setup, "1")[list]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["withdrawn_reason"].clone())
        .collect()
}

/// A pull request of `owner/repo` from `head`, as the intake's GraphQL queries return it, with
/// `comments` from ana.
pub(crate) fn github_pull(number: u64, head: &str, comments: &[u64]) -> serde_json::Value {
    let comments: Vec<_> = comments
        .iter()
        .map(|id| {
            json!({
                "databaseId": id,
                "body": "One more thing.",
                "url": format!("https://github.com/owner/repo/pull/{number}#issuecomment-{id}"),
                "createdAt": "2999-01-01T00:00:00Z",
                "author": { "login": "ana", "__typename": "User" }
            })
        })
        .collect();
    json!({
        "number": number,
        "headRefName": head,
        "headRefOid": "abc0000000000000000000000000000000000000",
        "baseRefName": "main",
        "merged": false,
        "state": "OPEN",
        // Within the grace period, so a head with no check runs publishes no snapshot.
        "updatedAt": "2999-01-01T00:00:00Z",
        "reviews": { "nodes": [] },
        "comments": { "nodes": comments },
        "commits": { "nodes": [{ "commit": { "statusCheckRollup": { "contexts": {
            "totalCount": 0, "nodes": [] } } } }] }
    })
}

impl Setup {
    /// Makes the intake's fake `gh` list `pulls` as the open pull requests of `owner/repo`, and as
    /// opened issues, answer every other `gh api` path with [], and log each call to gh-api.log.
    pub(crate) fn github(&self, pulls: &[serde_json::Value]) {
        let issues: Vec<_> = pulls
            .iter()
            .map(|pull| {
                let number = pull["number"].as_u64().unwrap();
                json!({
                    "id": 9000 + number,
                    "number": number,
                    "title": "Add the widget",
                    "html_url": format!("https://github.com/owner/repo/pull/{number}"),
                    "user": { "login": "dev" },
                    "created_at": "2026-11-17T11:00:00Z",
                    "pull_request": { "url": "u" }
                })
            })
            .collect();
        let named: serde_json::Map<_, _> = pulls
            .iter()
            .map(|pull| (format!("pr{}", pull["number"]), pull.clone()))
            .collect();
        let answers = [
            (
                "open",
                json!({ "data": { "repository": { "pullRequests": { "nodes": pulls } } } }),
            ),
            ("named", json!({ "data": { "repository": named } })),
            ("issues", json!(issues)),
        ];
        for (name, answer) in answers {
            fs::write(
                self.dir.join(format!("fake/gh-{name}.json")),
                answer.to_string(),
            )
            .unwrap();
        }
        let fake = self.dir.join("fake");
        let script = format!(
            "#!/bin/sh\necho \"$*\" >> '{0}/gh-api.log'\ncase \"$*\" in\n  \
             \"api graphql -F\"*) cat '{0}/gh-open.json' ;;\n  \
             \"api graphql\"*) cat '{0}/gh-named.json' ;;\n  \
             \"api repos/owner/repo/issues?\"*) cat '{0}/gh-issues.json' ;;\n  *) echo '[]' ;;\nesac\n",
            fake.display()
        );
        let gh = self.dir.join("bin/gh");
        fs::create_dir_all(gh.parent().unwrap()).unwrap();
        fs::write(&gh, script).unwrap();
        fs::set_permissions(&gh, fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// How many calls the intake's fake `gh` got.
    pub(crate) fn api_calls(&self) -> usize {
        fs::read_to_string(self.dir.join("fake/gh-api.log"))
            .unwrap_or_default()
            .lines()
            .count()
    }
}

/// A factory with no trigger, and task 1 for Linear issue ENG-7 in `owner/repo`, as a request
/// with `--repo` makes it.
pub(crate) fn linear_task(name: &str, workflow: &str) -> Setup {
    let setup = Setup::with_workflow(name, workflow);
    fs::remove_file(setup.dir.join("factory/triggers/agent-label.toml")).unwrap();
    let source = linear_7("linear.issue.created", &[]);
    let mut request = requested(42);
    request.data["key"] = json!("linear:ENG-7");
    request.data["trigger"] = json!("linear");
    request.data["repo"] = json!("owner/repo");
    request.data["source"] = json!(source.id.to_string());
    setup.publish(&source);
    setup.publish(&request);
    setup
}

/// Task 1 for ENG-7, asleep on a time wait, then woken by the claim of pull request 8 on its branch.
pub(crate) fn claimed(name: &str, then: serde_json::Value) -> Setup {
    let mut setup = linear_task(name, WORKFLOW);
    setup.calls(&[wait(json!({ "type": "time", "until": "1 hour" })), then]);
    setup.start();
    setup.until("runs", |rows| rows.len() == 1 && rows[0][7] == "asleep");
    setup.github(&[github_pull(8, "priory/1", &[])]);
    setup.intake();
    setup.until("inbox", |rows| {
        rows.iter()
            .any(|row| row[1] == "github.pull_request.opened")
    });
    setup
}

pub(crate) fn bash(command: &str) -> serde_json::Value {
    json!({ "name": "Bash", "arguments": { "command": command } })
}

impl Setup {
    /// Waits until the fake `claude` logged `count` replies and returns them.
    pub(crate) fn replied(&self, count: usize) -> Vec<serde_json::Value> {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let replies = self.replies();
            if replies.len() >= count {
                return replies;
            }
            assert!(Instant::now() < deadline, "replies: {replies:?}");
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

/// The reason Priory's tool guard gave for denying a call, if it did.
pub(crate) fn guard_denied(reply: &serde_json::Value) -> Option<&str> {
    let output = &reply["hookSpecificOutput"];
    (output["hookEventName"] == "PreToolUse" && output["permissionDecision"] == "deny")
        .then(|| output["permissionDecisionReason"].as_str().unwrap())
}

pub(crate) fn autonomous_build(guard: &str) -> String {
    format!(
        r#"
start = "build"

[[steps]]
id = "build"
decides = "model"
agent = "implementer"
prompt = "Build and attach the change."
effect = "irreversible"
autonomous = "it only comments on its own pull request"
{guard}
next = {{ passed = "done", failed = "stop" }}
"#
    )
}

/// Runs `priory hook PreToolUse` on a Bash call of `command` with Priory home `home`, and returns
/// what it printed and how long it took.
pub(crate) fn guard_hook(home: &Path, command: &str) -> (String, Duration) {
    use std::io::Write;
    let started = Instant::now();
    let mut hook = harness::priory()
        .args(["hook", "PreToolUse"])
        .env("PRIORY_HOME", home)
        .env("XDG_RUNTIME_DIR", home)
        .env("PRIORY_SESSION", "6f1c0b9e-0d2a-4f43-9a51-3c2e8e1b7d10")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let input = json!({ "session_id": "6f1c0b9e-0d2a-4f43-9a51-3c2e8e1b7d10", "tool_name": "Bash",
        "tool_input": { "command": command }, "cwd": home });
    hook.stdin
        .take()
        .unwrap()
        .write_all(input.to_string().as_bytes())
        .unwrap();
    let output = hook.wait_with_output().unwrap();
    assert!(output.status.success(), "{output:?}");
    (String::from_utf8(output.stdout).unwrap(), started.elapsed())
}

/// Ana moves ENG-7 to `to`, a state of type `to_type`, now.
pub(crate) fn moved_to(to: &str, to_type: &str) -> Message {
    let duplicate_of = (to == "Duplicate").then_some("ENG-9");
    linear_event(
        "linear.issue.state_changed",
        "ENG-7",
        json!({ "linear_id": format!("ENG-7-{to}"), "from": "In Progress", "to": to,
                "to_type": to_type, "duplicate_of": duplicate_of, "actor": "Ana" }),
    )
    .time(herdr_bus::Timestamp::now())
}

impl Setup {
    /// What `priory hook PreToolUse` prints for `command` in the run whose harness session is
    /// `session`, from its subagent `agent` if any.
    pub(crate) fn hook_call(&self, session: &str, command: &str, agent: Option<&str>) -> String {
        use std::io::Write;
        let mut hook = self
            .command(env!("CARGO_BIN_EXE_priory"))
            .args(["hook", "PreToolUse"])
            .env("PRIORY_SESSION", session)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let input = json!({ "session_id": session, "tool_name": "Bash", "agent_id": agent,
            "tool_input": { "command": command }, "cwd": self.dir });
        hook.stdin
            .take()
            .unwrap()
            .write_all(input.to_string().as_bytes())
            .unwrap();
        String::from_utf8(hook.wait_with_output().unwrap().stdout).unwrap()
    }

    /// What `hook_call` prints once it shows `news`, calling it again until then, for 60 s at most.
    /// The hook gives the daemon 1 s for news and prints none when it answers later.
    pub(crate) fn news_call(&self, session: &str, command: &str, news: &str) -> String {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            let printed = self.hook_call(session, command, None);
            if printed.contains(news) || Instant::now() > deadline {
                return printed;
            }
        }
    }
}

impl Setup {
    /// Waits for the first prompt the fake `claude` read that holds `text`, and returns it.
    pub(crate) fn typed_with(&self, text: &str) -> String {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            let typed = self.typed();
            if let Some(found) = typed.iter().find(|prompt| prompt.contains(text)) {
                return found.clone();
            }
            assert!(
                Instant::now() < deadline,
                "{text} was never typed: {typed:?}"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    pub(crate) fn edit(&self, statement: &str) {
        let db = rusqlite::Connection::open(self.dir.join("priory.db")).unwrap();
        db.busy_timeout(Duration::from_secs(10)).unwrap();
        db.execute(statement, []).unwrap();
    }

    /// Pairs tasks 1 and 2, as a duplicate's event does, without the news it brings.
    pub(crate) fn pair(&self) {
        let db = rusqlite::Connection::open(self.dir.join("priory.db")).unwrap();
        db.busy_timeout(Duration::from_secs(10)).unwrap();
        db.execute(
            "INSERT INTO pairs (task, other, created) VALUES (1, 2, datetime('now'))",
            [],
        )
        .unwrap();
    }
}

pub(crate) fn tool_call(name: &str, arguments: serde_json::Value) -> serde_json::Value {
    json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": { "name": name, "arguments": arguments } })
}

pub(crate) fn hand_over_to(task: u64) -> serde_json::Value {
    tool_call(
        "hand_over",
        json!({ "task": task, "summary": "The fix is left." }),
    )
}

/// Two labelled terms that `owner/repo`, whose origin the setup serves, must never hold.
pub(crate) const PRIVATE: &str = r#"name = "demo"

[private]
repos = ["Owner/repo"]
terms = [
  { label = "host", text = ["vault9"] },
  { label = "ticket", regex = ['\bZED-\d+'] },
]
"#;

#[track_caller]
pub(crate) fn says(reason: Option<String>, part: &str) {
    let reason = reason.expect("a deny");
    assert!(reason.contains(part), "{reason}");
}

pub(crate) fn stacked(branches: &[&str]) -> serde_json::Value {
    json!({ "name": "result", "arguments": {
        "outcome": "passed",
        "summary": "Add the widget\nIt draws a box.",
        "evidence": "cargo test passed",
        "branches": branches,
    } })
}

pub(crate) const STACK: [&str; 3] = ["priory/1-a", "priory/1-b", "priory/1"];

/// An event of pull request `number` of the stack `open-pr` opened from `STACK`: 7 on main, 8 on 7,
/// 9 on 8.
pub(crate) fn on_stack(number: u64, kind: &str, extra: serde_json::Value) -> Message {
    let at = (number - 7) as usize;
    let mut message = on_pull(kind, extra);
    message.data["pull_request"] = json!(number);
    message.data["head_branch"] = json!(STACK[at]);
    message.data["base_branch"] = json!(if at == 0 { "main" } else { STACK[at - 1] });
    message.data["head_sha"] = json!(format!("{number}{}", "0".repeat(39)));
    message.subject(format!("owner/repo#{number}"))
}

pub(crate) fn merged(number: u64) -> Message {
    on_stack(
        number,
        "github.pull_request.closed",
        json!({ "merged": true, "github_id": 400 + number }),
    )
}

/// Task 1 on `WORKFLOW`, asleep on a time wait, whose next turn calls `then`.
pub(crate) fn asleep_with_a_branch(name: &str, then: serde_json::Value) -> Setup {
    let mut setup = Setup::new(name);
    setup.calls(&[wait(json!({ "type": "time", "until": "1 hour" })), then]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("runs", |rows| rows.len() == 1 && rows[0][7] == "asleep");
    setup.made(&["priory/1-a", "priory/1-b"]);
    setup
}

pub(crate) fn opened_on(number: u64, head: &str, base: &str) -> Message {
    let mut message = on_stack(
        number,
        "github.pull_request.opened",
        json!({ "github_id": 900 + number }),
    );
    message.data["head_branch"] = json!(head);
    message.data["base_branch"] = json!(base);
    message
}

/// A setup whose trigger sets `intervention`, with `extra` lines after it.
pub(crate) fn intervened(name: &str, workflow: &str, intervention: &str, extra: &str) -> Setup {
    let setup = Setup::with_workflow(name, workflow);
    fs::write(
        setup.dir.join("factory/triggers/agent-label.toml"),
        format!("{TRIGGER}intervention = \"{intervention}\"\n{extra}"),
    )
    .unwrap();
    setup
}

/// A `hands-off` setup whose trigger names the shared agent `lead`.
pub(crate) fn hands_off(name: &str, workflow: &str) -> Setup {
    let setup = intervened(name, workflow, "hands-off", "lead = \"lead\"\n");
    let lead = LEAD.replace("Leads every task.", "Answers asks.");
    fs::create_dir_all(setup.dir.join("factory/agents/lead")).unwrap();
    fs::write(setup.dir.join("factory/agents/lead/agent.md"), lead).unwrap();
    setup
}

pub(crate) fn answered(answer: &str) -> serde_json::Value {
    json!({ "name": "result", "arguments": { "outcome": "answered", "summary": answer } })
}

/// The asks `priory asks --json` lists.
pub(crate) fn asks_json(setup: &Setup) -> serde_json::Value {
    let output = setup.priory(&["asks", "--all", "--json"]);
    assert!(output.status.success(), "{output:?}");
    serde_json::from_slice(&output.stdout).unwrap()
}
