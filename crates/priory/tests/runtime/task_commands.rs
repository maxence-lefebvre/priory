//! The commands the daemon starts in a task's folder are a run's own: none acts as a person on
//! the daemon's socket, while an answer's command still does (docs/daemon/tools.md#who-calls-a-persons-tool).

use super::*;

/// An agent step whose result runs `record`, then a code step in the task's worktree.
const RECORDED_THEN_RUN: &str = r#"
start = "implement"

[[steps]]
id = "implement"
decides = "model"
agent = "implementer"
prompt = "Implement the issue."
effect = "reversible"
record = "record"
next = { passed = "check", failed = "stop" }

[[steps]]
id = "check"
decides = "code"
action = "run"
run = "CANCEL step 3"
effect = "reversible"
next = { ok = "done", failed = "stop" }
"#;

/// Writes `factory/cancel NAME TASK`: it runs `priory cancel TASK` with its own environment,
/// then again with `env -i`, and appends each output and exit to `fake/tries-NAME`.
fn canceller(setup: &Setup) -> PathBuf {
    let dir = &setup.dir;
    let reach = [
        ("PRIORY_DB", dir.join("priory.db")),
        ("PRIORY_HOME", dir.join("home")),
        ("XDG_RUNTIME_DIR", setup.tmux.path().to_path_buf()),
        ("HERDR_BUS_DB", setup.bus.clone()),
    ]
    .map(|(name, value)| format!("'{name}={}'", value.display()))
    .join(" ");
    let script = dir.join("factory/cancel");
    fs::write(
        &script,
        format!(
            "#!/bin/sh\nout='{fake}/tries-'$1\ntask=$2\nset -- {reach}\n\
             env \"$@\" '{exe}' cancel \"$task\" >> \"$out\" 2>&1; echo \"exit $?\" >> \"$out\"\n\
             env -i \"$@\" '{exe}' cancel \"$task\" >> \"$out\" 2>&1; echo \"exit $?\" >> \"$out\"\n",
            fake = dir.join("fake").display(),
            exe = env!("CARGO_BIN_EXE_priory"),
        ),
    )
    .unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    script
}

/// The two tries `factory/cancel NAME TASK` made, once both ended.
fn tries(setup: &Setup, name: &str) -> String {
    let file = setup.dir.join(format!("fake/tries-{name}"));
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let text = fs::read_to_string(&file).unwrap_or_default();
        if text.matches("exit ").count() == 2 {
            return text;
        }
        assert!(
            Instant::now() < deadline,
            "{name} never tried twice: {text}\ndaemon: {}",
            fs::read_to_string(setup.dir.join("daemon.log")).unwrap_or_default()
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Requests a task held for a person, which only a person's cancel drops.
fn held(setup: &Setup, key: &str) {
    let factory = setup.dir.join("factory");
    let requested = setup.priory(&[
        "request",
        factory.to_str().unwrap(),
        "--workflow",
        "implement",
        "--key",
        key,
        "--hold",
        "waits for a person",
        "--repo",
        "owner/repo",
        "Keep this one.",
    ]);
    assert!(requested.status.success(), "{requested:?}");
}

#[test]
fn a_setup_a_record_and_a_code_step_cannot_cancel_another_task_as_a_person() {
    let mut setup = Setup::new("task-commands");
    let cancel = canceller(&setup);
    let cancel = cancel.display();
    setup.recipes(&format!(r#"setup = {{ shell = "{cancel} setup 1" }}"#));
    let record = setup.dir.join("factory/record");
    fs::write(&record, format!("#!/bin/sh\n{cancel} record 2\n")).unwrap();
    fs::set_permissions(&record, fs::Permissions::from_mode(0o755)).unwrap();
    let workflow = RECORDED_THEN_RUN.replace("CANCEL", &cancel.to_string());
    fs::write(setup.dir.join("factory/workflows/implement.toml"), workflow).unwrap();
    setup.calls(&[result("passed")]);
    for key in ["held-1", "held-2", "held-3"] {
        held(&setup, key);
    }
    setup.start();
    setup.until("tasks", |rows| {
        rows.len() == 3 && rows.iter().all(|row| row[4] == "held")
    });

    setup.publish(&requested(42));

    for name in ["setup", "record", "step"] {
        let tried = tries(&setup, name);
        assert_eq!(tried.matches("exit 0").count(), 0, "{name}: {tried}");
        assert_eq!(
            tried.matches("comes from a run").count(),
            2,
            "{name}: {tried}"
        );
    }
    let tasks = setup.rows("tasks");
    for row in &tasks[..3] {
        assert_eq!(row[4], "held", "{tasks:?}");
    }
}

#[test]
fn an_answers_command_still_cancels_another_task_as_the_person() {
    let name = "task-commands-answer";
    let cancel = Path::new(env!("CARGO_TARGET_TMPDIR")).join("rt").join(name);
    let command =
        json!({ "argv": [cancel.join("factory/cancel"), "answer", "2"], "target": "ops" });
    let setup = asleep_on_a_command_ask(name, command);
    canceller(&setup);
    held(&setup, "held");
    setup.until("tasks", |rows| rows.len() == 2 && rows[1][4] == "held");

    let answered = setup.priory(&["answer", "--run", "1", "deploy", "--revision", "1"]);

    assert!(answered.status.success(), "{answered:?}");
    let tried = tries(&setup, "answer");
    assert!(tried.lines().nth(1) == Some("exit 0"), "{tried}");
    assert_eq!(setup.rows("tasks")[1][4], "dropped");
}
