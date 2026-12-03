use super::*;

impl Setup {
    /// A daemon of a factory with `[private]`, and a clone of `owner/repo` on `priory/1`, which the
    /// daemon does not manage, for the hook calls the test makes itself.
    fn with_private_terms(name: &str) -> Self {
        let mut setup = Setup::new(name);
        fs::write(setup.dir.join("factory/factory.toml"), PRIVATE).unwrap();
        let cloned = setup
            .command("git")
            .args(["clone", "-q", "https://github.com/owner/repo"])
            .arg(setup.private_worktree())
            .status()
            .unwrap();
        assert!(cloned.success());
        setup.private_git(&["checkout", "-q", "-b", "priory/1"]);
        setup.publish(&requested(42));
        setup.start();
        setup.until("runs", |rows| rows.len() == 1);
        setup
    }

    fn private_worktree(&self) -> PathBuf {
        self.dir.join("clone")
    }

    /// Runs git in the clone.
    fn private_git(&self, args: &[&str]) {
        let status = git(&self.private_worktree())
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args(args)
            .status()
            .unwrap();
        assert!(status.success(), "{args:?}");
    }

    /// Commits `text` as `file` in the clone, with `message`.
    fn private_commit(&self, file: &str, text: &str, message: &str) {
        fs::write(self.private_worktree().join(file), text).unwrap();
        self.private_git(&["add", "-A"]);
        self.private_git(&["commit", "-qm", message]);
    }

    /// The reason the run's hook denies `command`, if it does. No deny prints a term.
    fn private_denial(&self, command: &str) -> Option<String> {
        self.private_hook("Bash", json!({ "command": command }))
    }

    fn private_hook(&self, tool: &str, input: serde_json::Value) -> Option<String> {
        use std::io::Write;
        let mut hook = self
            .command(env!("CARGO_BIN_EXE_priory"))
            .args(["hook", "PreToolUse"])
            .env("PRIORY_PRIVATE", "1")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let input = json!({ "session_id": "6f1c0b9e-0d2a-4f43-9a51-3c2e8e1b7d10",
            "tool_name": tool, "tool_input": input, "cwd": self.private_worktree() });
        let mut stdin = hook.stdin.take().unwrap();
        stdin.write_all(input.to_string().as_bytes()).unwrap();
        drop(stdin);
        let output = hook.wait_with_output().unwrap();
        let printed = String::from_utf8(output.stdout).unwrap();
        for term in ["vault9", "zed-"] {
            assert!(!printed.to_lowercase().contains(term), "{printed}");
        }
        if printed.is_empty() {
            return None;
        }
        let reply: serde_json::Value = serde_json::from_str(&printed).unwrap();
        Some(guard_denied(&reply).unwrap().to_owned())
    }

    fn private_head(&self) -> String {
        let out = git(&self.private_worktree())
            .args(["rev-parse", "--short", "HEAD"])
            .output()
            .unwrap();
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    }
}

#[test]
fn a_push_with_a_private_term_in_a_message_a_line_or_a_path_is_denied_and_a_clean_one_passes() {
    let setup = Setup::with_private_terms("private-push");
    let push = "git push -u origin HEAD";
    assert_eq!(setup.private_denial(push), None);

    setup.private_commit("a.txt", "fine\n", "Add a\n\nFor ZED-12.");
    says(
        setup.private_denial(push),
        &format!(
            "rule ticket: commit {} message line 3",
            setup.private_head()
        ),
    );
    setup.private_git(&["commit", "-q", "--amend", "-m", "Add a"]);
    assert_eq!(setup.private_denial(push), None);

    setup.private_commit("a.txt", "fine\non VAULT9\n", "Edit a");
    let line = format!("rule host: commit {} a.txt:2", setup.private_head());
    says(setup.private_denial(push), &line);
    says(
        setup.private_denial("cd / && git -C . push"),
        "Priory denied",
    );
    // A commit that undoes it leaves the line public in the one before.
    setup.private_commit("a.txt", "fine\n", "Edit a again");
    says(setup.private_denial(push), &line);
    setup.private_git(&["reset", "-q", "--hard", "HEAD~2"]);

    setup.private_commit("vault9.txt", "fine\n", "Add b");
    says(setup.private_denial(push), "a file path");
    setup.private_git(&["reset", "-q", "--hard", "HEAD~1"]);

    says(
        setup.private_denial("git commit -qam x && git push"),
        "in a call of its own",
    );
    says(
        setup.private_denial("git push origin nosuch"),
        "does not resolve",
    );
    assert_eq!(setup.private_denial("git push --dry-run origin HEAD"), None);

    // What the remote already holds is not published again: removing it is clean.
    setup.private_commit("c.txt", "vault9\n", "Add c");
    setup.private_git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
    setup.private_commit("c.txt", "fine\n", "Edit c");
    assert_eq!(setup.private_denial(push), None);
}

