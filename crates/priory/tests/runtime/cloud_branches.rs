use super::*;

/// `CLOUD` whose implement step times out after `timeout`.
fn timed(name: &str, timeout: &str) -> Setup {
    cloud(
        name,
        &CLOUD.replace(
            "effect = \"reversible\"",
            &format!("effect = \"reversible\"\ntimeout = \"{timeout}\""),
        ),
    )
}

/// Makes a commit of `priory/1`'s tree on origin with `message`, on top of `priory/1` or of
/// nothing, and points `branch` at it.
fn commit_on_origin(setup: &Setup, branch: &str, message: &str, orphan: bool) -> String {
    let bare = setup.dir.join("origin/owner/repo.git");
    let mut tree = git(&bare);
    tree.args(["commit-tree", "-m", message, "priory/1^{tree}"]);
    if !orphan {
        tree.args(["-p", "priory/1"]);
    }
    let made = tree
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@t")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@t")
        .output()
        .unwrap();
    assert!(made.status.success(), "{made:?}");
    let commit = String::from_utf8(made.stdout).unwrap().trim().to_owned();
    let update = ["update-ref", &format!("refs/heads/{branch}"), &commit];
    assert!(git(&bare).args(update).status().unwrap().success());
    commit
}

#[test]
fn a_push_to_the_branch_older_prompts_named_still_ends_the_step() {
    let mut setup = cloud("cloud-legacy-branch", CLOUD);
    setup.publish(&requested(42));
    setup.start();
    setup.cloud_started();
    setup.crash();
    let legacy = legacy_branch(&setup.cloud_prompts()[0]);

    let pushed = setup.cloud_commit_on(&legacy, "Add the widget", &["Priory-Result: pushed"]);

    // The first poll comes at once after a restart.
    setup.start();
    setup.within(180, "asks", |rows| rows.len() == 1);
    let task = task_json(&setup, "1");
    assert_eq!(task["results"][0]["outcome"], "pushed", "{task}");
    assert_eq!(task["results"][0]["commit_sha"], pushed.as_str(), "{task}");
    assert_eq!(task["runs"][0]["cloud_branch"], legacy.as_str(), "{task}");
}

#[test]
fn a_branch_of_another_run_or_off_the_start_commit_ends_nothing() {
    let mut setup = timed("cloud-foreign-branch", "2s");
    setup.publish(&requested(42));
    setup.start();
    setup.cloud_started();
    setup.crash();
    let token = run_token(&setup.cloud_prompts()[0]);
    let other = "Add the widget\n\nPriory-Run: 0f0f0f0f\nPriory-Result: pushed";
    commit_on_origin(&setup, "claude/other-run", other, false);
    commit_on_origin(&setup, "claude/orphan", other, true);
    let start = setup.pushed("priory/1");

    setup.start();

    setup.within(POLLED, "runs", |rows| {
        rows.first().is_some_and(|row| row[7] != "-")
    });
    let task = task_json(&setup, "1");
    let result = &task["results"][0];
    assert_eq!(result["outcome"], "failed", "{task}");
    let summary = result["summary"].as_str().unwrap();
    assert!(
        summary.starts_with(&format!(
            "cloud session session_01Fake1 pushed no commit with `Priory-Run: {token}` within 2s."
        )),
        "{summary}"
    );
    assert!(task["runs"][0]["cloud_branch"].is_null(), "{task}");
    let worktree = setup.dir.join("home/worktrees/owner/repo/1");
    let head = git(&worktree).args(["rev-parse", "HEAD"]).output().unwrap();
    assert_eq!(String::from_utf8(head.stdout).unwrap().trim(), start);
}

