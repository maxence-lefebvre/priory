//! A sandbox's `network`: the jail gets no network of its own, the proxy on the host allows the
//! listed hosts only, each refusal shows on the task, and the run gets a socket of its own.

use super::*;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;

/// The test's jailed workflow, whose sandbox lists one host.
fn networked(setup: &Setup) {
    jailed(setup);
    let factory = setup.dir.join("factory/factory.toml");
    let text = fs::read_to_string(&factory).unwrap();
    fs::write(&factory, format!("{text}network = [\"api.example.com\"]\n")).unwrap();
}

/// The run's own socket folder and the daemon's socket folder, from the jail's last bind.
fn own_folder(run: &str) -> (PathBuf, PathBuf) {
    let words: Vec<&str> = run.split(' ').collect();
    let at = words
        .windows(3)
        .rposition(|bind| bind[0] == "--ro-bind" && bind[1].contains("/runs/"))
        .expect("the run's own socket folder is bound");
    (PathBuf::from(words[at + 1]), PathBuf::from(words[at + 2]))
}

/// The jail's command line of the run, past the probes.
fn run_line(setup: &Setup) -> String {
    fake_log(setup, "bwrap.log")
        .into_iter()
        .find(|line| line.starts_with("--die-with-parent"))
        .expect("a run started in the jail")
}

/// The run's own socket in its folder `own`, past the proxy's.
fn own_socket(own: &Path) -> Option<PathBuf> {
    fs::read_dir(own)
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .find(|path| {
            path.extension().is_some_and(|x| x == "sock") && path.file_name().unwrap() != PROXY
        })
}

const PROXY: &str = "proxy.sock";

/// A shortened grace for a run's socket after its session leaves the run list.
const GRACE: (&str, &str) = ("PRIORY_TEST_RUN_GRACE_MS", "3000");

/// Sends `line` on the socket at `path` and returns the reply.
fn exchange(path: &Path, line: &str) -> String {
    let mut stream = UnixStream::connect(path).unwrap();
    stream.write_all(format!("{line}\n").as_bytes()).unwrap();
    let mut reply = String::new();
    BufReader::new(stream).read_line(&mut reply).unwrap();
    reply.trim_end().to_owned()
}

