use super::*;

/// The session of the run of task `task`, once its fake `claude` has its prompt.
fn live_session(setup: &Setup, task: &str) -> String {
    setup.written("fake/typed.log");
    let runs = setup.until("runs", |rows| rows.iter().any(|row| row[1] == task));
    runs.into_iter().find(|row| row[1] == task).unwrap()[4].clone()
}

#[test]
fn a_kept_mcp_server_answers_its_four_state_tools_after_the_state_moves_to_a_newer_schema() {
    let mut setup = Setup::new("mcp-newer-schema");
    setup.calls(&[]);
    setup.publish(&requested(42));
    setup.publish(&requested(43));
    setup.start();
    let session = live_session(&setup, "1");
    let mut kept = Kept::new(&setup, &session);
    let (_, error) = kept.call("tldr", json!({ "text": "Before the upgrade." }));
    assert!(!error);

    // What a newer binary's first command does to the state under this server.
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    let version: i64 = db
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .unwrap();
    db.pragma_update(None, "user_version", version + 1).unwrap();

    for (name, arguments) in [
        ("tldr", json!({ "text": "Rework the done gate." })),
        ("search", json!({ "query": "done gate" })),
        ("relate", json!({ "kind": "builds-on", "task": 2 })),
        ("report", bonjour(serde_json::Value::Null)),
    ] {
        let (text, error) = kept.call(name, arguments);
        assert!(!error, "{name}: {text}");
    }
}

#[test]
fn a_tool_call_made_while_the_daemon_restarts_succeeds_once_it_is_back() {
    let mut setup = Setup::new("mcp-restart");
    setup.calls(&[]);
    setup.publish(&requested(42));
    setup.start();
    let session = live_session(&setup, "1");
    let mut kept = Kept::new(&setup, &session);
    setup.crash();

    let call = std::thread::spawn(move || {
        let reply = kept.call(
            "progress",
            json!({ "latestChange": "Through the restart." }),
        );
        (reply, kept)
    });
    std::thread::sleep(Duration::from_secs(2));
    setup.start();

    let ((text, error), _kept) = call.join().unwrap();
    let log = fs::read_to_string(setup.dir.join("daemon.log")).unwrap_or_default();
    assert!(!error, "{text}\ndaemon: {log}");
}

#[test]
fn a_tool_call_in_flight_when_the_daemon_stops_is_answered() {
    use std::os::unix::process::ExitStatusExt;
    let mut setup = Setup::new("stop-in-flight");
    setup.calls(&[]);
    setup.publish(&requested(42));
    setup.start();
    let session = live_session(&setup, "1");
    let mut kept = Kept::new(&setup, &session);
    let mut daemon = setup.daemon.take().unwrap();
    send_signal(daemon.id(), "STOP");
    let call = std::thread::spawn(move || kept.call("tldr", json!({ "text": "At the stop." })));
    std::thread::sleep(Duration::from_secs(1));
    send_signal(daemon.id(), "TERM");
    send_signal(daemon.id(), "CONT");

    let (text, error) = call.join().unwrap();

    assert!(!error, "{text}");
    // systemd and an upgrade's helper read this as a stop, not as a failure.
    assert_eq!(daemon.wait().unwrap().signal(), Some(15));
}