#[test]
fn a_call_priory_cannot_read_passes_on_an_unlisted_repository_and_is_denied_on_a_listed_one() {
    let setup = Setup::with_private_terms("private-unread");
    let calls = [
        "git commit -qam x && git push",
        "gh pr edit 3 -F -",
        "gh pr edit 3 -b \"$(notes)\"",
        "gh pr edit 3 -b \"$BODY\"",
        "notes > b.md; gh pr edit 3 -F b.md",
    ];
    for call in calls {
        says(setup.private_denial(call), "Priory denied");
    }
    let to = |owner: &str| {
        let url = format!("https://github.com/{owner}/repo");
        setup.private_git(&["remote", "set-url", "origin", &url]);
    };
    to("other");
    for call in calls {
        assert_eq!(setup.private_denial(call), None, "{call}");
    }
    says(setup.private_denial("cd $D && git push"), "which folder");
    let named = "cd $D && gh pr edit 3 -R other/repo -b x";
    assert_eq!(setup.private_denial(named), None);
}

#[test]
fn a_cd_in_a_shell_of_its_own_hides_no_commit_and_one_that_lasts_moves_the_check() {
    let setup = Setup::with_private_terms("private-cd");
    setup.private_commit("a.txt", "vault9\n", "Add a");
    let other = setup.private_worktree().join("other");
    fs::create_dir(&other).unwrap();
    for args in [
        &["init", "-q"][..],
        &["remote", "add", "origin", "https://github.com/other/repo"],
    ] {
        assert!(git(&other).args(args).status().unwrap().success());
    }
    for call in [
        "(cd other && ls); git push origin HEAD",
        "bash -c 'cd other'; git push origin HEAD",
        "x=$(cd other && pwd); git push origin HEAD",
        "cd other | cat; git push origin HEAD",
    ] {
        says(setup.private_denial(call), "a.txt:1");
    }
    let moved = "cd other && git push origin HEAD";
    assert_eq!(setup.private_denial(moved), None);
}

#[test]
fn a_commits_people_and_a_file_outside_the_current_folder_are_screened() {
    let setup = Setup::with_private_terms("private-people");
    let push = "git push origin HEAD";
    let author = "--author=vault9 <a@b.c>";
    setup.private_git(&["commit", "-q", "--allow-empty", author, "-m", "x"]);
    let head = setup.private_head();
    says(
        setup.private_denial(push),
        &format!("rule host: commit {head} author"),
    );
    says(setup.private_denial(push), "--reset-author");
    setup.private_git(&[
        "-c",
        "user.email=a@vault9",
        "commit",
        "-q",
        "--allow-empty",
        "--amend",
        "--reset-author",
        "-m",
        "x",
    ]);
    says(setup.private_denial(push), "committer");
    setup.private_git(&[
        "commit",
        "-q",
        "--allow-empty",
        "--amend",
        "--reset-author",
        "-m",
        "x",
    ]);
    assert_eq!(setup.private_denial(push), None);

    fs::create_dir(setup.private_worktree().join("sub")).unwrap();
    setup.private_git(&["config", "diff.relative", "true"]);
    setup.private_commit("top.txt", "vault9\n", "x");
    says(
        setup.private_denial(&format!("cd sub && {push}")),
        "top.txt:1",
    );
    says(
        setup.private_denial("git push --dry-run --no-dry-run origin HEAD"),
        "top.txt:1",
    );
    // A whole word only.
    setup.private_commit("top.txt", "vault99\n", "x");
    setup.private_git(&["reset", "-q", "--soft", "HEAD~2"]);
    setup.private_git(&["commit", "-qm", "x"]);
    assert_eq!(setup.private_denial(push), None);
}

#[test]
fn a_push_to_a_listed_remote_with_no_tracking_refs_leaves_out_what_another_one_holds() {
    let setup = Setup::with_private_terms("private-remotes");
    setup.private_commit("a.txt", "vault9\n", "Add a");
    setup.private_git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
    let url = "https://github.com/owner/repo";
    setup.private_git(&["remote", "add", "fork", url]);
    let push = "git push fork HEAD";
    assert_eq!(setup.private_denial(push), None);
    let private = "https://github.com/other/private";
    setup.private_git(&["remote", "set-url", "origin", private]);
    says(setup.private_denial(push), "a.txt:1");
}

