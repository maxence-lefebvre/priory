use super::*;

#[test]
fn a_prompt_reaches_the_agent_pane_when_a_person_opened_another_pane() {
    let mut setup = Setup::new("pane");
    setup.publish(&requested(42));
    setup.start();
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);

    assert!(
        setup
            .tmux(&["split-window", "-t", "=priory-1:", "--", "cat"])
            .status
            .success()
    );
    setup.publish(&labeled(42));

    setup.until("outbox", |rows| {
        rows.iter()
            .any(|row| row[3] == "confirmed" && row[4].starts_with("github.issues.labeled"))
    });
    let events = setup
        .typed()
        .iter()
        .filter(|prompt| prompt.contains("github.issues.labeled"))
        .count();
    assert_eq!(events, 1);
}

#[test]
fn a_run_with_no_session_start_within_60_seconds_ends_and_names_the_folders_to_trust() {
    let mut setup = Setup::new("untrusted");
    setup.publish(&requested(42));
    setup.hold("silent");
    setup.start();
    setup.until("runs", |rows| rows.len() == 1);

    let runs = setup.within(75, "runs", |rows| {
        rows.first().is_some_and(|row| row[7] == "exited")
    });

    assert_ne!(runs[0][6], "-");
    setup.gone("priory-1");
    let clone = setup.dir.join("home/repos/owner/repo");
    let tasks = setup.rows("tasks");
    assert_eq!(tasks[0][4], "blocked");
    assert_eq!(
        tasks[0][7],
        format!(
            "claude showed no SessionStart within 60s; trust the worktrees folder and the clone once: cd {} && claude, accept, exit, then cd {} && claude, accept, exit. Resume the task to try again",
            setup.dir.join("home/worktrees").display(),
            clone.display()
        )
    );
    let outbox = setup.rows("outbox");
    assert_eq!(outbox.len(), 1);
    assert_eq!(outbox[0][3], "queued");
}

#[test]
fn a_resume_with_no_session_start_goes_on_in_a_new_session_that_names_the_old_transcript() {
    let mut setup = Setup::new("unresumed");
    setup.calls(&[ask()]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "asleep")
    });
    let session = setup.rows("runs")[0][4].clone();
    fs::write(setup.dir.join("fake/silent-resume"), READY_PROMPT).unwrap();

    let answered = setup.priory(&["answer", "1", "sqlite", "--revision", "1"]);

    assert!(answered.status.success(), "{answered:?}");
    let runs = setup.within(75, "runs", |rows| {
        rows.get(1).is_some_and(|row| row[7] == "unresumed")
    });
    assert_eq!(runs[1][4], session);
    setup.until("runs", |rows| rows.len() == 3);
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    let runs = setup.rows("runs");
    assert_eq!(runs.len(), 3, "{runs:?}");
    assert_ne!(runs[2][4], session);
    assert!(has(&launched(&setup), ["--session-id", &runs[2][4]]));
    let typed = setup.typed();
    let transcript = setup.dir.join("fake/transcript.jsonl");
    assert!(
        typed[1].contains(&format!("resumed session {session}"))
            && typed[1].contains(&transcript.display().to_string())
            && typed[1].contains("Answer to ask 1 (revision 1): sqlite"),
        "{typed:?}"
    );
    assert_ne!(setup.rows("tasks")[0][4], "blocked");
    let repaired = setup.priory(&["trace"]);
    let repaired = String::from_utf8_lossy(&repaired.stdout);
    assert!(
        repaired.contains("\"action\":\"new session\""),
        "{repaired}"
    );
    let desk = setup.priory(&["desk"]);
    let desk = String::from_utf8_lossy(&desk.stdout);
    assert!(
        desk.contains("factory.task.repaired implement: ready, new session after it did not start the resumed session"),
        "{desk}"
    );
}

