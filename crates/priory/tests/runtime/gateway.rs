use super::*;

#[test]
fn a_cloud_session_calls_ask_wait_and_result_through_the_gateway_and_each_applies_once() {
    let mut setup = gateway_cloud("gateway-calls");
    setup.publish(&requested(42));
    setup.start();
    setup.cloud_started();
    let session = setup.cloud_session();
    let token = &session;
    assert_eq!(token, "cse_01Fake1");
    let prompt = &setup.cloud_prompts()[0];
    assert!(
        prompt.contains("call the `result` tool of the `priory` MCP server"),
        "{prompt}"
    );
    let args = setup.faked("args.log");
    assert!(!args.contains("--mcp-config"), "{args}");
    let gateway = Gateway::start(&setup);
    gateway.until_granted(token);

    let (status, asked) = gateway.call(token, "ask", an_ask());

    assert_eq!(status, 200);
    assert_eq!(asked["isError"], false, "{asked}");
    let asks = setup.rows("asks");
    assert_eq!(asks.len(), 1, "{asks:?}");
    let answered = setup.priory(&["answer", "--revision", "1", &asks[0][0], "yes"]);
    assert!(answered.status.success(), "{answered:?}");
    let deadline = Instant::now() + Duration::from_secs(POLLED);
    while setup.cloud_wakes().is_empty() {
        assert!(Instant::now() < deadline, "no wake");
        std::thread::sleep(Duration::from_millis(100));
    }
    let wake = &setup.cloud_wakes()[0];
    assert!(wake.starts_with("session_01Fake1\n"), "{wake}");
    assert!(wake.contains("yes"), "{wake}");

    let (_, waited) = gateway.call(
        token,
        "wait",
        json!({ "on": { "type": "time", "until": "1 second" } }),
    );

    assert_eq!(waited["isError"], false, "{waited}");
    let deadline = Instant::now() + Duration::from_secs(POLLED);
    while setup.cloud_wakes().len() < 2 {
        assert!(Instant::now() < deadline, "no wake for the wait");
        std::thread::sleep(Duration::from_millis(100));
    }

    let (_, wrong) = gateway.call(
        token,
        "result",
        json!({ "outcome": "passed", "summary": "Done" }),
    );
    assert_eq!(wrong["isError"], true, "{wrong}");
    let (_, reported) = gateway.call(
        token,
        "result",
        json!({ "outcome": "nothing", "summary": "Nothing to change" }),
    );

    assert_eq!(reported["isError"], false, "{reported}");
    setup.until("runs", |rows| rows.first().is_some_and(|row| row[7] != "-"));
    let task = task_json(&setup, "1");
    let results = task["results"].as_array().unwrap();
    assert_eq!(results.len(), 1, "{task}");
    assert_eq!(results[0]["outcome"], "nothing", "{task}");
    assert_eq!(setup.on_log("priory.run.called"), 4);
    assert_eq!(setup.on_log("priory.run.replied"), 4);
    // The ended run's grant is revoked, so the gateway tells its session to stop.
    let deadline = Instant::now() + Duration::from_secs(POLLED);
    while !said(&gateway.call(token, "whoami", json!({})).1).contains("last run ended") {
        assert!(
            Instant::now() < deadline,
            "the ended run's grant still works"
        );
        std::thread::sleep(Duration::from_millis(200));
    }
    let (status, stopped) = gateway.call(token, "ask", an_ask());
    assert_eq!(
        (status, &stopped["isError"]),
        (200, &json!(true)),
        "{stopped}"
    );
    assert!(said(&stopped).contains("last run ended"), "{stopped}");
    assert_eq!(setup.on_log("priory.run.called"), 4);
}

#[test]
fn a_call_whose_runner_is_away_answers_runner_away_after_40s_and_its_retry_applies_once() {
    let mut setup = gateway_cloud("gateway-away");
    setup.publish(&requested(42));
    setup.start();
    setup.cloud_started();
    let token = setup.cloud_session();
    let gateway = Gateway::start(&setup);
    gateway.until_granted(&token);
    setup.crash();
    let began = Instant::now();

    let (status, away) = gateway.call(&token, "ask", an_ask());

    assert_eq!(status, 200);
    assert!(
        began.elapsed() >= Duration::from_secs(40),
        "{:?}",
        began.elapsed()
    );
    assert_eq!(away["isError"], true, "{away}");
    assert!(said(&away).contains("is away"), "{away}");
    setup.start();

    let (_, asked) = gateway.call(&token, "ask", an_ask());

    assert_eq!(asked["isError"], false, "{asked}");
    assert_eq!(setup.rows("asks").len(), 1);
    assert_eq!(setup.on_log("priory.run.called"), 1);
}

