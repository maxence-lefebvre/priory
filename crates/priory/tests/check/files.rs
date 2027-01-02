use super::*;

#[test]
fn a_valid_factory_passes() {
    let outcome = check(&factory("valid", &valid()));

    assert_eq!(outcome.stderr, "");
    assert_eq!(outcome.code, 0);
    assert_eq!(
        outcome.stdout,
        "ok: 1 agent, 1 trigger, 1 workflow, 1 runner\n"
    );
}

#[test]
fn a_factory_in_yaml_passes() {
    let files = [
        ("factory.yaml", "name: demo\n"),
        (
            "agents/implementer/agent.md",
            "---\ndescription: Implements one task.\nharness: claude-code\n---\n# Implementation\n",
        ),
        (
            "triggers/agent-label.yaml",
            "source: github\nrepo: owner/repo\non: issues.labeled\nworkflow: implement\n",
        ),
        (
            "workflows/implement.yaml",
            "start: implement\nsteps:\n  - id: implement\n    decides: model\n    agent: implementer\n    prompt: Implement the issue.\n    effect: reversible\n    next: { passed: done, failed: stop }\n",
        ),
        ("runners/desktop.yaml", "platform: { os: linux }\n"),
    ];

    let outcome = check(&factory("yaml", &files));

    assert_eq!(outcome.stderr, "");
    assert_eq!(outcome.code, 0);
}

#[test]
fn a_yaml_rule_problem_names_its_line() {
    let files = [
        ("factory.yaml", "name: demo\n"),
        (
            "triggers/agent-label.yaml",
            "source: github\nrepo: owner/repo\non: issues.labeled\nworkflow: deploy\n",
        ),
        (
            "workflows/implement.yaml",
            "start: implement\nsteps:\n  - id: implement\n    decides: model\n    agent: reviewer\n    prompt: Implement the issue.\n    effect: reversible\n    next: { passed: done }\n",
        ),
    ];

    let outcome = check(&factory("yaml-lines", &files));

    assert_eq!(outcome.code, 1);
    assert_eq!(
        outcome.stderr,
        "triggers/agent-label.yaml:4: workflow `deploy` does not exist\n\
         workflows/implement.yaml:3: step `implement`: agent `reviewer` does not exist\n"
    );
}

#[test]
fn an_unknown_field_names_its_file_and_line() {
    let agent = "---\ndescription: Implements one task.\nharness: claude-code\nmodle: opus\n---\n";

    let outcome = check(&factory(
        "unknown-field",
        &with("agents/implementer/agent.md", agent),
    ));

    assert_eq!(outcome.code, 1);
    assert_eq!(
        outcome.stderr,
        "agents/implementer/agent.md:4:1: unknown field `modle`, expected one of description, harness, model, effort, runner, session, compactAt, idleCompactAt, freshAfterIdle, contextGauge, contextWindow, onChange, memory, disk, mcpServers, connectors, accounts, skills, connectorSignIn, secrets, investigator, permissions\n"
    );
}

#[test]
fn an_unknown_permission_mode_names_its_file_and_line() {
    let agent = "+++\ndescription = \"Implements one task.\"\nharness = \"claude-code\"\npermissions = { defaultMode = \"yolo\" }\n+++\n";

    let outcome = check(&factory(
        "unknown-mode",
        &with("agents/implementer/agent.md", agent),
    ));

    assert_eq!(outcome.code, 1);
    assert!(
        outcome.stderr.starts_with("agents/implementer/agent.md:4:")
            && outcome.stderr.contains("yolo"),
        "{}",
        outcome.stderr
    );
}

#[test]
fn a_codex_agent_passes_and_its_claude_only_permissions_are_refused_with_their_line() {
    let codex = "+++\ndescription = \"Implements one task.\"\nharness = \"codex\"\nmodel = \"gpt-6-astra\"\neffort = \"high\"\npermissions = { defaultMode = \"acceptEdits\" }\n+++\nMake the change.\n";
    let outcome = check(&factory(
        "codex",
        &with("agents/implementer/agent.md", codex),
    ));
    assert_eq!((outcome.code, outcome.stderr.as_str()), (0, ""));

    let claude_only = "+++\ndescription = \"Implements one task.\"\nharness = \"codex\"\n\n[permissions]\ndefaultMode = \"plan\"\nallow = [\"Bash(cargo test:*)\"]\ndeny = [\"Bash(git push:*)\"]\n+++\n";
    let outcome = check(&factory(
        "codex-claude-only",
        &with("agents/implementer/agent.md", claude_only),
    ));

    assert_eq!(outcome.code, 1);
    assert_eq!(
        outcome.stderr,
        "agents/implementer/agent.md:5: a codex agent cannot take `permissions.defaultMode = \"plan\"`: use manual, acceptEdits, auto or dontAsk\n\
         agents/implementer/agent.md:5: a codex agent cannot take `permissions.allow`: Codex has no per-tool rules, so its sandbox and approvals follow `defaultMode` alone\n\
         agents/implementer/agent.md:5: a codex agent cannot take `permissions.deny`: Codex has no per-tool rules, so its sandbox and approvals follow `defaultMode` alone\n"
    );
}