#[test]
fn a_run_on_claudes_trust_dialog_blocks_at_once_and_names_the_folders_to_trust() {
    let mut setup = Setup::new("trust-dialog");
    setup.publish(&requested(42));
    let worktree = setup.dir.join("home/worktrees/owner/repo/1");
    fs::write(
        setup.dir.join("fake/silent"),
        TRUST_DIALOG.replace("WORKTREE", &worktree.display().to_string()),
    )
    .unwrap();
    setup.start();
    setup.until("runs", |rows| rows.len() == 1);

    // Well before the 60 seconds a run without SessionStart gets.
    let tasks = setup.within(20, "tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "blocked")
    });

    assert_eq!(
        tasks[0][7],
        format!(
            "claude asked whether to trust {}; Priory never answers it. Trust the worktrees folder and the clone once: cd {} && claude, accept, exit, then cd {} && claude, accept, exit",
            worktree.display(),
            setup.dir.join("home/worktrees").display(),
            setup.dir.join("home/repos/owner/repo").display()
        )
    );
    assert_eq!(setup.rows("runs")[0][7], "exited");
    setup.gone("priory-1");
    let outbox = setup.rows("outbox");
    assert_eq!(outbox.len(), 1);
    assert_eq!(outbox[0][3], "queued");
}

/// Starts the daemon with a HOME of its own, so no harness config of the person's is in reach.
fn start_trusting(setup: &mut Setup) {
    let home = setup.dir.join("user");
    fs::create_dir_all(&home).unwrap();
    let exe = Path::new(env!("CARGO_BIN_EXE_priory"));
    setup.start_with(exe, &[("HOME", home.to_str().unwrap())]);
}

fn claude_json(setup: &Setup) -> serde_json::Value {
    serde_json::from_str(&fs::read_to_string(setup.dir.join("claude/.claude.json")).unwrap())
        .unwrap()
}

#[test]
fn trust_worktrees_records_claudes_trust_in_the_worktree_and_the_clone_before_the_run() {
    let mut setup = trusting("trust-claude");
    setup.publish(&requested(42));
    start_trusting(&mut setup);

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);

    let worktree = fs::canonicalize(setup.dir.join("home/worktrees/owner/repo/1")).unwrap();
    let clone = fs::canonicalize(setup.dir.join("home/repos/owner/repo")).unwrap();
    let config = claude_json(&setup);
    assert_eq!(config["oauthAccount"]["emailAddress"], "a@b");
    let projects = config["projects"].as_object().unwrap();
    let keys: Vec<&String> = projects.keys().collect();
    let mut expected = [worktree.display().to_string(), clone.display().to_string()];
    expected.sort();
    assert_eq!(keys, expected.iter().collect::<Vec<_>>());
    assert!(
        projects
            .values()
            .all(|project| project == &json!({"hasTrustDialogAccepted": true}))
    );
    let records = traced(&setup, "factory.run.trusted");
    let outcomes: Vec<(&str, &str)> = records
        .iter()
        .map(|record| {
            (
                record["data"]["path"].as_str().unwrap(),
                record["data"]["outcome"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        outcomes,
        [
            (worktree.to_str().unwrap(), "granted"),
            (clone.to_str().unwrap(), "granted")
        ]
    );
    assert_eq!(records[0]["data"]["harness"], "claude-code");
    assert_eq!(
        records[0]["data"]["file"],
        setup.dir.join("claude/.claude.json").display().to_string()
    );
}

#[test]
fn trust_worktrees_off_writes_no_claude_config() {
    let mut setup = Setup::new("trust-off");
    fs::create_dir_all(setup.dir.join("claude")).unwrap();
    fs::write(setup.dir.join("claude/.claude.json"), "{}").unwrap();
    setup.publish(&requested(42));
    start_trusting(&mut setup);

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);

    assert_eq!(
        fs::read_to_string(setup.dir.join("claude/.claude.json")).unwrap(),
        "{}"
    );
    assert!(traced(&setup, "factory.run.trusted").is_empty());
    assert!(!codex_profile(&setup).exists());
}

#[test]
fn a_trust_dialog_despite_trust_worktrees_blocks_with_its_own_reason_and_is_traced() {
    let mut setup = trusting("trust-missed");
    setup.publish(&requested(42));
    let worktree = setup.dir.join("home/worktrees/owner/repo/1");
    fs::write(
        setup.dir.join("fake/silent"),
        TRUST_DIALOG.replace("WORKTREE", &worktree.display().to_string()),
    )
    .unwrap();
    start_trusting(&mut setup);

    let tasks = setup.within(20, "tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "blocked")
    });

    assert_eq!(
        tasks[0][7],
        format!(
            "claude asked whether to trust {} although Priory recorded its trust; this version of the harness keys trust differently. Trust the folder by hand, or turn trust_worktrees off",
            worktree.display()
        )
    );
    let missed: Vec<_> = traced(&setup, "factory.run.trusted")
        .into_iter()
        .filter(|record| record["data"]["outcome"] == "missed")
        .collect();
    assert_eq!(missed.len(), 1);
    assert_eq!(missed[0]["data"]["path"], worktree.display().to_string());
    assert_eq!(missed[0]["data"]["version"], "2.1.330 (Claude Code)");
}

