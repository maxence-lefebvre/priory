use super::*;

impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn a_clean_detached_worktree_whose_commit_is_pushed_goes_back_on_its_branch() {
    let home = Home::new("pushed");
    let tree = home.tree();
    sh(&tree, &["checkout", "--quiet", "--detach"]);
    let head = commit(&tree, "a.txt", "a\n");
    sh(
        &tree,
        &["push", "--quiet", "origin", "HEAD:refs/heads/feature"],
    );

    let added = home.again().unwrap();

    let Added::Kept(Some(recovery)) = added else {
        panic!("{added:?}")
    };
    assert_eq!(
        recovery,
        Recovery {
            head,
            from_branch: None,
            branch: "priory/1".to_owned(),
            kept_branch: None,
            kept_commits: 0,
        }
    );
    assert_eq!(sh(&tree, &["branch", "--show-current"]), "priory/1");
    assert_eq!(home.again(), Ok(Added::Kept(None)));
}

#[test]
fn a_clean_detached_worktree_whose_commit_was_pushed_rebased_goes_back_on_its_branch() {
    let home = Home::new("rebased");
    let tree = home.tree();
    sh(&tree, &["switch", "--quiet", "-c", "other"]);
    commit(&tree, "b.txt", "b\n");
    sh(&tree, &["push", "--quiet", "origin", "other"]);
    sh(&tree, &["checkout", "--quiet", "--detach", "priory/1"]);
    sh(&tree, &["branch", "--quiet", "-D", "other"]);
    fs::write(tree.join("a.txt"), "a\n").unwrap();
    sh(&tree, &["add", "a.txt"]);
    run(git(&tree)
        .env("GIT_AUTHOR_DATE", "2020-01-01T00:00:00Z")
        .env("GIT_COMMITTER_DATE", "2020-01-01T00:00:00Z")
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.com",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(["commit", "--quiet", "-m", "a"]))
    .unwrap();
    let head = sh(&tree, &["rev-parse", "HEAD"]);
    // The pushed copy sits on another base, so only its patch matches the detached commit.
    sh(&tree, &["checkout", "--quiet", "--detach", "origin/other"]);
    sh(&tree, &["cherry-pick", &head]);
    sh(
        &tree,
        &["push", "--quiet", "origin", "HEAD:refs/heads/other"],
    );
    sh(&tree, &["checkout", "--quiet", "--detach", &head]);

    let added = home.again().unwrap();

    let Added::Kept(Some(recovery)) = added else {
        panic!("{added:?}")
    };
    assert_eq!(recovery.head, head);
    assert_eq!(recovery.kept_branch, None);
    assert_eq!(recovery.kept_commits, 0);
    assert_eq!(sh(&tree, &["branch", "--show-current"]), "priory/1");
}

#[test]
fn a_commit_amended_only_in_whitespace_after_its_push_is_kept() {
    let home = Home::new("whitespace");
    let tree = home.tree();
    sh(&tree, &["checkout", "--quiet", "--detach"]);
    commit(&tree, "a.txt", "a\n");
    sh(
        &tree,
        &["push", "--quiet", "origin", "HEAD:refs/heads/feature"],
    );
    fs::write(tree.join("a.txt"), "    a\n").unwrap();
    sh(
        &tree,
        &["commit", "--quiet", "--all", "--amend", "--no-edit"],
    );
    let head = sh(&tree, &["rev-parse", "HEAD"]);
    let short = sh(&tree, &["rev-parse", "--short", "HEAD"]);

    let added = home.again().unwrap();

    let kept = format!("priory/1-kept-{short}");
    let Added::Kept(Some(recovery)) = added else {
        panic!("{added:?}")
    };
    assert_eq!(recovery.kept_branch.as_deref(), Some(kept.as_str()));
    assert_eq!(recovery.kept_commits, 1);
    assert_eq!(sh(&tree, &["rev-parse", &kept]), head);
}

#[test]
fn patches_over_the_byte_cap_count_every_commit_at_risk() {
    let home = Home::new("cap");
    let tree = home.tree();
    sh(&tree, &["checkout", "--quiet", "--detach"]);
    let head = commit(&tree, "a.txt", "a\n");
    sh(&tree, &["checkout", "--quiet", "--detach", "origin/main"]);
    sh(&tree, &["cherry-pick", "-x", &head]);
    sh(
        &tree,
        &["push", "--quiet", "origin", "HEAD:refs/heads/copy"],
    );
    sh(&tree, &["checkout", "--quiet", "--detach", &head]);

    assert_eq!(at_risk(&tree, Some("priory/1"), SCAN, PATCHES), Ok(0));
    assert_eq!(at_risk(&tree, Some("priory/1"), SCAN, 10), Ok(1));
}

#[test]
fn a_capped_command_ends_at_its_deadline_and_keeps_no_more_than_its_cap() {
    let soon = crate::clock::stopwatch() + Duration::from_millis(200);
    let stuck = capped(Command::new("sleep").arg("60"), soon, 10).unwrap_err();
    assert!(timed_out(&stuck), "{stuck}");

    let later = crate::clock::stopwatch() + Duration::from_secs(20);
    assert_eq!(capped(&mut Command::new("yes"), later, 1000), Ok(None));
    let echo = capped(Command::new("printf").arg("ab"), later, 2);
    assert_eq!(echo, Ok(Some(b"ab".to_vec())));
}

/// What `work` gives within 20 s: a red test must not hang, since the runner stops none.
fn in_time<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
    let (sender, ended) = mpsc::channel();
    crate::clock::spawn(move || sender.send(work()));
    ended
        .recv_timeout(Duration::from_secs(20))
        .expect("the work ends in time")
}

