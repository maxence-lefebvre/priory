//! The commands the daemon starts in a task's folder are a run's own: none acts as a person. An
//! answer's command acts as the person from a folder the factory names, or when it is the daemon's
//! own `priory` (docs/daemon/tools.md#who-calls-a-persons-tool).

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
        assert_eq!(refused(&tried), 2, "{name}: {tried}");
    }
    let tasks = setup.rows("tasks");
    for row in &tasks[..3] {
        assert_eq!(row[4], "held", "{tasks:?}");
    }
    // The record starts with an empty environment, so the fake systemd-run logs only the others.
    let scopes = fs::read_to_string(setup.dir.join("fake/systemd-run.log")).unwrap();
    for what in ["recipe 1", "step check"] {
        assert!(
            scopes.contains(&format!("--description=priory {what}\n")),
            "{what}: {scopes}"
        );
    }
}

/// How many of `tried`'s lines say the call comes from a run, as `priory` or the daemon refuse it.
fn refused(tried: &str) -> usize {
    tried
        .lines()
        .filter(|line| line.contains("this shell is a run's") || line.contains("comes from a run"))
        .count()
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

#[test]
fn an_answers_command_in_the_worktree_cannot_cancel_another_task_as_the_person() {
    let name = "task-commands-worktree";
    let cancel = Path::new(env!("CARGO_TARGET_TMPDIR")).join("rt").join(name);
    let command = json!({ "argv": [cancel.join("factory/cancel"), "worktree", "2"] });
    let setup = asleep_on_a_command_ask(name, command);
    canceller(&setup);
    held(&setup, "held");
    setup.until("tasks", |rows| rows.len() == 2 && rows[1][4] == "held");

    let answered = setup.priory(&["answer", "--run", "1", "deploy", "--revision", "1"]);

    assert!(answered.status.success(), "{answered:?}");
    let tried = tries(&setup, "worktree");
    assert_eq!(tried.matches("exit 0").count(), 0, "{tried}");
    assert_eq!(refused(&tried), 2, "{tried}");
    assert_eq!(tried.matches("[asks.targets]").count(), 2, "{tried}");
    assert_eq!(setup.rows("tasks")[1][4], "held");
}

/// A task asleep on an ask whose command, in the worktree, is `argv`, with a daemon whose `PATH`
/// finds this build's `priory`, and a second task held for a person.
fn asleep_on_a_priory_command(name: &str, argv: &[&str]) -> Setup {
    let mut setup = Setup::with_workflow(name, STEPS);
    let bin = setup.dir.join("bin");
    fs::create_dir_all(&bin).unwrap();
    std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_priory"), bin.join("priory")).unwrap();
    let fake = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fake");
    let host = std::env::var_os("PATH").unwrap();
    // The fakes come first, as each finds the real program past the first folder.
    let path = [fake, bin].into_iter().chain(std::env::split_paths(&host));
    let path = std::env::join_paths(path).unwrap();
    setup.calls(&[command_ask(json!({ "argv": argv }))]);
    setup.publish(&requested(42));
    setup.start_with(
        Path::new(env!("CARGO_BIN_EXE_priory")),
        &[("PATH", path.to_str().unwrap())],
    );
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "asleep")
    });
    held(&setup, "held");
    setup.until("tasks", |rows| rows.len() == 2 && rows[1][4] == "held");
    setup
}

#[test]
fn an_answers_priory_in_the_worktree_still_cancels_another_task_as_the_person() {
    let setup = asleep_on_a_priory_command("task-commands-priory", &["priory", "cancel", "2"]);

    let answered = setup.priory(&["answer", "--run", "1", "deploy", "--revision", "1"]);

    assert!(answered.status.success(), "{answered:?}");
    setup.until("tasks", |rows| rows.len() == 2 && rows[1][4] == "dropped");
}

#[test]
fn an_answers_priory_naming_a_folder_of_the_worktree_is_refused_with_what_to_do() {
    let setup =
        asleep_on_a_priory_command("task-commands-priory-dir", &["priory", "cancel", ".", "2"]);

    let answered = setup.priory(&["answer", "--run", "1", "deploy", "--revision", "1"]);

    assert!(answered.status.success(), "{answered:?}");
    let actions = setup.until("actions", |rows| {
        rows.first()
            .is_some_and(|row| row[3..5] == ["answer", "failed"])
    });
    assert!(actions[0][9].contains("[asks.targets]"), "{actions:?}");
    assert_eq!(setup.rows("tasks")[1][4], "held");
}

#[test]
fn an_answers_priory_that_starts_another_program_gives_it_no_persons_rights() {
    let name = "task-commands-priory-starts";
    let cancel = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("rt")
        .join(name)
        .join("factory/cancel");
    let cancel = cancel.to_str().unwrap();
    let argv = [
        "priory", "memory", "acquire", "--gb", "1", "--", cancel, "started", "2",
    ];
    let setup = asleep_on_a_priory_command(name, &argv);
    canceller(&setup);

    let answered = setup.priory(&["answer", "--run", "1", "deploy", "--revision", "1"]);

    assert!(answered.status.success(), "{answered:?}");
    setup.until("actions", |rows| {
        rows.first()
            .is_some_and(|row| row[3..5] == ["answer", "failed"])
    });
    let tried = fs::read_to_string(setup.dir.join("fake/tries-started")).unwrap_or_default();
    assert_eq!(tried.matches("exit 0").count(), 0, "{tried}");
    assert_eq!(setup.rows("tasks")[1][4], "held");
}
