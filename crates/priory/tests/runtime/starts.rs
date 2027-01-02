use super::*;

#[test]
fn a_queued_task_at_a_model_step_gets_a_worktree_a_tmux_session_and_a_run() {
    let mut setup = Setup::new("start");
    setup.publish(&requested(42));

    setup.start();

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);
    let runs = setup.rows("runs");
    let [
        id,
        task,
        step,
        tmux,
        session,
        _started,
        ended,
        end,
        kit,
        commit,
        memories,
        sandbox,
        account,
    ] = &runs[0][..]
    else {
        panic!("runs: {runs:?}");
    };
    assert_eq!(
        [
            id, task, step, tmux, ended, end, kit, commit, memories, sandbox, account
        ]
        .map(String::as_str),
        [
            "1",
            "1",
            "implement",
            "priory-1",
            "-",
            "-",
            "-",
            "-",
            "-",
            "-",
            "main"
        ],
        "a factory without skills or instructions gives its runs none"
    );
    assert!(uuid::Uuid::parse_str(session).is_ok(), "session {session}");
    assert!(
        setup
            .tmux(&["has-session", "-t", "priory-1"])
            .status
            .success()
    );
    let worktree = setup.dir.join("home/worktrees/owner/repo/1");
    let branch = git(&worktree)
        .args(["branch", "--show-current"])
        .output()
        .unwrap();
    assert_eq!(String::from_utf8(branch.stdout).unwrap(), "priory/1\n");
    let upstream = git(&worktree)
        .args(["rev-parse", "--abbrev-ref", "priory/1@{upstream}"])
        .output()
        .unwrap();
    assert!(
        !upstream.status.success(),
        "a bare push with push.default=upstream would reach {}",
        String::from_utf8_lossy(&upstream.stdout)
    );
    assert!(worktree.join("README.md").is_file());
    let args = fs::read_to_string(setup.dir.join("fake/args.log")).unwrap();
    let args: Vec<_> = args.lines().collect();
    for pair in [
        ["--session-id", session.as_str()],
        ["--model", "haiku"],
        ["--effort", "low"],
        ["--append-system-prompt", "You implement one issue."],
        ["--permission-mode", "manual"],
    ] {
        assert!(args.windows(2).any(|w| w == pair), "{pair:?} in {args:?}");
    }
    for flag in ["--plugin-dir", "--append-system-prompt-file"] {
        assert!(!args.contains(&flag), "{flag} in {args:?}");
    }
    let (_, _, mcp) = claude_mcp(&setup);
    assert_eq!(
        mcp["mcpServers"]["priory"]["env"],
        json!({
            "PRIORY_HOME": setup.dir.join("home"),
            "PRIORY_DB": setup.dir.join("priory.db"),
            "XDG_RUNTIME_DIR": setup.tmux.path(),
        })
    );
    assert_eq!(setup.rows("tasks")[0][4], "running");
}

#[test]
fn an_add_linking_the_key_of_an_asleep_task_wakes_it_with_the_text_as_say_does() {
    let mut setup = Setup::with_workflow("add-asleep", STEPS);
    setup.calls(&[ask()]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "asleep")
    });
    let session = setup.rows("runs")[0][4].clone();
    let factory = setup.dir.join("factory");

    let added = setup.priory(&[
        "add",
        factory.to_str().unwrap(),
        "--workflow",
        "implement",
        "/also cover https://github.com/owner/repo/issues/42 on Windows",
    ]);

    assert!(added.status.success(), "{added:?}");
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    assert!(
        setup.typed()[1].starts_with(
            "A person says: /also cover https://github.com/owner/repo/issues/42 on Windows\n"
        ),
        "{:?}",
        setup.typed()
    );
    assert_eq!(setup.rows("runs")[1][4], session);
    assert_eq!(setup.rows("tasks").len(), 1);
}

#[test]
fn a_cli_request_starts_its_run_in_the_repository_it_names() {
    let mut setup = Setup::new("cli-repo");
    let factory = setup.dir.join("factory");
    let requested = setup.priory(&[
        "request",
        factory.to_str().unwrap(),
        "--workflow",
        "implement",
        "--key",
        "fix-it",
        "--repo",
        "owner/repo",
        "Fix it.",
    ]);
    assert!(
        requested.status.success(),
        "{}",
        String::from_utf8_lossy(&requested.stderr)
    );

    setup.start();

    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "running")
    });
    assert!(
        setup
            .dir
            .join("home/worktrees/owner/repo/1/README.md")
            .is_file()
    );
}

#[test]
fn a_task_whose_repo_leaves_priorys_home_fails_and_deletes_nothing() {
    let mut setup = Setup::new("repo-escape");
    let victim = setup.dir.join("victim");
    fs::create_dir_all(victim.with_extension("partial")).unwrap();
    fs::write(victim.with_extension("partial").join("keep"), "keep").unwrap();
    let mut message = requested(42);
    message.data["repo"] = json!(victim);
    setup.publish(&message);

    setup.start();

    let tasks = setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "blocked")
    });
    assert!(victim.with_extension("partial").join("keep").is_file());
    assert!(
        tasks[0][7].contains("is not a GitHub owner/name"),
        "{tasks:?}"
    );
    assert!(!victim.exists());
}

#[test]
fn a_first_clone_leaves_the_clone_of_a_repository_named_like_its_partial_folder() {
    let mut setup = Setup::new("partial-neighbour");
    let neighbour = setup.dir.join("home/repos/owner/repo.partial");
    fs::create_dir_all(&neighbour).unwrap();
    fs::write(neighbour.join("keep"), "keep").unwrap();
    setup.publish(&requested(42));

    setup.start();

    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "running")
    });
    assert!(neighbour.join("keep").is_file());
}