#[test]
fn two_branches_with_the_runs_trailer_at_different_commits_end_nothing() {
    let mut setup = timed("cloud-two-branches", "2s");
    setup.publish(&requested(42));
    setup.start();
    setup.cloud_started();
    setup.crash();
    let token = run_token(&setup.cloud_prompts()[0]);
    for (branch, subject) in [("claude/one", "Add one"), ("claude/two", "Add two")] {
        let message = format!("{subject}\n\nPriory-Run: {token}\nPriory-Result: pushed");
        commit_on_origin(&setup, branch, &message, false);
    }

    setup.start();

    setup.within(POLLED, "runs", |rows| {
        rows.first().is_some_and(|row| row[7] != "-")
    });
    let task = task_json(&setup, "1");
    let result = &task["results"][0];
    assert_eq!(result["outcome"], "failed", "{task}");
    let summary = result["summary"].as_str().unwrap();
    assert!(
        summary.contains("branches `claude/one`, `claude/two` each hold a push of this run"),
        "{summary}"
    );
    assert!(task["runs"][0]["cloud_branch"].is_null(), "{task}");
}

/// Starts a cloud run and stops its daemon, so the next start polls at once. With `gateway`, the
/// run has a grant and a gateway that `report` calls through.
fn started(name: &str, gateway: bool, timeout: &str) -> (Setup, Option<(Gateway, String)>) {
    let mut setup = match gateway {
        true => gateway_cloud(name),
        false => timed(name, timeout),
    };
    if gateway {
        let file = setup.dir.join("factory/workflows/implement.toml");
        let text = fs::read_to_string(&file).unwrap();
        let timed = text.replacen(
            "effect = \"reversible\"",
            &format!("effect = \"reversible\"\ntimeout = \"{timeout}\""),
            1,
        );
        assert_ne!(text, timed);
        fs::write(file, timed).unwrap();
    }
    setup.publish(&requested(42));
    setup.start();
    setup.cloud_started();
    if !gateway {
        setup.crash();
        return (setup, None);
    }
    let session = setup.cloud_session();
    let gateway = Gateway::start(&setup);
    gateway.until_granted(&session);
    (setup, Some((gateway, session)))
}

/// Reports the result `outcome` through the gateway, as the session does.
fn report(gateway: &(Gateway, String), outcome: &str) {
    let (gateway, session) = gateway;
    let (_, reported) = gateway.call(
        session,
        "result",
        json!({ "outcome": outcome, "summary": "Did the work" }),
    );
    assert_ne!(reported["isError"], true, "{reported}");
}

#[test]
fn a_push_with_the_runs_trailer_off_the_start_commit_fails_at_once() {
    for gateway in [false, true] {
        let name = format!("cloud-off-start-{gateway}");
        let (mut setup, gateway) = started(&name, gateway, "2h");
        let token = run_token(&setup.cloud_prompts()[0]);
        let message = format!("Work\n\nPriory-Run: {token}\nPriory-Result: pushed");
        commit_on_origin(&setup, "claude/own", &message, true);
        match &gateway {
            Some(gateway) => report(gateway, "pushed"),
            None => setup.start(),
        }

        setup.within(120, "runs", |rows| {
            rows.first().is_some_and(|row| row[7] != "-")
        });
        let task = task_json(&setup, "1");
        let result = &task["results"][0];
        assert_eq!(result["outcome"], "failed", "{task}");
        let summary = result["summary"].as_str().unwrap();
        assert!(
            summary.contains("`claude/own` holds this run's push at")
                && summary.contains("which does not descend from"),
            "{summary}"
        );
    }
}

#[test]
fn the_runs_trailer_on_an_earlier_commit_than_the_tip_finds_the_branch() {
    let (mut setup, _) = started("cloud-trailer-below", false, "2h");
    let token = run_token(&setup.cloud_prompts()[0]);
    let run = format!("Priory-Run: {token}");
    setup.cloud_commit_on("claude/own", "Start the widget", &[&run]);
    // A tip with no trailer of the run, such as a nested worker's commit or a merge.
    let tip = setup.cloud_commit_on("claude/own", "Add the widget", &["Priory-Result: pushed"]);

    setup.start();

    setup.within(120, "asks", |rows| rows.len() == 1);
    let task = task_json(&setup, "1");
    assert_eq!(task["results"][0]["outcome"], "pushed", "{task}");
    assert_eq!(task["results"][0]["commit_sha"], tip.as_str(), "{task}");
    assert_eq!(task["runs"][0]["cloud_branch"], "claude/own", "{task}");
}