/// Sends `line` on the daemon's socket, once it listens, and returns its reply.
fn on_socket(setup: &Setup, line: &str) -> String {
    let deadline = Instant::now() + Duration::from_secs(60);
    let mut stream = loop {
        match std::os::unix::net::UnixStream::connect(setup.socket()) {
            Ok(stream) => break stream,
            Err(error) => assert!(Instant::now() < deadline, "{error}"),
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    std::io::Write::write_all(&mut stream, format!("{line}\n").as_bytes()).unwrap();
    let mut reply = String::new();
    std::io::BufRead::read_line(&mut std::io::BufReader::new(&stream), &mut reply).unwrap();
    reply.trim_end().to_owned()
}

#[test]
fn a_line_sent_again_with_its_call_id_is_applied_once_across_a_restart() {
    let mut setup = Setup::new("call-id");
    setup.start();
    listening(&setup);
    let todo = json!({ "todo": { "add": { "text": "Once." } } }).to_string();
    let line = json!({ "call": "c-1", "line": todo }).to_string();

    let first = on_socket(&setup, &line);
    setup.crash();
    setup.start();
    let resent = on_socket(&setup, &line);

    assert_eq!(resent, first);
    let listed = setup.priory(&["todo", "list"]);
    let listed = String::from_utf8_lossy(&listed.stdout).into_owned();
    assert_eq!(listed.matches("Once.").count(), 1, "{listed}");
    // A daemon before call ids could read the plain line, and a client falls back to it.
    let plain = on_socket(&setup, &todo);
    assert!(plain.contains("Ok"), "{plain}");
}

#[test]
fn a_second_sigterm_ends_a_stopping_daemon_at_once() {
    use std::io::Write;
    use std::os::unix::process::ExitStatusExt;
    let mut setup = Setup::new("stop-twice");
    setup.start();
    listening(&setup);
    let mut daemon = setup.daemon.take().unwrap();
    // A line never ended holds the stop for 2 seconds.
    let mut unended = std::os::unix::net::UnixStream::connect(setup.socket()).unwrap();
    unended.write_all(b"{").unwrap();
    send_signal(daemon.id(), "TERM");
    let stopping = setup.socket().with_extension("stopping");
    let deadline = Instant::now() + Duration::from_secs(10);
    while !stopping.exists() {
        assert!(Instant::now() < deadline, "the daemon never stopped");
        std::thread::sleep(Duration::from_millis(20));
    }
    let second = Instant::now();

    send_signal(daemon.id(), "TERM");

    assert_eq!(daemon.wait().unwrap().signal(), Some(15));
    assert!(
        second.elapsed() < Duration::from_secs(1),
        "{:?}",
        second.elapsed()
    );
}

fn reply_of(stream: &std::os::unix::net::UnixStream) -> String {
    use std::io::BufRead;
    let mut reply = String::new();
    std::io::BufReader::new(stream)
        .read_line(&mut reply)
        .unwrap();
    reply
}

/// Two runs, made live by one daemon and left as panes that never exit by its crash.
fn two_live_runs(name: &str) -> Setup {
    let mut setup = Setup::new(name);
    setup.hold("hold-stop");
    setup.publish(&requested(42));
    setup.publish(&requested(43));
    setup.start();
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    setup.crash();
    for session in ["=priory-1:", "=priory-2:"] {
        setup.tmux_out(&["respawn-pane", "-k", "-t", session, "sleep 600"]);
    }
    setup
}

/// Sends the daemon SIGTERM, waits for its stop, and asserts that it started no tmux call after
/// the signal. A hung tmux server would hang each one, as the call in flight does.
fn stops_without_tmux(setup: &mut Setup) {
    use std::os::unix::process::ExitStatusExt;
    let mut daemon = setup.daemon.take().unwrap();
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    let (stop, started) = (since.unwrap().as_secs_f64(), Instant::now());

    send_signal(daemon.id(), "TERM");

    assert_eq!(daemon.wait().unwrap().signal(), Some(15));
    let took = started.elapsed();
    eprintln!("the daemon stopped after {took:?}");
    let calls = fs::read_to_string(setup.dir.join("fake/tmux-calls.log")).unwrap();
    let after: Vec<_> = calls
        .lines()
        .filter(|line| line.split(' ').next().unwrap().parse::<f64>().unwrap() > stop)
        .collect();
    let log = fs::read_to_string(setup.dir.join("daemon.log")).unwrap_or_default();
    assert!(
        after.is_empty(),
        "tmux calls after the stop at {stop}, which took {took:?}:\n{}\ndaemon: {log}",
        after.join("\n")
    );
    fs::remove_file(setup.dir.join("fake/tmux-hang-panes")).unwrap();
}

#[test]
fn a_stop_during_a_hung_tmux_call_skips_the_rest_of_the_tick() {
    // Each run costs `tend` a `list-panes`, and each later `list-panes` hangs 60 seconds.
    let mut setup = two_live_runs("stop-mid-tick");
    setup.start();
    listening(&setup);
    std::thread::sleep(Duration::from_secs(2));
    fs::write(setup.dir.join("fake/tmux-hang-panes"), "").unwrap();
    std::thread::sleep(Duration::from_secs(3));

    stops_without_tmux(&mut setup);
}

#[test]
fn a_stop_during_the_starts_pane_checks_skips_the_rest_of_them() {
    let mut setup = two_live_runs("stop-mid-start");
    // The start lists tagged panes, then checks each live run's pane: each call hangs.
    let calls = setup.dir.join("fake/tmux-calls.log");
    // The first daemon's calls, and its socket, would pass for this one's.
    fs::remove_file(&calls).unwrap();
    fs::write(setup.dir.join("fake/tmux-hang-panes"), "").unwrap();
    setup.start();
    let deadline = Instant::now() + Duration::from_secs(60);
    while !fs::read_to_string(&calls)
        .unwrap_or_default()
        .contains("#{session_name} #{@priory}")
    {
        assert!(
            Instant::now() < deadline,
            "the start never listed its panes"
        );
        std::thread::sleep(Duration::from_millis(50));
    }

    stops_without_tmux(&mut setup);
}

#[test]
fn a_stop_before_a_runners_first_tick_applies_no_line_it_took() {
    use std::os::unix::process::ExitStatusExt;
    let mut setup = Setup::running("stop-first-tick");
    for (path, content) in [
        ("factory/runners/a.toml", "platform = { os = \"linux\" }\n"),
        ("factory/runners/b.toml", "platform = { os = \"linux\" }\n"),
        ("proc/sys/kernel/hostname", "a\n"),
        // The start checks the live run's pane before its first tick, and hangs there.
        ("fake/tmux-hang-panes", ""),
    ] {
        let file = setup.dir.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, content).unwrap();
    }
    setup.start();
    let todo = json!({ "todo": { "add": { "text": "Before the first tick." } } });
    let stream = taken(&setup, &todo);
    let mut daemon = setup.daemon.take().unwrap();

    send_signal(daemon.id(), "TERM");

    let reply = reply_of(&stream);
    assert!(
        reply.contains(priory_runtime::runtime::NOT_APPLIED),
        "{reply}"
    );
    assert_eq!(daemon.wait().unwrap().signal(), Some(15));
    fs::remove_file(setup.dir.join("fake/tmux-hang-panes")).unwrap();
    let listed = setup.priory(&["todo", "list", "--json"]);
    assert_eq!(String::from_utf8_lossy(&listed.stdout).trim(), "[]");
}

#[test]
fn a_stop_while_a_runner_reads_the_log_applies_no_line_it_took() {
    use std::io::{BufRead, Write};
    use std::os::unix::process::ExitStatusExt;
    let mut a = runner("stop-catch-up", "a", None);
    let bus = a.bus();
    for n in 0..6000 {
        let noise = Message::new("test.noise", json!({ "n": n }));
        bus.publish(OUTPUT, &noise).unwrap();
    }
    a.start();
    listening(&a);
    let mut daemon = a.daemon.take().unwrap();
    send_signal(daemon.id(), "STOP");
    // Connected and sent before the stop, so the daemon takes it.
    let mut taken = std::os::unix::net::UnixStream::connect(a.socket()).unwrap();
    let todo = json!({ "todo": { "add": { "text": "Through the stop." } } });
    taken.write_all(format!("{todo}\n").as_bytes()).unwrap();
    send_signal(daemon.id(), "TERM");
    send_signal(daemon.id(), "CONT");

    let mut reply = String::new();
    std::io::BufReader::new(&taken)
        .read_line(&mut reply)
        .unwrap();

    assert!(
        reply.contains(priory_runtime::runtime::NOT_APPLIED),
        "{reply}"
    );
    assert_eq!(daemon.wait().unwrap().signal(), Some(15));
    let listed = a.priory(&["todo", "list", "--json"]);
    assert_eq!(String::from_utf8_lossy(&listed.stdout).trim(), "[]");
}

#[test]
fn a_verb_run_while_the_daemon_restarts_waits_for_it() {
    let mut setup = Setup::new("verb-restart");
    setup.calls(&[]);
    setup.publish(&requested(42));
    setup.start();
    live_session(&setup, "1");
    let mut daemon = setup.daemon.take().unwrap();
    send_signal(daemon.id(), "TERM");
    daemon.wait().unwrap();
    let mut say = setup
        .command(env!("CARGO_BIN_EXE_priory"))
        .args(["say", "1", "Through the restart."])
        .spawn()
        .unwrap();
    std::thread::sleep(Duration::from_secs(2));
    assert!(say.try_wait().unwrap().is_none());
    setup.start();

    assert!(say.wait().unwrap().success());
}

#[test]
fn a_tool_call_is_answered_while_a_search_waits_on_its_embedder() {
    let mut setup = Setup::new("mcp-slow-search");
    let fake = setup.dir.join("fake");
    // Holds the query's embedding, and only it, until the test releases it.
    let embedder = format!(
        "#!/bin/sh\ntext=$(cat)\ncase \"$text\" in *zzquery*) echo > {0}/searching; \
         while [ ! -e {0}/release ]; do sleep 0.1; done;; esac\necho '[1, 0]'\n",
        fake.display()
    );
    fs::write(fake.join("embed"), embedder).unwrap();
    fs::set_permissions(fake.join("embed"), fs::Permissions::from_mode(0o755)).unwrap();
    fs::write(
        setup.dir.join("factory/factory.toml"),
        format!(
            "name = \"demo\"\n[search]\nembeddings = true\ncommand = \"{}\"\n",
            fake.join("embed").display()
        ),
    )
    .unwrap();
    setup.calls(&[]);
    setup.publish(&requested(42));
    setup.start();
    let session = live_session(&setup, "1");
    let mut searching = Kept::new(&setup, &session);
    let search =
        std::thread::spawn(move || searching.call("search", json!({ "query": "zzquery" })));
    setup.written("fake/searching");

    let asked = Instant::now();
    let (text, error) = Kept::new(&setup, &session).call("tldr", json!({ "text": "Meanwhile." }));

    assert!(!error, "{text}");
    // Well under the embedder's 30 second timeout, which would free a search that blocked it.
    assert!(
        asked.elapsed() < Duration::from_secs(10),
        "{:?}",
        asked.elapsed()
    );
    fs::write(fake.join("release"), "").unwrap();
    let (text, error) = search.join().unwrap();
    assert!(!error, "{text}");
}

#[test]
fn the_progress_tool_stores_the_four_fields_on_the_agents_task() {
    let mut setup = Setup::new("progress-tool");
    let progress = json!({
        "goal": "Rework the done gate",
        "acceptanceCriteria": [{ "id": "AC1", "description": "a close ends it", "required": true }],
        "latestChange": "Moved the gate to the close event",
        "nextAction": "Run the tests"
    });
    setup.calls(&[json!({ "name": "progress", "arguments": progress })]);
    setup.publish(&requested(42));

    setup.start();

    setup.calls_left(0);
    let deadline = Instant::now() + Duration::from_secs(60);
    while setup.replies().is_empty() {
        assert!(Instant::now() < deadline, "no reply");
        std::thread::sleep(Duration::from_millis(50));
    }
    let (stored, error) = reply(&setup.replies()[0]);
    assert!(!error, "{stored}");
    let tasks: serde_json::Value =
        serde_json::from_slice(&setup.priory(&["tasks", "--json"]).stdout).unwrap();
    assert_eq!(tasks["tasks"][0]["progress"], progress);
}

#[test]
fn a_daemon_under_a_home_longer_than_a_socket_path_still_takes_a_persons_command() {
    let setup = queued_without_room(&"long".repeat(32));
    assert!(setup.dir.join("home").as_os_str().len() > 120);

    let reply = person(&setup, "hold", &["1", "--reason", "later"]);

    assert!(reply.starts_with("task 1 held"), "{reply}");
}

#[test]
fn two_homes_get_two_sockets_and_a_command_reaches_only_its_own_daemon() {
    let first = queued_without_room("socket-first");
    let second = queued_without_room("socket-second");

    let reply = person(&second, "hold", &["1", "--reason", "later"]);

    assert_ne!(first.socket(), second.socket());
    assert!(first.socket().exists() && second.socket().exists());
    assert!(reply.starts_with("task 1 held"), "{reply}");
    assert_ne!(held_as(&first, "1")[0], "held");
}

#[test]
fn a_daemon_tightens_its_own_socket_directory_that_others_can_enter() {
    let mut setup = Setup::new("socket-loose");
    let run = setup.tmux.path().join("loose");
    let dir = run.join("priory");
    fs::create_dir_all(&dir).unwrap();
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o775)).unwrap();

    setup.start_with(
        Path::new(env!("CARGO_BIN_EXE_priory")),
        &[("XDG_RUNTIME_DIR", run.to_str().unwrap())],
    );

    let deadline = Instant::now() + Duration::from_secs(10);
    while !socket_in_dir(&dir) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    let log = fs::read_to_string(setup.dir.join("daemon.log")).unwrap_or_default();
    assert!(socket_in_dir(&dir), "{log}");
    assert_eq!(
        fs::metadata(&dir).unwrap().permissions().mode() & 0o777,
        0o700
    );
}

fn socket_in_dir(dir: &Path) -> bool {
    fs::read_dir(dir).is_ok_and(|mut entries| {
        entries
            .any(|entry| entry.is_ok_and(|entry| entry.path().extension() == Some("sock".as_ref())))
    })
}

#[test]
fn a_running_daemon_forgets_call_ids_older_than_an_hour() {
    let mut setup = Setup::new("forget-calls");
    setup.memory(0);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| rows.len() == 1);
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.busy_timeout(Duration::from_secs(10)).unwrap();
    db.execute(
        "INSERT INTO replies (call, reply, taken)
         VALUES ('old', 'ok', strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-2 hours'))",
        [],
    )
    .unwrap();

    let deadline = Instant::now() + Duration::from_secs(90);
    let left = || -> i64 {
        db.query_row(
            "SELECT count(*) FROM replies WHERE call = 'old'",
            [],
            |row| row.get(0),
        )
        .unwrap()
    };
    while left() == 1 {
        assert!(Instant::now() < deadline, "the old call id is still kept");
        std::thread::sleep(Duration::from_millis(500));
    }
}
