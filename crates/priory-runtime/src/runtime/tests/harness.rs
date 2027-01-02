use super::*;

/// Runs `DIRENV_EXEC` for session `s` under a stub `direnv` whose body is `direnv`, around a
/// harness that logs its start and exits 1. Returns the exit code, the starts and Priory home.
fn direnv_exec(name: &str, direnv: &str) -> (Option<i32>, usize, PathBuf) {
    let dir = std::env::temp_dir().join(format!("priory-direnv-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("bin")).unwrap();
    let stub = dir.join("bin/direnv");
    fs::write(&stub, format!("#!/bin/sh\n{direnv}\n")).unwrap();
    fs::set_permissions(&stub, fs::Permissions::from_mode(0o755)).unwrap();
    let spool = direnv_spool(&dir, "s");
    fs::create_dir_all(&spool).unwrap();
    let path = std::env::join_paths(
        std::iter::once(dir.join("bin"))
            .chain(std::env::split_paths(&std::env::var_os("PATH").unwrap())),
    )
    .unwrap();
    let log = dir.join("starts");
    let status = Command::new("sh")
        .args(["-c", DIRENV_EXEC])
        .arg(&spool)
        .arg(&dir)
        .args(["sh", "-c", r#"echo started >> "$0"; exit 1"#])
        .arg(&log)
        .env("PATH", path)
        .stderr(Stdio::null())
        .status()
        .unwrap();
    let starts = fs::read_to_string(&log).unwrap_or_default().lines().count();
    (status.code(), starts, dir)
}

#[test]
fn a_failing_direnv_starts_the_harness_once_without_it_and_keeps_its_error() {
    let (code, starts, home) =
        direnv_exec("failed", "echo 'direnv: error exit status 1' >&2; exit 1");

    assert_eq!((code, starts), (Some(1), 1));
    assert_eq!(
        direnv_failed(&home, "s").as_deref(),
        Some("direnv: error exit status 1\n")
    );
    assert!(!direnv_loading(&home, "s"));
}

#[test]
fn direnvs_error_is_read_from_a_regular_file_alone_and_up_to_a_cap() {
    let home = std::env::temp_dir().join(format!("priory-error-{}", std::process::id()));
    let _ = fs::remove_dir_all(&home);
    let spool = direnv_spool(&home, "s");
    fs::create_dir_all(&spool).unwrap();
    fs::write(spool.join("direnv.failed"), "").unwrap();
    let error = spool.join("direnv.error");
    let secret = home.join("secret");
    fs::write(&secret, "secret").unwrap();

    std::os::unix::fs::symlink(&secret, &error).unwrap();
    assert_eq!(direnv_failed(&home, "s").as_deref(), Some(""));
    fs::remove_file(&error).unwrap();

    assert!(
        Command::new("mkfifo")
            .arg(&error)
            .status()
            .unwrap()
            .success()
    );
    assert_eq!(direnv_failed(&home, "s").as_deref(), Some(""));
    fs::remove_file(&error).unwrap();

    fs::write(&error, vec![b'x'; 1 << 20]).unwrap();
    assert_eq!(direnv_failed(&home, "s").unwrap().len(), 64 << 10);
}

proptest! {
    #[test]
    fn a_remotes_refs_name_a_full_commit_or_none(
        refs in ".{0,200}", commit in "[0-9a-f]{0,64}", name in "HEAD|refs/heads/main",
    ) {
        prop_assert!(head_of(&refs).is_none_or(|commit| commit.len() >= 40));
        let line = format!("{commit}\t{name}\n");
        let full = matches!(commit.len(), 40 | 64) && name == "HEAD";
        prop_assert_eq!(head_of(&line), full.then_some(commit.as_str()));
    }

    #[test]
    fn a_remotes_symref_names_a_branch_or_none(refs in ".{0,200}", branch in "[a-z/]{0,20}") {
        prop_assert!(branch_of(&refs).is_none_or(|branch| !branch.is_empty()));
        let line = format!("ref: refs/heads/{branch}\tHEAD\n");
        prop_assert_eq!(branch_of(&line), (!branch.is_empty()).then_some(branch.as_str()));
    }
}

#[test]
fn a_remotes_head_is_found_among_its_refs() {
    let commit = "0123456789".repeat(4);
    let refs = format!("{commit}\tHEAD\nffff\trefs/remotes/origin/HEAD\n");
    assert_eq!(head_of(&refs), Some(commit.as_str()));

    let symref = format!("ref: refs/heads/trunk\tHEAD\n{commit}\tHEAD\n");
    assert_eq!(head_of(&symref), Some(commit.as_str()));
    assert_eq!(branch_of(&symref), Some("trunk"));
}

#[test]
fn a_harness_that_exits_1_under_direnv_starts_once() {
    let (code, starts, home) = direnv_exec("exits", r#"shift 2; exec "$@""#);

    assert_eq!((code, starts), (Some(1), 1));
    assert_eq!(direnv_failed(&home, "s"), None);
    assert!(!direnv_loading(&home, "s"));
}

#[test]
fn a_run_whose_direnv_has_not_started_the_harness_is_loading() {
    let home = std::env::temp_dir().join(format!("priory-direnv-loading-{}", std::process::id()));
    let spool = direnv_spool(&home, "s");
    let _ = fs::remove_dir_all(&home);
    fs::create_dir_all(&spool).unwrap();
    fs::write(spool.join("direnv.error"), "direnv: loading .envrc\n").unwrap();

    assert!(direnv_loading(&home, "s"));
    assert_eq!(direnv_failed(&home, "s"), None);
}

#[test]
fn a_call_through_a_restart_has_its_whole_wait_after_a_late_connect() {
    let path = refusing("late");
    fs::write(stopping_path(&path), "").unwrap();
    let daemon = {
        let path = path.clone();
        crate::clock::spawn(move || {
            std::thread::sleep(Duration::from_millis(1500));
            // Bound beside, then renamed over, as `listen` does, so every connect finds the file.
            let bound = path.with_extension("new");
            let listener = UnixListener::bind(&bound).unwrap();
            fs::rename(&bound, &path).unwrap();
            let (mut stream, _) = listener.accept().unwrap();
            let line = line_within(&stream, Duration::from_secs(5));
            // Longer than what a 2 second budget would leave after the late connect.
            std::thread::sleep(Duration::from_millis(1500));
            stream.write_all(b"done\n").unwrap();
            line
        })
    };

    let reply = call_at(&path, "hello", Duration::from_secs(2), RESTART, false);

    assert_eq!(reply, Ok("done".to_owned()));
    let sent: serde_json::Value = serde_json::from_str(&daemon.join().unwrap().unwrap()).unwrap();
    assert_eq!(sent["line"], "hello");
    fs::remove_dir_all(path.parent().unwrap()).unwrap();
}

#[test]
fn a_call_without_a_retry_fails_at_once_on_a_refusing_socket() {
    let path = refusing("refused");
    let started = crate::clock::stopwatch();

    let reply = call_at(
        &path,
        "hello",
        Duration::from_secs(2),
        Duration::ZERO,
        false,
    );

    assert!(
        reply
            .as_ref()
            .is_err_and(|error| error.starts_with(NO_DAEMON)),
        "{reply:?}"
    );
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "{:?}",
        started.elapsed()
    );
    fs::remove_dir_all(path.parent().unwrap()).unwrap();
}

#[test]
fn claudes_trust_dialog_is_seen_in_each_version_tested_and_nothing_else_is() {
    let dialog = |options: &str| {
        format!(
            " Accessing workspace:\n /home/a/worktrees/o/r/1\n Quick safety check: Is this a project you created or one you trust?\n{options}\n Enter to confirm · Esc to cancel"
        )
    };
    // 2.1.42 and 2.1.198 preselect yes, 2.1.330 no.
    assert!(ClaudeCode.asks_trust(&dialog(" ❯ 1. Yes, I trust this folder\n   2. No, exit")));
    assert!(ClaudeCode.asks_trust(&dialog(" ❯ No, exit\n   Yes, I trust this folder")));
    // 2.1.358 titles the dialog by what it asks about: the worktrees folder, or a task's clone.
    let titled = |title: &str, yes: &str| {
        format!(
            " {title}\n /home/a/repos/o/r\n Opened from /home/a/worktrees/o/r/1\n Files here can run code without asking. Learn more\n ❯ No, exit\n   {yes}\n enter to confirm · esc to cancel"
        )
    };
    assert!(ClaudeCode.asks_trust(&titled("Trust this folder?", "Yes, I trust this folder")));
    assert!(ClaudeCode.asks_trust(&titled(
        "Trust this repository?",
        "Yes, I trust this repository"
    )));
    assert!(!ClaudeCode.asks_trust("  Trust this folder?"));
    assert!(!ClaudeCode.asks_trust("  Trust this repository?"));
    assert!(!ClaudeCode.asks_trust(" Do you want to use this API key?\n ❯ No (recommended)"));
    assert!(!Codex.asks_trust(&dialog(" ❯ No, exit")));
}

/// The launch of an investigator, or of a worker when `tools` says so, in a throwaway home.
fn launch_of<'a>(home: &'a Path, servers: &'a Servers, tools: crate::mcp::Tools) -> Launch<'a> {
    Launch {
        tmux: "priory-7",
        dir: Path::new("/w/7"),
        home,
        session: "s-7",
        resume: None,
        model: Some("claude-haiku-5-5"),
        effort: None,
        body: "You read Sentry.",
        instructions: "",
        plugin: None,
        memories: None,
        prompt: Some("One question."),
        permissions: json!({ "defaultMode": "dontAsk", "allow": ["Read"] }),
        permission_mode: "dontAsk",
        scope: &[],
        env: &[],
        unset: &[],
        hidden: &[],
        secrets: &[],
        debate: false,
        gives_up: false,
        servers,
        tools,
        jail: None,
        trust: false,
        direnv: None,
        confined: false,
        account: None,
    }
}

#[test]
fn an_investigators_claude_loads_no_user_or_project_settings_and_has_no_tool_that_writes() {
    let home = Path::new("/h");
    let exe = Path::new("/bin/priory");
    let servers = Servers::default();
    let launch = launch_of(home, &servers, crate::mcp::Tools::Investigator);

    let args = ClaudeCode.args(exe, &launch).unwrap();

    assert_eq!(
        args,
        [
            "--session-id",
            "s-7",
            "--model",
            "claude-haiku-5-5",
            "--append-system-prompt",
            "You read Sentry.",
            "--permission-mode",
            "dontAsk",
            "--setting-sources",
            "",
            "--disallowedTools",
            "Edit,MultiEdit,Write,NotebookEdit,Bash,Agent,Task",
            "--settings",
            &settings(exe, &launch.permissions),
            "--strict-mcp-config",
            "--mcp-config",
            "/h/prompts/s-7.mcp.json",
        ]
    );

    let worker = launch_of(home, &servers, crate::mcp::Tools::Worker);
    let args = ClaudeCode.args(exe, &worker).unwrap();
    assert!(!args.contains(&"--setting-sources".to_owned()), "{args:?}");
    assert!(!args.contains(&"--disallowedTools".to_owned()), "{args:?}");
}

#[test]
fn remove_sealed_removes_a_home_holding_a_sealed_snapshot() {
    let home = std::env::temp_dir().join(format!("priory-sealed-{}", std::process::id()));
    remove_sealed(&home);
    let files = [(PathBuf::from("skills/a/SKILL.md"), b"text".as_slice())];
    let plugin = write_once(&home.join("kit/abc"), "plugin", &files).unwrap();
    let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&plugin.join("skills/a")), 0o555);
    assert_eq!(mode(&plugin.join("skills/a/SKILL.md")), 0o444);

    remove_sealed(&home);

    assert!(
        fs::symlink_metadata(&home).is_err(),
        "{} is left",
        home.display()
    );
}

#[test]
fn the_tagged_pane_is_the_live_one_with_the_session_and_its_cursor_shows_only_when_on() {
    let panes = "%1 0 80 24 1 3 4 0 other\n%2 1 80 24 1 3 4 0 s1\n%3 0 120 30 0 9 9 0 s1\n%4 0 120 30 1 5 6 0 s1";
    let found = |panes, session| {
        tagged_pane(panes, session)
            .map(|(pane, shown)| (pane, shown.width, shown.height, shown.cursor))
    };

    assert_eq!(found(panes, "s1"), Some(("%3", 120, 30, None)));
    assert_eq!(
        found("%4 0 120 30 1 5 6 7 s1", "s1"),
        Some(("%4", 120, 30, Some((5, 6))))
    );
    assert_eq!(
        tagged_pane("%4 0 120 30 1 5 6 1500 s1", "s1").map(|(_, shown)| shown.scrollback),
        Some(1500)
    );
    assert_eq!(found("%4 0 120 30 2 5 6 0 s1", "s1"), None);
    assert_eq!(found("%4 0 120 30 1 5 6 many s1", "s1"), None);
    assert_eq!(found(panes, "s9"), None);
}

proptest! {
    #[test]
    fn a_pane_listing_parses_or_is_refused_without_panicking(
        listing in "(%[0-9]{1,3} [01] [0-9]{1,6} [0-9]{1,6} [0-9] [0-9]{1,6} [0-9]{1,6} [0-9]{1,6} s1\n){0,3}|.{0,80}"
    ) {
        if let Some((pane, ..)) = tagged_pane(&listing, "s1") {
            prop_assert!(listing.contains(pane));
        }
    }
}

#[test]
fn a_runtime_directory_too_long_for_a_socket_path_falls_back_to_tmp() {
    let home = std::env::temp_dir();
    let long = PathBuf::from("/run/").join("u".repeat(90));

    let socket = socket_in(Some(&long), &home);

    assert!(
        socket.starts_with(format!("/tmp/priory-{}", uid())),
        "{socket:?}"
    );
    assert!(
        socket_in(Some(Path::new("/run/user/1000")), &home).starts_with("/run/user/1000/priory")
    );
}

#[test]
fn a_socket_directory_of_another_user_is_refused() {
    let dir = std::env::temp_dir().join(format!("priory-private-{}", std::process::id()));

    assert_eq!(private_dir(&dir, uid(), None), Ok(()));
    let refused = private_dir(&dir, uid() + 1, Some("XDG_RUNTIME_DIR is not set")).unwrap_err();
    fs::remove_dir(&dir).unwrap();

    assert!(
        refused.contains("not a private folder of this user"),
        "{refused}"
    );
    assert!(
        refused.contains("falls back here because XDG_RUNTIME_DIR is not set"),
        "{refused}"
    );
}

#[test]
fn a_socket_directory_of_this_user_that_others_can_enter_is_tightened() {
    let dir = std::env::temp_dir().join(format!("priory-loose-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o775)).unwrap();

    let made = private_dir(&dir, uid(), None);
    let mode = fs::metadata(&dir).unwrap().mode() & 0o777;
    fs::remove_dir(&dir).unwrap();

    assert_eq!(made, Ok(()));
    assert_eq!(mode, 0o700);
}

#[test]
fn a_tmux_error_becomes_one_line() {
    let stderr = "error connecting to /tmp/x/default (File name too long)\n\n  more\n";

    assert_eq!(
        one_line(stderr),
        "error connecting to /tmp/x/default (File name too long); more"
    );
    assert!(tmux_socket_fits(Path::new("/tmp/tmux-1000/default")).is_ok());
    let long = PathBuf::from("/tmp").join("t".repeat(100)).join("default");
    assert!(
        tmux_socket_fits(&long)
            .unwrap_err()
            .starts_with("the tmux socket path ")
    );
}

#[test]
fn the_fallback_reason_names_a_runtime_directory_over_the_socket_limit() {
    let home = std::env::temp_dir();
    let long = PathBuf::from("/run/").join("u".repeat(90));

    let why = fallback_reason(Some(&long), &home).unwrap();

    assert!(why.contains("over the 108-byte limit"), "{why}");
    assert!(why.contains(&*long.to_string_lossy()), "{why}");
    assert_eq!(
        fallback_reason(Some(Path::new("/run/user/1000")), &home),
        None
    );
}
