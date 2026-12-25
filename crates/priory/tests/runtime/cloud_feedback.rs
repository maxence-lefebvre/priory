use super::*;

/// How many times a cloud poll listed the session branches on `origin`.
fn polls(setup: &Setup) -> usize {
    fs::read_to_string(setup.dir.join("fake/git-ls-remotes"))
        .unwrap_or_default()
        .lines()
        .filter(|line| line.ends_with("refs/heads/claude/*"))
        .count()
}

#[test]
fn news_during_a_cloud_run_reaches_its_ask_and_keeps_the_push() {
    let mut setup = cloud("cloud-news", CLOUD);
    setup.publish(&linear_requested("ENG-7", "source"));
    setup.start();
    setup.cloud_started();
    setup.publish(&moved_to("Canceled", "canceled"));
    setup.until("inbox", |rows| rows.len() == 2 && rows[1][4] == "kept");
    setup.crash();
    setup.cloud_push(0);

    setup.start();

    setup.until_taken(|rows| rows.len() == 1);
    let task = task_json(&setup, "1");
    assert_eq!(task["results"][0]["outcome"], "pushed", "{task}");
    let text = task["asks"][0]["text"].as_str().unwrap();
    assert!(
        text.contains("ENG-7") && text.contains("Canceled"),
        "{text}"
    );
}

#[test]
fn a_duplicate_during_a_cloud_run_shows_its_ask_the_task_to_agree_with() {
    let mut setup = cloud("cloud-duplicate", CLOUD);
    setup.publish(&linear_requested("ENG-9", "first"));
    setup.start();
    setup.cloud_started();
    setup.publish(&linear_requested("ENG-7", "second"));
    setup.until("runs", |rows| {
        rows.iter().any(|row| row[4] == "session_01Fake2")
    });
    setup.publish(&moved_to("Duplicate", "canceled"));
    setup.until("inbox", |rows| {
        rows.iter()
            .any(|row| row[1] == "linear.issue.state_changed")
    });
    setup.crash();
    setup.cloud_push(0);

    setup.start();

    setup.until_taken(|rows| rows.len() == 1);
    let task = task_json(&setup, "1");
    assert_eq!(task["results"][0]["outcome"], "pushed", "{task}");
    let text = task["asks"][0]["text"].as_str().unwrap_or_default();
    assert!(
        text.contains("Task 2 (linear:ENG-7) works on ENG-7, now a duplicate of ENG-9"),
        "{task}"
    );
}

