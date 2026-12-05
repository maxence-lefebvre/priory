use super::*;

pub(crate) const RELEASE_DAY: &str = "---\nname: release-day\ndescription: When releases go out.\n---\nReleases go out on Tuesdays.\n";
pub(crate) const GATE_COST: &str = "+++\nname = \"gate-cost\"\ndescription = \"How long the gate takes.\"\n+++\nThe gate takes about four minutes.\n";

impl Setup {
    /// Gives the factory two memories, `release-day` and `gate-cost`.
    pub(crate) fn memories(&self) {
        let memories = self.dir.join("factory/memories");
        fs::create_dir_all(&memories).unwrap();
        fs::write(memories.join("release-day.md"), RELEASE_DAY).unwrap();
        fs::write(memories.join("gate-cost.md"), GATE_COST).unwrap();
    }
}

/// Writes `scorers/<name>.toml` into the setup's factory.
pub(crate) fn scorer(setup: &Setup, name: &str, toml: &str) {
    let factory = setup.dir.join("factory");
    fs::create_dir_all(factory.join("scorers")).unwrap();
    fs::write(factory.join(format!("scorers/{name}.toml")), toml).unwrap();
}

/// `priory score` on task 1, as rows of run, step, scorer, verdict and reason.
pub(crate) fn scores(setup: &Setup, args: &[&str]) -> Vec<[String; 5]> {
    let factory = setup.dir.join("factory");
    let mut all = vec!["score", factory.to_str().unwrap(), "1", "--json"];
    all.extend_from_slice(args);
    let output = setup.priory(&all);
    assert!(output.status.success(), "{output:?}");
    let shown: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    shown["scores"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| {
            ["run", "step", "scorer", "verdict", "reason"].map(|field| match &row[field] {
                serde_json::Value::String(text) => text.clone(),
                value => value.to_string(),
            })
        })
        .collect()
}

pub(crate) fn scored_records(setup: &Setup) -> Vec<serde_json::Value> {
    setup
        .trace()
        .into_iter()
        .filter(|record| record["type"] == "factory.run.scored")
        .collect()
}

/// Task 1 runs `plan` to `ready`, then `implement` to `passed`.
pub(crate) fn scored_task(name: &str) -> Setup {
    let mut setup = Setup::with_workflow(name, STEPS);
    setup.calls(&[result("ready"), result("passed")]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "done")
    });
    setup
}

/// Makes the decision model answer `intent` and `noop` to the two questions, with `usage`.
pub(crate) fn answers(setup: &Setup, intent: &str, noop: &str, usage: bool) {
    let mut answer = json!({
        "model": "jev-1.14.0",
        "answers": {
            "intent": { "type": "choice", "choice": intent, "probabilities": { intent: 0.9 } },
            "noop-1": { "type": "choice", "choice": noop, "probabilities": { noop: 0.9 } },
        },
    });
    if usage {
        answer["usage"] = json!({ "input_tokens": 300 });
    }
    fs::write(setup.dir.join("factory/answers.json"), answer.to_string()).unwrap();
}

pub(crate) const KIT_SKILL: &str =
    "---\nname: kit-notes\ndescription: Takes notes the kit's way.\n---\nOne line per note.\n";
pub(crate) const KIT_FACT: &str =
    "---\nname: kit-fact\ndescription: What the kit knows.\n---\nThe kit lives in git.\n";

