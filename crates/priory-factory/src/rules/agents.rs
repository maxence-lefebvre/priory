//! The checks of agents: skills, connectors, Codex, investigators and leads.

use super::problem;
use crate::factory::{
    Agent, CODEX_PROMPT_LIMIT, Factory, Harness, IDLE_COMPACT_AFTER, INSTRUCTIONS, Intervention,
    Loaded, OnChange, PermissionMode, Problem, Session, Trigger, Workflow, join_instructions,
};
use crate::skills::Known;
use priory_runtime::servers;
use std::collections::BTreeSet;
use std::path::Path;

/// Refuses an empty or repeated name in an agent's `skills`, and a name nobody holds, unless the
/// factory has `[kit]` and no checkout of it is loaded.
pub(super) fn check_skills(known: Known, agent: &Loaded<Agent>, problems: &mut Vec<Problem>) {
    let Some(skills) = &agent.value.skills else {
        return;
    };
    let line = agent.lines.field("skills");
    for message in skill_names(known, skills, None) {
        problems.push(problem(agent, line, message));
    }
}

/// Refuses `skills` on a step with no agent, or whose agent shares its session or runs in the
/// cloud, since those get their skills per agent; and in a step's list, what an agent's list
/// refuses, and a name outside its agent's own list.
pub(super) fn check_step_skills(
    known: Known,
    workflow: &Loaded<Workflow>,
    problems: &mut Vec<Problem>,
) {
    for (index, step) in workflow.value.steps.iter().enumerate() {
        let Some(skills) = &step.skills else {
            continue;
        };
        let mut report = |message: String| {
            problems.push(problem(
                workflow,
                workflow.lines.step(index),
                format!("step `{}`: {message}", step.id),
            ))
        };
        let Some(agent) = step
            .agent
            .as_ref()
            .and_then(|name| known.factory.agents.get(name))
        else {
            report("only a model step with an `agent` has `skills`".into());
            continue;
        };
        if matches!(agent.value.session, Session::Shared) {
            report("a step whose agent shares its session cannot have `skills`: the session's digest and its idle compaction follow the agent's list".into());
            continue;
        }
        if matches!(agent.value.harness, Harness::ClaudeCloud) {
            report("a cloud step cannot have `skills`: its environment's setup script writes the agent's skills".into());
            continue;
        }
        for message in skill_names(known, skills, agent.value.skills.as_deref()) {
            report(message);
        }
    }
}

/// The problems of the `skills` list `names`, which may name only skills of `within` when set.
fn skill_names(known: Known, names: &[String], within: Option<&[String]>) -> Vec<String> {
    let mut messages = Vec::new();
    let mut seen = BTreeSet::new();
    for name in names {
        let message = if name.is_empty() {
            "`skills` holds an empty name".to_owned()
        } else if !seen.insert(name) {
            format!("`skills` names `{name}` twice")
        } else if let Some(within) = within.filter(|within| !within.contains(name)) {
            format!(
                "`skills` names `{name}`, which its agent's `skills` lacks: {}",
                list_or_none(within.iter().map(String::as_str))
            )
        } else if known.kit_unseen() || known.source(name).is_some() {
            continue;
        } else if known.kit.is_some() {
            format!(
                "`skills` names `{name}`, which neither this factory nor the kit holds: {}",
                list_or_none(known.names().into_iter())
            )
        } else {
            format!(
                "`skills` names `{name}`, which is not a skill of this factory: {}",
                list_or_none(known.names().into_iter())
            )
        };
        messages.push(message);
    }
    messages
}

fn list_or_none<'a>(names: impl Iterator<Item = &'a str>) -> String {
    let names: Vec<&str> = names.collect();
    if names.is_empty() {
        "it has none".to_owned()
    } else {
        names.join(", ")
    }
}

