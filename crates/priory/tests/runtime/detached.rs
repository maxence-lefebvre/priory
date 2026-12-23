use super::*;

/// Runs at each launch of the fake `claude`, in its run's folder. On the task's branch it logs
/// where it runs and commits the change once. Detached, it logs where it runs, adds a cast it wrote
/// there as evidence, then commits and moves the task's branch there.
const DETACHED_PROBE: &str = r#"
if git symbolic-ref -q HEAD > /dev/null; then
  pwd >> "$FAKE_DIR/builder.log"
  [ -e change.txt ] || { echo change > change.txt && git add change.txt && git -c user.name=t -c user.email=t@t commit -qm change; }
else
  { pwd; git rev-parse HEAD; git symbolic-ref -q HEAD || echo detached
    printf '{"version": 2, "width": 80, "height": 24}\n[0.5, "o", "cargo test: ok"]\n' > checks.cast
    PRIORY_BIN evidence add checks.cast --caption "The checks"
    git -c user.name=t -c user.email=t@t commit -q --allow-empty -m review
    git branch -f priory/1 HEAD; git rev-parse HEAD; } >> "$FAKE_DIR/review.log" 2>&1
fi
"#;

impl Setup {
    fn detached_probe(&self) {
        let probe = DETACHED_PROBE.replace("PRIORY_BIN", env!("CARGO_BIN_EXE_priory"));
        fs::write(self.dir.join("fake/probe"), probe).unwrap();
    }

    /// The lines the probe logged in `file` under the fake's folder.
    fn probed(&self, file: &str) -> Vec<String> {
        fs::read_to_string(self.dir.join("fake").join(file))
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }
}

/// One agent writes the change, reviews it in a detached checkout, then describes it.
const ONE_AGENT_DETACHED: &str = r#"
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
agent = "implementer"
prompt = "Review the change."
effect = "read"
checkout = "detached"
next = { approved = "describe", changes = "implement" }

[[steps]]
id = "describe"
decides = "model"
agent = "implementer"
prompt = "Describe the change."
effect = "reversible"
next = { described = "done" }
"#;

#[test]
fn one_agent_never_carries_its_run_into_or_out_of_a_detached_step() {
    let mut setup = Setup::with_workflow("detached-same-agent", ONE_AGENT_DETACHED);
    setup.detached_probe();
    setup.calls(&[result("passed"), result("approved"), result("described")]);
    setup.publish(&requested(42));

    setup.start();

    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "done")
    });
    let runs = setup.rows("runs");
    let steps: Vec<_> = runs.iter().map(|run| run[2].as_str()).collect();
    assert_eq!(steps, ["implement", "review", "describe"], "{runs:?}");
    assert_ne!(
        runs[1][4], runs[0][4],
        "the review got a session of its own"
    );
    assert_eq!(
        runs[2][4], runs[0][4],
        "describe resumed the builder's session"
    );
    let worktree = setup.dir.join("home/worktrees/owner/repo/1");
    let worktree = worktree.to_str().unwrap();
    assert_eq!(setup.probed("builder.log"), [worktree, worktree]);
    assert!(setup.probed("review.log")[0].contains("/home/checkouts/"));
}

/// Every prompt typed in task 1, whose implement result stored a brief and a verification, once
/// it ran `workflow` to its end.
fn typed_after_a_brief(name: &str, workflow: &str) -> String {
    let mut setup = Setup::with_workflow(name, workflow);
    setup.calls(&[
        json!({ "name": "result", "arguments": {
            "outcome": "passed", "summary": "Added a flag",
            "brief": "Add --dry-run to sweep.", "verification": "cargo test sweep"
        } }),
        result("approved"),
        result("described"),
    ]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "done")
    });
    setup.typed().join("\n---\n")
}

#[test]
fn a_detached_step_gets_the_brief_and_verification_once() {
    let typed = typed_after_a_brief("detached-brief", ONE_AGENT_DETACHED);

    // Once for the detached review, once for describe.
    assert_eq!(
        typed.matches("Add --dry-run to sweep.").count(),
        2,
        "{typed}"
    );
    assert_eq!(typed.matches("cargo test sweep").count(), 2, "{typed}");
    assert!(typed.contains("own checkout of commit"), "{typed}");
}

#[test]
fn a_detached_step_with_brief_false_gets_no_brief() {
    let workflow = ONE_AGENT_DETACHED.replace(
        "checkout = \"detached\"\n",
        "checkout = \"detached\"\nbrief = false\n",
    );
    let typed = typed_after_a_brief("detached-no-brief", &workflow);

    // Only describe gets it.
    assert_eq!(
        typed.matches("Add --dry-run to sweep.").count(),
        1,
        "{typed}"
    );
    assert_eq!(typed.matches("cargo test sweep").count(), 2, "{typed}");
}