#[test]
fn a_reported_push_without_the_trailer_wakes_the_session_once_and_ends_on_its_mark() {
    let (setup, gateway) = started("cloud-reported-unmarked", true, "2h");
    let gateway = gateway.unwrap();
    let token = run_token(&setup.cloud_prompts()[0]);
    setup.cloud_commit_on("claude/own", "Add the widget", &["Priory-Result: pushed"]);

    report(&gateway, "pushed");

    let wakes = setup.until_wakes(1);
    let (_, text) = wakes[0].split_once('\n').unwrap();
    assert!(
        text.starts_with("You reported `pushed`, but Priory finds no `claude/` branch"),
        "{text}"
    );
    assert!(
        text.contains("`claude/own` has commits without it"),
        "{text}"
    );
    assert!(
        text.contains(&format!("--trailer 'Priory-Run: {token}'")),
        "{text}"
    );
    assert_eq!(setup.rows("runs")[0][7], "-", "the step waits for the mark");
    let run = format!("Priory-Run: {token}");
    let mark = setup.cloud_commit_on(
        "claude/own",
        "Mark the run",
        &[&run, "Priory-Result: pushed"],
    );
    setup.within(120, "runs", |rows| {
        rows.first().is_some_and(|row| row[7] != "-")
    });
    let task = task_json(&setup, "1");
    let result = &task["results"][0];
    assert_eq!(result["outcome"], "pushed", "{task}");
    assert_eq!(result["summary"], "Did the work", "{task}");
    assert_eq!(result["commit_sha"], mark.as_str(), "{task}");
    assert_eq!(setup.cloud_wakes().len(), 1, "one ask for the trailer");
}

#[test]
fn a_reported_push_that_never_gets_the_trailer_fails_with_why() {
    let (setup, gateway) = started("cloud-reported-lost", true, "40s");
    let gateway = gateway.unwrap();
    let token = run_token(&setup.cloud_prompts()[0]);
    setup.cloud_commit_on("claude/own", "Add the widget", &["Priory-Result: pushed"]);

    report(&gateway, "pushed");

    setup.within(180, "runs", |rows| {
        rows.first().is_some_and(|row| row[7] != "-")
    });
    let task = task_json(&setup, "1");
    let result = &task["results"][0];
    assert_eq!(result["outcome"], "failed", "{task}");
    let summary = result["summary"].as_str().unwrap();
    assert!(
        summary.starts_with(
            "cloud session session_01Fake1 reported `pushed`, but Priory found no `claude/` branch with a commit since"
        ) && summary.contains(&format!("carries `Priory-Run: {token}`, and `claude/own` has commits without it")),
        "{summary}"
    );
    assert_eq!(setup.cloud_wakes().len(), 1, "one ask for the trailer");
}

#[test]
fn a_copy_at_the_same_commit_is_recorded_as_neither_and_the_next_push_ends_the_step() {
    let (mut setup, _) = started("cloud-tied-copy", false, "2h");
    let token = run_token(&setup.cloud_prompts()[0]);
    let run = format!("Priory-Run: {token}");
    let wip = setup.cloud_commit_on("claude/own", "Start", &[&run]);
    let bare = setup.dir.join("origin/owner/repo.git");
    let copy = ["update-ref", "refs/heads/claude/a-person", &wip];
    assert!(git(&bare).args(copy).status().unwrap().success());

    setup.start();

    let deadline = Instant::now() + Duration::from_secs(90);
    while task_json(&setup, "1")["runs"][0]["cloud_head"] != wip.as_str() {
        assert!(
            Instant::now() < deadline,
            "the work in progress was never taken"
        );
        std::thread::sleep(Duration::from_millis(200));
    }
    let task = task_json(&setup, "1");
    assert!(task["runs"][0]["cloud_branch"].is_null(), "{task}");
    let last = setup.cloud_commit_on("claude/own", "Finish", &[&run, "Priory-Result: pushed"]);
    setup.within(240, "runs", |rows| {
        rows.first().is_some_and(|row| row[7] != "-")
    });
    let task = task_json(&setup, "1");
    assert_eq!(task["results"][0]["commit_sha"], last.as_str(), "{task}");
    assert_eq!(task["runs"][0]["cloud_branch"], "claude/own", "{task}");
}