#[test]
fn a_cli_task_stored_before_tasks_kept_a_repository_starts_in_its_requests_repository() {
    let mut setup = Setup::new("cli-repo-upgrade");
    let factory = setup.dir.join("factory");
    let requested = setup.priory(&[
        "request",
        factory.to_str().unwrap(),
        "--workflow",
        "implement",
        "--key",
        "fix-it",
        "--repo",
        "owner/repo",
        "--hold",
        "later",
        "Fix it.",
    ]);
    assert!(requested.status.success());
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "held")
    });
    setup.crash();
    // The state file as version 23 left it: tasks without a repository.
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.execute_batch(UNDO_SINCE_SEARCH).unwrap();
    db.execute_batch("ALTER TABLE tasks DROP COLUMN repo; ALTER TABLE outbox DROP COLUMN compact; PRAGMA user_version = 23;")
        .unwrap();
    drop(db);
    let _ = fs::remove_file(setup.socket());

    setup.start();
    listening(&setup);
    person(&setup, "release", &["1"]);

    setup.until("tasks", |rows| rows[0][4] == "running");
}

#[test]
fn a_linear_task_starts_its_run_in_its_triggers_repository() {
    let mut setup = Setup::new("linear-repo");
    fs::write(
        setup.dir.join("factory/triggers/linear.toml"),
        "source = \"linear\"\nrepo = \"owner/repo\"\non = \"issue.created\"\nworkflow = \"implement\"\n",
    )
    .unwrap();
    let mut request = requested(42);
    request.data["key"] = json!("linear:ENG-7");
    request.data["trigger"] = json!("linear");
    setup.publish(&request);

    setup.start();

    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "running")
    });
    assert!(
        setup
            .dir
            .join("home/worktrees/owner/repo/1/README.md")
            .is_file()
    );
}

#[test]
fn an_agent_in_auto_mode_gets_a_run_in_auto_mode_and_its_rules_join_priorys_own() {
    let mut setup = Setup::new("permissions");
    let agent = AGENT.replacen(
        "permissions = { ",
        "permissions = { defaultMode = \"auto\", ",
        1,
    );
    fs::write(setup.dir.join("factory/agents/implementer/agent.md"), agent).unwrap();
    let source = labeled(42);
    let mut request = requested(42);
    request.data["source"] = json!(source.id.to_string());
    for message in [&source, &request] {
        setup.publish(message);
    }

    setup.start();

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);
    let args = launched(&setup);
    let after = |flag: &str| -> Vec<String> {
        args.windows(2)
            .filter(|w| w[0] == flag)
            .map(|w| w[1].clone())
            .collect()
    };
    assert_eq!(after("--permission-mode"), ["auto"]);
    let settings: serde_json::Value = serde_json::from_str(&after("--settings")[0]).unwrap();
    assert_eq!(
        settings["permissions"],
        json!({
            "allow": ["mcp__priory", "Bash(cargo test:*)"],
            "deny": ["Bash(git push:*)"],
        })
    );
    assert!(settings["hooks"]["PermissionRequest"].is_array());
    assert_eq!(
        settings["skillOverrides"],
        json!({ "auto-mode-setup": "off" }),
        "an unattended run never gets the auto mode setup panel"
    );
    assert_eq!(
        settings["env"],
        json!({ "CLAUDE_CODE_DISABLE_ATTACHMENTS": "1" }),
        "a prompt's @path mention never reads a file past the tool guard"
    );
}

const GUIDE: &str = "Open every ask with the question.";

fn with_guide(name: &str) -> Setup {
    let setup = Setup::new(name);
    fs::write(
        setup.dir.join("factory/factory.toml"),
        "name = \"demo\"\nwriting = \"WRITING.md\"",
    )
    .unwrap();
    fs::write(setup.dir.join("factory/WRITING.md"), format!("{GUIDE}\n")).unwrap();
    setup
}

fn occurrences(args: &[String], text: &str) -> usize {
    args.join("\n").matches(text).count()
}

#[test]
fn a_claude_run_gets_the_writing_guide_once_after_the_agents_own_prompt() {
    let mut setup = with_guide("writing-claude");
    setup.publish(&requested(42));

    setup.start();

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);
    let args = launched(&setup);
    assert_eq!(occurrences(&args, GUIDE), 1, "{args:?}");
    // The fake logs each argument's lines apart, so the prompt is a flag and three lines.
    let at = args
        .iter()
        .position(|arg| arg == "--append-system-prompt")
        .unwrap();
    assert_eq!(
        args[at + 1..at + 4],
        ["You implement one issue.", "", GUIDE],
        "{args:?}"
    );
}

#[test]
fn a_codex_run_gets_the_writing_guide_in_its_developer_instructions_once() {
    let mut setup = with_guide("writing-codex");
    fs::write(setup.dir.join("factory/agents/implementer/agent.md"), CODEX).unwrap();
    setup.publish(&requested(42));

    setup.start();

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);
    let args = codex_args(&setup);
    assert_eq!(occurrences(&args, GUIDE), 1, "{args:?}");
    assert_eq!(
        codex_config(&setup)["developer_instructions"],
        format!("You review one change.\n\n{GUIDE}")
    );
}

#[test]
fn a_factory_with_no_writing_key_launches_with_the_agents_prompt_alone() {
    let mut setup = Setup::new("writing-none");
    fs::write(setup.dir.join("factory/WRITING.md"), format!("{GUIDE}\n")).unwrap();
    setup.publish(&requested(42));

    setup.start();

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);
    let args = launched(&setup);
    assert!(
        has(
            &args,
            ["--append-system-prompt", "You implement one issue."]
        ),
        "{args:?}"
    );
    assert_eq!(occurrences(&args, GUIDE), 0, "{args:?}");
}
