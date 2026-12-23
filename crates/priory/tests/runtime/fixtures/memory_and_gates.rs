use super::*;

pub(crate) fn remember(name: &str, text: &str) -> serde_json::Value {
    json!({ "name": "remember", "arguments": {
        "name": name, "description": format!("What {name} says."), "text": text,
    } })
}

pub(crate) fn forget(name: &str) -> serde_json::Value {
    json!({ "name": "forget", "arguments": { "name": name } })
}

/// A `tools/call` of `params` for `Setup::mcp`.
pub(crate) fn mcp_call(params: serde_json::Value) -> serde_json::Value {
    json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": params })
}

/// The memories a launch got, each file's name and its text after the frontmatter; none without
/// `--add-dir`.
pub(crate) fn remembered(args: &[String]) -> Vec<(String, String)> {
    let Some(folder) = arg(args, "--add-dir") else {
        return Vec::new();
    };
    tree(Path::new(&folder))
        .into_iter()
        .map(|(name, bytes)| {
            let text = String::from_utf8(bytes).unwrap();
            let body = text.rsplit("---\n").next().unwrap().trim().to_owned();
            (name, body)
        })
        .collect()
}

impl Setup {
    /// Waits until the log holds `count` memory writes, which a runner publishes in a pass after
    /// its run's call, so a crash after this loses none.
    pub(crate) fn until_written(&self, count: usize) {
        let deadline = Instant::now() + Duration::from_secs(60);
        while self.on_log("priory.memory.written") < count {
            assert!(
                Instant::now() < deadline,
                "the log holds no {count} memory writes"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// `priory memories --all --json`: every memory candidate this runner read.
    pub(crate) fn candidates(&self) -> Vec<serde_json::Value> {
        let output = self.priory(&["memories", "--all", "--json"]);
        assert!(output.status.success(), "{output:?}");
        serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap()["candidates"]
            .as_array()
            .unwrap()
            .clone()
    }

    /// Waits until `done` holds for this runner's memory candidates, and returns them.
    pub(crate) fn until_candidates(
        &self,
        done: impl Fn(&[serde_json::Value]) -> bool,
    ) -> Vec<serde_json::Value> {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            let candidates = self.candidates();
            if done(&candidates) {
                return candidates;
            }
            assert!(
                Instant::now() < deadline,
                "timed out on the memory candidates: {candidates:?}\ndaemon: {}",
                fs::read_to_string(self.dir.join("daemon.log")).unwrap_or_default()
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// Accepts or drops candidate `id` on the factory's log, and waits until this runner read it.
    pub(crate) fn decide(&self, verb: &str, id: &str) {
        let factory = self.dir.join("factory");
        let decided = self.priory(&["memories", verb, factory.to_str().unwrap(), id]);
        assert!(decided.status.success(), "{decided:?}");
        let state = if verb == "accept" {
            "accepted"
        } else {
            "dropped"
        };
        self.until_candidates(|candidates| {
            candidates
                .iter()
                .any(|candidate| candidate["id"] == id && candidate["state"] == state)
        });
    }

    /// Answers this runner's ask 1 and returns the arguments of the launch that resumes its session.
    pub(crate) fn answer_and_relaunch(&self, run: usize) -> Vec<String> {
        let _ = fs::remove_file(self.dir.join("fake/args.log"));
        let answered = self.priory(&["answer", "1", "sqlite", "--revision", "1"]);
        assert!(answered.status.success(), "{answered:?}");
        self.claude_args(run)
    }

    /// The text of the `memory` tool's reply to the live run `run` for `name`, and whether it failed.
    pub(crate) fn recall(&self, run: usize, name: &str) -> (String, bool) {
        let session = self.rows("runs")[run][4].clone();
        let replies = self.mcp(
            &session,
            &[mcp_call(
                json!({ "name": "memory", "arguments": { "name": name } }),
            )],
        );
        reply(&replies[0])
    }
}

/// The id of the one candidate of `name` that holds `text`, or a tombstone when `text` is none.
pub(crate) fn candidate(
    candidates: &[serde_json::Value],
    name: &str,
    text: Option<&str>,
) -> String {
    let found: Vec<&serde_json::Value> = candidates
        .iter()
        .filter(|candidate| {
            candidate["name"] == name && candidate["text"].as_str().map(str::trim) == text
        })
        .collect();
    assert_eq!(found.len(), 1, "{candidates:?}");
    found[0]["id"].as_str().unwrap().to_owned()
}

pub(crate) const SCRIPTORIUM_FACT: &str = "---\nname: scriptorium-fact\ndescription: What the memories repository knows.\n---\nMemories live apart from skills.\n";

impl Setup {
    /// A memories repository, `scriptorium.git`, whose `memories` folder holds `kit-fact` and
    /// `gate-cost`, named like a kit memory and a factory memory, and `scriptorium-fact`; and a
    /// `[memories]` after the factory.toml there is, which fetches it every second. Returns the
    /// commit.
    pub(crate) fn memories_repo(&self) -> String {
        let work = self.dir.join("scriptorium-work");
        for (name, content) in [
            (
                "kit-fact",
                "---\nname: kit-fact\ndescription: What the kit knows.\n---\nThe scriptorium says otherwise.\n",
            ),
            (
                "gate-cost",
                "---\nname: gate-cost\ndescription: How long the gate takes.\n---\nAn hour.\n",
            ),
            ("scriptorium-fact", SCRIPTORIUM_FACT),
        ] {
            let file = work.join(format!("memories/{name}.md"));
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, content).unwrap();
        }
        self.git(&work, &["init", "-q", "-b", "main"]);
        let commit = self.scriptorium_commit("memories");
        let bare = self.dir.join("scriptorium.git");
        self.git(
            &self.dir,
            &[
                "clone",
                "-q",
                "--bare",
                work.to_str().unwrap(),
                bare.to_str().unwrap(),
            ],
        );
        let toml = self.dir.join("factory/factory.toml");
        let before = fs::read_to_string(&toml).unwrap_or_else(|_| "name = \"demo\"\n".into());
        fs::write(
            &toml,
            format!(
                "{before}\n[memories]\nrepo = \"{}\"\nref = \"main\"\nevery = \"1s\"\n",
                bare.display()
            ),
        )
        .unwrap();
        commit
    }

    /// Commits every change in the memories repository's work folder, and returns the commit.
    pub(crate) fn scriptorium_commit(&self, message: &str) -> String {
        let work = self.dir.join("scriptorium-work");
        self.git(&work, &["add", "-A"]);
        self.git(
            &work,
            &[
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "commit",
                "-qm",
                message,
            ],
        );
        self.git(&work, &["rev-parse", "HEAD"]).trim().to_owned()
    }

    /// Runs git in the memories repository's bare repository and returns its stdout, or none when
    /// it fails.
    pub(crate) fn scriptorium_git(&self, args: &[&str]) -> Option<String> {
        let output = git(&self.dir.join("scriptorium.git"))
            .args(args)
            .output()
            .unwrap();
        output
            .status
            .success()
            .then(|| String::from_utf8(output.stdout).unwrap())
    }

    /// Polls the desk until `done` holds for the memories repository's line, and returns it.
    pub(crate) fn until_memories_banner(
        &self,
        done: impl Fn(Option<&str>) -> bool,
    ) -> Option<String> {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            let output = self.priory(&["desk"]);
            assert!(output.status.success());
            let banner = String::from_utf8(output.stdout)
                .unwrap()
                .lines()
                .find(|line| line.contains("the memories repository"))
                .map(str::to_owned);
            if done(banner.as_deref()) {
                return banner;
            }
            assert!(
                Instant::now() < deadline,
                "timed out on the memories repository's banner: {banner:?}\ndaemon: {}",
                fs::read_to_string(self.dir.join("daemon.log")).unwrap_or_default()
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

/// Prices the fake's model at one dollar per input token and nothing else, so its turn n costs
/// 100 + n dollars.
pub(crate) const DOLLAR_A_TOKEN: &str =
    "[\"claude-fake-5\"]\ninput = 1000000.0\noutput = 0.0\ncache_read = 0.0\ncache_write = 0.0\n";

impl Setup {
    /// Sets `caps` in `factory.toml` and prices the fake's model at a dollar a token.
    pub(crate) fn caps(&self, caps: &str) {
        fs::write(
            self.dir.join("factory/factory.toml"),
            format!("name = \"demo\"\n\n{caps}"),
        )
        .unwrap();
        fs::write(self.dir.join("factory/prices.toml"), DOLLAR_A_TOKEN).unwrap();
    }

    /// `priory asks --json`'s open asks.
    pub(crate) fn open_asks(&self) -> Vec<serde_json::Value> {
        let output = self.priory(&["asks", "--json"]);
        assert!(output.status.success(), "{output:?}");
        let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        value["asks"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|ask| ask["answer"].is_null())
            .cloned()
            .collect()
    }
}

/// One model step whose run may spend `budget` dollars.
pub(crate) fn budgeted(budget: &str) -> String {
    format!(
        r#"
start = "implement"

[[steps]]
id = "implement"
decides = "model"
agent = "implementer"
prompt = "Implement the issue."
effect = "reversible"
budget = "{budget}"
next = {{ passed = "done", failed = "stop" }}
"#
    )
}

/// Each turn n of the fake `claude` costs (111 + 2n) * $0.0001 at this price.
pub(crate) const DEAR: &str =
    "[claude-fake-5]\ninput = 100.0\noutput = 100.0\ncache_read = 0.0\ncache_write = 0.0\n";

impl Setup {
    /// A task at a step with `budget`, priced by `prices`, whose turns take `calls`.
    pub(crate) fn spend(
        name: &str,
        budget: &str,
        prices: &str,
        calls: &[serde_json::Value],
    ) -> Self {
        Self::spend_held(name, budget, prices, calls, &[])
    }

    /// As `spend`, with the fake's `holds` in place before the daemon starts.
    pub(crate) fn spend_held(
        name: &str,
        budget: &str,
        prices: &str,
        calls: &[serde_json::Value],
        holds: &[&str],
    ) -> Self {
        let mut setup = Setup::with_workflow(name, &budgeted(budget));
        fs::write(setup.dir.join("factory/prices.toml"), prices).unwrap();
        setup.calls(calls);
        for hold in holds {
            setup.hold(hold);
        }
        setup.publish(&requested(42));
        setup.start();
        setup
    }

    /// Waits until task 1 is `state`, and returns its reason.
    pub(crate) fn until_task(&self, state: &str) -> String {
        self.until("tasks", |rows| {
            rows.first().is_some_and(|row| row[4] == state)
        })[0][7]
            .clone()
    }
}

/// The factory's triage decision model: the fake `decision`, reading the key from
/// `TYPESAFE_API_KEY`, with ten labeled cases beside it.
pub(crate) const DECISIONS: &str = "name = \"demo\"\n\n[decisions.triage]\nrun = \"decision\"\nkey_env = \"TYPESAFE_API_KEY\"\nevaluation = \"triage.eval.toml\"\ntimeout = \"10s\"\n";

/// Ten feedback items a person sorted: four thanks, three renames and three questions.
pub(crate) fn triage_cases() -> String {
    let cases = [
        ("thanks-1", "Thanks, looks good.", "nothing-to-do"),
        ("thanks-2", "Thanks for the fix.", "nothing-to-do"),
        ("thanks-3", "Thanks, nice work.", "nothing-to-do"),
        ("thanks-4", "Thanks!", "nothing-to-do"),
        ("rename-1", "Rename this variable.", "trivial"),
        ("rename-2", "Rename the flag.", "trivial"),
        ("rename-3", "Rename the test.", "trivial"),
        ("question-1", "Should we drop the cache?", "persons-call"),
        ("question-2", "Should we split this?", "persons-call"),
        ("question-3", "Should we ship it now?", "persons-call"),
    ];
    cases
        .iter()
        .map(|(name, body, label)| {
            format!("[[cases]]\nname = \"{name}\"\nbody = \"{body}\"\nlabel = \"{label}\"\n\n")
        })
        .collect()
}

pub(crate) const KEY: (&str, &str) = ("TYPESAFE_API_KEY", "test-key");

impl Setup {
    /// Gives the factory the triage decision model, answering by `answers`.
    pub(crate) fn decides(&self, answers: &str) {
        let factory = self.dir.join("factory");
        fs::write(factory.join("factory.toml"), DECISIONS).unwrap();
        fs::write(factory.join("triage.eval.toml"), triage_cases()).unwrap();
        fs::write(factory.join("answers.tsv"), answers).unwrap();
    }

    /// Runs `priory calibrate triage` on the factory with the key set.
    pub(crate) fn calibrate(&self) -> Exit {
        self.command(env!("CARGO_BIN_EXE_priory"))
            .env(KEY.0, KEY.1)
            .args(["calibrate", "triage"])
            .arg(self.dir.join("factory"))
            .output()
            .unwrap()
    }

    /// The `factory.decision.answered` records.
    pub(crate) fn decided(&self) -> Vec<serde_json::Value> {
        self.trace()
            .into_iter()
            .filter(|record| record["type"] == "factory.decision.answered")
            .map(|record| record["data"].clone())
            .collect()
    }

    /// Polls until the trace holds `count` `factory.decision.answered` records, and returns them.
    pub(crate) fn until_decided(&self, count: usize) -> Vec<serde_json::Value> {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let decided = self.decided();
            if decided.len() >= count {
                return decided;
            }
            assert!(Instant::now() < deadline, "{decided:?}");
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

pub(crate) const GATED_STEP: &str = r#"
start = "implement"

[[steps]]
id = "implement"
decides = "model"
agent = "implementer"
prompt = "Implement the issue."
effect = "reversible"
next = { passed = "done", failed = "stop" }
gate = { passed = ["check"] }
"#;

/// How the step `implement` of `GATED_STEP` ends, as a prompt's last line.
pub(crate) const IMPLEMENT_ENDING: &str = "End this step by calling the result tool of the priory MCP server with one of these outcomes: failed, passed.";

/// Task 1 at a step whose `passed` the scorer `check` gates, which runs `script`. Its agent
/// commits `a.txt`, then sends `passed` with that commit at each of `turns` turns. Returns the
/// setup and the commit.
pub(crate) fn gated_step(name: &str, script: &str, turns: usize) -> (Setup, String) {
    let mut setup = Setup::with_workflow(name, GATED_STEP);
    command_scorer(&setup, "check", "1m", script);
    setup.hold("hold-call");
    setup.publish(&requested(42));
    setup.start();
    setup.until("runs", |rows| rows.len() == 1);
    let commit = setup.commit(1, "a.txt");
    let passed = json!({ "name": "result", "arguments": {
        "outcome": "passed", "summary": "Adds a.txt.", "commit": commit
    } });
    setup.calls(&vec![passed; turns]);
    setup.release("hold-call");
    (setup, commit)
}

/// The number of stored results.
pub(crate) fn results(setup: &Setup) -> i64 {
    rusqlite::Connection::open(setup.dir.join("priory.db"))
        .unwrap()
        .query_row("SELECT count(*) FROM results", [], |row| row.get(0))
        .unwrap()
}

/// The verdict, reason and gated outcome of each `factory.run.scored` record.
pub(crate) fn gate_scores(setup: &Setup) -> Vec<[serde_json::Value; 4]> {
    scored_records(setup)
        .iter()
        .map(|record| {
            let data = &record["data"];
            [
                data["scorer"].clone(),
                data["verdict"].clone(),
                data["reason"].clone(),
                data["gate"].clone(),
            ]
        })
        .collect()
}

/// Task 1 at `GATED_STEP` gated by the judge `asked` with no calibration, holding outcome passed
/// on the one ask that names the judge. `factory` is the factory's `factory.toml`.
pub(crate) fn held_by_an_uncalibrated_judge(
    name: &str,
    factory: &str,
) -> (Setup, serde_json::Value) {
    let mut setup = Setup::with_workflow(name, &GATED_STEP.replace("check", "asked"));
    judge_scorer(&setup, "0.8");
    fs::write(setup.dir.join("factory/factory.toml"), factory).unwrap();
    setup.hold("hold-call");
    setup.publish(&requested(42));
    setup.start();
    setup.until("runs", |rows| rows.len() == 1);
    let commit = setup.commit(1, "a.txt");
    setup.calls(&[json!({ "name": "result", "arguments": {
        "outcome": "passed", "summary": "Adds a.txt.", "commit": commit
    } })]);
    setup.release("hold-call");
    let deadline = Instant::now() + Duration::from_secs(60);
    let ask = loop {
        let asks = asks_json(&setup);
        if let Some(ask) = asks["asks"].as_array().and_then(|asks| asks.first()) {
            break ask.clone();
        }
        assert!(Instant::now() < deadline, "no ask: {asks}");
        std::thread::sleep(Duration::from_millis(50));
    };
    (setup, ask)
}

pub(crate) const CRITICIZED: &str = r#"
start = "plan"

[[steps]]
id = "plan"
decides = "model"
agent = "implementer"
prompt = "Plan the change. Grade it red, yellow or green."
effect = "reversible"
next = { red = "approve", yellow = "implement", green = "implement" }

[[steps]]
id = "approve"
decides = "human"
effect = "none"
options = ["approved", "rejected"]
next = { approved = "implement", rejected = "stop" }

[[steps]]
id = "implement"
decides = "model"
agent = "implementer"
prompt = "Implement the plan."
effect = "reversible"
next = { passed = "done", failed = "stop" }
"#;

/// The judge `asked` on `result` as the factory's critic, calibrated, with `answers` queued after
/// its calibration's.
pub(crate) fn critic(setup: &Setup, answers: &[&str]) {
    judge_scorer(setup, "0.8");
    let file = setup.dir.join("factory/scorers/asked.toml");
    let toml = fs::read_to_string(&file).unwrap();
    fs::write(&file, toml.replace("on = \"diff\"", "on = \"result\"")).unwrap();
    fs::write(
        setup.dir.join("factory/factory.toml"),
        "name = \"demo\"\ncritic = \"asked\"\n",
    )
    .unwrap();
    let mut queued = AGREE_NINE.to_vec();
    queued.extend_from_slice(answers);
    judge_answers(setup, &queued);
    assert!(calibrate(setup, &["--budget", "1"]).status.success());
}

pub(crate) fn graded(outcome: &str) -> serde_json::Value {
    json!({ "name": "result", "arguments": { "outcome": outcome, "summary": "Plan: add a flag" } })
}

pub(crate) const LESSON_TESTS: &str = "---\nname: lesson-tests\ndescription: What a person rejected at approve-pr before.\nstep: implement/approve-pr\n---\nEvery pull request needs a test.\n";

/// The judge `asked` on `result` as the factory's pre-review, calibrated, with `answers` queued
/// after its calibration's, and `memory` as the factory's one memory.
pub(crate) fn pre_review(setup: &Setup, memory: &str, answers: &[&str]) {
    judge_scorer(setup, "0.8");
    let file = setup.dir.join("factory/scorers/asked.toml");
    let toml = fs::read_to_string(&file).unwrap();
    fs::write(&file, toml.replace("on = \"diff\"", "on = \"result\"")).unwrap();
    fs::write(
        setup.dir.join("factory/factory.toml"),
        "name = \"demo\"\npre_review = \"asked\"\n",
    )
    .unwrap();
    let memories = setup.dir.join("factory/memories");
    fs::create_dir_all(&memories).unwrap();
    let name = memory
        .split("name: ")
        .nth(1)
        .unwrap()
        .lines()
        .next()
        .unwrap();
    fs::write(memories.join(format!("{name}.md")), memory).unwrap();
    let mut queued = AGREE_NINE.to_vec();
    queued.extend_from_slice(answers);
    judge_answers(setup, &queued);
    assert!(calibrate(setup, &["--budget", "1"]).status.success());
}

/// A command running in a pane of a setup's tmux server, which writes its output to `dir`.
pub(crate) struct Pane {
    dir: PathBuf,
}

impl Pane {
    /// Waits for the command to exit, and returns its exit code and output.
    pub(crate) fn output(self) -> Exit {
        use std::os::unix::process::ExitStatusExt;
        let code = self.dir.join("code");
        let deadline = Instant::now() + Duration::from_secs(120);
        while !code.exists() {
            assert!(
                Instant::now() < deadline,
                "the command in {code:?} never exited"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
        let code: i32 = fs::read_to_string(code).unwrap().trim().parse().unwrap();
        Exit {
            status: std::process::ExitStatus::from_raw(code << 8),
            stdout: fs::read(self.dir.join("out")).unwrap(),
            stderr: fs::read(self.dir.join("err")).unwrap(),
        }
    }
}

/// `text` quoted for a POSIX shell.
fn quoted(text: &std::ffi::OsStr) -> String {
    format!("'{}'", text.to_string_lossy().replace('\'', r"'\''"))
}

impl Setup {
    /// Starts `command` in a new pane of this setup's tmux server whose `PRIORY_SESSION` is
    /// `session`, as a process of that run's own pane runs, since the daemon reads a run's session
    /// only from a pane of its tmux server.
    pub(crate) fn in_pane(&self, session: &str, command: &Command) -> Pane {
        static PANES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = PANES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = self.dir.join(format!("pane-{n}"));
        fs::create_dir_all(&dir).unwrap();
        let mut unset = Vec::new();
        let mut set = Vec::new();
        for (name, value) in command.get_envs() {
            match value {
                Some(value) => {
                    let mut pair = name.to_owned();
                    pair.push("=");
                    pair.push(value);
                    set.push(quoted(&pair));
                }
                // The command inherits the pane's session, as a run's own process does.
                None if name == "PRIORY_SESSION" => {}
                None => unset.extend(["-u".to_owned(), quoted(name)]),
            }
        }
        let run = std::iter::once("env".to_owned())
            .chain(unset)
            .chain(set)
            .chain(std::iter::once(quoted(command.get_program())))
            .chain(command.get_args().map(quoted))
            .collect::<Vec<_>>()
            .join(" ");
        let cwd = command
            .get_current_dir()
            .map_or_else(|| std::env::current_dir().unwrap(), Path::to_path_buf);
        let at = |file: &str| quoted(dir.join(file).as_os_str());
        let script = format!(
            "cd {} && {run} >{} 2>{}; echo $? >{} && mv {} {}",
            quoted(cwd.as_os_str()),
            at("out"),
            at("err"),
            at("code.part"),
            at("code.part"),
            at("code"),
        );
        let name = format!("pane-{n}");
        let pane = format!("PRIORY_SESSION={session}");
        // A server whose last session just ended exits under a new client: the next one starts
        // a server on the same socket, which the daemon reads.
        let started = (0..5).any(|_| {
            self.tmux(&["new-session", "-d", "-s", &name, "-e", &pane, &script])
                .status
                .success()
        });
        assert!(started, "tmux never started the pane {name}");
        Pane { dir }
    }
}