#[test]
fn compact_at_takes_a_positive_token_count_on_a_claude_or_codex_agent() {
    let agent = |harness: &str, compact_at: &str| {
        format!(
            "+++\ndescription = \"Leads.\"\nharness = \"{harness}\"\ncompactAt = {compact_at}\n+++\n"
        )
    };
    let outcome = check(&factory(
        "compact-at",
        &with(
            "agents/implementer/agent.md",
            &agent("claude-code", "150000"),
        ),
    ));
    assert_eq!((outcome.code, outcome.stderr.as_str()), (0, ""));

    for (name, compact_at) in [("zero", "0"), ("negative", "-5"), ("words", "\"lots\"")] {
        let outcome = check(&factory(
            &format!("compact-at-{name}"),
            &with(
                "agents/implementer/agent.md",
                &agent("claude-code", compact_at),
            ),
        ));
        assert_eq!(outcome.code, 1, "{compact_at}");
        assert!(
            outcome.stderr.starts_with("agents/implementer/agent.md:4:"),
            "{compact_at}: {}",
            outcome.stderr
        );
    }

    let outcome = check(&factory(
        "compact-at-codex",
        &with("agents/implementer/agent.md", &agent("codex", "150000")),
    ));
    assert_eq!((outcome.code, outcome.stderr.as_str()), (0, ""));
}

#[test]
fn context_gauge_is_a_percent_of_a_claude_code_agent_s_window() {
    let agent = |harness: &str, key: &str| {
        format!("+++\ndescription = \"Implements.\"\nharness = \"{harness}\"\n{key}\n+++\n")
    };
    for (name, key) in [
        ("gauge-off", "contextGauge = 0"),
        ("gauge-full", "contextGauge = 100\ncontextWindow = 200000"),
    ] {
        let outcome = check(&factory(
            name,
            &with("agents/implementer/agent.md", &agent("claude-code", key)),
        ));
        assert_eq!((outcome.code, outcome.stderr.as_str()), (0, ""), "{name}");
    }
    for (name, harness, key, refusal) in [
        (
            "gauge-past-100",
            "claude-code",
            "contextGauge = 101",
            "agents/implementer/agent.md:4: `contextGauge` is a percent of the context window: 101 is past 100. Set 0 to turn it off\n",
        ),
        (
            "gauge-codex",
            "codex",
            "contextGauge = 85",
            "agents/implementer/agent.md:4: a codex agent cannot take `contextGauge`: the gauge reads Claude Code's transcript. Use `compactAt`\n",
        ),
        (
            "window-cloud",
            "claude-cloud",
            "contextWindow = 200000",
            "agents/implementer/agent.md:4: harness = \"claude-cloud\" cannot take `contextWindow`: Priory cannot read a cloud session's context\n",
        ),
    ] {
        let outcome = check(&factory(
            name,
            &with("agents/implementer/agent.md", &agent(harness, key)),
        ));
        // A cloud agent's step also gets the cloud step's own refusals.
        assert_eq!(outcome.code, 1, "{name}");
        assert!(
            outcome.stderr.starts_with(refusal),
            "{name}: {}",
            outcome.stderr
        );
    }
    let negative = check(&factory(
        "gauge-negative",
        &with(
            "agents/implementer/agent.md",
            &agent("claude-code", "contextGauge = -1"),
        ),
    ));
    assert_eq!(negative.code, 1);
    assert!(
        negative.stderr.contains("contextGauge") || negative.stderr.contains("-1"),
        "{}",
        negative.stderr
    );
}

#[test]
fn idle_compact_at_and_on_change_need_a_shared_claude_agent() {
    let agent = |harness: &str, session: &str, key: &str| {
        format!(
            "+++\ndescription = \"Leads.\"\nharness = \"{harness}\"\nsession = \"{session}\"\n{key}\n+++\n"
        )
    };
    let shared = agent(
        "claude-code",
        "shared",
        "idleCompactAt = 60000\nonChange = \"fresh\"",
    );
    let outcome = check(&factory(
        "idle-shared",
        &with("agents/implementer/agent.md", &shared),
    ));
    assert_eq!((outcome.code, outcome.stderr.as_str()), (0, ""));

    for (name, harness, session, key, refusal) in [
        (
            "idle-per-task",
            "claude-code",
            "per-task",
            "idleCompactAt = 60000",
            "agents/implementer/agent.md:5: `idleCompactAt` needs `session = \"shared\"`: only a shared session is resumed across tasks\n",
        ),
        (
            "fresh-per-task",
            "claude-code",
            "per-task",
            "onChange = \"fresh\"",
            "agents/implementer/agent.md:5: `onChange` needs `session = \"shared\"`: only a shared session is resumed across tasks\n",
        ),
        (
            "idle-codex",
            "codex",
            "shared",
            "idleCompactAt = 60000",
            "agents/implementer/agent.md:5: a codex agent cannot take `idleCompactAt`: a resumed Codex session sends no `SessionStart` before its first prompt, so Priory never knows when to type `/compact`\n",
        ),
    ] {
        let outcome = check(&factory(
            name,
            &with("agents/implementer/agent.md", &agent(harness, session, key)),
        ));
        assert_eq!(
            (outcome.code, outcome.stderr.as_str()),
            (1, refusal),
            "{name}"
        );
    }
}