#[test]
fn a_sweep_keeps_a_copy_that_existed_before_the_first_commit_was_taken() {
    let (mut setup, _) = started("cloud-sweep-copy", false, "2h");
    let token = run_token(&setup.cloud_prompts()[0]);
    let run = format!("Priory-Run: {token}");
    let tip = setup.cloud_commit_on("claude/own", "Work", &[&run, "Priory-Result: pushed"]);
    let bare = setup.dir.join("origin/owner/repo.git");
    let copy = ["update-ref", "refs/heads/claude/a-person", &tip];
    assert!(git(&bare).args(copy).status().unwrap().success());
    setup.start();
    setup.within(180, "asks", |rows| rows.len() == 1);

    let answered = setup.priory(&["answer", "1", "open", "--revision", "1"]);

    assert!(answered.status.success(), "{answered:?}");
    setup.within(POLLED, "actions", |rows| rows.len() == 1);
    let deadline = Instant::now() + Duration::from_secs(POLLED);
    while swept(&setup) == 0 {
        assert!(Instant::now() < deadline, "the sweep never ran");
        std::thread::sleep(Duration::from_millis(300));
    }
    assert!(setup.on_bare("claude/a-person"), "a person's copy stays");
    let task = task_json(&setup, "1");
    assert!(task["runs"][0]["cloud_branch"].is_null(), "{task}");
}

/// How many tasks the cloud sweep has run for.
fn swept(setup: &Setup) -> i64 {
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.query_row("SELECT count(*) FROM cloud_sweeps", [], |row| row.get(0))
        .unwrap()
}

/// Waits until the task's one run has ended, and gives the task.
fn ended(setup: &Setup) -> serde_json::Value {
    setup.within(180, "runs", |rows| {
        rows.first().is_some_and(|row| row[7] != "-")
    });
    task_json(setup, "1")
}

/// Points `branch` on origin at a commit on `priory/1` whose tree origin lacks: listed, but never
/// fetched.
fn unfetchable(setup: &Setup, branch: &str) -> String {
    let bare = setup.dir.join("origin/owner/repo.git");
    let parent = setup.pushed("priory/1");
    let body = format!(
        "tree {}\nparent {parent}\nauthor t <t@t> 1700000000 +0000\ncommitter t <t@t> 1700000000 +0000\n\nbroken\n",
        "1".repeat(40)
    );
    let file = setup.dir.join("broken-commit");
    fs::write(&file, body).unwrap();
    let made = git(&bare)
        .args(["hash-object", "-t", "commit", "--literally", "-w"])
        .arg(&file)
        .output()
        .unwrap();
    assert!(made.status.success(), "{made:?}");
    let commit = String::from_utf8(made.stdout).unwrap().trim().to_owned();
    // `update-ref` refuses a commit whose tree is missing, so the ref file is written as it is.
    fs::create_dir_all(bare.join("refs/heads/claude")).unwrap();
    fs::write(
        bare.join(format!("refs/heads/{branch}")),
        format!("{commit}\n"),
    )
    .unwrap();
    commit
}

#[test]
fn a_branch_tip_that_never_fetches_stops_no_other_branch() {
    let (mut setup, _) = started("cloud-bad-tip", false, "2h");
    let broken = unfetchable(&setup, "claude/broken");
    setup.cloud_push(0);

    setup.start();

    let task = ended(&setup);
    assert_eq!(task["results"][0]["outcome"], "pushed", "{task}");
    setup.logged(&format!("skipped the cloud branch tip {broken}"));
}

