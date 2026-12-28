use super::*;

/// A token in the person's own MCP server definitions, which no argument, log or reason may hold.
pub(crate) const TOKEN: &str = "sntrys_s3cret-token";

/// The `--mcp-config` the fake `claude` got at its latest launch, read from its file.
pub(crate) fn claude_mcp(setup: &Setup) -> (Vec<String>, PathBuf, serde_json::Value) {
    let args = launched(setup);
    let file = PathBuf::from(&args.windows(2).find(|w| w[0] == "--mcp-config").unwrap()[1]);
    let config = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
    (args, file, config)
}

pub(crate) const CODEX: &str = "+++\ndescription = \"Reviews one change.\"\nharness = \"codex\"\nmodel = \"gpt-6-astra\"\neffort = \"low\"\n+++\nYou review one change.\n";

/// The `-c` overrides the fake `codex` got at its latest launch, merged into one table.
pub(crate) fn codex_config(setup: &Setup) -> serde_json::Value {
    serde_json::from_str(&fs::read_to_string(setup.dir.join("fake/codex-config.json")).unwrap())
        .unwrap()
}

pub(crate) fn codex_args(setup: &Setup) -> Vec<String> {
    fs::read_to_string(setup.dir.join("fake/codex-args.log"))
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect()
}

/// The agent-label trigger with an intent and one no-op case.
pub(crate) const INTENT: &str = "intent = \"Fix each labeled bug with a reviewed pull request.\"\nnoop = [\"The issue is a question, not a bug.\"]\n";

pub(crate) fn compact(focus: &str) -> serde_json::Value {
    json!({ "name": "compact", "arguments": { "focus": focus } })
}

impl Setup {
    /// Makes every git, gh and tmux command time out after 5 seconds, so a hung press ends soon.
    pub(crate) fn bound_commands(&self) {
        fs::write(
            self.dir.join("factory/factory.toml"),
            "name = \"demo\"\ncommand_timeout = \"5s\"\n",
        )
        .unwrap();
        self.cloned();
    }

    /// Sets the implementer's `compactAt`, and the context size the fake reports on each turn.
    pub(crate) fn compact_at(&self, tokens: u64, contexts: &[u64]) {
        let agent = AGENT.replace(
            "effort = \"low\"\n",
            &format!("effort = \"low\"\ncompactAt = {tokens}\n"),
        );
        fs::write(self.dir.join("factory/agents/implementer/agent.md"), agent).unwrap();
        self.contexts(contexts);
    }

    pub(crate) fn contexts(&self, contexts: &[u64]) {
        let lines: String = contexts
            .iter()
            .map(|context| format!("{context}\n"))
            .collect();
        fs::write(self.dir.join("fake/context"), lines).unwrap();
    }

    pub(crate) fn compactions(&self) -> usize {
        self.typed()
            .iter()
            .filter(|prompt| prompt.starts_with("/compact"))
            .count()
    }
}

/// How many Enters the fake `claude` lost.
pub(crate) fn dropped(setup: &Setup) -> usize {
    fs::read_to_string(setup.dir.join("fake/dropped.log"))
        .unwrap_or_default()
        .lines()
        .count()
}

/// Puts the live pane of tmux session `tmux` in a scope of `priory-agents.slice` that holds `gb` GB
/// of anonymous memory, beside 8 GB of file cache that `memory.current` also counts.
pub(crate) fn scoped(setup: &Setup, tmux: &str, gb: u64) {
    let listed = setup.tmux(&[
        "list-panes",
        "-s",
        "-t",
        &format!("={tmux}:"),
        "-F",
        "#{pane_pid}",
    ]);
    let pid = String::from_utf8(listed.stdout).unwrap();
    let pid = pid
        .lines()
        .next()
        .expect("the run has a pane")
        .trim()
        .to_owned();
    let scope = "user.slice/user-1000.slice/user@1000.service/priory.slice/priory-agents.slice/run-r1.scope";
    let dir = setup.dir.join("cgroup").join(scope);
    fs::create_dir_all(&dir).unwrap();
    write_atomic(
        &dir.join("memory.current"),
        &format!("{}\n", (gb + 8) << 30),
    );
    write_atomic(
        &dir.join("memory.stat"),
        &format!("anon {}\nfile {}\nshmem 0\n", gb << 30, 8u64 << 30),
    );
    fs::create_dir_all(setup.dir.join("proc").join(&pid)).unwrap();
    write_atomic(
        &setup.dir.join("proc").join(&pid).join("cgroup"),
        &format!("0::/{scope}\n"),
    );
}

