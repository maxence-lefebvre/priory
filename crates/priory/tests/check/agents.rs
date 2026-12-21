use super::*;

const CONSULTING: &str = "name = \"demo\"\n\n[consult]\nallow = { implementer = [\"sentry\"] }\n\n[mcp.sentry]\nread_only = \"The token has the org:read and event:read scopes only.\"\n";

const INVESTIGATOR: &str = r#"+++
description = "Reads Sentry issues and answers questions about them."
harness = "claude-code"
model = "claude-haiku-5-5"
investigator = true
mcpServers = ["sentry"]
permissions = { defaultMode = "dontAsk", allow = ["mcp__sentry__get_issue_details", "Read"] }
+++
You read Sentry and answer one question.
"#;

const CONSULT_PRICES: &str =
    "[\"claude-haiku-5-5\"]\ninput = 1.0\noutput = 5.0\ncache_read = 0.1\ncache_write = 1.25\n";

/// The valid factory with the investigator sentry, which the implementer may consult, and
/// `changes` over its files.
fn consulting(name: &str, changes: &[(&str, &str)]) -> Outcome {
    let mut files = with("factory.toml", CONSULTING);
    files.push(("agents/sentry/agent.md", INVESTIGATOR));
    files.push(("prices.toml", CONSULT_PRICES));
    for (path, content) in changes {
        files.retain(|(file, _)| file != path);
        files.push((path, content));
    }
    check(&factory(name, &files))
}

#[test]
fn an_investigator_that_a_worker_may_consult_passes() {
    let outcome = consulting("investigator", &[]);

    assert_eq!(outcome.code, 0, "{}", outcome.stderr);
}

#[test]
fn each_investigator_rule_fails_with_its_line() {
    let investigator = |from: &str, to: &str| INVESTIGATOR.replace(from, to);
    let cases = [
        (
            "investigator-codex",
            (
                "agents/sentry/agent.md",
                investigator("claude-code", "codex"),
            ),
            "agents/sentry/agent.md:3: investigator `sentry` needs harness = \"claude-code\": only Claude Code takes per-tool rules",
        ),
        (
            "investigator-mode",
            ("agents/sentry/agent.md", investigator("dontAsk", "auto")),
            "agents/sentry/agent.md:7: investigator `sentry` needs permissions.defaultMode = \"dontAsk\", so every tool it may call is named in `allow`",
        ),
        (
            "investigator-bash",
            (
                "agents/sentry/agent.md",
                investigator("\"Read\"", "\"Bash(gh issue view:*)\""),
            ),
            "agents/sentry/agent.md:7: investigator `sentry` may not allow `Bash(gh issue view:*)`: it names a tool that writes",
        ),
        (
            "investigator-write",
            (
                "agents/sentry/agent.md",
                investigator("\"Read\"", "\"Write\""),
            ),
            "agents/sentry/agent.md:7: investigator `sentry` may not allow `Write`: it names a tool that writes",
        ),
        (
            "investigator-agent",
            (
                "agents/sentry/agent.md",
                investigator("\"Read\"", "\"Agent(Explore)\""),
            ),
            "agents/sentry/agent.md:7: investigator `sentry` may not allow `Agent(Explore)`: it starts a subagent, which can carry its own permission mode",
        ),
        (
            "investigator-task",
            (
                "agents/sentry/agent.md",
                investigator("\"Read\"", "\"Task\""),
            ),
            "agents/sentry/agent.md:7: investigator `sentry` may not allow `Task`: it starts a subagent, which can carry its own permission mode",
        ),
        (
            "investigator-pattern",
            (
                "agents/sentry/agent.md",
                investigator("mcp__sentry__get_issue_details", "mcp__sentry__get_*"),
            ),
            "agents/sentry/agent.md:7: investigator `sentry` may not allow `mcp__sentry__get_*`: it holds a `*`: write out each tool by its exact name",
        ),
        (
            "investigator-server",
            (
                "agents/sentry/agent.md",
                investigator("mcp__sentry__get_issue_details", "mcp__sentry"),
            ),
            "agents/sentry/agent.md:7: investigator `sentry` may not allow `mcp__sentry`: it names a whole MCP server: write out each of its tools by its exact name",
        ),
        (
            "investigator-unpriced",
            (
                "agents/sentry/agent.md",
                investigator("claude-haiku-5-5", "claude-unpriced"),
            ),
            "agents/sentry/agent.md:4: investigator `sentry` runs model `claude-unpriced`, which prices.toml does not price, so its cap cannot be enforced",
        ),
        (
            "investigator-shared",
            (
                "agents/sentry/agent.md",
                investigator(
                    "investigator = true\n",
                    "investigator = true\nsession = \"shared\"\n",
                ),
            ),
            "agents/sentry/agent.md:6: investigator `sentry` cannot take session = \"shared\": each consult starts a fresh session, so no task's data reaches another's report",
        ),
        (
            "investigator-unstated",
            (
                "factory.toml",
                CONSULTING.replace("[mcp.sentry]", "[mcp.honeycomb]"),
            ),
            "agents/sentry/agent.md:6: investigator `sentry` names MCP server `sentry`, which needs a `read_only` sentence under [mcp.sentry] in factory.toml: where the service enforces that it only reads",
        ),
        (
            "investigator-step",
            (
                "workflows/implement.toml",
                WORKFLOW.replacen("agent = \"implementer\"", "agent = \"sentry\"", 1),
            ),
            "workflows/implement.toml:4: step `implement`: agent `sentry` is an investigator, which only answers consults",
        ),
        (
            "investigator-asker",
            (
                "factory.toml",
                CONSULTING.replace("implementer = [", "sentry = ["),
            ),
            "factory.toml:3: `[consult.allow]` names investigator `sentry` as an asker: an investigator cannot consult, so a consult is one hop",
        ),
        (
            "investigator-unknown-asker",
            (
                "factory.toml",
                CONSULTING.replace("implementer = [", "nobody = ["),
            ),
            "factory.toml:3: `[consult.allow]` names `nobody`, which is no agent",
        ),
        (
            "investigator-not-one",
            (
                "factory.toml",
                CONSULTING.replace("[\"sentry\"]", "[\"implementer\"]"),
            ),
            "factory.toml:3: `[consult.allow]` lets `implementer` consult `implementer`, which is no investigator: set `investigator = true` on it",
        ),
    ];
    for (name, (path, content), line) in cases {
        let outcome = consulting(name, &[(path, &content)]);

        assert_eq!(outcome.code, 1, "{name}: {}", outcome.stderr);
        assert!(
            outcome.stderr.lines().any(|problem| problem == line),
            "{name}: {line}\nin:\n{}",
            outcome.stderr
        );
    }
}

