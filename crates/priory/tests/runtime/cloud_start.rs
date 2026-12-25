use super::*;

#[test]
fn a_cloud_step_starts_one_cloud_session_and_its_pushed_branch_reaches_open_pr() {
    let mut setup = cloud("cloud-pushed", CLOUD);
    fs::write(
        setup.dir.join("fake/cloud-push"),
        "Add the widget\n\nIt draws a box.\nPriory-Result: is the trailer this commit ends with.\n",
    )
    .unwrap();
    // A cloud run takes no room here, so a machine with no free memory still starts it.
    setup.memory(0);
    setup.publish(&requested(42));

    setup.start();

    setup.until("asks", |rows| rows.len() == 1);
    let prompts = setup.cloud_prompts();
    assert_eq!(prompts.len(), 1, "{prompts:?}");
    let prompt = &prompts[0];
    assert!(
        prompt.starts_with("You implement one issue.\n\nImplement the issue.\n\nWhen you are done, commit your work and push it to the `claude/` branch this session was given, and to no other branch."),
        "{prompt}"
    );
    assert!(!prompt.contains("claude/priory-1-"), "{prompt}");
    let token = run_token(prompt);
    assert!(
        prompt.contains(&format!(
            "`git commit --trailer 'Priory-Run: {token}' --trailer 'Priory-Result: pushed'`"
        )),
        "{prompt}"
    );
    assert!(!prompt.contains("result tool"), "{prompt}");
    assert!(setup.typed().is_empty(), "no local claude ran");
    let runs = setup.rows("runs");
    assert_eq!(runs.len(), 1, "{runs:?}");
    assert_eq!(runs[0][4], "session_01Fake1");
    setup.gone("priory-cloud-1");
    let task = task_json(&setup, "1");
    let result = &task["results"][0];
    assert_eq!(result["outcome"], "pushed", "{task}");
    assert_eq!(result["summary"], "Add the widget", "{task}");
    assert_eq!(
        result["evidence"],
        format!(
            "It draws a box.\nPriory-Result: is the trailer this commit ends with.\n\nPriory-Run: {token}\nPriory-Result: pushed"
        ),
        "{task}"
    );
    let worktree = setup.dir.join("home/worktrees/owner/repo/1");
    let head = git(&worktree).args(["rev-parse", "HEAD"]).output().unwrap();
    let head = String::from_utf8(head.stdout).unwrap().trim().to_owned();
    assert_eq!(result["commit_sha"], head.as_str(), "{task}");
    let start = git(&worktree)
        .args(["rev-parse", "HEAD^"])
        .output()
        .unwrap();
    let start = String::from_utf8(start.stdout).unwrap().trim().to_owned();
    assert_eq!(task["runs"][0]["thread"], "session_01Fake1", "{task}");
    assert_eq!(task["runs"][0]["cloud_head"], start.as_str(), "{task}");
    let own = format!("claude/session-{token}");
    assert_eq!(task["runs"][0]["cloud_branch"], own.as_str(), "{task}");
    assert!(worktree.join("cloud.txt").exists());
    let factory = setup.dir.join("factory");
    let costs = setup.priory(&["costs", factory.to_str().unwrap()]);
    let costs = String::from_utf8_lossy(&costs.stdout);
    assert!(
        costs.contains("implement\t-\ttokens unknown for 1 record\n"),
        "{costs}"
    );

    let answered = setup.priory(&["answer", "1", "open", "--revision", "1"]);

    assert!(answered.status.success(), "{answered:?}");
    setup.until("actions", |rows| rows.len() == 1);
    let created: Vec<Vec<String>> = setup
        .gh()
        .into_iter()
        .filter(|call| call[..2] == ["pr", "create"])
        .collect();
    assert_eq!(created.len(), 1, "{created:?}");
    assert_eq!(
        [&created[0][7], &created[0][9]],
        ["priory/1", "Add the widget"]
    );
    assert_eq!(setup.pushed("priory/1"), head);
}

