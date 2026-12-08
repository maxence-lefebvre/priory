use super::*;

#[test]
fn bench_capture_refuses_a_task_with_no_irreversible_step_or_no_start_commit() {
    let setup = scored_task("capture-refused");
    let factory = setup.dir.join("factory");
    let into = setup.dir.join("case");
    let capture = || {
        setup.priory(&[
            "bench",
            "capture",
            factory.to_str().unwrap(),
            "1",
            "--into",
            into.to_str().unwrap(),
        ])
    };

    let unbounded = capture();
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.execute("UPDATE tasks SET base_sha = NULL WHERE id = 1", [])
        .unwrap();
    let unstarted = capture();

    assert!(!unbounded.status.success(), "{unbounded:?}");
    assert_eq!(
        String::from_utf8_lossy(&unbounded.stderr),
        "priory bench capture: task 1 reached no irreversible step and did not stop, so a replay of it would have no end\n"
    );
    assert!(!unstarted.status.success(), "{unstarted:?}");
    assert_eq!(
        String::from_utf8_lossy(&unstarted.stderr),
        "priory bench capture: task 1 has no start commit: it began before Priory stored one\n"
    );
    assert!(!into.exists(), "a refused capture wrote {}", into.display());
}

#[test]
fn bench_capture_takes_a_failed_task_up_to_the_step_it_stopped_at() {
    let setup = scored_task("capture-failed");
    let factory = setup.dir.join("factory");
    let into = setup.dir.join("case");
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.execute(
        "UPDATE tasks SET state = 'failed', step = 'implement', reason = 'cargo test failed' WHERE id = 1",
        [],
    )
    .unwrap();

    let output = setup.priory(&[
        "bench",
        "capture",
        factory.to_str().unwrap(),
        "1",
        "--into",
        into.to_str().unwrap(),
    ]);

    assert!(output.status.success(), "{output:?}");
    let case = fs::read_to_string(into.join("case.toml")).unwrap();
    assert!(case.contains("\nends_at = \"implement\"\n"), "{case}");
    assert!(
        case.contains("path = [\"plan:ready\", \"implement:passed\"]"),
        "{case}"
    );
}

#[test]
fn patterns_capture_turns_each_task_of_a_pattern_into_a_case() {
    let setup = scored_task("capture-pattern");
    let factory = setup.dir.join("factory");
    let into = setup.dir.join("cases");
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.execute(
        "UPDATE tasks SET state = 'failed', step = 'implement', reason = 'cargo test failed' WHERE id = 1",
        [],
    )
    .unwrap();
    let found = setup.priory(&["patterns", "find", factory.to_str().unwrap()]);
    assert!(found.status.success(), "{found:?}");
    let listed = setup.priory(&["patterns", "--all", "--json"]);
    let listed: serde_json::Value = serde_json::from_slice(&listed.stdout).unwrap();
    let id = listed[0]["id"].as_str().unwrap().to_owned();
    let capture = || {
        setup.priory(&[
            "patterns",
            "capture",
            factory.to_str().unwrap(),
            &id,
            "--into",
            into.to_str().unwrap(),
        ])
    };

    let first = capture();
    let again = capture();

    assert!(first.status.success(), "{first:?}");
    let folder = into.join("task-1");
    assert_eq!(
        String::from_utf8_lossy(&first.stdout),
        format!(
            "captured task 1 into {}: 0 gh answer(s), 0 answer(s), complete\n",
            folder.display()
        )
    );
    assert!(folder.join("case.toml").exists());
    assert!(!again.status.success(), "{again:?}");
    assert_eq!(
        String::from_utf8_lossy(&again.stdout),
        format!("skipped task 1: {} already exists\n", folder.display())
    );
    assert_eq!(
        String::from_utf8_lossy(&again.stderr),
        format!("priory patterns capture: no task of pattern {id} could be captured\n")
    );
}

/// The scratch folder a replay printed.
fn scratch_of(stdout: &str) -> PathBuf {
    stdout
        .lines()
        .find_map(|line| line.strip_prefix("scratch: "))
        .map(PathBuf::from)
        .unwrap_or_else(|| panic!("no scratch line in {stdout}"))
}