#[test]
fn a_hung_prune_setting_ends_within_its_limit() {
    let home = Home::new("prune");
    home.tree();
    let clone = home.home().join("repos/o/n");
    let config = clone.join(".git/config");
    fs::remove_file(&config).unwrap();
    run(Command::new("mkfifo").arg(&config)).unwrap();

    in_time(move || as_one_within(Duration::from_secs(1), || never_prune(&clone)));
}

#[test]
fn a_hung_repository_file_is_an_error() {
    let home = Home::new("repo-file");
    home.tree();
    let head = home.home().join("repos/o/n/.git/refs/remotes/origin/HEAD");
    let dir = home.home();
    assert_eq!(repo_file(&dir, "o/n", "README.md").unwrap(), b"one\n");
    fs::remove_file(&head).unwrap();
    run(Command::new("mkfifo").arg(&head)).unwrap();

    let hung = in_time(move || {
        as_one_within(Duration::from_secs(1), || {
            repo_file(&dir, "o/n", "README.md")
        })
    });

    assert!(timed_out(&hung.unwrap_err()));
}

/// Starts a worktree over what `plant` puts at a path in the clone, with a file outside that it
/// may lead to, then checks that the setting is off and nothing else of it changed.
fn planted(name: &str, plant: impl Fn(&Path, &Path)) {
    for cloud in [false, true] {
        let home = Home::new(&format!("{name}-{cloud}"));
        home.tree();
        let dir = home.home();
        let clone = dir.join("repos/o/n");
        let outside = home.dir.join("secret");
        fs::write(&outside, "hunter2").unwrap();
        let path = clone.join(".git/priory-pruned");
        plant(&path, &outside);
        let kind = fs::symlink_metadata(&path).unwrap().file_type();
        let was = if cloud { "true" } else { "false" };
        sh(&clone, &["config", "remote.origin.prune", was]);

        in_time(move || worktree(&dir, "o/n", "1", None, false, cloud).map(|_| ())).unwrap();

        assert_eq!(fs::read_to_string(&outside).unwrap(), "hunter2");
        assert_eq!(fs::symlink_metadata(&path).unwrap().file_type(), kind);
        let set = sh(&clone, &["config", "--get-all", "remote.origin.prune"]);
        assert_eq!(set, "false");
    }
}

#[test]
fn a_symlink_an_agent_planted_in_the_clone_changes_nothing() {
    planted("planted-link", |path, outside| {
        std::os::unix::fs::symlink(outside, path).unwrap();
    });
}

#[test]
fn a_fifo_an_agent_planted_in_the_clone_changes_nothing() {
    planted("planted-fifo", |path, _| {
        run(Command::new("mkfifo").arg(path)).unwrap();
    });
}