#[test]
fn a_grant_made_by_hand_reaches_no_tool() {
    let mut setup = gateway_cloud("gateway-refused");
    setup.publish(&requested(42));
    setup.start();
    setup.cloud_started();
    let token = setup.cloud_session();
    let factory = setup.dir.join("factory");
    let made = setup.priory(&["gateway", "grant", factory.to_str().unwrap(), "--for", "1h"]);
    let made: serde_json::Value = serde_json::from_slice(&made.stdout).unwrap();
    let other = made["token"].as_str().unwrap();
    let gateway = Gateway::start(&setup);
    gateway.until_granted(&token);
    gateway.until_granted(other);

    let (_, refused) = gateway.call(other, "ask", an_ask());

    assert_eq!(refused["isError"], true, "{refused}");
    assert!(said(&refused).contains("names no cloud run"), "{refused}");
    assert_eq!(setup.on_log("priory.run.called"), 0);
    assert!(setup.rows("asks").is_empty());
}

/// Runs `commit` in a clone of the task's branch with the cloud key, then pushes its branch where
/// the session pushes, and checks that a runner that holds the key fails the step and revokes the
/// grant.
fn leaks(name: &str, commit: impl Fn(&Path, &str)) {
    leaks_with(gateway_cloud(name), true, commit);
}