#[test]
fn bench_replay_plays_a_case_from_its_start_commit_to_its_irreversible_step_and_never_runs_it() {
    let (setup, case, start) = replayable("replay-reached", 1);
    setup.calls(&[result("passed")]);

    let output = setup.replay(&case, &["--budget", "1"]);

    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{output:?}");
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(
        lines[0],
        "estimate: $0.0000 of a $1.0000 budget, plus at most $0.0000 if it ends inside a turn of 30m"
    );
    assert_eq!(lines[2], "answer: approve approved");
    assert_eq!(lines[3], "ending: reached publish");
    // The fake's first turn: 101 input, 11 output, 1001 cache read and 50+1 cache write tokens.
    assert!(
        lines[4].starts_with("spent: $0.0012 of $1.0000 in "),
        "{stdout}"
    );
    assert_eq!(lines[5..], ["gh calls not recorded: 1", "  gh pr list"]);
    let where_ = setup.replay_log("where");
    let scratch = scratch_of(&stdout);
    assert_eq!(
        where_[0], start,
        "the run did not start from the case's start commit"
    );
    assert!(
        Path::new(&where_[1]).starts_with(&scratch),
        "the run worked in {}, outside the scratch folder {}",
        where_[1],
        scratch.display()
    );
    assert!(!scratch.exists(), "the replay left {}", scratch.display());
    assert_eq!(
        setup.replay_log("gh"),
        [
            "{\"title\":\"Add a widget\"} exit 0",
            "gh: not recorded in this case: pr list",
            " exit 1"
        ]
    );
    let env = setup.replay_log("env");
    for dropped in ["GH_TOKEN", "FAKE_DIR"] {
        assert!(
            !env.iter().any(|name| name == dropped),
            "{dropped} reached the run: {env:?}"
        );
    }
    // The run gets the scratch copy of the factory, never the person's own.
    let factory = setup.replay_log("factory");
    assert!(
        Path::new(&factory[0]).starts_with(&scratch),
        "the run's PRIORY_FACTORY is {factory:?}, outside the scratch folder {}",
        scratch.display()
    );
    assert!(
        !setup.dir.join("home/worktrees").exists(),
        "the replay worked in this machine's own worktrees"
    );
}

#[test]
fn bench_replay_cancels_the_task_once_a_turn_spends_past_the_budget() {
    let (setup, case, _) = replayable("replay-over", 1);
    setup.calls(&[result("passed")]);

    let output = setup.replay(&case, &["--budget", "0.0005"]);

    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{output:?}");
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(
        lines[2..4],
        ["Incomplete", "ending: over budget"],
        "{stdout}"
    );
    assert!(
        lines[4].starts_with("spent: $0.0012 of $0.0005 in "),
        "{stdout}"
    );
    assert!(
        !stdout.contains("answer:"),
        "the replay went on past its budget: {stdout}"
    );
    assert!(!scratch_of(&stdout).exists());
}

#[test]
fn bench_replay_ends_incomplete_on_a_turn_whose_tokens_it_cannot_read() {
    let (setup, case, _) = replayable("replay-unknown", 1);
    setup.calls(&[result("passed")]);
    fs::write(setup.dir.join("fake/no-transcript"), "").unwrap();

    let output = setup.replay(&case, &["--budget", "1"]);

    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{output:?}");
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(
        lines[2..4],
        [
            "Incomplete",
            "ending: cost unknown: step implement ended with no tokens"
        ],
        "{stdout}"
    );
    assert!(!scratch_of(&stdout).exists());
}

#[test]
fn bench_replay_ends_a_turn_past_its_turn_timeout() {
    let (setup, case, _) = replayable("replay-timeout", 1);
    setup.calls(&[result("passed")]);
    setup.hold("hold-call");

    let output = setup.replay(&case, &["--budget", "1", "--turn-timeout", "3s"]);

    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{output:?}");
    assert!(stdout.contains("\nending: timed out\n"), "{stdout}");
    assert!(stdout.starts_with("estimate: $0.0000 of a $1.0000 budget, plus at most $0.0000 if it ends inside a turn of 3s\n"), "{stdout}");
    assert!(!scratch_of(&stdout).exists());
}

/// Kills, on drop, every process a replay's scratch folder `0` started, so a failed test leaks none.
struct Started(PathBuf);