#[test]
fn a_hung_ancestor_check_is_an_error_and_not_a_no() {
    let home = Home::new("ancestor");
    let tree = home.tree();
    let head = sh(&tree, &["rev-parse", "HEAD"]);
    assert_eq!(is_ancestor(&tree, &head, "HEAD"), Ok(true));
    assert_eq!(is_ancestor(&tree, "HEAD", "gone"), Ok(false));
    // Git blocks on a fifo in place of its config.
    let config = home.home().join("repos/o/n/.git/config");
    fs::remove_file(&config).unwrap();
    run(Command::new("mkfifo").arg(&config)).unwrap();

    let started = crate::clock::stopwatch();
    let hung = is_ancestor(&tree, &head, "HEAD").unwrap_err();

    assert!(timed_out(&hung), "{hung}");
    assert!(started.elapsed() < Duration::from_secs(45));
}

#[test]
fn a_fetch_that_timed_out_waits_longer_each_time_and_a_good_one_clears_it() {
    let home = Path::new("/nowhere");
    let wait = || slow().get("o/slow").map(|(_, wait)| wait.as_secs());
    assert_eq!(fetch_waits(home, "o/slow", "1"), None);

    let reason = put_off("o/slow");
    assert_eq!(reason, "waits to fetch o/slow: timed out after 30s");
    assert_eq!(fetch_waits(home, "o/slow", "1"), Some(reason));
    assert_eq!(wait(), Some(60));
    put_off("o/slow");
    assert_eq!(wait(), Some(120));
    for _ in 0..5 {
        put_off("o/slow");
    }
    assert_eq!(wait(), Some(600));

    fetched("o/slow");
    assert_eq!(fetch_waits(home, "o/slow", "1"), None);
}

#[test]
fn a_patch_scan_past_its_limit_counts_every_commit_at_risk() {
    let home = Home::new("scan");
    let tree = home.tree();
    sh(&tree, &["checkout", "--quiet", "--detach"]);
    let head = commit(&tree, "a.txt", "a\n");
    sh(&tree, &["checkout", "--quiet", "--detach", "origin/main"]);
    // `-x` changes the message, so the copy is another commit even within the same second.
    sh(&tree, &["cherry-pick", "-x", &head]);
    sh(
        &tree,
        &["push", "--quiet", "origin", "HEAD:refs/heads/copy"],
    );
    sh(&tree, &["checkout", "--quiet", "--detach", &head]);

    assert_eq!(at_risk(&tree, Some("priory/1"), 1, PATCHES), Ok(0));
    assert_eq!(at_risk(&tree, Some("priory/1"), 0, PATCHES), Ok(1));
}

#[test]
fn work_that_origin_lacks_is_unpushed_wherever_it_is() {
    let home = Home::new("unpushed");
    let tree = home.tree();
    let of = |branches: &[&str]| {
        let branches: Vec<String> = branches.iter().map(|name| (*name).to_owned()).collect();
        unpushed(&home.dir, &tree, &branches)
    };
    assert_eq!(of(&["priory/1"]), Ok(vec![]), "no commits");

    fs::write(tree.join("new.txt"), "n\n").unwrap();
    assert!(of(&["priory/1"]).unwrap_err().contains("1 untracked file"));
    sh(&tree, &["add", "new.txt"]);
    assert!(of(&["priory/1"]).unwrap_err().contains("1 staged file"));
    commit(&tree, "new.txt", "n\n");
    assert!(
        of(&["priory/1"])
            .unwrap_err()
            .contains("has commits origin lacks")
    );
    sh(&tree, &["push", "--quiet", "origin", "priory/1"]);
    assert_eq!(of(&["priory/1"]), Ok(vec!["priory/1".to_owned()]));

    sh(&tree, &["branch", "--quiet", "priory/10-api"]);
    sh(&tree, &["checkout", "--quiet", "-b", "priory/1-api"]);
    assert_eq!(
        stacked(&home.dir, &tree, "priory/1"),
        Ok(vec!["priory/1-api".to_owned()])
    );
    commit(&tree, "api.txt", "a\n");
    sh(&tree, &["checkout", "--quiet", "priory/1"]);
    assert_eq!(
        of(&["priory/1", "priory/1-api"])
            .unwrap_err()
            .split(':')
            .next(),
        Some("branch priory/1-api has commits origin lacks")
    );
    sh(&tree, &["push", "--quiet", "origin", "priory/1-api"]);
    assert_eq!(of(&["priory/1", "priory/1-api"]).unwrap().len(), 2);

    sh(&tree, &["checkout", "--quiet", "--detach"]);
    commit(&tree, "lost.txt", "l\n");
    assert!(
        of(&["priory/1"])
            .unwrap_err()
            .starts_with("the checkout has commits")
    );
    sh(&tree, &["checkout", "--quiet", "--detach", "priory/1"]);
    assert!(of(&["priory/1"]).is_ok());

    sh(&tree, &["branch", "--quiet", "-D", "priory/1-api"]);
    assert!(of(&["priory/1-api"]).is_ok(), "origin still has it");
    assert!(of(&["priory/gone"]).unwrap_err().contains("is gone"));
}