/// Whether process `pid` has exited. An init that reaps late, as in some containers, leaves a dead
/// process a zombie for a while. Without `/proc`, a zombie counts as alive.
pub(crate) fn exited(pid: &str) -> bool {
    if !Path::new("/proc/self/stat").exists() {
        let alive = harness::command("kill").args(["-0", pid]).output().unwrap();
        return !alive.status.success();
    }
    fs::read_to_string(format!("/proc/{pid}/stat")).map_or(true, |stat| {
        stat.rsplit_once(") ")
            .is_some_and(|(_, rest)| rest.starts_with(['Z', 'X']))
    })
}

pub(crate) const SWEEPER: &str = r#"name = "demo"

[sweep]
after = "1s"
agent = "sweeper"
repo = "owner/repo"
scripts = [{ run = "echo nothing to free", when = "disk" }]
"#;

/// A factory with a sweeper agent, short of disk, and one task waiting for room.
pub(crate) fn stalled_with_sweeper(name: &str) -> Setup {
    let setup = Setup::new(name);
    fs::write(setup.dir.join("factory/factory.toml"), SWEEPER).unwrap();
    let agent = setup.dir.join("factory/agents/sweeper/agent.md");
    fs::create_dir_all(agent.parent().unwrap()).unwrap();
    fs::write(
        agent,
        "+++\ndescription = \"Frees room.\"\nharness = \"claude-code\"\n+++\nYou free room.\n",
    )
    .unwrap();
    setup.disk(10);
    setup.publish(&requested(42));
    setup
}

/// The rows of `priory tasks` as id, state, band and place in the queue, in the order it lists them.
pub(crate) fn queue(setup: &Setup) -> Vec<[String; 4]> {
    setup
        .rows("tasks")
        .into_iter()
        .map(|row| {
            [
                row[0].clone(),
                row[4].clone(),
                row[5].clone(),
                row[8].clone(),
            ]
        })
        .collect()
}

