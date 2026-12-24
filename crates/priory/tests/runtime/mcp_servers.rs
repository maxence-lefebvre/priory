use super::*;

/// Plants the person's Claude Code config with two user-scope MCP servers, `sentry` and `linear`.
fn plant_claude_servers(setup: &Setup) -> serde_json::Value {
    let servers = json!({
        "sentry": {"command": "npx", "args": ["@sentry/mcp-server"], "env": {"SENTRY_TOKEN": TOKEN}},
        "linear": {"type": "http", "url": "https://mcp.linear.app/mcp"},
    });
    fs::create_dir_all(setup.dir.join("claude")).unwrap();
    fs::write(
        setup.dir.join("claude/.claude.json"),
        json!({"numStartups": 3, "mcpServers": servers}).to_string(),
    )
    .unwrap();
    servers
}

/// Plants the person's Codex config with two MCP servers, `sentry` and `linear`.
fn plant_codex_servers(setup: &Setup) {
    fs::create_dir_all(setup.dir.join("codex")).unwrap();
    fs::write(
        setup.dir.join("codex/config.toml"),
        format!(
            "model = \"gpt-6\"\n\n[mcp_servers.sentry]\ncommand = \"npx\"\nargs = [\"@sentry/mcp-server\"]\nenv = {{ SENTRY_TOKEN = \"{TOKEN}\" }}\n\n[mcp_servers.linear]\nurl = \"https://mcp.linear.app/mcp\"\n"
        ),
    )
    .unwrap();
}

/// The agent's frontmatter with `mcpServers` set to `servers`.
fn with_servers(agent: &str, servers: &str) -> String {
    agent.replacen("+++\n", &format!("+++\nmcpServers = {servers}\n"), 1)
}

pub(crate) fn assert_no_token(setup: &Setup, files: &[&str]) {
    for file in files {
        let text = fs::read_to_string(setup.dir.join(file)).unwrap_or_default();
        assert!(!text.contains(TOKEN), "{file} holds the token: {text}");
    }
}

#[test]
fn a_claude_run_whose_agent_names_no_mcp_server_gets_priorys_alone_with_strict_mcp_config() {
    let mut setup = Setup::new("mcp-none");
    plant_claude_servers(&setup);
    setup.publish(&requested(42));

    setup.start();

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);
    let (args, file, config) = claude_mcp(&setup);
    assert_eq!(
        args[args.len() - 3..],
        [
            "--strict-mcp-config",
            "--mcp-config",
            &file.display().to_string()
        ]
    );
    let names: Vec<&String> = config["mcpServers"].as_object().unwrap().keys().collect();
    assert_eq!(names, ["priory"]);
    assert_no_token(&setup, &["fake/args.log", "daemon.log"]);
}

#[test]
fn a_claude_run_gets_the_mcp_servers_its_agent_names_from_the_persons_claude_config() {
    let mut setup = Setup::new("mcp-named");
    let servers = plant_claude_servers(&setup);
    fs::write(
        setup.dir.join("factory/agents/implementer/agent.md"),
        with_servers(AGENT, "[\"sentry\"]"),
    )
    .unwrap();
    setup.publish(&requested(42));

    setup.start();

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);
    let (args, file, config) = claude_mcp(&setup);
    assert_eq!(
        args[args.len() - 3..],
        [
            "--strict-mcp-config",
            "--mcp-config",
            &file.display().to_string()
        ]
    );
    let names: Vec<&String> = config["mcpServers"].as_object().unwrap().keys().collect();
    assert_eq!(names, ["priory", "sentry"]);
    assert_eq!(config["mcpServers"]["sentry"], servers["sentry"]);
    assert_eq!(
        fs::metadata(&file).unwrap().permissions().mode() & 0o777,
        0o600,
        "{} holds the person's tokens",
        file.display()
    );
    assert!(
        file.starts_with(setup.dir.join("home")),
        "{}",
        file.display()
    );
    assert_no_token(&setup, &["fake/args.log", "daemon.log"]);
}