/// The valid factory with `connectors` on its implementer, set to `list`.
fn with_connectors(name: &str, harness: &str, list: &str) -> Outcome {
    let agent = AGENT
        .replace("claude-code", harness)
        .replace(
            "mcpServers = [\"github\"]\n",
            &format!("mcpServers = [\"github\"]\nconnectors = {list}\n"),
        )
        .replace(
            "permissions = { defaultMode = \"auto\", allow = [\"Bash(cargo test:*)\", \"Edit\"], deny = [\"Bash(git push:*)\"] }",
            "permissions = { defaultMode = \"auto\" }",
        );
    check(&factory(name, &with("agents/implementer/agent.md", &agent)))
}

#[test]
fn an_agent_that_names_claude_ai_connectors_passes() {
    let outcome = with_connectors(
        "connectors",
        "claude-code",
        "[\"Linear\", \"Google Drive\"]",
    );

    assert_eq!((outcome.code, outcome.stderr.as_str()), (0, ""));
}

#[test]
fn a_connector_name_that_is_empty_repeated_prefixed_or_ambiguous_fails_the_check() {
    let cases = [
        (
            "connectors-empty",
            "[\"\"]",
            "agents/implementer/agent.md:6: `connectors` holds an empty name\n",
        ),
        (
            "connectors-twice",
            "[\"Linear\", \"Linear\"]",
            "agents/implementer/agent.md:6: `connectors` names `Linear` twice\n",
        ),
        (
            "connectors-prefixed",
            "[\"claude.ai Linear\"]",
            "agents/implementer/agent.md:6: `connectors` names `claude.ai Linear`: write the connector's name as claude.ai shows it, `Linear`, since Claude Code adds `claude.ai ` itself\n",
        ),
        (
            "connectors-ambiguous",
            "[\"Google Drive\", \"Google_Drive\"]",
            "agents/implementer/agent.md:6: `connectors` names `Google Drive` and `Google_Drive`, whose tools Claude Code names alike, mcp__claude_ai_Google_Drive__<tool>: keep one\n",
        ),
    ];
    for (name, list, stderr) in cases {
        let outcome = with_connectors(name, "claude-code", list);

        assert_eq!(
            (outcome.code, outcome.stderr.as_str()),
            (1, stderr),
            "{name}"
        );
    }
}