/// Refuses a connector name that is empty, repeated, written with Claude Code's `claude.ai `
/// prefix, or whose tools Claude Code would name as another's, and any connector on a Codex agent.
/// Whether the person's account has the connector only the runner can tell, when the run starts.
pub(super) fn check_connectors(agent: &Loaded<Agent>, problems: &mut Vec<Problem>) {
    let connectors = &agent.value.connectors;
    let line = agent.lines.field("connectors");
    if !connectors.is_empty() && matches!(agent.value.harness, Harness::Codex) {
        let message =
            "a codex agent cannot take `connectors`: claude.ai connectors reach Claude Code alone";
        problems.push(problem(agent, line, message.into()));
    }
    let mut seen: Vec<(&String, String)> = Vec::new();
    for name in connectors {
        let tools = servers::tool_server(&servers::connector_server(name));
        let message = if name.trim().is_empty() {
            "`connectors` holds an empty name".to_owned()
        } else if let Some(bare) = name.strip_prefix(servers::CONNECTOR) {
            format!(
                "`connectors` names `{name}`: write the connector's name as claude.ai shows it, `{bare}`, since Claude Code adds `{}` itself",
                servers::CONNECTOR
            )
        } else if seen.iter().any(|(other, _)| *other == name) {
            format!("`connectors` names `{name}` twice")
        } else if let Some((other, _)) = seen.iter().find(|(_, other)| *other == tools) {
            format!(
                "`connectors` names `{other}` and `{name}`, whose tools Claude Code names alike, mcp__{tools}__<tool>: keep one"
            )
        } else {
            seen.push((name, tools));
            continue;
        };
        problems.push(problem(agent, line, message));
    }
}

/// Refuses a server Claude Code provides on a Codex agent, and a near miss of one on a Claude Code
/// agent: a name equal to a provided one, or a prefix of one, once lowercased without `-` and `_`.
/// A cloud agent's are refused with its other keys.
pub(super) fn check_provided(agent: &Loaded<Agent>, problems: &mut Vec<Problem>) {
    let norm = |name: &str| name.to_lowercase().replace(['-', '_'], "");
    let line = agent.lines.field("mcpServers");
    for name in &agent.value.mcp_servers {
        let provided = servers::PROVIDED.contains(&name.as_str());
        let message = match agent.value.harness {
            Harness::Codex if provided => format!(
                "a codex agent cannot take `{name}` in `mcpServers`: Claude Code provides it"
            ),
            Harness::ClaudeCode
                if !provided
                    && servers::PROVIDED.iter().any(|known| {
                        let (name, known) = (norm(name), norm(known));
                        name.starts_with(&known) || known.starts_with(&name)
                    }) =>
            {
                format!(
                    "`mcpServers` names `{name}`, which Claude Code does not provide: the servers it provides are {}",
                    servers::PROVIDED.join(", ")
                )
            }
            _ => continue,
        };
        problems.push(problem(agent, line, message));
    }
}

/// Refuses a `contextGauge` past 100, and the gauge's keys on a Codex agent, whose transcript
/// Priory reads apart from Claude's. A cloud agent's are refused with its other keys.
pub(super) fn check_gauge(agent: &Loaded<Agent>, problems: &mut Vec<Problem>) {
    let value = &agent.value;
    if let Some(percent) = value.context_gauge.filter(|percent| *percent > 100) {
        let message = format!(
            "`contextGauge` is a percent of the context window: {percent} is past 100. Set 0 to turn it off"
        );
        problems.push(problem(agent, agent.lines.field("contextGauge"), message));
    }
    if !matches!(value.harness, Harness::Codex) {
        return;
    }
    for (field, set) in [
        ("contextGauge", value.context_gauge.is_some()),
        ("contextWindow", value.context_window.is_some()),
    ] {
        if set {
            let message = format!(
                "a codex agent cannot take `{field}`: the gauge reads Claude Code's transcript. Use `compactAt`"
            );
            problems.push(problem(agent, agent.lines.field(field), message));
        }
    }
}

