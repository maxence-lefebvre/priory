//! `agents/<name>.md`: an agent's harness, model, permissions and context gauge.

use super::{duration, size};
use schemars::JsonSchema;
use serde::de::{Deserializer, Error as _, IntoDeserializer};
use serde::{Deserialize, Serialize};
use std::time::Duration;

/// A resource the room check measures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Resource {
    Memory,
    Disk,
    Cpu,
}

impl Resource {
    pub fn name(self) -> &'static str {
        match self {
            Resource::Memory => "memory",
            Resource::Disk => "disk",
            Resource::Cpu => "CPU",
        }
    }
}

/// The bands a factory has when `factory.toml` names none, highest first.
pub const BANDS: [&str; 4] = ["blocker", "now", "today", "later"];

/// The frontmatter of `agents/<name>/agent.md`: who runs a model step. The Markdown after it is
/// the agent's instructions.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
#[schemars(title = "agent.md frontmatter")]
pub struct Agent {
    /// One line on what the agent does.
    pub description: String,
    /// The coding agent CLI that runs it. `claude-cloud` runs each step in a Claude cloud session.
    pub harness: Harness,
    /// The harness's model name, such as `sonnet`; the harness default when unset.
    pub model: Option<String>,
    /// The harness's reasoning effort, such as `high`; the harness default when unset.
    pub effort: Option<String>,
    /// Reserved for pinning the agent's runs to one runner, by Tailscale hostname, or `any`.
    /// `priory check` accepts it and nothing reads it yet: a run starts on the runner whose daemon
    /// owns its task.
    pub runner: Option<String>,
    /// `per-task`: one conversation per task, as when unset. `shared`: one conversation across
    /// tasks, such as a lead.
    #[serde(default)]
    pub session: Session,
    /// The context size, in tokens, past which the daemon compacts the conversation between turns.
    pub compact_at: Option<std::num::NonZeroU64>,
    /// The context size, in tokens, past which the daemon compacts a shared session left idle
    /// for 55 minutes, before its prompt cache expires. Unset, it never compacts an idle session.
    /// Claude Code and `session = "shared"` only.
    pub idle_compact_at: Option<std::num::NonZeroU64>,
    /// How long a shared session sits idle, from the end of its last run, before the next task
    /// starts a new session instead of resuming it. Unset, a shared session is always resumed.
    /// `session = "shared"` only. Set it once every runner has a release that knows it.
    #[serde(default, deserialize_with = "duration")]
    #[schemars(with = "String", regex(pattern = r"^0*[1-9][0-9]*[smhd]$"))]
    pub fresh_after_idle: Option<Duration>,
    /// The share of the model's context window, in percent, from which a Claude Code run hears its
    /// context usage and the daemon compacts its conversation at the next boundary. 85 when
    /// unset; 0 turns both off. Claude Code only.
    #[schemars(range(max = 100))]
    pub context_gauge: Option<u8>,
    /// The model's context window, in tokens, for `contextGauge`. Unset, a Claude model id of the
    /// opus, sonnet, haiku, fable or mythos family gets 1M from version 4.6 on and 200k before, and
    /// any other model no gauge. Claude Code only.
    pub context_window: Option<std::num::NonZeroU64>,
    /// What a resumed shared session gets when the agent changed since it started; `tell` when
    /// unset. `tell`: a line naming what changed. `fresh`: a new session. `session = "shared"`
    /// only.
    #[serde(default)]
    pub on_change: OnChange,
    /// What a runner must have free to admit a run of this agent, in bytes.
    #[serde(default, deserialize_with = "size")]
    #[schemars(
        with = "String",
        regex(pattern = r"^(?=[^KMGT]*[1-9])([0-9]+(\.[0-9]*)?|\.[0-9]+)(KB|MB|GB|TB)$")
    )]
    pub memory: Option<u64>,
    /// What a runner keeps free on disk for a run of this agent, past its floor, in bytes: the disk
    /// a run reserves above the runner's floor.
    #[serde(default, deserialize_with = "size")]
    #[schemars(
        with = "String",
        regex(pattern = r"^(?=[^KMGT]*[1-9])([0-9]+(\.[0-9]*)?|\.[0-9]+)(KB|MB|GB|TB)$")
    )]
    pub disk: Option<u64>,
    /// The MCP servers the run gets beside `priory`, and no others, by their names in the person's
    /// own harness config; none when unset.
    #[serde(default)]
    pub mcp_servers: Vec<String>,
    /// The claude.ai connectors the run gets, by the name claude.ai shows, such as `Linear`. A
    /// Claude Code run that names one loads no other connector's or server's tools. Claude Code
    /// only; none when unset.
    #[serde(default)]
    pub connectors: Vec<String>,
    /// The Claude accounts of its runner the run may use, when `[accounts] pick = "room"`: `"any"`,
    /// or a list of names such as `["main", "second"]`, tried in the runner file's order with
    /// `main` first. `"any"` when unset. Not on a Codex agent, whose runs stay on `main`. An agent
    /// with `connectors` takes only the accounts whose runner file entry lists each of them, and a
    /// `claude-cloud` agent only the accounts that name a `cloud_environment`.
    pub accounts: Option<super::Allowed>,
    /// The skills the run gets, by name, from the factory's `skills/` or the kit's. Unset, it gets
    /// every skill;
    /// empty, none.
    pub skills: Option<Vec<String>>,
    /// Lets the run call an MCP server's `authenticate` and `complete_authentication` tools. Off by
    /// default: an unattended run
    /// that signs in clears the stored token every later run needs.
    #[serde(default)]
    pub connector_sign_in: bool,
    /// The secrets of `factory.toml` the run gets, by name, each under its `as` variable. Set, even
    /// empty, the run also loses every other declared secret's `as` variable. Unset, it keeps the
    /// daemon's: the person's own credentials. Not on a cloud agent.
    pub secrets: Option<Vec<String>>,
    /// Makes the agent an investigator: a read-only agent that only answers other agents'
    /// consults, one question each, in a fresh run. False when unset.
    #[serde(default)]
    pub investigator: bool,
    /// Claude Code's own `permissions` settings, so rules copy across.
    #[serde(default)]
    pub permissions: Permissions,
    /// The Markdown after the frontmatter: the agent's instructions.
    #[serde(skip)]
    pub body: String,
}