#[test]
fn a_cloud_step_that_pushes_nothing_by_its_timeout_ends_failed_with_the_session_link() {
    let mut setup = cloud(
        "cloud-deadline",
        &CLOUD.replace(
            "effect = \"reversible\"",
            "effect = \"reversible\"\ntimeout = \"2s\"",
        ),
    );
    setup.publish(&requested(42));

    setup.start();

    let runs = setup.until("runs", |rows| rows.first().is_some_and(|row| row[7] != "-"));
    assert_eq!(runs[0][4], "session_01Fake1");
    let task = task_json(&setup, "1");
    let result = &task["results"][0];
    assert_eq!(result["outcome"], "failed", "{task}");
    let summary = result["summary"].as_str().unwrap();
    assert!(
        summary.starts_with(&format!(
            "cloud session session_01Fake1 pushed no commit with `Priory-Run: {}`",
            run_token(&setup.cloud_prompts()[0])
        )),
        "{summary}"
    );
    assert!(
        summary.ends_with("within 2s. A cloud run cannot ask, so open the session to see why: https://claude.ai/code/session_01Fake1"),
        "{summary}"
    );
    assert_eq!(setup.cloud_prompts().len(), 1);
}

#[test]
fn a_cloud_push_without_the_done_trailer_keeps_the_step_until_a_push_with_it() {
    let mut setup = cloud("cloud-wip", CLOUD);
    setup.cloud_pushes("Start the widget\n\nWork in progress.\n");
    fs::write(setup.dir.join("fake/cloud-wip"), "").unwrap();
    setup.publish(&requested(42));
    setup.start();
    setup.cloud_started();
    let branch = pushed_branch(&setup.cloud_prompts()[0]);
    let wip = setup.pushed(&branch);

    // A push is seen by the minute's poll and taken 15 seconds later, as work in progress.
    for _ in 0..180 {
        if task_json(&setup, "1")["runs"][0]["cloud_head"] == wip.as_str() {
            break;
        }
        std::thread::sleep(Duration::from_secs(1));
    }
    let task = task_json(&setup, "1");
    assert_eq!(task["runs"][0]["cloud_head"], wip.as_str(), "{task}");
    assert!(
        task["results"].as_array().is_none_or(Vec::is_empty),
        "{task}"
    );
    assert_eq!(setup.rows("runs")[0][7], "-");

    let done = setup.cloud_commit(0, "Add the widget", Some("Priory-Result: pushed"));

    setup.within(180, "asks", |rows| rows.len() == 1);
    let task = task_json(&setup, "1");
    let result = &task["results"][0];
    assert_eq!(result["outcome"], "pushed", "{task}");
    assert_eq!(result["summary"], "Add the widget", "{task}");
    assert_eq!(result["commit_sha"], done.as_str(), "{task}");
}

#[test]
fn a_cloud_run_started_before_the_done_trailer_ends_on_its_first_push_after_an_upgrade() {
    let mut setup = cloud("cloud-upgrade", CLOUD);
    setup.publish(&requested(42));
    setup.start();
    setup.cloud_started();
    setup.crash();
    // The state as the version before the done trailer left it.
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.execute_batch(
        "DROP TABLE cloud_wips; DROP TABLE IF EXISTS cloud_firsts; PRAGMA user_version = 137;",
    )
    .unwrap();
    drop(db);
    setup.start();

    let pushed = setup.cloud_commit(0, "Add the widget", None);

    setup.within(180, "runs", |rows| {
        rows.first().is_some_and(|row| row[7] != "-")
    });
    let task = task_json(&setup, "1");
    let result = &task["results"][0];
    assert_eq!(result["outcome"], "pushed", "{task}");
    assert_eq!(result["commit_sha"], pushed.as_str(), "{task}");
}

