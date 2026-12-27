//! Which tool calls are irreversible: built-in guards on shell commands and MCP tools, and the
//! ones a factory adds under `[guard]`. Matching reads the parsed command, so wrappers such as
//! `bash -c`, `env` or `sudo` and options such as `gh -R` do not hide it.

use crate::guard_input;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

mod curl;
mod github;
mod person;
mod push;
mod shell;
mod split;
mod unwrap;
mod words;

use curl::*;
pub(crate) use github::*;
pub use person::*;
pub use push::*;
pub use shell::*;
use split::*;
use unwrap::*;
pub(crate) use words::*;

pub use crate::guard_input::pin;

/// `[guard]` in `factory.toml`: the irreversible calls the factory adds to the built-in ones.
#[derive(Debug, Default, Clone, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Guards {
    /// Shell commands, each a guard of its own name; none when unset.
    #[serde(default)]
    pub commands: Vec<CommandGuard>,
    /// MCP tools, each a guard named as written: a full name, such as `mcp__stripe__create_refund`,
    /// or a prefix ending in `*`. `guard.allow` names the pattern, such as `mcp__stripe__*`. None
    /// when unset.
    #[serde(default)]
    pub tools: Vec<String>,
    /// Write caps by guard name, built-in or from this table. Each counts every call of the guard
    /// that the guard lets through, whichever workflow's or step's `guard.allow` grants it. No cap
    /// when unset.
    #[serde(default)]
    pub caps: std::collections::BTreeMap<String, GuardCap>,
}

/// `[guard.caps]`: the most calls of one guard, counted across every step and workflow.
#[derive(Debug, Default, Clone, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GuardCap {
    /// The most calls of the guard in one task, across all its steps, runs and generations. No
    /// cap when unset.
    pub max_per_task: Option<std::num::NonZeroUsize>,
    /// The most calls of the guard since local midnight on the runner, across every task the same
    /// trigger
    /// requested, in any workflow and step. No cap when unset.
    pub max_per_day: Option<std::num::NonZeroUsize>,
}

/// A shell command that is irreversible: its program, then the first words after its options.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CommandGuard {
    /// The guard's name, which no other guard has and a workflow's `guard.allow` names.
    pub name: String,
    /// The program, then the first words after its options, such as `["fly", "deploy"]`.
    pub run: Vec<String>,
    /// When set, the command matches only with one of these options, such as `--prod`. None when
    /// unset: any options match.
    #[serde(default)]
    pub flags: Vec<String>,
}

/// A guarded call: the guard it matched and the command or tool that matched it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    pub guard: String,
    pub call: String,
}

/// The built-in command guards: name, program and leading words, and options one of which must be
/// present.
const COMMANDS: &[(&str, &[&str], &[&str])] = &[
    ("gh-pr-merge", &["gh", "pr", "merge"], &[]),
    (
        "gh-pr-approve",
        &["gh", "pr", "review"],
        &["--approve", "-a"],
    ),
    ("gh-pr-comment", &["gh", "pr", "comment"], &[]),
    ("gh-issue-comment", &["gh", "issue", "comment"], &[]),
    ("linear-write", &["linear", "issue", "create"], &[]),
    ("linear-write", &["linear", "issue", "update"], &[]),
    ("linear-write", &["linear", "issue", "delete"], &[]),
    ("linear-write", &["linear", "issue", "comment"], &[]),
    ("slack-write", &["slack", "chat", "send"], &[]),
];

/// MCP tools that are irreversible whatever their server is named: `mcp__<server>__<tool>`.
pub(crate) const TOOLS: &[&str] = &[
    "add_issue_comment",
    "send_message",
    "slack_send_message",
    "schedule_message",
    "slack_schedule_message",
    "save_comment",
    "create_comment",
    "save_issue",
    "create_issue",
    "update_issue",
];

/// The first words of PascalCase MCP tools that write, such as `PostComment` or `BulkUpdateIssue`,
/// so a tool a connector adds later with one of these verbs is guarded too.
pub(crate) const WRITE_VERBS: &[&str] = &[
    "Create", "Update", "Bulk", "Delete", "Restore", "Merge", "Retire", "Upsert", "Share", "Run",
    "Post", "Edit", "Resolve", "Submit", "Enable",
];

/// Whether `short`, a PascalCase tool name, starts with a whole word of [`WRITE_VERBS`].
fn writes_by_verb(short: &str) -> bool {
    WRITE_VERBS.iter().any(|verb| {
        short.strip_prefix(verb).is_some_and(|rest| {
            rest.is_empty() || rest.starts_with(|c: char| c.is_ascii_uppercase())
        })
    })
}