impl Setup {
    /// A kit repository, `kit.git`, with a skill, instructions in `claude/CLAUDE.md`, a memory and a
    /// skill named like the factory's own, and a `[kit]` that fetches it every second. Returns the
    /// commit.
    pub(crate) fn kit_repo(&self) -> String {
        let work = self.dir.join("kit-work");
        for (path, content) in [
            ("skills/kit-notes/SKILL.md", KIT_SKILL),
            (
                "skills/release-notes/SKILL.md",
                "---\nname: release-notes\ndescription: The kit's own notes.\n---\nKit.\n",
            ),
            ("claude/CLAUDE.md", "The kit says: run the gate.\n"),
            ("memories/kit-fact.md", KIT_FACT),
        ] {
            let file = work.join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, content).unwrap();
        }
        assert!(
            git(&work)
                .args(["init", "-q", "-b", "main"])
                .status()
                .unwrap()
                .success()
        );
        let commit = self.kit_commit("kit");
        let bare = self.dir.join("kit.git");
        assert!(
            git(&self.dir)
                .args(["clone", "-q", "--bare"])
                .arg(&work)
                .arg(&bare)
                .status()
                .unwrap()
                .success()
        );
        fs::write(
            self.dir.join("factory/factory.toml"),
            format!(
                "name = \"demo\"\n\n[kit]\nrepo = \"{}\"\nref = \"main\"\ninstructions = \"claude/CLAUDE.md\"\nevery = \"1s\"\n",
                bare.display()
            ),
        )
        .unwrap();
        commit
    }

    /// Commits every change in the kit's work folder with `message`, and returns the commit.
    pub(crate) fn kit_commit(&self, message: &str) -> String {
        let work = self.dir.join("kit-work");
        for args in [
            &["add", "-A"][..],
            &[
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "commit",
                "-qm",
                message,
            ],
        ] {
            assert!(git(&work).args(args).status().unwrap().success());
        }
        let head = git(&work).args(["rev-parse", "HEAD"]).output().unwrap();
        String::from_utf8(head.stdout).unwrap().trim().to_owned()
    }

    /// Commits a change to the kit's instructions and pushes it to `kit.git`; returns the commit.
    pub(crate) fn kit_push(&self, instructions: &str) -> String {
        let work = self.dir.join("kit-work");
        fs::write(work.join("claude/CLAUDE.md"), instructions).unwrap();
        let commit = self.kit_commit("change");
        assert!(
            git(&work)
                .arg("push")
                .arg("-q")
                .arg(self.dir.join("kit.git"))
                .arg("main")
                .status()
                .unwrap()
                .success()
        );
        commit
    }

    /// Waits until the daemon gives its runs the kit commit `commit`.
    pub(crate) fn until_kit(&self, commit: &str) {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            let current: Option<String> = rusqlite::Connection::open(self.dir.join("priory.db"))
                .and_then(|db| db.query_row("SELECT kit_commit FROM kit", [], |row| row.get(0)))
                .ok()
                .flatten();
            if current.as_deref() == Some(commit) {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "the kit is at {current:?}, not {commit}\ndaemon: {}",
                fs::read_to_string(self.dir.join("daemon.log")).unwrap_or_default()
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// The kit's line on the desk, if any.
    pub(crate) fn kit_banner(&self) -> Option<String> {
        let output = self.priory(&["desk"]);
        assert!(output.status.success());
        String::from_utf8(output.stdout)
            .unwrap()
            .lines()
            .find(|line| line.contains("the kit"))
            .map(str::to_owned)
    }

    /// Polls the desk until `done` holds for the kit's line, and returns it.
    pub(crate) fn until_kit_banner(&self, done: impl Fn(Option<&str>) -> bool) -> Option<String> {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            let banner = self.kit_banner();
            if done(banner.as_deref()) {
                return banner;
            }
            assert!(
                Instant::now() < deadline,
                "timed out on the kit's banner: {banner:?}\ndaemon: {}",
                fs::read_to_string(self.dir.join("daemon.log")).unwrap_or_default()
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

/// Writes a `command` scorer `name` and its script `scripts/<name>.sh` into the setup's factory.
pub(crate) fn command_scorer(setup: &Setup, name: &str, timeout: &str, script: &str) {
    use std::os::unix::fs::PermissionsExt;
    let toml = format!(
        "description = \"{name}\"\non = \"diff\"\nkind = \"command\"\nrun = \"scripts/{name}.sh\"\ntimeout = \"{timeout}\"\n"
    );
    scorer(setup, name, &toml);
    let path = setup.dir.join(format!("factory/scripts/{name}.sh"));
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, script).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
}

/// Task 1 runs `plan`, whose result names a commit of `a.txt`, then `implement`, whose result names
/// none, then `b.txt` lands on its branch. Returns the setup and the plan's commit.
pub(crate) fn committed_task(name: &str) -> (Setup, String) {
    committed_task_saying(name, "ready it")
}

/// As `committed_task`, with `summary` as the summary of the plan's result.
pub(crate) fn committed_task_saying(name: &str, summary: &str) -> (Setup, String) {
    let mut setup = Setup::with_workflow(name, STEPS);
    setup.hold("hold-call");
    setup.publish(&requested(42));
    setup.start();
    setup.until("runs", |rows| rows.len() == 1);
    let planned = setup.commit(1, "a.txt");
    let ready = json!({ "name": "result", "arguments": { "outcome": "ready", "summary": summary, "commit": planned } });
    setup.calls(&[ready, result("passed")]);
    setup.release("hold-call");
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "done")
    });
    setup.commit(1, "b.txt");
    (setup, planned)
}