#[test]
fn taking_a_cloud_push_hangs_off_the_tick() {
    let mut setup = cloud("cloud-take", CLOUD);
    setup.calls(&[result("passed"), result("passed")]);
    setup.publish(&requested(42));
    setup.local_task(43);
    setup.start();
    setup.until("tasks", |rows| with(rows, 4, "done") == 1);
    setup.cloud_started();
    setup.crash();
    setup.cloud_push(0);
    setup.hold("git-hang-merge");
    setup.start();
    setup.written("fake/git-merging");

    setup.local_task(44);

    let deadline = Instant::now() + Duration::from_secs(30);
    while with(&setup.rows("tasks"), 4, "done") < 2 {
        assert!(Instant::now() < deadline, "the local task waits for git");
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn a_push_of_a_cancelled_cloud_run_moves_nothing() {
    let mut setup = cloud("cloud-cancel-take", CLOUD);
    let worktree = setup.dir.join("home/worktrees/owner/repo/1");
    setup.publish(&requested(42));
    setup.start();
    setup.cloud_started();
    setup.crash();
    setup.cloud_push(0);
    let polled = polls(&setup);
    setup.start();
    // The first poll after the start only sees the push. The second checks the worktree before it
    // takes it.
    let deadline = Instant::now() + Duration::from_secs(60);
    while polls(&setup) == polled {
        assert!(Instant::now() < deadline, "no poll after the start");
        std::thread::sleep(Duration::from_millis(50));
    }
    setup.hold("git-hang-status");
    setup.written("fake/git-status-held");

    let cancelled = setup.priory(&["cancel", "1"]);
    assert!(cancelled.status.success(), "{cancelled:?}");
    setup.until("tasks", |rows| rows[0][4] == "dropped");
    std::thread::sleep(Duration::from_secs(2));
    setup.release("git-hang-status");

    std::thread::sleep(Duration::from_secs(3));
    assert!(!worktree.join("cloud.txt").exists());
}

#[test]
fn a_slow_worktree_check_delays_a_cloud_start_and_blocks_nothing() {
    let mut setup = cloud("cloud-slow", CLOUD);
    setup.settings(&format!("command_timeout = \"8s\"\n{CLOUD_ON}"));
    setup.cloned();
    setup.hold("git-hang-status");
    setup.publish(&requested(42));

    setup.start();

    let tasks = setup.until("tasks", |rows| {
        with(
            rows,
            7,
            "waits to check its worktree again: git was too slow 1 of 5 times",
        ) == 1
    });
    assert_ne!(tasks[0][4], "blocked");
    setup.release("git-hang-status");
    setup.settings(CLOUD_ON);
    // The wait is a minute, and a restart forgets it.
    setup.crash();
    setup.start();
    setup.cloud_started();
}

#[test]
fn a_cloud_start_pushes_its_branch_and_no_tag() {
    let mut setup = cloud("cloud-tags", CLOUD);
    let worktree = setup.dir.join("home/worktrees/owner/repo/1");
    setup.publish(&requested(42));
    setup.start();
    setup.cloud_started();
    setup.crash();
    setup.cloud_push(0);
    setup.start();
    setup.until_taken(|rows| rows.len() == 1);
    let bare = setup.dir.join("origin/owner/repo.git");
    for args in [
        &["config", "push.followTags", "true"][..],
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "tag",
            "-am",
            "Mine",
            "mine",
        ],
    ] {
        assert!(git(&worktree).args(args).status().unwrap().success());
    }

    let cancelled = setup.priory(&["cancel", "1"]);
    assert!(cancelled.status.success(), "{cancelled:?}");
    let revived = setup.priory(&["revive", "1", "--step", "implement"]);
    assert!(revived.status.success(), "{revived:?}");
    setup.until("runs", |rows| {
        rows.iter().any(|row| row[4] == "session_01Fake2")
    });

    assert_eq!(
        runtime_rev(&bare, "priory/1"),
        runtime_rev(&worktree, "HEAD")
    );
    let tags = git(&bare).args(["tag", "--list"]).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&tags.stdout), "");
}

#[test]
fn private_terms_stop_the_push_before_a_cloud_start() {
    let mut setup = cloud("cloud-private", CLOUD);
    setup.settings(&format!(
        "[private]\nrepos = [\"Owner/repo\"]\nterms = [{{ label = \"host\", text = [\"vault9\"] }}]\n{CLOUD_ON}"
    ));
    let worktree = setup.dir.join("home/worktrees/owner/repo/1");
    setup.publish(&requested(42));
    setup.hold("cloud-fail");
    setup.start();
    setup.until("runs", |rows| rows.first().is_some_and(|row| row[7] != "-"));
    fs::write(worktree.join("note.txt"), "on vault9\n").unwrap();
    for args in [
        &["add", "note.txt"][..],
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit",
            "-qm",
            "Note",
        ],
    ] {
        assert!(git(&worktree).args(args).status().unwrap().success());
    }
    setup.release("cloud-fail");
    // The failed start holds the next one back for a minute.
    setup.crash();
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.execute(
        "UPDATE runs SET ended = strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-1 hour')",
        [],
    )
    .unwrap();
    drop(db);
    setup.start();
    let deadline = Instant::now() + Duration::from_secs(30);
    while !setup
        .priory(&["revive", "1", "--step", "implement"])
        .status
        .success()
    {
        assert!(Instant::now() < deadline, "the daemon never listened");
        std::thread::sleep(Duration::from_millis(100));
    }

    let tasks = setup.until("tasks", |rows| rows[0][4] == "blocked");

    let reason = &tasks[0][7];
    assert!(reason.contains("rule host"), "{reason}");
    assert!(!reason.contains("vault9"), "{reason}");
    assert_eq!(setup.cloud_prompts().len(), 1);
    let held = runtime_rev(&setup.dir.join("origin/owner/repo.git"), "priory/1");
    let mine = runtime_rev(&worktree, "HEAD");
    assert_ne!(held, mine);
}

