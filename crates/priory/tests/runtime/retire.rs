use super::*;

/// Task 1 sleeps on pull request 7 with a commit on its branch, then the disk runs short while task
/// 2 waits for room, so the disk stall sweeps.
fn asleep_when_disk_runs_short(name: &str, spoil: impl FnOnce(&Setup)) -> (Setup, String) {
    let setup = asleep_on(name, on_pull_7("pull_request"));
    let commit = setup.commit(1, "widget.txt");
    spoil(&setup);
    setup.disk(10);
    setup.publish(&requested(43));
    setup.until_stall(|stall| stall.is_some());
    (setup, commit)
}

#[test]
fn a_clean_asleep_task_retires_when_disk_runs_short_and_resurrects_with_its_worktree_and_session() {
    let (setup, commit) = asleep_when_disk_runs_short("retire", |setup| {
        setup.calls(&[result("passed")]);
    });
    let session = setup.rows("runs")[0][4].clone();

    setup.removed(1);

    // The second thread checks the folder the tick moved.
    let deadline = Instant::now() + Duration::from_secs(20);
    let checks = loop {
        let statuses = fs::read_to_string(setup.dir.join("fake/git-statuses")).unwrap();
        let checks = statuses
            .lines()
            .filter(|line| line.contains("/1 ") || line.contains("/reclaim/1-"))
            .filter(|line| line.contains("--ignore-submodules=none"))
            .count();
        if checks >= 2 || Instant::now() > deadline {
            break checks;
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(checks, 2, "each of a retirement's two threads checks");
    let tasks = setup.until("tasks", |rows| rows[0][10] != "-");
    assert_eq!(tasks[0][4], "asleep");
    assert!(setup.branches().contains("priory/1"));
    let retired: Vec<_> = setup
        .rows("desk")
        .into_iter()
        .filter(|row| row[1] == "retired")
        .map(|row| [row[2].clone(), row[5].clone()])
        .collect();
    assert_eq!(
        retired,
        [[
            "1".to_owned(),
            "its worktree was removed to free disk; it resurrects from priory/1 when its wait fires"
                .to_owned()
        ]]
    );

    setup.disk(100);
    setup.until("tasks", |rows| rows[1][4] == "done");
    setup.publish(&closed());

    setup.until("outbox", |rows| {
        rows.iter()
            .any(|row| row[2] == "3" && row[3] == "confirmed")
    });
    assert_eq!(setup.rows("tasks")[0][10], "-");
    let head = setup.git(&setup.worktree(1), &["rev-parse", "HEAD"]);
    assert_eq!(head.trim(), commit);
    let runs = setup.rows("runs");
    assert_eq!([&runs[2][1], &runs[2][4]], ["1", &session]);
    let args = fs::read_to_string(setup.dir.join("fake/args.log")).unwrap();
    assert!(args.contains(&format!("--resume\n{session}\n")), "{args}");
}

#[test]
fn a_dirty_asleep_task_never_retires_and_says_why() {
    let (setup, _) = asleep_when_disk_runs_short("retire-dirty", |setup| {
        fs::write(setup.worktree(1).join("notes.txt"), "x\n").unwrap();
    });

    let tasks = setup.until("tasks", |rows| rows[0][7] != "-");

    assert_eq!(
        [&tasks[0][4], &tasks[0][7], &tasks[0][10]],
        ["asleep", "cannot retire: untracked files", "-"]
    );
    assert!(setup.worktree(1).join("notes.txt").exists());
}

/// Names `target` and `link` the build output of `owner/repo`, and sweeps every second.
const BUILD: &str = "build = [\"target\", \"link\"]\n\n[sweep]\nevery = \"1s\"";

/// Writes 1 MiB of build output into task 1's worktree, in a folder the test may make read-only.
fn build_output(setup: &Setup) -> PathBuf {
    let locked = setup.worktree(1).join("target/debug/locked");
    fs::create_dir_all(&locked).unwrap();
    fs::write(locked.join("lib.rlib"), vec![1u8; 1 << 20]).unwrap();
    setup.worktree(1).join("target")
}

/// Task 1 sleeps on pull request 7 with build output in its worktree, under a factory that names
/// it.
fn asleep_with_build_output(name: &str) -> (Setup, PathBuf) {
    let mut setup = Setup::new(name);
    setup.recipes(BUILD);
    setup.calls(&[wait(on_pull_7("pull_request"))]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("runs", |rows| {
        rows.first().is_some_and(|row| row[7] == "asleep")
    });
    let target = build_output(&setup);
    (setup, target)
}

#[test]
fn an_idle_task_build_output_goes_under_the_reclaim_threshold_even_read_only() {
    use std::os::unix::fs::PermissionsExt;
    let (setup, target) = asleep_with_build_output("reclaim");
    let outside = setup.dir.join("outside");
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("keep"), "x\n").unwrap();
    std::os::unix::fs::symlink(&outside, setup.worktree(1).join("link")).unwrap();
    fs::set_permissions(
        target.join("debug/locked"),
        fs::Permissions::from_mode(0o555),
    )
    .unwrap();
    std::thread::sleep(Duration::from_millis(2100));
    assert!(target.exists(), "100 GB free is over the 40 GB threshold");

    setup.disk(30);
    let records = until_record(&setup, "factory.worktree.reclaimed");

    assert!(!target.exists());
    assert!(
        outside.join("keep").exists(),
        "a symlinked build folder is not followed"
    );
    assert!(setup.worktree(1).join("link").exists());
    assert!(setup.worktree(1).join(".git").exists());
    assert!(setup.branches().contains("priory/1"));
    assert_eq!(records.len(), 1);
    assert_eq!(
        [&records[0]["task"], &records[0]["path"]],
        ["1", target.to_str().unwrap()]
    );
    assert!(records[0]["bytes"].as_u64().unwrap() >= 1 << 20);
    let desk = String::from_utf8(setup.priory(&["desk"]).stdout).unwrap();
    assert!(
        desk.contains(
            "reclaimed 0.0 GB of build output from 1 folder in the last 24 hours, last at "
        ),
        "{desk}"
    );
}

/// Makes git ignore `target` in the worktrees of the setup's clone.
fn ignore_target(setup: &Setup) {
    fs::write(setup.clone().join(".git/info/exclude"), "target\n").unwrap();
}

#[test]
fn a_sweep_keeps_a_done_task_worktree_with_a_mount_and_takes_it_once_unmounted() {
    if !mounts_allowed() {
        return;
    }
    let mut setup = Setup::ended("sweep-mount", 2);
    ignore_target(&setup);
    let point = setup.worktree(2).join("target/mnt");
    let (exe, outside) = mounting(&setup, &point);
    setup.work_on(1);
    setup.push(1);
    setup.merge(1);
    setup.start_as(&exe);
    setup.removed(1);

    let reason = format!("{} is a mount", point.display());
    let deadline = Instant::now() + Duration::from_secs(60);
    while setup.stays(2).as_ref() != Some(&reason) {
        assert!(Instant::now() < deadline, "{:?}", setup.stays(2));
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(outside.join("keep").exists());
    assert!(setup.worktree(2).join("README.md").exists());
    assert!(setup.clone().join(".git/worktrees/2").exists());

    setup.crash();
    setup.start();
    setup.removed(2);
    assert!(outside.join("keep").exists());
}

#[test]
fn a_mount_in_a_worktree_does_not_keep_its_teardown_from_running() {
    if !mounts_allowed() {
        return;
    }
    let mut setup = Setup::ended("teardown-mount", 2);
    ignore_target(&setup);
    let point = setup.worktree(2).join("target/mnt");
    let (exe, outside) = mounting(&setup, &point);
    setup.recipes(r#"teardown = { shell = "echo $PRIORY_TASK >> $FAKE_DIR/torn" }"#);
    setup.work_on(1);
    setup.push(1);
    setup.merge(1);
    setup.start_as(&exe);
    setup.removed(1);

    let reason = format!("{} is a mount", point.display());
    let deadline = Instant::now() + Duration::from_secs(60);
    while setup.stays(2).as_ref() != Some(&reason) {
        assert!(Instant::now() < deadline, "{:?}", setup.stays(2));
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(setup.faked("torn").lines().any(|task| task == "2"));
    assert!(outside.join("keep").exists());
}

#[test]
fn a_command_scorer_that_deletes_its_checkout_leaves_no_entry() {
    let (setup, _) = committed_task("score-deleted");
    let script = "#!/bin/sh\nrm -rf \"$PWD\"\n";
    command_scorer(&setup, "deletes", "1m", script);

    scores(&setup, &[]);

    let listed = harness::command("git")
        .arg("-C")
        .arg(setup.clone())
        .args(["worktree", "list", "--porcelain"])
        .output()
        .unwrap();
    let listed = String::from_utf8_lossy(&listed.stdout);
    assert!(!listed.contains("/scores/"), "{listed}");
}

#[test]
fn an_asleep_task_with_a_mount_in_its_worktree_never_retires_and_says_why() {
    if !mounts_allowed() {
        return;
    }
    let mut setup = asleep_on("retire-mount", on_pull_7("pull_request"));
    setup.crash();
    ignore_target(&setup);
    let point = setup.worktree(1).join("target/mnt");
    let (exe, outside) = mounting(&setup, &point);
    setup.disk(10);
    setup.start_as(&exe);

    let tasks = setup.until("tasks", |rows| rows[0][7] != "-");
    assert_eq!(
        [&tasks[0][4], &tasks[0][7], &tasks[0][10]],
        [
            "asleep",
            &format!("cannot retire: {} is a mount", point.display()),
            "-"
        ]
    );
    assert!(outside.join("keep").exists());
    assert!(setup.clone().join(".git/worktrees/1").exists());
}

#[test]
fn a_task_waits_while_a_mount_is_in_the_folder_its_worktree_would_replace() {
    if !mounts_allowed() {
        return;
    }
    let mut setup = asleep_on("orphan-mount", on_pull_7("pull_request"));
    setup.crash();
    ignore_target(&setup);
    let point = setup.worktree(1).join("target/mnt");
    let (exe, outside) = mounting(&setup, &point);
    fs::remove_dir_all(setup.clone().join(".git/worktrees/1")).unwrap();
    setup.calls(&[result("passed"), result("passed")]);
    setup.publish(&closed());
    setup.publish(&requested(43));
    setup.start_as(&exe);

    let reason = format!(
        "waits to add its worktree back: {} is a mount",
        point.display()
    );
    let tasks = setup.until("tasks", |rows| {
        rows.len() == 2 && rows[0][7] == reason && rows[1][4] == "done"
    });
    assert_eq!(tasks[0][4], "ready");
    assert!(outside.join("keep").exists());

    setup.crash();
    setup.start();
    setup.until("tasks", |rows| rows[0][4] == "done");
    assert!(outside.join("keep").exists());
}

#[test]
fn a_build_folder_with_a_mount_stays_with_what_is_mounted() {
    if !mounts_allowed() {
        return;
    }
    let (mut setup, target) = asleep_with_build_output("reclaim-mount");
    setup.crash();
    let link = setup.worktree(1).join("link");
    fs::create_dir_all(&link).unwrap();
    fs::write(link.join("out.o"), "x\n").unwrap();
    let (exe, outside) = mounting(&setup, &target.join("debug/mount"));

    setup.disk(30);
    setup.start_as(&exe);
    let records = until_record(&setup, "factory.worktree.reclaimed");
    // Two more sweeps, which would take the larger folder too.
    std::thread::sleep(Duration::from_millis(2100));

    assert_eq!(records[0]["path"], link.to_str().unwrap());
    assert!(!link.exists());
    assert_eq!(trace_records(&setup, "factory.worktree.reclaimed").len(), 1);
    assert!(target.join("debug/locked/lib.rlib").exists());
    assert!(outside.join("keep").exists());
}

#[test]
fn a_symlink_inside_the_build_output_goes_without_what_it_points_to() {
    use std::os::unix::fs::PermissionsExt;
    let (setup, target) = asleep_with_build_output("reclaim-escape");
    // Empty, so the test's cleanup can still remove it.
    let sealed = setup.dir.join("outside/sealed");
    fs::create_dir_all(&sealed).unwrap();
    fs::set_permissions(&sealed, fs::Permissions::from_mode(0o555)).unwrap();
    std::os::unix::fs::symlink(&sealed, target.join("debug/escape")).unwrap();

    setup.disk(30);
    until_record(&setup, "factory.worktree.reclaimed");

    assert!(!target.exists());
    let mode = fs::metadata(&sealed).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o555, "a chmod does not follow the symlink");
}

#[test]
fn a_build_folder_holding_a_tracked_file_stays() {
    let (setup, target) = asleep_with_build_output("reclaim-tracked");
    setup.commit(1, "target/app.js");

    setup.disk(30);
    std::thread::sleep(Duration::from_millis(2100));

    assert!(target.join("app.js").exists());
    assert!(target.join("debug/locked/lib.rlib").exists());
    assert!(trace_records(&setup, "factory.worktree.reclaimed").is_empty());
}

#[test]
fn a_staged_deletion_inside_a_build_folder_keeps_it() {
    let (setup, target) = asleep_with_build_output("reclaim-staged");
    setup.commit(1, "target/app.js");
    setup.git(&setup.worktree(1), &["rm", "-q", "target/app.js"]);

    setup.disk(30);
    std::thread::sleep(Duration::from_millis(2100));

    assert!(target.join("debug/locked/lib.rlib").exists());
    assert!(trace_records(&setup, "factory.worktree.reclaimed").is_empty());
}

#[test]
fn the_sweep_deletes_one_build_folder_per_tick() {
    let (setup, target) = asleep_with_build_output("reclaim-tick");
    let link = setup.worktree(1).join("link");
    fs::create_dir_all(&link).unwrap();
    fs::write(link.join("out.o"), vec![1u8; 1 << 10]).unwrap();

    setup.disk(30);
    let deadline = Instant::now() + Duration::from_secs(20);
    while trace_records(&setup, "factory.worktree.reclaimed").len() < 2 {
        assert!(Instant::now() < deadline, "two reclaims");
        std::thread::sleep(Duration::from_millis(100));
    }

    assert!(!target.exists() && !link.exists());
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    let gap: f64 = db
        .query_row(
            "SELECT (julianday(max(time)) - julianday(min(time))) * 86400 FROM trace
             WHERE type = 'factory.worktree.reclaimed'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let log = fs::read_to_string(setup.dir.join("daemon.log")).unwrap_or_default();
    assert!(
        gap >= 0.5,
        "the second folder waits for the next tick: {gap}s\n{:?}\n{log}",
        trace_records(&setup, "factory.worktree.reclaimed")
    );
}

#[test]
fn a_retirement_waits_for_the_reclaim_to_take_the_build_output() {
    let (mut setup, target) = asleep_with_build_output("reclaim-retire");
    // Ignored, so it does not itself keep the worktree from retiring.
    let exclude = setup.git(
        &setup.worktree(1),
        &[
            "rev-parse",
            "--path-format=absolute",
            "--git-path",
            "info/exclude",
        ],
    );
    fs::write(exclude.trim(), "target\n").unwrap();

    // A disk that drops between the two readings of one tick would retire without a reclaim.
    setup.crash();
    setup.disk(10);
    setup.start();
    setup.removed(1);

    assert!(!target.exists());
    assert_eq!(trace_records(&setup, "factory.worktree.reclaimed").len(), 1);
}

#[test]
fn a_live_run_keeps_its_build_output_until_it_ends() {
    let mut setup = Setup::new("reclaim-live");
    setup.recipes(BUILD);
    setup.hold("hold-stop");
    setup.calls(&[result("passed")]);
    setup.publish(&requested(42));
    setup.disk(30);
    setup.start();
    setup.until("runs", |rows| rows.len() == 1);
    let target = build_output(&setup);

    std::thread::sleep(Duration::from_millis(2100));
    assert!(target.exists());

    setup.release("hold-stop");
    until_record(&setup, "factory.worktree.reclaimed");
    assert!(!target.exists());
}

#[test]
fn a_held_memory_grant_keeps_its_task_build_output_after_the_run_sleeps() {
    let mut setup = Setup::new("reclaim-grant");
    setup.recipes(BUILD);
    setup.hold("hold-stop");
    setup.calls(&[wait(on_pull_7("pull_request"))]);
    setup.publish(&requested(42));
    setup.start();
    let runs = setup.until("runs", |rows| rows.len() == 1);
    setup.hold("hold-g");
    let mut grant = setup.command(env!("CARGO_BIN_EXE_priory"));
    grant
        .args([
            "memory",
            "acquire",
            "--gb",
            "1",
            "--",
            "sh",
            "-c",
            &held("g"),
        ])
        .current_dir(setup.dir.join("fake"));
    let grant = setup.in_pane(&runs[0][4], &grant);
    setup.until("memory", |rows| rows.len() == 1 && rows[0][2] == "held");
    setup.release("hold-stop");
    setup.until("runs", |rows| rows[0][7] == "asleep");
    let target = build_output(&setup);
    setup.disk(30);

    std::thread::sleep(Duration::from_millis(2100));
    assert!(target.exists());

    setup.release("hold-g");
    assert!(grant.output().status.success());
    until_record(&setup, "factory.worktree.reclaimed");
    assert!(!target.exists());
}

#[test]
fn an_uncommitted_change_keeps_the_build_output() {
    let (setup, target) = asleep_with_build_output("reclaim-dirty");
    setup.commit(1, "widget.txt");
    fs::write(setup.worktree(1).join("widget.txt"), "edited\n").unwrap();

    setup.disk(30);
    std::thread::sleep(Duration::from_millis(2100));

    assert!(target.exists());
    assert!(trace_records(&setup, "factory.worktree.reclaimed").is_empty());
}