/// Writes the judge scorer `asked` into the setup's factory: model `opus`, a prompt, and ten
/// labeled cases, five `pass` then five `fail`, with `agreement` as its least share.
pub(crate) fn judge_scorer(setup: &Setup, agreement: &str) {
    scorer(
        setup,
        "asked",
        &format!(
            "description = \"Does what was asked.\"\non = \"diff\"\nkind = \"judge\"\nmodel = \"opus\"\nprompt = \"asked.md\"\nevaluation = \"asked.eval.toml\"\nagreement = {agreement}\n"
        ),
    );
    let folder = setup.dir.join("factory/scorers");
    fs::write(
        folder.join("asked.md"),
        "Does the change do what the request asks, and nothing else?\n",
    )
    .unwrap();
    let cases: String = (0..10)
        .map(|n| {
            let verdict = if n < 5 { "pass" } else { "fail" };
            format!("[[cases]]\nname = \"c{n}\"\nrequest = \"Add a.txt.\"\nresult = {{ outcome = \"ready\", summary = \"Case {n}.\" }}\ndiff = \"+++ b/a.txt\"\nverdict = \"{verdict}\"\n")
        })
        .collect();
    fs::write(folder.join("asked.eval.toml"), cases).unwrap();
}

/// Queues the fake Claude's answers to the judge's calls, one call each.
pub(crate) fn judge_answers(setup: &Setup, answers: &[&str]) {
    let lines: String = answers
        .iter()
        .map(|answer| format!("{}\n", json!(answer)))
        .collect();
    fs::write(setup.dir.join("fake/handler"), lines).unwrap();
}

/// `priory score --calibrate asked` on the setup's factory, with `args`.
pub(crate) fn calibrate(setup: &Setup, args: &[&str]) -> Exit {
    let factory = setup.dir.join("factory");
    let mut all = vec!["score", factory.to_str().unwrap(), "--calibrate", "asked"];
    all.extend_from_slice(args);
    setup.priory(&all)
}

/// What the fake Claude read on stdin at each judge call.
pub(crate) fn judge_prompts(setup: &Setup) -> Vec<String> {
    fs::read_to_string(setup.dir.join("fake/handler.log"))
        .unwrap_or_default()
        .split("---\n")
        .filter(|prompt| !prompt.is_empty())
        .map(str::to_owned)
        .collect()
}

pub(crate) const AGREE_NINE: [&str; 10] = [
    "pass\nIt adds a.txt.",
    "pass\nIt adds a.txt.",
    "pass\nIt adds a.txt.",
    "pass\nIt adds a.txt.",
    "pass\nIt adds a.txt.",
    "fail\nIt adds more than asked.",
    "fail\nIt adds more than asked.",
    "fail\nIt adds more than asked.",
    "fail\nIt adds more than asked.",
    "pass\nIt adds a.txt.",
];

/// A workflow whose human step leads to an irreversible code step, which a replay must never run.
pub(crate) const REPLAYED: &str = r#"
start = "implement"