#[test]
fn a_leftover_sequencer_folder_blocks_as_an_operation_in_progress() {
    let home = Home::new("sequencer");
    let tree = home.tree();
    sh(&tree, &["checkout", "--quiet", "--detach"]);
    let folder = tree.join(sh(&tree, &["rev-parse", "--git-path", "sequencer"]));
    fs::create_dir_all(&folder).unwrap();

    let reason = home.again().unwrap_err();

    let dir = quote(&tree);
    assert!(
        reason.contains(&format!(
            "has a cherry-pick or revert sequence in progress at {}, not on priory/1. Finish \
                 it with git -C {dir} cherry-pick --continue, or drop it with git -C {dir} \
                 cherry-pick --quit",
            sh(&tree, &["rev-parse", "--short", "HEAD"])
        )),
        "{reason}"
    );
}

#[test]
fn a_detached_head_ahead_of_its_branch_with_a_cherry_pick_in_progress_blocks() {
    let home = Home::new("picking");
    let tree = home.tree();
    sh(&tree, &["checkout", "--quiet", "--detach"]);
    commit(&tree, "a.txt", "a\n");
    let marker = tree.join(sh(&tree, &["rev-parse", "--git-path", "CHERRY_PICK_HEAD"]));
    fs::write(&marker, sh(&tree, &["rev-parse", "HEAD"])).unwrap();

    let reason = home.again().unwrap_err();

    assert!(reason.contains("has a cherry-pick in progress"), "{reason}");
    assert_eq!(sh(&tree, &["branch", "--show-current"]), "");
}

#[test]
fn a_clean_worktree_on_another_branch_goes_back_and_that_branch_keeps_its_commits() {
    let home = Home::new("other");
    let tree = home.tree();
    sh(&tree, &["switch", "--quiet", "-c", "side"]);
    let head = commit(&tree, "a.txt", "a\n");

    let added = home.again().unwrap();

    let Added::Kept(Some(recovery)) = added else {
        panic!("{added:?}")
    };
    assert_eq!(recovery.from_branch.as_deref(), Some("side"));
    assert_eq!(recovery.kept_branch, None);
    assert_eq!(recovery.kept_commits, 1);
    assert_eq!(sh(&tree, &["branch", "--show-current"]), "priory/1");
    assert_eq!(sh(&tree, &["rev-parse", "side"]), head);
}

#[test]
fn a_detached_worktree_with_unpushed_commits_keeps_them_on_a_kept_branch() {
    let home = Home::new("unpushed");
    let tree = home.tree();
    sh(&tree, &["checkout", "--quiet", "--detach"]);
    commit(&tree, "a.txt", "a\n");
    let head = commit(&tree, "b.txt", "b\n");
    let short = sh(&tree, &["rev-parse", "--short", "HEAD"]);

    let added = home.again().unwrap();

    let kept = format!("priory/1-kept-{short}");
    let Added::Kept(Some(recovery)) = added else {
        panic!("{added:?}")
    };
    assert_eq!(recovery.kept_branch.as_deref(), Some(kept.as_str()));
    assert_eq!(recovery.kept_commits, 2);
    assert_eq!(sh(&tree, &["rev-parse", &kept]), head);
    assert_eq!(sh(&tree, &["branch", "--show-current"]), "priory/1");
}

