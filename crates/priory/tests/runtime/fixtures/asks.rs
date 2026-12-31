use super::*;

pub(crate) fn ask() -> serde_json::Value {
    json!({ "name": "ask", "arguments": {
        "question": "Which database?",
        "options": ["sqlite", "postgres"],
        "recommendation": "sqlite: one file",
        "tradeoff": "postgres scales, sqlite needs no server",
        "rationale": "I cannot tell how large the cache grows",
    } })
}

/// The desk's rows that wait on a person, without the worktrees the sweep keeps.
pub(crate) fn desk(setup: &Setup, args: &[&str]) -> Vec<Vec<String>> {
    let mut args = args.to_vec();
    args.insert(0, "desk");
    setup
        .listed(&args)
        .into_iter()
        .filter(|row| row[1] != "worktree")
        .collect()
}

/// The trace records of `kind`, oldest first.
pub(crate) fn traced(setup: &Setup, kind: &str) -> Vec<serde_json::Value> {
    String::from_utf8(setup.priory(&["trace"]).stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
        .filter(|event| event["type"] == kind)
        .collect()
}

/// Polls the trace until it holds a record of `kind`, and returns the first.
pub(crate) fn until_traced(setup: &Setup, kind: &str) -> serde_json::Value {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if let Some(event) = traced(setup, kind).into_iter().next() {
            return event;
        }
        assert!(Instant::now() < deadline, "no {kind} record");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// A script in the factory's `ops` target that logs its folder and arguments, prints on both
/// streams and exits 3.
pub(crate) const GO: &str = "#!/bin/sh\nprintf '%s|' \"$PWD\" \"$@\" >> runs.log\necho >> runs.log\necho deployed\necho warned >&2\nexit 3\n";

/// An ask whose recommended option runs `command`.
pub(crate) fn command_ask(command: serde_json::Value) -> serde_json::Value {
    json!({ "name": "ask", "arguments": {
        "question": "Deploy the cache?",
        "options": ["deploy", "wait"],
        "recommendation": "deploy",
        "tradeoff": "Deploying now ships the fix, waiting keeps the release calm.",
        "rationale": "I cannot tell how calm the release is",
        "command": command,
    } })
}

/// A task asleep on a command ask, in a factory whose `ops` target holds the `go` script.
pub(crate) fn asleep_on_a_command_ask(name: &str, command: serde_json::Value) -> Setup {
    let mut setup = Setup::with_workflow(name, STEPS);
    fs::write(
        setup.dir.join("factory/factory.toml"),
        "name = \"demo\"\n\n[asks.targets]\nops = \"ops\"\n",
    )
    .unwrap();
    let go = setup.dir.join("factory/ops/go");
    fs::create_dir_all(go.parent().unwrap()).unwrap();
    fs::write(&go, GO).unwrap();
    fs::set_permissions(&go, fs::Permissions::from_mode(0o755)).unwrap();
    setup.calls(&[command_ask(command)]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "asleep")
    });
    setup
}

pub(crate) fn go_in_ops() -> serde_json::Value {
    json!({ "argv": ["./go", "two words", "$HOME"], "target": "ops" })
}

pub(crate) fn fleet_ask(options: &[&str]) -> String {
    json!({
        "title": "Ship the cache today?",
        "text": "The cache is ready.\n\nThe docs are not.",
        "options": options,
        "recommendation": "ship",
        "tradeoff": "Docs can follow, but readers will miss the flag.",
        "whatWaits": "the cache PR",
        "nextAction": "merge the PR",
        "coordinator": "cache-lead",
        "key": "cache",
        "runId": "run-7",
        "session": "cache-worker",
        "colour": "blue",
    })
    .to_string()
}

/// A fake `deliver` command that records its arguments, then runs `then`: each call ends with
/// `\x1e`, each argument with `\0`. It writes each call's `PRIORY_ANSWERED_BY` to its own log.
pub(crate) fn delivering(name: &str, then: &str) -> Setup {
    let setup = Setup::new(name);
    fs::write(
        setup.dir.join("factory/factory.toml"),
        "name = \"demo\"\n\n[asks]\ndeliver = \"bin/deliver\"\n",
    )
    .unwrap();
    let deliver = setup.dir.join("factory/bin/deliver");
    fs::create_dir_all(deliver.parent().unwrap()).unwrap();
    fs::write(
        &deliver,
        format!(
            "#!/bin/sh\nfor arg in \"$@\"; do printf '%s\\0' \"$arg\"; done >> \"$FAKE_DIR/deliver.log\"\nprintf '\\036' >> \"$FAKE_DIR/deliver.log\"\n\
             printf '%s\\n' \"${{PRIORY_ANSWERED_BY-unset}}\" >> \"$FAKE_DIR/answerers.log\"\n{then}\n"
        ),
    )
    .unwrap();
    fs::set_permissions(&deliver, fs::Permissions::from_mode(0o755)).unwrap();
    setup
}

