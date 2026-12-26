#[allow(dead_code)]
mod harness;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

/// Runs `adapters/herdr/deliver` for a person's answer `ship`.
fn deliver(dir: &Path, session: &str) -> (Option<i32>, Vec<Vec<String>>) {
    deliver_as(dir, session, "answered", Some("person"))
}

/// Runs `adapters/herdr/deliver` with a fake `hc` that records its arguments and answers `get`
/// with `fake/get.json` when it exists, and with `by` as `PRIORY_ANSWERED_BY`. Returns its exit
/// code and each `hc` call's arguments.
fn deliver_as(
    dir: &Path,
    session: &str,
    state: &str,
    by: Option<&str>,
) -> (Option<i32>, Vec<Vec<String>>) {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../adapters/herdr/deliver");
    let log = dir.join("fake/hc.log");
    let _ = fs::remove_file(&log);
    let path = std::env::join_paths(
        std::iter::once(dir.join("fake"))
            .chain(std::env::split_paths(&std::env::var_os("PATH").unwrap())),
    )
    .unwrap();
    let answer = if state == "answered" { "ship" } else { "" };
    let mut command = harness::command(script);
    command
        .args(["cache.ship", "2", session, state, answer])
        .env("PATH", path)
        .env("HOME", dir.join("home"))
        .env("FAKE_DIR", dir.join("fake"));
    if let Some(by) = by {
        command.env("PRIORY_ANSWERED_BY", by);
    }
    let status = command.status().unwrap();
    let calls = fs::read_to_string(&log)
        .unwrap_or_default()
        .split_terminator('\x1e')
        .map(|call| call.split_terminator('\0').map(str::to_owned).collect())
        .collect();
    (status.code(), calls)
}