/// `contextGauge` when an agent leaves it unset.
pub const CONTEXT_GAUGE: u8 = 85;

/// How long a shared session sits idle before `idleCompactAt` compacts it.
pub const IDLE_COMPACT_AFTER: Duration = Duration::from_secs(55 * 60);

/// The context window of a Claude model id, such as `claude-opus-5-5`, in tokens: 1M from the 4.6
/// models on, 200k before. `None` for any other name, such as an alias or another vendor's model.
pub fn context_window(model: &str) -> Option<u64> {
    let mut parts = model.strip_prefix("claude-")?.split('-');
    let family = parts.next()?;
    if !["opus", "sonnet", "haiku", "fable", "mythos"].contains(&family) {
        return None;
    }
    let major: u32 = parts.next()?.parse().ok()?;
    // A dated id, such as `claude-sonnet-4-20250514`, has no minor version.
    let minor: u32 = parts
        .next()
        .and_then(|minor| minor.parse().ok())
        .filter(|minor| *minor < 100)
        .unwrap_or(0);
    Some(if (major, minor) >= (4, 6) {
        1_000_000
    } else {
        200_000
    })
}

impl Agent {
    /// The agent's `contextGauge`, for a Claude Code agent that did not turn it off.
    pub fn gauge(&self) -> Option<u8> {
        matches!(self.harness, Harness::ClaudeCode)
            .then(|| self.context_gauge.unwrap_or(CONTEXT_GAUGE))
            .filter(|percent| *percent > 0)
    }

    /// The context window of a run of the agent whose transcript names `model`, in tokens.
    pub fn window(&self, model: Option<&str>) -> Option<u64> {
        self.context_window
            .map(|window| window.get())
            .or_else(|| context_window(model.or(self.model.as_deref())?))
    }

    /// Whether a run of the agent gets the skill `name`, if the factory or the kit holds it.
    pub fn gets_skill(&self, name: &str) -> bool {
        self.skills
            .as_ref()
            .is_none_or(|skills| skills.iter().any(|skill| skill == name))
    }
}

/// Claude Code's own `permissions` settings, so a person can copy rules across.
#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Permissions {
    /// The run's `--permission-mode`, not a setting: Claude's flag outranks every settings file.
    /// `manual` when unset. `default` reads as `manual`. `bypassPermissions` is refused.
    #[serde(default, deserialize_with = "refuse_bypass", skip_serializing)]
    pub default_mode: Option<PermissionMode>,
    /// Claude Code permission rules the run allows, such as `Bash(cargo test:*)`; none when unset.
    #[serde(default)]
    pub allow: Vec<String>,
    /// Claude Code permission rules the run denies, such as `Bash(git push:*)`; none when unset.
    #[serde(default)]
    pub deny: Vec<String>,
}

/// Claude Code's `--permission-mode`; `bypassPermissions` is refused.
#[derive(Debug, Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum PermissionMode {
    /// Claude Code's `--permission-mode` no longer takes `default`, its older name for `manual`.
    #[serde(alias = "default")]
    Manual,
    AcceptEdits,
    Plan,
    Auto,
    DontAsk,
}