#[test]
fn a_codex_agent_cannot_name_a_connector() {
    let outcome = with_connectors("connectors-codex", "codex", "[\"Linear\"]");

    assert_eq!(outcome.code, 1);
    assert!(
        outcome.stderr.lines().any(|line| line
            == "agents/implementer/agent.md:6: a codex agent cannot take `connectors`: claude.ai connectors reach Claude Code alone"),
        "{}",
        outcome.stderr
    );
}

/// The valid factory with its implementer's `mcpServers` set to `list`, on `harness`.
fn with_mcp_servers(name: &str, harness: &str, list: &str) -> Outcome {
    let agent = AGENT.replace("claude-code", harness).replace(
        "mcpServers = [\"github\"]\n",
        &format!("mcpServers = {list}\n"),
    );
    check(&factory(name, &with("agents/implementer/agent.md", &agent)))
}

#[test]
fn an_agent_that_names_a_server_claude_code_provides_passes_and_only_a_near_miss_of_one_fails() {
    let passed = with_mcp_servers(
        "provided",
        "claude-code",
        "[\"github\", \"claude-artifacts\"]",
    );
    let misspelled = with_mcp_servers(
        "provided-misspelled",
        "claude-code",
        "[\"claude-artifact\"]",
    );
    let codex = with_mcp_servers("provided-codex", "codex", "[\"claude-artifacts\"]");
    let underscored = with_mcp_servers(
        "provided-underscored",
        "claude-code",
        "[\"claude_artifacts\"]",
    );
    let flow = with_mcp_servers("provided-flow", "claude-code", "[\"claude-flow\"]");
    let codex_claude = with_mcp_servers("provided-codex-claude", "codex", "[\"claude\"]");

    assert_eq!((passed.code, passed.stderr.as_str()), (0, ""));
    assert_eq!(
        (misspelled.code, misspelled.stderr.as_str()),
        (
            1,
            "agents/implementer/agent.md:5: `mcpServers` names `claude-artifact`, which Claude Code does not provide: the servers it provides are claude-artifacts\n"
        )
    );
    assert_eq!(
        (underscored.code, underscored.stderr.as_str()),
        (
            1,
            "agents/implementer/agent.md:5: `mcpServers` names `claude_artifacts`, which Claude Code does not provide: the servers it provides are claude-artifacts\n"
        )
    );
    assert_eq!((flow.code, flow.stderr.as_str()), (0, ""));
    assert!(
        !codex_claude.stderr.contains("mcpServers"),
        "a codex agent may name a server of its own called claude: {}",
        codex_claude.stderr
    );
    assert_eq!(codex.code, 1);
    assert!(
        codex.stderr.lines().any(|line| line
            == "agents/implementer/agent.md:5: a codex agent cannot take `claude-artifacts` in `mcpServers`: Claude Code provides it"),
        "{}",
        codex.stderr
    );
}

#[test]
fn an_investigator_names_a_connector_only_with_a_read_only_sentence_and_its_tools_allowed() {
    let agent = INVESTIGATOR
        .replace(
            "mcpServers = [\"sentry\"]\n",
            "mcpServers = [\"sentry\"]\nconnectors = [\"Linear\"]\n",
        )
        .replace(
            "\"Read\"]",
            "\"Read\", \"mcp__claude_ai_Linear__get_issue\"]",
        );
    let stated = format!(
        "{CONSULTING}\n[mcp.\"claude.ai Linear\"]\nread_only = \"The connector's account has read access only.\"\n"
    );
    let no_tools = agent.replace(", \"mcp__claude_ai_Linear__get_issue\"", "");

    let ok = consulting(
        "investigator-connector",
        &[
            ("agents/sentry/agent.md", &agent),
            ("factory.toml", &stated),
        ],
    );
    let unstated = consulting(
        "investigator-connector-unstated",
        &[("agents/sentry/agent.md", &agent)],
    );
    let unused = consulting(
        "investigator-connector-unused",
        &[
            ("agents/sentry/agent.md", &no_tools),
            ("factory.toml", &stated),
        ],
    );

    assert_eq!((ok.code, ok.stderr.as_str()), (0, ""));
    assert_eq!(
        (unstated.code, unstated.stderr.as_str()),
        (
            1,
            "agents/sentry/agent.md:7: investigator `sentry` names connector `Linear`, which needs a `read_only` sentence under [mcp.\"claude.ai Linear\"] in factory.toml: where the service enforces that it only reads\n"
        )
    );
    assert_eq!(
        (unused.code, unused.stderr.as_str()),
        (
            1,
            "agents/sentry/agent.md:7: investigator `sentry` names connector `Linear`, but its `allow` names none of the connector's tools: write each as mcp__claude_ai_Linear__<tool>\n"
        )
    );
}