#[test]
fn a_copy_of_the_runs_commit_off_the_start_does_not_fail_a_good_push() {
    let (mut setup, _) = started("cloud-pick", false, "2h");
    let token = run_token(&setup.cloud_prompts()[0]);
    let message = format!("Work\n\nPriory-Run: {token}\nPriory-Result: pushed");
    commit_on_origin(&setup, "claude/a-pick", &message, true);
    let own = commit_on_origin(&setup, "claude/own", &message, false);

    setup.start();

    let task = ended(&setup);
    assert_eq!(task["results"][0]["outcome"], "pushed", "{task}");
    assert_eq!(task["results"][0]["commit_sha"], own.as_str(), "{task}");
}

/// Points `branch` on origin at a commit of a person's on top of `base`.
fn built_on(setup: &Setup, branch: &str, base: &str) -> String {
    let bare = setup.dir.join("origin/owner/repo.git");
    let made = git(&bare)
        .args([
            "commit-tree",
            "-m",
            "A person's work",
            "-p",
            base,
            &format!("{base}^{{tree}}"),
        ])
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@t")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@t")
        .output()
        .unwrap();
    assert!(made.status.success(), "{made:?}");
    let commit = String::from_utf8(made.stdout).unwrap().trim().to_owned();
    let update = ["update-ref", &format!("refs/heads/{branch}"), &commit];
    assert!(git(&bare).args(update).status().unwrap().success());
    commit
}

#[test]
fn a_branch_built_on_the_runs_push_takes_neither() {
    let (mut setup, _) = started("cloud-built-on", false, "2s");
    let token = run_token(&setup.cloud_prompts()[0]);
    let run = format!("Priory-Run: {token}");
    let pushed = setup.cloud_commit_on("claude/own", "Work", &[&run, "Priory-Result: pushed"]);
    built_on(&setup, "claude/a-person", &pushed);

    setup.start();

    let task = ended(&setup);
    let result = &task["results"][0];
    assert_eq!(result["outcome"], "failed", "{task}");
    let summary = result["summary"].as_str().unwrap();
    assert!(
        summary.contains("branches `claude/a-person`, `claude/own` each hold a push of this run")
            && summary.contains("took neither"),
        "{summary}"
    );
    assert!(task["runs"][0]["cloud_branch"].is_null(), "{task}");
}

#[test]
fn a_branch_built_on_the_recorded_branch_changes_nothing() {
    let (mut setup, _) = started("cloud-built-on-recorded", false, "2h");
    let token = run_token(&setup.cloud_prompts()[0]);
    let run = format!("Priory-Run: {token}");
    let wip = setup.cloud_commit_on("claude/own", "Start", &[&run]);
    setup.start();
    setup.within(120, "runs", |_| {
        task_json(&setup, "1")["runs"][0]["cloud_branch"] == "claude/own"
    });
    built_on(&setup, "claude/a-person", &wip);

    let tip = setup.cloud_commit_on("claude/own", "Finish", &[&run, "Priory-Result: pushed"]);

    let task = ended(&setup);
    assert_eq!(task["results"][0]["outcome"], "pushed", "{task}");
    assert_eq!(task["results"][0]["commit_sha"], tip.as_str(), "{task}");
}

#[test]
fn another_outcome_with_an_untrailed_push_asks_once_then_ends_as_reported() {
    let (setup, gateway) = started("cloud-untrailed-nothing", true, "20s");
    let gateway = gateway.unwrap();
    setup.cloud_commit_on("claude/own", "Add the widget", &["Priory-Result: pushed"]);

    report(&gateway, "nothing");

    let task = ended(&setup);
    let result = &task["results"][0];
    assert_eq!(result["outcome"], "nothing", "{task}");
    assert!(result["commit_sha"].is_null(), "{task}");
    let evidence = result["evidence"].as_str().unwrap();
    assert!(
        evidence.contains("Priory took no push of this run")
            && evidence.contains("`claude/own` has commits without it"),
        "{evidence}"
    );
    let wakes = setup.cloud_wakes();
    assert_eq!(wakes.len(), 1, "one ask for the trailer");
    assert!(
        wakes[0].contains("the step ends as you reported"),
        "{wakes:?}"
    );
}