impl Drop for Started {
    fn drop(&mut self) {
        let found = tmux_dir::inheriting(&self.0).unwrap_or_default();
        if !found.is_empty() {
            let _ = harness::command("kill").arg("-9").args(&found).output();
        }
    }
}

/// The `priory daemon` among `pids`, by its command line.
fn daemon_of(pids: &[String]) -> Option<String> {
    pids.iter()
        .find(|pid| {
            fs::read(format!("/proc/{pid}/cmdline"))
                .is_ok_and(|line| line.split(|byte| *byte == 0).any(|arg| arg == b"daemon"))
        })
        .cloned()
}

#[test]
fn bench_replay_killed_with_sigkill_takes_its_daemon_and_agents_down_and_the_next_replay_sweeps_its_folder()
 {
    if !Path::new("/proc/self/environ").exists() {
        eprintln!("skipped: this host has no /proc to find the replay's daemon");
        return;
    }
    let (setup, case, _) = replayable("replay-killed", 1);
    setup.calls(&[result("passed")]);
    setup.hold("hold-call");
    let factory = setup.dir.join("factory");
    let args = |timeout| {
        let mut args = vec!["replay", factory.to_str().unwrap(), case.to_str().unwrap()];
        args.extend(["--budget", "1", "--turn-timeout", timeout]);
        args
    };
    let mut replay = setup.start_bench(&args("10m"));
    let scratch = setup
        .tmux
        .path()
        .join(format!("priory-replay-{}", replay.id()));
    let _started = Started(scratch.clone());
    setup.until_faked("replay/where");
    let running = || tmux_dir::inheriting(&scratch).unwrap();
    let started = running();
    assert!(
        started.len() > 1,
        "only the daemon runs, no tmux server or agent: {started:?}"
    );
    let daemon =
        daemon_of(&started).unwrap_or_else(|| panic!("no daemon runs in {}", scratch.display()));

    replay.kill().unwrap();
    replay.wait().unwrap();

    // An exiting daemon no longer reads as running, but keeps its pid until it is reaped.
    let gone = || priory_runtime::owner::started(&daemon).is_none() && running().is_empty();
    let deadline = Instant::now() + Duration::from_secs(10);
    while !gone() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(
        priory_runtime::owner::started(&daemon).is_none(),
        "the daemon {daemon} outlived its replay by 10s"
    );
    assert_eq!(
        running(),
        Vec::<String>::new(),
        "the tmux server or an agent of the killed replay outlived it by 10s"
    );
    let next = setup.bench(&args("3s"), Duration::from_secs(120));
    assert!(next.status.success(), "{next:?}");
    assert!(
        !scratch.exists(),
        "the next replay left {}",
        scratch.display()
    );
}

#[test]
fn bench_replay_refuses_an_estimate_over_its_budget_or_a_model_with_no_price() {
    let (setup, case, _) = replayable("replay-refused", 2_000_000);

    let over = setup.replay(&case, &["--budget", "1"]);
    fs::write(setup.dir.join("factory/prices.toml"), "").unwrap();
    let unpriced = setup.replay(&case, &["--budget", "1"]);
    let unbudgeted = setup.replay(&case, &[]);

    assert!(!over.status.success(), "{over:?}");
    assert_eq!(
        String::from_utf8_lossy(&over.stdout),
        "estimate: $2.0000 of a $1.0000 budget, plus at most $60.0000 if it ends inside a turn of 30m\n"
    );
    assert_eq!(
        String::from_utf8_lossy(&over.stderr),
        "priory bench replay: the estimate, $2.0000, is over the $1.0000 budget: give --budget 2.00 or more\n"
    );
    assert!(!unpriced.status.success(), "{unpriced:?}");
    assert_eq!(
        String::from_utf8_lossy(&unpriced.stderr),
        "priory bench replay: prices.toml has no price for haiku, the model of step implement: a cap in dollars needs every price\n"
    );
    assert_eq!(
        String::from_utf8_lossy(&unbudgeted.stderr),
        "priory bench replay: give --budget USD, the most the replay may spend\n"
    );
    assert!(
        fs::read_dir(setup.tmux.path()).unwrap().next().is_none(),
        "a refused replay made a scratch folder"
    );
}

