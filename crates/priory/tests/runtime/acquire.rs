use super::*;

#[test]
fn a_gated_command_runs_and_its_exit_code_passes_through() {
    let mut setup = Setup::new("gate-exit");
    setup.start();
    listening(&setup);

    let done = acquire(&setup, "8", "echo built; exit 7")
        .wait_with_output()
        .unwrap();

    assert_eq!(
        done.status.code(),
        Some(7),
        "stderr: {}",
        String::from_utf8_lossy(&done.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&done.stdout), "built\n");
    assert!(setup.rows("memory").is_empty());
}

/// Starts `priory memory acquire --gb 1 -- <command>` in the test's `fake` directory, with `PATH`.
fn acquire_on(setup: &Setup, path: &std::ffi::OsStr, command: &[&str]) -> Command {
    let mut acquire = setup.command(env!("CARGO_BIN_EXE_priory"));
    acquire
        .args(["memory", "acquire", "--gb", "1", "--"])
        .args(command)
        .current_dir(setup.dir.join("fake"))
        .env("PATH", path);
    acquire
}

#[test]
fn a_gated_command_finds_a_tool_only_on_acquires_path() {
    use std::os::unix::fs::PermissionsExt;
    let mut setup = Setup::new("gate-path");
    setup.start();
    listening(&setup);
    let tools = setup.dir.join("tools");
    fs::create_dir_all(&tools).unwrap();
    let tool = tools.join("only-here");
    fs::write(&tool, "#!/bin/sh\necho ran-only-here\nexit 5\n").unwrap();
    fs::set_permissions(&tool, fs::Permissions::from_mode(0o755)).unwrap();
    let path = std::env::join_paths(
        std::iter::once(tools).chain(std::env::split_paths(&std::env::var_os("PATH").unwrap())),
    )
    .unwrap();

    let done = acquire_on(&setup, &path, &["only-here"]).output().unwrap();

    assert_eq!(
        done.status.code(),
        Some(5),
        "stderr: {}",
        String::from_utf8_lossy(&done.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&done.stdout), "ran-only-here\n");
}

#[test]
fn a_gated_command_sees_a_variable_set_only_on_acquire() {
    let mut setup = Setup::new("gate-env");
    setup.start();
    listening(&setup);

    let done = acquire_on(
        &setup,
        &std::env::var_os("PATH").unwrap(),
        &["sh", "-c", "echo \"$GATE_PROBE\""],
    )
    .env("GATE_PROBE", "from-the-run")
    .output()
    .unwrap();

    assert!(
        done.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&done.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&done.stdout), "from-the-run\n");
}

#[test]
fn a_gated_tool_missing_from_path_exits_127_naming_the_path_and_takes_no_grant() {
    let mut setup = Setup::new("gate-missing");
    setup.start();
    listening(&setup);
    let path = format!("{}:/usr/bin:/bin", setup.dir.join("tools").display());

    let done = acquire_on(&setup, path.as_ref(), &["no-such-tool", "run"])
        .output()
        .unwrap();

    let said = String::from_utf8_lossy(&done.stderr);
    assert_eq!(done.status.code(), Some(127), "stderr: {said}");
    assert!(
        said.contains(&format!("no-such-tool is not on PATH ({path})")),
        "stderr: {said}"
    );
    assert!(!said.contains("grant"), "stderr: {said}");
    assert!(setup.rows("memory").is_empty());
}

#[test]
fn an_acquire_without_gb_reserves_10_gb() {
    let mut setup = Setup::new("gate-default");
    setup.start();
    listening(&setup);
    setup.hold("hold-a");

    let mut command = setup
        .command(env!("CARGO_BIN_EXE_priory"))
        .args(["memory", "acquire", "--", "sh", "-c", &held("a")])
        .current_dir(setup.dir.join("fake"))
        .spawn()
        .unwrap();

    let rows = setup.until("memory", |rows| rows.len() == 1 && rows[0][2] == "held");
    assert_eq!(rows[0][3], "10.0");
    setup.release("hold-a");
    assert!(command.wait().unwrap().success());
}

