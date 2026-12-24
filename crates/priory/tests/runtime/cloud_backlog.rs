use super::*;

impl Setup {
    /// Whether the bare origin has `branch`.
    fn on_origin(&self, branch: &str) -> bool {
        git(&self.dir.join("origin/owner/repo.git"))
            .args(["show-ref", "--verify", "--quiet"])
            .arg(format!("refs/heads/{branch}"))
            .status()
            .unwrap()
            .success()
    }

    /// Writes an executable hook of the bare origin.
    fn origin_hook(&self, name: &str, script: &str) {
        let hook = self.dir.join("origin/owner/repo.git/hooks").join(name);
        fs::write(&hook, format!("#!/bin/sh\n{script}")).unwrap();
        fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
    }
}

/// Cloud tasks that a review request starts and its removal drops.
fn cloud_reviews(name: &str) -> Setup {
    let setup = cloud(name, CLOUD);
    fs::write(
        setup.dir.join("factory/triggers/review.toml"),
        REVIEW_TRIGGER,
    )
    .unwrap();
    setup
}

/// More events than one pass of the loop handles.
fn publish_a_backlog(setup: &Setup) {
    for at in 0..150 {
        setup.publish(&Message::new("t.event", json!({ "at": at })));
    }
}

#[test]
fn a_backlog_that_withdraws_a_cloud_task_starts_no_session_and_pushes_nothing() {
    let mut setup = cloud_reviews("cloud-backlog-start");
    setup.publish_all(&review_request(1));
    publish_a_backlog(&setup);
    setup.publish(&review_event(
        "github.pull_request.review_request_removed",
        2,
    ));

    setup.start();

    setup.until("tasks", |rows| rows.len() == 1 && rows[0][4] == "dropped");
    std::thread::sleep(Duration::from_secs(2));
    assert!(setup.rows("runs").is_empty());
    assert!(setup.cloud_prompts().is_empty());
    assert!(!setup.on_origin("priory/1"));
}

#[test]
fn a_backlog_that_withdraws_a_live_cloud_run_takes_no_push() {
    let mut setup = cloud_reviews("cloud-backlog-push");
    setup.publish_all(&review_request(1));
    setup.start();
    setup.cloud_started();
    setup.crash();
    setup.cloud_push(0);
    publish_a_backlog(&setup);
    setup.publish(&review_event(
        "github.pull_request.review_request_removed",
        2,
    ));

    setup.start();

    setup.within(POLLED, "tasks", |rows| rows[0][4] == "dropped");
    std::thread::sleep(Duration::from_secs(2));
    let [_, reason] = held_as(&setup, "1");
    assert!(
        reason.contains("its cloud session still runs: https://claude.ai/code/session_01Fake1"),
        "{reason}"
    );
    assert!(task_json(&setup, "1")["results"][0].is_null());
    assert!(
        !setup
            .dir
            .join("home/worktrees/owner/repo/1/cloud.txt")
            .exists()
    );
}

#[test]
fn a_cloud_push_is_taken_once_the_daemon_read_its_backlog() {
    let mut setup = cloud_reviews("cloud-backlog-taken");
    setup.publish_all(&review_request(1));
    setup.start();
    setup.cloud_started();
    setup.crash();
    setup.cloud_push(0);
    publish_a_backlog(&setup);

    setup.start();

    setup.within(POLLED, "asks", |rows| rows.len() == 1);
    assert_eq!(setup.cloud_prompts().len(), 1);
    assert_eq!(task_json(&setup, "1")["results"][0]["outcome"], "pushed");
}