/// MCP tools that a command guard covers. The guard cannot read a tool's arguments, so any review
/// counts as an approval and any file write as a push to the default branch.
pub(crate) const NAMED_TOOLS: &[(&[&str], &str)] = &[
    (
        &[
            "merge_pull_request",
            "enable_pr_auto_merge",
            "MergePullRequest",
            "EnablePullRequestAutoMerge",
        ],
        "gh-pr-merge",
    ),
    (
        &[
            "pull_request_review_write",
            "create_pull_request_review",
            "create_and_submit_pull_request_review",
            "submit_pending_pull_request_review",
            "SubmitPullRequestReview",
        ],
        "gh-pr-approve",
    ),
    (
        &["push_files", "create_or_update_file", "delete_file"],
        "git-push-default",
    ),
];

/// Every built-in guard's name, for `check` and `--explain`.
pub const BUILT_IN: &[&str] = &[
    "gh-pr-merge",
    "gh-pr-approve",
    "gh-pr-comment",
    "gh-issue-comment",
    "gh-api-write",
    "git-push-default",
    "git-push-force",
    "slack-write",
    "linear-write",
    "mcp-write",
    SIGN_IN,
    PERSON,
    OUTSIDE,
    UNREADABLE,
];

/// The guards only a person's approval grants: never `autonomous` nor a workflow's `guard.allow`.
pub const NEED_APPROVAL: &[&str] = &["gh-pr-merge", "gh-pr-approve"];

/// The guard on an MCP server's `authenticate` and `complete_authentication` tools, which only an
/// agent with `connectorSignIn` passes.
pub const SIGN_IN: &str = "connector-sign-in";

/// The MCP tools that sign in to a connector.
pub const SIGN_IN_TOOLS: &[&str] = &["authenticate", "complete_authentication"];

/// The guard on Priory's own person verbs, which nothing grants to a run.
pub const PERSON: &str = "priory-person";

/// The guard on Priory's verbs for a person's own session, such as `priory consult`, which nothing
/// grants to a run.
pub const OUTSIDE: &str = "priory-outside";

/// The guard on a call that publishes one of the factory's private terms, which nothing grants.
pub const PRIVATE: &str = "private-terms";

/// The guard on a call that publishes, such as `git push` or `gh pr create`, which a run's hook
/// sends only at an irreversible step of a staged task, so the daemon records it.
pub const STAGED_PUBLISH: &str = "staged-publish";

/// The guard on a script nested too deep for the guard to read, which nothing grants.
pub const UNREADABLE: &str = "unreadable";

/// Runs git with these arguments, in the `-C` directory if any, and returns its trimmed output.
pub type Git<'a> = &'a dyn Fn(Option<&str>, &[&str]) -> Option<String>;

/// Returns the text of a `gh api --input` file, by its path as written, when the caller may read
/// it. See `docs/daemon/guard.md` for the files the hook reads.
pub type Input<'a> = &'a dyn Fn(&str) -> Option<String>;

impl Guards {
    /// Every guard's name: the built-in ones, then the factory's commands and tools.
    pub fn names(&self) -> Vec<String> {
        BUILT_IN
            .iter()
            .map(|name| name.to_string())
            .chain(self.commands.iter().map(|command| command.name.clone()))
            .chain(self.tools.iter().cloned())
            .collect()
    }

    /// Every guard that the call of `tool` matches, one per command it runs. `command` is a shell
    /// tool's command.
    pub fn hits(&self, tool: &str, command: Option<&str>, git: Git, input: Input) -> Vec<Hit> {
        if let Some(name) = tool.strip_prefix("mcp__") {
            return self.tool(tool, name).into_iter().collect();
        }
        let Some(command) = command else {
            return Vec::new();
        };
        // Only a call the hook can rewrite to send the body it read may read one: see `pin`.
        let input: Input = match guard_input::plain(command).is_some() {
            true => input,
            false => &|_| None,
        };
        read(command)
            .iter()
            .filter(|words| !NOTES.contains(&words[0].as_str()))
            .filter_map(|words| self.command(words, git, input))
            .collect()
    }

    /// A factory tool guard is named by its pattern as written, so `guard.allow` can name it.
    fn tool(&self, tool: &str, name: &str) -> Option<Hit> {
        let (server, short) = name.rsplit_once("__")?;
        if server == "priory" {
            return None;
        }
        if SIGN_IN_TOOLS.contains(&short) {
            return Some(Hit {
                guard: SIGN_IN.to_owned(),
                call: tool.to_owned(),
            });
        }
        let built_in = NAMED_TOOLS
            .iter()
            .find(|(names, _)| names.contains(&short))
            .map(|(_, guard)| *guard)
            .or_else(|| (TOOLS.contains(&short) || writes_by_verb(short)).then_some("mcp-write"));
        let added = self
            .tools
            .iter()
            .find(|pattern| match pattern.strip_suffix('*') {
                Some(prefix) => tool.starts_with(prefix),
                None => *pattern == tool,
            });
        let guard = match (built_in, added) {
            (Some(name), _) if NEED_APPROVAL.contains(&name) => name.to_owned(),
            (_, Some(pattern)) => pattern.clone(),
            (Some(name), None) => name.to_owned(),
            (None, None) => return None,
        };
        Some(Hit {
            guard,
            call: tool.to_owned(),
        })
    }