/// The commit `name` is at in `dir`.
fn runtime_rev(dir: &Path, name: &str) -> String {
    let output = git(dir).args(["rev-parse", name]).output().unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

#[test]
fn a_cloud_run_that_never_sends_session_start_starts_no_new_session() {
    let mut setup = cloud("cloud-silent", CLOUD);
    setup.publish(&requested(42));
    setup.start();
    setup.cloud_started();
    setup.crash();
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.execute(
        "UPDATE runs SET started = strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-1 hour')",
        [],
    )
    .unwrap();
    drop(db);

    setup.start();

    std::thread::sleep(Duration::from_secs(3));
    let runs = setup.rows("runs");
    assert_eq!((runs.len(), runs[0][7].as_str()), (1, "-"), "{runs:?}");
    assert_eq!(setup.cloud_prompts().len(), 1);
}

#[test]
fn a_live_cloud_run_counts_toward_its_lanes_window_cap() {
    let mut setup = windowed("cloud-window", "");
    fs::write(setup.dir.join("factory/workflows/implement.toml"), CLOUD).unwrap();
    fs::write(
        setup.dir.join("factory/agents/implementer/agent.md"),
        CLOUD_AGENT,
    )
    .unwrap();
    setup.settings(CLOUD_ON);
    setup.publish(&requested_lane(42, "a/x"));
    setup.publish(&requested_lane(43, "a/x"));

    start_at(&mut setup, MONDAY_10);

    setup.until("tasks", |rows| {
        rows.iter()
            .any(|row| row[7] == "waits for its lane: 1 of 1 running")
    });
    setup.cloud_started();
    assert_eq!(setup.cloud_prompts().len(), 1);
}

/// Task 1's cloud session pushed, a person approved and its pull request 7 is open. Returns once
/// `open-pr` ran.
fn cloud_pull_request(name: &str) -> Setup {
    cloud_pull_request_with(name, "")
}

/// `cloud_pull_request`, with `settings` in its `factory.toml` too.
fn cloud_pull_request_with(name: &str, settings: &str) -> Setup {
    let mut setup = cloud(name, CLOUD);
    setup.settings(&format!("{settings}{CLOUD_ON}"));
    setup.cloud_pushes("Add the widget\n");
    setup.publish(&requested(42));
    setup.start();
    setup.until_taken(|rows| rows.len() == 1);
    let answered = setup.priory(&["answer", "1", "open", "--revision", "1"]);
    assert!(answered.status.success(), "{answered:?}");
    setup.until("actions", |rows| rows.len() == 1);
    setup
}

#[test]
fn feedback_on_a_cloud_tasks_pull_request_reaches_its_session_as_one_message() {
    let setup = cloud_pull_request("cloud-feedback-round");
    let opened = setup.pushed("priory/1");
    fs::write(
        setup.dir.join("fake/cloud-push-later"),
        "Split the parser\n",
    )
    .unwrap();

    setup.publish(&changes_requested());

    setup.until("runs", |rows| {
        rows.len() == 2 && !["", "-"].contains(&rows[1][6].as_str())
    });
    let wakes = setup.cloud_wakes();
    assert_eq!(wakes.len(), 1, "one message: {wakes:?}");
    let (session, message) = wakes[0].split_once('\n').unwrap();
    assert_eq!(session, "session_01Fake1", "{wakes:?}");
    assert!(message.contains("Two things."), "{message}");
    assert!(message.contains("Implement the issue."), "{message}");
    assert!(!message.contains("git push origin HEAD:"), "{message}");
    assert_ne!(
        run_token(message),
        run_token(&setup.cloud_prompts()[0]),
        "a token of its own"
    );
    assert_eq!(setup.cloud_prompts().len(), 1, "no second claude --cloud");
    let runs = setup.rows("runs");
    assert_eq!(runs[1][4], "session_01Fake1", "{runs:?}");
    let task = task_json(&setup, "1");
    assert_eq!(task["results"][1]["summary"], "Split the parser", "{task}");
    let worktree = setup.dir.join("home/worktrees/owner/repo/1");
    let head = git(&worktree)
        .args(["log", "-1", "--format=%s"])
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8(head.stdout).unwrap().trim(),
        "Split the parser"
    );
    assert_eq!(
        setup.pushed("priory/1"),
        opened,
        "the pull request waits for open-pr"
    );
}