#[test]
fn a_cloud_push_never_replaces_an_ignored_local_file() {
    let mut setup = cloud("cloud-ignored", CLOUD);
    setup.publish(&requested(42));
    setup.start();
    setup.cloud_started();
    setup.crash();
    let worktree = setup.dir.join("home/worktrees/owner/repo/1");
    let exclude = setup.dir.join("home/repos/owner/repo/.git/info/exclude");
    fs::create_dir_all(exclude.parent().unwrap()).unwrap();
    fs::write(exclude, "cloud.txt\n").unwrap();
    let file = worktree.join("cloud.txt");
    fs::write(&file, "mine\n").unwrap();
    setup.cloud_push(0);

    setup.start();

    setup.logged("would be overwritten by merge");
    setup.crash();
    assert_eq!(fs::read_to_string(&file).unwrap(), "mine\n");
    fs::remove_file(&file).unwrap();
    setup.start();
    setup.until("asks", |rows| rows.len() == 1);
    assert_eq!(fs::read_to_string(&file).unwrap(), "cloud\n");
}

#[test]
fn a_cloud_push_of_the_start_commit_is_no_work_yet() {
    let mut setup = cloud("cloud-start-commit", CLOUD);
    setup.publish(&requested(42));
    setup.start();
    setup.cloud_started();
    setup.crash();
    let branch = pushed_branch(&setup.cloud_prompts()[0]);
    let bare = setup.dir.join("origin/owner/repo.git");
    let start = setup.pushed("priory/1");
    assert!(
        git(&bare)
            .args(["update-ref", &format!("refs/heads/{branch}"), &start])
            .status()
            .unwrap()
            .success()
    );

    setup.start();

    // The first poll comes at once after a restart.
    std::thread::sleep(Duration::from_secs(4));
    let runs = setup.rows("runs");
    assert_eq!(runs[0][7], "-", "{runs:?}");
    setup.crash();
    setup.cloud_push(0);
    setup.start();
    setup.within(POLLED, "asks", |rows| rows.len() == 1);
    assert_eq!(task_json(&setup, "1")["results"][0]["outcome"], "pushed");
}

#[test]
fn a_staged_task_starts_no_cloud_session_and_pushes_nothing() {
    let mut setup = cloud("cloud-staged", CLOUD);
    setup.staged();
    setup.publish(&requested(42));

    setup.start();

    assert_eq!(
        setup.blocked(),
        "staged: step implement pushes the task's branch to GitHub, so its cloud run did not start"
    );
    assert_eq!(setup.cloud_prompts().len(), 0);
    assert!(!setup.on_origin("priory/1"));
}

#[test]
fn a_retry_after_a_failed_cloud_session_reads_the_feedback_again() {
    let workflow = cloud_then_fix();
    let (first, fix) = workflow.rsplit_once("failed = \"stop\"").unwrap();
    let mut setup = cloud(
        "cloud-feedback-retry",
        &format!("{first}failed = \"fix\"{fix}"),
    );
    setup.request_with_issue();
    setup.start();
    setup.cloud_started();
    setup.publish(&issue_commented(801));
    setup.until("inbox", |rows| {
        rows.iter().filter(|row| row[4] == "kept").count() == 1
    });
    setup.crash();
    setup.cloud_push(0);
    setup.cloud_pushes("Fix the widget\n");
    setup.hold("cloud-orphan");

    setup.start();

    setup.within(150, "asks", |rows| rows.len() == 1);
    let prompts = setup.cloud_prompts();
    assert_eq!(prompts.len(), 3, "{prompts:?}");
    for prompt in &prompts[1..] {
        for part in [
            "Fix the review.",
            "Also the empty case.",
            "github.issues.labeled owner/repo#42",
        ] {
            assert_eq!(prompt.matches(part).count(), 1, "{part}: {prompt}");
        }
        assert!(!prompt.contains("result tool"), "{prompt}");
    }
}

