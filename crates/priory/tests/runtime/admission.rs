use super::*;
use priory_runtime::owner;
use std::os::unix::fs::DirBuilderExt;

#[test]
fn two_tasks_that_fit_both_start_without_waiting_for_each_other() {
    let mut setup = Setup::new("two-fit");
    setup.publish(&requested(42));
    setup.publish(&requested(43));

    setup.start();

    let tasks = setup.until("tasks", |rows| with(rows, 4, "running") == 2);
    assert_eq!([&tasks[0][7], &tasks[1][7]], ["-", "-"]);
    let runs = setup.rows("runs");
    assert_eq!(with(&runs, 6, "-"), 2, "two live runs: {runs:?}");
}

#[test]
fn a_task_that_does_not_fit_waits_with_its_reason_and_starts_when_room_appears() {
    let mut setup = Setup::new("no-room");
    setup.memory(8);
    setup.publish(&requested(42));

    setup.start();

    let reason = "waits for room: 8.0 GB of memory free, needs 4.0 GB and keeps 6.4 GB free";
    setup.until("tasks", |rows| rows.len() == 1 && rows[0][7] == reason);
    assert_eq!(setup.rows("tasks")[0][4], "queued");
    assert!(setup.rows("runs").is_empty());
    setup.memory(12);
    let tasks = setup.until("tasks", |rows| rows[0][4] == "running");
    assert_eq!(tasks[0][7], "-");
}

#[test]
fn two_admissions_in_one_tick_count_each_others_declared_memory() {
    let mut setup = Setup::new("one-tick");
    setup.memory(12);
    setup.hold("hold-stop");
    setup.calls(&[result("passed")]);
    setup.publish(&requested(42));
    setup.publish(&requested(43));

    setup.start();

    let reason = "waits for room: 8.0 GB of memory free, needs 4.0 GB and keeps 6.4 GB free";
    setup.until("tasks", |rows| rows.len() == 2 && rows[1][7] == reason);
    // The first run's promise outlives its SessionStart: it holds until the run ends.
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);
    std::thread::sleep(Duration::from_millis(1500));
    let tasks = setup.rows("tasks");
    assert_eq!([&tasks[0][4], &tasks[1][4]], ["running", "queued"]);
    assert_eq!(setup.rows("runs").len(), 1);
    setup.release("hold-stop");
    setup.until("tasks", |rows| {
        rows[0][4] == "done" && rows[1][4] == "running"
    });
}

#[test]
fn a_run_that_uses_its_promised_memory_does_not_count_it_twice() {
    let mut setup = Setup::new("promise-use");
    setup.memory(12);
    setup.hold("hold-stop");
    setup.calls(&[result("passed")]);
    setup.publish(&requested(42));
    setup.publish(&requested(43));

    setup.start();

    // With no scope, the first run keeps its whole 4 GB promise, so the second waits.
    let reason = "waits for room: 8.0 GB of memory free, needs 4.0 GB and keeps 6.4 GB free";
    setup.until("tasks", |rows| rows.len() == 2 && rows[1][7] == reason);
    // The first task's worktree is made on a thread, and its start counts meanwhile: wait for its
    // run's pane to take the prompt.
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);
    let runs = setup.rows("runs");
    assert_eq!(runs.len(), 1);
    // File cache is free memory already, so 8 GB of it in the scope frees no promise.
    scoped(&setup, &runs[0][3], 0);
    std::thread::sleep(Duration::from_millis(1500));
    // The sweep fetches the first run's repository, and a fetch wait comes before the room check.
    let tasks = setup.until("tasks", |rows| !rows[1][7].starts_with("waits to fetch "));
    assert_eq!([&tasks[1][4], &tasks[1][7]], ["queued", reason]);
    // Its scope now holds 4 GB of its own, which the 12 GB measured free already leaves out.
    scoped(&setup, &runs[0][3], 4);

    let tasks = setup.until("tasks", |rows| rows[1][4] == "running");
    assert_eq!(tasks[0][4], "running");
    setup.release("hold-stop");
}

#[test]
fn teardown_kills_a_tmux_server_that_a_late_child_starts() {
    let setup = Setup::new("teardown-late-tmux");
    // As a daemon's child in its own process group, still starting a session when the test ends.
    // Its own socket name: past the teardown tmux falls back to /tmp, where a daemon's server listens.
    let late_tmux = format!(
        "sleep 0.5; tmux -L priory-late-{} new-session -d sleep 100",
        std::process::id()
    );
    let mut late = setup
        .command("sh")
        .args(["-c", &late_tmux])
        .process_group(0)
        .spawn()
        .unwrap();
    let dir = setup.tmux.path().to_owned();

    drop(setup);
    // Once the child is gone, so is any tmux client it ran: a server it started is running now.
    late.wait().unwrap();

    // With TMUX_TMPDIR gone, tmux falls back to /tmp, so look for what it inherited.
    let Some(left) = tmux_dir::inheriting(&dir) else {
        eprintln!(
            "skipped the check: this host has no /proc to find a server that outlived the test"
        );
        return;
    };
    if !left.is_empty() {
        let _ = harness::command("kill").arg("-9").args(&left).output();
    }
    assert!(
        left.is_empty(),
        "processes {left:?} outlived the test, a tmux server among them"
    );
}

