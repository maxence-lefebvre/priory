//! `[accounts] pick = "room"`: a run starts on the first account with room, main first, and its
//! session stays on that account.

use super::*;
use std::time::{SystemTime, UNIX_EPOCH};

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

/// Sets the seven-day reading of the account `id` to `used` percent, both as the daemon keeps it
/// and as its probe reads it, from `folder`'s `rate-limit-info` or the fake's own for main.
pub(super) fn reading(setup: &Setup, id: &str, probed: &Path, used: f64) {
    let resets = now() + 3600;
    write_atomic(
        &setup.dir.join(format!("home/usage/{id}.json")),
        &format!(
            r#"{{"at": {}, "seven_day": {{"used_percentage": {used}, "resets_at": {resets}}}}}"#,
            now()
        ),
    );
    write_atomic(
        probed,
        &format!(
            r#"{{"rateLimitType": "seven_day", "resetsAt": {resets}, "status": "allowed", "unifiedWindows": {{"seven_day": {{"utilization": {}}}}}}}"#,
            used / 100.0
        ),
    );
}

fn runner(name: &str, pick: &str, main: f64, second: f64) -> Setup {
    accounts(Setup::new(name), pick, main, second)
}

/// `setup` capped at 40% of the seven-day window with `pick`, whose runner file names `second`,
/// signed in to `acct-2` with its own ceiling of 60%, and `third`, signed in to `acct-3` but
/// signed out. Claude Code's first start finished in both folders. Main is at `main`%, second at `second`% and third at 10%.
pub(super) fn accounts(setup: Setup, pick: &str, main: f64, second: f64) -> Setup {
    for (folder, id) in [("second", "acct-2"), ("third", "acct-3")] {
        fs::create_dir_all(setup.dir.join(folder)).unwrap();
        fs::set_permissions(setup.dir.join(folder), fs::Permissions::from_mode(0o700)).unwrap();
        fs::write(
            setup.dir.join(folder).join(".claude.json"),
            format!(
                r#"{{"oauthAccount": {{"accountUuid": "{id}"}}, "hasCompletedOnboarding": true}}"#
            ),
        )
        .unwrap();
    }
    fs::write(setup.dir.join("second/signed-in"), "").unwrap();
    fs::create_dir_all(setup.dir.join("claude")).unwrap();
    fs::write(setup.dir.join("claude/signed-in"), "").unwrap();
    fs::create_dir_all(setup.dir.join("factory/runners")).unwrap();
    fs::write(
        setup.dir.join("factory/runners/runner.toml"),
        format!(
            "platform = {{ os = \"linux\" }}\naccounts = [\n  {{ name = \"third\", dir = \"{dir}/third\" }},\n  {{ name = \"second\", dir = \"{dir}/second\", ceiling = {{ seven_day = 60 }} }},\n]\n",
            dir = setup.dir.display()
        ),
    )
    .unwrap();
    fs::write(
        setup.dir.join("factory/factory.toml"),
        format!("name = \"demo\"\n\n[accounts]\npick = \"{pick}\"\n\n[caps.usage.seven_day]\nceiling = 40\n"),
    )
    .unwrap();
    fs::create_dir_all(setup.dir.join("home/usage")).unwrap();
    reading(
        &setup,
        "default",
        &setup.dir.join("fake/rate-limit-info"),
        main,
    );
    reading(
        &setup,
        "acct-2",
        &setup.dir.join("second/rate-limit-info"),
        second,
    );
    reading(
        &setup,
        "acct-3",
        &setup.dir.join("third/rate-limit-info"),
        10.0,
    );
    setup
}

pub(super) fn start(setup: &mut Setup) {
    let home = setup.dir.join("home");
    setup.start_with(
        Path::new(env!("CARGO_BIN_EXE_priory")),
        &[("HOME", home.to_str().unwrap())],
    );
}