/// Task 3, blocked since it holds a commit of task 2, the parent it stacks on, that is not on origin.
fn stacked_on_unpushed(name: &str) -> Setup {
    let workflow = CLOUD.replace("\"implementer\"", "\"cloud\"");
    let mut setup = batched_with(name, &workflow);
    let settings = setup.dir.join("factory/factory.toml");
    let text = fs::read_to_string(&settings).unwrap();
    fs::write(settings, format!("{text}\n{CLOUD_ON}")).unwrap();
    let agent = setup.dir.join("factory/agents/cloud");
    fs::create_dir_all(&agent).unwrap();
    fs::write(agent.join("agent.md"), CLOUD_AGENT).unwrap();
    let mut entries = [entry("e1", "ENG-40", &[]), entry("e2", "ENG-41", &["e1"])];
    entries[1]["after"][0]["moment"] = json!("waiting");
    setup.calls(&[planned(json!({ "title": "t", "entries": entries }))]);
    setup.cloud_pushes("Add the widget\n");
    let parent = setup.dir.join("home/worktrees/owner/repo/2");
    let hooked = setup.dir.join("hooked");
    // A commit the parent makes right after `open-pr` pushed its branch.
    setup.origin_hook(
        "post-receive",
        &format!(
            "git cat-file -e priory/2:cloud.txt 2> /dev/null || exit 0\n\
             [ -e '{hooked}' ] && exit 0\ntouch '{hooked}'\n\
             unset $(git rev-parse --local-env-vars)\ncd '{parent}'\n\
             {COMMITS} unpushed --allow-empty\n",
            hooked = hooked.display(),
            parent = parent.display(),
        ),
    );
    batch_add(&setup, &["ENG-40", "ENG-41"]);
    setup.start();
    let go = setup.within(POLLED, "asks", |rows| rows.len() == 1);
    person(&setup, "answer", &[&go[0][0], "go", "--revision", "1"]);
    let asks = setup.until("asks", |rows| rows.iter().any(|row| row[1] == "2"));

    person(&setup, "answer", &[&asks[0][0], "open", "--revision", "1"]);

    blocked_on_parent(&setup);
    setup
}

fn blocked_on_parent(setup: &Setup) {
    let tasks = setup.until("tasks", |rows| {
        rows.iter().any(|row| row[0] == "3" && row[4] == "blocked")
    });
    let child = tasks.iter().find(|row| row[0] == "3").unwrap();
    assert!(
        child[7].contains("holds commits of priory/2 that are not on origin"),
        "{child:?}"
    );
    assert_eq!(setup.cloud_prompts().len(), 1);
    assert!(!setup.on_origin("priory/3"));
}

/// Publishes the close of task 2's pull request, then resumes task 3.
fn resume_after_close(setup: &Setup, merged: bool) {
    let kind = "github.pull_request.closed";
    setup.publish(&on_pull_2(
        kind,
        json!({ "merged": merged, "github_id": 400 }),
    ));
    setup.until("inbox", |rows| {
        rows.iter().any(|row| row[1] == kind && row[4] != "-")
    });
    person(setup, "resume", &["3"]);
}

/// Pushes the commit task 3 started from to its parent's branch, and resumes task 3.
fn starts_once_pushed(setup: &Setup) {
    let child = setup.dir.join("home/worktrees/owner/repo/3");
    setup.git(
        &child,
        &["push", "-q", "origin", "HEAD:refs/heads/priory/2"],
    );
    person(setup, "resume", &["3"]);
    setup.until("asks", |rows| rows.iter().any(|row| row[1] == "3"));
    assert_eq!(setup.cloud_prompts().len(), 2);
}

#[test]
fn a_stacked_task_never_pushes_its_parents_unpushed_commits() {
    starts_once_pushed(&stacked_on_unpushed("cloud-stacked"));
}

#[test]
fn a_stacked_task_never_pushes_a_closed_parents_unpushed_commits() {
    let setup = stacked_on_unpushed("cloud-stacked-closed");
    // The close wakes the parent, whose own cloud step would push the commit.
    setup.origin_hook("pre-receive", "! grep -q refs/heads/priory/2\n");

    resume_after_close(&setup, false);

    blocked_on_parent(&setup);
    setup.origin_hook("pre-receive", "exit 0\n");
    starts_once_pushed(&setup);
}

#[test]
fn a_stacked_task_never_pushes_a_merged_parents_unpushed_commits() {
    let setup = stacked_on_unpushed("cloud-stacked-merged");

    resume_after_close(&setup, true);

    blocked_on_parent(&setup);
    starts_once_pushed(&setup);
}