#[test]
fn a_worktree_off_its_branch_with_uncommitted_changes_blocks_with_the_commands() {
    let home = Home::new("dirty");
    let tree = home.tree();
    sh(&tree, &["checkout", "--quiet", "--detach"]);
    let head = sh(&tree, &["rev-parse", "HEAD"]);
    fs::write(tree.join("staged.txt"), "s\n").unwrap();
    sh(&tree, &["add", "staged.txt"]);
    fs::write(tree.join("README.md"), "two\n").unwrap();
    fs::write(tree.join("loose.txt"), "l\n").unwrap();

    let reason = home.again().unwrap_err();

    let short = sh(&tree, &["rev-parse", "--short", "HEAD"]);
    let dir = quote(&tree);
    assert_eq!(
        reason,
        format!(
            "{} is detached at {short}, not on priory/1, and has 1 staged file, 1 unstaged \
                 file and 1 untracked file. Keep them on a branch: git -C {dir} switch -c \
                 priory/1-kept-{short} && git -C {dir} add -A && git -C {dir} commit -m \"Kept \
                 by hand\". Or drop them: git -C {dir} reset --hard && git -C {dir} clean -fd. \
                 Then resume the task, and Priory puts the worktree back on priory/1.",
            tree.display()
        )
    );
    assert_eq!(sh(&tree, &["rev-parse", "HEAD"]), head);
    assert_eq!(sh(&tree, &["branch", "--show-current"]), "");
}

#[test]
fn a_worktree_with_a_rebase_in_progress_blocks_with_the_rebase_commands() {
    let home = Home::new("rebasing");
    let tree = home.tree();
    sh(&tree, &["switch", "--quiet", "-c", "onto"]);
    commit(&tree, "README.md", "onto\n");
    sh(&tree, &["checkout", "--quiet", "--detach", "priory/1"]);
    commit(&tree, "README.md", "mine\n");
    let rebase = run(git(&tree)
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
        .args(["rebase", "--quiet", "onto"]));
    assert!(rebase.is_err(), "the rebase conflicts");

    let reason = home.again().unwrap_err();

    let dir = quote(&tree);
    assert!(reason.contains("has a rebase in progress at "), "{reason}");
    assert!(
        reason.contains(&format!(
            "Finish it with git -C {dir} rebase --continue, or drop it with git -C {dir} rebase --abort"
        )),
        "{reason}"
    );
    assert!(
        tree.join(sh(&tree, &["rev-parse", "--git-path", "rebase-merge"]))
            .exists()
    );
}

#[test]
fn a_folder_that_is_a_worktree_of_another_clone_still_blocks() {
    let home = Home::new("foreign");
    let other = home.dir.join("other");
    sh(
        &home.dir,
        &[
            "clone",
            "--quiet",
            home.dir.join("origin.git").to_str().unwrap(),
            other.to_str().unwrap(),
        ],
    );
    let path = home.home().join("worktrees/o/n/2");
    sh(
        &other,
        &[
            "worktree",
            "add",
            "--quiet",
            "-b",
            "priory/2",
            path.to_str().unwrap(),
        ],
    );

    let reason = worktree(&home.home(), "o/n", "2", None, true, false).unwrap_err();

    assert_eq!(
        reason,
        format!(
            "{} exists but is not priory/2 of {}",
            path.display(),
            home.home().join("repos/o/n").display()
        )
    );
}

/// Task 1's worktree holds `target/sealed/out` under a 0555 folder that git ignores, as a
/// test run that seals a kit leaves.
fn sealed(home: &Home) -> PathBuf {
    let exclude = home.home().join("repos/o/n/.git/info/exclude");
    fs::write(&exclude, "target/\n").unwrap();
    let sealed = home.tree().join("target/sealed");
    fs::create_dir_all(&sealed).unwrap();
    fs::write(sealed.join("out"), "x\n").unwrap();
    fs::set_permissions(&sealed, fs::Permissions::from_mode(0o555)).unwrap();
    sealed
}