/// The config folder of each run the fake `claude` started, in order.
pub(super) fn config_dirs(setup: &Setup) -> Vec<String> {
    fs::read_to_string(setup.dir.join("fake/config-dirs.log"))
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

/// The config folders of the fake `claude`'s runs, once `count` of them started.
pub(super) fn until_config_dirs(setup: &Setup, count: usize) -> Vec<String> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    loop {
        let dirs = config_dirs(setup);
        if dirs.len() >= count {
            return dirs;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "{count} runs never started: {dirs:?}"
        );
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

#[test]
fn a_run_starts_on_second_while_main_is_full_and_its_session_stays_there() {
    let mut setup = runner("picks-second", "room", 90.0, 50.0);
    let settings = setup.dir.join("factory/factory.toml");
    let text = fs::read_to_string(&settings).unwrap();
    fs::write(
        &settings,
        text.replacen(
            "name = \"demo\"\n",
            "name = \"demo\"\ntrust_worktrees = true\n",
            1,
        ),
    )
    .unwrap();
    setup.hold("undecided");
    setup.hold("hold-stop");
    let prompted = json!({ "name": "Bash", "arguments": { "command": "rm -rf /" } });
    setup.calls(&[prompted.clone(), prompted]);
    setup.publish(&requested(42));
    start(&mut setup);
    let dir = setup.dir.display().to_string();

    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "blocked")
    });
    assert_eq!(config_dirs(&setup), [format!("{dir}/second")]);
    assert_eq!(setup.rows("runs")[0][12], "second");
    let trusted = fs::read_to_string(setup.dir.join("second/.claude.json")).unwrap();
    assert!(trusted.contains("hasTrustDialogAccepted"), "{trusted}");
    assert!(!setup.dir.join("claude/.claude.json").exists());
    let desk = String::from_utf8(setup.priory(&["desk"]).stdout).unwrap();
    assert!(
        desk.contains("new runs use second: main is at its seven_day ceiling"),
        "{desk}"
    );

    // Main has room again, and the resumed session still runs on second.
    reading(
        &setup,
        "default",
        &setup.dir.join("fake/rate-limit-info"),
        10.0,
    );
    assert!(setup.priory(&["resume", "1"]).status.success());
    setup.until("runs", |rows| rows.len() == 2);
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "blocked")
    });
    assert_eq!(config_dirs(&setup)[1], format!("{dir}/second"));
    assert_eq!(setup.rows("runs")[1][12], "second");

    // Second is at its own ceiling: the session waits for it and never moves to main.
    reading(
        &setup,
        "acct-2",
        &setup.dir.join("second/rate-limit-info"),
        70.0,
    );
    assert!(setup.priory(&["resume", "1"]).status.success());
    let reason = setup.until("tasks", |rows| {
        rows.first()
            .is_some_and(|row| row[7].starts_with("waits: usage cap"))
    })[0][7]
        .clone();
    assert_eq!(
        reason,
        "waits: usage cap: seven_day at 70% of its ceiling of 60%; `priory fresh 1` starts a new session on main, which has room, and loses the conversation"
    );
    assert_eq!(setup.rows("runs").len(), 2);
    assert_eq!(config_dirs(&setup).len(), 2);
}

#[test]
fn a_run_waits_while_every_account_it_may_use_is_full_and_skips_a_signed_out_one() {
    let mut setup = runner("picks-none", "room", 90.0, 95.0);
    setup.calls(&[result("passed")]);
    setup.publish(&requested(42));
    start(&mut setup);

    // Third has room, so its login is asked in the background: its reason comes a tick later.
    let reason = setup.until("tasks", |rows| {
        rows.first()
            .is_some_and(|row| row[7].contains("third: signed out"))
    })[0][7]
        .clone();
    assert_eq!(
        reason,
        "waits: usage cap: no account this run may use has room: main: seven_day at 90% of its ceiling of 40%; third: signed out; second: seven_day at 95% of its ceiling of 60%"
    );
    assert!(config_dirs(&setup).is_empty());
}

#[test]
fn an_agent_with_connectors_stays_on_main_while_second_has_room() {
    let mut setup = runner("picks-connectors", "room", 90.0, 10.0);
    let agent = setup.dir.join("factory/agents/implementer/agent.md");
    let text = fs::read_to_string(&agent).unwrap();
    fs::write(
        &agent,
        text.replacen("model = ", "connectors = [\"Linear\"]\nmodel = ", 1),
    )
    .unwrap();
    setup.calls(&[result("passed")]);
    setup.publish(&requested(42));
    start(&mut setup);

    let reason = setup.until("tasks", |rows| {
        rows.first()
            .is_some_and(|row| row[7].starts_with("waits: usage cap"))
    })[0][7]
        .clone();
    assert_eq!(
        reason,
        "waits: usage cap: seven_day at 90% of its ceiling of 40%"
    );
    assert!(config_dirs(&setup).is_empty());
}

#[test]
fn with_pick_main_a_run_keeps_the_daemon_s_own_config_folder() {
    let mut setup = runner("picks-off", "main", 10.0, 10.0);
    setup.calls(&[result("passed")]);
    setup.publish(&requested(42));
    start(&mut setup);
    let dir = setup.dir.display().to_string();

    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "done")
    });
    assert_eq!(config_dirs(&setup), [format!("{dir}/claude")]);
    assert_eq!(setup.rows("runs")[0][12], "main");
}

