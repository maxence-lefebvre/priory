use super::*;

#[test]
fn an_outcome_that_needs_a_passing_gate_is_refused_with_no_gate_run() {
    let setup = Setup::proving("proof-none", "true", "passed");

    let (text, error) = setup.proved();

    assert!(error, "{text}");
    assert_eq!(
        text,
        format!(
            "outcome passed needs a gate that passed at the head {}, and no gate ran for task 1: run `priory gate` in the worktree, then send the result again",
            setup.head()
        )
    );
}

#[test]
fn an_outcome_whose_gate_passed_at_the_head_is_accepted_and_the_trace_keeps_the_gate_run() {
    let setup = Setup::proving("proof-passed", "test -e README.md", "passed");
    assert_eq!(
        setup.typed()[0],
        format!(
            "{} Before outcome passed, run `priory gate` in the worktree: Priory takes it only once the gate passed at the head commit.\n",
            prompted("Implement the issue.", "failed, passed")
        )
    );

    let gate = setup.gate();

    assert!(
        gate.status.success(),
        "{}",
        String::from_utf8_lossy(&gate.stderr)
    );
    let (text, error) = setup.proved();
    assert!(!error, "{text}");
    let trace = setup.priory(&["trace"]);
    let ran: Vec<serde_json::Value> = String::from_utf8(trace.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .filter(|record: &serde_json::Value| record["type"] == "factory.gate.ran")
        .collect();
    assert_eq!(ran.len(), 1, "{ran:?}");
    assert_eq!(
        [
            &ran[0]["data"]["task"],
            &ran[0]["data"]["step"],
            &ran[0]["data"]["commit"],
            &ran[0]["data"]["exit"]
        ],
        [
            &json!("1"),
            &json!("implement"),
            &json!(setup.head()),
            &json!(0)
        ]
    );
}

#[test]
fn an_outcome_whose_last_gate_run_failed_is_refused_with_its_exit() {
    let setup = Setup::proving("proof-failed", "exit 3", "passed");

    let gate = setup.gate();

    assert_eq!(gate.status.code(), Some(3));
    let (text, error) = setup.proved();
    assert!(error, "{text}");
    assert_eq!(
        text,
        format!(
            "outcome passed needs a gate that passed at the head {}, and the last gate run at it exited 3: run `priory gate` in the worktree, then send the result again",
            setup.head()
        )
    );
}

/// A gate whose `acquire` gives up after 1s behind a grant of 40 GB, once `wait` exists in the
/// worktree, and passes before that. It exits 2, as `make` does for any failed command.
fn giving_up(name: &str) -> (Setup, Child) {
    let gate = format!(
        "test ! -e ../wait || {} memory acquire --gb 40 -- true || exit 2",
        env!("CARGO_BIN_EXE_priory")
    );
    let mut setup = Setup::with_workflow(name, PROVED);
    let factory = format!("name = \"demo\"\ngate = {gate:?}\n\n[memory]\ngive_up_after = \"1s\"\n");
    fs::write(setup.dir.join("factory/factory.toml"), factory).unwrap();
    setup.calls(&[result("passed")]);
    setup.hold("hold-call");
    setup.publish(&requested(42));
    setup.start();
    setup.written("fake/submitted");
    setup.hold("hold-a");
    let a = acquire(&setup, "40", &held("a"));
    setup.until("memory", |rows| rows.len() == 1 && rows[0][2] == "held");
    (setup, a)
}

/// Runs the gate until its `acquire` gives up, then ends the grant before it.
fn gate_gives_up(setup: &Setup, a: Child) {
    fs::write(setup.dir.join("home/worktrees/owner/repo/wait"), "").unwrap();

    let gate = setup.gate();

    setup.release("hold-a");
    assert!(a.wait_with_output().unwrap().status.success());
    let stderr = String::from_utf8_lossy(&gate.stderr);
    assert_eq!(gate.status.code(), Some(2), "{stderr}");
    assert_eq!(
        stderr.lines().last(),
        Some("priory gate: not recorded: a command in the gate gave up its wait for memory")
    );
}

#[test]
fn a_gate_that_gives_up_after_one_that_passed_keeps_the_pass() {
    let (setup, a) = giving_up("proof-gave-up-later");
    assert!(setup.gate().status.success());

    gate_gives_up(&setup, a);

    let (text, error) = setup.proved();
    assert!(!error, "{text}");
}

#[test]
fn a_gate_that_gives_up_is_no_gate_run() {
    let (setup, a) = giving_up("proof-gave-up");

    gate_gives_up(&setup, a);

    let (text, error) = setup.proved();
    assert!(error && text.contains("no gate ran for task 1"), "{text}");
}

#[test]
fn a_gate_that_exits_75_by_itself_is_a_failed_run() {
    let setup = Setup::proving("proof-own-75", "exit 75", "passed");

    assert_eq!(setup.gate().status.code(), Some(75));

    let (text, error) = setup.proved();
    assert!(
        error && text.contains("the last gate run at it exited 75"),
        "{text}"
    );
}

#[test]
fn an_outcome_whose_gate_passed_at_an_older_commit_is_refused() {
    let setup = Setup::proving("proof-older", "true", "passed");
    assert!(setup.gate().status.success());
    let older = setup.head();
    let worktree = setup.dir.join("home/worktrees/owner/repo/1");
    let committed = git(&worktree)
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            "more",
        ])
        .status()
        .unwrap();
    assert!(committed.success());

    let (text, error) = setup.proved();

    assert!(error, "{text}");
    assert_eq!(
        text,
        format!(
            "outcome passed needs a gate that passed at the head {}, and the last gate run for task 1 was at another commit, {older}: run `priory gate` in the worktree, then send the result again",
            setup.head()
        )
    );
}