#[test]
fn a_cloud_push_without_the_done_trailer_alone_fails_at_the_timeout_naming_its_commit() {
    let mut setup = cloud(
        "cloud-wip-deadline",
        &CLOUD.replace(
            "effect = \"reversible\"",
            "effect = \"reversible\"\ntimeout = \"2s\"",
        ),
    );
    setup.cloud_pushes("Start the widget\n");
    fs::write(setup.dir.join("fake/cloud-wip"), "").unwrap();
    setup.publish(&requested(42));

    setup.start();

    setup.within(180, "runs", |rows| {
        rows.first().is_some_and(|row| row[7] != "-")
    });
    let wip = setup.pushed(&pushed_branch(&setup.cloud_prompts()[0]));
    let task = task_json(&setup, "1");
    let result = &task["results"][0];
    assert_eq!(result["outcome"], "failed", "{task}");
    let summary = result["summary"].as_str().unwrap();
    assert!(
        summary.starts_with(&format!(
            "cloud session session_01Fake1 pushed {wip} (\"Start the widget\") to claude/session-"
        )),
        "{summary}"
    );
    assert!(
        summary.contains("and no commit with `Priory-Result: pushed` within 2s."),
        "{summary}"
    );
}

#[test]
fn a_cloud_session_that_did_not_start_ends_its_step_failed() {
    for (name, file, says) in [
        (
            "cloud-fail",
            "cloud-fail",
            "claude --cloud exited 1: Error: Not logged in. Run claude auth login.",
        ),
        (
            "cloud-trust",
            "cloud-trust",
            "claude --cloud asked whether to trust ",
        ),
    ] {
        let mut setup = cloud(name, CLOUD);
        setup.hold(file);
        setup.publish(&requested(42));

        setup.start();

        let runs = setup.until("runs", |rows| rows.first().is_some_and(|row| row[7] != "-"));
        let task = task_json(&setup, "1");
        let result = &task["results"][0];
        assert_eq!(result["outcome"], "failed", "{task}");
        let summary = result["summary"].as_str().unwrap();
        assert!(
            summary.starts_with(&format!("the cloud session did not start: {says}")),
            "{summary}"
        );
        assert_eq!(setup.cloud_prompts().len(), 1, "{runs:?}");
    }
}

#[test]
fn cloud_setup_script_prints_a_script_that_writes_the_factorys_instructions_and_skills() {
    let setup = Setup::new("cloud-setup-script");
    setup.kit("Run the gate before every result.\n");
    let factory = setup.dir.join("factory");

    let printed = setup.priory(&["cloud", "setup-script", factory.to_str().unwrap()]);

    assert!(printed.status.success(), "{printed:?}");
    let home = setup.dir.join("cloud-home");
    let ran = setup
        .command("bash")
        .arg("-c")
        .arg(String::from_utf8(printed.stdout).unwrap())
        .env("HOME", &home)
        .output()
        .unwrap();
    assert!(ran.status.success(), "{ran:?}");
    assert_eq!(
        fs::read_to_string(home.join(".claude/CLAUDE.md")).unwrap(),
        "Run the gate before every result.\n"
    );
    assert_eq!(
        fs::read_to_string(home.join(".claude/skills/release-notes/SKILL.md")).unwrap(),
        SKILL
    );
    assert_eq!(
        fs::read(home.join(".claude/skills/release-notes/templates/notes.md")).unwrap(),
        b"## Changes\n\xff\n"
    );
}