#[test]
fn a_feedback_round_on_a_reused_cloud_session_carries_the_brief_once() {
    let mut setup = cloud_after_a_brief("cloud-feedback-brief");
    setup.cloud_pushes("Add the widget\n");
    setup.publish(&requested(42));
    setup.start();
    setup.until_taken(|rows| rows.len() == 1);
    let answered = setup.priory(&["answer", "1", "open", "--revision", "1"]);
    assert!(answered.status.success(), "{answered:?}");
    setup.until("actions", |rows| rows.len() == 1);
    fs::write(
        setup.dir.join("fake/cloud-push-later"),
        "Split the parser\n",
    )
    .unwrap();

    setup.publish(&changes_requested());

    setup.until("runs", |rows| {
        rows.len() == 3 && !["", "-"].contains(&rows[2][6].as_str())
    });
    let wakes = setup.cloud_wakes();
    assert_eq!(wakes.len(), 1, "one message: {wakes:?}");
    let brief = format!("Brief: {BRIEF}");
    assert_eq!(wakes[0].matches(&brief).count(), 1, "{wakes:?}");
    assert_eq!(setup.cloud_prompts()[0].matches(&brief).count(), 1);
}

/// Task 1's feedback round pushed `message` and reached `approve-pr` again. Returns the commit
/// its pull request showed before the round, and the round's ask.
fn cloud_feedback_pushed(setup: &Setup, message: &str) -> (String, String) {
    let opened = setup.pushed("priory/1");
    fs::write(setup.dir.join("fake/cloud-push-later"), message).unwrap();
    setup.publish(&changes_requested());
    let asks = setup.until_taken(|rows| rows.iter().any(|row| row[0] != "1"));
    let ask = asks.iter().find(|row| row[0] != "1").unwrap()[0].clone();
    (opened, ask)
}

#[test]
fn a_cloud_feedback_push_stays_off_the_pull_request_when_the_person_answers_stop() {
    let setup = cloud_pull_request("cloud-feedback-stop");
    let (opened, ask) = cloud_feedback_pushed(&setup, "Split the parser\n");
    assert_eq!(
        setup.pushed("priory/1"),
        opened,
        "moved before its approval"
    );

    let answered = setup.priory(&["answer", &ask, "stop", "--revision", "1"]);

    assert!(answered.status.success(), "{answered:?}");
    setup.until("tasks", |rows| rows[0][4] == "dropped");
    assert_eq!(
        setup.pushed("priory/1"),
        opened,
        "the pull request kept its commit"
    );
}

#[test]
fn a_cloud_feedback_push_with_a_private_term_never_reaches_the_pull_request() {
    let setup = cloud_pull_request_with(
        "cloud-feedback-private",
        PRIVATE.trim_start_matches("name = \"demo\"\n"),
    );
    let (opened, ask) = cloud_feedback_pushed(&setup, "Split the parser for ZED-12\n");
    assert_eq!(setup.pushed("priory/1"), opened, "moved before its screen");

    let answered = setup.priory(&["answer", &ask, "open", "--revision", "1"]);

    assert!(answered.status.success(), "{answered:?}");
    let actions = setup.until("actions", |rows| rows.len() == 2);
    assert_eq!(actions[1][4], "failed", "{actions:?}");
    assert!(actions[1][7].contains("rule ticket"), "{actions:?}");
    assert_eq!(
        setup.pushed("priory/1"),
        opened,
        "the pull request kept its commit"
    );
}

#[test]
fn feedback_a_cloud_session_may_not_have_read_blocks_the_task_and_waits_for_its_next_run() {
    let setup = cloud_pull_request("cloud-feedback-unsent");
    setup.hold("cloud-wake-fail");

    setup.publish(&changes_requested());

    let tasks = setup.until("tasks", |rows| rows[0][4] == "blocked");
    assert!(
        tasks[0][7].contains("session_01Fake1 may not have its message"),
        "{tasks:?}"
    );
    let outbox = setup.rows("outbox");
    let feedback = outbox
        .iter()
        .find(|row| row[4].contains("Two things."))
        .unwrap_or_else(|| panic!("{outbox:?}"));
    assert_eq!(feedback[3], "queued", "never confirmed: {outbox:?}");
    assert_eq!(setup.cloud_prompts().len(), 1, "no second claude --cloud");
}