#[test]
fn a_stacked_task_never_pushes_unpushed_commits_of_a_merged_parent_whose_branch_is_gone() {
    let setup = stacked_on_unpushed("cloud-stacked-gone");
    let clone = setup.dir.join("home/repos/owner/repo");
    let parent = setup.dir.join("home/worktrees/owner/repo/2");
    let parent = parent.to_str().unwrap();
    setup.git(&clone, &["worktree", "remove", "--force", parent]);
    setup.git(&clone, &["branch", "-q", "-D", "priory/2"]);

    resume_after_close(&setup, true);

    blocked_on_parent(&setup);
    starts_once_pushed(&setup);
}

#[test]
fn a_persons_own_class_is_kept_when_other_feedback_of_a_cloud_run_has_none() {
    let mut setup = cloud("cloud-own-class", &cloud_then_fix());
    setup.request_with_issue();
    setup.start();
    setup.cloud_started();
    let mut own = issue_commented(802);
    own.data["url"] = json!("mine");
    own.data["own"] = json!(true);
    own.data["agent"] = json!(false);
    setup.publish(&issue_commented(801));
    setup.publish(&own);
    setup.until("inbox", |rows| {
        rows.iter().filter(|row| row[4] == "kept").count() == 2
    });
    setup.crash();
    setup.cloud_push(0);
    setup.cloud_pushes("Fix the widget\n");

    setup.start();

    setup.within(POLLED, "asks", |rows| rows.len() == 1);
    let triage = &task_json(&setup, "1")["triage"];
    assert_eq!(triage.as_array().unwrap().len(), 1, "{triage}");
    assert_eq!(triage[0]["item"], "mine");
    assert_eq!(triage[0]["class"], "persons-call");
}

#[test]
fn a_resume_after_an_uncertain_cloud_start_reads_the_feedback_again() {
    let mut setup = cloud("cloud-uncertain-feedback", &cloud_then_fix());
    setup.request_with_issue();
    setup.start();
    setup.cloud_started();
    setup.publish(&issue_commented(801));
    setup.until("inbox", |rows| {
        rows.iter().filter(|row| row[4] == "kept").count() == 1
    });
    setup.crash();
    setup.cloud_push(0);
    setup.hold("cloud-hang");
    setup.start();
    let deadline = Instant::now() + Duration::from_secs(POLLED);
    while setup.cloud_prompts().len() < 2 {
        assert!(Instant::now() < deadline, "the fix step never started");
        std::thread::sleep(Duration::from_millis(50));
    }
    setup.crash();
    setup.start();
    setup.blocked();
    setup.release("cloud-hang");
    setup.cloud_pushes("Fix the widget\n");

    person(&setup, "resume", &["1"]);

    setup.within(POLLED, "asks", |rows| rows.len() == 1);
    let prompts = setup.cloud_prompts();
    assert_eq!(prompts.len(), 3, "{prompts:?}");
    assert_eq!(prompts[2].matches("Also the empty case.").count(), 1);
}

#[test]
fn bench_replay_of_a_cloud_step_starts_no_session() {
    let (setup, case, _) = replayable("replay-cloud", 1);
    let cloud = REPLAYED.replace("passed = \"approve\"", "pushed = \"approve\"");
    fs::write(setup.dir.join("factory/workflows/implement.toml"), cloud).unwrap();
    fs::write(
        setup.dir.join("factory/agents/implementer/agent.md"),
        CLOUD_AGENT,
    )
    .unwrap();

    let output = setup.replay(&case, &["--budget", "1"]);

    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains(
            "ending: agent error: a replay starts no cloud session, and step implement needs one"
        ),
        "{output:?}"
    );
    assert!(setup.cloud_prompts().is_empty(), "{stdout}");
    assert!(!setup.on_origin("priory/1"));
}