/// Starts task 42 while main is full, so its session runs on second, and waits until its
/// permission prompt blocks it.
fn on_second(name: &str, then: serde_json::Value) -> (Setup, String) {
    let mut setup = runner(name, "room", 90.0, 50.0);
    setup.hold("undecided");
    setup.hold("hold-stop");
    let prompted = json!({ "name": "Bash", "arguments": { "command": "rm -rf /" } });
    setup.calls(&[prompted, then]);
    setup.publish(&requested(42));
    start(&mut setup);
    let dir = setup.dir.display().to_string();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "blocked")
    });
    assert_eq!(config_dirs(&setup), [format!("{dir}/second")]);
    (setup, dir)
}

#[test]
fn a_resume_that_waits_for_its_session_s_account_ends_the_pass_and_a_new_task_starts_on_main() {
    let (setup, dir) = on_second("picks-behind", result("passed"));

    // Main has room and second is full: task 1's session waits for second, and task 2 behind it
    // starts a new session on main in the same daemon.
    reading(
        &setup,
        "default",
        &setup.dir.join("fake/rate-limit-info"),
        10.0,
    );
    reading(
        &setup,
        "acct-2",
        &setup.dir.join("second/rate-limit-info"),
        70.0,
    );
    assert!(setup.priory(&["resume", "1"]).status.success());
    setup.publish(&requested(43));

    let runs = setup.until("runs", |rows| rows.len() == 2);
    assert_eq!((runs[1][1].as_str(), runs[1][12].as_str()), ("2", "main"));
    assert_eq!(until_config_dirs(&setup, 2)[1], format!("{dir}/claude"));
    assert_eq!(
        setup.rows("tasks")[0][7],
        "waits: usage cap: seven_day at 70% of its ceiling of 60%; `priory fresh 1` starts a new session on main, which has room, and loses the conversation"
    );
}

#[test]
fn a_session_on_second_with_room_resumes_there_while_its_agent_names_main_alone() {
    let prompted = json!({ "name": "Bash", "arguments": { "command": "rm -rf /" } });
    let (setup, dir) = on_second("picks-stays", prompted);

    // Main is still full, and the agent now names main alone: a new session of it would wait,
    // but this one stays on second, which has room.
    let agent = setup.dir.join("factory/agents/implementer/agent.md");
    let text = fs::read_to_string(&agent).unwrap();
    write_atomic(
        &agent,
        &text.replacen("model = ", "accounts = [\"main\"]\nmodel = ", 1),
    );
    until_record(&setup, "factory.config.reloaded");
    assert!(setup.priory(&["resume", "1"]).status.success());

    let runs = setup.until("runs", |rows| rows.len() == 2);
    assert_eq!(runs[1][12], "second");
    assert_eq!(until_config_dirs(&setup, 2)[1], format!("{dir}/second"));
}

#[test]
fn a_folder_whose_first_start_never_finished_takes_no_run() {
    let mut setup = runner("picks-first-start", "room", 90.0, 10.0);
    let config = setup.dir.join("second/.claude.json");
    fs::write(&config, r#"{"oauthAccount": {"accountUuid": "acct-2"}}"#).unwrap();
    setup.calls(&[result("passed")]);
    setup.publish(&requested(42));
    start(&mut setup);
    let dir = setup.dir.display().to_string();

    let reason = setup.until("tasks", |rows| {
        rows.first()
            .is_some_and(|row| row[7].contains("third: signed out"))
    })[0][7]
        .clone();
    assert!(
        reason.ends_with(&format!(
            "second: {dir}/second has not finished Claude Code's first start, whose theme question a run would wait on: run CLAUDE_CONFIG_DIR={dir}/second claude once and pick a theme"
        )),
        "{reason}"
    );
    assert!(config_dirs(&setup).is_empty());
}

#[test]
fn under_stale_start_the_daemon_probes_an_unread_second_account_and_a_run_starts_there() {
    let mut setup = runner("picks-unread", "room", 90.0, 10.0);
    fs::remove_file(setup.dir.join("home/usage/acct-2.json")).unwrap();
    let settings = setup.dir.join("factory/factory.toml");
    let text = fs::read_to_string(&settings).unwrap();
    fs::write(
        &settings,
        text.replacen("ceiling = 40\n", "ceiling = 40\nstale = \"start\"\n", 1),
    )
    .unwrap();
    setup.calls(&[result("passed")]);
    setup.publish(&requested(42));
    start(&mut setup);
    let dir = setup.dir.display().to_string();

    // Second has no reading, so no run starts on it until the daemon probes it.
    assert_eq!(until_config_dirs(&setup, 1), [format!("{dir}/second")]);
    let probed = fs::read_to_string(setup.dir.join("fake/usage-probe-dirs.log")).unwrap();
    assert!(
        probed.lines().any(|line| line == format!("{dir}/second")),
        "{probed}"
    );
    assert_eq!(setup.rows("runs")[0][12], "second");
}