#[test]
fn acquires_that_do_not_fit_together_run_one_after_the_other_in_fifo_order() {
    let mut setup = Setup::new("gate-fifo");
    setup.start();
    listening(&setup);
    setup.hold("hold-a");
    setup.hold("hold-b");

    let a = acquire(&setup, "40", &held("a"));
    setup.until("memory", |rows| rows.len() == 1 && rows[0][2] == "held");
    let b = acquire(&setup, "40", &held("b"));
    setup.until("memory", |rows| rows.len() == 2);
    // 10 GB fits beside a, but waits behind b.
    let c = acquire(&setup, "10", &held("c"));
    setup.until("memory", |rows| rows.len() == 3);
    std::thread::sleep(Duration::from_millis(1000));

    let rows: Vec<_> = setup
        .rows("memory")
        .into_iter()
        .map(|row| [row[2].clone(), row[3].clone(), row[4].clone()])
        .collect();
    assert_eq!(
        rows,
        [
            [
                "held".to_owned(),
                "40.0".to_owned(),
                format!("sh -c {}", held("a"))
            ],
            [
                "waiting".to_owned(),
                "40.0".to_owned(),
                format!("sh -c {}", held("b"))
            ],
            [
                "waiting".to_owned(),
                "10.0".to_owned(),
                format!("sh -c {}", held("c"))
            ],
        ]
    );
    assert_eq!(order(&setup), ["start-a"]);
    let desk: Vec<_> = setup
        .rows("desk")
        .into_iter()
        .filter(|row| row[1] == "memory")
        .map(|row| {
            let (what, holder) = row[5].split_once("; grant ").unwrap();
            assert!(holder.starts_with("1 holds 40.0 GB for "), "{holder}");
            [row[3].clone(), what.to_owned()]
        })
        .collect();
    assert_eq!(
        desk,
        [
            [
                "-".to_owned(),
                format!("waits for 40.0 GB: sh -c {}", held("b"))
            ],
            [
                "-".to_owned(),
                format!("waits for 10.0 GB: sh -c {}", held("c"))
            ],
        ]
    );
    setup.release("hold-a");
    assert!(a.wait_with_output().unwrap().status.success());
    setup.until("memory", |rows| rows.iter().all(|row| row[2] == "held"));
    setup.release("hold-b");
    assert!(b.wait_with_output().unwrap().status.success());
    assert!(c.wait_with_output().unwrap().status.success());
    let order = order(&setup);
    let at = |line: &str| order.iter().position(|logged| logged == line).unwrap();
    assert_eq!(&order[..2], ["start-a", "end-a"]);
    assert!(at("start-b") > at("end-a") && at("start-c") > at("end-a"));
    assert!(setup.rows("memory").is_empty());
}

#[test]
fn a_grant_is_released_when_its_command_fails_or_is_killed_or_its_holder_dies() {
    let mut setup = Setup::new("gate-release");
    setup.start();
    listening(&setup);

    let failed = acquire(&setup, "40", "exit 1").wait_with_output().unwrap();
    let daemon = || fs::read_to_string(setup.dir.join("daemon.log")).unwrap_or_default();
    assert_eq!(
        failed.status.code(),
        Some(1),
        "{failed:?}\ndaemon: {}",
        daemon()
    );
    assert!(setup.rows("memory").is_empty());
    let killed = acquire(&setup, "40", "kill -9 $$")
        .wait_with_output()
        .unwrap();
    assert_eq!(
        killed.status.code(),
        Some(137),
        "{killed:?}\ndaemon: {}",
        daemon()
    );
    assert!(setup.rows("memory").is_empty());

    setup.hold("hold-orphan");
    let mut holder = acquire(&setup, "40", &held("orphan"));
    setup.written("fake/order");
    // The grant follows the command only once the daemon took its pid: killing the holder before
    // that releases the grant.
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let pid = rusqlite::Connection::open(setup.dir.join("priory.db"))
            .and_then(|db| db.query_row("SELECT pid FROM grants", [], |row| row.get::<_, u32>(0)));
        if pid.as_ref().is_ok_and(|pid| *pid != holder.id()) {
            break;
        }
        assert!(Instant::now() < deadline, "the grant never moved: {pid:?}");
        std::thread::sleep(Duration::from_millis(50));
    }
    holder.kill().unwrap();
    holder.wait().unwrap();
    // The orphaned command still runs, so its grant still holds.
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(setup.rows("memory")[0][2], "held");
    setup.release("hold-orphan");
    setup.until("memory", |rows| rows.is_empty());
    let next = acquire(&setup, "40", "exit 0").wait_with_output().unwrap();

    assert!(
        next.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&next.stderr)
    );
    assert!(setup.rows("memory").is_empty());
}