pub(crate) fn moved(setup: &Setup, args: &[&str]) {
    let output = setup.priory(&[&["move"], args].concat());
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// Routes what is pending without starting runs, so a test can order the tasks first.
pub(crate) fn route(setup: &Setup) {
    let factory = setup.dir.join("factory");
    let output = setup.priory(&["daemon", factory.to_str().unwrap(), "--once"]);
    assert!(output.status.success(), "{output:?}");
}

pub(crate) fn requested_lane(issue: u64, lane: &str) -> Message {
    let mut message = requested(issue);
    message.data["lane"] = json!(lane);
    message
}

pub(crate) const MONDAY_10: &str = "2026-11-23T10:00:00Z";

/// A setup whose lane `a/x` runs at most one task on weekdays from 08:00 to 18:00, with `outside`
/// added to its table, and whose daemon starts at `now` in UTC.
pub(crate) fn windowed(name: &str, outside: &str) -> Setup {
    let setup = Setup::new(name);
    let lanes = format!(
        "[lane.\"a/x\"]\nmax_running = 1\n{outside}when = {{ days = [\"mon\", \"tue\", \"wed\", \"thu\", \"fri\"], hours = \"08:00-18:00\" }}\n"
    );
    fs::write(setup.dir.join("factory/lanes.toml"), lanes).unwrap();
    setup
}

pub(crate) fn start_at(setup: &mut Setup, now: &str) {
    let exe = Path::new(env!("CARGO_BIN_EXE_priory"));
    setup.start_with(exe, &[("PRIORY_NOW", now), ("TZ", "UTC")]);
}

/// The states of `count` tasks of the lane once one of them carries `reason`, or once all run.
pub(crate) fn in_lane(
    setup: &mut Setup,
    count: usize,
    now: &str,
    reason: Option<&str>,
) -> Vec<String> {
    setup.hold("hold-stop");
    setup.calls(&vec![result("passed"); count]);
    for issue in 42..42 + count as u64 {
        setup.publish(&requested_lane(issue, "a/x"));
    }
    start_at(setup, now);
    let tasks = setup.until("tasks", |rows| match reason {
        // A start whose worktree is being made counts at once, and runs a pass or two later.
        Some(reason) => {
            rows.iter().any(|row| row[7] == reason)
                && !rows.iter().any(|row| row[7] == "makes its worktree")
        }
        None => with(rows, 4, "running") == count,
    });
    let states = tasks
        .iter()
        .map(|row| format!("{} {}", row[0], row[4]))
        .collect();
    setup.release("hold-stop");
    setup.until("tasks", |rows| with(rows, 4, "done") == count);
    states
}

/// The state revision once the daemon has left it unchanged for over two ticks. A person's write
/// applies between a tick's phases, and the next tick may write again about a second later, so a
/// window of one tick can close just before that write on a loaded machine.
pub(crate) fn settled(setup: &Setup) -> i64 {
    let deadline = Instant::now() + Duration::from_secs(60);
    let mut read = revision(setup);
    loop {
        std::thread::sleep(Duration::from_millis(2100));
        let again = revision(setup);
        if again == read {
            return read;
        }
        assert!(
            Instant::now() < deadline,
            "the revision never settled: {again}\ndaemon: {}",
            fs::read_to_string(setup.dir.join("daemon.log")).unwrap_or_default()
        );
        read = again;
    }
}

/// The state revision `priory queue --json` carries.
pub(crate) fn revision(setup: &Setup) -> i64 {
    let queue: serde_json::Value =
        serde_json::from_slice(&setup.priory(&["queue", "--json"]).stdout).unwrap();
    queue["revision"].as_i64().unwrap()
}

/// A `review` workflow whose one step runs the reviewer, which declares the default 4 GB.
pub(crate) fn with_review(setup: &Setup, implementer_memory: &str) {
    let review = WORKFLOW.replace("agent = \"implementer\"", "agent = \"reviewer\"");
    fs::write(setup.dir.join("factory/workflows/review.toml"), review).unwrap();
    let agent = AGENT.replacen(
        "+++\n",
        &format!("+++\nmemory = \"{implementer_memory}\"\n"),
        1,
    );
    fs::write(setup.dir.join("factory/agents/implementer/agent.md"), agent).unwrap();
}

pub(crate) fn review_requested(issue: u64) -> Message {
    let mut message = requested(issue);
    message.data["workflow"] = json!("review");
    message
}

/// The lines the fake `name` logged under `fake/`, one per call.
pub(crate) fn fake_log(setup: &Setup, name: &str) -> Vec<String> {
    fs::read_to_string(setup.dir.join("fake").join(name))
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

/// Writes the slice's cgroup files that the fake `systemctl show` leads to.
pub(crate) fn slice_file(setup: &Setup, file: &str, text: &str) {
    let dir = setup.dir.join("cgroup/priory-agents.slice");
    fs::create_dir_all(&dir).unwrap();
    write_atomic(&dir.join(file), text);
}

/// Waits until `setup`'s fake systemctl got `calls` calls.
pub(crate) fn capped(setup: &Setup, calls: usize) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while fake_log(setup, "systemctl.log").len() < calls {
        assert!(Instant::now() < deadline, "the slice was not capped");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Claude Code 2.1.331 at its prompt, as a run whose hook came late showed it.
pub(crate) const READY_PROMPT: &str = "Claude Code v2.1.331
────────────────────────────────────────
❯ Try \"how does main.rs work?\"
────────────────────────────────────────
  auto mode on (shift+tab to cycle)
";

/// The slice's counters before a run, then those after its quota held it back to 12 %, under
/// `quota`.
pub(crate) fn throttle(setup: &Setup, quota: &str) {
    // `show` runs at the daemon's start, at its first sweep, then for the run's first counters.
    let deadline = Instant::now() + Duration::from_secs(30);
    while fake_log(setup, "shown.log").len() < 3 {
        assert!(Instant::now() < deadline, "the counters were never read");
        std::thread::sleep(Duration::from_millis(20));
    }
    std::thread::sleep(Duration::from_secs(1));
    slice_file(setup, "cpu.max", quota);
    slice_file(
        setup,
        "cpu.stat",
        "usage_usec 1012000\nnr_throttled 600\nthrottled_usec 9088000\n",
    );
}

/// The reason a run that never reports `SessionStart` and shows `screen` blocks its task with, in a
/// slice throttled under `quota`, if any.
pub(crate) fn late(setup: &mut Setup, screen: &str, quota: Option<&str>) -> String {
    setup.publish(&requested(42));
    fs::write(setup.dir.join("fake/silent"), screen).unwrap();
    slice_file(
        setup,
        "cpu.stat",
        "usage_usec 1000000\nnr_throttled 500\nthrottled_usec 9000000\n",
    );
    setup.start();
    setup.until("runs", |rows| rows.len() == 1);
    if let Some(quota) = quota {
        throttle(setup, quota);
    }
    let tasks = setup.within(75, "tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "blocked")
    });
    tasks[0][7].clone()
}

pub(crate) const THROTTLING: &str = "priory-agents.slice was throttled: its quota kept back 88% of the CPU its agents wanted since the run started, under CPUQuota=90%";

/// Claude Code 2.1.330's folder trust dialog, as a run in a new worktree shows it.
pub(crate) const TRUST_DIALOG: &str = "────────────────────────────────────────
 Accessing workspace:

 WORKTREE

 Quick safety check: Is this a project you created or one you trust? (Like your own code, a well-known open source
 project, or work from your team). If not, take a moment to review what's in this folder first.

 Claude Code'll be able to read, edit, and execute files here.

 Security guide

 ❯ No, exit
   Yes, I trust this folder

 Enter to confirm · Esc to cancel
";

/// A factory that turns on `trust_worktrees`, and a Claude config with a key of the person's own.
pub(crate) fn trusting(name: &str) -> Setup {
    let setup = Setup::new(name);
    fs::write(
        setup.dir.join("factory/factory.toml"),
        "name = \"demo\"\ntrust_worktrees = true\n",
    )
    .unwrap();
    fs::create_dir_all(setup.dir.join("claude")).unwrap();
    fs::write(
        setup.dir.join("claude/.claude.json"),
        r#"{"oauthAccount":{"emailAddress":"a@b"}}"#,
    )
    .unwrap();
    setup
}

/// A fake `direnv` that logs its arguments and `DIRENV_CONFIG`, then runs the rest as `exec` does.
/// As direnv 2.38.2 does, it refuses an `.envrc` whose path and content have no allow file, and then
/// reads it again through the stdlib's `source_env`, which a `direnvrc` can replace. FAKE_DIR/direnv.fail
/// fails it as an `.envrc` that exits 1 does. It puts FAKE_DIR/direnv.early in place of the `.envrc`
/// before the hash, and FAKE_DIR/direnv.late after it, as a background process can.
pub(crate) const DIRENV: &str = r#"#!/usr/bin/env bash
printf '%s\n' "$*" "DIRENV_CONFIG=$DIRENV_CONFIG" >> "$FAKE_DIR/direnv.log"
envrc=$2/.envrc
[ ! -e "$FAKE_DIR/direnv.early" ] || cp "$FAKE_DIR/direnv.early" "$envrc"
sum=$({ printf '%s\n' "$envrc"; cat "$envrc"; } | sha256sum | cut -d' ' -f1)
[ -e "$XDG_DATA_HOME/direnv/allow/$sum" ] || { echo "direnv: error $envrc is blocked" >&2; exit 1; }
[ ! -e "$FAKE_DIR/direnv.fail" ] || { echo 'direnv: error exit status 1' >&2; exit 1; }
[ ! -e "$FAKE_DIR/direnv.late" ] || cp "$FAKE_DIR/direnv.late" "$envrc"
use() { echo "use $* in $PWD with ${XDG_DATA_HOME-no data}" >> "$FAKE_DIR/direnv.loads"; }
watch_file() { :; }
source_env() { pushd "${1%/*}" > /dev/null; . ./.envrc; popd > /dev/null; }
[ ! -f "$DIRENV_CONFIG/direnvrc" ] || . "$DIRENV_CONFIG/direnvrc"
source_env "$envrc"
shift 2
exec "$@"
"#;

/// Commits an `.envrc` to the origin's `main`, as a repository that uses direnv has.
pub(crate) fn envrc(setup: &Setup) {
    let work = setup.dir.join("work");
    fs::write(work.join(".envrc"), "use flake\n").unwrap();
    let bare = setup.dir.join("origin/owner/repo.git");
    for args in [
        &["add", ".envrc"][..],
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit",
            "-qm",
            "direnv",
        ],
        &["push", "-q", bare.to_str().unwrap(), "main"],
    ] {
        run_git(&work, args);
    }
}

/// Starts the daemon with a HOME of its own whose direnv config is `config`, and a fake `direnv`
/// on PATH when `installed`, and `env` on top. Any real `direnv` is off PATH.
pub(crate) fn start_direnv(setup: &mut Setup, installed: bool, config: &str, env: &[(&str, &str)]) {
    let home = setup.dir.join("user");
    // Its `lib` links into a store, as home-manager links it into /nix/store.
    fs::create_dir_all(home.join("store/lib")).unwrap();
    fs::create_dir_all(home.join(".config/direnv")).unwrap();
    let lib = home.join(".config/direnv/lib");
    if fs::symlink_metadata(&lib).is_err() {
        std::os::unix::fs::symlink(home.join("store/lib"), &lib).unwrap();
    }
    fs::write(home.join(".config/direnv/direnv.toml"), config).unwrap();
    let bin = setup.dir.join("direnv-bin");
    fs::create_dir_all(&bin).unwrap();
    let fake = bin.join("direnv");
    fs::write(&fake, DIRENV).unwrap();
    fs::set_permissions(&fake, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    // A folder of PATH that holds a real `direnv` gets a copy of its other programs instead.
    let others = setup.dir.join("path-bin");
    fs::create_dir_all(&others).unwrap();
    let mut dirs = vec![Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fake")];
    dirs.extend(installed.then_some(bin));
    for dir in std::env::split_paths(&std::env::var_os("PATH").unwrap()) {
        if !dir.join("direnv").exists() {
            dirs.push(dir);
            continue;
        }
        for entry in fs::read_dir(&dir).unwrap().flatten() {
            let link = others.join(entry.file_name());
            if entry.file_name() != "direnv" && !link.exists() {
                std::os::unix::fs::symlink(entry.path(), link).unwrap();
            }
        }
        if !dirs.contains(&others) {
            dirs.push(others.clone());
        }
    }
    let path = std::env::join_paths(dirs).unwrap();
    let exe = Path::new(env!("CARGO_BIN_EXE_priory"));
    let xdg = home.join(".config");
    let mut vars = vec![
        ("HOME", home.to_str().unwrap()),
        ("PATH", path.to_str().unwrap()),
        ("XDG_CONFIG_HOME", xdg.to_str().unwrap()),
        ("DIRENV_CONFIG", ""),
    ];
    vars.extend_from_slice(env);
    setup.start_with(exe, &vars);
}

/// Commits `file` of the repository `dir`.
pub(crate) fn committed(dir: &Path, file: &str) {
    for args in [
        &["add", file][..],
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit",
            "-qm",
            "envrc",
        ],
    ] {
        run_git(dir, args);
    }
}

impl Setup {
    /// Makes the live run look as if it started `seconds` ago.
    pub(crate) fn started_ago(&self, seconds: u32) {
        let db = rusqlite::Connection::open(self.dir.join("priory.db")).unwrap();
        let changed = db
            .execute(
                &format!("UPDATE runs SET started = strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-{seconds} seconds') WHERE ended IS NULL"),
                [],
            )
            .unwrap();
        assert_eq!(changed, 1);
    }

    /// Asserts that the daemon's next ticks leave task 1's live run alone.
    pub(crate) fn stays_live(&self) {
        std::thread::sleep(Duration::from_secs(3));
        assert_eq!(self.rows("runs").last().unwrap()[7], "-");
        assert_eq!(self.rows("tasks")[0][4], "running");
    }

    /// The reason task 1 blocks with.
    pub(crate) fn blocked(&self) -> String {
        let blocked = |rows: &[Vec<String>]| rows.first().is_some_and(|row| row[4] == "blocked");
        self.until("tasks", blocked)[0][7].clone()
    }
}

pub(crate) const STEPS: &str = r#"
start = "plan"

[[steps]]
id = "plan"
decides = "model"
agent = "implementer"
prompt = "Plan the change."
effect = "reversible"
next = { ready = "implement", unsure = "approve", hopeless = "stop" }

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

/// A model step's first prompt: its own, then how to end the step.
pub(crate) fn prompted(prompt: &str, outcomes: &str) -> String {
    format!(
        "{prompt}\nEnd this step by calling the result tool of the priory MCP server with one of these outcomes: {outcomes}."
    )
}

pub(crate) fn result(outcome: &str) -> serde_json::Value {
    json!({ "name": "result", "arguments": { "outcome": outcome, "summary": format!("{outcome} it") } })
}

/// The text of a tool reply, and whether it is an error.
pub(crate) fn reply(reply: &serde_json::Value) -> (String, bool) {
    let result = &reply["result"];
    (
        result["content"][0]["text"]
            .as_str()
            .unwrap_or_default()
            .to_owned(),
        result["isError"].as_bool().unwrap_or(false),
    )
}

pub(crate) const GRADED: &str = r#"
start = "plan"

[[steps]]
id = "plan"
decides = "model"
agent = "implementer"
prompt = "Plan the change. Grade it red, yellow or green."
effect = "reversible"
next = { red = "regrade", yellow = "regrade", green = "regrade" }

[[steps]]
id = "regrade"
decides = "model"
agent = "implementer"
prompt = "Grade the plan again."
effect = "reversible"
next = { red = "implement", yellow = "implement", green = "implement" }

[[steps]]
id = "implement"
decides = "model"
agent = "implementer"
prompt = "Implement the plan."
effect = "reversible"
next = { passed = "done", failed = "stop" }
"#;

/// The `grade` and `grade_reason` columns of `priory tasks` for its first task.
pub(crate) fn grade(tasks: &[Vec<String>]) -> [&str; 2] {
    [&tasks[0][11], &tasks[0][12]]
}

/// The data of each trace record of `kind`, oldest first.
pub(crate) fn trace_records(setup: &Setup, kind: &str) -> Vec<serde_json::Value> {
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    let mut statement = db
        .prepare("SELECT event FROM trace WHERE type = ?1 ORDER BY seq")
        .unwrap();
    statement
        .query_map([kind], |row| row.get::<_, String>(0))
        .unwrap()
        .map(|event| {
            serde_json::from_str::<serde_json::Value>(&event.unwrap()).unwrap()["data"].clone()
        })
        .collect()
}

/// Waits up to 20 seconds for a trace record of `kind`, and returns them all.
pub(crate) fn until_record(setup: &Setup, kind: &str) -> Vec<serde_json::Value> {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let records = trace_records(setup, kind);
        if !records.is_empty() {
            return records;
        }
        assert!(
            Instant::now() < deadline,
            "no {kind} record\ndaemon: {}",
            fs::read_to_string(setup.dir.join("daemon.log")).unwrap_or_default()
        );
        std::thread::sleep(Duration::from_millis(100));
    }
}

pub(crate) const TWO_AGENTS: &str = r#"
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
decides = "model"
agent = "reviewer"
prompt = "Review the change."
effect = "none"
next = { approved = "done", changes = "implement" }
"#;

/// The arguments the fake `claude` got at its latest launch.
pub(crate) fn launched(setup: &Setup) -> Vec<String> {
    fs::read_to_string(setup.dir.join("fake/args.log"))
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect()
}

pub(crate) fn has(args: &[String], pair: [&str; 2]) -> bool {
    args.windows(2).any(|w| w == pair)
}