#[test]
fn a_cancel_during_a_cloud_start_names_the_session_it_may_leave() {
    let mut setup = cloud("cloud-cancel-hang", CLOUD);
    setup.hold("cloud-hang");
    setup.publish(&requested(42));
    setup.start();
    setup.written("fake/cloud-seen.log");

    let said = person(&setup, "cancel", &["1"]);

    assert!(
        said.contains("its cloud session may still start: look for it at https://claude.ai/code"),
        "{said}"
    );
    setup.logged("may have started a cloud session");
    let [state, reason] = held_as(&setup, "1");
    assert_eq!(state, "dropped");
    assert!(
        reason.contains("may have started a cloud session"),
        "{reason}"
    );
    assert!(!reason.contains("may still start"), "{reason}");
}

#[test]
fn a_cancel_during_the_push_of_a_cloud_start_starts_no_session() {
    let mut setup = cloud("cloud-cancel-push", CLOUD);
    let pushing = setup.dir.join("pushing");
    let go = setup.dir.join("go");
    setup.origin_hook(
        "pre-receive",
        &format!(
            "echo x > '{}'\nuntil [ -e '{}' ]; do sleep 0.1; done\n",
            pushing.display(),
            go.display()
        ),
    );
    setup.publish(&requested(42));
    setup.start();
    setup.written("pushing");

    person(&setup, "cancel", &["1"]);
    fs::write(&go, "").unwrap();

    setup.logged("ended before its session started");
    assert_eq!(setup.cloud_prompts(), [""; 0]);
    let [state, reason] = held_as(&setup, "1");
    assert_eq!(state, "dropped");
    // The look at origin that follows can time out under load, which changes the reason's tail.
    assert!(
        reason.starts_with("cancelled from the desk; no cloud session started"),
        "{reason}"
    );
}

#[test]
fn a_cancel_during_the_private_terms_screen_of_a_cloud_start_pushes_nothing() {
    let mut setup = cloud("cloud-cancel-screen", CLOUD);
    setup.settings(&format!(
        "[private]\nrepos = [\"owner/repo\"]\nterms = [{{ label = \"host\", text = [\"vault9\"] }}]\n{CLOUD_ON}"
    ));
    setup.hold("git-hang-log");
    setup.publish(&requested(42));
    setup.start();
    setup.written("fake/git-log-held");

    person(&setup, "cancel", &["1"]);
    setup.release("git-hang-log");

    setup.logged("ended before its session started");
    let bare = setup.dir.join("origin/owner/repo.git");
    let pushed = git(&bare)
        .args(["branch", "--list", "priory/1"])
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&pushed.stdout), "");
    assert_eq!(setup.cloud_prompts(), [""; 0]);
    assert_eq!(
        held_as(&setup, "1")[1],
        "cancelled from the desk; no cloud session started"
    );
}

#[test]
fn a_repository_without_cloud_keeps_a_persons_prune_setting() {
    let mut setup = cloud("cloud-prune", CLOUD);
    setup.settings("");
    setup.calls(&[result("passed")]);
    setup.hold("git-hang-config");
    setup.local_task(43);

    setup.start();

    setup.until("tasks", |rows| with(rows, 4, "done") == 1);
    setup.release("git-hang-config");
    assert_eq!(setup.prune(), "");
}

#[test]
fn a_cloud_repository_keeps_its_merged_branches() {
    let mut setup = cloud("cloud-no-prune", CLOUD);
    setup.publish(&requested(42));

    setup.start();

    setup.cloud_started();
    assert_eq!(setup.prune(), "false\n");
}

#[test]
fn a_cloud_step_after_a_duplicate_gets_no_pair_instruction_and_its_ask_shows_it() {
    let mut setup = cloud("cloud-pair-prompt", &cloud_then_fix());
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
    setup.cloud_pushes("Fix the widget\n");

    setup.start();

    setup.within(120, "asks", |rows| rows.len() == 1);
    let prompt = &setup.cloud_prompts()[2];
    assert!(prompt.contains("Fix the review."), "{prompt}");
    for tool in ["hand_over", "message tool", "ask tool"] {
        assert!(!prompt.contains(tool), "{prompt}");
    }
    let task = task_json(&setup, "1");
    let text = task["asks"][0]["text"].as_str().unwrap_or_default();
    assert!(text.contains("Agree with task 2 which of you"), "{task}");
}