fn withholding_handoffs(setup: &Setup) -> (PathBuf, std::sync::mpsc::Receiver<()>) {
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::{UnixListener, UnixStream};
    let home = setup.dir.join("proxy");
    fs::create_dir_all(&home).unwrap();
    let proxy = priory_runtime::runtime::socket_in(Some(setup.tmux.path()), &home);
    fs::create_dir_all(proxy.parent().unwrap()).unwrap();
    let listener = UnixListener::bind(proxy).unwrap();
    let real = setup.socket();
    let (sender, handoffs) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for client in listener.incoming().flatten() {
            let (real, sender) = (real.clone(), sender.clone());
            std::thread::spawn(move || {
                let mut line = String::new();
                let mut reader = BufReader::new(&client);
                if reader.read_line(&mut line).unwrap_or(0) == 0 {
                    return;
                }
                if inner(&line).contains("\"memory\":\"run\"") {
                    sender.send(()).unwrap();
                    // Held until the client goes.
                    let _ = reader.read_line(&mut String::new());
                    return;
                }
                let mut daemon = UnixStream::connect(real).unwrap();
                daemon.write_all(line.as_bytes()).unwrap();
                let mut reply = String::new();
                BufReader::new(&daemon).read_line(&mut reply).unwrap();
                (&client).write_all(reply.as_bytes()).unwrap();
            });
        }
    });
    (home, handoffs)
}

#[test]
fn a_holder_killed_before_the_daemon_takes_the_command_leaves_no_command_running_without_a_grant() {
    let mut setup = Setup::new("gate-window");
    setup.start();
    listening(&setup);
    setup.hold("hold-a");
    let (home, handoffs) = withholding_handoffs(&setup);
    let mut holder = setup
        .command(env!("CARGO_BIN_EXE_priory"))
        .env("PRIORY_HOME", &home)
        .args([
            "memory",
            "acquire",
            "--gb",
            "8",
            "--",
            "sh",
            "-c",
            &held("a"),
        ])
        .current_dir(setup.dir.join("fake"))
        .spawn()
        .unwrap();
    // The command is spawned and the daemon has not taken its pid: the window.
    handoffs.recv_timeout(Duration::from_secs(60)).unwrap();
    holder.kill().unwrap();
    holder.wait().unwrap();

    let grants = || {
        rusqlite::Connection::open(setup.dir.join("priory.db"))
            .and_then(|db| {
                db.query_row("SELECT count(*) FROM grants", [], |row| {
                    row.get::<_, i64>(0)
                })
            })
            .unwrap()
    };
    let deadline = Instant::now() + Duration::from_secs(60);
    while grants() != 0 {
        assert!(Instant::now() < deadline, "the grant leaked");
        std::thread::sleep(Duration::from_millis(50));
    }
    std::thread::sleep(Duration::from_millis(500));
    let started = order(&setup);
    setup.release("hold-a");
    assert!(
        started.is_empty(),
        "the command ran with no grant behind it: {started:?}"
    );
}

#[test]
fn without_a_daemon_the_command_fails_fast_and_never_runs() {
    let setup = Setup::new("gate-no-daemon");
    let start = Instant::now();

    let done = acquire(&setup, "1", "echo ran > ran")
        .wait_with_output()
        .unwrap();

    assert_eq!(done.status.code(), Some(125));
    assert!(start.elapsed() < Duration::from_secs(2));
    let stderr = String::from_utf8_lossy(&done.stderr);
    assert!(
        stderr.contains("no priory daemon listens") && stderr.contains("the command did not run"),
        "{stderr}"
    );
    assert!(!setup.dir.join("fake/ran").exists());
}