#[test]
fn a_silent_cloud_session_gets_one_nudge_and_a_restart_sends_no_second() {
    let mut setup = cloud(
        "cloud-nudge",
        &CLOUD.replace(
            "effect = \"reversible\"",
            "effect = \"reversible\"\ntimeout = \"12s\"",
        ),
    );
    setup.publish(&requested(42));
    setup.start();
    setup.cloud_started();

    let nudges = setup.until_wakes(1);

    let (session, nudge) = nudges[0].split_once('\n').unwrap();
    assert_eq!(session, "session_01Fake1");
    assert!(
        nudge.starts_with("Priory has seen no push to this session's branch"),
        "{nudge}"
    );
    setup.until("outbox", |rows| {
        rows.iter()
            .any(|row| row[4].starts_with("Priory has seen") && row[3] == "confirmed")
    });
    setup.crash();
    setup.start();
    setup.until("runs", |rows| rows[0][7] != "-");
    assert_eq!(setup.cloud_wakes().len(), 1, "{:?}", setup.cloud_wakes());
}

#[test]
fn a_cloud_session_that_waits_on_its_ask_gets_no_nudge() {
    let workflow = CLOUD
        .replace(
            "next = { pushed = \"approve-pr\", failed = \"stop\" }",
            "next = { pushed = \"approve-pr\", nothing = \"stop\", failed = \"stop\" }",
        )
        .replace(
            "effect = \"reversible\"",
            "effect = \"reversible\"\ntimeout = \"20s\"",
        );
    let mut setup = cloud("gateway-no-nudge", &workflow);
    setup.settings(&format!("{GATEWAY}{CLOUD_ON}"));
    setup.publish(&requested(42));
    setup.start();
    setup.cloud_started();
    let token = setup.cloud_session();
    let gateway = Gateway::start(&setup);
    gateway.until_granted(&token);

    let (_, asked) = gateway.call(&token, "ask", an_ask());

    assert_eq!(asked["isError"], false, "{asked}");
    setup.until("runs", |rows| rows[0][7] != "-");
    assert_eq!(setup.cloud_wakes(), Vec::<String>::new());
}

#[test]
fn a_gateway_wake_past_the_command_timeout_stays_uncertain() {
    let mut setup = gateway_cloud("gateway-wake-hang");
    setup.publish(&requested(42));
    setup.start();
    setup.cloud_started();
    let token = setup.cloud_session();
    let gateway = Gateway::start(&setup);
    gateway.until_granted(&token);
    let (_, asked) = gateway.call(&token, "ask", an_ask());
    assert_eq!(asked["isError"], false, "{asked}");
    // The clone, push and start ran under the default limit: only the wake runs under 5 s.
    setup.crash();
    setup.settings(&format!("command_timeout = \"5s\"\n{GATEWAY}{CLOUD_ON}"));
    setup.start();
    setup.hold("cloud-wake-hang");

    let ask = setup.rows("asks")[0][0].clone();
    let answered = once_listening(&setup, &["answer", "--revision", "1", &ask, "yes"]);

    assert!(answered.status.success(), "{answered:?}");
    let outbox = setup.until("outbox", |rows| {
        rows.iter().any(|row| {
            row[4].starts_with("Answer to ask")
                && ["uncertain", "confirmed"].contains(&row[3].as_str())
        })
    });
    let answer = outbox
        .iter()
        .find(|row| row[4].starts_with("Answer to ask"))
        .unwrap();
    assert_eq!(answer[3], "uncertain", "{outbox:?}");
}