#[test]
fn a_pair_text_an_ask_showed_is_not_on_the_next_cloud_ask() {
    let again = CLOUD
        .replace("\"open\", \"stop\"]", "\"open\", \"again\", \"stop\"]")
        .replace(
            "next = { open = \"open-pr\",",
            "next = { again = \"implement\", open = \"open-pr\",",
        );
    let mut setup = cloud("cloud-pair-once", &again);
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
    setup.cloud_pushes("Fix the widget\n");
    setup.start();
    setup.within(120, "asks", |rows| rows.len() == 1);
    let asked = |setup: &Setup| {
        let task = task_json(setup, "1");
        let asks = task["asks"].as_array().unwrap();
        let open = asks.iter().find(|ask| ask["answer"].is_null());
        open.unwrap().clone()
    };
    let first = asked(&setup);
    let text = first["text"].as_str().unwrap_or_default();
    assert!(text.contains("Agree with task 2 which of you"), "{first}");

    let (id, revision) = (first["id"].to_string(), first["revision"].to_string());
    person(&setup, "answer", &[&id, "again", "--revision", &revision]);

    setup.within(120, "asks", |rows| rows.len() == 1 && rows[0][0] != id);
    let second = asked(&setup);
    let text = second["text"].as_str().unwrap_or_default();
    assert!(!text.contains("Agree with task 2"), "{second}");
}

#[test]
fn a_push_waits_while_the_task_branch_has_a_commit_the_session_lacks() {
    let mut setup = cloud("cloud-moved", CLOUD);
    setup.publish(&requested(42));
    setup.start();
    setup.cloud_started();
    setup.crash();
    let mine = setup.commit(1, "mine.txt");
    setup.cloud_push(0);

    setup.start();

    setup.logged(&format!("priory/1 moved to {mine}"));
    let worktree = setup.dir.join("home/worktrees/owner/repo/1");
    let head = git(&worktree).args(["rev-parse", "HEAD"]).output().unwrap();
    assert_eq!(String::from_utf8(head.stdout).unwrap().trim(), mine);
    assert!(!worktree.join("cloud.txt").exists());
    assert_eq!(setup.rows("runs")[0][7], "-");
}

#[test]
fn a_missed_deadline_names_the_upload_its_session_started_from() {
    let mut setup = cloud(
        "cloud-upload",
        &CLOUD.replace(
            "effect = \"reversible\"",
            "effect = \"reversible\"\ntimeout = \"2s\"",
        ),
    );
    fs::write(
        setup.dir.join("fake/cloud-note"),
        "Uploaded this repository\n",
    )
    .unwrap();
    setup.publish(&requested(42));

    setup.start();

    setup.logged("started from an uploaded copy of the task's branch: Uploaded this repository");
    setup.until("runs", |rows| rows.first().is_some_and(|row| row[7] != "-"));
    let task = task_json(&setup, "1");
    let summary = task["results"][0]["summary"].as_str().unwrap();
    assert!(
        summary.contains("It started from an upload, so the Claude GitHub App may not be on the repository: Uploaded this repository."),
        "{summary}"
    );
}

#[test]
fn a_cloud_run_that_serves_a_jailed_task_is_refused_at_its_start() {
    let mut setup = cloud("cloud-jailed-start", CLOUD);
    setup.settings(&format!(
        "[sandboxes.jail]\nkind = \"bwrap\"\nenv = [\"FAKE_DIR\"]\n{CLOUD_ON}"
    ));
    let jailed = WORKFLOW.replace("\"implementer\"", "\"reviewer\"");
    fs::write(
        setup.dir.join("factory/workflows/jailed.toml"),
        format!("sandbox = \"jail\"\n{jailed}"),
    )
    .unwrap();
    setup.calls(&[result("passed")]);
    let mut first = requested(43);
    first.data["workflow"] = json!("jailed");
    setup.publish(&first);
    setup.publish(&requested(42));
    let factory = setup.dir.join("factory");
    let routed = setup.priory(&["daemon", factory.to_str().unwrap(), "--once"]);
    assert!(routed.status.success(), "{routed:?}");
    // `priory check` refuses every factory in which a cloud agent could serve a jailed task.
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.execute_batch(
        "PRAGMA foreign_keys = OFF;
         INSERT INTO consults (task, run, generation, step, agent, investigator, question, asked,
           deadline, cap, investigation, outcome)
         VALUES (1, 1, 1, 's', 'a', 'i', 'q', '', '', 0, 2, 'withdrawn');",
    )
    .unwrap();
    drop(db);

    setup.start();

    let tasks = setup.until("tasks", |rows| {
        rows.iter().any(|row| row[0] == "2" && row[4] == "blocked")
    });
    let served = tasks.iter().find(|row| row[0] == "2").unwrap();
    assert!(
        served[7].contains("workflow jailed needs sandbox jail, and a cloud run cannot be jailed"),
        "{served:?}"
    );
    assert_eq!(setup.cloud_prompts().len(), 0);
}