[[steps]]
id = "implement"
decides = "model"
agent = "implementer"
prompt = "Implement the issue."
effect = "reversible"
next = { passed = "approve", failed = "stop" }

[[steps]]
id = "approve"
decides = "human"
effect = "none"
options = ["approved", "rejected"]
next = { approved = "publish", rejected = "stop" }

[[steps]]
id = "publish"
decides = "code"
action = "open-pr"
effect = "irreversible"
autonomous = "it only opens a pull request"
next = { opened = "done", failed = "stop" }
"#;

/// A replayable case: the setup, its case folder and its start commit. The origin and this
/// machine's clone of `owner/repo` hold a commit newer than the start. The case records one gh
/// call, one answer and the tokens of its one model step, `input` of them input tokens. A `claude`
/// first on `PATH` logs where it starts, its environment and what two gh calls print, then runs
/// the fake.
pub(crate) fn replayable(name: &str, input: u64) -> (Setup, PathBuf, String) {
    let setup = Setup::with_workflow(name, REPLAYED);
    fs::write(
        setup.dir.join("factory/prices.toml"),
        "[haiku]\ninput = 1.0\noutput = 1.0\ncache_read = 1.0\ncache_write = 1.0\n\n[claude-fake-5]\ninput = 1.0\noutput = 1.0\ncache_read = 1.0\ncache_write = 1.0\n",
    )
    .unwrap();
    let (case, start) = replay_world(&setup, input);
    (setup, case, start)
}

/// The world `replayable` describes, around the setup's factory: the case folder and its start
/// commit.
pub(crate) fn replay_world(setup: &Setup, input: u64) -> (PathBuf, String) {
    let work = setup.dir.join("work");
    let start = setup.git(&work, &["rev-parse", "HEAD"]).trim().to_owned();
    let clone = setup.dir.join("home/repos/owner/repo");
    fs::create_dir_all(clone.parent().unwrap()).unwrap();
    let origin = setup.dir.join("origin/owner/repo.git");
    setup.git(
        &setup.dir,
        &[
            "clone",
            "-q",
            "--no-checkout",
            origin.to_str().unwrap(),
            clone.to_str().unwrap(),
        ],
    );
    fs::write(work.join("NEWER.md"), "newer\n").unwrap();
    setup.git(&work, &["add", "NEWER.md"]);
    setup.git(
        &work,
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit",
            "-qm",
            "newer",
        ],
    );
    setup.git(
        &work,
        &["push", "-q", origin.to_str().unwrap(), "HEAD:main"],
    );
    setup.git(&clone, &["fetch", "-q", "origin"]);

    let case = setup.dir.join("case");
    let files = [
        (
            "case.toml",
            format!(
                r#"workflow = "implement"
key = "github:owner/repo#42"
repo = "owner/repo"
start = "{start}"
ends_at = "publish"
partial = false
gaps = []

[request]
type = "factory.task.requested"
subject = "github:owner/repo#42"

[request.data]
key = "github:owner/repo#42"
source = "case"
trigger = "agent-label"
workflow = "implement"

[reference]
path = ["implement:passed", "approve:approved", "publish:opened"]
labels = []

[[spent]]
step = "implement"
model = "claude-fake-5"
minutes = 1
tokens = {{ input = {input}, output = 0, cache_read = 0, cache_write = 0 }}
"#
            ),
        ),
        (
            "gh/001.toml",
            "run = 1\nstep = \"implement\"\nargs = [\"issue\", \"view\", \"42\", \"--json\", \"title\"]\noutput = '{\"title\":\"Add a widget\"}'\n".to_owned(),
        ),
        (
            "answers.toml",
            "[[answers]]\nstep = \"approve\"\nanswer = \"approved\"\n".to_owned(),
        ),
    ];
    for (path, text) in files {
        let file = case.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }

    let fake = setup.dir.join("fake");
    let logs = fake.join("replay");
    fs::create_dir_all(&logs).unwrap();
    let wrapper = format!(
        "#!/bin/sh\nlog='{logs}'\n{{ git rev-parse HEAD; pwd; }} >> \"$log/where\"\nenv | cut -d= -f1 | sort > \"$log/env\"\nprintf '%s\\n' \"$PRIORY_FACTORY\" > \"$log/factory\"\n{{ gh issue view 42 --json title; echo \" exit $?\"; gh pr list; echo \" exit $?\"; }} > \"$log/gh\" 2>&1\nFAKE_DIR='{fake}' exec '{claude}' \"$@\"\n",
        logs = logs.display(),
        fake = fake.display(),
        claude = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fake/claude")
            .display(),
    );
    let bin = setup.dir.join("replay-bin");
    fs::create_dir_all(&bin).unwrap();
    fs::write(bin.join("claude"), wrapper).unwrap();
    fs::set_permissions(bin.join("claude"), fs::Permissions::from_mode(0o755)).unwrap();
    (case, start)
}

