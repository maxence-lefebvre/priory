use super::*;

impl Setup {
    /// A setup whose tasks 1 to `n` ran to done, with the daemon stopped.
    pub(crate) fn ended(name: &str, n: u64) -> Setup {
        Setup::ended_as(name, &vec!["passed"; n as usize])
    }

    /// A setup whose task `i + 1` ended with result `outcomes[i]`, with the daemon stopped.
    pub(crate) fn ended_as(name: &str, outcomes: &[&str]) -> Setup {
        let mut setup = Setup::new(name);
        setup.calls(
            &outcomes
                .iter()
                .map(|outcome| result(outcome))
                .collect::<Vec<_>>(),
        );
        setup.start();
        for issue in 1..=outcomes.len() {
            setup.publish(&requested(issue as u64));
            setup.until("tasks", |rows| {
                rows.len() == issue && matches!(rows[issue - 1][4].as_str(), "done" | "dropped")
            });
        }
        setup.crash();
        setup
    }

    /// Pushes the worktree of `task` to `branch` of origin, as a task on a person's pull request does.
    pub(crate) fn push_to(&self, task: u64, branch: &str) {
        self.git(
            &self.worktree(task),
            &["push", "-q", "origin", &format!("HEAD:refs/heads/{branch}")],
        );
    }

    pub(crate) fn worktree(&self, task: u64) -> PathBuf {
        self.dir.join(format!("home/worktrees/owner/repo/{task}"))
    }

    /// Makes `branches` in task 1's worktree, as its worker does before it pushes a stack.
    pub(crate) fn made(&self, branches: &[&str]) {
        for branch in branches {
            let made = harness::command("git")
                .arg("-C")
                .arg(self.worktree(1))
                .args(["branch", branch])
                .output()
                .unwrap();
            assert!(made.status.success(), "{made:?}");
        }
    }

    pub(crate) fn clone(&self) -> PathBuf {
        self.dir.join("home/repos/owner/repo")
    }