#[test]
fn a_gated_command_runs_once_after_the_daemon_drops_any_message() {
    for (name, replies, messages) in [
        (
            "gate-dropped-poll",
            &[
                Some("7 waiting"),
                None,
                Some("7 held"),
                Some("7 held"),
                Some("7 released"),
            ][..],
            ["acquire", "poll", "poll", "run", "release"],
        ),
        (
            "gate-dropped-acquire",
            &[
                None,
                Some("7 waiting"),
                Some("7 held"),
                Some("7 held"),
                Some("7 released"),
            ],
            ["acquire", "acquire", "poll", "run", "release"],
        ),
        (
            "gate-dropped-run",
            &[
                Some("7 held"),
                None,
                None,
                Some("7 held"),
                Some("7 released"),
            ],
            ["acquire", "run", "run", "run", "release"],
        ),
    ] {
        let setup = Setup::new(name);
        let daemon = scripted(&setup, replies);

        let done = acquire(&setup, "8", "echo ran").wait_with_output().unwrap();

        assert_eq!(
            done.status.code(),
            Some(0),
            "{name}: {}",
            String::from_utf8_lossy(&done.stderr)
        );
        assert_eq!(String::from_utf8_lossy(&done.stdout), "ran\n");
        // The call sends a dropped message again by itself, with the same call id.
        let stderr = String::from_utf8_lossy(&done.stderr);
        assert!(!stderr.contains("the daemon closed"), "{name}: {stderr}");
        let expected = messages.map(|message| {
            let grant = if message == "acquire" {
                json!(null)
            } else {
                json!(7)
            };
            [json!(message), grant]
        });
        assert_eq!(daemon.join().unwrap(), expected);
    }
}

#[test]
fn an_acquire_that_loses_the_give_up_reply_gives_up_at_the_next_poll_and_sends_no_release() {
    let setup = Setup::new("gate-dropped-give-up");
    let daemon = scripted(
        &setup,
        &[Some("7 waiting"), None, Some("7 gave up: waited 10m")],
    );

    let done = acquire(&setup, "8", "echo ran").wait_with_output().unwrap();

    let stderr = String::from_utf8_lossy(&done.stderr);
    assert_eq!(done.status.code(), Some(75), "{stderr}");
    assert_eq!(
        stderr.lines().last(),
        Some("priory memory: waited 10m; the command did not run: let CI run it")
    );
    assert!(done.stdout.is_empty());
    let sent = daemon.join().unwrap();
    assert_eq!(
        sent,
        [
            [json!("acquire"), json!(null)],
            [json!("poll"), json!(7)],
            [json!("poll"), json!(7)]
        ]
    );
}

#[test]
fn an_acquire_whose_reply_a_daemon_crash_lost_keeps_asking_and_runs_its_command() {
    let setup = Setup::new("gate-crash-acquire");
    let daemon = crashes_once(
        &setup,
        Duration::from_secs(2),
        &[Some("7 held"), Some("7 held"), Some("7 released")],
    );

    let done = acquire(&setup, "8", "echo ran").wait_with_output().unwrap();

    assert_eq!(
        done.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&done.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&done.stdout), "ran\n");
    assert_eq!(
        daemon.join().unwrap(),
        [
            [json!("acquire"), json!(null)],
            [json!("acquire"), json!(null)],
            [json!("run"), json!(7)],
            [json!("release"), json!(7)],
        ]
    );
}

#[test]
fn a_stale_socket_fails_the_command_fast_and_it_never_runs() {
    let setup = Setup::new("gate-stale-socket");
    fs::create_dir_all(setup.socket().parent().unwrap()).unwrap();
    drop(std::os::unix::net::UnixListener::bind(setup.socket()).unwrap());
    let start = Instant::now();

    let done = acquire(&setup, "1", "echo ran > ran")
        .wait_with_output()
        .unwrap();

    assert_eq!(done.status.code(), Some(125));
    assert!(start.elapsed() < Duration::from_secs(10));
    assert!(!setup.dir.join("fake/ran").exists());
}

#[test]
fn an_acquire_waits_for_a_restarting_daemon_no_longer_than_its_timeout() {
    let setup = Setup::new("gate-restart-timeout");
    fs::create_dir_all(setup.socket().parent().unwrap()).unwrap();
    drop(std::os::unix::net::UnixListener::bind(setup.socket()).unwrap());
    // What a daemon's stop leaves beside its socket.
    fs::write(setup.socket().with_extension("stopping"), "").unwrap();
    let start = Instant::now();

    let done = setup
        .command(env!("CARGO_BIN_EXE_priory"))
        .args(["memory", "acquire", "--gb", "1", "--timeout", "2s", "--"])
        .args(["sh", "-c", "echo ran > ran"])
        .current_dir(setup.dir.join("fake"))
        .output()
        .unwrap();

    assert_eq!(done.status.code(), Some(125));
    assert!(
        (2..5).contains(&start.elapsed().as_secs()),
        "{:?}",
        start.elapsed()
    );
    let stderr = String::from_utf8_lossy(&done.stderr);
    assert!(
        stderr.contains("the daemon is restarting: waiting up to 2 s"),
        "{stderr}"
    );
    assert!(!setup.dir.join("fake/ran").exists());
}