#[test]
fn an_outcome_with_no_proof_is_accepted_with_no_gate_run() {
    let setup = Setup::proving("proof-unasked", "false", "failed");

    let (text, error) = setup.proved();

    assert!(!error, "{text}");
    assert_eq!(
        text,
        "result stored: the task moves to stop when this turn ends"
    );
}

#[test]
fn a_gate_in_a_worktree_away_from_the_branch_head_runs_nothing_and_records_nothing() {
    let setup = Setup::proving("proof-detached", "touch ran", "passed");
    let worktree = setup.dir.join("home/worktrees/owner/repo/1");
    let head = setup.head();
    for args in [
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            "more",
        ][..],
        &["checkout", "-q", "--detach", &head],
    ] {
        assert!(git(&worktree).args(args).status().unwrap().success());
    }

    let gate = setup.gate();

    assert_eq!(gate.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&gate.stderr),
        format!(
            "priory gate: the worktree is at {head}, not at the head of its branch, {}: check out the branch, then run it again\n",
            git(&worktree)
                .args(["rev-parse", "priory/1"])
                .output()
                .map(|out| String::from_utf8(out.stdout).unwrap().trim().to_owned())
                .unwrap()
        )
    );
    assert!(!worktree.join("ran").exists());
    let (text, error) = setup.proved();
    assert!(error && text.contains("no gate ran for task 1"), "{text}");
}

/// A gate that prints `error: run N` to stderr, N counting its runs from 1, and exits 1.
const COUNTING: &str = "n=$(($(cat ../runs 2>/dev/null || echo 0) + 1)); echo $n > ../runs; echo \"error: run $n\" >&2; exit 1";

/// The `factory.loop.stopped` records of the trace.
fn stops(setup: &Setup) -> Vec<serde_json::Value> {
    setup
        .trace()
        .into_iter()
        .filter(|record| record["type"] == "factory.loop.stopped")
        .map(|record| record["data"].clone())
        .collect()
}