#[test]
fn a_result_about_the_start_commit_is_no_push() {
    let (setup, gateway) = started("cloud-review-start", true, "20s");
    let (gateway, session) = gateway.unwrap();
    let head = setup.pushed("priory/1");

    let (_, reported) = gateway.call(
        &session,
        "result",
        json!({ "outcome": "nothing", "summary": "Reviewed, nothing to change", "commit": head }),
    );

    assert_ne!(reported["isError"], true, "{reported}");
    let task = ended(&setup);
    assert_eq!(task["results"][0]["outcome"], "nothing", "{task}");
    assert!(setup.cloud_wakes().is_empty(), "{:?}", setup.cloud_wakes());
}

#[test]
fn a_leaked_key_on_the_runs_own_push_off_the_start_is_named() {
    let mut setup = gateway_cloud("cloud-leak-orphan");
    setup.publish(&requested(42));
    let exe = Path::new(env!("CARGO_BIN_EXE_priory"));
    setup.start_with(exe, &[("PRIORY_CLOUD_KEY", CLOUD_KEY)]);
    setup.cloud_started();
    let token = run_token(&setup.cloud_prompts()[0]);
    let message = format!("Work {CLOUD_KEY}\n\nPriory-Run: {token}\nPriory-Result: pushed");

    commit_on_origin(&setup, "claude/own", &message, true);

    let task = ended(&setup);
    let summary = task["results"][0]["summary"].as_str().unwrap();
    assert!(
        summary.contains("`claude/own` has commits since")
            && summary.contains("hold the cloud key"),
        "{summary}"
    );
    assert!(!summary.contains(CLOUD_KEY), "{summary}");
}

#[test]
fn a_retried_step_is_not_told_to_mark_the_ended_run() {
    let mut setup = gateway_cloud("cloud-retry-notices");
    let file = setup.dir.join("factory/workflows/implement.toml");
    let text = fs::read_to_string(&file).unwrap();
    let next = text
        .replacen(
            "effect = \"reversible\"",
            "effect = \"reversible\"\ntimeout = \"20s\"",
            1,
        )
        .replacen("failed = \"stop\"", "failed = \"retry\"", 1)
        + "\n[[steps]]\nid = \"retry\"\ndecides = \"human\"\neffect = \"none\"\noptions = [\"again\", \"stop\"]\nnext = { again = \"implement\", stop = \"stop\" }\n";
    assert!(next.contains("failed = \"retry\""));
    fs::write(file, next).unwrap();
    setup.publish(&requested(42));
    setup.start();
    setup.cloud_started();
    let session = setup.cloud_session();
    let gateway = Gateway::start(&setup);
    gateway.until_granted(&session);
    let token = run_token(&setup.cloud_prompts()[0]);
    setup.cloud_commit_on("claude/own", "Add the widget", &["Priory-Result: pushed"]);
    report(&(gateway, session), "pushed");
    let task = ended(&setup);
    assert_eq!(task["results"][0]["outcome"], "failed", "{task}");

    let answered = setup.priory(&["answer", "1", "again", "--revision", "1"]);

    assert!(answered.status.success(), "{answered:?}");
    let deadline = Instant::now() + Duration::from_secs(POLLED);
    while setup.cloud_prompts().len() < 2 {
        assert!(Instant::now() < deadline, "no second prompt");
        std::thread::sleep(Duration::from_millis(200));
    }
    let prompt = setup.cloud_prompts()[1].clone();
    assert!(!prompt.contains(&token), "{prompt}");
}