/// Writes the file Claude keeps for its process `pid`, naming the session it runs.
fn claude_runs(dir: &Path, pid: u32, session: &str) {
    let sessions = dir.join("home/.claude/sessions");
    fs::create_dir_all(&sessions).unwrap();
    fs::write(
        sessions.join(format!("{pid}.json")),
        format!(r#"{{"pid": {pid}, "sessionId": "{session}"}}"#),
    )
    .unwrap();
}

fn setup(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("herdr")
        .join(name);
    priory_runtime::runtime::remove_sealed(&dir);
    fs::create_dir_all(dir.join("fake")).unwrap();
    let hc = dir.join("fake/hc");
    fs::write(
        &hc,
        "#!/bin/sh\nfor arg in \"$@\"; do printf '%s\\0' \"$arg\"; done >> \"$FAKE_DIR/hc.log\"\n\
         printf '\\036' >> \"$FAKE_DIR/hc.log\"\n\
         if [ \"$1\" = get ]; then [ -e \"$FAKE_DIR/get.json\" ] || exit 1; cat \"$FAKE_DIR/get.json\"; fi\n\
         if [ \"$1\" = ls ]; then cat \"$FAKE_DIR/ls.json\" 2>/dev/null || echo '{\"terminals\": []}'; fi\n",
    )
    .unwrap();
    fs::set_permissions(&hc, fs::Permissions::from_mode(0o755)).unwrap();
    dir
}

#[test]
fn deliver_types_into_a_live_claude_terminal_else_resumes_its_session_in_a_new_tab() {
    let dir = setup("deliver");
    let session = "8f3c2a10-0000-4000-8000-000000000001";
    fs::write(
        dir.join("fake/get.json"),
        r#"{"state": "live", "foreground": {"name": "claude", "pid": 4242}, "labels": {"herdr.space": "work"}}"#,
    )
    .unwrap();
    claude_runs(&dir, 4242, session);
    let message = "A person answered ask cache.ship (revision 2): ship";

    let live = deliver(&dir, &format!("cache-worker {session}"));

    assert_eq!(
        live,
        (
            Some(0),
            vec![
                vec!["get", "cache-worker", "--json"],
                vec!["send", "cache-worker", message],
            ]
            .into_iter()
            .map(|call| call.into_iter().map(str::to_owned).collect())
            .collect()
        )
    );

    fs::remove_file(dir.join("fake/get.json")).unwrap();
    let project = dir.join("home/.claude/projects/-work-cache");
    fs::create_dir_all(&project).unwrap();
    fs::write(
        project.join(format!("{session}.jsonl")),
        "{\"type\":\"summary\"}\n{\"type\":\"user\",\"cwd\":\"/work/cache\"}\n",
    )
    .unwrap();

    let gone = deliver(&dir, &format!("cache-worker {session}"));
    let without_claude = deliver(&dir, "cache-worker");

    assert_eq!(gone.0, Some(0));
    assert_eq!(
        gone.1[1],
        [
            "run",
            "--bg",
            "--keep",
            "--no-parent",
            "--cwd",
            "/work/cache",
            "--label",
            "herdr.tab=ask-cache.ship",
            "--",
            "claude",
            "--resume",
            session,
            message,
        ]
    );
    assert_eq!(without_claude.0, Some(1));
    assert_eq!(without_claude.1.len(), 1);
}

#[test]
fn deliver_names_who_answered_or_dismissed_and_someone_when_the_daemon_says_nobody() {
    let dir = setup("deliver-by");
    fs::write(
        dir.join("fake/get.json"),
        r#"{"state": "live", "foreground": {"name": "claude", "pid": 4242}}"#,
    )
    .unwrap();
    let cases = [
        (
            "answered",
            Some("person"),
            "A person answered ask cache.ship (revision 2): ship",
        ),
        (
            "answered",
            Some("session:planner"),
            "Session planner answered ask cache.ship (revision 2): ship",
        ),
        (
            "answered",
            Some("agent:lead"),
            "Lead lead answered ask cache.ship (revision 2): ship",
        ),
        (
            "answered",
            Some("autopilot"),
            "Autopilot answered ask cache.ship (revision 2): ship",
        ),
        (
            "answered",
            None,
            "Someone answered ask cache.ship (revision 2): ship",
        ),
        (
            "dismissed",
            Some("person"),
            "A person dismissed ask cache.ship without an answer. Continue your task.",
        ),
        (
            "dismissed",
            Some("session:planner"),
            "Session planner dismissed ask cache.ship without an answer. Continue your task.",
        ),
        (
            "dismissed",
            None,
            "Someone dismissed ask cache.ship without an answer. Continue your task.",
        ),
    ];

    for (state, by, message) in cases {
        let (code, calls) = deliver_as(&dir, "cache-worker", state, by);

        assert_eq!(code, Some(0), "{by:?}");
        assert_eq!(calls[1], ["send", "cache-worker", message], "{by:?}");
    }
}

#[test]
fn deliver_resumes_the_asking_session_when_its_terminal_runs_another_claude_session() {
    let dir = setup("deliver-other");
    let session = "8f3c2a10-0000-4000-8000-000000000001";
    fs::write(
        dir.join("fake/get.json"),
        r#"{"state": "live", "foreground": {"name": "claude", "pid": 4242}, "labels": {"herdr.space": "work"}}"#,
    )
    .unwrap();
    claude_runs(&dir, 4242, "8f3c2a10-0000-4000-8000-000000000002");
    let project = dir.join("home/.claude/projects/-work-cache");
    fs::create_dir_all(&project).unwrap();
    fs::write(
        project.join(format!("{session}.jsonl")),
        "{\"type\":\"user\",\"cwd\":\"/work/cache\"}\n",
    )
    .unwrap();

    let (code, calls) = deliver(&dir, &format!("cache-worker {session}"));

    assert_eq!(code, Some(0));
    assert!(calls.iter().all(|call| call[0] != "send"), "{calls:?}");
    assert_eq!(calls[1][0], "run");
    assert_eq!(calls[1][1..].iter().rev().nth(1).unwrap(), session);
    assert!(
        calls[1].contains(&"herdr.space=work".to_owned()),
        "{calls:?}"
    );

    fs::remove_file(dir.join("home/.claude/sessions/4242.json")).unwrap();
    let (code, calls) = deliver(&dir, &format!("cache-worker {session}"));

    assert_eq!(code, Some(0));
    assert_eq!(
        calls
            .iter()
            .map(|call| call[0].as_str())
            .collect::<Vec<_>>(),
        ["get", "run"]
    );
}

/// Runs `adapters/herdr/attach 7 12` with `path` as its PATH, space `main` and `exe` as the daemon's
/// `PRIORY_EXE`. Returns its exit code, its stderr and each `hc` call's arguments.
fn attach(
    dir: &Path,
    path: &std::ffi::OsStr,
    exe: Option<&Path>,
) -> (Option<i32>, String, Vec<Vec<String>>) {
    attach_run(dir, path, exe, "12")
}

/// As `attach`, for run `run` of task 7.
fn attach_run(
    dir: &Path,
    path: &std::ffi::OsStr,
    exe: Option<&Path>,
    run: &str,
) -> (Option<i32>, String, Vec<Vec<String>>) {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../adapters/herdr/attach");
    let log = dir.join("fake/hc.log");
    let _ = fs::remove_file(&log);
    let mut command = harness::command(script);
    if let Some(exe) = exe {
        command.env("PRIORY_EXE", exe);
    }
    let output = command
        .args(["7", run])
        .env("PATH", path)
        .env("PRIORY_HERDR_SPACE", "main")
        .env("FAKE_DIR", dir.join("fake"))
        .output()
        .unwrap();
    let calls = fs::read_to_string(&log)
        .unwrap_or_default()
        .split_terminator('\x1e')
        .map(|call| call.split_terminator('\0').map(str::to_owned).collect())
        .collect();
    (
        output.status.code(),
        String::from_utf8(output.stderr).unwrap(),
        calls,
    )
}

/// Writes a fake daemon executable that runs `body`, outside PATH, and returns it.
fn daemon_exe(dir: &Path, body: &str) -> PathBuf {
    let exe = dir.join("daemon-priory");
    fs::write(&exe, format!("#!/bin/sh\n{body}\n")).unwrap();
    fs::set_permissions(&exe, fs::Permissions::from_mode(0o755)).unwrap();
    exe
}

/// The test's PATH with `dir`'s fake `hc` in front.
fn faked_path(dir: &Path) -> std::ffi::OsString {
    std::env::join_paths(
        std::iter::once(dir.join("fake"))
            .chain(std::env::split_paths(&std::env::var_os("PATH").unwrap())),
    )
    .unwrap()
}

#[test]
fn attach_opens_one_kept_terminal_per_task_in_the_space_and_a_tab_per_task() {
    let dir = setup("attach");
    let priory = daemon_exe(
        &dir,
        "[ \"$*\" = 'attach 7 --read-only --follow --print' ] && \
         echo \"'/opt/my priory/priory' attach 7 --read-only --follow\"",
    );
    let path = faked_path(&dir);

    let opened = attach_run(&dir, &path, Some(&priory), "12");
    fs::write(
        dir.join("fake/ls.json"),
        r#"{"terminals": [{"name": "t3", "state": "live"}]}"#,
    )
    .unwrap();
    let next_run = attach_run(&dir, &path, Some(&priory), "13");

    let listed = ["ls", "--json", "--label", "priory.task=7"].map(String::from);
    assert_eq!(opened.0, Some(0), "{}", opened.1);
    assert_eq!(
        opened.2,
        [
            listed.to_vec(),
            [
                "run",
                "--bg",
                "--keep",
                "--no-parent",
                "--no-notify",
                "--label",
                "herdr.space=main",
                "--label",
                "herdr.tab=task-7",
                "--label",
                "priory.task=7",
                "--",
                "env",
                "-u",
                "TMUX",
                "sh",
                "-c",
                "stty cols 200 rows 51; exec \"$@\"",
                "sh",
                "/opt/my priory/priory",
                "attach",
                "7",
                "--read-only",
                "--follow",
            ]
            .map(String::from)
            .to_vec(),
        ]
    );
    assert_eq!((next_run.0, next_run.2), (Some(0), vec![listed.to_vec()]));
}

#[test]
fn attach_without_hc_on_path_exits_non_zero_and_says_so() {
    let dir = setup("attach-no-hc");
    let bin = dir.join("bin");
    fs::create_dir_all(&bin).unwrap();
    let python = std::env::split_paths(&std::env::var_os("PATH").unwrap())
        .map(|folder| folder.join("python3"))
        .find(|python| python.is_file())
        .unwrap();
    std::os::unix::fs::symlink(python, bin.join("python3")).unwrap();

    let (code, stderr, calls) = attach(&dir, bin.as_os_str(), None);

    assert_eq!(
        (code, stderr.as_str(), calls.len()),
        (
            Some(1),
            "attach: hc is not on PATH; install herdr-core or fix the daemon's PATH\n",
            0
        )
    );
}

#[test]
fn attach_for_a_task_priory_cannot_follow_opens_nothing_and_says_why() {
    let dir = setup("attach-no-task");
    let exe = daemon_exe(&dir, "echo 'priory attach: no task 7' >&2; exit 1");

    let (code, stderr, calls) = attach(&dir, &faked_path(&dir), Some(&exe));

    assert_eq!(
        (code, stderr.as_str()),
        (Some(1), "priory attach: no task 7\n")
    );
    assert!(calls.iter().all(|call| call[0] != "run"), "{calls:?}");
}

#[test]
fn attach_opens_nothing_when_the_printed_command_is_empty_or_unreadable() {
    let dir = setup("attach-no-command");
    for printed in ["", "tmux 'unclosed"] {
        let exe = daemon_exe(&dir, &format!("echo \"{printed}\""));

        let (code, stderr, calls) = attach(&dir, &faked_path(&dir), Some(&exe));

        assert_eq!(
            (code, stderr),
            (
                Some(1),
                format!("attach: priory attach printed no command: {printed}\n")
            )
        );
        assert!(calls.iter().all(|call| call[0] != "run"), "{calls:?}");
    }
}

#[test]
fn attach_without_the_daemons_executable_exits_non_zero_and_says_so() {
    let dir = setup("attach-no-exe");

    let (code, stderr, calls) = attach(&dir, &faked_path(&dir), None);

    assert_eq!(
        (code, stderr.as_str(), calls.len()),
        (
            Some(1),
            "attach: PRIORY_EXE is unset; run this from a daemon that sets it\n",
            0
        )
    );
}
