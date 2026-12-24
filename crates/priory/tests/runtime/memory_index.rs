use super::*;

/// The memory index a run gets for the two memories `Setup::memories` writes, in `folder`.
fn memory_index(folder: &str) -> String {
    format!(
        "# Memories\n\nThe factory's memories are in {folder}, one fact per file. Read a memory's \
         file when its description fits your task. Never edit these files: save a fact with the \
         remember tool, and remove a wrong one with forget.\n\n- gate-cost.md: How long the gate takes.\n\
         - release-day.md: When releases go out."
    )
}

#[test]
fn a_claude_run_gets_an_index_of_the_factorys_memories_and_reads_their_files_from_its_snapshot() {
    let mut setup = Setup::new("memories-claude");
    setup.memories();
    setup.publish(&requested(42));

    setup.start();

    let args = setup.claude_args(0);
    let folder = PathBuf::from(arg(&args, "--add-dir").expect("--add-dir"));
    assert!(
        folder.starts_with(setup.dir.join("home/kit")) && folder.ends_with("memories"),
        "{}",
        folder.display()
    );
    assert_eq!(
        tree(&folder),
        tree(&setup.dir.join("factory/memories")),
        "byte for byte"
    );
    let system = arg(&args, "--append-system-prompt-file").expect("--append-system-prompt-file");
    assert_eq!(
        fs::read_to_string(&system).unwrap(),
        format!(
            "{}\n\nYou implement one issue.",
            memory_index(&folder.display().to_string())
        )
    );
    assert_eq!(
        arg(&args, "--plugin-dir"),
        None,
        "the factory has no skills"
    );
    let kit = setup.rows("runs")[0][8].clone();
    assert_eq!(kit.len(), 32, "a run records the memories it got");

    fs::write(
        setup.dir.join("factory/memories/release-day.md"),
        RELEASE_DAY.replace("Tuesdays", "Wednesdays"),
    )
    .unwrap();
    setup.crash();
    setup.start();
    setup.publish(&requested(43));

    let args = setup.claude_args(1);
    let changed = PathBuf::from(arg(&args, "--add-dir").expect("--add-dir"));
    assert_ne!(changed, folder, "a changed memory gets its own snapshot");
    assert!(
        fs::read_to_string(folder.join("release-day.md"))
            .unwrap()
            .contains("Tuesdays"),
        "an earlier run's snapshot stays as it was"
    );
    assert_ne!(setup.rows("runs")[1][8], kit);
}

/// The text a `PreToolUse` hook added to the model's context, if any.
fn added_context(reply: &serde_json::Value) -> Option<&str> {
    let output = &reply["hookSpecificOutput"];
    (output["hookEventName"] == "PreToolUse")
        .then(|| output["additionalContext"].as_str())
        .flatten()
}

/// What the hook says when the daemon did not answer in time, so a later call may add a file again.
const UNCHECKED: &str = "Priory could not check whether this run already got it.";

/// Whether a later matching call kept "once": it added nothing, or the daemon did not answer it.
fn not_again(reply: &serde_json::Value) -> bool {
    added_context(reply).is_none_or(|text| text.contains(UNCHECKED))
}