/// A replayable case inside a factory that is a Git repository: its first commit holds an
/// `outcome` scorer and a benchmark of the case, and its second changes the workflow's prompt.
/// Returns the setup, the benchmark file and the two commits.
fn benchmarked(name: &str) -> (Setup, PathBuf, String, String) {
    let (setup, case, _) = replayable(name, 1);
    let factory = setup.dir.join("factory");
    let cases = factory.join("benchmarks/cases/one");
    fs::create_dir_all(cases.join("gh")).unwrap();
    for file in ["case.toml", "answers.toml", "gh/001.toml"] {
        fs::copy(case.join(file), cases.join(file)).unwrap();
    }
    fs::create_dir_all(factory.join("scorers")).unwrap();
    fs::write(
        factory.join("scorers/passed.toml"),
        "description = \"Passed.\"\non = \"result\"\nkind = \"outcome\"\nexpect = [\"passed\"]\n",
    )
    .unwrap();
    let file = factory.join("benchmarks/smoke.toml");
    fs::write(
        &file,
        "description = \"One case.\"\nworkflow = \"implement\"\nprimary = \"passed\"\ncases = [\"cases/one\"]\n",
    )
    .unwrap();
    let commit = |message: &str| {
        setup.git(&factory, &["add", "-A"]);
        setup.git(
            &factory,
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
        setup
            .git(&factory, &["rev-parse", "HEAD"])
            .trim()
            .to_owned()
    };
    setup.git(&factory, &["init", "-q", "-b", "main"]);
    let base = commit("base");
    let workflow = factory.join("workflows/implement.toml");
    let changed = fs::read_to_string(&workflow).unwrap().replace(
        "Implement the issue.",
        "Implement the issue, then run the tests.",
    );
    fs::write(&workflow, changed).unwrap();
    let head = commit("head");
    (setup, file, base, head)
}

#[test]
fn bench_compares_two_commits_in_pairs_and_marks_a_second_comparison_a_repeat() {
    let (setup, file, base, head) = benchmarked("bench-compare");
    // Each comparison's one pair runs the base first: it fails, and the head passes.
    setup.calls(&[
        result("failed"),
        result("passed"),
        result("failed"),
        result("passed"),
    ]);
    let args = [
        file.to_str().unwrap(),
        "--base",
        &base,
        "--head",
        &head,
        "--budget",
        "1",
        "--runs",
        "1",
    ];

    let first = setup.bench(&args, Duration::from_secs(240));
    let second = setup.bench(&args, Duration::from_secs(240));

    let (first, second) = (
        String::from_utf8_lossy(&first.stdout).into_owned(),
        String::from_utf8_lossy(&second.stdout).into_owned(),
    );
    let lines: Vec<&str> = first.lines().collect();
    assert_eq!(
        lines[..4],
        [
            "estimate: $0.0000 of a $1.0000 budget, plus at most $0.0000 if it ends inside a turn of 30m",
            "one pair 1: base stopped, $0.0012",
            "one pair 1: head reached publish, $0.0012",
            "",
        ],
        "{first}"
    );
    let (short_base, short_head) = (&base[..7], &head[..7]);
    assert_eq!(
        lines[4..9],
        [
            format!(
                "benchmark smoke, base {short_base}, head {short_head}, comparison 1 of these commits"
            )
            .as_str(),
            "1 case, 1 pair each, 0 pairs dropped, $0.00 of $1",
            "",
            "scorer  base  errors  head  errors  mean diff  won  tied  lost  verdict",
            "passed  0/1   0       1/1   0       +100.0     1    0     0     too few cases",
        ],
        "{first}"
    );
    assert_eq!(
        lines[10],
        "side  reached publish  stopped  median cost  median time"
    );
    assert!(
        lines[11].starts_with("base  0                1        $0.00"),
        "{first}"
    );
    assert!(
        lines[12].starts_with("head  1                0        $0.00"),
        "{first}"
    );
    assert!(
        second.contains(
            "comparison 2 of these commits, a repeat: the first complete comparison gave the verdict\n"
        ),
        "{second}"
    );
    assert!(
        second
            .contains("\npassed  0/1   0       1/1   0       +100.0     1    0     0     repeat\n"),
        "{second}"
    );
    let records = compared(&setup);
    assert_eq!(records.len(), 2);
    assert_eq!(records[0]["data"]["base"], base);
    assert_eq!(records[0]["data"]["head"], head);
    assert_eq!(records[0]["data"]["complete"], true);
    assert_eq!(records[0]["data"]["verdict"], "too few cases");
    assert_eq!(records[1]["data"]["repeat"], true);
    assert_eq!(records[1]["data"]["verdict"], serde_json::Value::Null);
    let left: Vec<PathBuf> = fs::read_dir(setup.tmux.path())
        .unwrap()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.to_string_lossy().contains("priory-"))
        .collect();
    assert!(left.is_empty(), "the comparison left {left:?}");
}

