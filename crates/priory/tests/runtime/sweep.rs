use super::*;

#[test]
fn a_sweep_removes_the_worktree_and_branch_of_a_done_task_whose_branch_merged() {
    let mut setup = Setup::ended("sweep-merged", 1);
    setup.work_on(1);
    setup.push(1);
    setup.merge(1);

    setup.start();

    setup.removed(1);
    let deadline = Instant::now() + Duration::from_secs(60);
    while !setup.branches().is_empty() {
        assert!(Instant::now() < deadline, "branch stays");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Tasks 1 and 2 are done. The test spoils task 2 with `spoil`, which must leave it a worktree.
fn kept_by(name: &str, spoil: impl FnOnce(&Setup)) -> (Setup, Option<String>) {
    let mut setup = Setup::ended(name, 2);
    spoil(&setup);
    setup.swept();
    let reason = setup.stays(2);
    assert!(setup.worktree(2).is_dir());
    assert!(setup.branches().contains("priory/2"));
    (setup, reason)
}

#[test]
fn a_sweep_removes_the_worktree_of_a_done_task_pushed_to_a_persons_branch_and_keeps_its_branch() {
    let mut setup = Setup::ended("sweep-pushed", 2);
    setup.work_on(2);
    setup.push_to(2, "ana/fix");

    setup.swept();

    setup.removed(2);
    assert!(setup.branches().contains("priory/2"));
    assert_eq!(setup.stays(2), None);
}

#[test]
fn a_sweep_removes_the_worktree_of_a_done_task_on_a_persons_branch_and_keeps_that_branch() {
    let mut setup = Setup::ended("sweep-other-branch", 2);
    setup.git(&setup.worktree(2), &["checkout", "-q", "-b", "ana/fix"]);
    setup.work_on(2);
    setup.push_to(2, "ana/fix");

    setup.swept();

    setup.removed(2);
    let all = setup.git(&setup.clone(), &["branch", "--list"]);
    assert!(all.contains("ana/fix") && all.contains("priory/2"), "{all}");
    assert_eq!(setup.stays(2), None);
}

#[test]
fn a_sweep_removes_the_worktree_of_a_done_task_whose_commit_a_rebase_rewrote_on_the_remote() {
    let mut setup = Setup::ended("sweep-rebased", 2);
    let commit = setup.commit(2, "widget.txt");
    let tree = format!("{commit}^{{tree}}");
    let parent = format!("{commit}^");
    let rebased = setup.git(
        &setup.clone(),
        &[
            "-c",
            "user.name=ana",
            "-c",
            "user.email=ana@a",
            "commit-tree",
            &tree,
            "-p",
            &parent,
            "-m",
            "widget, rebased",
        ],
    );
    let rebased = rebased.trim();
    assert_ne!(rebased, commit);
    setup.git(
        &setup.clone(),
        &[
            "push",
            "-q",
            "origin",
            &format!("{rebased}:refs/heads/ana/fix"),
        ],
    );

    setup.swept();

    setup.removed(2);
    assert!(setup.branches().contains("priory/2"));
}

#[test]
fn a_sweep_keeps_a_dropped_task_pushed_to_a_persons_branch_as_not_merged_with_its_size() {
    let mut setup = Setup::ended_as("sweep-dropped", &["passed", "failed"]);
    setup.work_on(2);
    setup.push_to(2, "ana/fix");

    setup.swept();

    assert!(setup.worktree(2).is_dir());
    let kept = setup.measured(2);
    let size = kept
        .strip_prefix("not merged, ")
        .and_then(|size| size.strip_suffix(" KiB"))
        .and_then(|size| size.parse::<f64>().ok());
    assert!(size.is_some_and(|size| size > 0.0), "{kept}");
}

#[test]
fn the_desk_reads_why_the_last_sweep_kept_a_done_tasks_worktree_and_its_size_without_git() {
    let setup = Setup::ended("sweep-recorded", 1);
    assert_eq!(setup.kept(1), None, "no sweep recorded a reason yet");
    let path = setup.worktree(1).display().to_string();
    fs::create_dir_all(setup.dir.join("home/sweep")).unwrap();
    fs::write(
        setup.dir.join("home/sweep/sizes.json"),
        json!({ path: { "reason": "not merged", "bytes": 2048 } }).to_string(),
    )
    .unwrap();

    assert_eq!(setup.kept(1).as_deref(), Some("not merged, 2.0 KiB"));
}

#[test]
fn a_sweep_keeps_an_unpushed_commit_and_the_desk_says_so() {
    let (_setup, reason) = kept_by("sweep-unpushed", |setup| setup.work_on(2));
    assert_eq!(reason.as_deref(), Some("unpushed commits"));
}

#[test]
fn a_sweep_keeps_an_uncommitted_change_and_the_desk_says_so() {
    let (_setup, reason) = kept_by("sweep-dirty", |setup| {
        fs::write(setup.worktree(2).join("README.md"), "changed\n").unwrap();
    });
    assert_eq!(reason.as_deref(), Some("uncommitted changes"));
}

#[test]
fn a_sweep_keeps_an_untracked_file_and_the_desk_says_so() {
    let (_setup, reason) = kept_by("sweep-untracked", |setup| {
        fs::write(setup.worktree(2).join("notes.txt"), "x\n").unwrap();
    });
    assert_eq!(reason.as_deref(), Some("untracked files"));
}

#[test]
fn a_git_setting_that_hides_untracked_files_does_not_hide_them_from_the_sweep() {
    let (_setup, reason) = kept_by("sweep-hidden", |setup| {
        setup.git(
            &setup.clone(),
            &["config", "status.showUntrackedFiles", "no"],
        );
        fs::write(setup.worktree(2).join("notes.txt"), "x\n").unwrap();
    });
    assert_eq!(reason.as_deref(), Some("untracked files"));
}

#[test]
fn a_sweep_keeps_a_worktree_the_task_does_not_record() {
    let mut setup = Setup::ended("sweep-unrecorded", 1);
    let other = setup.dir.join("home/worktrees/other/repo/1");
    fs::create_dir_all(other.parent().unwrap()).unwrap();
    setup.git(
        &setup.clone(),
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "other",
            other.to_str().unwrap(),
        ],
    );

    setup.start();
    setup.removed(1);

    let deadline = Instant::now() + Duration::from_secs(60);
    let desk = loop {
        let desk = setup.rows("desk");
        if desk[0][5].ends_with('B') || Instant::now() > deadline {
            break desk;
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(desk[0][2], other.display().to_string());
    assert!(
        desk[0][5].starts_with("not recorded as the worktree of task 1, "),
        "{}",
        desk[0][5]
    );
}

/// A setup that sweeps every second.
fn swept_often(name: &str) -> Setup {
    let setup = Setup::ended(name, 1);
    fs::write(
        setup.dir.join("factory/factory.toml"),
        "name = \"demo\"\n\n[sweep]\nevery = \"1s\"\n",
    )
    .unwrap();
    setup
}

/// Starts the daemon beside a leftover repository `gone/repo`, whose every fetch runs a fake `ssh`
/// that prints `said` and exits with `code`, and returns the banner once it names that repository.
/// It asserts the sweep logs the failure once and fetches it no more within the hour.
fn failing_remote(name: &str, said: &str, code: u8) -> String {
    let mut setup = swept_often(name);
    // Each fetch goes through `ssh`, which counts it.
    let ssh = setup.dir.join("fake/gone-ssh");
    fs::write(
        &ssh,
        format!(
            "#!/bin/sh\necho fetch >> \"$FAKE_DIR/gone-fetches\"\necho \"{said}\" >&2\nexit {code}\n"
        ),
    )
    .unwrap();
    fs::set_permissions(&ssh, fs::Permissions::from_mode(0o755)).unwrap();
    let clone = setup.dir.join("home/repos/gone/repo");
    let worktrees = setup.dir.join("home/worktrees/gone/repo");
    fs::create_dir_all(&clone).unwrap();
    fs::create_dir_all(worktrees.join("9")).unwrap();
    setup.git(&clone, &["init", "-q"]);
    setup.git(
        &clone,
        &["remote", "add", "origin", "ssh://gone.invalid/repo.git"],
    );
    setup.git(
        &clone,
        &["config", "core.sshCommand", ssh.to_str().unwrap()],
    );
    // Task 1's pushed work keeps its worktree until it merges.
    setup.work_on(1);
    setup.push(1);

    setup.start();

    let banner = setup
        .until_banner(|banner| banner.is_some_and(|banner| banner.contains("gone/repo")))
        .unwrap();
    // git can call `ssh` more than once for one fetch.
    let fetches = || fs::read_to_string(setup.dir.join("fake/gone-fetches")).unwrap();
    let first = fetches();
    // Sweeps go on: task 1's merged worktree goes at a later one.
    setup.merge(1);
    setup.removed(1);
    assert_eq!(fetches(), first, "fetched again within the hour");
    let log = fs::read_to_string(setup.dir.join("daemon.log")).unwrap();
    assert_eq!(
        log.lines()
            .filter(|line| line.contains("gone/repo"))
            .count(),
        1,
        "{log}"
    );
    banner
        .replace(&worktrees.display().to_string(), "<worktrees>")
        .replace(&clone.display().to_string(), "<clone>")
}

#[test]
fn a_clone_whose_remote_is_gone_is_reported_once_and_fetched_again_only_after_an_hour() {
    let banner = failing_remote(
        "sweep-gone-remote",
        "fatal: repository 'gone/repo' not found",
        128,
    );

    assert!(
        banner.starts_with("fetching gone/repo fails since "),
        "{banner}"
    );
    assert!(
        banner.ends_with(
            ": fatal: repository 'gone/repo' not found; the sweep tries it again every hour. \
             If its remote is gone, remove <worktrees> and <clone>"
        ),
        "{banner}"
    );
}

#[test]
fn a_clone_cut_off_from_the_network_is_reported_without_the_advice_to_remove_it() {
    let banner = failing_remote(
        "sweep-unreachable-remote",
        "ssh: Could not resolve hostname gone.invalid: Name or service not known",
        255,
    );

    assert!(
        banner.ends_with(
            ": ssh: Could not resolve hostname gone.invalid: Name or service not known; \
             the sweep tries it again every hour"
        ),
        "{banner}"
    );
}

/// Starts the daemon with task 1's work pushed, after `lose` makes the sweep's fetches lose a lock.
fn losing_locks(name: &str, lose: impl FnOnce(&Setup)) -> Setup {
    let mut setup = swept_often(name);
    setup.work_on(1);
    setup.push(1);
    lose(&setup);
    setup.start();
    setup
}

fn locks_left(setup: &Setup) -> String {
    fs::read_to_string(setup.dir.join("fake/git-lost-lock")).unwrap()
}

/// Asserts nothing recorded or showed the fetch of owner/repo as failing.
fn never_failing(setup: &Setup) {
    assert!(!setup.dir.join("home/fetches/owner/repo.json").exists());
    let banner = setup.banner().unwrap_or_default();
    assert!(!banner.contains("fetching owner/repo"), "{banner}");
    let log = fs::read_to_string(setup.dir.join("daemon.log")).unwrap();
    assert!(!log.contains("tries it again every hour"), "{log}");
}

#[test]
fn a_fetch_that_loses_a_lock_once_fetches_again_at_once_and_records_nothing() {
    let setup = losing_locks("sweep-lost-lock", |setup| {
        setup.merge(1);
        fs::write(setup.dir.join("fake/git-lost-lock"), "1").unwrap();
    });

    setup.removed(1);

    assert_eq!(locks_left(&setup), "0\n");
    never_failing(&setup);
}

#[test]
fn a_fetch_that_loses_a_lock_twice_is_left_to_the_next_sweep_with_no_record() {
    let setup = losing_locks("sweep-lost-locks", |setup| {
        fs::write(setup.dir.join("fake/git-lost-lock"), "2").unwrap();
    });
    let deadline = Instant::now() + Duration::from_secs(60);
    while locks_left(&setup) != "0\n" {
        assert!(Instant::now() < deadline, "the sweep never fetched");
        std::thread::sleep(Duration::from_millis(50));
    }

    // Only a later sweep's fetch sees the merge.
    setup.merge(1);
    setup.removed(1);

    never_failing(&setup);
}

#[test]
fn a_lost_lock_beside_another_error_is_recorded_without_the_advice_to_remove_the_clone() {
    let setup = losing_locks("sweep-lost-lock-also", |setup| {
        fs::write(setup.dir.join("fake/git-lost-lock"), "1").unwrap();
        fs::write(setup.dir.join("fake/git-lost-lock-also"), "").unwrap();
    });

    let banner = setup
        .until_banner(|banner| banner.is_some_and(|banner| banner.contains("fetching owner/repo")))
        .unwrap();

    assert!(
        banner.contains(": error: the pack is corrupt; the sweep tries it again every hour"),
        "{banner}"
    );
    assert!(!banner.contains("If its remote is gone"), "{banner}");
}

#[test]
fn a_sweep_keeps_a_worktree_a_process_runs_in() {
    let mut process = None;
    let (_setup, reason) = kept_by("sweep-process", |setup| {
        process = Some(
            harness::command("sleep")
                .arg("60")
                .current_dir(setup.worktree(2))
                .spawn()
                .unwrap(),
        );
    });
    let mut process = process.unwrap();
    let pid = process.id();
    process.kill().unwrap();
    process.wait().unwrap();
    // A test run from a run's pane starts it in that run's scope, which this daemon never recorded.
    let named = format!("a process runs in it: sleep {pid} (");
    assert!(
        reason
            .as_deref()
            .is_some_and(|reason| reason.starts_with(&named)),
        "{reason:?}"
    );
}

#[test]
fn a_sweep_keeps_a_worktree_a_process_runs_in_that_claims_to_be_priorys_git() {
    let sleep = |setup: &Setup, marker: String| {
        harness::command("sleep")
            .arg("60")
            .env("PRIORY_GIT", marker)
            .current_dir(setup.worktree(2))
            .spawn()
            .unwrap()
    };
    let mut first = None;
    // The marker Priory's git commands carried before it named their Priory process.
    let (setup, reason) = kept_by("sweep-forged", |setup| {
        first = Some(sleep(setup, "1".to_owned()));
    });
    let occupied = |reason: Option<String>| {
        reason.is_some_and(|reason| reason.starts_with("a process runs in it: sleep "))
    };
    assert!(occupied(reason));
    // The daemon's pid, while the process is no child of the daemon.
    let daemon = setup.daemon.as_ref().unwrap().id();
    let mut second = sleep(&setup, daemon.to_string());
    let mut first = first.unwrap();
    first.kill().unwrap();
    first.wait().unwrap();
    assert!(occupied(setup.stays(2)));
    second.kill().unwrap();
    second.wait().unwrap();
}

#[test]
fn a_sweep_leaves_the_worktree_of_a_running_or_asleep_task() {
    let mut setup = Setup::new("sweep-active");
    let silent = serde_json::Value::Null;
    setup.calls(&[result("passed"), silent.clone(), silent, ask()]);
    setup.start();
    for (issue, state) in [(1, "done"), (2, "running"), (3, "asleep")] {
        setup.publish(&requested(issue));
        setup.until("tasks", |rows| {
            rows.len() == issue as usize && rows[issue as usize - 1][4] == state
        });
        if issue == 2 {
            // Task 2's silent turn and its nudge turn use up two calls before task 3 starts.
            setup.calls_left(1);
        }
    }
    setup.crash();

    setup.swept();

    assert_eq!(
        setup.stays(2).as_deref(),
        Some("kept while task 2 is running")
    );
    assert_eq!(
        setup.stays(3).as_deref(),
        Some("kept while task 3 is asleep")
    );
    assert!(setup.branches().contains("priory/2") && setup.branches().contains("priory/3"));
}

#[test]
fn a_sweep_removes_the_worktree_of_a_squash_merged_pull_request_and_git_keeps_the_branch() {
    let mut setup = Setup::ended("sweep-squashed", 1);
    setup.work_on(1);
    setup.push(1);
    let head = setup.git(&setup.worktree(1), &["rev-parse", "HEAD"]);
    setup.publish(&on_pull(
        "github.pull_request.closed",
        json!({ "merged": true, "head_sha": head.trim() }),
    ));
    setup.start();
    setup.until("inbox", |rows| {
        with(rows, 1, "github.pull_request.closed") == 1
    });
    setup.crash();

    setup.start();

    setup.removed(1);
    assert!(setup.branches().contains("priory/1"));
}

/// Where the numbered list of "Which reason wins" in `docs/daemon/sweep.md` names each of `reasons`.
fn documented_order(reasons: &[&str]) -> Vec<usize> {
    let page = fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/daemon/sweep.md"),
    )
    .unwrap();
    let section = page
        .split_once("\n## Which reason wins\n")
        .map(|(_, rest)| rest.split("\n## ").next().unwrap())
        .expect("docs/daemon/sweep.md has no section \"Which reason wins\"");
    let list = section
        .split_once("\n1. ")
        .map(|(_, list)| list)
        .expect("\"Which reason wins\" has no numbered list");
    reasons
        .iter()
        .map(|reason| {
            list.find(&format!("`{reason}`"))
                .unwrap_or_else(|| panic!("\"Which reason wins\" does not name `{reason}`"))
        })
        .collect()
}

/// A child process killed when dropped, so a failed assert leaves no `sleep` behind.
struct Killed(std::process::Child);

impl Drop for Killed {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn a_sweep_shows_the_first_reason_in_the_documented_order_until_each_goes() {
    let mut setup = Setup::ended("sweep-order", 2);
    fs::write(
        setup.dir.join("factory/factory.toml"),
        "name = \"demo\"\n\n[sweep]\nevery = \"1s\"\n",
    )
    .unwrap();
    setup.work_on(2);
    fs::write(setup.worktree(2).join("notes.txt"), "x\n").unwrap();
    fs::write(setup.worktree(2).join("README.md"), "changed\n").unwrap();
    let process = Killed(
        harness::command("sleep")
            .arg("60")
            .current_dir(setup.worktree(2))
            .spawn()
            .unwrap(),
    );
    setup.swept();

    let wait = |want: &str| {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            let stays = setup.stays(2);
            // A process's reason goes on with its name and pid.
            if stays
                .as_deref()
                .is_some_and(|stays| stays.split(": ").next() == Some(want))
            {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "wants {want}, desk says {stays:?}"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    let order = [
        "uncommitted changes",
        "untracked files",
        "a process runs in it",
        "unpushed commits",
    ];
    wait(order[0]);
    setup.git(&setup.worktree(2), &["checkout", "--", "README.md"]);
    wait(order[1]);
    fs::remove_file(setup.worktree(2).join("notes.txt")).unwrap();
    wait(order[2]);
    drop(process);
    wait(order[3]);
    setup.push(2);
    setup.removed(2);

    let documented = documented_order(&order);
    assert!(
        documented.is_sorted(),
        "\"Which reason wins\" lists {order:?} out of order: {documented:?}"
    );
}

#[test]
fn a_wait_for_disk_names_the_largest_kept_worktree_and_why_it_stays() {
    let mut setup = Setup::ended("sweep-most-held", 2);
    setup.work_on(2);
    setup.swept();
    let kept = setup.measured(2);
    let size = kept.strip_prefix("unpushed commits, ").expect(&kept);

    setup.disk(10);
    setup.publish(&requested(99));

    let reason = format!(
        "waits for room: 10.0 GB of disk free, keeps 20.0 GB free; most disk is held by task 2 ({size}, unpushed commits)"
    );
    setup.until("tasks", |rows| {
        rows.iter().any(|row| row[0] == "3" && row[7] == reason)
    });
}