#[test]
fn a_cloud_push_reaches_its_ask_without_the_pre_review_and_the_ask_says_so() {
    let mut setup = cloud("cloud-pre-review", CLOUD);
    pre_review(&setup, LESSON_TESTS, &["fail\nIt adds no test."]);
    let judged = judge_prompts(&setup).len();
    setup.settings(&format!("pre_review = \"asked\"\n{CLOUD_ON}"));
    setup.cloud_pushes("Add the widget\n");
    setup.publish(&requested(42));

    setup.start();

    setup.within(POLLED, "asks", |rows| rows.len() == 1);
    let task = task_json(&setup, "1");
    assert_eq!(task["results"][0]["outcome"], "pushed", "{task}");
    assert!(
        task["asks"][0]["text"]
            .as_str()
            .unwrap()
            .contains("no pre-review or gate read this push: asked"),
        "{task}"
    );
    assert_eq!(judge_prompts(&setup).len(), judged);
    assert_eq!(setup.cloud_prompts().len(), 1);
}

fn with_timeout(timeout: &str) -> String {
    let effect = "effect = \"reversible\"";
    CLOUD.replace(effect, &format!("{effect}\ntimeout = \"{timeout}\""))
}

#[test]
fn a_network_error_past_the_deadline_never_loses_a_push() {
    let mut setup = cloud("cloud-late-error", &with_timeout("20s"));
    setup.cloud_pushes("Add the widget\n");
    setup.hold("git-no-commit");
    setup.publish(&requested(42));
    setup.start();
    setup.cloud_started();
    std::thread::sleep(Duration::from_secs(24));
    let runs = setup.rows("runs");
    assert_eq!(runs[0][7], "-", "{runs:?}");

    setup.release("git-no-commit");

    setup.within(POLLED, "asks", |rows| rows.len() == 1);
    assert_eq!(task_json(&setup, "1")["results"][0]["outcome"], "pushed");
}

#[test]
fn a_network_error_that_outlasts_the_grace_ends_the_run_with_its_reason() {
    let mut setup = cloud("cloud-grace", &with_timeout("2s"));
    setup.cloud_pushes("Add the widget\n");
    setup.hold("git-no-commit");
    setup.publish(&requested(42));

    setup.start();

    setup.within(POLLED, "runs", |rows| {
        rows.first().is_some_and(|row| row[7] != "-")
    });
    let task = task_json(&setup, "1");
    assert_eq!(task["results"][0]["outcome"], "failed", "{task}");
    let summary = task["results"][0]["summary"].as_str().unwrap();
    assert!(summary.contains("the connection dropped"), "{summary}");
}