#[test]
fn a_lead_cannot_be_an_investigator() {
    let trigger = format!("{TRIGGER}intervention = \"hands-off\"\nlead = \"sentry\"\n");

    let outcome = consulting(
        "investigator-lead",
        &[("triggers/agent-label.toml", &trigger)],
    );

    assert_eq!(outcome.code, 1);
    assert_eq!(
        outcome.stderr,
        "triggers/agent-label.toml:9: lead `sentry` is an investigator, which only answers consults\n"
    );
}

#[test]
fn a_pre_review_names_a_judge_and_a_lesson_names_an_approval_step() {
    let judge = critic_files("diff");
    let mut files = with("factory.toml", "name = \"demo\"\npre_review = \"critic\"\n");
    files.extend(judge.iter().map(|(path, text)| (*path, text.as_str())));
    files.push((
        "memories/lesson-tests.md",
        "---\nname: lesson-tests\ndescription: What a person rejected before.\nstep: implement/approve-pr\n---\nEvery pull request needs a test.\n",
    ));

    let outcome = check(&factory("pre-review-valid", &files));

    assert_eq!(outcome.stderr, "");
    assert_eq!(outcome.code, 0);
}

#[test]
fn a_pre_review_that_is_no_judge_and_a_lesson_on_no_approval_step_are_refused() {
    let mut files = with("factory.toml", "name = \"demo\"\npre_review = \"passed\"\n");
    files.extend_from_slice(&[
        ("scorers/passed.toml", PASSED),
        (
            "memories/lesson-tests.md",
            "---\nname: lesson-tests\ndescription: What a person rejected before.\nstep: implement/implement\n---\nEvery pull request needs a test.\n",
        ),
        (
            "memories/lesson-gone.md",
            "---\nname: lesson-gone\ndescription: What a person rejected before.\nstep: approve-pr\n---\nNo workflow.\n",
        ),
    ]);

    let outcome = check(&factory("pre-review-refused", &files));

    assert_eq!(outcome.code, 1);
    assert_eq!(
        outcome.stderr,
        "factory.toml:2: the pre-review `passed` is of kind outcome: a pre-review is a judge, which reads the lessons\n\
         memories/lesson-gone.md:4: `step` is `approve-pr`: a lesson names `<workflow>/<step>`, a human step with `approves`\n\
         memories/lesson-tests.md:4: `step` is `implement/implement`: a lesson names `<workflow>/<step>`, a human step with `approves`\n"
    );
}

#[test]
fn a_trigger_with_an_intent_and_noop_cases_passes() {
    let trigger = format!(
        "{TRIGGER}intent = \"Fix each labeled bug with a reviewed pull request.\"\nnoop = [\"The issue is a question, not a bug.\", \"A pull request already fixes it.\"]\n"
    );

    let outcome = check(&factory(
        "intent-ok",
        &with("triggers/agent-label.toml", &trigger),
    ));

    assert_eq!((outcome.code, outcome.stderr.as_str()), (0, ""));
}

#[test]
fn check_refuses_a_bad_journal_keep_and_a_reads_name_that_is_no_other_trigger() {
    let outcome = |name: &str, journal: &str| {
        check(&factory(
            name,
            &with(
                "triggers/agent-label.toml",
                &format!("{TRIGGER}[journal]\n{journal}\n"),
            ),
        ))
    };
    let ok = outcome("journal-ok", "keep = 500\nreads = []");
    let days = outcome("journal-days", "keep = \"90d\"");
    let zero = outcome("journal-zero", "keep = 0");
    let soon = outcome("journal-soon", "keep = \"soon\"");
    let unknown = outcome("journal-unknown", "reads = [\"daily-report\"]");
    let itself = outcome("journal-itself", "reads = [\"agent-label\"]");

    assert_eq!((ok.code, ok.stderr.as_str()), (0, ""));
    assert_eq!((days.code, days.stderr.as_str()), (0, ""));
    for (bad, message) in [
        (
            &zero,
            "`keep` is 0: keep at least 1 entry, or give a duration such as 90d",
        ),
        (
            &soon,
            "`keep` is \"soon\": give a count of entries such as 500 or a duration such as 90d",
        ),
    ] {
        assert_eq!(bad.code, 1);
        assert!(
            bad.stderr.starts_with("triggers/agent-label.toml:") && bad.stderr.contains(message),
            "{}",
            bad.stderr
        );
    }
    assert_eq!(
        (unknown.code, unknown.stderr.as_str()),
        (
            1,
            "triggers/agent-label.toml:8: `[journal] reads` lists `daily-report`, which is no trigger of the factory\n"
        )
    );
    assert_eq!(
        (itself.code, itself.stderr.as_str()),
        (
            1,
            "triggers/agent-label.toml:8: `[journal] reads` lists `agent-label` itself: its runs read their own journal already\n"
        )
    );
}

