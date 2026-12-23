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
    let done = format!("Add the widget\n\nPriory-Run: {token}\nPriory-Result: pushed");
    commit_on_origin(
        &setup,
        "claude/other-run",
        "Add the widget\n\nPriory-Run: 0f0f0f0f\nPriory-Result: pushed",
        false,
    );
    commit_on_origin(&setup, "claude/orphan", &done, true);
    let start = setup.pushed("priory/1");

    setup.start();

    setup.within(60, "runs", |rows| {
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

    setup.within(60, "runs", |rows| {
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