/// Refuses the keys that only a shared session reads.
pub(super) fn check_shared(agent: &Loaded<Agent>, problems: &mut Vec<Problem>) {
    let value = &agent.value;
    if matches!(value.session, Session::Shared) {
        if fresh_before_idle_compact(value) == Some(true) {
            let message = "`freshAfterIdle` of 55 minutes or less cannot go with `idleCompactAt`: the idle compaction runs at 55 minutes, on a session no task resumes again".to_owned();
            problems.push(problem(agent, agent.lines.field("freshAfterIdle"), message));
        }
        return;
    }
    for (field, set) in [
        ("idleCompactAt", value.idle_compact_at.is_some()),
        ("freshAfterIdle", value.fresh_after_idle.is_some()),
        ("onChange", value.on_change != OnChange::Tell),
    ] {
        if set {
            let message = format!(
                "`{field}` needs `session = \"shared\"`: only a shared session is resumed across tasks"
            );
            problems.push(problem(agent, agent.lines.field(field), message));
        }
    }
}

/// With both `freshAfterIdle` and `idleCompactAt` set: whether the session starts over before the
/// idle compaction would run.
pub(super) fn fresh_before_idle_compact(value: &Agent) -> Option<bool> {
    value.idle_compact_at?;
    Some(value.fresh_after_idle? <= IDLE_COMPACT_AFTER)
}

/// Refuses the Claude Code permissions a Codex run cannot apply.
pub(super) fn check_codex(known: Known, agent: &Loaded<Agent>, problems: &mut Vec<Problem>) {
    let factory = known.factory;
    let value = &agent.value;
    if !matches!(value.harness, Harness::Codex) {
        return;
    }
    // What a Codex run gets as `developer_instructions`, as the daemon joins it.
    let name = file_name_of(agent);
    let named = value.skills.as_deref();
    let instructions = join_instructions(
        &known.codex_instructions(named),
        &factory.consult_index(&name),
    );
    let size = join_instructions(&instructions, &factory.prompt(value)).len();
    if size > CODEX_PROMPT_LIMIT {
        let mut parts = Vec::new();
        let (instructions, memories, skills) = known.parts(named);
        if instructions {
            parts.push(INSTRUCTIONS);
        }
        if memories {
            parts.push("the memory index");
        }
        if skills {
            parts.push("the skill index");
        }
        if !factory.consult_index(&name).is_empty() {
            parts.push("the investigator index");
        }
        let (parts, they) = if parts.is_empty() {
            ("its own prompt".to_owned(), "it is")
        } else {
            (
                format!("{} and its own prompt", parts.join(", ")),
                "together they are",
            )
        };
        problems.push(problem(
            agent,
            agent.lines.field("harness"),
            format!("a codex agent takes {parts} on its command line, as `developer_instructions`: {they} {size} bytes, over the limit of {CODEX_PROMPT_LIMIT}"),
        ));
    }
    if value.idle_compact_at.is_some() {
        let message = "a codex agent cannot take `idleCompactAt`: a resumed Codex session sends no `SessionStart` before its first prompt, so Priory never knows when to type `/compact`";
        problems.push(problem(
            agent,
            agent.lines.field("idleCompactAt"),
            message.into(),
        ));
    }
    let line = agent.lines.field("permissions");
    let permissions = &value.permissions;
    if matches!(permissions.default_mode, Some(PermissionMode::Plan)) {
        let message = "a codex agent cannot take `permissions.defaultMode = \"plan\"`: use manual, acceptEdits, auto or dontAsk";
        problems.push(problem(agent, line, message.into()));
    }
    for (field, rules) in [("allow", &permissions.allow), ("deny", &permissions.deny)] {
        if !rules.is_empty() {
            problems.push(problem(
                agent,
                line,
                format!("a codex agent cannot take `permissions.{field}`: Codex has no per-tool rules, so its sandbox and approvals follow `defaultMode` alone"),
            ));
        }
    }
}