#[test]
fn a_claude_run_whose_agent_names_an_mcp_server_the_person_never_defined_is_blocked() {
    let mut setup = Setup::new("mcp-unknown");
    plant_claude_servers(&setup);
    fs::write(
        setup.dir.join("factory/agents/implementer/agent.md"),
        with_servers(AGENT, "[\"sentry\", \"honeycomb\"]"),
    )
    .unwrap();
    setup.publish(&requested(42));

    setup.start();

    let tasks = setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "blocked")
    });
    assert_eq!(
        tasks[0][7],
        format!(
            "agent implementer names MCP server honeycomb, which the mcpServers of {} do not define; add it with claude mcp add --scope user",
            setup.dir.join("claude/.claude.json").display()
        )
    );
    assert!(!setup.dir.join("fake/args.log").exists(), "claude started");
    assert!(setup.rows("runs").is_empty());
    assert_no_token(&setup, &["daemon.log"]);
}

/// Plants the person's Claude Code config with the user-scope `sentry` and `linear`, a local-scope
/// `notion` of some project, and the claude.ai connectors Slack and Linear that once connected on
/// this machine; and the connectors the fake `claude` finds on the person's claude.ai account.
pub(crate) fn plant_connectors(setup: &Setup, account: &[&str]) {
    plant_claude_servers(setup);
    let path = setup.dir.join("claude/.claude.json");
    let mut config: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    config["projects"] = json!({ "/elsewhere": { "mcpServers": { "notion": { "url": "https://mcp.notion.com/mcp" } } } });
    config["claudeAiMcpEverConnected"] = json!(["claude.ai Slack", "claude.ai Linear"]);
    fs::write(&path, config.to_string()).unwrap();
    let names: String = account.iter().map(|name| format!("{name}\n")).collect();
    fs::write(setup.dir.join("fake/connectors"), names).unwrap();
}

/// The implementer, with `mcpServers = ["sentry"]` and `connectors` set to `connectors`.
pub(crate) fn with_connectors(connectors: &str) -> String {
    with_servers(AGENT, "[\"sentry\"]").replacen(
        "+++\n",
        &format!("+++\nconnectors = {connectors}\n"),
        1,
    )
}

#[test]
fn a_claude_run_whose_agent_names_a_connector_gets_it_and_no_other_server_or_connector() {
    let mut setup = Setup::new("connector-named");
    plant_connectors(&setup, &["claude.ai Linear", "claude.ai Slack"]);
    fs::write(
        setup.dir.join("factory/agents/implementer/agent.md"),
        with_connectors("[\"Linear\"]"),
    )
    .unwrap();
    setup.calls(&[json!([
        mcp("mcp__claude_ai_Linear__list_issues"),
        mcp("mcp__sentry__get_issue"),
        mcp("mcp__claude_ai_Notion__search"),
        mcp("mcp__plugin_tools_db__query"),
    ])]);
    setup.publish(&requested(42));

    setup.start();

    let replies = setup.replied(4);
    let (args, _, config) = claude_mcp(&setup);
    assert!(
        !args.iter().any(|arg| arg == "--strict-mcp-config"),
        "Claude Code loads no claude.ai connector under --strict-mcp-config: {args:?}"
    );
    let names: Vec<&String> = config["mcpServers"].as_object().unwrap().keys().collect();
    assert_eq!(names, ["priory", "sentry"]);
    let settings = &args[args.iter().position(|arg| arg == "--settings").unwrap() + 1];
    let settings: serde_json::Value = serde_json::from_str(settings).unwrap();
    assert_eq!(
        settings["permissions"]["deny"],
        json!([
            "Bash(git push:*)",
            "mcp__claude_ai_Slack",
            "mcp__linear",
            "mcp__notion"
        ]),
        "every other server of the person's config is denied"
    );
    assert_eq!(
        replies[0],
        json!({"passed": "mcp__claude_ai_Linear__list_issues"})
    );
    assert_eq!(replies[1], json!({"passed": "mcp__sentry__get_issue"}));
    for (reply, server) in [
        (&replies[2], "claude_ai_Notion"),
        (&replies[3], "plugin_tools_db"),
    ] {
        let reason = guard_denied(reply).unwrap_or_else(|| panic!("{reply}"));
        assert!(reason.contains(&format!("`{server}`")), "{reason}");
        assert!(
            reason.contains("priory, sentry, claude_ai_Linear"),
            "{reason}"
        );
    }
    assert_eq!(
        fs::read_to_string(setup.dir.join("fake/mcp-get.log")).unwrap(),
        "claude.ai Linear\nclaude.ai Linear (2)\n"
    );
    assert_no_token(&setup, &["fake/args.log", "daemon.log"]);
}

