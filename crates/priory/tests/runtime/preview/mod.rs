//! A person's preview of a task's app: `priory preview TASK` (docs/daemon/previews.md).

use super::*;
use std::io::{Read as _, Write as _};

/// An app that records its process and environment, then serves its worktree on `PORT`.
const APP: &str = "#!/bin/sh\nhere=$(dirname \"$0\")\nenv > \"$here/app.env\"\necho $$ > \"$here/app.pid\"\n\
exec python3 -m http.server \"$PORT\" --bind 127.0.0.1\n";

const TOKEN_VALUE: &str = "fake-serve-token-for-previews";

impl Setup {
    /// A factory with a preview on a free loopback port, and task 1 running, held at its turn.
    fn previewing(name: &str) -> (Setup, u16) {
        Setup::previewing_with(name, APP, false)
    }

    /// As `previewing`, with the app `script`, and with no systemd user manager when `bare`.
    fn previewing_with(name: &str, script: &str, bare: bool) -> (Setup, u16) {
        let mut setup = Setup::new(name);
        if bare {
            fs::write(setup.dir.join("fake/no-systemd"), "").unwrap();
        }
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        fs::write(
            setup.dir.join("factory/factory.toml"),
            format!(
                "name = \"demo\"\n\n[serve]\nlisten = \"127.0.0.1:0\"\ntoken_env = \"TEST_TOKEN\"\n\n[preview]\ncommand = \"app\"\nlisten = \"127.0.0.1:{port}\"\n"
            ),
        )
        .unwrap();
        let app = setup.dir.join("factory/app");
        let script = script
            .replace("@PRIORY@", env!("CARGO_BIN_EXE_priory"))
            .replace("@HOME@", &setup.dir.join("home").display().to_string())
            .replace("@RUNTIME@", &setup.tmux.path().display().to_string())
            .replace("@DB@", &setup.dir.join("priory.db").display().to_string());
        fs::write(&app, script).unwrap();
        fs::set_permissions(&app, fs::Permissions::from_mode(0o755)).unwrap();
        setup.calls(&[result("passed")]);
        setup.hold("hold-call");
        setup.publish(&requested(42));
        setup.start_with(
            Path::new(env!("CARGO_BIN_EXE_priory")),
            &[("TEST_TOKEN", TOKEN_VALUE)],
        );
        setup.written("fake/submitted");
        (setup, port)
    }

    /// `priory preview 1`'s secret, from the address it prints, once a daemon listens.
    fn preview(&self) -> String {
        let deadline = Instant::now() + Duration::from_secs(60);
        let output = loop {
            let output = self.priory(&["preview", "1"]);
            let listens = !String::from_utf8_lossy(&output.stderr).contains("no priory daemon");
            if listens || Instant::now() > deadline {
                break output;
            }
            std::thread::sleep(Duration::from_millis(100));
        };
        assert!(output.status.success(), "{output:?}");
        let text = String::from_utf8(output.stdout).unwrap();
        let address = text.lines().next().unwrap();
        address.rsplit_once("/_priory/").unwrap().1.to_owned()
    }

    /// The app's process, once it started.
    fn app(&self) -> u32 {
        self.written("factory/app.pid");
        fs::read_to_string(self.dir.join("factory/app.pid"))
            .unwrap()
            .trim()
            .parse()
            .unwrap()
    }
}

/// Sends `head` to `port` and returns the status and the whole reply.
fn ask(port: u16, head: &str) -> (u16, String) {
    let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream.write_all(head.as_bytes()).unwrap();
    let mut reply = Vec::new();
    stream.read_to_end(&mut reply).unwrap();
    let reply = String::from_utf8_lossy(&reply).into_owned();
    let status = reply
        .get(9..12)
        .and_then(|code| code.parse().ok())
        .unwrap_or(0);
    (status, reply)
}

