use super::*;

#[test]
fn attach_print_names_the_live_runs_tmux_socket_and_session_for_a_task_or_a_run() {
    let mut setup = Setup::new("attach-print");
    setup.publish(&requested(42));
    setup.start();
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);

    let by_task = setup.priory(&["attach", "1", "--print"]);
    let by_run = setup.priory(&["attach", "--run", "1", "--print"]);

    for printed in [by_task, by_run] {
        assert!(printed.status.success(), "{printed:?}");
        assert_eq!(
            String::from_utf8(printed.stdout).unwrap(),
            format!("tmux -S {} attach-session -t '=priory-1'\n", socket(&setup))
        );
    }
}

#[test]
fn attach_read_only_adds_tmuxs_read_only_flag() {
    let mut setup = Setup::new("attach-read-only");
    setup.publish(&requested(42));
    setup.start();
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);

    let printed = setup.priory(&["attach", "1", "--read-only", "--print"]);

    assert!(printed.status.success(), "{printed:?}");
    assert_eq!(
        String::from_utf8(printed.stdout).unwrap(),
        format!(
            "tmux -S {} attach-session -f read-only,ignore-size -t '=priory-1'\n",
            socket(&setup)
        )
    );
}

#[test]
fn attach_without_read_only_records_that_a_command_that_can_type_was_issued() {
    let mut setup = Setup::new("attach-record");
    setup.publish(&requested(42));
    setup.start();
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);

    assert!(
        setup
            .priory(&["attach", "1", "--read-only", "--print"])
            .status
            .success()
    );
    assert!(
        setup
            .priory(&["attach", "--run", "1", "--print"])
            .status
            .success()
    );
    setup.crash();
    let printed = setup.priory(&["attach", "1", "--print"]);

    assert!(printed.status.success(), "{printed:?}");
    assert_eq!(
        String::from_utf8_lossy(&printed.stderr),
        "priory attach: not recorded: no priory daemon listens; attaching anyway\n"
    );
    let issued: Vec<_> = setup
        .trace()
        .into_iter()
        .filter(|record| record["type"] == "factory.terminal.attach_issued")
        .map(|record| record["data"].clone())
        .collect();
    assert_eq!(issued.len(), 1, "{issued:?}");
    assert_eq!(
        (&issued[0]["task"], &issued[0]["run"], &issued[0]["printed"]),
        (&json!("1"), &json!("1"), &json!(true))
    );
}

#[test]
fn attach_refuses_an_ended_run_a_task_with_no_live_run_and_an_unknown_id() {
    let mut setup = Setup::new("attach-ended");
    setup.publish(&requested(42));
    setup.start();
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);
    assert!(setup.priory(&["cancel", "1"]).status.success());

    for (args, error) in [
        (&["attach", "1"][..], "task 1 is dropped, with no live run"),
        (
            &["attach", "--run", "1", "--print"],
            "run 1 ended as cancelled",
        ),
        (&["attach", "9", "--print"], "no task 9"),
        (&["attach", "--run", "9"], "no run 9"),
    ] {
        let refused = setup.priory(args);

        assert_eq!(refused.status.code(), Some(1), "{args:?}: {refused:?}");
        assert_eq!(
            String::from_utf8_lossy(&refused.stderr),
            format!("priory attach: {error}\n")
        );
    }
}

/// Task 1 asleep on its agent's ask, and its run's session.
fn asleep_on_its_ask(name: &str) -> (Setup, String) {
    asleep_on_its_ask_in(Setup::with_workflow(name, STEPS))
}

#[test]
fn attach_wakes_an_asleep_task_in_its_session_and_its_ask_stays_answerable() {
    let (setup, session) = asleep_on_its_ask("attach-wake");

    let printed = setup.priory(&["attach", "1", "--print"]);

    assert!(printed.status.success(), "{printed:?}");
    assert_eq!(
        String::from_utf8(printed.stdout).unwrap(),
        format!("tmux -S {} attach-session -t '=priory-1'\n", socket(&setup))
    );
    assert_eq!(
        String::from_utf8_lossy(&printed.stderr),
        "priory attach: waking task 1\n"
    );
    assert_eq!(setup.rows("runs")[1][4], session);
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    assert!(
        setup.typed()[1].starts_with(
            "A person attached to your session to talk with you. Wait for what they type.\n"
        ),
        "{:?}",
        setup.typed()
    );
    let answered = setup.priory(&["answer", "1", "sqlite", "--revision", "1"]);
    assert!(answered.status.success(), "{answered:?}");
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 3);
    assert_eq!(
        setup.rows("runs").len(),
        2,
        "the answer reached the woken run"
    );
}