#[test]
fn a_gate_that_fails_twice_the_same_way_asks_a_person_and_its_run_sleeps_on_the_ask() {
    let setup = Setup::proving(
        "stuck-same",
        "echo building; echo 'error: x' >&2; exit 1",
        "passed",
    );
    assert_eq!(setup.gate().status.code(), Some(1));

    let gate = setup.gate();

    let stderr = String::from_utf8_lossy(&gate.stderr);
    assert_eq!(gate.status.code(), Some(1), "{stderr}");
    assert_eq!(String::from_utf8_lossy(&gate.stdout), "building\n");
    assert_eq!(
        stderr.lines().last().unwrap(),
        format!(
            "priory gate: gate run recorded for task 1: exit 1 at {}; the gate failed as its run before did, with exit 1: error: x. A person decides what comes next: end your turn now, and the answer comes as your next prompt.",
            setup.head()
        )
    );
    let asks = setup.open_asks();
    assert_eq!(asks.len(), 1, "{asks:?}");
    assert!(
        asks[0]["id"].as_str().unwrap().starts_with("stuck-1-"),
        "{asks:?}"
    );
    assert_eq!(asks[0]["title"], "stuck: exit 1: error: x");
    assert_eq!(
        asks[0]["question"],
        "The gate failed twice in a row the same way, with exit 1: error: x. What should the worker do?"
    );
    assert_eq!(asks[0]["options"], json!(["try again", "stop"]));
    let stops = stops(&setup);
    assert_eq!(stops.len(), 1, "{stops:?}");
    assert_eq!(stops[0]["reason"], "stuck");
    assert_eq!(stops[0]["task"], "1");
    assert_eq!(stops[0]["run"], "1");
    assert_eq!(stops[0]["ask"], asks[0]["id"]);
    assert_eq!(stops[0]["signature"], json!(["exit 1: error: x"]));
    assert_eq!(stops[0]["attempts"], json!([setup.head(), setup.head()]));
    let (text, error) = setup.proved();
    assert!(error, "{text}");
    setup.until("runs", |rows| rows[0][7] == "asleep");
    assert_eq!(setup.rows("tasks")[0][4], "asleep");
}

#[test]
fn a_gate_that_fails_with_another_line_or_no_error_line_asks_nobody() {
    for (name, gate) in [
        ("stuck-other", COUNTING),
        ("stuck-unnamed", "echo 'tests failed'; exit 1"),
    ] {
        let setup = Setup::proving(name, gate, "passed");

        for _ in 0..3 {
            let gate = setup.gate();
            let stderr = String::from_utf8_lossy(&gate.stderr);
            assert_eq!(gate.status.code(), Some(1), "{stderr}");
            assert!(!stderr.contains("A person decides"), "{stderr}");
        }

        assert!(setup.open_asks().is_empty(), "{name}");
        assert!(stops(&setup).is_empty(), "{name}");
    }
}

#[test]
fn the_first_failure_after_an_answer_asks_nobody() {
    let setup = Setup::proving("stuck-answered", "echo 'error: x' >&2; exit 1", "passed");
    setup.gate();
    setup.gate();
    setup.proved();
    setup.until("runs", |rows| rows[0][7] == "asleep");
    setup.calls(&[result("passed")]);
    setup.hold("hold-call");

    let answered = setup.priory(&["answer", "1", "try again", "--revision", "1"]);

    assert!(answered.status.success(), "{answered:?}");
    setup.until("runs", |rows| rows.len() == 2 && rows[1][7] == "-");
    let session = &setup.rows("runs")[1][4];
    let gate = setup
        .command(env!("CARGO_BIN_EXE_priory"))
        .env("PRIORY_SESSION", session)
        .arg("gate")
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&gate.stderr);
    assert_eq!(gate.status.code(), Some(1), "{stderr}");
    assert!(!stderr.contains("A person decides"), "{stderr}");
    assert!(setup.open_asks().is_empty());
    assert_eq!(stops(&setup).len(), 1);
}