#[test]
fn fresh_after_idle_needs_a_shared_agent_and_no_idle_compaction_it_would_waste() {
    let agent = |harness: &str, session: &str, key: &str| {
        format!(
            "+++\ndescription = \"Leads.\"\nharness = \"{harness}\"\nsession = \"{session}\"\n{key}\n+++\n"
        )
    };
    let warning = "warning: agents/implementer/agent.md:5: `idleCompactAt` compacts a session that `freshAfterIdle` drops later, unless a task resumes it in between: keep one of the two\n";
    for (name, harness, session, key, code, stderr) in [
        (
            "fresh-codex",
            "codex",
            "shared",
            "freshAfterIdle = \"10m\"",
            0,
            "",
        ),
        (
            "fresh-idle-per-task",
            "claude-code",
            "per-task",
            "freshAfterIdle = \"10m\"",
            1,
            "agents/implementer/agent.md:5: `freshAfterIdle` needs `session = \"shared\"`: only a shared session is resumed across tasks\n",
        ),
        (
            "fresh-before-compaction",
            "claude-code",
            "shared",
            "freshAfterIdle = \"55m\"\nidleCompactAt = 60000",
            1,
            "agents/implementer/agent.md:5: `freshAfterIdle` of 55 minutes or less cannot go with `idleCompactAt`: the idle compaction runs at 55 minutes, on a session no task resumes again\n",
        ),
        (
            "fresh-after-compaction",
            "claude-code",
            "shared",
            "freshAfterIdle = \"2h\"\nidleCompactAt = 60000",
            0,
            warning,
        ),
    ] {
        let outcome = check(&factory(
            name,
            &with("agents/implementer/agent.md", &agent(harness, session, key)),
        ));
        assert_eq!(
            (outcome.code, outcome.stderr.as_str()),
            (code, stderr),
            "{name}"
        );
    }
}

#[test]
fn the_bypass_permissions_mode_is_refused() {
    let agent = "+++\ndescription = \"Implements one task.\"\nharness = \"claude-code\"\npermissions = { defaultMode = \"bypassPermissions\" }\n+++\n";

    let outcome = check(&factory(
        "bypass-mode",
        &with("agents/implementer/agent.md", agent),
    ));

    assert_eq!(outcome.code, 1);
    assert!(
        outcome.stderr.starts_with("agents/implementer/agent.md:4:")
            && outcome
                .stderr
                .contains("Priory never skips permission checks"),
        "{}",
        outcome.stderr
    );
}

#[test]
fn a_toml_syntax_error_names_its_file_and_line() {
    let runner = "platform = { os = \"linux\" }\nagents = { cpu = 50% }\n";

    let outcome = check(&factory(
        "toml-syntax",
        &with("runners/desktop.toml", runner),
    ));

    assert_eq!(outcome.code, 1);
    assert!(
        outcome.stderr.starts_with("runners/desktop.toml:2:"),
        "{}",
        outcome.stderr
    );
}

#[test]
fn a_trigger_must_name_an_existing_workflow() {
    let trigger = "source = \"github\"\nrepo = \"owner/repo\"\non = \"issues.labeled\"\nworkflow = \"deploy\"\n";

    let outcome = check(&factory(
        "trigger-workflow",
        &with("triggers/agent-label.toml", trigger),
    ));

    assert_eq!(outcome.code, 1);
    assert_eq!(
        outcome.stderr,
        "triggers/agent-label.toml:4: workflow `deploy` does not exist\n"
    );
}

#[test]
fn a_model_step_must_name_an_existing_agent() {
    let workflow = WORKFLOW.replace("agent = \"implementer\"", "agent = \"reviewer\"");

    let outcome = check(&factory(
        "step-agent",
        &with("workflows/implement.toml", &workflow),
    ));

    assert_eq!(outcome.code, 1);
    assert_eq!(
        outcome.stderr,
        "workflows/implement.toml:4: step `implement`: agent `reviewer` does not exist\n"
    );
}