#[test]
fn a_sweep_deletes_the_cloud_branches_the_pull_request_holds_and_names_the_rest() {
    let mut setup = cloud("cloud-sweep", CLOUD);
    setup.cloud_pushes("Add the widget\n");
    setup.publish(&requested(42));
    setup.start();
    setup.until_taken(|rows| rows.len() == 1);
    let first = pushed_branch(&setup.cloud_prompts()[0]);
    let copy = legacy_branch(&setup.cloud_prompts()[0]);
    let bare = setup.dir.join("origin/owner/repo.git");
    let other = "claude/other";
    let tip = setup.pushed(&first);
    let update = ["update-ref", &format!("refs/heads/{other}"), &tip];
    assert!(git(&bare).args(update).status().unwrap().success());
    let work = setup.dir.join("copy");
    assert!(
        git(&setup.dir)
            .args(["clone", "-q", "-b", &first])
            .arg(&bare)
            .arg(&work)
            .status()
            .unwrap()
            .success()
    );
    fs::write(work.join("more.txt"), "more\n").unwrap();
    for args in [
        &["add", "more.txt"][..],
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit",
            "-qm",
            "More",
        ],
        &["push", "-q", "origin", &format!("HEAD:refs/heads/{copy}")],
    ] {
        assert!(git(&work).args(args).status().unwrap().success());
    }

    let answered = setup.priory(&["answer", "1", "open", "--revision", "1"]);

    assert!(answered.status.success(), "{answered:?}");
    let deadline = Instant::now() + Duration::from_secs(60);
    while setup.on_bare(&first) {
        assert!(Instant::now() < deadline, "{first} is still on origin");
        std::thread::sleep(Duration::from_millis(100));
    }
    let task = loop {
        let task = task_json(&setup, "1");
        if task["cloud_branches"]
            .as_array()
            .is_some_and(|kept| !kept.is_empty())
        {
            break task;
        }
        assert!(Instant::now() < deadline, "{task}");
        std::thread::sleep(Duration::from_millis(100));
    };
    assert_eq!(task["cloud_branches"][0]["branch"], copy.as_str(), "{task}");
    assert!(setup.on_bare(&copy), "the copy with more work stays");
    assert!(setup.on_bare(other), "a branch no run pushed to stays");
    assert_eq!(
        task["cloud_branches"].as_array().unwrap().len(),
        1,
        "{task}"
    );
    let shown = person(&setup, "task", &["1"]);
    assert!(
        shown.contains(&format!("kept on origin: {copy}: it holds work")),
        "{shown}"
    );
}