impl PermissionMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Manual => "manual",
            Self::AcceptEdits => "acceptEdits",
            Self::Plan => "plan",
            Self::Auto => "auto",
            Self::DontAsk => "dontAsk",
        }
    }
}

fn refuse_bypass<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<PermissionMode>, D::Error> {
    let Some(mode) = Option::<String>::deserialize(deserializer)? else {
        return Ok(None);
    };
    if mode == "bypassPermissions" {
        return Err(D::Error::custom(
            "`bypassPermissions` is not allowed: Priory never skips permission checks",
        ));
    }
    PermissionMode::deserialize(mode.into_deserializer()).map(Some)
}

/// The coding agent CLI that runs an agent.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum Harness {
    ClaudeCode,
    Codex,
    /// A Claude cloud session on Anthropic's machines, which reports by pushing a branch.
    ClaudeCloud,
}

impl Harness {
    /// Its name in an agent's file: `claude-code`, `codex` or `claude-cloud`.
    pub fn name(&self) -> &'static str {
        match self {
            Harness::ClaudeCode => "claude-code",
            Harness::Codex => "codex",
            Harness::ClaudeCloud => "claude-cloud",
        }
    }
}

/// `per-task`: one conversation per task. `shared`: one conversation across tasks, such as a lead.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum Session {
    #[default]
    PerTask,
    Shared,
}

/// `tell`: a resumed shared session's first prompt names what changed in its agent. `fresh`: the
/// task starts a new session instead.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum OnChange {
    #[default]
    Tell,
    Fresh,
}

/// What a trigger's task does when its Linear issue is already closed before its first step.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum ClosedIssues {
    /// The task runs.
    Run,
}

/// Who answers a task's asks. Unset, every ask goes to a person.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum Intervention {
    /// A person approves the plan: a grading step's result waits for an answer before the task
    /// moves on, even for a green grade.
    Plan,
    /// The trigger's `lead` answers asks in the person's place, except an ask whose answer lets an
    /// irreversible step run and an ask whose answer runs a command.
    HandsOff,
}

impl Intervention {
    pub fn as_str(self) -> &'static str {
        match self {
            Intervention::Plan => "plan",
            Intervention::HandsOff => "hands-off",
        }
    }
}

/// How sure an agent is that its recommendation is what the person would pick, and the lowest
/// such confidence a task's `auto_answer` lets the daemon act on.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize, JsonSchema,
)]
#[serde(rename_all = "lowercase")]
pub enum Confidence {
    Low,
    Medium,
    High,
}

impl Confidence {
    pub fn as_str(self) -> &'static str {
        match self {
            Confidence::Low => "low",
            Confidence::Medium => "medium",
            Confidence::High => "high",
        }
    }

    /// The confidence a word names, or `None` for any other word.
    pub fn parse(word: &str) -> Option<Self> {
        match word {
            "low" => Some(Confidence::Low),
            "medium" => Some(Confidence::Medium),
            "high" => Some(Confidence::High),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_claude_model_id_has_a_1m_window_from_the_4_6_models_on() {
        for (model, window) in [
            ("claude-opus-5-5", Some(1_000_000)),
            ("claude-fable-5-2", Some(1_000_000)),
            ("claude-sonnet-4-6", Some(1_000_000)),
            ("claude-haiku-4-5", Some(200_000)),
            ("claude-sonnet-4-20250514", Some(200_000)),
            ("claude-opus-4-5-20251101", Some(200_000)),
            ("claude-fake-5", None),
            ("opus", None),
            ("gpt-6-astra", None),
        ] {
            assert_eq!(context_window(model), window, "{model}");
        }
    }

    #[test]
    fn a_codex_or_cloud_agent_has_no_gauge_and_an_agent_can_turn_it_off() {
        let agent = |extra: &str| -> Agent {
            toml::from_str(&format!("description = \"A.\"\n{extra}")).unwrap()
        };
        assert_eq!(agent("harness = \"codex\"\n").gauge(), None);
        assert_eq!(agent("harness = \"claude-cloud\"\n").gauge(), None);
        assert_eq!(
            agent("harness = \"claude-code\"\ncontextGauge = 0\n").gauge(),
            None
        );
        assert_eq!(agent("harness = \"claude-code\"\n").gauge(), Some(85));
        let sized = agent("harness = \"claude-code\"\ncontextWindow = 10000\n");
        assert_eq!(sized.window(Some("claude-opus-5-5")), Some(10_000));
        assert_eq!(
            agent("harness = \"claude-code\"\n").window(Some("claude-opus-5-5")),
            Some(1_000_000)
        );
    }
}