#[test]
fn a_refused_grant_keeps_the_manual_trust_reason_and_writes_no_missed_record() {
    let mut setup = trusting("trust-refused");
    fs::remove_file(setup.dir.join("claude/.claude.json")).unwrap();
    setup.publish(&requested(42));
    let worktree = setup.dir.join("home/worktrees/owner/repo/1");
    fs::write(
        setup.dir.join("fake/silent"),
        TRUST_DIALOG.replace("WORKTREE", &worktree.display().to_string()),
    )
    .unwrap();
    start_trusting(&mut setup);

    let tasks = setup.within(20, "tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "blocked")
    });

    assert!(
        tasks[0][7].contains("Priory never answers it"),
        "{}",
        tasks[0][7]
    );
    let outcomes: Vec<_> = traced(&setup, "factory.run.trusted")
        .into_iter()
        .map(|record| record["data"]["outcome"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(outcomes, ["refused", "refused"]);
    assert!(!setup.dir.join("claude/.claude.json").exists());
}

#[test]
fn a_codex_run_whose_grant_was_refused_starts_without_priorys_profile() {
    let mut setup = trusting("trust-codex-refused");
    fs::write(setup.dir.join("factory/agents/implementer/agent.md"), CODEX).unwrap();
    fs::create_dir_all(setup.dir.join("codex")).unwrap();
    fs::write(setup.dir.join("codex/config.toml"), "profile = \"work\"\n").unwrap();
    setup.publish(&requested(42));
    start_trusting(&mut setup);

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);

    assert!(!codex_args(&setup).contains(&"priory-trust".to_owned()));
    assert_eq!(fs::read_to_string(codex_profile(&setup)).unwrap(), "");
    let record = until_traced(&setup, "factory.run.trusted");
    assert_eq!(record["data"]["outcome"], "refused");
}

#[test]
fn a_repository_the_factory_does_not_name_gets_no_grant() {
    let mut setup = trusting("trust-unnamed");
    let origin = setup.dir.join("origin/owner");
    assert!(
        git(&origin)
            .args(["clone", "-q", "--bare", "repo.git", "other.git"])
            .status()
            .unwrap()
            .success()
    );
    let mut message = requested(42);
    message.data["repo"] = json!("owner/other");
    setup.publish(&message);
    start_trusting(&mut setup);

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);

    let record = until_traced(&setup, "factory.run.trusted");
    assert_eq!(record["data"]["outcome"], "refused");
    assert_eq!(
        record["data"]["why"],
        "the factory does not name owner/other"
    );
    assert_eq!(
        claude_json(&setup),
        json!({"oauthAccount": {"emailAddress": "a@b"}})
    );
}

#[test]
fn a_grant_claude_overwrote_restarts_the_run_once_then_fails_the_task() {
    let mut setup = trusting("trust-overwritten");
    setup.publish(&requested(42));
    let worktree = setup.dir.join("home/worktrees/owner/repo/1");
    fs::write(
        setup.dir.join("fake/silent"),
        TRUST_DIALOG.replace("WORKTREE", &worktree.display().to_string()),
    )
    .unwrap();
    // Claude rewrites its config from a copy without the grant, at every start.
    fs::write(
        setup.dir.join("fake/probe"),
        r#"printf '{"oauthAccount":{}}' > "$CLAUDE_CONFIG_DIR/.claude.json""#,
    )
    .unwrap();
    start_trusting(&mut setup);

    let tasks = setup.within(40, "tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "failed")
    });

    let reason = &tasks[0][7];
    assert!(
        reason.starts_with(&format!(
            "claude asked whether to trust {}: it overwrote the trust Priory recorded before it read it",
            worktree.display()
        )),
        "{reason}"
    );
    assert!(reason.contains("failed again after its repair"), "{reason}");
    assert_eq!(setup.rows("runs").len(), 2);
    let repaired = traced(&setup, "factory.task.repaired");
    assert_eq!(repaired.len(), 1);
    assert_eq!(
        repaired[0]["data"]["cause"],
        "claude overwrote Priory's trust grant"
    );
    assert_eq!(repaired[0]["data"]["outcome"], "ready");
}