#[test]
fn a_detached_run_woken_by_an_answer_in_a_new_conversation_gets_the_steps_prompt_again() {
    let workflow = TWO_AGENTS.replace(
        "prompt = \"Review the change.\"\n",
        "prompt = \"Review the change.\"\ncheckout = \"detached\"\n",
    );
    let mut setup = Setup::with_workflow("detached-answer", &workflow);
    setup.calls(&[result("passed"), ask(), result("approved")]);
    setup.publish(&requested(42));
    setup.start();
    // An answer to a live run reaches its own conversation, so only a sleeping one starts anew.
    setup.until("runs", |rows| {
        rows.get(1).is_some_and(|row| row[7] == "asleep")
    });

    let answered = setup.priory(&["answer", "1", "sqlite", "--revision", "1"]);

    assert!(answered.status.success(), "{answered:?}");
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "done")
    });
    let typed = setup.typed();
    let woken: Vec<_> = typed
        .iter()
        .filter(|prompt| prompt.contains("Answer to ask 1"))
        .collect();
    assert_eq!(woken.len(), 1, "{typed:?}");
    assert!(woken[0].starts_with("Review the change.\n"), "{}", woken[0]);
    assert_eq!(
        woken[0].matches("Review the change.").count(),
        1,
        "{}",
        woken[0]
    );
    assert!(woken[0].contains("own checkout of commit"), "{}", woken[0]);
}

#[test]
fn a_detached_review_checks_the_candidate_in_its_own_checkout_that_reaches_nothing() {
    let workflow = TWO_AGENTS.replace(
        "prompt = \"Review the change.\"\n",
        "prompt = \"Review the change.\"\ncheckout = \"detached\"\n",
    );
    let mut setup = Setup::with_workflow("detached-review", &workflow);
    setup.detached_probe();
    let left = setup.dir.join("home/checkouts/an-empty-orphan");
    fs::create_dir_all(&left).unwrap();
    setup.calls(&[
        result("passed"),
        json!([bash("git push origin HEAD:priory/1"), result("approved")]),
    ]);
    let source = labeled(42);
    let mut request = requested(42);
    request.data["source"] = json!(source.id.to_string());
    setup.publish(&source);
    setup.publish(&request);

    setup.start();

    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "done")
    });
    let seen = fs::read_to_string(setup.dir.join("fake/review.log")).unwrap();
    let seen: Vec<_> = seen.lines().collect();
    let clone = setup.dir.join("home/repos/owner/repo");
    let output = git(&clone)
        .args(["rev-parse", "priory/1"])
        .output()
        .unwrap();
    let branch = String::from_utf8(output.stdout).unwrap();
    assert_eq!(seen.len(), 5, "{seen:?}");
    assert!(seen[0].contains("/home/checkouts/"), "{seen:?}");
    assert_eq!([seen[1], seen[2]], [branch.trim(), "detached"]);
    assert!(
        seen[3].starts_with("evidence 1 added to task 1"),
        "{seen:?}"
    );
    assert_ne!(seen[4], seen[1], "the review commit");
    let deadline = Instant::now() + Duration::from_secs(30);
    while Path::new(seen[0]).exists() || left.exists() {
        assert!(Instant::now() < deadline, "a checkout outlived its run");
        std::thread::sleep(Duration::from_millis(50));
    }
    let typed = setup.typed();
    assert!(typed[0].starts_with("Implement the issue."), "{typed:?}");
    let review = &typed[1];
    assert!(review.starts_with("Review the change.\n"), "{review}");
    assert!(
        review.contains("github.issues.labeled owner/repo#42"),
        "{review}"
    );
    assert!(
        review.contains("+++ b/change.txt\n@@ -0,0 +1 @@\n+change"),
        "{review}"
    );
    assert!(!review.contains("Implement the issue."), "{review}");
    let replies = setup.replied(3);
    let reason = guard_denied(&replies[1]).unwrap_or_else(|| panic!("{}", replies[1]));
    assert!(reason.contains("detached checkout"), "{reason}");
}

#[test]
fn a_run_in_a_tmux_server_started_elsewhere_still_finds_the_daemons_socket() {
    let mut setup = Setup::new("pane-runtime-dir");
    let started = setup
        .command("tmux")
        .env("XDG_RUNTIME_DIR", "/elsewhere")
        .args(["new-session", "-d", "-s", "keep", "sleep", "600"])
        .output()
        .unwrap();
    assert!(started.status.success());
    setup.publish(&requested(42));

    setup.start();

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);
    let seen = fs::read_to_string(setup.dir.join("fake/xdg.log")).unwrap();
    assert_eq!(seen, setup.tmux.path().to_str().unwrap());
}

#[test]
fn a_run_starts_without_the_variables_of_the_claude_session_that_started_the_daemon() {
    let mut setup = Setup::new("nested-env");
    setup.publish(&requested(42));

    setup.start();

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);
    let env = fs::read_to_string(setup.dir.join("fake/env.log")).unwrap();
    let names: Vec<_> = env.lines().collect();
    assert!(names.contains(&"PRIORY_HOME"), "{names:?}");
    let session = [
        "CLAUDECODE",
        "CLAUDE_CODE_ENTRYPOINT",
        "CLAUDE_CODE_EXECPATH",
        "CLAUDE_CODE_SESSION_ID",
        "CLAUDE_CODE_CHILD_SESSION",
        "CLAUDE_CODE_SESSION_ATTENDED",
        "CLAUDE_CODE_CHILD_NOTES_DIR",
        "CLAUDE_CODE_MESSAGING_SOCKET",
        "CLAUDE_CODE_MESSAGING_TOKEN",
        "CLAUDE_CODE_BRIDGE_SESSION_ID",
        "CLAUDE_PID",
        "CLAUDE_EFFORT",
    ];
    let leaked: Vec<_> = session.iter().filter(|name| names.contains(name)).collect();
    assert!(leaked.is_empty(), "{leaked:?} leaked: {names:?}");
    assert!(names.contains(&"CLAUDE_CODE_USE_BEDROCK"), "{names:?}");
}
