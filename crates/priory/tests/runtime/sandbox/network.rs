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

    let jail = fake_log(&setup, "bwrap.log");
    let run = &jail[1];
    assert!(
        run.starts_with(
            "--die-with-parent --new-session --unshare-pid --unshare-net --ro-bind / /"
        ),
        "{run}"
    );
    let (own, folder) = own_folder(run);
    assert_eq!(own.parent().unwrap(), folder.join("runs"));
    // The daemon's own folder is not bound: the run sees only its own socket there.
    assert!(
        !run.contains(&format!("--bind {} ", folder.display())),
        "{run}"
    );
    let socket = own.join(format!(
        "{}",
        fs::read_dir(&own)
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .find(|name| name.ends_with(".sock") && name != "proxy.sock")
            .expect("the run's socket")
    ));
    let names = fake_log(&setup, "env.log");
    for kept in ["HTTPS_PROXY", "https_proxy", "ALL_PROXY", "NO_PROXY"] {
        assert!(names.iter().any(|name| name == kept), "{kept}: {names:?}");
    }

    // The run's socket takes no other run's line and no person's.
    let other = exchange(&socket, r#"{"session":"another","event":"Stop"}"#);
    let person = exchange(&socket, r#"{"act":"cancel","task":1}"#);
    assert!(other.contains("names run another"), "{other}");
    assert!(person.contains("act: only a person sends it"), "{person}");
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
    let jail = fake_log(&setup, "bwrap.log");
    let run = &jail[1];
    assert!(!run.contains("--unshare-net"), "{run}");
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
    fs::write(setup.dir.join("fake/probe"), WAYS_ROUND).unwrap();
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
