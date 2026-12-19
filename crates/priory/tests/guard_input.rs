//! `priory hook PreToolUse` reads a `gh api --input` file only inside the worktree or the temp
//! directory, and never puts its text in a denial.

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
        (review("missing.json"), "gh-pr-approve"),
        (review("-"), "gh-pr-approve"),
    ];
    for (command, guard) in cases {
        assert_eq!(denied_guard(&dir, &repo, &command), guard, "{command}");
    }
}
