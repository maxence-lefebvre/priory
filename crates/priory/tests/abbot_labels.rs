//! The `abbot` label is reserved: `priory request` and `priory add` refuse it.

#[allow(dead_code)]
mod harness;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Output;

const FACTORY: &str = "name = \"demo\"\n\n[request]\nworkflow = \"implement\"\nband = \"today\"\n";

const WORKFLOW: &str = r#"
start = "implement"

[[steps]]
id = "implement"
decides = "model"
agent = "implementer"
prompt = "Implement the issue."
effect = "reversible"
next = { passed = "done", failed = "stop" }
"#;

const AGENT: &str = "+++\ndescription = \"Implements one task.\"\nharness = \"claude-code\"\n+++\n";

const REFUSED: &str = "--label abbot is reserved: only an abbot's own triggers set it";

/// A factory folder named `name`, and the folder that holds it and its databases.
fn setup(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("abbot-labels")
        .join(name);
    let _ = fs::remove_dir_all(&dir);
    for (path, content) in [
        ("factory/factory.toml", FACTORY),
        ("factory/agents/implementer/agent.md", AGENT),
        ("factory/workflows/implement.toml", WORKFLOW),
    ] {
        let file = dir.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, content).unwrap();
    }
    dir
}

fn priory(dir: &Path, verb: &str, args: &[&str]) -> Output {
    harness::priory()
        .arg(verb)
        .arg(dir.join("factory"))
        .args(["--repo", "owner/repo"])
        .args(args)
        .env("HERDR_BUS_DB", dir.join("bus.db"))
        .env("PRIORY_DB", dir.join("priory.db"))
        .env("USER", "sam")
        .output()
        .unwrap()
}

#[test]
fn request_and_add_refuse_the_abbot_label_and_publish_nothing() {
    let dir = setup("refused");

    let requested = priory(
        &dir,
        "request",
        &[
            "--workflow",
            "implement",
            "--key",
            "docs-1",
            "--label",
            "abbot=bonjour",
            "Fix it",
        ],
    );
    let added = priory(&dir, "add", &["--label", "abbot=bonjour", "Fix it"]);

    for (verb, output) in [("request", requested), ("add", added)] {
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{verb} passed: {stderr}");
        assert!(stderr.contains(REFUSED), "{verb}: {stderr}");
    }
    assert!(!dir.join("bus.db").exists(), "a refused request published");
}

#[test]
fn request_still_takes_other_labels() {
    let dir = setup("other-labels");

    let output = priory(
        &dir,
        "request",
        &[
            "--workflow",
            "implement",
            "--key",
            "docs-1",
            "--label",
            "project=oss",
            "Fix it",
        ],
    );

    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}