#[test]
fn a_sweep_that_cannot_reach_origin_runs_again_and_deletes_the_branch() {
    let mut setup = cloud("cloud-sweep-retry", CLOUD);
    setup.cloud_pushes("Add the widget\n");
    setup.publish(&requested(42));
    setup.start();
    setup.until_taken(|rows| rows.len() == 1);
    let first = pushed_branch(&setup.cloud_prompts()[0]);
    let worktree = setup.dir.join("home/worktrees/owner/repo/1");
    // Reads from origin fail and pushes still work, so `open-pr` opens and the sweep fails.
    let unreachable = ["config", "remote.origin.uploadpack", "false"];
    assert!(git(&worktree).args(unreachable).status().unwrap().success());

    let answered = setup.priory(&["answer", "1", "open", "--revision", "1"]);

    assert!(answered.status.success(), "{answered:?}");
    let deadline = Instant::now() + Duration::from_secs(60);
    let log = setup.dir.join("daemon.log");
    while !fs::read_to_string(&log)
        .unwrap_or_default()
        .contains("sweep of its cloud branches")
    {
        assert!(Instant::now() < deadline, "no sweep failed");
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(setup.on_bare(&first), "a failed sweep deletes nothing");
    let reachable = ["config", "--unset", "remote.origin.uploadpack"];
    assert!(git(&worktree).args(reachable).status().unwrap().success());
    setup.crash();
    setup.start();
    while setup.on_bare(&first) {
        assert!(Instant::now() < deadline, "{first} is still on origin");
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn a_sweep_waits_while_a_feedback_run_of_the_task_is_live() {
    let setup = cloud_pull_request("cloud-sweep-live");
    setup.hold("cloud-wake-hang");
    setup.publish(&changes_requested());
    let wakes = setup.until_wakes(1);
    let live = pushed_branch(&wakes[0]);
    let bare = setup.dir.join("origin/owner/repo.git");
    let head = setup.pushed("priory/1");
    assert!(
        git(&bare)
            .args(["update-ref", &format!("refs/heads/{live}"), &head])
            .status()
            .unwrap()
            .success()
    );

    std::thread::sleep(Duration::from_secs(5));

    assert_eq!(setup.pushed(&live), head, "the live run's branch stays");
}

#[test]
fn a_sweep_waits_until_open_pr_publishes_a_feedback_push() {
    let setup = cloud_pull_request("cloud-sweep-unpublished");
    let (_, ask) = cloud_feedback_pushed(&setup, "Split the parser\n");
    let feedback = pushed_branch(&setup.cloud_wakes()[0]);
    assert!(setup.on_bare(&feedback), "{feedback} was pushed");

    std::thread::sleep(Duration::from_secs(5));

    assert!(setup.on_bare(&feedback), "the unpublished push stays");
    let task = task_json(&setup, "1");
    assert!(
        task["cloud_branches"]
            .as_array()
            .is_none_or(|kept| kept.is_empty()),
        "no sweep before its approval: {task}"
    );

    let answered = setup.priory(&["answer", &ask, "open", "--revision", "1"]);

    assert!(answered.status.success(), "{answered:?}");
    let deadline = Instant::now() + Duration::from_secs(60);
    while setup.on_bare(&feedback) {
        assert!(
            Instant::now() < deadline,
            "{feedback} is still on origin: {}",
            task_json(&setup, "1")
        );
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn a_feedback_push_to_a_session_branch_with_untaken_commits_merges_it_first() {
    let setup = cloud_pull_request("cloud-feedback-ahead");
    let own = pushed_branch(&setup.cloud_prompts()[0]);
    // A commit the session pushed after Priory took its work and swept its branch.
    setup.until_cloud_swept();
    let untaken = setup.cloud_commit_on(&own, "Tidy up", &[]);

    setup.publish(&changes_requested());

    let wakes = setup.until_wakes(1);
    let (_, message) = wakes[0].split_once('\n').unwrap();
    assert!(
        message.contains(&format!(
            "Your branch `{own}` may hold commits that Priory did not take. If a push to it is refused, merge it first"
        )),
        "{message}"
    );
    let run = format!("Priory-Run: {}", run_token(message));
    let bare = setup.dir.join("origin/owner/repo.git");
    let work = setup.dir.join("session-feedback");
    let mut cloned = git(&setup.dir);
    cloned
        .args(["clone", "-q", "-b", "priory/1"])
        .arg(&bare)
        .arg(&work);
    assert!(cloned.status().unwrap().success());
    fs::write(work.join("later.txt"), "split\n").unwrap();
    let session = |args: &[&str]| {
        git(&work)
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args(args)
            .status()
            .unwrap()
            .success()
    };
    assert!(session(&["add", "later.txt"]));
    assert!(session(&[
        "commit",
        "-qm",
        "Split the parser",
        "--trailer",
        &run
    ]));
    let push = format!("HEAD:refs/heads/{own}");
    assert!(
        !session(&["push", "-q", "origin", &push]),
        "not a fast-forward"
    );
    assert!(session(&["fetch", "-q", "origin", &own]));
    assert!(session(&["merge", "-q", "--no-edit", "FETCH_HEAD"]));
    let done = [
        "commit",
        "-q",
        "--allow-empty",
        "-m",
        "Split the parser",
        "--trailer",
        &run,
        "--trailer",
        "Priory-Result: pushed",
    ];
    assert!(session(&done));
    assert!(session(&["push", "-q", "origin", &push]));
    let last = git(&work).args(["rev-parse", "HEAD"]).output().unwrap();
    let last = String::from_utf8(last.stdout).unwrap().trim().to_owned();

    setup.within(180, "runs", |rows| rows.len() == 2 && rows[1][7] != "-");
    let task = task_json(&setup, "1");
    assert_eq!(task["results"][1]["outcome"], "pushed", "{task}");
    assert_eq!(task["results"][1]["commit_sha"], last.as_str(), "{task}");
    let worktree = setup.dir.join("home/worktrees/owner/repo/1");
    run_git(
        &worktree,
        &["merge-base", "--is-ancestor", &untaken, "HEAD"],
    );
    assert!(worktree.join("later.txt").exists());
}