/// `ask` until the preview answers `want`.
fn ask_until(port: u16, head: &str, want: u16) -> (u16, String) {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let reply = std::net::TcpStream::connect(("127.0.0.1", port))
            .ok()
            .map(|_| ask(port, head));
        if let Some(reply) = reply.filter(|(status, _)| *status == want) {
            return reply;
        }
        assert!(
            Instant::now() < deadline,
            "{port} never answered {want} to {head}"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Whether process `pid` still runs: a zombie does not.
fn alive(pid: u32) -> bool {
    fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| {
        stat.rsplit_once(") ")
            .is_some_and(|(_, rest)| !rest.starts_with('Z'))
    })
}

fn until_gone(pid: u32) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while alive(pid) {
        assert!(Instant::now() < deadline, "the app {pid} still runs");
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn get(path: &str, cookie: Option<&str>) -> String {
    let cookie = cookie.map_or(String::new(), |secret| {
        format!("Cookie: theme=dark; priory_preview={secret}\r\n")
    });
    format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\n{cookie}Connection: close\r\n\r\n")
}

#[test]
fn a_preview_serves_its_app_only_behind_its_secret_and_stops_on_request() {
    let (setup, port) = Setup::previewing("preview-secret");

    let secret = setup.preview();
    let app = setup.app();

    let (status, reply) = ask_until(port, &get(&format!("/_priory/{secret}"), None), 303);
    assert!(
        reply.contains(&format!(
            "Set-Cookie: priory_preview={secret}; HttpOnly; SameSite=Strict"
        )),
        "{reply}"
    );
    assert_eq!(status, 303);
    let (status, reply) = ask_until(port, &get("/README.md", Some(&secret)), 200);
    assert!(reply.ends_with("demo\n"), "{reply}");
    assert_eq!(status, 200);
    for refused in [
        get("/README.md", None),
        get("/README.md", Some("wrong")),
        get("/_priory/wrong", None),
        format!(
            "GET http://127.0.0.1:22/ HTTP/1.1\r\nHost: x\r\nCookie: priory_preview={secret}\r\n\r\n"
        ),
        format!("CONNECT 127.0.0.1:22 HTTP/1.1\r\nCookie: priory_preview={secret}\r\n\r\n"),
    ] {
        let (status, _) = ask(port, &refused);
        assert!(status == 400 || status == 403, "{refused} got {status}");
    }
    let env = fs::read_to_string(setup.dir.join("factory/app.env")).unwrap();
    assert!(!env.contains(TOKEN_VALUE), "{env}");
    assert!(env.lines().any(|line| line == "PRIORY_TASK=1"), "{env}");

    let again = setup.preview();
    ask_until(port, &get("/README.md", Some(&secret)), 403);
    ask_until(port, &get("/README.md", Some(&again)), 200);
    assert_eq!(setup.app(), app, "a second start keeps the app");

    let files = setup.dir.join("home/previews");
    assert!(files.join("1.home").is_dir());
    assert!(files.join("1.log").is_file());

    let stopped = setup.priory(&["preview", "1", "--stop"]);
    assert!(stopped.status.success(), "{stopped:?}");
    until_gone(app);
    let deadline = Instant::now() + Duration::from_secs(60);
    while files.join("1.home").exists() || files.join("1.log").exists() {
        assert!(Instant::now() < deadline, "the preview's home or log stays");
        std::thread::sleep(Duration::from_millis(100));
    }
    let deadline = Instant::now() + Duration::from_secs(60);
    while std::net::TcpStream::connect(("127.0.0.1", port)).is_ok() {
        assert!(Instant::now() < deadline, "the preview still listens");
        std::thread::sleep(Duration::from_millis(100));
    }
    setup.release("hold-call");
}

#[test]
fn a_preview_stops_when_its_task_ends() {
    let (setup, port) = Setup::previewing("preview-task-ends");
    let secret = setup.preview();
    let app = setup.app();
    ask_until(port, &get("/README.md", Some(&secret)), 200);

    setup.release("hold-call");
    setup.until("tasks", |rows| rows[0][4] == "done");

    until_gone(app);
    let refused = setup.priory(&["preview", "1"]);
    assert_eq!(
        String::from_utf8_lossy(&refused.stderr),
        "priory preview: task 1 is done\n"
    );
}

#[test]
fn a_crashed_daemon_leaves_no_app_and_the_next_one_previews_again() {
    let (mut setup, port) = Setup::previewing("preview-crash");
    setup.preview();
    let app = setup.app();

    setup.crash();

    until_gone(app);
    assert!(std::net::TcpStream::connect(("127.0.0.1", port)).is_err());
    fs::remove_file(setup.dir.join("factory/app.pid")).unwrap();
    setup.start_with(
        Path::new(env!("CARGO_BIN_EXE_priory")),
        &[("TEST_TOKEN", TOKEN_VALUE)],
    );
    let secret = setup.preview();
    ask_until(port, &get("/README.md", Some(&secret)), 200);
    let app = setup.app();
    setup.crash();
    until_gone(app);
}

#[test]
fn a_run_cannot_start_a_preview_nor_can_a_person_without_room() {
    let (setup, port) = Setup::previewing("preview-refused");
    let session = setup.rows("runs")[0][4].clone();
    let mut command = setup.command(env!("CARGO_BIN_EXE_priory"));
    command.args(["preview", "1"]);
    let mut unset = setup.command("env");
    unset.args([
        "-u",
        "PRIORY_SESSION",
        env!("CARGO_BIN_EXE_priory"),
        "preview",
        "1",
    ]);

    let inside = setup.in_pane(&session, &command).output();
    let hidden = setup.in_pane(&session, &unset).output();
    setup.memory(0);
    let short = setup.priory(&["preview", "1"]);

    assert_eq!(
        String::from_utf8_lossy(&inside.stderr),
        "priory preview: only a person runs it, and this shell is a run's (PRIORY_SESSION is set)\n"
    );
    let hidden = String::from_utf8_lossy(&hidden.stderr);
    // The command reads its parents too, so it refuses before the daemon would.
    assert_eq!(
        hidden,
        "priory preview: only a person runs it, and this shell is a run's (a parent process sets PRIORY_SESSION)\n"
    );
    let short = String::from_utf8_lossy(&short.stderr);
    assert!(
        short.starts_with("priory preview: task 1's preview needs 1 GB of memory, and the room check waits for room"),
        "{short}"
    );
    assert!(
        !setup.dir.join("factory/app.pid").exists(),
        "an app started"
    );
    assert!(std::net::TcpStream::connect(("127.0.0.1", port)).is_err());
    setup.memory(60);
    setup.release("hold-call");
}

#[test]
fn a_factory_without_a_preview_table_previews_nothing() {
    let mut setup = Setup::new("preview-unset");
    setup.calls(&[result("passed")]);
    setup.hold("hold-call");
    setup.publish(&requested(42));
    setup.start();
    setup.written("fake/submitted");

    let refused = setup.priory(&["preview", "1"]);

    assert_eq!(
        String::from_utf8_lossy(&refused.stderr),
        "priory preview: the factory has no `[preview]` table: add one to factory.toml to preview a task\n"
    );
    setup.release("hold-call");
}

/// An app that, before it serves, sends a person's line as itself, and again from a child with an
/// empty environment but for where the daemon's home and socket are.
const PERSON: &str = "#!/bin/sh\nhere=$(dirname \"$0\")\n\
XDG_RUNTIME_DIR=@RUNTIME@ PRIORY_HOME=@HOME@ PRIORY_DB=@DB@ @PRIORY@ cancel 1 > \"$here/itself.out\" 2>&1\n\
env -i XDG_RUNTIME_DIR=@RUNTIME@ PRIORY_HOME=@HOME@ PRIORY_DB=@DB@ @PRIORY@ cancel 1 > \"$here/cleared.out\" 2>&1\n\
env > \"$here/app.env\"\necho $$ > \"$here/app.pid\"\n\
exec python3 -m http.server \"$PORT\" --bind 127.0.0.1\n";

#[test]
fn the_app_and_a_child_with_an_empty_environment_are_no_person() {
    let (setup, port) = Setup::previewing_with("preview-no-person", PERSON, false);

    let secret = setup.preview();
    setup.app();

    let itself = fs::read_to_string(setup.dir.join("factory/itself.out")).unwrap();
    assert_eq!(
        itself,
        "priory cancel: only a person runs it, and this shell is a run's (PRIORY_COMMAND is set)\n"
    );
    let cleared = fs::read_to_string(setup.dir.join("factory/cleared.out")).unwrap();
    // The command reads its parents too, so it refuses before the daemon would. The daemon's own
    // check of a cleared child is the unit test in peer.rs.
    assert_eq!(
        cleared,
        "priory cancel: only a person runs it, and this shell is a run's (a parent process sets PRIORY_COMMAND)\n"
    );
    ask_until(port, &get("/README.md", Some(&secret)), 200);
    assert_ne!(
        setup.rows("tasks")[0][4],
        "dropped",
        "the app dropped the task"
    );
    // The fake systemd-run passes the slice it was given to the app, as a scope would put it there.
    let env = fs::read_to_string(setup.dir.join("factory/app.env")).unwrap();
    assert!(
        env.lines().any(|line| line == "PRIORY_COMMAND=preview 1"),
        "{env}"
    );
    for bus in ["XDG_RUNTIME_DIR=", "DBUS_SESSION_BUS_ADDRESS="] {
        assert!(!env.lines().any(|line| line.starts_with(bus)), "{env}");
    }
    assert!(
        env.lines()
            .any(|line| line.starts_with("FAKE_SCOPE=") && line.ends_with(".slice")),
        "{env}"
    );
    setup.release("hold-call");
}

#[test]
fn a_runner_without_systemd_starts_no_preview_and_says_why() {
    let (setup, port) = Setup::previewing_with("preview-no-systemd", APP, true);

    let deadline = Instant::now() + Duration::from_secs(60);
    let refused = loop {
        let output = setup.priory(&["preview", "1"]);
        let listens = !String::from_utf8_lossy(&output.stderr).contains("no priory daemon");
        if listens || Instant::now() > deadline {
            break output;
        }
        std::thread::sleep(Duration::from_millis(100));
    };

    assert_eq!(refused.status.code(), Some(1), "{refused:?}");
    let stderr = String::from_utf8_lossy(&refused.stderr);
    assert!(
        stderr.starts_with("priory preview: task 1's preview did not start: this runner has no systemd user manager"),
        "{stderr}"
    );
    assert!(
        !setup.dir.join("factory/app.pid").exists(),
        "an app started"
    );
    assert!(std::net::TcpStream::connect(("127.0.0.1", port)).is_err());
    setup.release("hold-call");
}

/// An app whose command fails before it listens.
const FAILS: &str = "#!/bin/sh\necho starting\necho the database is not there >&2\nexit 3\n";

#[test]
fn an_app_that_ends_before_it_answers_gives_no_address_and_says_why() {
    let (setup, port) = Setup::previewing_with("preview-app-fails", FAILS, false);

    let deadline = Instant::now() + Duration::from_secs(60);
    let refused = loop {
        let output = setup.priory(&["preview", "1"]);
        let listens = !String::from_utf8_lossy(&output.stderr).contains("no priory daemon");
        if listens || Instant::now() > deadline {
            break output;
        }
        std::thread::sleep(Duration::from_millis(100));
    };

    assert_eq!(refused.status.code(), Some(1), "{refused:?}");
    assert_eq!(String::from_utf8_lossy(&refused.stdout), "");
    assert_eq!(
        String::from_utf8_lossy(&refused.stderr),
        "priory preview: task 1's preview did not start: its command ended: the database is not there\n"
    );
    let log = fs::read_to_string(setup.dir.join("daemon.log")).unwrap();
    assert!(
        log.contains("preview 1 stopped: its command ended: the database is not there"),
        "{log}"
    );
    assert!(std::net::TcpStream::connect(("127.0.0.1", port)).is_err());
    setup.release("hold-call");
}