impl Setup {
    /// Runs `priory bench replay` on the factory and `case` with `args`, as a person with a GitHub
    /// token would, and waits up to two minutes for it.
    pub(crate) fn replay(&self, case: &Path, args: &[&str]) -> Exit {
        let factory = self.dir.join("factory");
        let mut all = vec!["replay", factory.to_str().unwrap(), case.to_str().unwrap()];
        all.extend_from_slice(args);
        self.bench(&all, Duration::from_secs(120))
    }

    /// Runs `priory bench` with `args`, as a person with a GitHub token would, with the replay's
    /// `claude` first on `PATH`, and waits up to `limit` for it.
    pub(crate) fn bench(&self, args: &[&str], limit: Duration) -> Exit {
        let mut child = self.start_bench(args);
        let deadline = Instant::now() + limit;
        while child.try_wait().unwrap().is_none() {
            if Instant::now() > deadline {
                let scratch = fs::read_dir(self.tmux.path())
                    .unwrap()
                    .flatten()
                    .map(|entry| entry.path())
                    .find(|path| path.to_string_lossy().contains("priory-replay-"));
                let log = scratch
                    .and_then(|scratch| fs::read_to_string(scratch.join("daemon.log")).ok())
                    .unwrap_or_default();
                let _ = child.kill();
                panic!(
                    "priory bench ran past {limit:?}: {:?}\n--- its daemon's log\n{log}",
                    child.wait_with_output()
                );
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        child.wait_with_output().unwrap()
    }

    /// Starts `priory bench` with `args`, as `bench` runs it, and returns without waiting.
    pub(crate) fn start_bench(&self, args: &[&str]) -> Child {
        // Not the shared fakes: a fake tmux or git finds the real one by dropping the first entry
        // of `PATH`, which the replay's own `bin` takes.
        let path = std::env::join_paths(
            std::iter::once(self.dir.join("replay-bin"))
                .chain(std::env::split_paths(&std::env::var_os("PATH").unwrap())),
        )
        .unwrap();
        self.command(env!("CARGO_BIN_EXE_priory"))
            .arg("bench")
            .args(args)
            .env("PATH", path)
            .env("TMPDIR", self.tmux.path())
            .env("GH_TOKEN", "a-person's-token")
            .env("PRIORY_FACTORY", self.dir.join("factory"))
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap()
    }

    /// What the replay's `claude` logged in `file`, one line each.
    pub(crate) fn replay_log(&self, file: &str) -> Vec<String> {
        fs::read_to_string(self.dir.join("fake/replay").join(file))
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }
}

/// The `factory.bench.compared` records of the setup's state, oldest first.
pub(crate) fn compared(setup: &Setup) -> Vec<serde_json::Value> {
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    let mut statement = db
        .prepare("SELECT event FROM trace WHERE type = 'factory.bench.compared' ORDER BY seq")
        .unwrap();
    statement
        .query_map([], |row| row.get::<_, String>(0))
        .unwrap()
        .map(|event| serde_json::from_str(&event.unwrap()).unwrap())
        .collect()
}