#[test]
fn a_claude_run_with_a_connector_gets_claude_artifacts_and_no_server_named_like_it() {
    let mut setup = Setup::new("artifacts-connector");
    plant_connectors(&setup, &["claude.ai Linear"]);
    fs::write(
        setup.dir.join("factory/agents/implementer/agent.md"),
        with_connectors("[\"Linear\"]").replacen(
            "mcpServers = [\"sentry\"]",
            "mcpServers = [\"sentry\", \"claude-artifacts\"]",
            1,
        ),
    )
    .unwrap();
    setup.calls(&[json!([
        mcp("mcp__claude-artifacts__publish_version"),
        mcp("mcp__claude-artifacts2__x"),
        mcp("mcp__other__x"),
    ])]);
    setup.publish(&requested(42));

    setup.start();

    let replies = setup.replied(3);
    let (_, _, config) = claude_mcp(&setup);
    let names: Vec<&String> = config["mcpServers"].as_object().unwrap().keys().collect();
    assert_eq!(names, ["priory", "sentry"], "Claude Code defines it itself");
    assert_eq!(
        replies[0],
        json!({"passed": "mcp__claude-artifacts__publish_version"})
    );
    for (reply, server) in [(&replies[1], "claude-artifacts2"), (&replies[2], "other")] {
        let reason = guard_denied(reply).unwrap_or_else(|| panic!("{reply}"));
        assert!(
            reason.contains(&format!(
                "(priory, sentry, claude-artifacts, claude_ai_Linear), and `{server}` is none of them"
            )),
            "{reason}"
        );
    }
}

#[test]
fn a_claude_run_that_names_claude_artifacts_alone_starts_without_strict_mcp_config() {
    let mut setup = Setup::new("artifacts-alone");
    plant_claude_servers(&setup);
    fs::write(
        setup.dir.join("factory/agents/implementer/agent.md"),
        with_servers(AGENT, "[\"claude-artifacts\"]"),
    )
    .unwrap();
    setup.calls(&[json!([
        mcp("mcp__claude-artifacts__guide"),
        mcp("mcp__sentry__get_issue"),
    ])]);
    setup.publish(&requested(42));

    setup.start();

    let replies = setup.replied(2);
    let (args, _, config) = claude_mcp(&setup);
    assert!(
        !args.iter().any(|arg| arg == "--strict-mcp-config"),
        "Claude Code loads claude-artifacts only without --strict-mcp-config: {args:?}"
    );
    let names: Vec<&String> = config["mcpServers"].as_object().unwrap().keys().collect();
    assert_eq!(names, ["priory"]);
    let settings = &args[args.iter().position(|arg| arg == "--settings").unwrap() + 1];
    let settings: serde_json::Value = serde_json::from_str(settings).unwrap();
    assert_eq!(
        settings["permissions"]["deny"],
        json!(["Bash(git push:*)", "mcp__linear", "mcp__sentry"])
    );
    assert_eq!(
        replies[0],
        json!({"passed": "mcp__claude-artifacts__guide"})
    );
    let reason = guard_denied(&replies[1]).unwrap_or_else(|| panic!("{}", replies[1]));
    assert!(
        reason.contains("(priory, claude-artifacts), and `sentry` is none of them"),
        "{reason}"
    );
}