#[test]
fn a_daemon_restart_keeps_a_waiting_grant_with_its_id() {
    let mut setup = Setup::new("gate-restart");
    setup.start();
    listening(&setup);
    setup.hold("hold-a");
    setup.hold("hold-b");
    let a = acquire(&setup, "40", &held("a"));
    // A grant shows held before a reads its reply, but a's command starts only after it.
    let deadline = Instant::now() + Duration::from_secs(60);
    while order(&setup).is_empty() {
        assert!(Instant::now() < deadline, "a's command never started");
        std::thread::sleep(Duration::from_millis(50));
    }
    let mut b = acquire(&setup, "40", &held("b"));
    let waiting = setup.until("memory", |rows| rows.len() == 2)[1][0].clone();
    // The grant shows before b reads its reply: a crash in between leaves b with no id to poll.
    let stderr = b.stderr.take().unwrap();
    let (sender, line) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut said = std::io::BufReader::new(stderr);
        let mut first = String::new();
        let read = std::io::BufRead::read_line(&mut said, &mut first);
        let _ = sender.send(read.map(|_| (first, said)));
    });
    let (first, mut said) = line
        .recv_timeout(Duration::from_secs(60))
        .expect("b printed no line within 60 s")
        .unwrap();
    assert!(
        first.contains(&format!("grant {waiting} waiting")),
        "{first}"
    );

    setup.crash();
    setup.start();
    once_listening(&setup, &["memory"]);
    setup.release("hold-a");

    let a = a.wait_with_output().unwrap();
    assert!(
        a.status.success(),
        "{:?}: {}",
        a.status,
        String::from_utf8_lossy(&a.stderr)
    );
    let rows = setup.until("memory", |rows| rows.len() == 1 && rows[0][2] == "held");
    assert_eq!(rows[0][0], waiting);
    setup.release("hold-b");
    let b = b.wait().unwrap();
    let mut rest = String::new();
    std::io::Read::read_to_string(&mut said, &mut rest).unwrap();
    assert!(b.success(), "stderr: {first}{rest}");
}

#[test]
fn an_acquire_that_waits_past_its_timeout_gives_up_and_leaves_no_grant() {
    let mut setup = Setup::new("gate-timeout");
    setup.start();
    listening(&setup);
    setup.hold("hold-a");
    let a = acquire(&setup, "40", &held("a"));
    setup.until("memory", |rows| rows.len() == 1 && rows[0][2] == "held");

    let late = setup
        .command(env!("CARGO_BIN_EXE_priory"))
        .args([
            "memory",
            "acquire",
            "--gb",
            "40",
            "--timeout",
            "1s",
            "--",
            "true",
        ])
        .output()
        .unwrap();
    setup.release("hold-a");

    assert_eq!(late.status.code(), Some(125));
    assert!(a.wait_with_output().unwrap().status.success());
    assert!(setup.rows("memory").is_empty());
}

/// Runs `priory memory <verb> --gb 40 <flags> -- touch ran` to its end, then ends grant 1.
fn waits_out(setup: Setup, a: Child, verb: &str, flags: &[&str]) -> (Option<i32>, String) {
    let done = setup
        .command(env!("CARGO_BIN_EXE_priory"))
        .args(["memory", verb, "--gb", "40"])
        .args(flags)
        .args(["--", "touch", "ran"])
        .current_dir(setup.dir.join("fake"))
        .output()
        .unwrap();
    setup.release("hold-a");
    assert!(a.wait_with_output().unwrap().status.success());
    assert!(!setup.dir.join("fake/ran").exists());
    assert!(setup.rows("memory").is_empty());
    let stderr = String::from_utf8(done.stderr).unwrap();
    let last = stderr.lines().last().unwrap_or_default().to_owned();
    (done.status.code(), last)
}

#[test]
fn an_acquire_that_waits_past_give_up_after_exits_75_and_says_to_run_it_on_ci() {
    let (setup, a) = gives_up("gate-give-up", "1s", "");

    let done = waits_out(setup, a, "acquire", &[]);

    let why =
        "priory memory: waited 1s for 40 GB behind 1 grant; the command did not run: let CI run it";
    assert_eq!(done, (Some(75), why.to_owned()));
}

#[test]
fn a_runner_files_give_up_after_wins_over_the_factorys() {
    let runner = "[memory]\ngive_up_after = \"1s\"\n";
    let (setup, a) = gives_up("gate-give-up-runner", "59m", runner);

    assert_eq!(waits_out(setup, a, "acquire", &[]).0, Some(75));
}