/// The arguments of each call of the fake `deliver`, in order.
pub(crate) fn delivered(setup: &Setup) -> Vec<Vec<String>> {
    fs::read_to_string(setup.dir.join("fake/deliver.log"))
        .unwrap_or_default()
        .split_terminator('\x1e')
        .map(|call| call.split_terminator('\0').map(str::to_owned).collect())
        .collect()
}

/// The `PRIORY_ANSWERED_BY` of each call of the fake `deliver`, in order, `unset` for none.
pub(crate) fn answerers(setup: &Setup) -> Vec<String> {
    fs::read_to_string(setup.dir.join("fake/answerers.log"))
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

/// Polls `priory asks --json` until the delivery of ask `name` satisfies `done`, and returns it.
pub(crate) fn delivery(
    setup: &Setup,
    name: &str,
    done: impl Fn(&serde_json::Value) -> bool,
) -> serde_json::Value {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let output = setup.priory(&["asks", "--json"]);
        let asks: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        let found = asks["asks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|ask| ask["id"] == name)
            .map(|ask| ask["delivery"].clone())
            .unwrap_or_default();
        if done(&found) {
            return found;
        }
        assert!(
            Instant::now() < deadline,
            "timed out on the delivery of {name}: {found}\ndaemon: {}",
            fs::read_to_string(setup.dir.join("daemon.log")).unwrap_or_default()
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

impl Setup {
    /// Sends `lines` to `priory mcp --outside`, from a session whose hc terminal and Claude
    /// session ids are `env`, and returns its exit and replies.
    pub(crate) fn outside(
        &self,
        env: &[(&str, &str)],
        lines: &[serde_json::Value],
    ) -> (Exit, Vec<serde_json::Value>) {
        let input: String = lines.iter().map(|line| format!("{line}\n")).collect();
        let mut mcp = self
            .command(env!("CARGO_BIN_EXE_priory"))
            .args(["mcp", "--outside"])
            .env_remove("PRIORY_SESSION")
            .env_remove("HC_TERMINAL_ID")
            .env_remove("CLAUDE_CODE_SESSION_ID")
            .envs(env.iter().copied())
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        feed(&mut mcp, input.as_bytes());
        let output = mcp.wait_with_output().unwrap();
        let replies = String::from_utf8_lossy(&output.stdout)
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        (output, replies)
    }

    /// The text of the outside server's reply to one call of `tool`, and whether it is an error.
    pub(crate) fn outside_call(
        &self,
        env: &[(&str, &str)],
        tool: &str,
        arguments: serde_json::Value,
    ) -> (String, bool) {
        let (_, replies) = self.outside(env, &[outside_call(tool, arguments)]);
        let result = &replies[0]["result"];
        (
            result["content"][0]["text"]
                .as_str()
                .unwrap_or_default()
                .to_owned(),
            result["isError"] == true,
        )
    }

    pub(crate) fn task_json(&self, id: &str) -> serde_json::Value {
        serde_json::from_slice(&self.priory(&["task", id, "--json"]).stdout).unwrap()
    }
}

pub(crate) fn outside_call(tool: &str, arguments: serde_json::Value) -> serde_json::Value {
    json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {"name": tool, "arguments": arguments}})
}

/// The fields of `fleet_ask`, without the session, which the server takes from its environment.
pub(crate) fn mcp_ask(id: &str, options: &[&str]) -> serde_json::Value {
    let mut fields: serde_json::Value = serde_json::from_str(&fleet_ask(options)).unwrap();
    let fields = fields.as_object_mut().unwrap();
    fields.remove("session");
    fields.remove("colour");
    fields.insert("id".to_owned(), json!(id));
    json!(fields)
}

/// The stderr of a refused `priory answer` to ask 1.
pub(crate) fn refused_answer(setup: &Setup, text: &str) -> String {
    refused_answer_to(setup, "1", text)
}

/// The stderr of a refused `priory answer` to `ask`.
pub(crate) fn refused_answer_to(setup: &Setup, ask: &str, text: &str) -> String {
    let answered = setup.priory(&["answer", ask, text, "--revision", "1"]);
    assert!(!answered.status.success(), "{text:?}: {answered:?}");
    String::from_utf8(answered.stderr).unwrap()
}

/// `workflow` with a human step `confirm` after its `ship` step.
pub(crate) fn then_confirm(workflow: &str) -> String {
    workflow.replace(
        "effect = \"irreversible\"\nnext = { passed = \"done\" }",
        "effect = \"irreversible\"\nnext = { passed = \"confirm\" }",
    ) + r#"
[[steps]]
id = "confirm"
decides = "human"
effect = "none"
options = ["fine", "undo"]
next = { fine = "done", undo = "stop" }
"#
}

/// Runs `workflow` through its approved `ship` step to the open ask of `confirm`, ask 2.
pub(crate) fn shipped(name: &str, workflow: &str, later: &[serde_json::Value]) -> Setup {
    let setup = asked_to_open(name, &then_confirm(workflow));
    setup.calls(later);
    let answered = setup.priory(&["answer", "1", "open", "--revision", "1"]);
    assert!(answered.status.success(), "{answered:?}");
    setup.until("asks", |rows| rows.iter().any(|row| row[0] == "2"));
    debate::until_state(&setup, "asleep");
    setup
}

/// How many runs of `setup` were at step `ship`.
pub(crate) fn ships(setup: &Setup) -> usize {
    let runs = setup.rows("runs");
    runs.iter().filter(|run| run[2] == "ship").count()
}

/// A GitHub event on pull request 7 of `owner/repo`, from the branch `priory/1`.
pub(crate) fn on_pull(kind: &str, extra: serde_json::Value) -> Message {
    let mut data = json!({
        "repo": "owner/repo",
        "pull_request": 7,
        "head_branch": "priory/1",
        "head_sha": "abc0000000000000000000000000000000000000",
        "base_branch": "main",
    });
    data.as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    Message::new(kind, data).subject("owner/repo#7")
}

pub(crate) fn wait(on: serde_json::Value) -> serde_json::Value {
    json!({ "name": "wait", "arguments": { "on": on } })
}

pub(crate) fn on_pull_7(kind: &str) -> serde_json::Value {
    json!({ "type": kind, "repo": "owner/repo", "pull_request": 7 })
}

pub(crate) fn check(id: u64, pending: u64) -> Message {
    on_pull(
        "github.check_run.completed",
        json!({ "name": format!("check {id}"), "conclusion": "success", "github_id": id, "pending": pending, "failing": 0 }),
    )
}

/// Starts task 1, whose first turn calls `wait(on)`, and returns once its run ended asleep.
pub(crate) fn asleep_on(name: &str, on: serde_json::Value) -> Setup {
    let mut setup = Setup::new(name);
    setup.calls(&[wait(on)]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("runs", |rows| {
        rows.first().is_some_and(|row| row[7] == "asleep")
    });
    setup.gone("priory-1");
    setup
}

/// Asserts the task stays asleep with no new run for a while.
pub(crate) fn stays_asleep(setup: &Setup) {
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(setup.rows("tasks")[0][4], "asleep");
    assert_eq!(setup.rows("runs").len(), 1);
}

pub(crate) fn reviewed() -> Message {
    on_pull(
        "github.pull_request_review.submitted",
        json!({ "state": "approved", "actor": "ana", "github_id": 300 }),
    )
}

pub(crate) fn closed() -> Message {
    on_pull(
        "github.pull_request.closed",
        json!({ "merged": true, "github_id": 400 }),
    )
}

pub(crate) fn passed_at(commit: &str) -> serde_json::Value {
    json!({ "name": "result", "arguments": { "outcome": "passed", "summary": "passed it", "commit": commit } })
}

/// Task 1 owns pull request 7 through a review wait, then a review wakes it and its result
/// reaches `done` at commit `abc0000000000000000000000000000000000000`. Returns once that run ended.
pub(crate) fn gated(name: &str) -> Setup {
    gated_at(name, "abc0000000000000000000000000000000000000")
}

/// As `gated`, with the result naming `commit`.
pub(crate) fn gated_at(name: &str, commit: &str) -> Setup {
    let mut setup = Setup::new(name);
    setup.calls(&[wait(on_pull_7("review")), passed_at(commit)]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("runs", |rows| rows.len() == 1 && rows[0][7] == "asleep");
    setup.publish(&reviewed());
    setup.until("runs", |rows| rows.len() == 2 && rows[1][7] != "-");
    setup.gone("priory-1");
    setup
}

/// Asserts the task stays asleep with `runs` runs for a while.
pub(crate) fn stays_asleep_after(setup: &Setup, runs: usize) {
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(setup.rows("tasks")[0][4], "asleep");
    assert_eq!(setup.rows("runs").len(), runs);
}

pub(crate) const AFTER_MERGE: &str = r#"
start = "implement"

[[steps]]
id = "implement"
decides = "model"
agent = "implementer"
prompt = "Implement the issue."
effect = "reversible"
next = { passed = "watch", failed = "stop" }

[[steps]]
id = "watch"
after = "merged"
decides = "model"
agent = "implementer"
prompt = "Watch the release."
effect = "read"
next = { quiet = "done" }
"#;

pub(crate) fn thread_comment() -> Message {
    on_pull(
        "github.pull_request_review_comment",
        json!({
            "actor": "ana",
            "body": "Rename this.\nIt reads better.",
            "path": "src/lib.rs",
            "line": 12,
            "thread": 801,
            "url": "https://github.com/owner/repo/pull/7#discussion_r802",
            "github_id": 802
        }),
    )
}

/// A comment from ana on pull request 7, written now.
pub(crate) fn commented() -> Message {
    on_pull(
        "github.pull_request.comment",
        json!({ "actor": "ana", "body": "One more thing.", "url": "u", "github_id": 701 }),
    )
    .time(herdr_bus::Timestamp::now())
}

/// The branch and worktree of task 1.
pub(crate) fn branch(setup: &Setup) -> (String, String) {
    rusqlite::Connection::open(setup.dir.join("priory.db"))
        .unwrap()
        .query_row(
            "SELECT branch, worktree FROM tasks WHERE id = 1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap()
}

/// The generation of task 1.
pub(crate) fn generation(setup: &Setup) -> i64 {
    rusqlite::Connection::open(setup.dir.join("priory.db"))
        .unwrap()
        .query_row("SELECT generation FROM tasks WHERE id = 1", [], |row| {
            row.get(0)
        })
        .unwrap()
}

/// The open asks `priory asks --json` shows.
pub(crate) fn open_asks(setup: &Setup) -> Vec<serde_json::Value> {
    let shown = setup.priory(&["asks", "--json"]);
    let shown: serde_json::Value = serde_json::from_slice(&shown.stdout).unwrap();
    shown["asks"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|ask| ask["state"] == "open")
        .cloned()
        .collect()
}

pub(crate) const ABC: &str = "abc0000000000000000000000000000000000000";
pub(crate) const DEF: &str = "def0000000000000000000000000000000000000";

pub(crate) const OPEN_PR: &str = r#"
start = "implement"

[[steps]]
id = "implement"
decides = "model"
agent = "implementer"
prompt = "Implement the issue."
effect = "reversible"
next = { passed = "approve-pr", failed = "stop" }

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

pub(crate) fn passed_with_evidence() -> serde_json::Value {
    json!({ "name": "result", "arguments": {
        "outcome": "passed",
        "summary": "Add the widget\nIt draws a box.",
        "evidence": "cargo test passed",
    } })
}

impl Setup {
    /// Commits a file on the task's branch in its worktree and returns the commit.
    pub(crate) fn commit(&self, task: i64, file: &str) -> String {
        let worktree = self.dir.join(format!("home/worktrees/owner/repo/{task}"));
        fs::write(worktree.join(file), "change\n").unwrap();
        for args in [
            &["add", file][..],
            &[
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "commit",
                "-qm",
                file,
            ],
        ] {
            run_git(&worktree, args);
        }
        let head = git(&worktree).args(["rev-parse", "HEAD"]).output().unwrap();
        String::from_utf8(head.stdout).unwrap().trim().to_owned()
    }

    /// The commit `branch` points to in the bare origin.
    pub(crate) fn pushed(&self, branch: &str) -> String {
        let bare = self.dir.join("origin/owner/repo.git");
        let output = git(&bare).args(["rev-parse", branch]).output().unwrap();
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    }

    /// The arguments of each call the fake `gh` got, in order.
    pub(crate) fn gh(&self) -> Vec<Vec<String>> {
        fs::read_to_string(self.dir.join("fake/gh.log"))
            .unwrap_or_default()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }
}

/// Starts task 1 on `workflow`, whose implement run passes, and returns once it asks `approve-pr`.
pub(crate) fn asked_to_open(name: &str, workflow: &str) -> Setup {
    let mut setup = Setup::with_workflow(name, workflow);
    setup.calls(&[passed_with_evidence()]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("asks", |rows| rows.len() == 1);
    setup.gone("priory-1");
    setup
}

/// A workflow whose one step runs `command` and routes `found`, `running`, `ok` and `failed`.
pub(crate) fn run_step(command: &str, timeout: &str) -> String {
    format!(
        r#"
start = "poll"

[[steps]]
id = "poll"
decides = "code"
action = "run"
run = {command:?}
effect = "reversible"
{timeout}
next = {{ found = "done", running = "done", ok = "stop", failed = "stop" }}
"#
    )
}

/// Starts task 1 on a run step of `command` and returns once its action ended.
#[track_caller]
pub(crate) fn ran(name: &str, command: &str, timeout: &str) -> (Setup, Vec<Vec<String>>) {
    let mut setup = Setup::with_workflow(name, &run_step(command, timeout));
    setup.publish(&requested(42));
    setup.start();
    let actions = setup.until("actions", |rows| rows.len() == 1 && rows[0][4] != "running");
    (setup, actions)
}

/// Whether process `pid` is alive, not a zombie.
pub(crate) fn alive(pid: &str) -> bool {
    fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| {
        !stat
            .rsplit_once(')')
            .unwrap()
            .1
            .trim_start()
            .starts_with('Z')
    })
}

pub(crate) const APPROVE_THEN_POLISH: &str = r#"
start = "implement"

[[steps]]
id = "implement"
decides = "model"
agent = "implementer"
prompt = "Implement the issue."
effect = "reversible"
next = { passed = "approve-pr", failed = "stop" }

[[steps]]
id = "approve-pr"
decides = "human"
effect = "none"
approves = ["open-pr"]
options = ["open", "stop"]
next = { open = "polish", stop = "stop" }

[[steps]]
id = "polish"
decides = "model"
agent = "implementer"
prompt = "Polish the change."
effect = "reversible"
next = { passed = "open-pr" }

[[steps]]
id = "open-pr"
decides = "code"
action = "open-pr"
effect = "irreversible"
next = { opened = "done", failed = "stop" }
"#;

pub(crate) const AUTONOMOUS: &str = r#"
start = "implement"

[[steps]]
id = "implement"
decides = "model"
agent = "implementer"
prompt = "Implement the issue."
effect = "reversible"
next = { passed = "open-pr", failed = "stop" }

[[steps]]
id = "open-pr"
decides = "code"
action = "open-pr"
effect = "irreversible"
autonomous = "a draft for review, which a person merges"
next = { opened = "done", failed = "stop" }
"#;

impl Setup {
    /// Marks the trigger `staged`, so its tasks write nothing at an irreversible step.
    pub(crate) fn staged(&self) {
        let trigger = self.dir.join("factory/triggers/agent-label.toml");
        fs::write(trigger, format!("{TRIGGER}staged = true\n")).unwrap();
    }
}

pub(crate) const APPROVE_THEN_SHIP: &str = r#"
start = "implement"

[[steps]]
id = "implement"
decides = "model"
agent = "implementer"
prompt = "Implement the issue."
effect = "reversible"
next = { passed = "approve-pr", failed = "stop" }

[[steps]]
id = "approve-pr"
decides = "human"
effect = "none"
approves = ["ship"]
options = ["open", "stop"]
next = { open = "polish", stop = "stop" }

[[steps]]
id = "polish"
decides = "model"
agent = "implementer"
prompt = "Polish the change."
effect = "reversible"
next = { passed = "ship" }

[[steps]]
id = "ship"
decides = "model"
agent = "implementer"
prompt = "Ship it."
effect = "irreversible"
next = { passed = "done" }
"#;