/// As `leaks`, on `setup`, whose runs get a grant only when `granted` says so.
fn leaks_with(mut setup: Setup, granted: bool, commit: impl Fn(&Path, &str)) {
    setup.publish(&requested(42));
    let exe = Path::new(env!("CARGO_BIN_EXE_priory"));
    setup.start_with(exe, &[("PRIORY_CLOUD_KEY", CLOUD_KEY)]);
    setup.cloud_started();
    let token = CLOUD_KEY.to_owned();
    let branch = pushed_branch(&setup.cloud_prompts()[0]);
    let work = setup.dir.join("session-leak");
    let bare = setup.dir.join("origin/owner/repo.git");
    let mut cloned = git(&setup.dir);
    cloned
        .args(["clone", "-q", "-b", "priory/1"])
        .arg(&bare)
        .arg(&work);
    assert!(cloned.status().unwrap().success());
    // No `Priory-Run` trailer: the daemon screens a branch it does not take too.
    commit(&work, &token);
    let push = ["push", "-q", "origin", &format!("HEAD:refs/heads/{branch}")];
    assert!(git(&work).args(push).status().unwrap().success());

    // A push is seen by the minute's poll and taken 15 seconds later.
    setup.within(180, "runs", |rows| {
        rows.first().is_some_and(|row| row[7] != "-")
    });

    let task = task_json(&setup, "1");
    let result = &task["results"][0];
    assert_eq!(result["outcome"], "failed", "{task}");
    let summary = result["summary"].as_str().unwrap();
    assert!(summary.contains("hold the cloud key"), "{summary}");
    assert!(!summary.contains(token.as_str()), "{summary}");
    let worktree = setup.dir.join("home/worktrees/owner/repo/1");
    assert!(!worktree.join("config.txt").exists());
    if !granted {
        assert_eq!(setup.on_log("priory.run.granted"), 0);
        return;
    }
    let deadline = Instant::now() + Duration::from_secs(POLLED);
    while setup.on_log("priory.run.revoked") == 0 {
        assert!(Instant::now() < deadline, "no revocation");
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Runs git in `work` as the test's committer, and checks that it succeeded.
fn session_git(work: &Path, args: &[&str]) {
    let mut command = git(work);
    command
        .args(["-c", "user.name=t", "-c", "user.email=t@t"])
        .args(args);
    assert!(command.status().unwrap().success(), "git {args:?}");
}

#[test]
fn a_pushed_commit_that_holds_the_run_grants_token_fails_the_step_and_revokes_the_grant() {
    leaks("gateway-leak", |work, token| {
        fs::write(work.join("config.txt"), format!("token = {token}\n")).unwrap();
        session_git(work, &["add", "config.txt"]);
        session_git(work, &["commit", "-qm", "Add the config"]);
    });
}

#[test]
fn a_pushed_cloud_key_fails_the_step_when_the_factory_has_no_gateway() {
    let setup = cloud("gateway-off-leak", CLOUD);
    setup.settings(CLOUD_ON);
    leaks_with(setup, false, |work, token| {
        fs::write(work.join("config.txt"), format!("token = {token}\n")).unwrap();
        session_git(work, &["add", "config.txt"]);
        session_git(work, &["commit", "-qm", "Add the config"]);
    });
}

#[test]
fn a_pushed_token_in_a_file_that_git_does_not_diff_still_fails_the_step() {
    leaks("gateway-leak-nodiff", |work, token| {
        fs::write(work.join(".gitattributes"), "* -diff\n").unwrap();
        fs::write(work.join("config.txt"), format!("token = {token}\n")).unwrap();
        session_git(work, &["add", ".gitattributes", "config.txt"]);
        session_git(work, &["commit", "-qm", "Add the config"]);
    });
}

#[test]
fn a_pushed_token_that_only_a_merge_commit_adds_still_fails_the_step() {
    leaks("gateway-leak-merge", |work, token| {
        session_git(work, &["checkout", "-qb", "side"]);
        fs::write(work.join("side.txt"), "side\n").unwrap();
        session_git(work, &["add", "side.txt"]);
        session_git(work, &["commit", "-qm", "Side"]);
        session_git(work, &["checkout", "-q", "priory/1"]);
        fs::write(work.join("main.txt"), "main\n").unwrap();
        session_git(work, &["add", "main.txt"]);
        session_git(work, &["commit", "-qm", "Main"]);
        session_git(work, &["merge", "-q", "--no-ff", "--no-commit", "side"]);
        fs::write(work.join("config.txt"), format!("token = {token}\n")).unwrap();
        session_git(work, &["add", "config.txt"]);
        session_git(work, &["commit", "-qm", "Merge side"]);
    });
}

#[test]
fn a_pushed_token_in_a_commits_author_still_fails_the_step() {
    leaks("gateway-leak-author", |work, token| {
        fs::write(work.join("plain.txt"), "plain\n").unwrap();
        session_git(work, &["add", "plain.txt"]);
        let author = format!("--author=t <{token}@example.com>");
        session_git(work, &["commit", "-qm", "Add a file", &author]);
    });
}

#[test]
fn a_cloud_task_given_to_another_runner_gets_a_new_grant_and_the_old_one_is_refused() {
    let mut a = runner("gateway-give", "a", None);
    let mut b = runner("gateway-give", "b", Some(&a));
    for setup in [&a, &b] {
        fs::write(
            setup.dir.join("factory/agents/implementer/agent.md"),
            CLOUD_AGENT,
        )
        .unwrap();
        fs::write(setup.dir.join("factory/workflows/implement.toml"), CLOUD).unwrap();
        setup.settings(&format!("{GATEWAY}{CLOUD_ON}"));
    }
    // b's fake names its first session session_01Fake2, as a cloud session's id is unique.
    fs::create_dir_all(b.dir.join("fake")).unwrap();
    fs::write(b.dir.join("fake/cloud.log"), "@cloud-prompt-1\n---\n").unwrap();
    a.publish(&requested(1));
    a.start();
    a.cloud_started();
    let old = a.cloud_session();
    let gateway = Gateway::start(&a);
    gateway.until_granted(&old);
    b.start();
    b.until("inbox", |rows| {
        rows.iter().any(|row| {
            row.contains(&"priory.runner.alive".to_owned()) && row.contains(&"b".to_owned())
        })
    });

    let factory = b.dir.join("factory");
    let given = b.priory(&[
        "give",
        factory.to_str().unwrap(),
        "github:owner/repo#1",
        "b",
        "--force",
    ]);

    assert!(
        given.status.success(),
        "{}",
        String::from_utf8_lossy(&given.stderr)
    );
    let deadline = Instant::now() + Duration::from_secs(POLLED);
    while b.cloud_sessions().len() < 2 {
        assert!(Instant::now() < deadline, "b started no cloud run");
        std::thread::sleep(Duration::from_millis(200));
    }
    let new = b.cloud_sessions().remove(1);
    assert_ne!(new, old);
    gateway.until_granted(&new);
    let deadline = Instant::now() + Duration::from_secs(POLLED);
    loop {
        let (status, refused) = gateway.call(&old, "ask", an_ask());
        if status == 401
            || said(&refused).contains("moved to runner b")
            || said(&refused).contains("last run ended")
        {
            break;
        }
        assert!(Instant::now() < deadline, "{status} {refused}");
        std::thread::sleep(Duration::from_millis(200));
    }
    let (_, asked) = gateway.call(&new, "ask", an_ask());
    assert_eq!(asked["isError"], false, "{asked}");
    assert!(
        a.rows("asks").iter().all(|row| row[0].contains(':')),
        "a applied no call"
    );
}

#[test]
fn a_gateway_run_whose_session_never_reaches_the_gateway_still_ends_on_its_push() {
    let mut setup = gateway_cloud("gateway-unreached");
    setup.publish(&requested(42));
    setup.start();
    setup.cloud_started();
    assert_eq!(setup.cloud_session(), "cse_01Fake1");

    setup.cloud_push(0);

    setup.within(180, "runs", |rows| {
        rows.first().is_some_and(|row| row[7] != "-")
    });
    let task = task_json(&setup, "1");
    assert_eq!(task["results"][0]["outcome"], "pushed", "{task}");
    assert!(
        setup
            .dir
            .join("home/worktrees/owner/repo/1/cloud.txt")
            .exists()
    );
    let deadline = Instant::now() + Duration::from_secs(POLLED);
    while setup.on_log("priory.run.revoked") == 0 {
        assert!(Instant::now() < deadline, "no revocation");
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn a_result_reported_while_a_poll_from_before_the_push_runs_still_takes_the_push() {
    let mut setup = gateway_cloud("gateway-race");
    setup.publish(&requested(42));
    setup.start();
    setup.cloud_started();
    let token = setup.cloud_session();
    let gateway = Gateway::start(&setup);
    gateway.until_granted(&token);
    let hold = setup.dir.join("fake/git-hold-ls");
    fs::write(&hold, "").unwrap();
    setup.until_faked("git-ls-held");
    setup.cloud_push(0);

    let (_, reported) = gateway.call(
        &token,
        "result",
        json!({ "outcome": "pushed", "summary": "Add the widget" }),
    );
    fs::remove_file(&hold).unwrap();

    assert_eq!(reported["isError"], false, "{reported}");
    setup.within(180, "runs", |rows| {
        rows.first().is_some_and(|row| row[7] != "-")
    });
    let task = task_json(&setup, "1");
    let result = &task["results"][0];
    assert_eq!(result["outcome"], "pushed", "{task}");
    let worktree = setup.dir.join("home/worktrees/owner/repo/1");
    let head = git(&worktree).args(["rev-parse", "HEAD"]).output().unwrap();
    let head = String::from_utf8(head.stdout).unwrap().trim().to_owned();
    assert_eq!(result["commit_sha"], head.as_str(), "{task}");
    assert!(worktree.join("cloud.txt").exists());
}

#[test]
fn a_result_reported_while_a_work_in_progress_push_is_taken_ends_on_the_later_push() {
    let mut setup = gateway_cloud("gateway-wip-race");
    setup.publish(&requested(42));
    setup.start();
    setup.cloud_started();
    let token = setup.cloud_session();
    let gateway = Gateway::start(&setup);
    gateway.until_granted(&token);
    // The poll that takes the first push checks the worktree before it moves it.
    setup.hold("git-hang-status");
    setup.cloud_commit(0, "Start the widget", None);
    // A minute's poll sees it, and the next one, 15 seconds later, takes it.
    let held = setup.dir.join("fake/git-status-held");
    let deadline = Instant::now() + Duration::from_secs(180);
    while !held.exists() {
        assert!(Instant::now() < deadline, "no poll took the first push");
        std::thread::sleep(Duration::from_millis(200));
    }
    let last = setup.cloud_commit(0, "Add the widget", None);

    let (_, reported) = gateway.call(
        &token,
        "result",
        json!({ "outcome": "pushed", "summary": "Add the widget" }),
    );
    setup.release("git-hang-status");

    assert_eq!(reported["isError"], false, "{reported}");
    setup.within(180, "runs", |rows| {
        rows.first().is_some_and(|row| row[7] != "-")
    });
    let task = task_json(&setup, "1");
    let result = &task["results"][0];
    assert_eq!(result["outcome"], "pushed", "{task}");
    assert_eq!(result["commit_sha"], last.as_str(), "{task}");
}

#[test]
fn a_runner_refuses_a_gateway_ask_with_a_command_a_result_with_branches_and_a_foreign_wait() {
    let mut setup = gateway_cloud("gateway-scope");
    setup.publish(&requested(42));
    setup.start();
    setup.cloud_started();
    let grant = setup.first_grant()["grant"].as_str().unwrap().to_owned();
    let mut command = an_ask();
    command["command"] = json!({ "argv": ["touch", "owned"] });
    let pull =
        |repo: &str| json!({ "on": { "type": "pull_request", "repo": repo, "pull_request": 7 } });
    let calls = [
        ("call-command", "ask", command),
        (
            "call-branches",
            "result",
            json!({ "outcome": "pushed", "summary": "Stack", "branches": ["priory/1-a", "priory/1"] }),
        ),
        (
            "call-batch",
            "result",
            json!({ "outcome": "pushed", "summary": "Plan", "batch": { "entries": [] } }),
        ),
        (
            "call-slack",
            "wait",
            json!({ "on": { "type": "slack_reply", "channel": "C1", "thread_ts": "1.2" } }),
        ),
        (
            "call-other",
            "wait",
            json!({ "any": [{ "type": "time", "until": "1 hour" },
            pull("other/repo")["on"].clone()] }),
        ),
        ("call-own", "wait", pull("owner/repo")),
    ];
    // Straight on the log, as a token holder past a gateway that checked nothing would.
    for (call, tool, arguments) in &calls {
        setup.publish(&Message::new(
            "priory.run.called",
            json!({ "call": call, "grant": grant, "run": 1, "runner": null, "tool": tool,
                "arguments": arguments }),
        ));
    }

    let deadline = Instant::now() + Duration::from_secs(POLLED);
    let replied = loop {
        let replied = setup.data_on_log("priory.run.replied");
        if replied.len() == calls.len() {
            break replied;
        }
        assert!(Instant::now() < deadline, "{replied:?}");
        std::thread::sleep(Duration::from_millis(100));
    };
    let error = |call: &str| {
        let reply = replied.iter().find(|reply| reply["call"] == call).unwrap();
        (
            reply["error"] == true,
            reply["text"].as_str().unwrap().to_owned(),
        )
    };
    for call in ["call-command", "call-branches", "call-batch"] {
        let (failed, text) = error(call);
        assert!(failed && text.contains("takes only"), "{call}: {text}");
    }
    assert!(
        task_json(&setup, "1")["results"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    for call in ["call-slack", "call-other"] {
        let (failed, text) = error(call);
        assert!(failed && text.contains("(owner/repo)"), "{call}: {text}");
    }
    let (failed, text) = error("call-own");
    assert!(!failed, "{text}");
    assert!(setup.rows("asks").is_empty());
    let waits = task_json(&setup, "1")["waits"].as_array().unwrap().clone();
    assert_eq!(waits.len(), 1, "{waits:?}");
    assert_eq!(waits[0]["kind"], "pull_request", "{waits:?}");
}

#[test]
fn a_runner_refuses_a_call_of_its_ended_run_and_leaves_a_grant_it_never_made() {
    let mut setup = gateway_cloud("gateway-ended");
    setup.publish(&requested(42));
    setup.start();
    setup.cloud_started();
    let granted = setup.first_grant();
    assert_eq!(granted["task"], "github:owner/repo#42");
    assert_eq!(granted["session"], "session_01Fake1");
    assert!(granted.get("hash").is_none(), "{granted}");
    let grant = granted["grant"].as_str().unwrap().to_owned();
    assert!(setup.priory(&["cancel", "1"]).status.success());
    setup.until("runs", |rows| rows.first().is_some_and(|row| row[7] != "-"));

    for (call, grant) in [
        ("call-unknown", "a-grant-of-another-runner"),
        ("call-ended", &*grant),
    ] {
        setup.publish(&Message::new(
            "priory.run.called",
            json!({ "call": call, "grant": grant, "run": 1, "runner": null, "tool": "ask",
                "arguments": an_ask() }),
        ));
    }

    let deadline = Instant::now() + Duration::from_secs(POLLED);
    let replied = loop {
        let replied = setup.data_on_log("priory.run.replied");
        if !replied.is_empty() {
            break replied;
        }
        assert!(Instant::now() < deadline, "no reply");
        std::thread::sleep(Duration::from_millis(100));
    };
    assert_eq!(replied.len(), 1, "{replied:?}");
    assert_eq!(replied[0]["call"], "call-ended");
    assert_eq!(replied[0]["error"], true);
    assert!(
        replied[0]["text"].as_str().unwrap().contains("is revoked"),
        "{replied:?}"
    );
    assert!(setup.rows("asks").is_empty());
}