#[test]
fn an_idle_compaction_of_a_session_that_names_claude_artifacts_keeps_its_guards_servers() {
    let mut setup = idle_compacted("artifacts-idle-compact");
    plant_claude_servers(&setup);
    let path = setup.dir.join("factory/agents/implementer/agent.md");
    let agent = fs::read_to_string(&path).unwrap().replace(
        "idleCompactAt = 5000\n",
        "idleCompactAt = 5000\nmcpServers = [\"claude-artifacts\"]\n",
    );
    fs::write(&path, agent).unwrap();
    setup.contexts(&[6000]);
    setup.calls(&[result("passed")]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("runs", |rows| with(rows, 7, "done") == 1);
    fs::remove_file(setup.dir.join("fake/env.log")).unwrap();

    setup.idle_for(56);

    setup.until_compactions(1);
    assert!(launched(&setup).iter().any(|arg| arg == "--resume"));
    let env = fs::read_to_string(setup.dir.join("fake/env.log")).unwrap();
    assert!(
        env.lines().any(|name| name == "PRIORY_MCP_SERVERS"),
        "the resumed session's guard must check servers: {env}"
    );
}

/// The MCP servers the real `claude -p` reports in its init message, with `flags` before the prompt.
fn real_claude_servers(dir: &Path, flags: &[&str]) -> Vec<String> {
    let output = harness::command("claude")
        .current_dir(dir)
        .env_remove("CLAUDECODE")
        .args(["-p", "--output-format", "stream-json", "--verbose"])
        .args(["--model", "haiku", "--max-turns", "1"])
        .args(flags)
        .args(["--", "Reply with OK."])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let init = String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .find(|event| event["type"] == "system" && event["subtype"] == "init")
        .expect("an init message");
    init["mcp_servers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|server| server["name"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
#[ignore = "runs the real claude, signed in to a claude.ai account with the connector PRIORY_REAL_CONNECTOR, and spends tokens: run it with --ignored"]
fn the_real_claude_loads_a_connector_only_without_strict_mcp_config_and_mcp_get_finds_it() {
    let name = std::env::var("PRIORY_REAL_CONNECTOR")
        .expect("PRIORY_REAL_CONNECTOR names a connector of the signed-in account, such as Linear");
    let server = format!("claude.ai {name}");
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("real-claude-connector");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let empty = dir.join("empty.mcp.json");
    fs::write(&empty, r#"{"mcpServers": {}}"#).unwrap();
    let empty = empty.to_str().unwrap();

    let found = harness::command("claude")
        .current_dir(&dir)
        .env_remove("CLAUDECODE")
        .args(["mcp", "get", &server])
        .output()
        .unwrap();
    let absent = harness::command("claude")
        .current_dir(&dir)
        .env_remove("CLAUDECODE")
        .args(["mcp", "get", &format!("{server} (no such connector)")])
        .output()
        .unwrap();
    let strict = real_claude_servers(&dir, &["--strict-mcp-config", "--mcp-config", empty]);
    let open = real_claude_servers(&dir, &["--mcp-config", empty]);

    assert!(found.status.success(), "{found:?}");
    assert!(!absent.status.success(), "{absent:?}");
    assert!(
        String::from_utf8_lossy(&absent.stderr).contains("No MCP server named"),
        "{absent:?}"
    );
    assert!(
        String::from_utf8_lossy(&absent.stderr)
            .split_once("Configured servers: ")
            .is_some_and(|(_, list)| list.contains(&server)),
        "the list loaded, so its line names the account's connectors"
    );
    assert!(
        !strict.iter().any(|loaded| loaded.starts_with("claude.ai ")),
        "{strict:?}"
    );
    assert!(open.contains(&server), "{open:?}");
}

#[test]
fn a_claude_run_whose_connector_the_account_lacks_is_blocked_before_claude_starts() {
    let mut setup = Setup::new("connector-missing");
    plant_connectors(&setup, &["claude.ai Slack"]);
    fs::write(
        setup.dir.join("factory/agents/implementer/agent.md"),
        with_connectors("[\"Linear\"]"),
    )
    .unwrap();
    setup.publish(&requested(42));

    setup.start();

    let tasks = setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "blocked")
    });
    assert_eq!(
        tasks[0][7],
        "agent implementer names connector Linear, which the claude.ai account that claude signs in with on this runner does not have: connect it in claude.ai under Settings, Connectors, then resume the task"
    );
    assert!(!setup.dir.join("fake/args.log").exists(), "claude started");
    assert!(setup.rows("runs").is_empty());
}

#[test]
fn a_claude_run_whose_connector_the_account_holds_twice_is_blocked_as_ambiguous() {
    let mut setup = Setup::new("connector-twice");
    plant_connectors(&setup, &["claude.ai Linear", "claude.ai Linear (2)"]);
    fs::write(
        setup.dir.join("factory/agents/implementer/agent.md"),
        with_connectors("[\"Linear\"]"),
    )
    .unwrap();
    setup.publish(&requested(42));

    setup.start();

    let tasks = setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "blocked")
    });
    assert_eq!(
        tasks[0][7],
        "agent implementer names connector Linear, which the claude.ai account holds twice, as claude.ai Linear and claude.ai Linear (2): rename one in claude.ai, then resume the task"
    );
    assert!(!setup.dir.join("fake/args.log").exists(), "claude started");
}

