//! The verbs only a person runs refuse inside a run, whose pane sets `PRIORY_SESSION`, and in a
//! command of a task's folder, which sets `PRIORY_COMMAND`.

#[allow(dead_code)]
mod harness;

use std::path::Path;

#[test]
fn a_person_verb_refuses_inside_a_run() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("person");
    priory_runtime::runtime::remove_sealed(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for args in [
        &["answer", "--revision", "1", "12", "approve"][..],
        &["dismiss", "12"],
        &["release", "7"],
        &["autopilot", "on", "--for", "1h"],
        &["autopilot", "off"],
        &["quiet", "--for", "1h"],
        &["quiet", "--off"],
        &["give", "github:owner/repo#1", "b"],
        &["eval", "prompts/review.md"],
        &["bench", "replay", "cases/eng-412", "--budget", "5"],
        &[
            "bench",
            "benchmarks/implement.toml",
            "--base",
            "main",
            "--head",
            "HEAD",
            "--budget",
            "5",
        ],
        &["report", "pick", "3", "skip", "--expected", "2"],
        &["label", "7", "wrong", "--clear"],
        &["memories", "accept", "3"],
        &["memories", "drop", ".", "3"],
        &["score", "--calibrate", "review", "--budget", "5"],
        &["score", ".", "--calibrate=review", "--budget", "5"],
        &["batch", "edit", "2", "--expected", "1", "--drop", "4"],
        &["patterns", "close", "1a2b3c4d"],
        &["patterns", "dismiss", ".", "1a2b3c4d"],
        &["patterns", "capture", "1a2b3c4d", "--into", "cases"],
        &["count", "run", ".", "framework-move"],
    ] {
        let output = harness::priory()
            .args(args)
            .env("PRIORY_SESSION", "6f1c0b9e-0d2a-4f43-9a51-3c2e8e1b7d10")
            .env("PRIORY_DB", dir.join("priory.db"))
            .env("PRIORY_HOME", dir.join("home"))
            .env("XDG_RUNTIME_DIR", &dir)
            .output()
            .unwrap();

        assert_eq!(output.status.code(), Some(2), "{args:?}: {output:?}");
        assert_eq!(
            String::from_utf8_lossy(&output.stderr),
            format!(
                "priory {}: only a person runs it, and this shell is a run's (PRIORY_SESSION is set)\n",
                args[0]
            ),
            "{args:?}"
        );
    }
}

#[test]
fn a_person_verb_refuses_in_a_command_of_a_tasks_folder() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("person-command");
    priory_runtime::runtime::remove_sealed(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for args in [&["autopilot", "on", "--for", "1h"][..], &["pause"]] {
        let output = harness::priory()
            .args(args)
            .env("PRIORY_COMMAND", "recipe setup")
            .env("PRIORY_DB", dir.join("priory.db"))
            .env("PRIORY_HOME", dir.join("home"))
            .env("XDG_RUNTIME_DIR", &dir)
            .output()
            .unwrap();

        assert_eq!(output.status.code(), Some(2), "{args:?}: {output:?}");
        assert_eq!(
            String::from_utf8_lossy(&output.stderr),
            format!(
                "priory {}: only a person runs it, and this shell is a run's (PRIORY_COMMAND is set)\n",
                args[0]
            ),
            "{args:?}"
        );
    }
    assert!(
        !dir.join("priory.db").exists(),
        "nothing wrote the state file"
    );
}

#[test]
fn the_upgrade_probe_runs_in_a_runs_process_as_the_daemon_starts_it() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("person-probe");
    priory_runtime::runtime::remove_sealed(&dir);
    std::fs::create_dir_all(dir.join("factory")).unwrap();
    std::fs::write(dir.join("factory/factory.toml"), "name = \"demo\"\n").unwrap();

    let output = harness::priory()
        .args(["upgrade", "probe"])
        .arg(dir.join("factory"))
        .env("PRIORY_COMMAND", "recipe setup")
        .env("PRIORY_DB", dir.join("priory.db"))
        .env("PRIORY_HOME", dir.join("home"))
        .env("XDG_RUNTIME_DIR", &dir)
        .output()
        .unwrap();

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!stderr.contains("only a person runs it"), "{output:?}");
    assert_ne!(output.status.code(), Some(2), "{output:?}");
}