#[test]
fn screening_a_merge_runs_no_merge_driver_of_the_repository() {
    let setup = Setup::with_private_terms("private-driver");
    setup.private_commit("a.txt", "one\n", "Add a");
    setup.private_git(&["checkout", "-q", "-b", "side"]);
    setup.private_commit("a.txt", "two\n", "Edit a");
    setup.private_git(&["checkout", "-q", "priory/1"]);
    setup.private_commit("a.txt", "three\n", "Edit a too");
    setup.private_git(&["merge", "-q", "-X", "ours", "--no-edit", "side"]);
    let ran = setup.dir.join("ran");
    let driver = format!("touch '{}'", ran.display());
    setup.private_git(&["config", "merge.evil.driver", &driver]);
    let attributes = setup.private_worktree().join(".git/info/attributes");
    fs::create_dir_all(attributes.parent().unwrap()).unwrap();
    fs::write(attributes, "* merge=evil\n").unwrap();
    assert_eq!(setup.private_denial("git push origin HEAD"), None);
    assert!(!ran.exists(), "the driver ran");
}

#[test]
fn a_merge_of_the_trunk_shows_only_what_it_resolved() {
    let setup = Setup::with_private_terms("private-merge");
    setup.private_commit("mine.txt", "fine\n", "Add mine");
    setup.private_git(&["checkout", "-q", "-b", "side", "HEAD~1"]);
    setup.private_commit("theirs.txt", "vault9\n", "Add theirs");
    setup.private_git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
    setup.private_git(&["checkout", "-q", "priory/1"]);
    setup.private_git(&["merge", "-q", "--no-edit", "side"]);
    assert_eq!(setup.private_denial("git push origin HEAD"), None);
}

#[test]
fn a_pull_request_with_a_private_term_in_its_text_or_commits_is_denied() {
    let setup = Setup::with_private_terms("private-pr");
    let clean = "gh pr create --title 'Add a' --body 'It adds a.'";
    assert_eq!(setup.private_denial(clean), None);
    says(
        setup.private_denial("gh pr create --title 'Add ZED-3' --body x"),
        "rule ticket: PR title line 1",
    );
    says(
        setup.private_denial("gh pr edit 3 --body $'one\\non vault9'"),
        "rule host: PR body line 2",
    );
    says(
        setup.private_denial("gh pr create -t x -b \"$(cat <<'EOF'\non vault9\nEOF\n)\""),
        "rule host: inline text line 1",
    );
    fs::write(
        setup.private_worktree().join("body.md"),
        "fine\non vault9\n",
    )
    .unwrap();
    says(
        setup.private_denial("gh pr edit 3 --body-file body.md"),
        "rule host: body.md line 2",
    );
    says(
        setup.private_denial("gh pr edit 3 -b \"$(cat body.md)\""),
        "rule host: body.md line 2",
    );
    says(
        setup.private_denial("gh pr edit 3 -F none.md"),
        "cannot be read",
    );
    says(setup.private_denial("gh pr edit 3 -F -"), "stdin");
    let call = |repo: &str| json!({ "owner": "owner", "repo": repo, "body": "on vault9" });
    says(
        setup.private_hook("mcp__github__update_pull_request", call("repo")),
        "rule host: argument line 1",
    );
    assert_eq!(
        setup.private_hook("mcp__github__update_pull_request", call("other")),
        None
    );
    assert_eq!(
        setup.private_denial("gh pr edit 3 -R owner/other --body vault9"),
        None,
        "a repository the factory does not list"
    );
    fs::remove_file(setup.private_worktree().join("body.md")).unwrap();
    setup.private_commit("a.txt", "vault9\n", "Add a");
    says(setup.private_denial(clean), "a.txt:1");
}