#[test]
fn retiring_a_worktree_with_a_sealed_folder_under_an_ignored_target_removes_it_whole() {
    let home = Home::new("retire-sealed");
    sealed(&home);
    let found = crate::worktrees::Found {
        path: home.tree(),
        repo: "o/n".to_owned(),
        name: "1".to_owned(),
        entry: None,
    };

    crate::worktrees::retire(&home.home(), &found).unwrap();

    assert!(!home.tree().exists());
    assert!(!home.home().join("repos/o/n/.git/worktrees/1").exists());
    assert!(head(&home.home().join("repos/o/n"), "priory/1").is_some());
    assert_eq!(home.again(), Ok(Added::Restored));
}

#[test]
fn a_folder_whose_gitdir_is_gone_is_added_back_from_its_branch() {
    let home = Home::new("orphaned");
    let sealed = sealed(&home);
    // What a `git worktree remove` that failed on the sealed folder leaves behind.
    fs::remove_file(home.tree().join("README.md")).unwrap();
    fs::remove_dir_all(home.home().join("repos/o/n/.git/worktrees/1")).unwrap();

    assert_eq!(home.again(), Ok(Added::Restored));

    assert!(!sealed.exists());
    let reclaim = home.home().join("reclaim");
    let deadline = crate::clock::stopwatch() + Duration::from_secs(20);
    while fs::read_dir(&reclaim).unwrap().next().is_some() {
        assert!(
            crate::clock::stopwatch() < deadline,
            "the old folder goes on a thread"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(home.tree().join("README.md").is_file());
    assert_eq!(sh(&home.tree(), &["branch", "--show-current"]), "priory/1");
}

#[test]
fn a_folder_whose_gitdir_is_gone_and_that_holds_a_repository_moves_into_the_trash() {
    let home = Home::new("orphaned-repository");
    sealed(&home);
    sh(&home.tree(), &["init", "-q", "--bare", "target/o.git"]);
    fs::remove_dir_all(home.home().join("repos/o/n/.git/worktrees/1")).unwrap();

    assert_eq!(home.again(), Ok(Added::Restored));

    let trash = home.home().join("trash");
    let moved = fs::read_dir(trash).unwrap().next().unwrap().unwrap().path();
    assert!(moved.join("target/o.git/HEAD").is_file());
    assert!(!home.tree().join("target").exists());
    remove_sealed(&moved);
}

#[test]
fn a_worktree_folder_that_cannot_be_removed_moves_into_the_trash() {
    let home = Home::new("aside");
    let leftover = home.home().join("worktrees/o/n/1");
    fs::create_dir_all(leftover.join("target")).unwrap();
    fs::write(leftover.join("target/owned-by-root"), "").unwrap();

    move_aside(&home.home(), &leftover).unwrap();
    fs::create_dir_all(&leftover).unwrap();
    move_aside(&home.home(), &leftover).unwrap();

    assert!(!leftover.exists());
    let moved = fs::read_dir(home.home().join("trash")).unwrap().count();
    assert_eq!(moved, 2, "each move keeps its own name");
}

#[test]
fn changes_counts_staged_unstaged_and_untracked_files() {
    assert_eq!(changes(""), "");
    assert_eq!(changes("?? a\n"), "1 untracked file");
    assert_eq!(
        changes("MM a\nA  b\n?? c\n?? d\n"),
        "2 staged files, 1 unstaged file and 2 untracked files"
    );
    assert_eq!(changes(" D a\n"), "1 unstaged file");
}

#[test]
fn a_program_the_clones_configuration_names_starts_as_a_commands_own() {
    let home = Home::new("marked");
    let tree = home.tree();
    let seen = home.dir.join("seen");
    let filter = format!(
        "sh -c 'printf %s \"$PRIORY_COMMAND\" > {}; cat'",
        seen.display()
    );
    sh(&tree, &["config", "filter.seen.clean", &filter]);
    fs::write(tree.join(".gitattributes"), "*.txt filter=seen\n").unwrap();
    fs::write(tree.join("a.txt"), "a\n").unwrap();

    run(git(&tree).args(["add", "a.txt"])).unwrap();

    assert_eq!(fs::read_to_string(&seen).unwrap(), "git");
}