#[test]
fn attach_read_only_wakes_no_asleep_task_and_names_the_command_that_does() {
    let (setup, _) = asleep_on_its_ask("attach-wake-read-only");

    let refused = setup.priory(&["attach", "1", "--read-only", "--print"]);

    assert_eq!(refused.status.code(), Some(1), "{refused:?}");
    assert_eq!(
        String::from_utf8_lossy(&refused.stderr),
        "priory attach: task 1 is asleep, with no live run; run priory attach 1 to wake it\n"
    );
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(setup.rows("runs").len(), 1);
}

#[test]
fn attach_refuses_a_retired_asleep_task() {
    let (setup, _) = asleep_on_its_ask("attach-wake-retired");
    rusqlite::Connection::open(setup.dir.join("priory.db"))
        .unwrap()
        .execute("UPDATE tasks SET retired = 'now' WHERE id = 1", [])
        .unwrap();

    let refused = setup.priory(&["attach", "1", "--print"]);

    assert_eq!(refused.status.code(), Some(1), "{refused:?}");
    assert_eq!(
        String::from_utf8_lossy(&refused.stderr),
        "priory attach: task 1 is asleep, with no live run\n"
    );
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(setup.rows("runs").len(), 1);
}

/// Task 1 asleep on its agent's ask, in the setup `setup`, and its run's session.
fn asleep_on_its_ask_in(mut setup: Setup) -> (Setup, String) {
    setup.calls(&[ask()]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "asleep")
    });
    let session = setup.rows("runs")[0][4].clone();
    (setup, session)
}

/// Waits until the run `priory attach` woke ended its turn on the ask, or ended.
fn woken_turn_ended(setup: &Setup) -> rusqlite::Connection {
    use rusqlite::OptionalExtension;
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    let deadline = Instant::now() + Duration::from_secs(60);
    while !db
        .query_row(
            "SELECT ended IS NOT NULL OR (idle = 1 AND EXISTS (SELECT 1 FROM asks WHERE run = 2))
             FROM runs WHERE id = 2",
            [],
            |row| row.get::<_, bool>(0),
        )
        .optional()
        .unwrap()
        .unwrap_or(false)
    {
        assert!(Instant::now() < deadline, "the woken turn never ended");
        std::thread::sleep(Duration::from_millis(100));
    }
    db
}