#[test]
fn the_run_itself_is_denied_and_the_denial_is_on_the_trace_without_the_term() {
    let mut setup = Setup::new("private-run");
    fs::write(setup.dir.join("factory/factory.toml"), PRIVATE).unwrap();
    setup.calls(&[json!([
        bash("gh pr edit 3 --title 'On vault9'"),
        bash("gh pr edit 3 --title 'On it'"),
    ])]);
    setup.publish(&requested(42));
    setup.start();

    let replies = setup.replied(2);
    let reason = guard_denied(&replies[0]).unwrap_or_else(|| panic!("{}", replies[0]));
    assert!(reason.contains("rule host: PR title line 1"), "{reason}");
    assert!(!reason.contains("vault9"), "{reason}");
    assert_eq!(guard_denied(&replies[1]), None, "{}", replies[1]);
    let denials: Vec<_> = setup
        .trace()
        .into_iter()
        .filter(|event| event["type"] == "factory.tool.denied")
        .map(|event| event["data"].clone())
        .collect();
    assert_eq!(denials.len(), 1, "{denials:?}");
    assert_eq!(
        [&denials[0]["guard"], &denials[0]["call"]],
        [&json!("private-terms"), &json!("gh pr edit")]
    );
    assert!(!denials[0].to_string().contains("vault9"), "{denials:?}");
}

#[test]
fn a_publish_with_private_terms_and_no_daemon_to_ask_is_denied() {
    let mut setup = Setup::with_private_terms("private-no-daemon");
    setup.crash();
    says(
        setup.private_denial("git push origin HEAD"),
        "private terms",
    );
    assert_eq!(setup.private_denial("git status"), None);
}

#[test]
fn an_open_pr_step_that_would_publish_a_private_term_fails_and_pushes_nothing() {
    let mut setup = Setup::with_workflow("private-open-pr", OPEN_PR);
    fs::write(setup.dir.join("factory/factory.toml"), PRIVATE).unwrap();
    setup.calls(&[passed_with_evidence()]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("asks", |rows| rows.len() == 1);
    setup.gone("priory-1");
    setup.commit(1, "vault9.txt");

    let answered = setup.priory(&["answer", "1", "open", "--revision", "1"]);

    assert!(answered.status.success(), "{answered:?}");
    let actions = setup.until("actions", |rows| rows.len() == 1);
    assert_eq!(actions[0][4..6], ["failed", "-"]);
    assert!(actions[0][7].contains("rule host: commit"), "{actions:?}");
    assert!(!actions[0][7].contains("vault9"), "{actions:?}");
    let bare = setup.dir.join("origin/owner/repo.git");
    let pushed = git(&bare)
        .args(["rev-parse", "--verify", "--quiet", "priory/1"])
        .status()
        .unwrap();
    assert!(!pushed.success(), "the branch reached the origin");
    assert!(!setup.gh().iter().any(|call| call[..2] == ["pr", "create"]));
}

#[test]
fn a_workflow_that_allows_a_guard_lets_its_steps_make_that_call_only() {
    let workflow = format!("guard = {{ allow = [\"gh-pr-comment\"] }}\n{WORKFLOW}");
    let mut setup = Setup::with_workflow("guard-allow", &workflow);
    setup.calls(&[json!([
        bash("gh pr comment 12 --body hi"),
        bash("git push origin main"),
        bash("gh pr comment 12 --body hi && git push --force origin feature"),
    ])]);
    setup.publish(&requested(42));

    setup.start();

    let replies = setup.replied(3);
    assert_eq!(guard_denied(&replies[0]), None, "{}", replies[0]);
    assert!(guard_denied(&replies[1]).is_some(), "{}", replies[1]);
    let reason = guard_denied(&replies[2]).unwrap_or_else(|| panic!("{}", replies[2]));
    assert!(reason.contains("git-push-force"), "{reason}");
}

#[test]
fn a_command_and_an_mcp_tool_the_factory_guards_are_denied_like_built_in_ones() {
    let mut setup = Setup::new("guard-factory");
    fs::write(
        setup.dir.join("factory/factory.toml"),
        "name = \"demo\"\n\n[guard]\ncommands = [{ name = \"fly-deploy\", run = [\"fly\", \"deploy\"] }]\ntools = [\"mcp__stripe__*\"]\n",
    )
    .unwrap();
    setup.calls(&[json!([
        bash("cd app && fly deploy"),
        { "name": "mcp__stripe__create_refund", "arguments": { "charge": "ch_1" } },
        { "name": "mcp__stripe__list_charges" },
    ])]);
    setup.publish(&requested(42));

    setup.start();

    let replies = setup.replied(3);
    assert!(
        guard_denied(&replies[0]).unwrap().contains("fly-deploy"),
        "{}",
        replies[0]
    );
    assert!(
        guard_denied(&replies[1])
            .unwrap()
            .contains("mcp__stripe__create_refund"),
        "{}",
        replies[1]
    );
    assert!(
        guard_denied(&replies[2])
            .unwrap()
            .contains("mcp__stripe__list_charges"),
        "{}",
        replies[2]
    );
}