#[test]
fn cloud_setup_script_of_a_gateway_factory_merges_the_gateways_server_and_permission_once() {
    let setup = Setup::new("cloud-setup-gateway");
    setup.kit("Run the gate before every result.\n");
    setup.settings(GATEWAY);
    let factory = setup.dir.join("factory");
    let printed = setup.priory(&["cloud", "setup-script", factory.to_str().unwrap()]);
    assert!(printed.status.success(), "{printed:?}");
    let script = String::from_utf8(printed.stdout).unwrap();
    let parsed = setup
        .command("sh")
        .args(["-n", "-c", &script])
        .output()
        .unwrap();
    assert!(parsed.status.success(), "{parsed:?}");
    let home = setup.dir.join("cloud-home");
    fs::create_dir_all(home.join(".claude")).unwrap();
    fs::write(
        home.join(".claude.json"),
        r#"{"theme": "dark", "mcpServers": {"other": {"type": "stdio", "command": "other"}}}"#,
    )
    .unwrap();
    fs::write(
        home.join(".claude/settings.json"),
        r#"{"model": "opus", "permissions": {"allow": ["Bash(ls:*)"], "deny": ["WebFetch"]}}"#,
    )
    .unwrap();
    let run = || {
        let ran = setup
            .command("bash")
            .arg("-c")
            .arg(&script)
            .env("HOME", &home)
            .output()
            .unwrap();
        assert!(ran.status.success(), "{ran:?}");
        ["../.claude.json", "settings.json"]
            .map(|file| fs::read_to_string(home.join(".claude").join(file)).unwrap())
    };

    let once = run();
    let twice = run();

    assert_eq!(once, twice);
    let config: serde_json::Value = serde_json::from_str(&once[0]).unwrap();
    assert_eq!(
        config,
        json!({ "theme": "dark", "mcpServers": {
            "other": { "type": "stdio", "command": "other" },
            "priory": { "type": "http", "url": "https://diocese.example/mcp", "headers": {
                "Authorization": "Bearer ${PRIORY_CLOUD_KEY}",
                "X-Priory-Session": "${CLAUDE_CODE_REMOTE_SESSION_ID}" } } } })
    );
    let settings: serde_json::Value = serde_json::from_str(&once[1]).unwrap();
    assert_eq!(
        settings,
        json!({ "model": "opus",
            "permissions": { "allow": ["Bash(ls:*)", "mcp__priory"], "deny": ["WebFetch"] } })
    );
    assert!(!script.contains(CLOUD_KEY), "{script}");
    assert_eq!(
        fs::read_to_string(home.join(".claude/CLAUDE.md")).unwrap(),
        "Run the gate before every result.\n"
    );

    // Without the gateway, the script leaves both files alone.
    setup.settings("");
    let printed = setup.priory(&["cloud", "setup-script", factory.to_str().unwrap()]);
    assert!(
        !String::from_utf8(printed.stdout)
            .unwrap()
            .contains("mcp__priory")
    );
}

#[test]
fn each_cloud_step_of_one_agent_starts_its_own_session_with_the_whole_prompt() {
    let mut setup = cloud("cloud-fix", &cloud_then_fix());
    setup.cloud_pushes("Add the widget\n");
    setup.request_with_issue();
    setup.hold("cloud-orphan");

    setup.start();

    setup.within(150, "asks", |rows| rows.len() == 1);
    let prompts = setup.cloud_prompts();
    assert_eq!(prompts.len(), 3, "{prompts:?}");
    for (prompt, step) in prompts.iter().zip([
        "Implement the issue.",
        "Implement the issue.",
        "Fix the review.",
    ]) {
        assert!(
            prompt.starts_with(&format!("You implement one issue.\n\n{step}\n\n")),
            "{prompt}"
        );
        assert_eq!(prompt.matches(step).count(), 1, "{prompt}");
        assert_eq!(
            prompt
                .matches("github.issues.labeled owner/repo#42")
                .count(),
            1,
            "{prompt}"
        );
        assert!(!prompt.contains("result tool"), "{prompt}");
    }
    let mut branches: Vec<_> = prompts.iter().map(|prompt| pushed_branch(prompt)).collect();
    branches.dedup();
    assert_eq!(branches.len(), 3, "{branches:?}");
    let task = task_json(&setup, "1");
    let results = task["results"].as_array().unwrap();
    let outcomes: Vec<_> = results.iter().map(|result| &result["outcome"]).collect();
    assert_eq!(outcomes, ["failed", "pushed", "pushed"], "{task}");
    assert!(
        results[0]["summary"]
            .as_str()
            .unwrap()
            .contains("does not descend from"),
        "{task}"
    );
    assert_ne!(results[1]["commit_sha"], results[2]["commit_sha"], "{task}");
    let worktree = setup.dir.join("home/worktrees/owner/repo/1");
    assert!(worktree.join("README.md").exists());
    assert_eq!(
        fs::read_to_string(worktree.join("cloud.txt")).unwrap(),
        "cloud 3\n"
    );
}