#[test]
fn a_trusted_run_that_starts_slowly_gets_180_seconds_then_blocks_until_a_person_resumes_it() {
    let mut setup = trusting("trust-slow");
    setup.memory(12);
    setup.publish(&requested(42));
    setup.hold("silent");
    start_trusting(&mut setup);
    setup.written("fake/pid");
    setup.publish(&requested(43));
    setup.until("tasks", |rows| rows.len() == 2);
    person(
        &setup,
        "hold",
        &["2", "--reason", "needs it", "--after", "1"],
    );

    setup.started_ago(120);
    setup.stays_live();
    setup.started_ago(180);
    let reason = setup.blocked();

    assert_eq!(
        reason,
        "claude showed no SessionStart within 180s although Priory recorded its trust; it started too slowly. Resume the task to try again"
    );
    setup.gone("priory-1");
    std::thread::sleep(Duration::from_secs(2));
    assert_eq!(setup.rows("runs").len(), 1);
    assert_eq!(held_as(&setup, "2")[0], "held");
    assert!(traced(&setup, "factory.task.repaired").is_empty());

    setup.release("silent");
    assert!(setup.priory(&["resume", "1"]).status.success());

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);
}

#[test]
fn a_resumed_run_that_starts_slowly_gets_the_same_180_seconds() {
    let mut setup = trusting("trust-slow-resumed");
    setup.hold("undecided");
    setup.hold("hold-stop");
    setup.calls(&[json!({ "name": "Bash", "arguments": { "command": "rm -rf /" } })]);
    setup.publish(&requested(42));
    start_trusting(&mut setup);
    setup.blocked();
    setup.gone("priory-1");
    setup.hold("silent");
    setup.release("pid");

    assert!(setup.priory(&["resume", "1"]).status.success());
    let runs = setup.until("runs", |rows| rows.len() == 2);
    setup.written("fake/pid");
    assert_eq!(runs[0][4], runs[1][4]);
    assert!(has(&launched(&setup), ["--resume", &runs[0][4]]));
    setup.started_ago(120);
    setup.stays_live();
    setup.started_ago(180);

    let reason = setup.blocked();
    assert!(
        reason.starts_with("claude showed no SessionStart within 180s although Priory recorded its trust; it started too slowly"),
        "{reason}"
    );
    assert_eq!(setup.rows("runs").len(), 2);
}

#[test]
fn a_trusted_codex_run_whose_hooks_need_review_keeps_the_command_that_trusts_them() {
    let mut setup = trusting("trust-codex-hooks");
    fs::write(setup.dir.join("factory/agents/implementer/agent.md"), CODEX).unwrap();
    fs::create_dir_all(setup.dir.join("codex")).unwrap();
    fs::write(setup.dir.join("fake/silent"), "  Hooks need review\n").unwrap();
    setup.publish(&requested(42));
    start_trusting(&mut setup);
    setup.written("fake/codex-args.log");
    assert_eq!(
        until_traced(&setup, "factory.run.trusted")["data"]["outcome"],
        "granted"
    );

    setup.started_ago(120);
    setup.stays_live();
    setup.started_ago(180);

    let reason = setup.blocked();
    assert!(
        reason.starts_with(
            "codex showed no SessionStart within 180s; trust the clone and Priory's hooks once: cd "
        ),
        "{reason}"
    );
    assert!(
        reason.ends_with("type /hooks and trust Priory's hooks, then exit. Resume the task to try again. Its pane ended with: Hooks need review"),
        "{reason}"
    );
}