/// A client that can type, attached to task 1's session.
fn watcher(setup: &Setup) -> std::process::Child {
    setup
        .command("tmux")
        .args(["-C", "attach-session", "-t", "=priory-1"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap()
}

/// The open asks of task 1.
fn open_asks_of_task_1(db: &rusqlite::Connection) -> i64 {
    db.query_row(
        "SELECT count(*) FROM asks WHERE task = 1 AND answer IS NULL AND withdrawn IS NULL",
        [],
        |row| row.get(0),
    )
    .unwrap()
}

#[test]
fn a_run_attach_woke_stays_live_a_minute_after_its_last_watcher_leaves_then_sleeps_on_its_ask() {
    let (setup, _) = asleep_on_its_ask("attach-wake-watched");
    woken(&setup);
    let mut client = watcher(&setup);
    let db = woken_turn_ended(&setup);
    db.execute(
        "UPDATE runs SET signaled = '2000-01-01T00:00:00Z' WHERE id = 2",
        [],
    )
    .unwrap();
    std::thread::sleep(Duration::from_millis(2000));
    assert_eq!(setup.rows("runs")[1][7], "-", "watched, the run stays live");

    client.kill().unwrap();
    client.wait().unwrap();
    std::thread::sleep(Duration::from_millis(3000));
    assert_eq!(
        setup.rows("runs")[1][7],
        "-",
        "a watcher that left a moment ago may come back"
    );
    let aged = db
        .execute(
            "UPDATE run_watches SET watched = '2000-01-01T00:00:00Z' WHERE run = 2",
            [],
        )
        .unwrap();
    assert_eq!(aged, 1, "the daemon recorded the watcher");

    setup.until("runs", |rows| rows[1][7] == "asleep");
    assert_eq!(setup.rows("tasks")[0][4], "asleep");
    assert_eq!(open_asks_of_task_1(&db), 1);
}

#[test]
fn a_run_attach_woke_records_a_watcher_in_its_first_minute_and_stays_live_after_it_leaves() {
    let (setup, _) = asleep_on_its_ask("attach-wake-watched-early");
    woken(&setup);
    let mut client = watcher(&setup);
    let db = woken_turn_ended(&setup);
    std::thread::sleep(Duration::from_millis(2000));

    client.kill().unwrap();
    client.wait().unwrap();
    db.execute(
        "UPDATE runs SET signaled = '2000-01-01T00:00:00Z' WHERE id = 2",
        [],
    )
    .unwrap();
    std::thread::sleep(Duration::from_millis(3000));

    let watches: i64 = db
        .query_row(
            "SELECT count(*) FROM run_watches WHERE run = 2",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(watches, 1, "the daemon recorded the early watcher");
    assert_eq!(
        setup.rows("runs")[1][7],
        "-",
        "a watcher that left a moment ago may come back"
    );
}

#[test]
fn a_run_attach_woke_whose_agent_dies_sleeps_on_its_ask() {
    let (setup, _) = asleep_on_its_ask("attach-wake-crash");
    woken(&setup);
    let db = woken_turn_ended(&setup);

    assert!(
        setup
            .tmux(&["kill-session", "-t", "=priory-1"])
            .status
            .success()
    );

    setup.until("runs", |rows| rows[1][7] != "-");
    assert_eq!(setup.rows("runs")[1][7], "asleep");
    assert_eq!(setup.rows("tasks")[0][4], "asleep");
    assert_eq!(open_asks_of_task_1(&db), 1);
}

#[test]
fn a_hold_now_stops_a_run_attach_woke_while_a_person_watches_it() {
    let (setup, _) = asleep_on_its_ask("attach-wake-hold");
    woken(&setup);
    let mut client = watcher(&setup);
    woken_turn_ended(&setup);

    let held = setup.priory(&["hold", "1", "--reason", "later", "--now"]);

    assert!(held.status.success(), "{held:?}");
    setup.until("runs", |rows| rows[1][7] != "-");
    let deadline = Instant::now() + Duration::from_secs(60);
    while setup
        .tmux(&["has-session", "-t", "=priory-1"])
        .status
        .success()
    {
        assert!(Instant::now() < deadline, "the held run's session lives on");
        std::thread::sleep(Duration::from_millis(100));
    }
    client.kill().unwrap();
    client.wait().unwrap();
}

#[test]
fn a_shared_session_run_attach_woke_stays_live_at_its_turn_end() {
    let setup = Setup::with_workflow("attach-wake-shared", STEPS);
    fs::write(setup.dir.join("factory/agents/implementer/agent.md"), LEAD).unwrap();
    let (setup, _) = asleep_on_its_ask_in(setup);

    woken(&setup);
    woken_turn_ended(&setup);
    std::thread::sleep(Duration::from_millis(2000));

    assert!(
        setup.typed()[1].starts_with("This is task 1 "),
        "{:?}",
        setup.typed()
    );
    assert_eq!(setup.rows("runs")[1][7], "-", "the woken run stays live");
}

#[test]
fn attach_refuses_a_same_named_session_on_another_tmux_server_that_runs_no_priory_agent() {
    let mut setup = Setup::new("attach-other-server");
    setup.publish(&requested(42));
    setup.start();
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);
    let other = TmuxDir::new(&setup.dir.join("other-tmux"));
    let started = setup
        .command("tmux")
        .env("TMUX_TMPDIR", other.path())
        .args(["new-session", "-d", "-s", "priory-1"])
        .status()
        .unwrap();
    assert!(started.success());

    let refused = setup
        .command(env!("CARGO_BIN_EXE_priory"))
        .env("TMUX_TMPDIR", other.path())
        .args(["attach", "1", "--print"])
        .output()
        .unwrap();

    assert_eq!(refused.status.code(), Some(1), "{refused:?}");
    assert_eq!(
        String::from_utf8_lossy(&refused.stderr),
        "priory attach: tmux session priory-1 on this tmux server runs no live pane of run 1's agent; \
         run attach with the daemon's TMUX and TMUX_TMPDIR\n"
    );
}

/// A factory whose `[runs] attach` command writes its arguments and ids to `attached`, then exits
/// with `exit`. The review step, after implement, sets `attach = true`; with `flagged`, implement
/// does too.
fn attaching(name: &str, flagged: bool, exit: u8) -> Setup {
    let mut workflow = WORKFLOW.replace("passed = \"done\"", "passed = \"review\"")
        + "\n[[steps]]\nid = \"review\"\ndecides = \"model\"\nagent = \"reviewer\"\n\
           prompt = \"Review the change.\"\nattach = true\neffect = \"reversible\"\n\
           next = { passed = \"done\", failed = \"stop\" }\n";
    if flagged {
        workflow = workflow.replace(
            "prompt = \"Implement the issue.\"\n",
            "prompt = \"Implement the issue.\"\nattach = true\n",
        );
    }
    let setup = Setup::with_workflow(name, &workflow);
    let factory = setup.dir.join("factory");
    fs::write(
        factory.join("factory.toml"),
        "name = \"demo\"\n[runs]\nattach = \"bin/attach\"\n",
    )
    .unwrap();
    fs::create_dir_all(factory.join("bin")).unwrap();
    let script = factory.join("bin/attach");
    fs::write(
        &script,
        format!(
            "#!/bin/sh\necho \"$1 $2 $PRIORY_TASK $PRIORY_RUN $PRIORY_TMUX $PRIORY_EXE\" >> attached\n\
             echo 'hc: no such space' >&2\nexit {exit}\n"
        ),
    )
    .unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    setup
}

/// The line the attach command writes for run `run` of task 1.
fn attach_line(run: i64) -> String {
    format!("1 {run} 1 {run} priory-1 {}", env!("CARGO_BIN_EXE_priory"))
}

#[test]
fn attach_runs_the_command_once_with_the_task_and_run_when_a_flagged_steps_run_starts() {
    let mut setup = attaching("attach-flagged", true, 0);
    setup.calls(&[result("passed")]);
    setup.publish(&requested(42));
    setup.start();

    // The review step's line comes after any second line of the implement step's run.
    assert_eq!(attached(&setup, &[1, 2]), [attach_line(1), attach_line(2)]);
    assert!(traced(&setup, "factory.run.attach_failed").is_empty());
}

#[test]
fn attach_runs_nothing_for_a_step_without_attach() {
    let mut setup = attaching("attach-unflagged", false, 0);
    setup.calls(&[result("passed")]);
    setup.publish(&requested(42));
    setup.start();

    assert_eq!(attached(&setup, &[2]), [attach_line(2)]);
}

#[test]
fn attach_runs_the_command_of_a_relative_factory_folder() {
    let mut setup = attaching("attach-relative", true, 0);
    setup.publish(&requested(42));
    let exe = Path::new(env!("CARGO_BIN_EXE_priory"));

    setup.start_on(exe, &[], Path::new("factory"));

    assert_eq!(attached(&setup, &[1]), [attach_line(1)]);
}

#[test]
fn a_failing_attach_command_leaves_the_run_running_and_records_why() {
    let mut setup = attaching("attach-failing", true, 3);
    setup.publish(&requested(42));
    setup.start();

    let record = until_traced(&setup, "factory.run.attach_failed");

    assert_eq!(
        [
            &record["data"]["task"],
            &record["data"]["run"],
            &record["data"]["step"],
            &record["data"]["reason"],
            &record["data"]["output"],
        ],
        ["1", "1", "implement", "exit 3", "hc: no such space"]
    );
    assert_eq!(setup.rows("tasks")[0][4], "running");
    assert_eq!(setup.rows("runs")[0][7], "-");
}

/// Whether a read-only client is attached to task 1's tmux session.
fn watched_read_only(setup: &Setup) -> bool {
    let clients = setup.tmux(&["list-clients", "-F", "#{session_name} #{client_readonly}"]);
    String::from_utf8_lossy(&clients.stdout)
        .lines()
        .any(|line| line == "priory-1 1")
}

/// Waits up to 30 seconds for `done`, then fails with `what` and the follower's output.
fn until_followed(output: &std::path::Path, what: &str, done: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !done() {
        assert!(
            Instant::now() < deadline,
            "{what}; the follower printed {:?}",
            std::fs::read_to_string(output).unwrap_or_default()
        );
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Starts, in a terminal, the command `attach 1 --read-only --follow --print` prints, without the
/// state file, Priory home and tmux folder of the daemon's environment, as a view host does.
fn follower(setup: &Setup, output: &std::path::Path) -> std::process::Child {
    let printed = setup.priory(&["attach", "1", "--read-only", "--follow", "--print"]);
    assert!(printed.status.success(), "{printed:?}");
    let printed = String::from_utf8(printed.stdout).unwrap();
    let follow = format!("stty cols 200 rows 51; exec {}", printed.trim());
    // script gives the follower a terminal, which a tmux client needs.
    setup
        .command("script")
        .args(["-qfec", &follow, "/dev/null"])
        .env_remove("PRIORY_DB")
        .env_remove("PRIORY_HOME")
        .env_remove("TMUX_TMPDIR")
        .env("TERM", "xterm")
        .stdin(std::process::Stdio::piped())
        .stdout(std::fs::File::create(output).unwrap())
        .spawn()
        .unwrap()
}

/// How `follower` exited, within 30 seconds.
fn exited(
    follower: &mut std::process::Child,
    output: &std::path::Path,
) -> std::process::ExitStatus {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if let Some(status) = follower.try_wait().unwrap() {
            return status;
        }
        assert!(
            Instant::now() < deadline,
            "the follower never exited: {:?}",
            std::fs::read_to_string(output).unwrap_or_default()
        );
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// A setup whose task 1 has a live run, and a follower watching it read-only.
fn followed(name: &str) -> (Setup, std::path::PathBuf, std::process::Child) {
    let mut setup = Setup::new(name);
    setup.publish(&requested(42));
    setup.start();
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);
    let output = setup.dir.join("follow.out");
    let follower = follower(&setup, &output);
    until_followed(&output, "no read-only client on run 1", || {
        watched_read_only(&setup)
    });
    (setup, output, follower)
}

#[test]
fn attach_follow_watches_each_run_of_a_task_read_only_until_the_task_ends() {
    let mut setup = Setup::new("attach-follow");
    let mut reversed = ask();
    reversed["arguments"]["question"] = json!("Which \u{202e}database?");
    setup.calls(&[reversed, result("passed")]);
    setup.hold("hold-call");
    setup.publish(&requested(42));
    setup.start();
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);
    let output = setup.dir.join("follow.out");
    let mut follower = follower(&setup, &output);
    let printed = || std::fs::read_to_string(&output).unwrap_or_default();

    until_followed(&output, "no read-only client on run 1", || {
        watched_read_only(&setup)
    });
    setup.release("hold-call");
    setup.calls_left(1);
    setup.hold("hold-call");
    setup.until("tasks", |rows| rows[0][4] == "asleep");
    until_followed(&output, "no status line while asleep", || {
        printed().contains(
            r"task 1 asleep: waits on ask 1 (Which \u{202e}database?); reattaches when its next run starts",
        )
    });
    assert!(!watched_read_only(&setup), "a client outlived run 1");
    let answered = setup.priory(&["answer", "1", "sqlite", "--revision", "1"]);
    assert!(answered.status.success(), "{answered:?}");
    setup.until("runs", |rows| rows.len() == 2);
    until_followed(&output, "no read-only client on run 2", || {
        watched_read_only(&setup)
    });
    setup.release("hold-call");

    let exited = exited(&mut follower, &output);
    assert!(exited.success(), "{exited:?}: {:?}", printed());
    assert!(printed().contains("task 1 done"), "{:?}", printed());
    assert_eq!(setup.rows("tasks")[0][4], "done");
}

#[test]
fn attach_follow_without_read_only_is_refused_and_issues_nothing() {
    let (setup, _) = asleep_on_its_ask("attach-follow-typing");

    for args in [
        &["attach", "1", "--follow"][..],
        &["attach", "1", "--follow", "--print"],
    ] {
        let refused = setup.priory(args);

        assert_eq!(refused.status.code(), Some(1), "{args:?}: {refused:?}");
        assert_eq!(
            String::from_utf8_lossy(&refused.stderr),
            "priory attach: --follow needs --read-only: following never wakes a task or types into it\n"
        );
        assert!(refused.stdout.is_empty(), "{refused:?}");
    }
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(setup.rows("runs").len(), 1);
    assert!(
        setup
            .trace()
            .iter()
            .all(|record| record["type"] != "factory.terminal.attach_issued")
    );
}

#[test]
fn attach_follow_print_names_this_executable_and_the_follow_command() {
    let (setup, _) = asleep_on_its_ask("attach-follow-print");

    let printed = setup.priory(&["attach", "1", "--read-only", "--follow", "--print"]);
    let unknown = setup.priory(&["attach", "9", "--read-only", "--follow", "--print"]);

    assert!(printed.status.success(), "{printed:?}");
    assert_eq!(
        String::from_utf8(printed.stdout).unwrap(),
        format!(
            "env -u TMUX PRIORY_DB={} PRIORY_HOME={} TMUX_TMPDIR={} {} attach 1 --read-only --follow\n",
            std::fs::canonicalize(setup.dir.join("priory.db"))
                .unwrap()
                .display(),
            setup.dir.join("home").display(),
            setup.tmux.path().display(),
            env!("CARGO_BIN_EXE_priory")
        )
    );
    assert_eq!(unknown.status.code(), Some(1), "{unknown:?}");
    assert_eq!(
        String::from_utf8_lossy(&unknown.stderr),
        "priory attach: no task 9\n"
    );
    assert_eq!(setup.rows("runs").len(), 1);
}

#[test]
fn attach_follow_exits_0_when_a_person_detaches_and_the_run_stays_live() {
    let (setup, output, mut follower) = followed("attach-follow-detach");

    let detached = setup.tmux(&["detach-client", "-s", "=priory-1"]);

    assert!(detached.status.success(), "{detached:?}");
    let status = exited(&mut follower, &output);
    let printed = std::fs::read_to_string(&output).unwrap_or_default();
    assert!(status.success(), "{status:?}: {printed:?}");
    assert!(!printed.contains("task 1"), "{printed:?}");
    let live = setup.priory(&["attach", "1", "--read-only", "--print"]);
    assert!(live.status.success(), "the run ended: {live:?}");
}

#[test]
fn attach_follow_keeps_waiting_when_the_runs_session_dies_before_the_daemon_ends_the_run() {
    let (mut setup, output, mut follower) = followed("attach-follow-killed");
    // With no daemon, nothing writes the run's end, as at a daemon start that kills it first.
    setup.crash();

    let killed = setup.tmux(&["kill-session", "-t", "=priory-1"]);

    assert!(killed.status.success(), "{killed:?}");
    until_followed(&output, "no status line after the session died", || {
        std::fs::read_to_string(&output)
            .unwrap_or_default()
            .contains("task 1 is running; reattaches when its next run starts")
    });
    std::thread::sleep(Duration::from_secs(3));
    let still = follower.try_wait().unwrap();
    follower.kill().ok();
    follower.wait().ok();
    assert_eq!(still, None, "the follower exited as if a person detached");
}

#[test]
fn attach_follow_with_run_is_refused_and_starts_nothing() {
    let (setup, _) = asleep_on_its_ask("attach-follow-run");

    for args in [
        &["attach", "--run", "1", "--read-only", "--follow"][..],
        &["attach", "--run", "1", "--read-only", "--follow", "--print"],
    ] {
        let refused = setup.priory(args);

        assert_eq!(refused.status.code(), Some(1), "{args:?}: {refused:?}");
        assert_eq!(
            String::from_utf8_lossy(&refused.stderr),
            "priory attach: --follow follows a task; name TASK, not --run\n"
        );
        assert!(refused.stdout.is_empty(), "{refused:?}");
    }
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(setup.rows("runs").len(), 1);
}

#[test]
fn attach_follow_refuses_a_missing_state_file_and_creates_none() {
    let setup = Setup::new("attach-follow-missing");
    let missing = setup.dir.join("missing.db");

    for args in [
        &["attach", "1", "--read-only", "--follow"][..],
        &["attach", "1", "--read-only", "--follow", "--print"],
    ] {
        let refused = setup
            .command(env!("CARGO_BIN_EXE_priory"))
            .args(args)
            .env("PRIORY_DB", &missing)
            .output()
            .unwrap();

        assert_eq!(refused.status.code(), Some(1), "{args:?}: {refused:?}");
        assert!(
            String::from_utf8_lossy(&refused.stderr)
                .starts_with(&format!("priory attach: {}: ", missing.display())),
            "{refused:?}"
        );
        assert!(refused.stdout.is_empty(), "{refused:?}");
        assert!(!missing.exists(), "{args:?} created {}", missing.display());
    }
}