#[test]
fn a_cloud_session_starts_from_the_pushed_task_branch_and_sees_no_other() {
    let mut setup = cloud("cloud-isolated", CLOUD);
    setup.settings(&format!(
        "[repos.\"owner/repo\"]\ncloud = true\nsetup = {{ shell = \"echo local > local.txt; git add local.txt; {COMMITS} local; git branch other; git switch -q other; {COMMITS} secret --allow-empty; git switch -q priory/1\" }}\n"
    ));
    setup.cloud_pushes("Add the widget\n");
    setup.publish(&requested(42));

    setup.start_with(
        Path::new(env!("CARGO_BIN_EXE_priory")),
        &[("CCR_FORCE_BUNDLE", "1")],
    );

    setup.until("asks", |rows| rows.len() == 1);
    let seen = setup.cloud_seen();
    assert_eq!(seen.len(), 1, "{seen:?}");
    assert!(
        seen[0].ends_with("home/cloud/owner/repo heads=priory/1 dirty=0 bundle=unset"),
        "{seen:?}"
    );
    let worktree = setup.dir.join("home/worktrees/owner/repo/1");
    for file in ["local.txt", "cloud.txt"] {
        assert!(worktree.join(file).exists(), "{file}");
    }
    let parent = git(&worktree)
        .args(["rev-parse", "HEAD^"])
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8(parent.stdout).unwrap().trim(),
        setup.pushed("priory/1")
    );
    assert!(!setup.dir.join("home/cloud/owner/repo/.git").exists());
}

#[test]
fn a_worktree_with_changes_starts_no_cloud_session() {
    let mut setup = cloud("cloud-dirty", CLOUD);
    setup.settings(
        "[repos.\"owner/repo\"]\ncloud = true\nsetup = { shell = \"echo mine > mine.txt; echo more >> README.md\" }\n",
    );
    setup.publish(&requested(42));

    setup.start();

    let reason = setup.blocked();
    assert!(
        reason.contains("1 unstaged") && reason.contains("1 untracked"),
        "{reason}"
    );
    assert_eq!(setup.cloud_prompts().len(), 0);
    let worktree = setup.dir.join("home/worktrees/owner/repo/1");
    assert!(worktree.join("mine.txt").exists());
}