    pub(crate) fn git(&self, dir: &Path, args: &[&str]) -> String {
        let output = self
            .command("git")
            .current_dir(dir)
            // Detached maintenance would outlive a commit and occupy the worktree.
            .args(["-c", "maintenance.auto=false"])
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "git {args:?}: {output:?}");
        String::from_utf8(output.stdout).unwrap()
    }

    /// Commits in the worktree of `task`, without pushing.
    pub(crate) fn work_on(&self, task: u64) {
        let args = [
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            &format!("work on {task}"),
        ];
        self.git(&self.worktree(task), &args);
    }

    pub(crate) fn push(&self, task: u64) {
        self.git(
            &self.worktree(task),
            &["push", "-q", "origin", &format!("priory/{task}")],
        );
    }

    /// Fast-forwards `main` of origin to the branch of `task`, as a merged pull request does.
    pub(crate) fn merge(&self, task: u64) {
        let bare = self.dir.join("origin/owner/repo.git");
        self.git(
            &bare,
            &[
                "update-ref",
                "refs/heads/main",
                &format!("refs/heads/priory/{task}"),
            ],
        );
    }

    pub(crate) fn branches(&self) -> String {
        self.git(&self.clone(), &["branch", "--list", "priory/*"])
    }

    /// Waits until the worktree of `task` and its entry in the clone's `.git/worktrees` are gone. The
    /// sweep moves the folder first, and a git that lists the entries while it renames one fails.
    pub(crate) fn removed(&self, task: u64) {
        let deadline = Instant::now() + Duration::from_secs(60);
        let entries = self.clone().join(".git/worktrees");
        let entry = |name: String| {
            name == task.to_string() || name.starts_with(&format!("removed-{task}-"))
        };
        let listed = || {
            fs::read_dir(&entries).is_ok_and(|mut found| {
                found.any(|item| {
                    item.is_ok_and(|item| entry(item.file_name().to_string_lossy().into_owned()))
                })
            })
        };
        while self.worktree(task).exists() || listed() {
            assert!(
                Instant::now() < deadline,
                "worktree {task} stays\n{:?}\ndaemon: {}",
                self.rows("tasks"),
                fs::read_to_string(self.dir.join("daemon.log")).unwrap_or_default()
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

impl Setup {
    /// The reason `priory desk` gives for keeping the worktree of `task`, if it lists one, without
    /// the size a sweep measured.
    pub(crate) fn stays(&self, task: u64) -> Option<String> {
        self.kept(task).map(|what| match what.rsplit_once(", ") {
            Some((reason, size)) if size.ends_with('B') => reason.to_owned(),
            _ => what,
        })
    }

    /// What `priory desk` says of the worktree of `task`, if it lists one.
    pub(crate) fn kept(&self, task: u64) -> Option<String> {
        let wanted = self.worktree(task).display().to_string();
        self.rows("desk")
            .into_iter()
            .find(|row| row[1] == "worktree" && row[2] == wanted)
            .map(|row| row[5].clone())
    }

    /// What `priory desk` says of the worktree of `task` once the walk after a sweep measured it.
    pub(crate) fn measured(&self, task: u64) -> String {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            let kept = self.kept(task);
            if let Some(kept) = kept.filter(|kept| kept.ends_with('B')) {
                return kept;
            }
            assert!(Instant::now() < deadline, "worktree {task} is not measured");
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// Merges task 1, the control, starts the daemon, and waits until its sweep removed task 1.
    pub(crate) fn swept(&mut self) {
        self.work_on(1);
        self.push(1);
        self.merge(1);
        self.start();
        self.removed(1);
    }
}

pub(crate) const LEAD: &str = "+++\ndescription = \"Leads every task.\"\nharness = \"claude-code\"\nsession = \"shared\"\n+++\nYou implement one issue.\n";

/// A setup whose implementer keeps one shared session across tasks.
pub(crate) fn shared(name: &str) -> Setup {
    let setup = Setup::new(name);
    fs::write(setup.dir.join("factory/agents/implementer/agent.md"), LEAD).unwrap();
    setup
}

/// A setup whose shared implementer is compacted once idle at a context of 5000 tokens.
pub(crate) fn idle_compacted(name: &str) -> Setup {
    let setup = shared(name);
    let lead = LEAD.replace(
        "session = \"shared\"\n",
        "session = \"shared\"\nidleCompactAt = 5000\n",
    );
    fs::write(setup.dir.join("factory/agents/implementer/agent.md"), lead).unwrap();
    setup
}

/// A setup whose shared implementer starts a new session after 10 idle minutes.
pub(crate) fn fresh_after_idle(name: &str) -> Setup {
    let setup = shared(name);
    let lead = LEAD.replace(
        "session = \"shared\"\n",
        "session = \"shared\"\nfreshAfterIdle = \"10m\"\n",
    );
    fs::write(setup.dir.join("factory/agents/implementer/agent.md"), lead).unwrap();
    setup
}

impl Setup {
    /// Makes every run look as if its last hook arrived `minutes` ago.
    pub(crate) fn idle_for(&self, minutes: u32) {
        let db = rusqlite::Connection::open(self.dir.join("priory.db")).unwrap();
        db.execute(
            &format!("UPDATE runs SET signaled = strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-{minutes} minutes')"),
            [],
        )
        .unwrap();
    }

    /// Moves the end of every ended run `minutes` back, as if its session sat idle that long.
    pub(crate) fn ended_ago(&self, minutes: u32) {
        let db = rusqlite::Connection::open(self.dir.join("priory.db")).unwrap();
        db.execute(
            &format!("UPDATE runs SET ended = strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-{minutes} minutes') WHERE ended IS NOT NULL"),
            [],
        )
        .unwrap();
    }

    pub(crate) fn until_compactions(&self, count: usize) {
        let deadline = Instant::now() + Duration::from_secs(60);
        while self.compactions() < count {
            assert!(
                Instant::now() < deadline,
                "typed: {:?}\ndaemon: {}",
                self.typed(),
                fs::read_to_string(self.dir.join("daemon.log")).unwrap_or_default()
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

pub(crate) const SUPPORT_DAY: &str = r#"
source = "schedule"
repo = "owner/repo"
at = "09:00"
every = "1h"
until = "18:00"
key = "support-day"
prompt = "Sweep the support queue."
workflow = "implement"
"#;

pub(crate) fn support_day(name: &str) -> Setup {
    support_day_with(name, WORKFLOW)
}

pub(crate) fn support_day_with(name: &str, workflow: &str) -> Setup {
    let setup = Setup::with_workflow(name, workflow);
    fs::write(
        setup.dir.join("factory/triggers/support-day.toml"),
        SUPPORT_DAY,
    )
    .unwrap();
    setup
}

/// A firing of the `support-day` schedule, whose fixed key names the same task every time.
pub(crate) fn tick(scheduled: &str) -> Message {
    let key = "schedule:support-day";
    Message::new(
        "factory.task.requested",
        json!({
            "workflow": "implement",
            "key": key,
            "band": null,
            "lane": null,
            "trigger": "support-day",
            "source": format!("source-{scheduled}"),
            "scheduled": scheduled,
            "prompt": "Sweep the support queue."
        }),
    )
    .subject(key)
}

impl Setup {
    /// The records `priory trace` prints, one JSON event per line.
    pub(crate) fn trace(&self) -> Vec<serde_json::Value> {
        let output = self.priory(&["trace"]);
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }
}

impl Setup {
    /// The rows `priory report` prints for the test's factory, each split on tabs, header included.
    pub(crate) fn report(&self, args: &[&str]) -> Vec<Vec<String>> {
        let factory = self.dir.join("factory");
        let mut all = vec!["report", factory.to_str().unwrap()];
        all.extend(args);
        let output = self.priory(&all);
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout)
            .unwrap()
            .lines()
            .map(|line| line.split('\t').map(str::to_owned).collect())
            .collect()
    }
}

/// Runs `priory <verb> <args>` and returns its stdout, failing on a non-zero exit.
pub(crate) fn person(setup: &Setup, verb: &str, args: &[&str]) -> String {
    let output = setup.priory(&[&[verb], args].concat());
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

/// A running daemon with task 1 queued, which no run can start until memory comes back.
pub(crate) fn queued_without_room(name: &str) -> Setup {
    let mut setup = Setup::new(name);
    setup.memory(0);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| rows.len() == 1);
    setup
}

/// The state and reason of task `id`.
pub(crate) fn held_as(setup: &Setup, id: &str) -> [String; 2] {
    let tasks = setup.listed(&["tasks", "--all"]);
    let row = tasks.iter().find(|row| row[0] == id).unwrap();
    [row[4].clone(), row[7].clone()]
}

/// Pull request 7 closed, from a branch no task owns.
pub(crate) fn closed_7(merged: bool, github_id: u64) -> Message {
    on_pull(
        "github.pull_request.closed",
        json!({ "merged": merged, "github_id": github_id, "head_branch": "feature" }),
    )
}

/// A Linear event about ENG-7 whose open blockers are `blockers`.
pub(crate) fn linear_7(kind: &str, blockers: &[&str]) -> Message {
    Message::new(
        kind,
        json!({ "issue": "ENG-7", "linear_id": "issue-7", "state": "Todo", "blockers": blockers }),
    )
    .subject("ENG-7")
}

pub(crate) const NUDGE: &str = "Your last turn ended in text only, so Priory cannot tell what comes next. Pick the one tool of the priory MCP server that fits, and call it to end this turn:\n- ask, when a person must decide or answer something before the step can finish. Do not call result with a guessed outcome instead.\n- wait, when you wait on something outside you, such as a review, a time, or checks that must pass before this step can act. Do not wait to see whether a pull request this task opened or took over turns red: send your result, and Priory wakes you when its CI turns red. Wait on the checks of any other pull request.\n- result, only when the step is finished, with one of the outcomes listed below.\nEnd this step by calling the result tool of the priory MCP server with one of these outcomes: failed, passed.\n";

pub(crate) fn linear_event(kind: &str, issue: &str, extra: serde_json::Value) -> Message {
    let mut data = json!({
        "issue": issue,
        "linear_id": format!("{issue}-{kind}"),
        "title": "Fix the thing",
        "url": format!("https://linear.app/acme/issue/{issue}"),
        "team": "ENG",
        "project": null,
        "state": "In Progress",
        "labels": [],
        "time": herdr_bus::Timestamp::now().to_string(),
        "baseline": false,
        "triggers": [],
    });
    data.as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    Message::new(kind, data).subject(issue)
}

pub(crate) fn moved_to_done(issue: &str) -> Message {
    linear_event(
        "linear.issue.state_changed",
        issue,
        json!({ "linear_id": format!("{issue}-Done"), "from": "In Progress", "to": "Done" }),
    )
}

pub(crate) const THREAD: &str = "1763500000.000100";

/// A reply in `thread` of channel C0123, posted at `time`.
pub(crate) fn replied(thread: &str, ts: &str, time: herdr_bus::Timestamp) -> Message {
    Message::new(
        "slack.thread.replied",
        json!({ "channel": "C0123", "thread_ts": thread, "ts": ts, "user": "U0PERSON",
                "text": format!("reply {ts}"), "time": time.to_string() }),
    )
    .subject(format!("C0123:{thread}"))
    .time(time)
}

/// A comment by ana on issue 42, written now.
pub(crate) fn issue_commented(github_id: u64) -> Message {
    Message::new(
        "github.issues.comment",
        json!({ "repo": "owner/repo", "issue": 42, "actor": "ana", "body": "Also the empty case.",
                "url": "u", "github_id": github_id }),
    )
    .subject("owner/repo#42")
    .time(herdr_bus::Timestamp::now())
}

pub(crate) const IMPLEMENT_THEN_APPROVE: &str = r#"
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
options = ["approved", "revise"]
next = { approved = "done", revise = "implement" }
"#;

pub(crate) const SLACK_TOKEN: &str = "xoxb-secret-test-token";

impl Setup {
    /// Makes the fake `curl` answer each call whose arguments contain a pattern of `answers`, and
    /// record its arguments and standard input.
    pub(crate) fn answer_curl(&self, answers: &[(&str, serde_json::Value)]) {
        let bin = self.dir.join("bin");
        fs::create_dir_all(&bin).unwrap();
        let mut script = format!(
            "#!/bin/sh\necho \"$*\" >> '{dir}/curl-args'\ncat >> '{dir}/curl-stdin'\ncase \"$*\" in\n",
            dir = self.dir.display()
        );
        for (index, (pattern, answer)) in answers.iter().enumerate() {
            let file = self.dir.join(format!("curl-answer-{index}.json"));
            fs::write(&file, answer.to_string()).unwrap();
            script.push_str(&format!("  *'{pattern}'*) cat '{}' ;;\n", file.display()));
        }
        script.push_str("  *) echo \"unexpected call $*\" >&2; exit 2 ;;\nesac\n");
        let curl = bin.join("curl");
        fs::write(&curl, script).unwrap();
        fs::set_permissions(&curl, fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// Makes the fake `curl` answer Slack's Web API: `auth.test` as bot U0BOT, and each
    /// `conversations.replies` with `replies`, the thread's first message included.
    pub(crate) fn answer_slack(&self, replies: &[serde_json::Value]) {
        let mut messages =
            vec![json!({ "ts": THREAD, "thread_ts": THREAD, "user": "U0PERSON", "text": "first" })];
        messages.extend_from_slice(replies);
        self.answer_curl(&[
            (
                "auth.test",
                json!({ "ok": true, "user_id": "U0BOT", "bot_id": "B0BOT" }),
            ),
            (
                "conversations.replies",
                json!({ "ok": true, "messages": messages, "has_more": false }),
            ),
        ]);
    }

    /// Runs one poll of `priory intake` on a factory with no trigger, against the fakes in `bin`.
    pub(crate) fn intake(&self) {
        self.intake_with(&[]);
    }

    pub(crate) fn intake_with(&self, env: &[(&str, &str)]) {
        let output = self.poll(env);
        assert!(
            output.status.success(),
            "intake: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    /// One poll of `priory intake`, which may fail. Without a fake `gh` in `bin`, every `gh` call
    /// prints [], since the branch of an active task makes the intake poll `owner/repo`. Without a
    /// fake `curl`, Linear has nothing new, since a Linear task subscribes to its issue.
    pub(crate) fn poll(&self, env: &[(&str, &str)]) -> Exit {
        self.polling(env).output().unwrap()
    }

    /// One poll of `priory intake` with no state file, as on a machine that runs no daemon, on a
    /// factory with this one's runner files: it watches only what the runners post on the log.
    pub(crate) fn intake_from_log(&self) {
        let mut polling = self.polling(&[]);
        let runners = self.dir.join("factory/runners");
        let into = self.dir.join("intake-factory/runners");
        fs::create_dir_all(&into).unwrap();
        for runner in fs::read_dir(&runners).into_iter().flatten() {
            let runner = runner.unwrap();
            fs::copy(runner.path(), into.join(runner.file_name())).unwrap();
        }
        let output = polling.env_remove("PRIORY_DB").output().unwrap();
        assert!(
            output.status.success(),
            "intake: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    pub(crate) fn polling(&self, env: &[(&str, &str)]) -> Command {
        let gh = self.dir.join("bin/gh");
        if !gh.exists() {
            fs::create_dir_all(gh.parent().unwrap()).unwrap();
            fs::write(&gh, "#!/bin/sh\necho '[]'\n").unwrap();
            fs::set_permissions(&gh, fs::Permissions::from_mode(0o755)).unwrap();
        }
        if !self.dir.join("bin/curl").exists() {
            self.answer_curl(&[
                ("query Issues", linear_page("issues", json!([]))),
                ("query Comments", linear_page("comments", json!([]))),
            ]);
        }
        let factory = self.dir.join("intake-factory");
        for (path, content) in [
            ("factory.toml", "name = \"demo\""),
            ("agents/implementer/agent.md", AGENT),
            ("workflows/implement.toml", WORKFLOW),
        ] {
            let file = factory.join(path);
            if file.exists() {
                continue;
            }
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, content).unwrap();
        }
        let path = std::env::join_paths(
            std::iter::once(self.dir.join("bin"))
                .chain(std::env::split_paths(&std::env::var_os("PATH").unwrap())),
        )
        .unwrap();
        let mut command = self.command(env!("CARGO_BIN_EXE_priory"));
        command
            .args(["intake", "--once"])
            .arg(&factory)
            .env("PATH", path)
            .env("SLACK_BOT_TOKEN", SLACK_TOKEN)
            .env("LINEAR_API_KEY", "lin_api_secret_test_key")
            .envs(env.iter().copied());
        command
    }
}

/// A message in the thread, by `user`, posted at `ts`.
pub(crate) fn slack_message(ts: &str, user: &str) -> serde_json::Value {
    json!({ "ts": ts, "thread_ts": THREAD, "user": user, "text": format!("said {ts}") })
}

/// A second after the first wait was stored, which the state keeps to the second: the earliest
/// instant a Slack reply surely counts for it.
pub(crate) fn after_wait_stored(setup: &Setup) -> herdr_bus::Timestamp {
    let created: herdr_bus::Timestamp = rusqlite::Connection::open(setup.dir.join("priory.db"))
        .unwrap()
        .query_row("SELECT created FROM waits ORDER BY id LIMIT 1", [], |row| {
            row.get::<_, String>(0)
        })
        .unwrap()
        .parse()
        .unwrap();
    created.checked_add(Duration::from_secs(1)).unwrap()
}

/// Slack's `ts` for `time`: seconds since the epoch, with six decimals.
pub(crate) fn ts(time: herdr_bus::Timestamp) -> String {
    format!("{}.{:06}", time.as_second(), time.subsec_microsecond())
}

/// The replies the intake published, oldest first.
pub(crate) fn replies(setup: &Setup) -> Vec<serde_json::Value> {
    setup
        .bus()
        .messages(&herdr_bus::MessageQuery {
            output: Some(OUTPUT.into()),
            limit: 100,
            ..herdr_bus::MessageQuery::default()
        })
        .unwrap()
        .into_iter()
        .filter(|stored| stored.message.kind == "slack.thread.replied")
        .inspect(|stored| conform::conforms(&serde_json::to_value(&stored.message).unwrap()))
        .map(|stored| stored.message.data)
        .collect()
}

/// A Linear GraphQL answer holding `nodes` at `field`.
pub(crate) fn linear_page(field: &str, nodes: serde_json::Value) -> serde_json::Value {
    json!({ "data": { field: { "nodes": nodes, "pageInfo": { "hasNextPage": false, "endCursor": null } } } })
}

pub(crate) fn linear_comment(issue: &str, body: &str) -> serde_json::Value {
    json!({
        "id": format!("comment-{issue}"),
        "body": body,
        "url": format!("https://linear.app/acme/issue/{issue}#comment"),
        "createdAt": herdr_bus::Timestamp::now().to_string(),
        "user": { "displayName": "sam" },
        "issue": {
            "id": format!("issue-{issue}"), "identifier": issue, "title": "Fix the thing",
            "url": format!("https://linear.app/acme/issue/{issue}"),
            "team": { "key": "ENG" }, "project": null, "state": { "name": "In Progress" },
            "labels": { "nodes": [] }
        }
    })
}

/// Waits until `runner`'s newest `priory.watch.posted` lists resources that `done` accepts.
pub(crate) fn posted(setup: &Setup, runner: &str, done: impl Fn(&[String]) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let newest = setup
            .bus()
            .messages(&herdr_bus::MessageQuery {
                output: Some(OUTPUT.into()),
                limit: 1000,
                ..herdr_bus::MessageQuery::default()
            })
            .unwrap()
            .into_iter()
            .filter(|stored| {
                stored.message.kind == "priory.watch.posted"
                    && stored.message.data["runner"] == runner
            })
            .inspect(|stored| conform::conforms(&serde_json::to_value(&stored.message).unwrap()))
            .max_by_key(|stored| stored.seq);
        let resources: Vec<String> = newest
            .iter()
            .flat_map(|stored| stored.message.data["watches"].as_array().unwrap().clone())
            .map(|watch| watch["resource"].as_str().unwrap().to_owned())
            .collect();
        if newest.is_some() && done(&resources) {
            return;
        }
        assert!(Instant::now() < deadline, "{runner} posted {resources:?}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Starts task 1 on runner `a` of two, whose first turn calls `wait(on)`, and returns once its run
/// ended asleep.
pub(crate) fn runner_asleep_on(test: &str, on: serde_json::Value) -> Setup {
    let mut a = runner(test, "a", None);
    a.calls(&[wait(on)]);
    a.publish(&requested(42));
    a.start();
    a.until_own_tasks(|rows| rows.first().is_some_and(|row| row[4] == "asleep"));
    a
}

/// Waits until the daemon answers on its socket.
/// Runs `priory <args>` until a daemon replies to it, past the socket a crashed one left and a
/// connection a restarting one reset.
pub(crate) fn once_listening(setup: &Setup, args: &[&str]) -> Exit {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let exit = setup.priory(args);
        let said = String::from_utf8_lossy(&exit.stderr);
        // A restarting daemon resets a connection that reached the socket before its start ended.
        if !said.contains("no priory daemon listens")
            && !said.contains("Connection reset by peer")
            && !said.contains("stopped listening on")
        {
            return exit;
        }
        assert!(Instant::now() < deadline, "the daemon never listened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

pub(crate) fn listening(setup: &Setup) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !setup.socket().exists() {
        assert!(Instant::now() < deadline, "the daemon never listened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Starts `priory memory acquire --gb <gb> -- sh -c <script>` in the test's `fake` directory.
pub(crate) fn acquire(setup: &Setup, gb: &str, script: &str) -> Child {
    setup
        .command(env!("CARGO_BIN_EXE_priory"))
        .args(["memory", "acquire", "--gb", gb, "--", "sh", "-c", script])
        .current_dir(setup.dir.join("fake"))
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap()
}

/// A command that logs its start, runs while the file `hold-<name>` exists, then logs its end.
pub(crate) fn held(name: &str) -> String {
    format!(
        "echo start-{name} >> order; while [ -e hold-{name} ]; do sleep 0.05; done; echo end-{name} >> order"
    )
}

pub(crate) fn order(setup: &Setup) -> Vec<String> {
    fs::read_to_string(setup.dir.join("fake/order"))
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

/// A socket in front of the daemon's that forwards every line but the pid hand-off of a grant,
/// which it holds back and reports on `handoffs`.
/// The line a client sent on the daemon's socket, without its call id.
pub(crate) fn inner(sent: &str) -> String {
    let sent: serde_json::Value = serde_json::from_str(sent).unwrap();
    sent["line"].as_str().unwrap().to_owned()
}

/// A daemon that answers each gate message in turn, or closes the connection with no reply, and
/// returns the messages and grants it got.
pub(crate) fn scripted(
    setup: &Setup,
    replies: &'static [Option<&'static str>],
) -> std::thread::JoinHandle<Vec<[serde_json::Value; 2]>> {
    fs::create_dir_all(setup.dir.join("home")).unwrap();
    fs::create_dir_all(setup.socket().parent().unwrap()).unwrap();
    let listener = std::os::unix::net::UnixListener::bind(setup.socket()).unwrap();
    std::thread::spawn(move || answer(&listener, replies))
}

/// `scripted` whose daemon dies after it takes the first message with no reply, leaving a socket
/// that refuses for `down`, then starts again and answers each later message in turn.
pub(crate) fn crashes_once(
    setup: &Setup,
    down: Duration,
    replies: &'static [Option<&'static str>],
) -> std::thread::JoinHandle<Vec<[serde_json::Value; 2]>> {
    let socket = setup.socket();
    let first = scripted(setup, &[None]);
    std::thread::spawn(move || {
        let mut lines = first.join().unwrap();
        std::thread::sleep(down);
        fs::remove_file(&socket).unwrap();
        let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
        lines.extend(answer(&listener, replies));
        lines
    })
}

/// Answers each gate message on `listener` in turn, or closes the connection with no reply.
fn answer(
    listener: &std::os::unix::net::UnixListener,
    replies: &[Option<&str>],
) -> Vec<[serde_json::Value; 2]> {
    use std::io::{BufRead, Write};
    let mut lines = Vec::new();
    for reply in replies {
        let (mut stream, _) = listener.accept().unwrap();
        let mut line = String::new();
        std::io::BufReader::new(&stream)
            .read_line(&mut line)
            .unwrap();
        let line: serde_json::Value = serde_json::from_str(&inner(&line)).unwrap();
        lines.push([line["memory"].clone(), line["grant"].clone()]);
        if let Some(reply) = reply {
            writeln!(stream, "{}", json!({ "Ok": reply })).unwrap();
        }
    }
    lines
}

/// A daemon whose factory gives up after `factory`, with its machine's runner file `runner`, and
/// grant 1 that holds 40 GB until `hold-a` is released.
pub(crate) fn gives_up(name: &str, factory: &str, runner: &str) -> (Setup, Child) {
    let mut setup = Setup::new(name);
    let write = |file: &str, text: String| {
        let file = setup.dir.join("factory").join(file);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    };
    write(
        "factory.toml",
        format!("name = \"demo\"\n\n[memory]\ngive_up_after = \"{factory}\"\n"),
    );
    write(
        "runners/runner.toml",
        format!("platform = {{ os = \"linux\" }}\n{runner}"),
    );
    setup.start();
    listening(&setup);
    setup.hold("hold-a");
    let a = acquire(&setup, "40", &held("a"));
    setup.until("memory", |rows| rows.len() == 1 && rows[0][2] == "held");
    (setup, a)
}

/// Starts `priory memory lease --gb <gb> -- sh -c <script>` in the test's `fake` directory.
pub(crate) fn lease(setup: &Setup, gb: &str, script: &str) -> Child {
    setup
        .command(env!("CARGO_BIN_EXE_priory"))
        .args(["memory", "lease", "--gb", gb, "--", "sh", "-c", script])
        .current_dir(setup.dir.join("fake"))
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap()
}

pub(crate) const UNSHARE: &str = "unshare --user --map-current-user --keep-caps --mount";

/// Whether this machine allows a mount in a user namespace.
pub(crate) fn mounts_allowed() -> bool {
    let allowed = harness::command("sh")
        .args(["-c", &format!("{UNSHARE} mount -t tmpfs none /mnt")])
        .output()
        .unwrap();
    if !allowed.status.success() {
        eprintln!("skipped, this machine refuses a mount in a user namespace: {allowed:?}");
    }
    allowed.status.success()
}

/// A program that runs `priory` with a folder outside the worktrees, returned too, mounted at
/// `point`.
pub(crate) fn mounting(setup: &Setup, point: &Path) -> (PathBuf, PathBuf) {
    let outside = setup.dir.join("outside");
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("keep"), "x\n").unwrap();
    fs::create_dir_all(point).unwrap();
    let exe = setup.dir.join("mounted-priory");
    let script = format!(
        "#!/bin/sh\nexec {UNSHARE} sh -c 'mount --bind \"$0\" \"$1\" && shift && exec \"$@\"' '{}' '{}' '{}' \"$@\"\n",
        outside.display(),
        point.display(),
        env!("CARGO_BIN_EXE_priory"),
    );
    fs::write(&exe, script).unwrap();
    fs::set_permissions(&exe, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    (exe, outside)
}

impl Setup {
    /// Gives `owner/repo` the recipes `table`, the body of its `[repos."owner/repo"]` table.
    pub(crate) fn recipes(&self, table: &str) {
        let text = format!("name = \"demo\"\n\n[repos.\"owner/repo\"]\n{table}\n");
        fs::write(self.dir.join("factory/factory.toml"), text).unwrap();
    }

    pub(crate) fn faked(&self, file: &str) -> String {
        fs::read_to_string(self.dir.join("fake").join(file)).unwrap_or_default()
    }
}

/// A factory whose runs count as stalled after 2 seconds without a hook event or a pane change, and
/// whose handler is the implementer agent, on `haiku`.
pub(crate) fn stalls(name: &str, workflow: &str) -> Setup {
    let setup = Setup::with_workflow(name, workflow);
    fs::write(
        setup.dir.join("factory/factory.toml"),
        "name = \"demo\"\nhandler = \"implementer\"\nstalled = \"2s\"\n",
    )
    .unwrap();
    setup
}

impl Setup {
    /// What the handler was asked, one prompt per call.
    pub(crate) fn handled(&self) -> Vec<String> {
        fs::read_to_string(self.dir.join("fake/handler.log"))
            .unwrap_or_default()
            .split_terminator("---\n")
            .map(str::to_owned)
            .collect()
    }

    /// Queues the handler's answers, one per call.
    pub(crate) fn answers(&self, answers: &[serde_json::Value]) {
        let lines: String = answers.iter().map(|answer| format!("{answer}\n")).collect();
        fs::write(self.dir.join("fake/handler"), lines).unwrap();
    }

    /// The `factory.handler.called` records of the trace.
    pub(crate) fn handler_records(&self) -> Vec<serde_json::Value> {
        self.trace()
            .into_iter()
            .filter(|record| record["type"] == "factory.handler.called")
            .collect()
    }
}