#[test]
fn a_timeout_wins_over_give_up_after() {
    let (setup, a) = gives_up("gate-give-up-timeout", "1s", "");

    let began = Instant::now();
    let done = waits_out(setup, a, "acquire", &["--timeout", "3s"]);

    assert!(began.elapsed() >= Duration::from_secs(3));
    let why = "priory memory: grant 2 still waits after 3s; the command did not run";
    assert_eq!(done, (Some(125), why.to_owned()));
}

#[test]
fn a_lease_never_gives_up() {
    let (setup, a) = gives_up("gate-give-up-lease", "1s", "");
    let lease = lease(&setup, "40", "true");
    setup.until("memory", |rows| rows.len() == 2);

    std::thread::sleep(Duration::from_secs(3));

    assert_eq!(setup.rows("memory")[1][2], "waiting");
    setup.release("hold-a");
    assert!(a.wait_with_output().unwrap().status.success());
    assert!(lease.wait_with_output().unwrap().status.success());
}

#[test]
fn a_grant_held_past_an_hour_is_flagged_while_another_waits() {
    let (setup, a) = gives_up("gate-long-hold", "59m", "");
    let held_for = |seconds: u32| {
        rusqlite::Connection::open(setup.dir.join("priory.db"))
            .unwrap()
            .execute(
                "UPDATE grants SET granted = strftime('%Y-%m-%dT%H:%M:%SZ', 'now', ?1)
                 WHERE id = 1",
                [format!("-{seconds} seconds")],
            )
            .unwrap();
    };
    let flags = || -> Vec<_> {
        let rows = setup.rows("memory");
        rows.iter()
            .map(|row| [row[0].clone(), row[7].clone()])
            .collect()
    };
    let held_command = format!("sh -c {}", held("a"));
    let memory = || -> Vec<_> {
        let rows = setup.rows("desk").into_iter();
        rows.filter(|row| row[1] == "memory")
            .map(|row| row[5].clone())
            .collect()
    };
    held_for(6690);
    assert_eq!(flags(), [["1", "-"]]);
    assert!(memory().is_empty());

    let mut b = acquire(&setup, "40", "true");
    setup.until("memory", |rows| rows.len() == 2);

    assert_eq!(flags(), [["1", "long"], ["2", "-"]]);
    assert_eq!(setup.rows("memory")[0][5], "1h 51m");
    assert_eq!(
        memory(),
        [
            format!("holds 40.0 GB for 1h 51m while 1 grant waits: {held_command}"),
            "waits for 40.0 GB: sh -c true; grant 1 holds 40.0 GB for 1h 51m".to_owned(),
        ]
    );
    held_for(1800);
    assert_eq!(flags(), [["1", "-"], ["2", "-"]]);
    assert_eq!(
        memory(),
        ["waits for 40.0 GB: sh -c true; grant 1 holds 40.0 GB for 30m"]
    );

    setup.release("hold-a");
    assert!(a.wait_with_output().unwrap().status.success());
    assert!(b.wait().unwrap().success());
}

#[test]
fn a_lease_holds_its_grant_while_its_command_runs_and_releases_it_when_the_command_exits() {
    let mut setup = Setup::new("lease-exit");
    setup.start();
    listening(&setup);
    setup.hold("hold-a");

    let server = lease(&setup, "40", &held("a"));

    let rows = setup.until("memory", |rows| rows.len() == 1 && rows[0][2] == "held");
    assert_eq!(
        [&rows[0][3], &rows[0][4], &rows[0][6]],
        [
            "40.0",
            &format!("sh -c {}", held("a")),
            &server.id().to_string()
        ]
    );
    let late = setup
        .command(env!("CARGO_BIN_EXE_priory"))
        .args([
            "memory",
            "acquire",
            "--gb",
            "40",
            "--timeout",
            "1s",
            "--",
            "true",
        ])
        .output()
        .unwrap();
    assert_eq!(late.status.code(), Some(125));
    setup.release("hold-a");
    let done = server.wait_with_output().unwrap();
    assert!(
        done.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&done.stderr)
    );
    assert!(setup.rows("memory").is_empty());
}

