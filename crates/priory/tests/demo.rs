#[allow(dead_code)]
mod harness;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

#[test]
fn the_demo_sends_answers_to_both_other_runners_asks() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("demo");
    priory_runtime::runtime::remove_sealed(&dir);
    fs::create_dir_all(&dir).unwrap();
    // serve.sh ends by serving for 15 minutes, which this stand-in for its binary skips.
    let bin = dir.join("priory");
    let real = env!("CARGO_BIN_EXE_priory");
    fs::write(
        &bin,
        format!("#!/bin/sh\n[ \"$1\" = serve ] && exit 0\nexec '{real}' \"$@\"\n"),
    )
    .unwrap();
    fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
    let demo = dir.join("demo");

    let seeded = harness::command("sh")
        .arg(root.join("scripts/demo/serve.sh"))
        .arg(&demo)
        .arg(&bin)
        .output()
        .unwrap();
    assert!(seeded.status.success(), "{seeded:?}");

    // The README's screenshots come from this seed, so it holds only the states R4.1 names.
    let listed = harness::command(real)
        .args(["tasks", "--json"])
        .env("PRIORY_DB", demo.join("state.db"))
        .env("PRIORY_HOME", demo.join("home"))
        .output()
        .unwrap();
    assert!(listed.status.success(), "{listed:?}");
    let tasks: serde_json::Value = serde_json::from_slice(&listed.stdout).unwrap();
    let states = [
        "queued", "held", "ready", "running", "asleep", "blocked", "done", "failed", "dropped",
    ];
    for task in tasks["tasks"].as_array().unwrap() {
        // Another runner's task carries its hold, not a state.
        let Some(state) = task["state"].as_str() else {
            continue;
        };
        assert!(states.contains(&state), "task {} is {state}", task["id"]);
    }

    for (ask, option, revision, runner) in [
        ("laptop:4", "split it", "2", "laptop"),
        ("desktop:12", "approved", "1", "desktop"),
    ] {
        let sent = harness::command(real)
            .args(["answer"])
            .arg(demo.join("factory"))
            .args([ask, option, "--revision", revision])
            .env("PRIORY_DB", demo.join("state.db"))
            .env("PRIORY_HOME", demo.join("home"))
            .output()
            .unwrap();
        assert!(sent.status.success(), "{sent:?}");
        assert!(
            String::from_utf8_lossy(&sent.stdout).contains(&format!("sent to {runner}")),
            "{sent:?}"
        );
    }
}

/// Kills the demo's server when the test ends, even when it panics. `timeout` passes the TERM on to
/// the server, and the demo's folds end with it.
struct Serving(std::process::Child);

impl Drop for Serving {
    fn drop(&mut self) {
        let _ = harness::command("kill")
            .arg(self.0.id().to_string())
            .status();
        let _ = self.0.wait();
    }
}

/// `GET path` on the demo, or `None` while it does not answer `200` yet.
fn read(port: u16, path: &str) -> Option<serde_json::Value> {
    use std::io::{Read, Write};
    let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).ok()?;
    stream
        .set_read_timeout(Some(std::time::Duration::from_secs(20)))
        .ok()?;
    let request = format!(
        "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer demo-token\r\nConnection: close\r\n\r\n"
    );
    stream.write_all(request.as_bytes()).ok()?;
    let mut reply = String::new();
    stream.read_to_string(&mut reply).ok()?;
    let (head, body) = reply.split_once("\r\n\r\n")?;
    head.starts_with("HTTP/1.1 200")
        .then(|| serde_json::from_str(body).ok())?
}

#[test]
fn the_demo_reads_eng_212s_diff_and_description_from_its_own_github() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("demo-github");
    priory_runtime::runtime::remove_sealed(&dir);
    fs::create_dir_all(&dir).unwrap();
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let _serving = Serving(
        harness::command("sh")
            .arg(root.join("scripts/demo/serve.sh"))
            .arg(dir.join("demo"))
            .arg(env!("CARGO_BIN_EXE_priory"))
            .env("PORT", port.to_string())
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap(),
    );

    // The first read starts the fetch, and a later one answers from it.
    let mut last = serde_json::Value::Null;
    for _ in 0..120 {
        if let Some(task) = read(port, "/api/tasks/1") {
            last = task["diff"].clone();
            if last["state"] == "ready" {
                break;
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
    assert_eq!(last["state"], "ready", "{last}");
    assert_eq!(last["source"], "pull_request", "{last}");
    assert_eq!(last["files"], 40, "{last}");

    let description = read(port, "/api/tasks/1/description").unwrap();
    assert_eq!(description["state"], "ready", "{description}");
    assert_eq!(description["source"], "github", "{description}");
    assert_eq!(description["head"], last["head"], "{description}");
    assert!(
        description["body"].as_str().unwrap().starts_with("## Why"),
        "{description}"
    );
}