/// The implementer names connector Linear, which the account has, and the fake's lookups print
/// no claude.ai connector while `fails` lasts, as a failed fetch of the account's list does.
fn connector_list_failing(name: &str, fails: u32) -> Setup {
    let setup = Setup::new(name);
    plant_connectors(&setup, &["claude.ai Linear"]);
    fs::write(setup.dir.join("fake/mcp-get-fails"), fails.to_string()).unwrap();
    fs::write(
        setup.dir.join("factory/agents/implementer/agent.md"),
        with_connectors("[\"Linear\"]"),
    )
    .unwrap();
    setup.publish(&requested(42));
    setup
}

const NO_LIST: &str = "lists no claude.ai connector, so claude on this runner could not load the account's connector list or the account has none: check claude's sign-in and network, then resume the task";

#[test]
fn a_connector_list_that_fails_once_then_loads_starts_the_run() {
    let mut setup = connector_list_failing("connector-list-once", 1);

    setup.start();

    setup.until("runs", |rows| !rows.is_empty());
    assert_eq!(
        fs::read_to_string(setup.dir.join("fake/mcp-get.log")).unwrap(),
        "claude.ai Linear\nclaude.ai Linear\nclaude.ai Linear (2)\n"
    );
}

#[test]
fn a_connector_list_that_keeps_failing_blocks_as_unchecked_not_missing() {
    let mut setup = connector_list_failing("connector-list-fails", 99);

    setup.start();

    let tasks = setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "blocked")
    });
    assert_eq!(
        tasks[0][7],
        format!(
            "agent implementer cannot check its connector Linear: claude mcp get \"claude.ai Linear\" {NO_LIST}"
        )
    );
    assert_eq!(
        fs::read_to_string(setup.dir.join("fake/mcp-get.log")).unwrap(),
        "claude.ai Linear\n".repeat(3)
    );
    assert!(setup.rows("runs").is_empty());
}