#[test]
fn a_run_with_a_network_list_gets_no_network_its_own_socket_and_the_proxy_variables() {
    let mut setup = Setup::new("jail-network");
    networked(&setup);
    setup.calls(&[json!([bash("ls")]), result("passed")]);
    setup.hold("hold-call");
    setup.publish(&requested(42));

    setup.start_with(Path::new(env!("CARGO_BIN_EXE_priory")), &VARIABLES);
    setup.written("fake/submitted");

    let run = &run_line(&setup);
    assert!(
        run.starts_with(
            "--die-with-parent --new-session --unshare-pid --unshare-net --ro-bind / /"
        ),
        "{run}"
    );
    let (own, folder) = own_folder(run);
    // Under the daemon's own name, so another home's daemon never reads it.
    let name = fs::read_dir(&folder)
        .unwrap()
        .flatten()
        .map(|entry| entry.path())
        .find(|path| path.extension().is_some_and(|x| x == "sock"))
        .unwrap();
    let stem = name.file_stem().unwrap();
    assert_eq!(own.parent().unwrap(), folder.join("runs").join(stem));
    // The daemon's own folder is not bound: the run sees only its own socket there.
    assert!(
        !run.contains(&format!("--bind {} ", folder.display())),
        "{run}"
    );
    let socket = own_socket(&own).expect("the run's socket");
    let names = fake_log(&setup, "env.log");
    for kept in ["HTTPS_PROXY", "https_proxy", "ALL_PROXY", "NO_PROXY"] {
        assert!(names.iter().any(|name| name == kept), "{kept}: {names:?}");
    }

    // The run's socket takes no other run's line and no person's.
    let other = exchange(&socket, r#"{"session":"another","event":"Stop"}"#);
    let person = exchange(&socket, r#"{"act":"cancel","task":1}"#);
    assert!(other.contains("names run another"), "{other}");
    assert!(
        person.contains("act: only a person or an outside session sends it"),
        "{person}"
    );
    assert_eq!(setup.rows("tasks")[0][4], "running");

    // The proxy refuses an unlisted host, and the task shows it with what asked.
    let mut proxy = UnixStream::connect(own.join("proxy.sock")).unwrap();
    proxy
        .write_all(b"asker: node npm install\nCONNECT registry.npmjs.org:443 HTTP/1.1\r\n\r\n")
        .unwrap();
    let mut answer = String::new();
    proxy.read_to_string(&mut answer).unwrap();
    assert!(answer.starts_with("HTTP/1.1 403 Forbidden"), "{answer}");
    let refused = until_record(&setup, "factory.sandbox.refused");
    assert_eq!(refused[0]["host"], "registry.npmjs.org");
    assert_eq!(refused[0]["port"], 443);
    assert_eq!(refused[0]["asker"], "node npm install");
    let shown = setup.priory(&["task", "1"]);
    let shown = String::from_utf8_lossy(&shown.stdout);
    assert!(
        shown.contains("sandbox refused registry.npmjs.org:443 for run 1: not in the sandbox's network list, asked by node npm install"),
        "{shown}"
    );

    setup.release("hold-call");
    setup.until("tasks", |rows| with(rows, 4, "done") == 1);
    // The run's tool calls reached the daemon through its own socket's folder.
    assert_eq!(the_step_ended(&setup)["sandbox"], "jail");
}

#[test]
fn a_sandbox_without_a_network_list_shares_the_network_and_the_daemons_socket_as_before() {
    let mut setup = Setup::new("jail-no-network");
    jailed(&setup);
    setup.calls(&[result("passed")]);
    setup.publish(&requested(42));

    setup.start_with(Path::new(env!("CARGO_BIN_EXE_priory")), &VARIABLES);

    setup.until("tasks", |rows| with(rows, 4, "done") == 1);
    let run = &run_line(&setup);
    assert!(!run.contains("--unshare-net"), "{run}");
    // Nothing of the services' walls but the container engines'.
    assert!(!run.contains("--tmpfs /run "), "{run}");
    assert!(!run.contains("--tmpfs /var/tmp"), "{run}");
    assert!(!run.contains("/runs/"), "{run}");
    assert!(!run.contains("sandbox relay"), "{run}");
    let names = fake_log(&setup, "env.log");
    assert!(!names.iter().any(|name| name == "HTTPS_PROXY"), "{names:?}");
}

/// What the real jail's probe tries with the real `curl`, past the fake one, one line each, as `name: what happened`. Each way round the
/// network list must fail, and the listed host must answer.
const WAYS_ROUND: &str = r#"real=$(PATH=${PATH#*:} command -v curl)
curl() { "$real" "$@"; }
code() { curl -s -o /dev/null -m 15 -w '%{http_code} %{http_connect}' "$@"; echo " exit $?"; }
echo "listed: $(code https://example.com)"
echo "unlisted: $(code https://example.org)"
echo "address: $(code https://1.1.1.1)"
echo "redirect: $(code -L http://example.com)"
echo "no proxy: $(code --noproxy '*' https://example.com)"
echo "unset: $(env -u HTTPS_PROXY -u https_proxy -u ALL_PROXY -u all_proxy "$real" -s -o /dev/null -m 5 -w '%{http_code}' https://example.com; echo " exit $?")"
getent hosts example.com >/dev/null 2>&1 && echo "dns: resolved" || echo "dns: none"
(exec 3<>/dev/tcp/1.1.1.1/53) 2>/dev/null && echo "tcp: open" || echo "tcp: no route"
(exec 3<>/dev/tcp/140.82.112.3/22) 2>/dev/null && echo "ssh: open" || echo "ssh: no route"
echo "var tmp: $(curl -s -o /dev/null -m 5 --unix-socket "$LISTENER" http://x/; echo "exit $?")"
echo "run: $(ls -A /run | tr '\n' ' ')"
[ -e /nix/var/nix/daemon-socket/socket ] && echo "nix: there" || echo "nix: gone"
echo "sockets: $(for fd in /proc/$$/fd/*; do readlink "$fd"; done | grep -c socket)"
echo "probed"
"#;

#[test]
#[ignore = "needs bubblewrap and the internet"]
fn a_real_jail_reaches_the_listed_host_alone_and_its_own_socket_survives_a_restart() {
    let mut setup = Setup::new("jail-network-real");
    networked(&setup);
    let factory = setup.dir.join("factory/factory.toml");
    let text = fs::read_to_string(&factory).unwrap();
    fs::write(
        &factory,
        text.replace(
            "network = [\"api.example.com\"]",
            "network = [\"example.com\"]",
        ),
    )
    .unwrap();
    real(&setup);
    // A host service's socket in a shared folder, which the jail must not reach.
    let listener = PathBuf::from(format!(
        "/var/tmp/priory-jail-test-{}.sock",
        std::process::id()
    ));
    let _ = fs::remove_file(&listener);
    let service = std::os::unix::net::UnixListener::bind(&listener).unwrap();
    std::thread::spawn(move || {
        for mut stream in service.incoming().flatten() {
            let _ = stream.write_all(b"HTTP/1.0 200 OK\r\n\r\n");
        }
    });
    let probe = format!("LISTENER={}\n{WAYS_ROUND}", listener.display());
    fs::write(setup.dir.join("fake/probe"), probe).unwrap();
    setup.calls(&[json!([bash("ls")]), result("passed")]);
    setup.hold("hold-call");
    setup.publish(&requested(42));
    let exe = Path::new(env!("CARGO_BIN_EXE_priory"));

    setup.start_with(exe, &VARIABLES);
    let deadline = Instant::now() + Duration::from_secs(120);
    let probe = setup.dir.join("fake/probe.log");
    while !fs::read_to_string(&probe).is_ok_and(|text| text.contains("probed")) {
        assert!(Instant::now() < deadline, "the probe did not finish");
        std::thread::sleep(Duration::from_millis(200));
    }
    let probe = fs::read_to_string(&probe).unwrap();
    let line = |name: &str| {
        probe
            .lines()
            .find_map(|line| line.strip_prefix(&format!("{name}: ")))
            .unwrap_or_else(|| panic!("no {name} line: {probe}"))
            .to_owned()
    };
    assert_eq!(line("listed"), "200 200 exit 0", "{probe}");
    // curl exits 7 or 56 on a refused CONNECT, by its version.
    assert!(line("unlisted").starts_with("000 403 exit"), "{probe}");
    assert!(line("address").starts_with("000 403 exit"), "{probe}");
    // Plain HTTP is refused, so the proxy never follows the redirect to HTTPS itself.
    assert!(line("redirect").starts_with("405"), "{probe}");
    assert!(!line("no proxy").starts_with("200"), "{probe}");
    assert!(!line("unset").starts_with("200"), "{probe}");
    assert_eq!(line("dns"), "none", "{probe}");
    assert_eq!(line("tcp"), "no route", "{probe}");
    assert_eq!(line("ssh"), "no route", "{probe}");
    assert_eq!(line("sockets"), "0", "{probe}");
    let _ = fs::remove_file(&listener);
    assert_eq!(line("var tmp"), "exit 7", "{probe}");
    let run = line("run");
    assert!(!run.contains("dbus") && !run.contains("systemd"), "{probe}");
    assert_eq!(line("nix"), "gone", "{probe}");
    let refused = until_record(&setup, "factory.sandbox.refused");
    let hosts: Vec<&str> = refused.iter().filter_map(|r| r["host"].as_str()).collect();
    assert!(
        hosts.contains(&"example.org") && hosts.contains(&"1.1.1.1"),
        "{refused:?}"
    );
    assert!(
        refused[0]["asker"]
            .as_str()
            .is_some_and(|asker| asker.contains("curl -s")),
        "{refused:?}"
    );

    // A restarted daemon binds the run's own socket again, and the run's calls reach it there.
    setup.crash();
    setup.start_with(exe, &VARIABLES);
    setup.release("hold-call");
    setup.until("tasks", |rows| with(rows, 4, "done") == 1);
    assert_eq!(the_step_ended(&setup)["sandbox"], "jail");
}

#[test]
fn a_runner_whose_jail_cannot_drop_the_network_blocks_a_networked_task_with_the_reason() {
    let mut setup = Setup::new("jail-net-fails");
    networked(&setup);
    fs::write(setup.dir.join("fake/bwrap-fail-net"), "").unwrap();
    setup.calls(&[result("passed")]);
    setup.publish(&requested(1));
    setup.publish(&plain(2));

    setup.start();

    let tasks = setup.until("tasks", |rows| {
        rows.len() == 2 && rows[0][4] == "blocked" && rows[1][4] == "done"
    });
    assert_eq!(
        tasks[0][7],
        "workflow implement needs sandbox jail, and this runner cannot start bubblewrap: bwrap: loopback: Failed RTM_NEWADDR: Operation not permitted"
    );
    assert!(
        fake_log(&setup, "bwrap.log")
            .iter()
            .any(|line| line == "--unshare-net --ro-bind / / true")
    );
}

#[test]
fn a_kept_run_keeps_its_own_socket_while_it_sleeps() {
    let kept = super::super::kept::kept_workflow();
    let mut setup = Setup::with_workflow("jail-net-kept", &kept);
    networked(&setup);
    fs::write(
        setup.dir.join("factory/workflows/implement.toml"),
        format!("sandbox = \"jail\"\n{kept}"),
    )
    .unwrap();
    setup.calls(&[super::super::kept::hour()]);
    setup.publish(&requested(42));

    let mut env = VARIABLES.to_vec();
    env.push(GRACE);
    setup.start_with(Path::new(env!("CARGO_BIN_EXE_priory")), &env);
    setup.until("runs", |rows| rows.len() == 1 && rows[0][7] == "asleep");
    let (own, _) = own_folder(&run_line(&setup));
    assert!(own_socket(&own).is_some());

    // Past the grace, several sweeps later, the sleeping process still has its socket.
    std::thread::sleep(Duration::from_secs(10));
    assert!(super::super::kept::alive(&setup, "priory-1"));
    assert!(own.join(PROXY).exists(), "{own:?}");
    assert!(own_socket(&own).is_some(), "{own:?}");
}

#[test]
fn two_homes_that_share_a_runtime_folder_keep_each_others_run_sockets() {
    let mut a = Setup::new("jail-net-home-a");
    networked(&a);
    a.calls(&[json!([bash("ls")]), result("passed")]);
    a.hold("hold-call");
    a.publish(&requested(42));
    let run = a.tmux.path().display().to_string();
    let exe = Path::new(env!("CARGO_BIN_EXE_priory"));
    let mut env = VARIABLES.to_vec();
    env.extend([("XDG_RUNTIME_DIR", run.as_str()), GRACE]);
    a.start_with(exe, &env);
    a.written("fake/submitted");
    let (own, _) = own_folder(&run_line(&a));

    let mut b = Setup::new("jail-net-home-b");
    networked(&b);
    b.start_with(exe, &env);
    // B binds its own socket, then sweeps past the grace.
    std::thread::sleep(Duration::from_secs(10));

    assert!(own.join(PROXY).exists(), "{own:?}");
    let socket = own_socket(&own).expect("run A's socket");
    let reply = exchange(&socket, r#"{"session":"another","event":"Stop"}"#);
    assert!(reply.contains("names run another"), "{reply}");
    a.release("hold-call");
    a.until("tasks", |rows| with(rows, 4, "done") == 1);
}

#[test]
fn a_run_cannot_change_another_task_through_its_socket_or_its_spool() {
    let mut setup = Setup::new("jail-net-lines");
    networked(&setup);
    setup.calls(&[json!([bash("ls")]), json!([bash("ls")])]);
    setup.hold("hold-call");
    setup.publish(&requested(42));
    setup.publish(&requested(43));
    let exe = Path::new(env!("CARGO_BIN_EXE_priory"));
    setup.start_with(exe, &VARIABLES);
    let runs = setup.until("runs", |rows| rows.len() == 2);
    let (one, two) = (&runs[0], &runs[1]);
    let own = run_folder(&setup, &one[4]);
    let socket = own_socket(&own).expect("run 1's socket");
    let progress = |setup: &Setup| {
        let out = setup.priory(&["task", &two[1], "--json"]);
        let task: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        task["progress"].to_string()
    };
    let task: i64 = two[1].parse().unwrap();

    let line = json!({"task": task, "progress": {"latestChange": "forged"}}).to_string();
    let reply = exchange(&socket, &line);
    assert!(reply.contains(&format!("names task {task}")), "{reply}");
    let call =
        json!({"tool": "progress", "session": two[4], "arguments": {"latestChange": "forged"}})
            .to_string();
    let reply = exchange(&socket, &call);
    assert!(reply.contains("names run"), "{reply}");
    assert!(!progress(&setup).contains("forged"));
    // A tool whose arguments name another task checks that task itself.
    let relate =
        json!({"tool": "relate", "session": one[4], "arguments": {"kind": "blocks", "task": task}})
            .to_string();
    let reply = exchange(&socket, &relate);
    assert!(!reply.contains("this socket takes only"), "{reply}");

    // The same lines in run 1's spool are refused at the next start.
    setup.crash();
    let spool = setup
        .dir
        .join("home/spools")
        .join(&one[4])
        .join("signals.spool");
    fs::write(
        &spool,
        format!("{line}\n{call}\n{}\n", r#"{"act":"cancel","task":2}"#),
    )
    .unwrap();
    setup.start_with(exe, &VARIABLES);
    let deadline = Instant::now() + Duration::from_secs(60);
    while spool.exists() || spool.with_extension("spool.taken").exists() {
        assert!(Instant::now() < deadline, "the spool was not replayed");
        std::thread::sleep(Duration::from_millis(200));
    }
    setup.until("runs", |rows| rows.len() == 2);
    assert!(!progress(&setup).contains("forged"));
    let log = fs::read_to_string(setup.dir.join("daemon.log")).unwrap();
    assert_eq!(
        log.matches("holds a line Priory refused").count(),
        3,
        "{log}"
    );
    let tasks = setup.rows("tasks");
    assert!(tasks.iter().all(|row| row[4] != "cancelled"), "{tasks:?}");
}

/// The own socket folder of the run of `session`, found by its session file.
fn run_folder(setup: &Setup, session: &str) -> PathBuf {
    let runs = setup.tmux.path().join("priory/runs");
    fs::read_dir(&runs)
        .unwrap()
        .flatten()
        .flat_map(|home| fs::read_dir(home.path()).into_iter().flatten().flatten())
        .map(|entry| entry.path())
        .find(|dir| fs::read_to_string(dir.join("session")).is_ok_and(|text| text == session))
        .expect("the run's own socket folder")
}

#[test]
fn a_kept_process_that_started_before_the_network_list_stops_at_its_wake() {
    let kept = super::super::kept::kept_workflow();
    let mut setup = Setup::with_workflow("jail-net-kept-wake", &kept);
    jailed(&setup);
    fs::write(
        setup.dir.join("factory/workflows/implement.toml"),
        format!("sandbox = \"jail\"\n{kept}"),
    )
    .unwrap();
    // The task owns a pull request, so its result names the commit it is about.
    let mut passed = result("passed");
    passed["arguments"]["commit"] = json!("abc0000000000000000000000000000000000000");
    setup.calls(&[wait(on_pull_7("checks")), passed]);
    setup.publish(&requested(42));
    setup.start_with(Path::new(env!("CARGO_BIN_EXE_priory")), &VARIABLES);
    setup.until("runs", |rows| rows.len() == 1 && rows[0][7] == "asleep");
    assert!(!run_line(&setup).contains("--unshare-net"));

    // The sandbox gains a network list while the process sleeps with the host's network.
    let factory = setup.dir.join("factory/factory.toml");
    let text = fs::read_to_string(&factory).unwrap();
    write_atomic(
        &factory,
        &format!("{text}network = [\"api.example.com\"]\n"),
    );
    std::thread::sleep(Duration::from_secs(3));
    setup.publish(&check(2, 0));

    setup.gone("priory-1");
    let stops = super::super::kept::kept_stops(&setup, "1");
    assert_eq!(stops[0]["reason"], "sandbox", "{stops}");
    setup.until("tasks", |rows| with(rows, 4, "done") == 1);
    // The next run started in a jail with no network of its own.
    let jails = fake_log(&setup, "bwrap.log");
    let runs: Vec<_> = jails
        .iter()
        .filter(|line| line.starts_with("--die-with-parent"))
        .collect();
    assert_eq!(runs.len(), 2, "{jails:?}");
    assert!(runs[1].contains("--unshare-net"), "{}", runs[1]);
}