/// A tmux server started in a new folder `prefix<name>` owned by `owner`, and its pid.
fn left_server(prefix: &Path, name: &str, owner: &str) -> (PathBuf, String) {
    let dir = PathBuf::from(format!("{}{name}", prefix.display()));
    fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
    fs::write(owner::owner_file(&dir), owner).unwrap();
    let tmux = |args: &[&str]| {
        harness::command("tmux")
            .env("TMUX_TMPDIR", &dir)
            .args(args)
            .output()
            .unwrap()
    };
    assert!(tmux(&["new-session", "-d", "sleep 600"]).status.success());
    let pid = tmux(&["display-message", "-p", "#{pid}"]).stdout;
    (
        dir.clone(),
        String::from_utf8(pid).unwrap().trim().to_owned(),
    )
}

#[test]
fn a_new_test_kills_the_tmux_servers_a_killed_suite_left_and_spares_a_running_ones() {
    if !Path::new("/proc/self/stat").exists() {
        eprintln!("skipped: this host has no /proc to tell a gone test from a running one");
        return;
    }
    let prefix = PathBuf::from(format!("/tmp/priory-sweep-{}-", std::process::id()));
    let mut gone = harness::command("sleep").arg("600").spawn().unwrap();
    let owner = owner::started(&gone.id().to_string()).unwrap();
    gone.kill().unwrap();
    gone.wait().unwrap();
    let (left, left_pid) = left_server(&prefix, "left", &owner);
    let running = owner::started(&std::process::id().to_string()).unwrap();
    let (kept, kept_pid) = left_server(&prefix, "kept", &running);

    tmux_dir::sweep(&prefix);

    let kept_alive = !exited(&kept_pid);
    let _ = harness::command("kill").args(["-9", &kept_pid]).output();
    let _ = fs::remove_dir_all(&kept);
    let _ = fs::remove_file(owner::owner_file(&kept));
    assert!(
        exited(&left_pid),
        "tmux server {left_pid} outlived the sweep"
    );
    assert!(!left.exists(), "{} outlived the sweep", left.display());
    assert!(
        !owner::owner_file(&left).exists(),
        "its owner file outlived the sweep"
    );
    assert!(kept_alive, "the sweep killed the server of a running test");
}

#[test]
fn a_test_that_panics_after_its_run_starts_leaves_no_tmux_server() {
    let mut server = None;
    let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut setup = Setup::new("teardown-after-panic");
        setup.publish(&requested(42));
        setup.start();
        setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);
        let pid = setup.tmux(&["display-message", "-p", "#{pid}"]);
        let pid = String::from_utf8(pid.stdout).unwrap().trim().to_owned();
        server = Some((socket(&setup), pid));
        panic!("the test fails while its agent runs");
    }));

    assert!(caught.is_err());
    let (socket, pid) = server.expect("the run never got a tmux session");
    if Path::new("/proc/self/stat").exists() {
        assert!(exited(&pid), "tmux server {pid} outlived its test");
    } else {
        eprintln!("skipped the pid check: this host has no /proc to tell whether {pid} lives");
    }
    let listed = harness::command("tmux")
        .args(["-S", &socket, "list-sessions"])
        .output()
        .unwrap();
    assert!(!listed.status.success(), "a tmux server outlived its test");
    assert!(
        !Path::new(&socket).parent().unwrap().exists(),
        "the socket directory outlived its test"
    );
}

#[test]
fn high_load_or_low_disk_holds_admission() {
    let mut setup = Setup::new("load-disk");
    setup.load(f64::NAN);
    setup.publish(&requested(42));

    setup.start();

    setup.until("tasks", |rows| {
        rows.len() == 1 && rows[0][7].starts_with("waits for room: cannot measure it: no load in ")
    });
    setup.load(100_000.0);

    setup.until("tasks", |rows| {
        rows.len() == 1 && rows[0][7].starts_with("waits for room: load 100000.00 on ")
    });
    setup.disk(10);
    setup.load(0.0);
    let reason = "waits for room: 10.0 GB of disk free, keeps 20.0 GB free";
    setup.until("tasks", |rows| rows[0][7] == reason);
    assert_eq!(setup.rows("tasks")[0][4], "queued");
    assert!(setup.rows("runs").is_empty());
    setup.disk(100);
    setup.until("tasks", |rows| rows[0][4] == "running");
}

#[test]
fn the_desk_has_a_stall_row_while_the_head_waits_for_room_and_drops_it_when_room_returns() {
    let mut setup = Setup::new("stall-banner");
    setup.disk(10);
    setup.publish(&requested(42));

    setup.start();

    let stall = setup.until_stall(|stall| stall.is_some()).unwrap();
    let (since, what) = &stall;
    assert!(since.ends_with('Z') && since.len() == 20, "{stall:?}");
    assert_eq!(what, "short of disk by 10.0 GB; task 1 waits for room");
    assert_eq!(setup.banner(), None, "no stall line before the rows");
    // The stall's start survives a restart.
    setup.crash();
    setup.start();
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(setup.stall(), Some(stall));
    setup.disk(100);
    setup.until("tasks", |rows| rows[0][4] == "running");
    assert_eq!(setup.until_stall(|stall| stall.is_none()), None);
}
