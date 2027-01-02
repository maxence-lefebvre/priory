use super::*;

const SECOND: &str = r#"platform = { os = "linux" }
accounts = [{ name = "second", dir = "~/.claude-second" }]
"#;

/// `check`'s outcome on the valid factory with `agent` as its agent, `settings` as its
/// `factory.toml` and `runner` as its runner file.
fn checked(name: &str, agent: &str, settings: &str, runner: &str) -> Outcome {
    let mut files = with("agents/implementer/agent.md", agent);
    files.retain(|(path, _)| !["factory.toml", "runners/desktop.toml"].contains(path));
    files.push(("factory.toml", settings));
    files.push(("runners/desktop.toml", runner));
    check(&factory(name, &files))
}

fn agent_with(keys: &str) -> String {
    AGENT.replacen("session = ", &format!("{keys}\nsession = "), 1)
}

#[test]
fn each_accounts_key_that_could_move_a_run_off_main_or_names_nothing_is_refused() {
    let room = "name = \"demo\"\n\n[accounts]\npick = \"room\"\n";
    let cases = [
        (
            "accounts-connectors",
            agent_with("connectors = [\"Linear\"]\naccounts = [\"main\", \"second\"]"),
            room,
            SECOND,
            "`accounts` names `second`, whose runner file entry lists no connector `Linear` in `connectors`, so no run of this agent may start on it",
        ),
        (
            "accounts-connectors-near",
            agent_with("connectors = [\"Honeycomb\"]\naccounts = [\"main\", \"second\"]"),
            room,
            "platform = { os = \"linux\" }\naccounts = [{ name = \"second\", dir = \"~/.claude-second\", connectors = [\"Honeycomb MCP\"] }]\n",
            "`accounts` names `second`, whose runner file entry lists no connector `Honeycomb` in `connectors`, so no run of this agent may start on it: it lists `Honeycomb MCP`, and names must match exactly",
        ),
        (
            "accounts-cloud",
            agent_with("accounts = [\"main\", \"second\"]").replace("claude-code", "claude-cloud"),
            room,
            SECOND,
            "`accounts` names `second`, whose runner file entry names no `cloud_environment`, so no cloud run may start on it",
        ),
        (
            "accounts-cloud-id",
            AGENT.to_owned(),
            room,
            "platform = { os = \"linux\" }\naccounts = [{ name = \"second\", dir = \"~/.claude-second\", cloud_environment = \"ccpool_1\" }]\n",
            "`accounts` gives `second` the cloud environment \"ccpool_1\": give its `env_` id",
        ),
        (
            "accounts-codex",
            agent_with("accounts = [\"main\"]").replace("claude-code", "codex"),
            room,
            SECOND,
            "a codex agent cannot take `accounts`: it runs on another plan",
        ),
        (
            "accounts-unknown",
            agent_with("accounts = [\"main\", \"third\"]"),
            room,
            SECOND,
            "`accounts` names `third`, which no runner file's `accounts` names",
        ),
        (
            "accounts-empty",
            agent_with("accounts = []"),
            room,
            SECOND,
            "`accounts` is empty: name at least `main`, or leave it out",
        ),
        (
            "accounts-nothing-to-pick",
            AGENT.to_owned(),
            room,
            RUNNER,
            "`[accounts] pick = \"room\"` has no account to pick: no runner file names one under `accounts`",
        ),
        (
            "accounts-ceiling",
            AGENT.to_owned(),
            room,
            "platform = { os = \"linux\" }\naccounts = [{ name = \"second\", dir = \"~/.claude-second\", ceiling = { seven_day = 0 } }]\n",
            "`accounts` gives `second` a seven_day ceiling of 0: give 1 to 100",
        ),
    ];
    for (name, agent, settings, runner, refusal) in cases {
        let outcome = checked(name, &agent, settings, runner);
        assert_eq!(outcome.code, 1, "{name}: {}", outcome.stderr);
        assert!(
            outcome.stderr.lines().any(|line| line.ends_with(refusal)),
            "{name}: {}",
            outcome.stderr
        );
    }
}

#[test]
fn pick_room_passes_with_a_notice_on_the_terms_and_the_default_prints_none() {
    let agent = agent_with("accounts = [\"main\", \"second\"]");
    let room = checked(
        "accounts-room",
        &agent,
        "name = \"demo\"\n\n[accounts]\npick = \"room\"\n",
        SECOND,
    );
    let off = checked("accounts-off", &agent, "name = \"demo\"\n", SECOND);

    assert_eq!(
        (room.code, room.stderr.as_str()),
        (
            0,
            "warning: factory.toml:3: `[accounts] pick = \"room\"` starts runs on another Claude account when the main one is full. Anthropic's terms do not say whether this use of several subscriptions is allowed: https://maxence-lefebvre.github.io/priory/design/multiple-accounts.html#what-anthropics-terms-say\n"
        )
    );
    assert_eq!((off.code, off.stderr.as_str()), (0, ""));
}

#[test]
fn a_cloud_agent_may_name_an_account_with_its_own_cloud_environment() {
    let room = "name = \"demo\"\n\n[accounts]\npick = \"room\"\n";
    let runner = "platform = { os = \"linux\" }\naccounts = [{ name = \"second\", dir = \"~/.claude-second\", cloud_environment = \"env_01second\" }]\n";
    for (name, accounts) in [
        ("accounts-cloud-named", "accounts = [\"main\", \"second\"]"),
        ("accounts-cloud-any", "accounts = \"any\""),
    ] {
        let agent = agent_with(accounts).replace("claude-code", "claude-cloud");
        let outcome = checked(name, &agent, room, runner);
        assert!(
            !outcome.stderr.contains("`accounts`"),
            "{name}: {}",
            outcome.stderr
        );
    }
}

#[test]
fn an_agent_with_connectors_may_name_an_account_that_lists_each_of_them() {
    let room = "name = \"demo\"\n\n[accounts]\npick = \"room\"\n";
    let runner = "platform = { os = \"linux\" }\naccounts = [{ name = \"second\", dir = \"~/.claude-second\", connectors = [\"Linear\"] }]\n";
    let agent = agent_with("connectors = [\"Linear\"]\naccounts = [\"main\", \"second\"]");
    let outcome = checked("accounts-connectors-listed", &agent, room, runner);
    assert!(!outcome.stderr.contains("`accounts`"), "{}", outcome.stderr);
}
