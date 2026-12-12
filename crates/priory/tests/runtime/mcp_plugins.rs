use super::mcp_servers::{assert_no_token, plant_connectors, with_connectors};
use super::*;

/// Plants the person's Claude Code plugins: `tools@local` serves `db`, holding the token;
/// `off@local` serves `cache` but is turned off; `broken@local` has a malformed manifest;
/// `my-tools.v2@local` serves `db.main-1`.
fn plant_plugins(setup: &Setup) {
    let claude = setup.dir.join("claude");
    let cache = claude.join("plugins/cache/local");
    let mut installs = serde_json::Map::new();
    for plugin in ["tools", "off", "broken", "my-tools.v2"] {
        fs::create_dir_all(cache.join(plugin).join(".claude-plugin")).unwrap();
        installs.insert(
            format!("{plugin}@local"),
            json!([{"scope": "user", "installPath": cache.join(plugin)}]),
        );
    }
    fs::write(
        claude.join("plugins/installed_plugins.json"),
        json!({"version": 2, "plugins": installs}).to_string(),
    )
    .unwrap();
    fs::write(
        cache.join("tools/.mcp.json"),
        json!({"mcpServers": {"db": {"command": "npx", "env": {"DB_TOKEN": TOKEN}}}}).to_string(),
    )
    .unwrap();
    fs::write(
        cache.join("my-tools.v2/.mcp.json"),
        json!({"db.main-1": {"command": "x"}}).to_string(),
    )
    .unwrap();
    fs::write(
        cache.join("off/.claude-plugin/plugin.json"),
        json!({"name": "off", "mcpServers": {"cache": {"command": "x"}}}).to_string(),
    )
    .unwrap();
    fs::write(
        cache.join("broken/.claude-plugin/plugin.json"),
        format!(r#"{{"name": "broken", "mcpServers": {{"x": {{"env": {{"T": "{TOKEN}""#),
    )
    .unwrap();
    fs::write(
        claude.join("settings.json"),
        json!({"enabledPlugins": {"tools@local": true, "off@local": false, "broken@local": true,
            "my-tools.v2@local": true}})
        .to_string(),
    )
    .unwrap();
}

fn denied(args: &[String]) -> serde_json::Value {
    let settings = &args[args.iter().position(|arg| arg == "--settings").unwrap() + 1];
    let settings: serde_json::Value = serde_json::from_str(settings).unwrap();
    settings["permissions"]["deny"].clone()
}

#[test]
fn a_connector_run_hides_an_enabled_plugins_server_and_skips_a_malformed_manifest_with_a_warning() {
    let mut setup = Setup::new("plugin-denied");
    plant_connectors(&setup, &["claude.ai Linear"]);
    plant_plugins(&setup);
    fs::write(
        setup.dir.join("factory/agents/implementer/agent.md"),
        with_connectors("[\"Linear\"]"),
    )
    .unwrap();
    setup.calls(&[json!([mcp("mcp__plugin_tools_db__query")])]);
    setup.publish(&requested(42));

    setup.start();

    let replies = setup.replied(1);
    let (args, _, _) = claude_mcp(&setup);
    assert_eq!(
        denied(&args),
        json!([
            "Bash(git push:*)",
            "mcp__claude_ai_Slack",
            "mcp__linear",
            "mcp__notion",
            "mcp__plugin_my-tools_v2_db_main-1",
            "mcp__plugin_tools_db"
        ]),
        "the enabled plugin's server is denied, the turned-off one is not listed"
    );
    let reason = guard_denied(&replies[0]).unwrap_or_else(|| panic!("{}", replies[0]));
    assert!(reason.contains("`plugin_tools_db`"), "{reason}");
    let log = fs::read_to_string(setup.dir.join("daemon.log")).unwrap();
    assert!(
        log.contains("priory daemon: agent implementer: skipped ")
            && log.contains(r#"broken/.claude-plugin/plugin.json": not valid JSON at line 1"#),
        "{log}"
    );
    assert_no_token(&setup, &["fake/args.log", "daemon.log"]);
}

#[test]
fn a_run_without_connectors_keeps_strict_mcp_config_and_gets_no_plugin_rule() {
    let mut setup = Setup::new("plugin-strict");
    plant_connectors(&setup, &[]);
    plant_plugins(&setup);
    setup.publish(&requested(42));

    setup.start();

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);
    let (args, _, _) = claude_mcp(&setup);
    assert!(
        args.iter().any(|arg| arg == "--strict-mcp-config"),
        "{args:?}"
    );
    assert!(
        !denied(&args).to_string().contains("mcp__plugin"),
        "{args:?}"
    );
    let log = fs::read_to_string(setup.dir.join("daemon.log")).unwrap();
    assert!(!log.contains("plugin.json"), "{log}");
    assert_no_token(&setup, &["fake/args.log", "daemon.log"]);
}
