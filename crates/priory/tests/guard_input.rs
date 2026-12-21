//! `priory hook PreToolUse` reads a `gh api --input` file only inside the worktree or the temp
//! directory, never puts its text in a denial, and makes `gh` send the bytes it read.

#[allow(dead_code)]
mod harness;

use serde_json::{Value, json};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Stdio;

fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    priory_runtime::runtime::remove_sealed(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// The guard that the hook, with no daemon to ask, names in its denial of `command` run in `cwd`.
fn denied_guard(dir: &Path, cwd: &Path, command: &str) -> String {
    let input = json!({ "session_id": "8f3c2a10", "tool_name": "Bash",
        "tool_input": { "command": command }, "cwd": cwd });
    let mut hook = harness::priory()
        .args(["hook", "PreToolUse"])
        .env_remove("PRIORY_SESSION")
        .env_remove("PRIORY_GUARD")
        .env("PRIORY_HOME", dir.join("home"))
        .env("PRIORY_DB", dir.join("priory.db"))
        .env("XDG_RUNTIME_DIR", dir)
        .env("TMPDIR", dir.join("tmp"))
        .current_dir(cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    hook.stdin
        .take()
        .unwrap()
        .write_all(input.to_string().as_bytes())
        .unwrap();
    let output = hook.wait_with_output().unwrap();
    let printed: Value = serde_json::from_slice(&output.stdout).unwrap();
    let reason = printed["hookSpecificOutput"]["permissionDecisionReason"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(!reason.contains("SECRET-NOTE"), "{reason}");
    let (_, rest) = reason
        .split_once("(guard `")
        .unwrap_or_else(|| panic!("{reason}"));
    rest.split('`').next().unwrap().to_owned()
}

#[test]
fn the_hook_reads_an_input_file_only_inside_the_worktree_or_temp_dir() {
    let dir = scratch("guard-input-files");
    let repo = dir.join("repo");
    let outside = dir.join("outside");
    for folder in [&repo, &outside, &dir.join("tmp")] {
        std::fs::create_dir_all(folder).unwrap();
    }
    let init = harness::command("git")
        .args(["init", "-q"])
        .current_dir(&repo)
        .status()
        .unwrap();
    assert!(init.success());
    let pending = r#"{"body":"SECRET-NOTE","comments":[{"path":"a.rs","line":1,"body":"x"}]}"#;
    let approving = r#"{"body":"SECRET-NOTE","event":"APPROVE"}"#;
    std::fs::write(repo.join("pending.json"), pending).unwrap();
    std::fs::write(repo.join("approve.json"), approving).unwrap();
    std::fs::write(dir.join("tmp/pending.json"), pending).unwrap();
    std::fs::write(outside.join("pending.json"), pending).unwrap();
    let mut large = pending.trim_end_matches('}').to_owned();
    large.push_str(&format!(r#","pad":"{}"}}"#, "x".repeat(1 << 20)));
    std::fs::write(repo.join("large.json"), large).unwrap();
    let mut over = pending.trim_end_matches('}').to_owned();
    over.push_str(&format!(r#","pad":"{}"}}"#, "x".repeat(101 * 1024)));
    std::fs::write(repo.join("over.json"), over).unwrap();
    std::os::unix::fs::symlink(outside.join("pending.json"), repo.join("link.json")).unwrap();

    let review = |input: &str| format!("gh api repos/o/r/pulls/12/reviews --input {input}");
    let tmp = dir.join("tmp/pending.json");
    let away = outside.join("pending.json");
    let cases = [
        (review("pending.json"), "gh-api-write"),
        (review(&tmp.display().to_string()), "gh-api-write"),
        (review("approve.json"), "gh-pr-approve"),
        (review(&away.display().to_string()), "gh-pr-approve"),
        (review("link.json"), "gh-pr-approve"),
        (review("large.json"), "gh-pr-approve"),
        (review("over.json"), "gh-pr-approve"),
        (review("missing.json"), "gh-pr-approve"),
        (review("-"), "gh-pr-approve"),
    ];
    for (command, guard) in cases {
        assert_eq!(denied_guard(&dir, &repo, &command), guard, "{command}");
    }
}

/// A daemon that allows every call: it answers each line it reads with `Ok`.
fn allowing_daemon(dir: &Path) {
    let socket = priory_runtime::runtime::socket_in(Some(dir), &dir.join("home"));
    std::fs::create_dir_all(socket.parent().unwrap()).unwrap();
    let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            std::thread::spawn(move || {
                let mut line = String::new();
                let mut reader = std::io::BufReader::new(&stream);
                if std::io::BufRead::read_line(&mut reader, &mut line).is_ok() {
                    let _ = stream.write_all(b"{\"Ok\":\"\"}\n");
                }
            });
        }
    });
}

/// What the hook prints, with a daemon that allows every call, for the Bash call `tool_input` run
/// in `repo`: `Null` when it prints nothing.
fn allowed_output(dir: &Path, repo: &Path, tool_input: Value) -> Value {
    let input = json!({ "session_id": "8f3c2a10", "tool_name": "Bash", "cwd": repo,
        "tool_input": tool_input });
    let mut hook = harness::priory()
        .args(["hook", "PreToolUse"])
        .env_remove("PRIORY_SESSION")
        .env_remove("PRIORY_GUARD")
        .env("PRIORY_HOME", dir.join("home"))
        .env("PRIORY_DB", dir.join("priory.db"))
        .env("XDG_RUNTIME_DIR", dir)
        .env("TMPDIR", dir.join("tmp"))
        .current_dir(repo)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    hook.stdin
        .take()
        .unwrap()
        .write_all(input.to_string().as_bytes())
        .unwrap();
    let output = hook.wait_with_output().unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    match stdout.trim() {
        "" => Value::Null,
        text => serde_json::from_str(text).unwrap_or_else(|_| panic!("{text}")),
    }
}

/// A scratch folder with a `repo`, a `home` and a `tmp`, and a daemon that allows every call.
fn allowing(name: &str) -> (PathBuf, PathBuf) {
    let dir = scratch(name);
    let repo = dir.join("repo");
    for folder in [&repo, &dir.join("home"), &dir.join("tmp")] {
        std::fs::create_dir_all(folder).unwrap();
    }
    allowing_daemon(&dir);
    (dir, repo)
}

#[test]
fn the_hook_allows_only_a_pending_review_it_can_send_itself() {
    let (dir, repo) = allowing("guard-input-scope");
    let pending = r#"{"body":"x","comments":[{"path":"a.rs","line":1,"body":"y"}]}"#;
    std::fs::write(repo.join("pending.json"), pending).unwrap();
    std::fs::write(repo.join("approve.json"), r#"{"event":"APPROVE"}"#).unwrap();
    std::fs::write(repo.join("issue.json"), r#"{"title":"t"}"#).unwrap();
    let decision = |tool_input: Value| {
        let printed = allowed_output(&dir, &repo, tool_input);
        printed["hookSpecificOutput"]["permissionDecision"].clone()
    };
    let allowed = [
        "gh api repos/o/r/pulls/12/reviews --input pending.json",
        "gh api repositories/9/pulls/12/reviews --input pending.json",
    ];
    for command in allowed {
        assert_eq!(
            decision(json!({ "command": command })),
            "allow",
            "{command}"
        );
    }
    let unsandboxed = json!({ "command": allowed[0], "dangerouslyDisableSandbox": true });
    let printed = allowed_output(&dir, &repo, unsandboxed);
    assert_eq!(
        printed["hookSpecificOutput"]["permissionDecision"],
        Value::Null,
        "{printed}"
    );
    assert_eq!(
        printed["hookSpecificOutput"]["updatedInput"],
        Value::Null,
        "{printed}"
    );
    for command in [
        "gh api repos/o/r/issues --input issue.json",
        "gh api repos/o/r/pulls/12/reviews --input approve.json",
        "gh api repos/o/r/pulls/12/reviews --input pending.json 2>&1",
    ] {
        assert_eq!(
            decision(json!({ "command": command })),
            Value::Null,
            "{command}"
        );
    }
}

#[test]
fn an_allowed_input_call_sends_the_bytes_the_hook_read_even_after_the_file_changes() {
    let dir = scratch("guard-input-pinned");
    let repo = dir.join("repo");
    let bin = dir.join("bin");
    for folder in [&repo, &bin, &dir.join("home"), &dir.join("tmp")] {
        std::fs::create_dir_all(folder).unwrap();
    }
    let pending = r#"{"body":"it's pending","comments":[{"path":"a.rs","line":1,"body":"x"}]}"#;
    std::fs::write(repo.join("review.json"), pending).unwrap();
    allowing_daemon(&dir);
    let command = "gh api repos/o/r/pulls/12/reviews --input review.json";
    let input = json!({ "session_id": "8f3c2a10", "tool_name": "Bash", "cwd": repo,
        "tool_input": { "command": command, "description": "Post a pending review" } });
    let mut hook = harness::priory()
        .args(["hook", "PreToolUse"])
        .env_remove("PRIORY_SESSION")
        .env_remove("PRIORY_GUARD")
        .env("PRIORY_HOME", dir.join("home"))
        .env("PRIORY_DB", dir.join("priory.db"))
        .env("XDG_RUNTIME_DIR", &dir)
        .env("TMPDIR", dir.join("tmp"))
        .current_dir(&repo)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    hook.stdin
        .take()
        .unwrap()
        .write_all(input.to_string().as_bytes())
        .unwrap();
    let output = hook.wait_with_output().unwrap();
    let printed: Value = serde_json::from_slice(&output.stdout)
        .unwrap_or_else(|_| panic!("{}", String::from_utf8_lossy(&output.stdout)));
    let specific = &printed["hookSpecificOutput"];
    assert_eq!(specific["permissionDecision"], "allow", "{printed}");
    assert_eq!(
        specific["updatedInput"]["description"],
        "Post a pending review"
    );
    let rewritten = specific["updatedInput"]["command"].as_str().unwrap();
    assert!(rewritten.ends_with("'--input' '-'"), "{rewritten}");
    assert!(rewritten.starts_with("builtin printf '%s' "), "{rewritten}");
    assert!(rewritten.contains(" | command 'gh' "), "{rewritten}");

    // A writer that swaps the file after the hook read it changes nothing `gh` sends.
    std::fs::write(repo.join("review.json"), r#"{"event":"APPROVE"}"#).unwrap();
    let gh = bin.join("gh");
    std::fs::write(&gh, "#!/bin/sh\ncat\n").unwrap();
    let executable = <std::fs::Permissions as std::os::unix::fs::PermissionsExt>::from_mode(0o755);
    std::fs::set_permissions(&gh, executable).unwrap();
    let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap());
    let sent = harness::command("bash")
        .args(["-c", rewritten])
        .env("PATH", path)
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(sent.status.success());
    assert_eq!(String::from_utf8_lossy(&sent.stdout), pending);
}