/// Whether `url` keeps a bearer token off the network in plain text: https, or http to loopback.
pub(super) fn secure(url: &str) -> bool {
    if url.starts_with("https://") {
        return true;
    }
    let Some(rest) = url.strip_prefix("http://") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host = match authority.strip_prefix('[') {
        Some(bracketed) => bracketed.split(']').next().unwrap_or_default(),
        None => authority
            .rsplit_once(':')
            .map_or(authority, |(host, _)| host),
    };
    host == "localhost"
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
}

/// The agent's name: the folder that holds its `agent.md`.
fn file_name_of(agent: &Loaded<Agent>) -> String {
    agent
        .file
        .parent()
        .and_then(Path::file_name)
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// The tools an investigator's `allow` may never name: each one writes. Its run's `claude` gets
/// them, and [`SUBAGENT_TOOLS`], in `--disallowedTools` too.
const WRITING_TOOLS: [&str; 5] = ["Edit", "MultiEdit", "Write", "NotebookEdit", "Bash"];

/// The tools that start a Claude Code subagent, whose own `permissionMode` an investigator's
/// rules would not bind.
const SUBAGENT_TOOLS: [&str; 2] = ["Agent", "Task"];

/// An investigator reads and never writes: every tool it may call is named, none of them writes,
/// and each MCP server it names carries a person's statement of where its limit is enforced.
pub(super) fn check_investigator(
    factory: &Factory,
    name: &str,
    agent: &Loaded<Agent>,
    problems: &mut Vec<Problem>,
) {
    let value = &agent.value;
    if !value.investigator {
        return;
    }
    let mut refuse = |field: &str, message: String| {
        problems.push(problem(
            agent,
            agent
                .lines
                .field(field)
                .or(agent.lines.field("investigator")),
            format!("investigator `{name}` {message}"),
        ));
    };
    if !matches!(value.harness, Harness::ClaudeCode) {
        refuse(
            "harness",
            "needs harness = \"claude-code\": only Claude Code takes per-tool rules".into(),
        );
    }
    if !matches!(
        value.permissions.default_mode,
        Some(PermissionMode::DontAsk)
    ) {
        refuse(
            "permissions",
            "needs permissions.defaultMode = \"dontAsk\", so every tool it may call is named in `allow`".into(),
        );
    }
    for rule in &value.permissions.allow {
        let tool = rule.split('(').next().unwrap_or_default().trim();
        let why = if WRITING_TOOLS.contains(&tool) {
            "names a tool that writes"
        } else if SUBAGENT_TOOLS.contains(&tool) {
            "starts a subagent, which can carry its own permission mode"
        } else if rule.contains('*') {
            "holds a `*`: write out each tool by its exact name"
        } else if tool.starts_with("mcp__") && !tool["mcp__".len()..].contains("__") {
            "names a whole MCP server: write out each of its tools by its exact name"
        } else {
            continue;
        };
        refuse("permissions", format!("may not allow `{rule}`: it {why}"));
    }
    let stated = |server: &String| {
        factory
            .settings
            .as_ref()
            .and_then(|settings| settings.value.mcp.get(server))
            .and_then(|mcp| mcp.read_only.as_deref())
            .is_some_and(|sentence| !sentence.trim().is_empty())
    };
    for server in value.mcp_servers.iter().filter(|server| !stated(server)) {
        refuse(
            "mcpServers",
            format!(
                "names MCP server `{server}`, which needs a `read_only` sentence under [mcp.{server}] in factory.toml: where the service enforces that it only reads"
            ),
        );
    }
    // A connector loads with every other one of the account, so only its exact tools may be allowed.
    for connector in &value.connectors {
        let server = servers::connector_server(connector);
        let tools = format!("mcp__{}__", servers::tool_server(&server));
        if !stated(&server) {
            refuse(
                "connectors",
                format!(
                    "names connector `{connector}`, which needs a `read_only` sentence under [mcp.\"{server}\"] in factory.toml: where the service enforces that it only reads"
                ),
            );
        } else if !value
            .permissions
            .allow
            .iter()
            .any(|rule| rule.starts_with(&tools))
        {
            refuse(
                "connectors",
                format!(
                    "names connector `{connector}`, but its `allow` names none of the connector's tools: write each as {tools}<tool>"
                ),
            );
        }
    }
    if matches!(value.session, Session::Shared) {
        refuse(
            "session",
            "cannot take session = \"shared\": each consult starts a fresh session, so no task's data reaches another's report".into(),
        );
    }
    if value.connector_sign_in {
        refuse(
            "connectorSignIn",
            "cannot take `connectorSignIn`: an unattended investigator never signs in".into(),
        );
    }
    match &value.model {
        None => refuse(
            "model",
            "needs a `model` with a price in prices.toml, so its cap can be enforced".into(),
        ),
        Some(model) if !factory.prices.contains_key(model) => refuse(
            "model",
            format!(
                "runs model `{model}`, which prices.toml does not price, so its cap cannot be enforced"
            ),
        ),
        Some(_) => {}
    }
}

/// Each line of `[consult.allow]` names an agent that is no investigator, and investigators only.
pub(super) fn check_consult(factory: &Factory, problems: &mut Vec<Problem>) {
    let Some(settings) = &factory.settings else {
        return;
    };
    let Some(consult) = &settings.value.consult else {
        return;
    };
    let line = settings.lines.field("consult");
    let investigator = |name: &str| {
        factory
            .agents
            .get(name)
            .map(|agent| agent.value.investigator)
    };
    for (asker, targets) in &consult.allow {
        let refused = match investigator(asker) {
            None => Some(format!(
                "`[consult.allow]` names `{asker}`, which is no agent"
            )),
            Some(true) => Some(format!(
                "`[consult.allow]` names investigator `{asker}` as an asker: an investigator cannot consult, so a consult is one hop"
            )),
            Some(false) => None,
        };
        if let Some(message) = refused {
            problems.push(problem(settings, line, message));
        }
        for target in targets {
            let refused = match investigator(target) {
                None => format!(
                    "`[consult.allow]` lets `{asker}` consult `{target}`, which is no agent"
                ),
                Some(false) => format!(
                    "`[consult.allow]` lets `{asker}` consult `{target}`, which is no investigator: set `investigator = true` on it"
                ),
                Some(true) => continue,
            };
            problems.push(problem(settings, line, refused));
        }
    }
}

/// A `hands-off` trigger names a lead, and a lead is a Claude Code agent with a shared session.
pub(super) fn check_lead(
    factory: &Factory,
    trigger: &Loaded<Trigger>,
    problems: &mut Vec<Problem>,
) {
    let Some(lead) = &trigger.value.lead else {
        if trigger.value.intervention == Some(Intervention::HandsOff) {
            problems.push(problem(
                trigger,
                trigger.lines.field("intervention"),
                "`intervention = \"hands-off\"` needs a `lead`: the agent that answers asks in the person's place".into(),
            ));
        }
        return;
    };
    let at = trigger.lines.field("lead");
    let Some(agent) = factory.agents.get(lead) else {
        problems.push(problem(
            trigger,
            at,
            format!("lead `{lead}` does not exist"),
        ));
        return;
    };
    if agent.value.investigator {
        problems.push(problem(
            trigger,
            at,
            format!("lead `{lead}` is an investigator, which only answers consults"),
        ));
        return;
    }
    let shared = matches!(agent.value.session, Session::Shared);
    if !shared || !matches!(agent.value.harness, Harness::ClaudeCode) {
        problems.push(problem(
            trigger,
            at,
            format!("lead `{lead}` needs harness = \"claude-code\" and session = \"shared\""),
        ));
    }
}