#[test]
fn a_task_branch_that_origin_refuses_starts_no_cloud_session() {
    let mut setup = cloud("cloud-refused", CLOUD);
    let hook = setup.dir.join("origin/owner/repo.git/hooks/pre-receive");
    fs::write(&hook, "#!/bin/sh\necho no pushes >&2\nexit 1\n").unwrap();
    fs::set_permissions(&hook, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    setup.publish(&requested(42));

    setup.start();

    setup.until("runs", |rows| rows.first().is_some_and(|row| row[7] != "-"));
    let task = task_json(&setup, "1");
    let result = &task["results"][0];
    assert_eq!(result["outcome"], "failed", "{task}");
    let summary = result["summary"].as_str().unwrap();
    assert!(
        summary.starts_with("the cloud session did not start: ") && summary.contains("no pushes"),
        "{summary}"
    );
    assert_eq!(setup.cloud_prompts().len(), 0);
}

#[test]
fn a_start_that_may_have_made_a_session_blocks_the_task_and_a_resume_sends_the_whole_prompt() {
    for (name, file, text, says) in [
        ("cloud-quiet", "cloud-quiet", "", "printed no session id"),
        ("cloud-late", "cloud-hang", "", "did not exit within 8s"),
        (
            "cloud-unsent",
            "cloud-wake-fail",
            "",
            "cloud session session_01Fake1 started, but its prompt was not sent",
        ),
        (
            "cloud-elsewhere",
            "cloud-note",
            "Branch priory/1 is not on GitHub, so the cloud session starts from the default branch, main\n",
            "https://claude.ai/code/session_01Fake1",
        ),
    ] {
        let mut setup = cloud(name, CLOUD);
        setup.settings(&format!("command_timeout = \"8s\"\n{CLOUD_ON}"));
        setup.cloned();
        fs::write(setup.dir.join("fake").join(file), text).unwrap();
        setup.request_with_issue();

        setup.start();

        let reason = setup.blocked();
        assert!(
            reason.contains("may have started a cloud session"),
            "{reason}"
        );
        assert!(reason.contains(says), "{reason}");
        assert_eq!(setup.cloud_prompts().len(), 1);
        setup.release(file);

        person(&setup, "resume", &["1"]);

        setup.until("runs", |rows| {
            rows.iter().any(|row| row[4] == "session_01Fake2")
        });
        let prompt = &setup.cloud_prompts()[1];
        for part in [
            "\n\nImplement the issue.\n\n",
            "github.issues.labeled owner/repo#42",
        ] {
            assert_eq!(prompt.matches(part).count(), 1, "{prompt}");
        }
    }
}

#[test]
fn a_daemon_that_stops_while_claude_cloud_runs_blocks_the_task() {
    let mut setup = cloud("cloud-stopped", CLOUD);
    setup.hold("cloud-hang");
    setup.publish(&requested(42));
    setup.start();
    setup.written("fake/cloud-seen.log");

    setup.crash();
    setup.start();

    let reason = setup.blocked();
    assert!(
        reason.contains("may or may not have started a cloud session"),
        "{reason}"
    );
    assert_eq!(setup.cloud_prompts().len(), 1);
}

#[test]
fn a_cloud_start_hangs_off_the_tick_and_a_kill_blocks_its_task() {
    let mut setup = cloud("cloud-hang", CLOUD);
    setup.hold("cloud-hang");
    setup.calls(&[result("passed")]);
    setup.local_task(43);
    setup.publish(&requested(42));
    // The factory is read at the start, so its local workflow is there by then.
    setup.start();
    setup.written("fake/cloud-seen.log");

    setup.until("tasks", |rows| with(rows, 4, "done") == 1);

    let runs = setup.rows("runs");
    let task = runs
        .iter()
        .find(|row| row.iter().any(|cell| cell == "implement"))
        .unwrap_or_else(|| panic!("{runs:?}"))[1]
        .clone();
    setup.tmux(&["kill-session", "-t", &format!("=priory-cloud-{task}")]);
    let tasks = setup.until("tasks", |rows| with(rows, 4, "blocked") == 1);
    assert!(
        tasks
            .iter()
            .any(|row| row[7].contains("may have started a cloud session")),
        "{tasks:?}"
    );
    assert_eq!(setup.cloud_prompts().len(), 1);
}

#[test]
fn a_cloud_poll_hangs_off_the_tick_and_never_prompts() {
    let mut setup = cloud("cloud-poll", CLOUD);
    setup.calls(&[result("passed")]);
    setup.publish(&requested(42));
    setup.start();
    setup.cloud_started();
    setup.crash();
    setup.hold("git-hang-ls");
    setup.local_task(43);
    setup.start();
    setup.written("fake/git-ls.log");

    setup.until("tasks", |rows| with(rows, 4, "done") == 1);

    let asked = setup.faked("git-ls.log");
    assert!(
        asked.starts_with("0 ") && asked.contains("-oBatchMode=yes"),
        "{asked}"
    );
    setup.logged("ls-remote");
}

#[test]
fn a_push_that_cannot_be_taken_yet_waits_and_loses_nothing() {
    let mut setup = cloud("cloud-wait", CLOUD);
    let worktree = setup.dir.join("home/worktrees/owner/repo/1");
    setup.publish(&requested(42));
    setup.start();
    setup.cloud_started();
    setup.crash();
    setup.cloud_push(0);

    setup.hold("git-no-commit");
    setup.start();
    setup.logged("the connection dropped");
    setup.crash();
    setup.release("git-no-commit");

    fs::write(worktree.join("README.md"), "mine\n").unwrap();
    setup.start();
    setup.logged("1 unstaged");
    setup.crash();
    assert_eq!(
        fs::read_to_string(worktree.join("README.md")).unwrap(),
        "mine\n"
    );
    for args in [
        &["checkout", "-q", "README.md"][..],
        &["switch", "-qc", "mine"],
    ] {
        assert!(git(&worktree).args(args).status().unwrap().success());
    }
    setup.start();
    setup.logged("is on mine, not on priory/1");
    setup.crash();
    assert!(!worktree.join("cloud.txt").exists());
    assert!(
        git(&worktree)
            .args(["switch", "-q", "priory/1"])
            .status()
            .unwrap()
            .success()
    );

    setup.start();

    setup.until("asks", |rows| rows.len() == 1);
    assert!(worktree.join("cloud.txt").exists());
    assert_eq!(task_json(&setup, "1")["results"][0]["outcome"], "pushed");
    assert_eq!(setup.cloud_prompts().len(), 1);
}

#[test]
fn feedback_during_a_cloud_run_reaches_the_next_steps_ask_and_keeps_the_push() {
    let mut setup = cloud("cloud-feedback", CLOUD);
    setup.publish(&requested(42));
    setup.start();
    setup.cloud_started();
    setup.publish(&issue_commented(801));
    setup.until("inbox", |rows| rows.len() == 2 && rows[1][4] == "kept");
    setup.crash();
    setup.cloud_push(0);

    setup.start();

    setup.until("asks", |rows| rows.len() == 1);
    let task = task_json(&setup, "1");
    assert_eq!(task["results"][0]["outcome"], "pushed", "{task}");
    assert!(
        task["asks"][0]["text"]
            .as_str()
            .unwrap()
            .contains("Also the empty case."),
        "{task}"
    );
}

#[test]
fn feedback_during_a_cloud_run_reaches_the_next_cloud_steps_prompt() {
    let mut setup = cloud("cloud-feedback-fix", &cloud_then_fix());
    setup.publish(&requested(42));
    setup.start();
    setup.cloud_started();
    setup.publish(&issue_commented(801));
    setup.until("inbox", |rows| rows.len() == 2 && rows[1][4] == "kept");
    setup.crash();
    setup.cloud_push(0);

    setup.start();

    setup.until("runs", |rows| {
        rows.iter().any(|row| row[4] == "session_01Fake2")
    });
    let prompt = &setup.cloud_prompts()[1];
    assert!(prompt.contains("Fix the review."), "{prompt}");
    assert!(prompt.contains("Also the empty case."), "{prompt}");
}

#[test]
fn a_cloud_step_after_a_result_with_a_brief_gets_the_brief_in_its_prompt() {
    let mut setup = cloud_after_a_brief("cloud-brief");
    setup.publish(&requested(42));

    setup.start();

    setup.until("runs", |rows| {
        rows.iter().any(|row| row[4] == "session_01Fake1")
    });
    let prompt = &setup.cloud_prompts()[0];
    assert!(
        prompt.contains(
            "Implement the issue.\nBrief: Add --dry-run to sweep.\nList what it would delete.\n\n"
        ),
        "{prompt}"
    );
}

#[test]
fn a_live_cloud_run_stays_one_when_its_agent_turns_local() {
    let mut setup = cloud("cloud-to-local", CLOUD);
    setup.publish(&requested(42));
    setup.start();
    setup.cloud_started();
    setup.crash();
    fs::write(setup.dir.join("factory/agents/implementer/agent.md"), AGENT).unwrap();
    setup.cloud_push(0);

    setup.start();

    setup.until("asks", |rows| rows.len() == 1);
    let runs = setup.rows("runs");
    assert_eq!(runs.len(), 1, "{runs:?}");
    assert_eq!(task_json(&setup, "1")["results"][0]["outcome"], "pushed");
    assert!(setup.typed().is_empty(), "{:?}", setup.typed());
}

#[test]
fn a_live_local_run_that_exits_ends_when_its_agent_turned_cloud() {
    let workflow = CLOUD.replace("pushed =", "passed =");
    let mut setup = Setup::with_workflow("local-to-cloud", &workflow);
    setup.hold("hold-call");
    setup.calls(&[result("passed")]);
    setup.publish(&requested(42));
    setup.start();
    setup.written("fake/submitted");
    setup.crash();
    fs::write(
        setup.dir.join("factory/agents/implementer/agent.md"),
        CLOUD_AGENT,
    )
    .unwrap();
    fs::write(setup.dir.join("factory/workflows/implement.toml"), CLOUD).unwrap();
    setup.start();
    setup.until("runs", |rows| rows.len() == 1 && rows[0][7] == "-");

    setup.tmux(&["kill-session", "-t", "=priory-1"]);

    setup.until("runs", |rows| rows.first().is_some_and(|row| row[7] != "-"));
}

#[test]
fn cloud_runs_past_the_cap_wait_and_hold_up_no_local_task() {
    let mut setup = cloud("cloud-cap", CLOUD);
    setup.settings(&format!("[cloud]\nmax = 1\n{CLOUD_ON}"));
    setup.calls(&[result("passed")]);
    setup.publish(&requested(42));
    setup.start();
    setup.cloud_started();
    setup.crash();
    setup.publish(&requested(44));
    setup.local_task(43);

    setup.start();

    let tasks = setup.until("tasks", |rows| with(rows, 4, "done") == 1);
    assert!(
        tasks
            .iter()
            .any(|row| row[7].contains("waits for a cloud run to end: 1 of at most 1")),
        "{tasks:?}"
    );
    assert_eq!(setup.cloud_prompts().len(), 1);
}

#[test]
fn a_cloud_agent_never_starts_in_a_sandboxed_workflow() {
    let mut setup = cloud("cloud-sandbox", &format!("sandbox = \"jail\"\n{CLOUD}"));
    setup.settings("[sandboxes.jail]\nkind = \"bwrap\"\n");
    setup.publish(&requested(42));

    setup.start();

    setup.logged("runs in the cloud, so the workflow cannot have `sandbox`");
    let code = setup.daemon.as_mut().unwrap().wait().unwrap().code();
    assert_eq!(code, Some(1));
    assert_eq!(setup.cloud_prompts().len(), 0);
}

#[test]
fn a_daemon_restart_keeps_a_live_cloud_run_and_claims_its_later_push() {
    let mut setup = cloud("cloud-restart", CLOUD);
    setup.publish(&requested(42));
    setup.start();
    setup.until("runs", |rows| {
        rows.first().is_some_and(|row| row[4] == "session_01Fake1")
    });
    setup.crash();
    setup.cloud_push(0);

    setup.start();

    setup.until("asks", |rows| rows.len() == 1);
    let runs = setup.rows("runs");
    assert_eq!(runs.len(), 1, "{runs:?}");
    assert_eq!(setup.cloud_prompts().len(), 1);
    assert_eq!(task_json(&setup, "1")["results"][0]["outcome"], "pushed");
}

#[test]
fn a_session_check_that_got_no_answer_waits_for_the_deadline_and_kills_the_session() {
    let mut setup = cloud("cloud-check-hangs", CLOUD);
    setup.settings(&format!("command_timeout = \"8s\"\n{CLOUD_ON}"));
    setup.hold("cloud-hang");
    setup.hold("tmux-hang-has-session");
    setup.request_with_issue();

    setup.start();

    let reason = setup.blocked();
    assert!(reason.contains("did not exit within 8s"), "{reason}");
    assert!(!setup.dir.join("fake/tmux-hang-has-session").exists());
    setup.gone("priory-cloud-1");
}