#[test]
fn a_failed_list_on_the_second_connector_lookup_is_not_taken_as_no_twin() {
    let mut setup = connector_list_failing("connector-twin-list-fails", 0);
    fs::write(
        setup.dir.join("fake/mcp-get-probe"),
        "grep -qxF 'claude.ai Linear' \"$FAKE_DIR/mcp-get.log\" && echo 9 > \"$FAKE_DIR/mcp-get-fails\"\n",
    )
    .unwrap();

    setup.start();

    let tasks = setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "blocked")
    });
    assert_eq!(
        tasks[0][7],
        format!(
            "agent implementer cannot check its connector Linear: claude mcp get \"claude.ai Linear (2)\" {NO_LIST}"
        )
    );
    assert!(setup.rows("runs").is_empty());
}

#[test]
fn a_list_cut_before_the_connectors_on_the_second_lookup_starts_the_run() {
    let mut setup = connector_list_failing("connector-list-cut", 0);
    let local: String = (0..8).map(|n| format!("aa-{n}\n")).collect();
    fs::write(setup.dir.join("fake/local-servers"), local).unwrap();

    setup.start();

    setup.until("runs", |rows| !rows.is_empty());
    assert_eq!(
        fs::read_to_string(setup.dir.join("fake/mcp-get.log")).unwrap(),
        "claude.ai Linear\nclaude.ai Linear (2)\n"
    );
}

#[test]
fn a_codex_run_turns_off_every_mcp_server_of_the_persons_codex_config_its_agent_does_not_name() {
    let mut setup = Setup::new("mcp-codex-none");
    plant_codex_servers(&setup);
    fs::write(setup.dir.join("factory/agents/implementer/agent.md"), CODEX).unwrap();
    setup.publish(&requested(42));

    setup.start();

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);
    let servers = &codex_config(&setup)["mcp_servers"];
    let names: Vec<&String> = servers.as_object().unwrap().keys().collect();
    assert_eq!(names, ["linear", "priory", "sentry"]);
    assert_eq!(servers["linear"], json!({"enabled": false}));
    assert_eq!(servers["sentry"], json!({"enabled": false}));
    let off: Vec<String> = codex_args(&setup)
        .into_iter()
        .filter(|arg| arg.starts_with("mcp_servers.") && !arg.starts_with("mcp_servers.priory="))
        .collect();
    assert_eq!(
        off,
        [
            "mcp_servers.linear.enabled=false",
            "mcp_servers.sentry.enabled=false"
        ]
    );
    assert_no_token(&setup, &["fake/codex-args.log", "daemon.log"]);
}

#[test]
fn a_codex_run_keeps_the_mcp_server_its_agent_names_from_the_persons_codex_config() {
    let mut setup = Setup::new("mcp-codex-named");
    plant_codex_servers(&setup);
    fs::write(
        setup.dir.join("factory/agents/implementer/agent.md"),
        with_servers(CODEX, "[\"sentry\"]"),
    )
    .unwrap();
    setup.publish(&requested(42));

    setup.start();

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);
    let servers = &codex_config(&setup)["mcp_servers"];
    let names: Vec<&String> = servers.as_object().unwrap().keys().collect();
    assert_eq!(
        names,
        ["linear", "priory"],
        "sentry comes from the person's own config"
    );
    assert_eq!(servers["linear"], json!({"enabled": false}));
    assert_no_token(&setup, &["fake/codex-args.log", "daemon.log"]);
}

#[test]
fn a_codex_run_whose_agent_names_an_mcp_server_the_person_never_defined_is_blocked() {
    let mut setup = Setup::new("mcp-codex-unknown");
    plant_codex_servers(&setup);
    fs::write(
        setup.dir.join("factory/agents/implementer/agent.md"),
        with_servers(CODEX, "[\"honeycomb\"]"),
    )
    .unwrap();
    setup.publish(&requested(42));

    setup.start();

    let tasks = setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "blocked")
    });
    assert_eq!(
        tasks[0][7],
        format!(
            "agent implementer names MCP server honeycomb, which neither {} nor {} defines under mcp_servers",
            setup.dir.join("codex/config.toml").display(),
            setup
                .dir
                .join("home/worktrees/owner/repo/1/.codex/config.toml")
                .display()
        )
    );
    assert!(
        !setup.dir.join("fake/codex-args.log").exists(),
        "codex started"
    );
    assert_no_token(&setup, &["daemon.log"]);
}