/// The reason a run with recorded trust that shows `screen` blocks its task with after 180 seconds,
/// in a slice throttled under a 90% quota when `throttled`.
fn late_trusted(setup: &mut Setup, screen: &str, throttled: bool) -> String {
    setup.publish(&requested(42));
    fs::write(setup.dir.join("fake/silent"), screen).unwrap();
    slice_file(
        setup,
        "cpu.stat",
        "usage_usec 1000000\nnr_throttled 500\nthrottled_usec 9000000\n",
    );
    start_trusting(setup);
    setup.written("fake/pid");
    if throttled {
        throttle(setup, "90000 100000\n");
    }
    // The harness writes its pid before it draws the screen.
    std::thread::sleep(Duration::from_secs(1));
    setup.started_ago(180);
    setup.blocked()
}

const TRUSTED_LATE: &str =
    "claude showed no SessionStart within 180s although Priory recorded its trust; ";

#[test]
fn a_trusted_late_run_in_a_throttled_slice_names_the_throttling_not_a_slow_start() {
    let mut setup = trusting("trust-late-throttled");

    let reason = late_trusted(&mut setup, "", true);

    assert_eq!(
        reason,
        format!("{TRUSTED_LATE}{THROTTLING}. Resume the task to try again")
    );
}

#[test]
fn a_trusted_late_run_at_a_ready_prompt_names_the_late_hook_not_a_slow_start() {
    let mut setup = trusting("trust-late-ready");

    let reason = late_trusted(&mut setup, READY_PROMPT, false);

    let prefix = format!(
        "{TRUSTED_LATE}its prompt is ready and asks for no trust, so its SessionStart hook is late or never reached the daemon. Resume the task to try again. Its pane ended with: "
    );
    assert!(reason.starts_with(&prefix), "{reason}");
}

#[test]
fn a_trusted_late_codex_run_in_a_throttled_slice_keeps_its_hooks_command() {
    let mut setup = trusting("trust-late-throttled-codex");
    fs::write(setup.dir.join("factory/agents/implementer/agent.md"), CODEX).unwrap();
    fs::create_dir_all(setup.dir.join("codex")).unwrap();

    let reason = late_trusted(&mut setup, "  Hooks need review\n", true);

    assert!(
        reason.starts_with(
            "codex showed no SessionStart within 180s; trust the clone and Priory's hooks once: cd "
        ),
        "{reason}"
    );
    let tail = format!(
        "type /hooks and trust Priory's hooks, then exit; {THROTTLING}. Resume the task to try again. Its pane ended with: Hooks need review"
    );
    assert!(reason.ends_with(&tail), "{reason}");
}

#[test]
fn a_trusted_run_under_direnv_gets_its_180_seconds_once_the_envrc_loaded_and_780_in_all() {
    let mut setup = trusting("trust-slow-direnv");
    envrc(&setup);
    setup.publish(&requested(42));
    setup.hold("silent");
    start_direnv(&mut setup, true, "", &[]);
    setup.written("fake/pid");

    setup.started_ago(600);
    setup.stays_live();
    setup.started_ago(780);

    let reason = setup.blocked();
    assert!(
        reason.starts_with("claude showed no SessionStart within 180s although Priory recorded its trust; it started too slowly"),
        "{reason}"
    );
}

fn codex_profile(setup: &Setup) -> PathBuf {
    setup.dir.join("codex/priory-trust.config.toml")
}

#[test]
fn trust_worktrees_gives_a_codex_run_priorys_profile_that_trusts_the_clone() {
    let mut setup = trusting("trust-codex");
    fs::write(setup.dir.join("factory/agents/implementer/agent.md"), CODEX).unwrap();
    fs::create_dir_all(setup.dir.join("codex")).unwrap();
    setup.publish(&requested(42));
    start_trusting(&mut setup);

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);

    let clone = fs::canonicalize(setup.dir.join("home/repos/owner/repo")).unwrap();
    let profile: toml::Table = fs::read_to_string(codex_profile(&setup))
        .unwrap()
        .parse()
        .unwrap();
    let projects = profile["projects"].as_table().unwrap();
    assert_eq!(projects.len(), 1);
    assert_eq!(
        projects[clone.to_str().unwrap()]["trust_level"].as_str(),
        Some("trusted")
    );
    assert_eq!(codex_args(&setup)[..2], ["-p", "priory-trust"]);
    assert!(!setup.dir.join("codex/config.toml").exists());
}