/// The run and file of each `scoped_sent` row, once there are `count` or 30 s passed. A line the
/// daemon answered after the hook stopped waiting is still applied, so the rows catch up.
fn scoped_sent(setup: &Setup, count: usize) -> Vec<(i64, String)> {
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        let rows: Vec<(i64, String)> = db
            .prepare("SELECT run, file FROM scoped_sent ORDER BY file")
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        if rows.len() >= count || std::time::Instant::now() > deadline {
            return rows;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

#[test]
fn a_run_that_reads_or_edits_a_path_under_a_glob_gets_its_memory_or_skill_once() {
    let mut setup = Setup::new("paths-scoped");
    setup.memories();
    fs::write(
        setup.dir.join("factory/memories/release-day.md"),
        "---\nname: release-day\ndescription: When releases go out.\npaths: [\"CHANGELOG.md\", \"docs/**/*.md\"]\n---\nReleases go out on Tuesdays.\n",
    )
    .unwrap();
    let skill = setup.dir.join("factory/skills/migrations");
    fs::create_dir_all(&skill).unwrap();
    fs::write(
        skill.join("SKILL.md"),
        "---\nname: migrations\ndescription: Writes a schema migration.\npaths: \"crates/*/src/state.rs\"\n---\nTake the next free version.\n",
    )
    .unwrap();
    let call =
        |tool: &str, key: &str, path: &str| json!({ "name": tool, "arguments": { key: path } });
    setup.calls(&[json!([
        call("Read", "file_path", "src/main.rs"),
        call("Read", "file_path", "docs/guides/release.md"),
        call("Edit", "file_path", "CHANGELOG.md"),
        call("Write", "file_path", "crates/core/src/state.rs"),
        call("Read", "file_path", "crates/core/src/state.rs"),
    ])]);
    setup.publish(&requested(42));

    setup.start();

    let replies = setup.replied(5);
    assert_eq!(added_context(&replies[0]), None, "{}", replies[0]);
    let memory = added_context(&replies[1]).unwrap_or_else(|| panic!("{}", replies[1]));
    assert!(memory.contains("Releases go out on Tuesdays."), "{memory}");
    assert!(
        memory.contains("`docs/guides/release.md` matches `docs/**/*.md`"),
        "{memory}"
    );
    assert!(not_again(&replies[2]), "once per run: {}", replies[2]);
    let skill = added_context(&replies[3]).unwrap_or_else(|| panic!("{}", replies[3]));
    assert!(skill.contains("Take the next free version."), "{skill}");
    assert!(skill.contains("skills/migrations/SKILL.md"), "{skill}");
    assert!(not_again(&replies[4]), "once per run: {}", replies[4]);
    assert!(
        !memory.contains("four minutes"),
        "a memory without paths stays in the index only"
    );
    let sent = scoped_sent(&setup, 2);
    assert_eq!(sent.len(), 2, "{sent:?}");
    assert_eq!(sent[0].0, sent[1].0, "one run: {sent:?}");
    for file in ["memories/release-day.md", "skills/migrations/SKILL.md"] {
        assert!(
            sent.iter().any(|(_, sent)| sent.ends_with(file)),
            "{sent:?}"
        );
    }
}

#[test]
fn with_no_daemon_to_ask_a_call_under_a_glob_still_gets_its_memory() {
    let setup = Setup::new("paths-no-daemon");
    let worktree = setup.dir.join("worktree");
    fs::create_dir_all(&worktree).unwrap();
    let listed = setup.dir.join("paths.json");
    let scoped = json!([{
        "kind": "memory",
        "name": "release-day",
        "file": "/kit/memories/release-day.md",
        "globs": ["CHANGELOG.md"],
        "text": "Releases go out on Tuesdays.\n",
    }]);
    fs::write(&listed, scoped.to_string()).unwrap();
    let input = json!({ "session_id": "s-no-daemon", "hook_event_name": "PreToolUse",
        "tool_name": "Edit", "tool_input": { "file_path": "CHANGELOG.md" }, "cwd": worktree });
    let mut hook = setup
        .command(env!("CARGO_BIN_EXE_priory"))
        .args(["hook", "PreToolUse"])
        .env("PRIORY_PATHS", &listed)
        .env("PRIORY_WORKTREE", &worktree)
        .env("PRIORY_SESSION", "s-no-daemon")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    std::io::Write::write_all(
        &mut hook.stdin.take().unwrap(),
        input.to_string().as_bytes(),
    )
    .unwrap();
    let output = hook.wait_with_output().unwrap();
    let reply: serde_json::Value = serde_json::from_slice(&output.stdout)
        .unwrap_or_else(|_| panic!("{}", String::from_utf8_lossy(&output.stdout)));
    assert_eq!(
        added_context(&reply),
        Some(
            format!(
                "Priory adds the memory `release-day` (/kit/memories/release-day.md) because \
                 `CHANGELOG.md` matches `CHANGELOG.md`. {UNCHECKED}\n\nReleases go out on Tuesdays."
            )
            .as_str()
        ),
        "{reply}"
    );
}

#[test]
fn a_codex_run_gets_the_memory_index_in_its_developer_instructions() {
    let mut setup = Setup::with_workflow("memories-codex", TWO_AGENTS);
    fs::write(setup.dir.join("factory/agents/reviewer/agent.md"), CODEX).unwrap();
    setup.memories();
    setup.calls(&[result("passed"), result("approved")]);
    setup.publish(&requested(42));

    setup.start();

    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "done")
    });
    let config = codex_config(&setup);
    let instructions = config["developer_instructions"].as_str().unwrap();
    let folder = instructions
        .split_once("memories are in ")
        .and_then(|(_, rest)| rest.split_once(", one fact"))
        .map(|(folder, _)| folder)
        .unwrap_or_else(|| panic!("no folder in {instructions}"));
    assert!(
        Path::new(folder).starts_with(setup.dir.join("home/kit")),
        "{folder}"
    );
    assert_eq!(
        tree(Path::new(folder)),
        tree(&setup.dir.join("factory/memories"))
    );
    assert_eq!(
        instructions,
        format!("{}\n\nYou review one change.", memory_index(folder))
    );
    let runs = setup.rows("runs");
    assert_eq!(
        runs[0][8], runs[1][8],
        "without skills, both harnesses get the same memories"
    );
}

#[test]
fn each_runner_gives_its_runs_the_memories_of_its_own_factory_checkout() {
    let mut a = runner("memories", "a", None);
    let mut b = runner("memories", "b", Some(&a));
    a.memories();
    b.memories();
    let exe = Path::new(env!("CARGO_BIN_EXE_priory"));
    a.publish(&requested(1));
    a.start_with(exe, &[("PRIORY_NOW", T0)]);
    let on_a = a.claude_args(0);
    a.crash();

    b.publish(&requested(2));
    b.start_with(exe, &[("PRIORY_NOW", T0)]);
    let on_b = b.claude_args(0);

    let (folder_a, folder_b) = (
        PathBuf::from(arg(&on_a, "--add-dir").unwrap()),
        PathBuf::from(arg(&on_b, "--add-dir").unwrap()),
    );
    assert!(folder_a.starts_with(a.dir.join("home/kit")), "{folder_a:?}");
    assert!(folder_b.starts_with(b.dir.join("home/kit")), "{folder_b:?}");
    assert_eq!(tree(&folder_a), tree(&folder_b));
    assert_eq!(
        a.rows("runs")[0][8],
        b.rows("runs")[0][8],
        "the same memories give the same hash on every runner"
    );
}
