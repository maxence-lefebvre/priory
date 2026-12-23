//! `priory daemon --once` beside a live daemon on the same state file: it refuses another factory
//! and leaves the live daemon's factory settings and rows alone.

#[allow(dead_code)]
mod harness;
#[allow(dead_code)]
mod tmux_dir;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};
use tmux_dir::TmuxDir;

/// A live factory of two runners, one named after this machine, and a scratch factory of none.
struct Setup {
    dir: PathBuf,
    host: String,
    tmux: TmuxDir,
    daemon: Option<Child>,
}

impl Setup {
    fn new(name: &str) -> Self {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("once-beside")
            .join(name);
        priory_runtime::runtime::remove_sealed(&dir);
        let host = priory_runtime::room::hostname().expect("this machine has a hostname");
        for (path, content) in [
            ("live/factory.toml", "name = \"live\"\n"),
            (
                &format!("live/runners/{host}.toml"),
                "platform = { os = \"linux\" }\n",
            ),
            ("live/runners/other.toml", "platform = { os = \"linux\" }\n"),
            ("scratch/factory.toml", "name = \"scratch\"\n"),
        ] {
            let file = dir.join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, content).unwrap();
        }
        fs::create_dir_all(dir.join("home")).unwrap();
        let tmux = TmuxDir::new(&dir);
        Setup {
            dir,
            host,
            tmux,
            daemon: None,
        }
    }

    fn command(&self, home: &str) -> Command {
        let mut command = harness::priory();
        command
            .env_remove("TMUX")
            .env("TMUX_TMPDIR", self.tmux.path())
            .env("XDG_RUNTIME_DIR", self.tmux.path())
            .env("HERDR_BUS_DB", self.dir.join("bus.db"))
            .env("PRIORY_DB", self.dir.join("priory.db"))
            .env("PRIORY_HOME", self.dir.join(home));
        command
    }

    /// Starts the live factory's daemon and waits until it holds its lock and names its runner.
    fn start(&mut self) {
        let daemon = self
            .command("home")
            .arg("daemon")
            .arg(self.dir.join("live"))
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        self.daemon = Some(daemon);
        let deadline = Instant::now() + Duration::from_secs(60);
        while !(priory_runtime::runtime::daemon_locked(&self.dir.join("home"))
            && self.runner().as_deref() == Some(self.host.as_str()))
        {
            let exited = self.daemon.as_mut().unwrap().try_wait().unwrap();
            assert!(exited.is_none(), "the live daemon exited: {exited:?}");
            assert!(Instant::now() < deadline, "the live daemon never started");
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    fn stop(&mut self) {
        if let Some(mut daemon) = self.daemon.take() {
            let _ = daemon.kill();
            let _ = daemon.wait();
        }
    }

    fn once(&self, factory: &str, home: &str) -> Output {
        self.command(home)
            .arg("daemon")
            .arg(self.dir.join(factory))
            .arg("--once")
            .output()
            .unwrap()
    }

    fn db(&self) -> rusqlite::Connection {
        rusqlite::Connection::open(self.dir.join("priory.db")).unwrap()
    }

    fn runner(&self) -> Option<String> {
        let db = rusqlite::Connection::open(self.dir.join("priory.db")).ok()?;
        db.query_row("SELECT name FROM runner WHERE id = 1", [], |row| row.get(0))
            .ok()
    }

    fn folder(&self, factory: &str) -> String {
        fs::canonicalize(self.dir.join(factory))
            .unwrap()
            .display()
            .to_string()
    }
}

impl Drop for Setup {
    fn drop(&mut self) {
        self.stop();
    }
}

fn refuses(setup: &Setup, output: &Output) {
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{stderr}");
    for named in [
        setup.folder("live"),
        setup.folder("scratch"),
        "PRIORY_DB".to_owned(),
    ] {
        assert!(stderr.contains(&named), "no {named} in: {stderr}");
    }
    assert!(stderr.contains("--once changed nothing"), "{stderr}");
    assert_eq!(setup.runner().as_deref(), Some(setup.host.as_str()));
}

#[test]
fn once_with_another_factory_beside_a_live_daemon_refuses_and_keeps_its_runner() {
    let mut setup = Setup::new("another");
    setup.start();

    let output = setup.once("scratch", "home");

    refuses(&setup, &output);
}

#[test]
fn once_with_another_factory_and_another_home_still_finds_the_live_daemon() {
    let mut setup = Setup::new("another-home");
    setup.start();

    let output = setup.once("scratch", "scratch-home");

    refuses(&setup, &output);
}

#[test]
fn once_with_the_same_factory_beside_a_live_daemon_routes_and_leaves_its_settings() {
    let mut setup = Setup::new("same");
    setup.start();
    setup
        .db()
        .execute("UPDATE pattern_least SET least = 99 WHERE id = 1", [])
        .unwrap();

    let output = setup.once("live", "home");

    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let least: i64 = setup
        .db()
        .query_row("SELECT least FROM pattern_least WHERE id = 1", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(least, 99);
    assert_eq!(setup.runner().as_deref(), Some(setup.host.as_str()));
}

#[test]
fn once_with_no_live_daemon_writes_its_own_factory_as_before() {
    let mut setup = Setup::new("alone");
    setup.start();
    setup.stop();

    let output = setup.once("scratch", "home");

    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(setup.runner(), None);
}