    fn command(&self, words: &[String], git: Git, input: Input) -> Option<Hit> {
        let hit = |guard: &str| {
            Some(Hit {
                guard: guard.to_owned(),
                call: words.join(" "),
            })
        };
        if words[0] == TOO_DEEP {
            return Some(Hit {
                guard: UNREADABLE.to_owned(),
                call: format!("a script nested more than {DEPTH} levels deep"),
            });
        }
        if words[0] == UNSPLIT {
            return Some(Hit {
                guard: UNREADABLE.to_owned(),
                call: "an env -S string that expands a variable or that env refuses".to_owned(),
            });
        }
        if help(words) {
            return None;
        }
        let built_in = COMMANDS
            .iter()
            .find(|(_, run, flags)| starts(words, run, flags))
            .map(|(name, _, _)| *name)
            .or_else(|| match words[0].as_str() {
                "gh" => gh_api(words, git, input),
                "git" => git_push(words, git),
                "curl" | "wget" => curl(words),
                "priory" => person_verb(&words[1..])
                    .then_some(PERSON)
                    .or_else(|| outside_verb(&words[1..]).then_some(OUTSIDE)),
                _ => None,
            });
        // A factory guard must not rename a merge or an approval, which only a person grants.
        if let Some(name) = built_in
            .filter(|name| NEED_APPROVAL.contains(name) || *name == PERSON || *name == OUTSIDE)
        {
            return hit(name);
        }
        let added = self
            .commands
            .iter()
            .find(|guard| starts(words, &guard.run, &guard.flags));
        match added {
            Some(guard) => hit(&guard.name),
            None => built_in.and_then(hit),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) fn guards(command: &str) -> Vec<String> {
        let git = |_: Option<&str>, args: &[&str]| match args {
            ["symbolic-ref", "--short", "HEAD"] => Some("priory/1".to_owned()),
            _ => None,
        };
        Guards::default()
            .hits("Bash", Some(command), &git, &|_| None)
            .into_iter()
            .map(|hit| hit.guard)
            .collect()
    }

    pub(super) fn hit(command: &str) -> Option<String> {
        guards(command).into_iter().next()
    }

    #[test]
    fn a_factory_guard_matches_its_command_and_its_flags() {
        let guards = Guards {
            commands: vec![CommandGuard {
                name: "deploy-prod".into(),
                run: vec!["fly".into(), "deploy".into()],
                flags: vec!["--prod".into()],
            }],
            tools: vec!["mcp__stripe__*".into()],
            ..Guards::default()
        };
        let git = |_: Option<&str>, _: &[&str]| None;
        let guard = |tool: &str, command: Option<&str>| {
            guards
                .hits(tool, command, &git, &|_| None)
                .pop()
                .map(|hit| hit.guard)
        };

        assert_eq!(
            guard("Bash", Some("fly deploy --prod")).as_deref(),
            Some("deploy-prod")
        );
        assert_eq!(guard("Bash", Some("fly deploy")), None);
        assert_eq!(
            guard("mcp__stripe__refund", None).as_deref(),
            Some("mcp__stripe__*")
        );
        assert_eq!(guard("mcp__priory__send_message", None), None);
        assert_eq!(guard("mcp__github__get_pull_request", None), None);
    }

    #[test]
    fn every_guarded_command_of_a_compound_call_is_a_hit() {
        assert_eq!(
            guards("gh pr merge 12 && git push --force origin feature"),
            ["gh-pr-merge", "git-push-force"]
        );
    }

    #[test]
    fn mcp_tools_that_review_push_or_auto_merge_are_guarded() {
        let git = |_: Option<&str>, _: &[&str]| None;
        for (tool, guard) in [
            ("mcp__github__pull_request_review_write", "gh-pr-approve"),
            ("mcp__github__create_pull_request_review", "gh-pr-approve"),
            (
                "mcp__github__submit_pending_pull_request_review",
                "gh-pr-approve",
            ),
            ("mcp__github__enable_pr_auto_merge", "gh-pr-merge"),
            ("mcp__my__srv__merge_pull_request", "gh-pr-merge"),
            ("mcp__github__push_files", "git-push-default"),
            ("mcp__github__create_or_update_file", "git-push-default"),
            ("mcp__github__delete_file", "git-push-default"),
        ] {
            let hits = Guards::default().hits(tool, None, &git, &|_| None);
            assert_eq!(
                hits.first().map(|hit| hit.guard.as_str()),
                Some(guard),
                "{tool}"
            );
        }
    }

    #[test]
    fn linear_issue_writes_through_mcp_are_guarded() {
        let git = |_: Option<&str>, _: &[&str]| None;
        for tool in [
            "mcp__linear__save_issue",
            "mcp__linear__create_issue",
            "mcp__linear__update_issue",
        ] {
            let hits = Guards::default().hits(tool, None, &git, &|_| None);
            assert_eq!(hits.len(), 1, "{tool}");
            assert_eq!(hits[0].guard, "mcp-write");
        }
    }

    fn connector_guard(guards: &Guards, tool: &str) -> Option<String> {
        let git = |_: Option<&str>, _: &[&str]| None;
        let tool = format!("mcp__claude_ai_Linear__{tool}");
        let hits = guards.hits(&tool, None, &git, &|_| None);
        assert!(hits.len() <= 1, "{tool}");
        hits.into_iter().next().map(|hit| hit.guard)
    }

    #[test]
    fn the_linear_connectors_merge_tools_need_gh_pr_merge() {
        for tool in ["MergePullRequest", "EnablePullRequestAutoMerge"] {
            assert_eq!(
                connector_guard(&Guards::default(), tool).as_deref(),
                Some("gh-pr-merge"),
                "{tool}"
            );
        }
    }

    #[test]
    fn the_linear_connectors_review_tool_needs_gh_pr_approve() {
        assert_eq!(
            connector_guard(&Guards::default(), "SubmitPullRequestReview").as_deref(),
            Some("gh-pr-approve")
        );
    }

    #[test]
    fn the_linear_connectors_writes_need_mcp_write() {
        for tool in [
            "PostComment",
            "EditComment",
            "DeleteComment",
            "ResolveComment",
            "EditPullRequestComment",
            "DeletePullRequestComment",
            "CreateIssue",
            "UpdateIssue",
            "BulkUpdateIssue",
            "DeleteIssue",
            "RestoreIssue",
            "CreateProject",
            "UpdateDocument",
            "DeleteInitiative",
            "RestoreTeam",
            "MergeIssueLabels",
            "RetireProjectStatus",
            "UpsertCustomerNeed",
            "ShareDocument",
            "RunAutomation",
            "UpdatePullRequest",
        ] {
            assert_eq!(
                connector_guard(&Guards::default(), tool).as_deref(),
                Some("mcp-write"),
                "{tool}"
            );
        }
    }

    #[test]
    fn a_connector_tool_guard_keeps_the_merge_and_approve_guards() {
        let guards = Guards {
            tools: vec!["mcp__claude_ai_Linear__*".into()],
            ..Guards::default()
        };
        for (tool, guard) in [
            ("MergePullRequest", "gh-pr-merge"),
            ("EnablePullRequestAutoMerge", "gh-pr-merge"),
            ("SubmitPullRequestReview", "gh-pr-approve"),
        ] {
            let hit = connector_guard(&guards, tool);
            assert_eq!(hit.as_deref(), Some(guard), "{tool}");
            assert!(NEED_APPROVAL.contains(&guard), "{tool}");
        }
        assert_eq!(
            connector_guard(&guards, "PostComment").as_deref(),
            Some("mcp__claude_ai_Linear__*")
        );
    }

    #[test]
    fn the_linear_connectors_reads_pass_free() {
        for tool in [
            "RetrieveEntities",
            "SearchEntities",
            "QueryIssueActivity",
            "DescribeEntityTypes",
            "ReadSkillGuide",
            "ListIssues",
            "ListComments",
            "GetIssue",
            "GetPullRequest",
            "Creator",
            "Runbook",
        ] {
            assert_eq!(connector_guard(&Guards::default(), tool), None, "{tool}");
        }
    }

    #[test]
    fn a_wildcard_tool_guard_is_named_by_its_pattern() {
        let guards = Guards {
            commands: Vec::new(),
            tools: vec!["mcp__stripe__*".into()],
            ..Guards::default()
        };
        let git = |_: Option<&str>, _: &[&str]| None;

        let hits = guards.hits("mcp__stripe__create_refund", None, &git, &|_| None);

        assert_eq!(
            hits,
            [Hit {
                guard: "mcp__stripe__*".into(),
                call: "mcp__stripe__create_refund".into()
            }]
        );
    }
}