#[test]
fn bench_leaves_out_a_judge_that_is_not_calibrated_and_prices_and_shows_a_calibrated_one() {
    let (setup, file, base, _) = benchmarked("bench-judges");
    let factory = setup.dir.join("factory");
    judge_scorer(&setup, "0.8");
    fs::copy(
        factory.join("scorers/asked.toml"),
        factory.join("scorers/other.toml"),
    )
    .unwrap();
    fs::write(
        &file,
        "description = \"One case.\"\nworkflow = \"implement\"\nprimary = \"passed\"\nscorers = [\"asked\", \"other\"]\ncases = [\"cases/one\"]\n",
    )
    .unwrap();
    setup.git(&factory, &["add", "-A"]);
    setup.git(
        &factory,
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit",
            "-qm",
            "judges",
        ],
    );
    let head = setup
        .git(&factory, &["rev-parse", "HEAD"])
        .trim()
        .to_owned();
    judge_answers(&setup, &AGREE_NINE);
    assert!(calibrate(&setup, &["--budget", "1"]).status.success());
    setup.calls(&[result("failed"), result("passed")]);

    let output = setup.bench(
        &[
            file.to_str().unwrap(),
            "--base",
            &base,
            "--head",
            &head,
            "--budget",
            "1",
            "--runs",
            "1",
        ],
        Duration::from_secs(240),
    );

    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{output:?}");
    assert!(
        stdout.starts_with("estimate: $0.0042 of a $1.0000 budget"),
        "{stdout}"
    );
    assert!(
        stdout.contains("\njudge asked: opus, agreed on 9/10 labeled cases\nleft out on both sides: other: not calibrated: no agreement stored for this prompt, model and cases: run priory score --calibrate other\n"),
        "{stdout}"
    );
    assert!(stdout.contains("\nasked   "), "{stdout}");
    assert!(!stdout.contains("\nother "), "{stdout}");
    assert_eq!(
        judge_prompts(&setup).len(),
        10,
        "a replay's result names no commit, so the judge was not called"
    );
}

#[test]
fn bench_refuses_an_estimate_over_its_budget_and_names_the_runs_that_fit() {
    let (setup, file, base, head) = benchmarked("bench-refused");
    fs::write(
        setup.dir.join("factory/benchmarks/cases/one/case.toml"),
        fs::read_to_string(setup.dir.join("factory/benchmarks/cases/one/case.toml"))
            .unwrap()
            .replace("input = 1,", "input = 1000000,"),
    )
    .unwrap();
    setup.git(&setup.dir.join("factory"), &["add", "-A"]);
    setup.git(
        &setup.dir.join("factory"),
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit",
            "-qm",
            "dear",
        ],
    );
    let dear = setup.git(&setup.dir.join("factory"), &["rev-parse", "HEAD"]);

    let over = setup.bench(
        &[
            file.to_str().unwrap(),
            "--base",
            &base,
            "--head",
            dear.trim(),
            "--budget",
            "5",
        ],
        Duration::from_secs(60),
    );
    let unbudgeted = setup.bench(
        &[file.to_str().unwrap(), "--base", &base, "--head", &head],
        Duration::from_secs(60),
    );

    assert!(!over.status.success(), "{over:?}");
    assert_eq!(
        String::from_utf8_lossy(&over.stderr),
        "priory bench: the estimate, $6.0000, is over the $5.0000 budget: give --runs 2, or --budget 6.00 or more\n"
    );
    assert_eq!(
        String::from_utf8_lossy(&unbudgeted.stderr),
        "priory bench: give --budget USD, the most the comparison may spend\n"
    );
    assert!(compared(&setup).is_empty());
    assert!(
        fs::read_dir(setup.tmux.path()).unwrap().next().is_none(),
        "a refused comparison left a scratch folder"
    );
}