#[test]
fn a_push_that_moves_between_two_polls_is_taken_where_it_settles() {
    let mut setup = cloud("cloud-settles", CLOUD);
    setup.publish(&requested(42));
    setup.start();
    setup.cloud_started();
    setup.crash();
    setup.cloud_push(0);
    setup.start();
    std::thread::sleep(Duration::from_secs(4));
    let runs = setup.rows("runs");
    assert_eq!(runs[0][7], "-", "{runs:?}");
    let work = setup.dir.join("session-push");
    let branch = pushed_branch(&setup.cloud_prompts()[0]);
    let run = format!("Priory-Run: {}", run_token(&setup.cloud_prompts()[0]));
    for args in [
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit",
            "-q",
            "--amend",
            "-m",
            "Add the whole widget",
            "--trailer",
            &run,
            "--trailer",
            "Priory-Result: pushed",
        ][..],
        &[
            "push",
            "-qf",
            "origin",
            &format!("HEAD:refs/heads/{branch}"),
        ],
    ] {
        assert!(git(&work).args(args).status().unwrap().success());
    }

    setup.within(POLLED, "asks", |rows| rows.len() == 1);

    let task = task_json(&setup, "1");
    assert_eq!(
        task["results"][0]["summary"], "Add the whole widget",
        "{task}"
    );
}

#[test]
fn a_cloud_start_that_keeps_failing_waits_before_the_next() {
    let retry = CLOUD.replace(
        "failed = \"stop\" }\n\n[[steps]]\nid = \"approve-pr\"",
        "failed = \"implement\" }\n\n[[steps]]\nid = \"approve-pr\"",
    );
    let mut setup = cloud("cloud-backoff", &retry);
    setup.hold("cloud-fail");
    setup.publish(&requested(42));

    setup.start();

    let tasks = setup.until("tasks", |rows| {
        rows.first()
            .is_some_and(|row| row[7].contains("waits to start a cloud session again"))
    });
    std::thread::sleep(Duration::from_secs(5));
    assert_eq!(setup.cloud_prompts().len(), 1, "{tasks:?}");
}

#[test]
fn a_task_at_its_session_limit_blocks_before_another_session() {
    let mut setup = cloud("cloud-sessions", &cloud_then_fix());
    setup.settings(&format!("[cloud]\nsessions = 1\n{CLOUD_ON}"));
    setup.cloud_pushes("Add the widget\n");
    setup.publish(&requested(42));

    setup.start();

    let reason = setup.blocked();
    assert!(
        reason.contains("1 of at most 1 cloud sessions") && reason.contains("[cloud] sessions"),
        "{reason}"
    );
    assert_eq!(setup.cloud_prompts().len(), 1);
}

#[test]
fn a_cancelled_tasks_reason_links_the_cloud_session_it_leaves() {
    let mut setup = cloud("cloud-cancel-live", CLOUD);
    setup.publish(&requested(42));
    setup.start();
    setup.cloud_started();

    person(&setup, "cancel", &["1"]);

    let [state, reason] = held_as(&setup, "1");
    assert_eq!(state, "dropped");
    assert!(
        reason.contains("its cloud session still runs: https://claude.ai/code/session_01Fake1"),
        "{reason}"
    );
}

#[test]
fn a_repository_that_did_not_opt_in_starts_no_cloud_session_and_pushes_nothing() {
    let mut setup = cloud("cloud-opt-in", CLOUD);
    setup.settings("");
    setup.publish(&requested(42));

    setup.start();

    let reason = setup.blocked();
    assert!(
        reason.contains("[repos.\"owner/repo\"] cloud = true"),
        "{reason}"
    );
    assert!(setup.cloud_prompts().is_empty());
    assert!(!setup.on_origin("priory/1"));
}

#[test]
fn a_hold_never_stops_a_live_cloud_run() {
    let mut setup = cloud("cloud-hold", CLOUD);
    setup.publish(&requested(42));
    setup.start();
    setup.cloud_started();

    let now = setup.priory(&["hold", "1", "--reason", "wait", "--now"]);
    let after = setup.priory(&["hold", "1", "--reason", "wait"]);

    assert!(!now.status.success(), "{now:?}");
    let said = String::from_utf8_lossy(&now.stderr);
    assert!(
        said.contains("task 1 runs in a cloud session, which Priory cannot stop"),
        "{said}"
    );
    assert!(after.status.success(), "{after:?}");
    std::thread::sleep(Duration::from_secs(3));
    let runs = setup.rows("runs");
    assert_eq!(runs[0][7], "-", "{runs:?}");
}