#[test]
fn terminating_a_lease_stops_its_command_and_releases_its_grant() {
    let mut setup = Setup::new("lease-kill");
    setup.start();
    listening(&setup);
    setup.hold("hold-a");
    let mut server = lease(&setup, "40", &format!("echo $$ > pid; {}", held("a")));
    setup.until("memory", |rows| rows.len() == 1 && rows[0][2] == "held");
    setup.written("fake/order");
    let pid = fs::read_to_string(setup.dir.join("fake/pid")).unwrap();

    let terminated = harness::command("kill")
        .args(["-TERM", &server.id().to_string()])
        .status()
        .unwrap();
    assert!(terminated.success());
    // Not wait_with_output: a command that outlives its lease would hold the pipes open.
    server.wait().unwrap();

    setup.until("memory", |rows| rows.is_empty());
    // The command waits on hold-a, so only a stop ends it while the file stays.
    let deadline = Instant::now() + Duration::from_secs(5);
    while Path::new(&format!("/proc/{}", pid.trim())).exists() {
        assert!(Instant::now() < deadline, "the leased command still runs");
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(order(&setup), ["start-a"]);
}

#[test]
fn a_lease_stops_what_its_command_leaves_behind() {
    let mut setup = Setup::new("lease-leftover");
    setup.start();
    listening(&setup);

    let done = lease(&setup, "1", "sleep 30 & echo $! > pid")
        .wait()
        .unwrap();

    assert!(done.success());
    let pid = fs::read_to_string(setup.dir.join("fake/pid")).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while Path::new(&format!("/proc/{}", pid.trim())).exists() {
        assert!(Instant::now() < deadline, "the leftover process still runs");
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(setup.rows("memory").is_empty());
}

#[test]
fn a_lease_without_room_within_its_timeout_exits_125_and_never_runs_its_command() {
    let mut setup = Setup::new("lease-timeout");
    setup.start();
    listening(&setup);
    setup.hold("hold-a");
    let a = acquire(&setup, "40", &held("a"));
    setup.until("memory", |rows| rows.len() == 1 && rows[0][2] == "held");

    let late = setup
        .command(env!("CARGO_BIN_EXE_priory"))
        .args([
            "memory",
            "lease",
            "--gb",
            "40",
            "--timeout",
            "1s",
            "--",
            "sh",
            "-c",
            "echo ran > ran",
        ])
        .current_dir(setup.dir.join("fake"))
        .output()
        .unwrap();
    setup.release("hold-a");

    assert_eq!(late.status.code(), Some(125));
    assert!(!setup.dir.join("fake/ran").exists());
    assert!(a.wait_with_output().unwrap().status.success());
    assert!(setup.rows("memory").is_empty());
}

#[test]
fn a_run_waits_for_room_while_a_grant_holds_memory() {
    let mut setup = Setup::new("gate-run");
    setup.start();
    listening(&setup);
    setup.hold("hold-a");
    let a = acquire(&setup, "50", &held("a"));
    setup.until("memory", |rows| rows.len() == 1 && rows[0][2] == "held");

    setup.publish(&requested(42));

    let reason = "waits for room: 10.0 GB of memory free, needs 4.0 GB and keeps 6.4 GB free";
    setup.until("tasks", |rows| rows.len() == 1 && rows[0][7] == reason);
    assert!(setup.rows("runs").is_empty());
    setup.release("hold-a");
    assert!(a.wait_with_output().unwrap().status.success());
    setup.until("tasks", |rows| rows[0][4] == "running");
}

#[test]
fn a_grant_inside_a_run_does_not_wait_for_that_run_own_promise() {
    let mut setup = Setup::new("gate-own-run");
    setup.memory(20);
    setup.hold("hold-stop");
    setup.calls(&[result("passed")]);
    setup.publish(&requested(42));
    setup.start();
    let runs = setup.until("runs", |rows| rows.len() == 1);
    let session = runs[0][4].clone();

    // 20 GB free keeps 6.4 GB: 12 GB fits only without the run's own 4 GB promise.
    let mut gated = setup.command(env!("CARGO_BIN_EXE_priory"));
    gated.args([
        "memory",
        "acquire",
        "--gb",
        "12",
        "--timeout",
        "2s",
        "--",
        "true",
    ]);
    // In a pane of the daemon's tmux server, as the run's own process.
    let inside = setup.in_pane(&session, &gated).output();
    let outside = gated.output().unwrap();
    // A process outside the tmux server that claims the run's session owns no grant.
    let claimed = gated.env("PRIORY_SESSION", &session).output().unwrap();
    setup.release("hold-stop");

    assert!(
        inside.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&inside.stderr)
    );
    assert!(
        setup.rows("memory").is_empty(),
        "the run released its grant"
    );
    assert_eq!(outside.status.code(), Some(125));
    let stderr = String::from_utf8_lossy(&claimed.stderr);
    assert!(
        !claimed.status.success()
            && stderr.contains("sets PRIORY_SESSION outside a pane of the daemon's tmux server"),
        "{stderr}"
    );
}

/// A socket in front of the daemon's that forwards every line and records how long the daemon
/// took to reply to each poll.
fn timing_polls(setup: &Setup) -> (PathBuf, std::sync::Arc<std::sync::Mutex<Vec<Duration>>>) {
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::{UnixListener, UnixStream};
    let home = setup.dir.join("timed");
    fs::create_dir_all(&home).unwrap();
    let proxy = priory_runtime::runtime::socket_in(Some(setup.tmux.path()), &home);
    fs::create_dir_all(proxy.parent().unwrap()).unwrap();
    let listener = UnixListener::bind(proxy).unwrap();
    let real = setup.socket();
    let polls = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let timed = polls.clone();
    std::thread::spawn(move || {
        for client in listener.incoming().flatten() {
            let (real, timed) = (real.clone(), timed.clone());
            std::thread::spawn(move || {
                let mut line = String::new();
                if BufReader::new(&client).read_line(&mut line).unwrap_or(0) == 0 {
                    return;
                }
                let at = Instant::now();
                let mut daemon = UnixStream::connect(real).unwrap();
                daemon.write_all(line.as_bytes()).unwrap();
                let mut reply = String::new();
                let _ = BufReader::new(&daemon).read_line(&mut reply);
                if inner(&line).contains("\"memory\":\"poll\"") {
                    timed.lock().unwrap().push(at.elapsed());
                }
                let _ = (&client).write_all(reply.as_bytes());
            });
        }
    });
    (home, polls)
}

#[test]
fn a_waiting_acquire_starts_at_its_grant_and_a_stop_does_not_wait_for_its_poll() {
    let mut setup = Setup::new("gate-parked");
    setup.start();
    listening(&setup);
    setup.hold("hold-a");
    setup.hold("hold-b");
    let mut a = acquire(&setup, "40", &held("a"));
    let deadline = Instant::now() + Duration::from_secs(60);
    while order(&setup).is_empty() {
        assert!(Instant::now() < deadline, "a never started");
        std::thread::sleep(Duration::from_millis(50));
    }
    let (home, polls) = timing_polls(&setup);
    let mut b = setup
        .command(env!("CARGO_BIN_EXE_priory"))
        .env("PRIORY_HOME", &home)
        .args([
            "memory",
            "acquire",
            "--gb",
            "40",
            "--",
            "sh",
            "-c",
            &held("b"),
        ])
        .current_dir(setup.dir.join("fake"))
        .spawn()
        .unwrap();
    setup.until("memory", |rows| rows.len() == 2);
    std::thread::sleep(Duration::from_secs(7));

    // The daemon keeps the poll and answers it once its 5 s are up, with no other line to wake it.
    let took = polls.lock().unwrap().clone();
    assert!(
        took.iter()
            .any(|took| (Duration::from_secs(4)..Duration::from_secs(8)).contains(took)),
        "{took:?}"
    );
    assert!(
        took.len() <= 3,
        "a poll that waits is not repeated: {took:?}"
    );

    let released = Instant::now();
    setup.release("hold-a");
    while !order(&setup).contains(&"start-b".to_owned()) {
        assert!(
            released.elapsed() < Duration::from_secs(3),
            "{:?}",
            order(&setup)
        );
        std::thread::sleep(Duration::from_millis(20));
    }

    let mut c = acquire(&setup, "40", &held("c"));
    setup.until("memory", |rows| rows.len() == 2 && rows[1][2] == "waiting");
    std::thread::sleep(Duration::from_secs(1));
    let mut daemon = setup.daemon.take().unwrap();
    let stopping = Instant::now();
    send_signal(daemon.id(), "TERM");
    daemon.wait().unwrap();
    assert!(
        stopping.elapsed() < Duration::from_secs(5),
        "a stop with a waiting poll took {:?}",
        stopping.elapsed()
    );
    let _ = c.kill();
    let _ = c.wait();
    setup.release("hold-b");
    let _ = b.kill();
    let _ = b.wait();
    let _ = a.wait();
}