#[test]
fn an_intent_is_one_line_and_each_noop_case_says_something() {
    let blank = format!("{TRIGGER}intent = \"  \"\n");
    let lines = format!("{TRIGGER}intent = \"\"\"\nFix bugs.\nAnd more.\"\"\"\n");
    let empty = format!("{TRIGGER}intent = \"Fix bugs.\"\nnoop = [\"A question.\", \"\"]\n");

    let blank = check(&factory(
        "intent-blank",
        &with("triggers/agent-label.toml", &blank),
    ));
    let lines = check(&factory(
        "intent-lines",
        &with("triggers/agent-label.toml", &lines),
    ));
    let empty = check(&factory(
        "noop-empty",
        &with("triggers/agent-label.toml", &empty),
    ));

    assert_eq!(
        (blank.code, blank.stderr.as_str()),
        (
            1,
            "triggers/agent-label.toml:8: `intent` is empty: say in one sentence the outcome the trigger exists for\n"
        )
    );
    assert_eq!(
        (lines.code, lines.stderr.as_str()),
        (
            1,
            "triggers/agent-label.toml:8: `intent` is one sentence on one line, not 2 lines\n"
        )
    );
    assert_eq!(
        (empty.code, empty.stderr.as_str()),
        (
            1,
            "triggers/agent-label.toml:9: `noop` case 2 is empty: say which case must create no ask and no write\n"
        )
    );
}

#[test]
fn an_intent_scorer_reads_results_with_a_decision_model_in_the_factory_folder() {
    use std::os::unix::fs::PermissionsExt;
    let good = "description = \"I.\"\non = \"result\"\nkind = \"intent\"\nrun = \"scripts/decide\"\nkey_env = \"TYPESAFE_API_KEY\"\ntimeout = \"10s\"\n";
    let mut files = valid();
    files.extend_from_slice(&[
        ("scorers/intent.toml", good),
        ("scripts/decide", "#!/bin/sh\nexit 0\n"),
    ]);
    let ok = factory("intent-scorer-ok", &files);
    fs::set_permissions(ok.join("scripts/decide"), fs::Permissions::from_mode(0o755)).unwrap();
    let mut files = valid();
    files.extend_from_slice(&[
        (
            "scorers/a.toml",
            "description = \"A.\"\non = \"diff\"\nkind = \"intent\"\nexpect = [\"YES\"]\n",
        ),
        (
            "scorers/b.toml",
            "description = \"B.\"\non = \"result\"\nkind = \"intent\"\nrun = \"scripts/gone\"\nkey_env = \"sk-123 secret\"\n",
        ),
        (
            "scorers/c.toml",
            "description = \"C.\"\non = \"result\"\nkind = \"outcome\"\nexpect = [\"passed\"]\nkey_env = \"TYPESAFE_API_KEY\"\n",
        ),
    ]);

    let ok = check(&ok);
    let bad = check(&factory("intent-scorer-bad", &files));

    assert_eq!((ok.code, ok.stderr.as_str()), (0, ""));
    assert_eq!(bad.code, 1);
    assert_eq!(
        bad.stderr,
        "scorers/a.toml:2: kind `intent` reads on = \"result\", not \"diff\"\n\
         scorers/a.toml:4: an `intent` scorer takes no `expect`: its questions come from the trigger\n\
         scorers/a.toml:3: an `intent` scorer needs `run`: a decision model in the factory folder\n\
         scorers/b.toml:5: `key_env` names the environment variable that holds the model's key, such as TYPESAFE_API_KEY, never the key itself\n\
         scorers/b.toml:4: `run` names scripts/gone, which is missing from the factory folder\n\
         scorers/c.toml:5: `key_env` is for kind `intent` or `decision`, not `outcome`\n"
    );
}

#[test]
fn a_factory_folder_that_does_not_exist_is_named() {
    let dir = factory("no-such-folder", &[]).join("exampel");

    let outcome = check(&dir);

    assert_eq!(outcome.code, 1);
    assert_eq!(
        outcome.stderr,
        format!("{}: missing: no such folder\n", dir.display())
    );
}
