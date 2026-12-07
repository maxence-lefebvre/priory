#[allow(dead_code)]
#[path = "../harness/mod.rs"]
mod harness;
#[path = "../keep_busy_check/mod.rs"]
mod keep_busy_check;
#[path = "../log_compact/mod.rs"]
mod log_compact;
#[cfg(feature = "postgres")]
#[path = "../log_copy/mod.rs"]
mod log_copy;

use std::fs;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

const FACTORY: &str = r#"name = "demo""#;

const AGENT: &str = r#"+++
description = "Implements one task."
harness = "claude-code"
session = "per-task"
mcpServers = ["github"]
permissions = { defaultMode = "auto", allow = ["Bash(cargo test:*)", "Edit"], deny = ["Bash(git push:*)"] }
+++
# Implementation
Make the smallest correct change.
"#;

const TRIGGER: &str = r#"
source = "github"
repo = "owner/repo"
on = "issues.labeled"
filter = { label = "agent" }
workflow = "implement"
key = "issue.number"
"#;

const WORKFLOW: &str = r#"
start = "implement"

[[steps]]
id = "implement"
decides = "model"
agent = "implementer"
prompt = "Implement the issue."
effect = "reversible"
next = { passed = "approve-pr", failed = "stop" }

[[steps]]
id = "approve-pr"
decides = "human"
effect = "none"
approves = ["open-pr"]
options = ["open", "stop"]
next = { open = "open-pr", stop = "stop" }

[[steps]]
id = "open-pr"
decides = "code"
action = "open-pr"
effect = "irreversible"
next = { opened = "done", failed = "stop" }
"#;

const RUNNER: &str = r#"platform = { os = "linux" }"#;

fn valid() -> Vec<(&'static str, &'static str)> {
    vec![
        ("factory.toml", FACTORY),
        ("agents/implementer/agent.md", AGENT),
        ("triggers/agent-label.toml", TRIGGER),
        ("workflows/implement.toml", WORKFLOW),
        ("runners/desktop.toml", RUNNER),
    ]
}

fn factory(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("check")
        .join(name);
    let _ = fs::remove_dir_all(&dir);
    for (path, content) in files {
        let file = dir.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, content).unwrap();
    }
    dir
}

struct Outcome {
    code: i32,
    stdout: String,
    stderr: String,
}

fn check(dir: &Path) -> Outcome {
    let nowhere = Path::new(env!("CARGO_TARGET_TMPDIR")).join("no-herdr");
    check_with_herdr(dir, &nowhere)
}

fn check_with_herdr(dir: &Path, herdr: &Path) -> Outcome {
    let output = harness::priory()
        .arg("check")
        .arg(dir)
        .env("HERDR_APP_HOME", herdr)
        .output()
        .unwrap();
    Outcome {
        code: output.status.code().unwrap(),
        stdout: String::from_utf8(output.stdout).unwrap(),
        stderr: String::from_utf8(output.stderr).unwrap(),
    }
}

fn with<'a>(path: &'a str, content: &'a str) -> Vec<(&'a str, &'a str)> {
    let mut files: Vec<_> = valid()
        .into_iter()
        .filter(|(file, _)| *file != path)
        .collect();
    files.push((path, content));
    files
}

fn workflow_with(name: &str, from: &str, to: &str) -> Outcome {
    let workflow = WORKFLOW.replace(from, to);
    check(&factory(name, &with("workflows/implement.toml", &workflow)))
}

const LANES: &str = r#"fallback = "{team}/misc"

[[rules]]
key = "3D-600"
lane = "3D/mobile"

[[rules]]
branch = "*desktop*"
lane = "FND/desktop"
"#;

const PASSED: &str =
    "description = \"Passed.\"\non = \"result\"\nkind = \"outcome\"\nexpect = [\"passed\"]\n";

/// `pass` labeled cases, then `fail` ones, as a judge's evaluation file.
fn labeled(pass: usize, fail: usize) -> String {
    (0..pass + fail)
        .map(|n| {
            let verdict = if n < pass { "pass" } else { "fail" };
            format!("[[cases]]\nname = \"c{n}\"\nrequest = \"Add a flag.\"\ndiff = \"+flag\"\nverdict = \"{verdict}\"\n")
        })
        .collect()
}

/// A judge on `result`, with its prompt and ten labeled cases, as a plan's critic.
fn critic_files(on: &str) -> Vec<(&'static str, String)> {
    vec![
        (
            "scorers/critic.toml",
            format!(
                "description = \"The plan is sound.\"\non = \"{on}\"\nkind = \"judge\"\nmodel = \"opus\"\nprompt = \"critic.md\"\nevaluation = \"critic.eval.toml\"\n"
            ),
        ),
        ("scorers/critic.md", "Is the plan sound?\n".to_owned()),
        ("scorers/critic.eval.toml", labeled(5, 5)),
    ]
}

const MEMORIES_WORKFLOW: &str = "start = \"open\"\n\n[[steps]]\nid = \"open\"\ndecides = \"code\"\naction = \"open-memories-pr\"\neffect = \"irreversible\"\nautonomous = \"a person reviews the pull request before any memory merges\"\nnext = { opened = \"done\", unchanged = \"done\", failed = \"stop\" }\n";

mod agents;
mod caps;
mod cloud;
mod files;
mod machines;
mod options;
mod sandbox;
mod scorers;
mod settings;
mod skills;
mod steps;
mod triggers;