fn sign_in_rows(setup: &Setup) -> Vec<Vec<String>> {
    desk(setup, &[])
        .into_iter()
        .filter(|row| row[1] == "todo" && row[5].contains("Sign in to"))
        .collect()
}

#[test]
fn an_unattended_run_that_calls_a_connectors_authenticate_tool_is_told_to_go_on_without_it() {
    let mut setup = Setup::new("connector-denied");
    setup.calls(&[json!([
        mcp("mcp__linear__authenticate"),
        mcp("mcp__linear__complete_authentication")
    ])]);
    setup.publish(&requested(42));

    setup.start();

    for reply in setup.replied(2) {
        let reason = guard_denied(&reply).unwrap_or_else(|| panic!("{reply}"));
        assert!(reason.contains("linear"), "{reason}");
        assert!(
            reason.contains("Carry on with your other sources"),
            "{reason}"
        );
        assert!(reason.contains("result"), "{reason}");
    }
}

#[test]
fn two_runs_denied_for_one_connector_leave_one_desk_item_that_done_clears() {
    let mut setup = Setup::new("connector-desk");
    let auth = json!([mcp("mcp__linear__authenticate")]);
    setup.calls(&[auth.clone(), auth]);
    setup.publish(&requested(42));
    setup.publish(&requested(43));
    setup.start();
    setup.replied(2);

    let rows = sign_in_rows(&setup);
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert!(rows[0][5].contains("linear"), "{rows:?}");

    assert!(
        setup
            .priory(&["todo", "done", &rows[0][2]])
            .status
            .success()
    );
    assert_eq!(sign_in_rows(&setup), Vec::<Vec<String>>::new());
}

#[test]
fn an_agent_that_opts_in_may_call_authenticate() {
    let mut setup = Setup::new("connector-opt-in");
    let agent = AGENT.replace(
        "effort = \"low\"\n",
        "effort = \"low\"\nconnectorSignIn = true\n",
    );
    fs::write(setup.dir.join("factory/agents/implementer/agent.md"), agent).unwrap();
    setup.calls(&[json!([mcp("mcp__linear__authenticate")])]);
    setup.publish(&requested(42));

    setup.start();

    let replies = setup.replied(1);
    assert_eq!(guard_denied(&replies[0]), None, "{}", replies[0]);
    assert_eq!(sign_in_rows(&setup), Vec::<Vec<String>>::new());
}

#[test]
fn a_later_run_that_uses_the_connector_clears_its_desk_item() {
    let mut setup = Setup::new("connector-used");
    setup.calls(&[
        json!([mcp("mcp__linear__authenticate"), result("passed")]),
        json!([mcp("mcp__linear__list_issues")]),
    ]);
    setup.publish(&requested(42));
    setup.start();
    setup.replied(1);
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] != "running")
    });
    assert_eq!(sign_in_rows(&setup).len(), 1);

    setup.publish(&requested(43));

    setup.replied(2);
    let deadline = Instant::now() + Duration::from_secs(30);
    while !sign_in_rows(&setup).is_empty() {
        assert!(Instant::now() < deadline, "the item never cleared");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn a_connector_call_a_guard_denies_leaves_its_desk_item_open() {
    let mut setup = Setup::new("connector-denied-use");
    setup.calls(&[
        json!([mcp("mcp__linear__authenticate"), result("passed")]),
        json!([mcp("mcp__linear__create_issue")]),
    ]);
    setup.publish(&requested(42));
    setup.start();
    setup.replied(1);
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] != "running")
    });

    setup.publish(&requested(43));

    let replies = setup.replied(3);
    assert!(guard_denied(&replies[2]).is_some(), "{}", replies[2]);
    assert_eq!(sign_in_rows(&setup).len(), 1);
}
