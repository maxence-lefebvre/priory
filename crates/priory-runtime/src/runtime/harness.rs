use super::*;

pub(crate) fn tmux() -> Command {
    Command::new("tmux")
}

/// The pid of the daemon's tmux server, while one runs.
pub fn server_pid() -> Option<String> {
    let pid = soon(tmux().args(["display-message", "-p", "#{pid}"])).ok()?;
    let pid = pid.trim();
    (!pid.is_empty() && pid.bytes().all(|byte| byte.is_ascii_digit())).then(|| pid.to_owned())
}

static SERVER_SCOPE: OnceLock<Vec<String>> = OnceLock::new();

/// Starts each later tmux server through `scope`, a `systemd-run --scope` command. A server forked
/// from the daemon stays in the daemon's cgroup, so stopping the daemon's unit would end every run.
pub fn start_servers_in(scope: Vec<String>) {
    let _ = SERVER_SCOPE.set(scope);
}

/// `tmux new-session`, the one command that starts a server when none runs, in the server scope.
pub(crate) fn new_session() -> Command {
    let mut command = match SERVER_SCOPE.get().and_then(|scope| scope.split_first()) {
        Some((program, args)) => {
            let mut command = Command::new(program);
            command.args(args).arg("tmux");
            command
        }
        None => tmux(),
    };
    command.arg("new-session");
    command
}

/// What a Claude Code session sets for its children. User settings such as `CLAUDE_CODE_USE_BEDROCK` stay.
pub(crate) const NESTED: [&str; 12] = [
    "CLAUDECODE",
    "CLAUDE_CODE_ENTRYPOINT",
    "CLAUDE_CODE_EXECPATH",
    "CLAUDE_CODE_SESSION_ID",
    "CLAUDE_CODE_CHILD_SESSION",
    "CLAUDE_CODE_SESSION_ATTENDED",
    "CLAUDE_CODE_CHILD_NOTES_DIR",
    "CLAUDE_CODE_MESSAGING_SOCKET",
    "CLAUDE_CODE_MESSAGING_TOKEN",
    "CLAUDE_CODE_BRIDGE_SESSION_ID",
    "CLAUDE_PID",
    "CLAUDE_EFFORT",
];

/// What a harness needs to start a run.
pub struct Launch<'a> {
    pub tmux: &'a str,
    pub dir: &'a Path,
    pub home: &'a Path,
    /// Priory's id for the run's conversation, which its pane, hooks and tools carry.
    pub session: &'a str,
    /// The harness's own id of the conversation to continue, which an earlier run of the task started.
    pub resume: Option<&'a str>,
    pub model: Option<&'a str>,
    pub effort: Option<&'a str>,
    pub body: &'a str,
    /// The factory's instructions, which go before `body`.
    pub instructions: &'a str,
    /// The plugin folder that holds the factory's skills, for a harness that loads plugins.
    pub plugin: Option<&'a Path>,
    /// The folder that holds the factory's memories, which the run reads outside its worktree.
    pub memories: Option<&'a Path>,
    /// The run's first prompt, passed as the harness's last argument after `--` rather than pasted.
    pub prompt: Option<&'a str>,
    /// The agent's Claude Code `permissions` settings, merged into Priory's own.
    pub permissions: serde_json::Value,
    /// The agent's `defaultMode`, or `manual`.
    pub permission_mode: &'a str,
    /// The command that starts the run in its own systemd scope, or none on a host without systemd.
    pub scope: &'a [String],
    /// Variables the run gets on top of the daemon's own, each `NAME=value`.
    pub env: &'a [String],
    /// The daemon's variables the run starts without, by name.
    pub unset: &'a [String],
    /// The factory's secret variables, which tmux's global environment loses too, so no later
    /// session and no `tmux show-environment -g` reads them.
    pub hidden: &'a [String],
    /// The secrets the run gets, each a variable name and its value, through a file only its
    /// wrapper reads.
    pub secrets: &'a [(String, crate::secrets::Value)],
    /// The run takes a turn of a debate, so its MCP server serves `position`.
    pub debate: bool,
    /// A command that waits on the memory gate gives up at a limit, so the run's agent learns what
    /// to do then.
    pub gives_up: bool,
    /// The MCP servers of the person's config the run gets, or turns off, beside Priory's own.
    pub servers: &'a Servers,
    /// Which of Priory's own tools its MCP server serves the run.
    pub tools: crate::mcp::Tools,
    /// The sandbox the run's harness starts in, or none for the person's whole user.
    pub jail: Option<&'a crate::jail::Jail>,
    /// The factory turns on `trust_worktrees`, so the harness reads the trust Priory records.
    pub trust: bool,
    /// The direnv config folder that trusts the worktree, so the harness starts in its `.envrc`.
    pub direnv: Option<&'a Path>,
    /// The run starts from the short list rather than the daemon's environment, as a staged run
    /// does. Its `env` holds [`confined_env`].
    pub confined: bool,
    /// The config folder of the Claude account the run uses, set as its `CLAUDE_CONFIG_DIR`; none
    /// for the daemon's own.
    pub account: Option<&'a Path>,
}

/// The variables a run that starts from the short list keeps, beside the ones Priory gives it.
pub(crate) const KEPT: [&str; 7] = [
    "PATH",
    "LANG",
    "TERM",
    "HOME",
    "XDG_RUNTIME_DIR",
    "PRIORY_HOME",
    "PRIORY_SESSION",
];

/// What a confined run keeps beside [`KEPT`]: what its harness signs in with, and what its scope
/// and its shell read. None of them holds a GitHub credential.
const CONFINED: [&str; 8] = [
    "ANTHROPIC_API_KEY",
    "CLAUDE_CODE_OAUTH_TOKEN",
    "OPENAI_API_KEY",
    "CODEX_API_KEY",
    "DBUS_SESSION_BUS_ADDRESS",
    "USER",
    "LOGNAME",
    "SHELL",
];

/// The variables `gh` and git tools read a GitHub token from. A confined run drops them after its
/// `.envrc` and before its secrets.
pub(super) const GITHUB_TOKENS: [&str; 4] = [
    "GH_TOKEN",
    "GITHUB_TOKEN",
    "GH_ENTERPRISE_TOKEN",
    "GITHUB_ENTERPRISE_TOKEN",
];

/// The `sh -c` script that runs the rest with only the short list of `launch`'s variables: [`KEPT`],
/// the harness's home, the run's own, [`CONFINED`] for a confined run, and `extra`.
pub(crate) fn short_list(harness: &dyn Harness, launch: &Launch, extra: &[String]) -> String {
    let mut kept: Vec<&str> = KEPT.to_vec();
    kept.extend(harness.home_env());
    if launch.direnv.is_some() {
        kept.push("DIRENV_CONFIG");
    }
    if launch.confined {
        kept.extend(CONFINED);
    }
    kept.extend(
        launch
            .env
            .iter()
            .filter_map(|variable| variable.split_once('=').map(|(name, _)| name)),
    );
    kept.extend(extra.iter().map(String::as_str));
    let script: String = kept
        .iter()
        .map(|name| format!(" ${{{name}+\"{name}=${name}\"}}"))
        .collect();
    format!("exec env -i{script} \"$@\"")
}

/// The empty folder a confined run's `gh` reads its config from, so it finds no stored login. It
/// is in the run's spool, which a jail binds writable.
pub fn gh_config_dir(home: &Path, session: &str) -> PathBuf {
    let home = fs::canonicalize(home).unwrap_or_else(|_| home.to_path_buf());
    crate::jail::spool_dir(&home, session).join("gh")
}

/// The variables a confined run gets: no stored `gh` login, git that sends a GitHub remote over
/// HTTPS with `gh` and the run's `GH_TOKEN` as its only credential helper, and no prompt.
pub fn confined_env(home: &Path, session: &str) -> Vec<String> {
    let pairs = [
        ("url.https://github.com/.insteadOf", "git@github.com:"),
        ("url.https://github.com/.insteadOf", "ssh://git@github.com/"),
        // An empty helper drops the person's own helpers, which git read from their files first.
        ("credential.helper", ""),
        ("credential.helper", "!gh auth git-credential"),
    ];
    let mut env = vec![
        format!("GH_CONFIG_DIR={}", gh_config_dir(home, session).display()),
        "GIT_TERMINAL_PROMPT=0".to_owned(),
        format!("GIT_CONFIG_COUNT={}", pairs.len()),
    ];
    for (index, (key, value)) in pairs.iter().enumerate() {
        env.push(format!("GIT_CONFIG_KEY_{index}={key}"));
        env.push(format!("GIT_CONFIG_VALUE_{index}={value}"));
    }
    env
}

/// A coding agent CLI that Priory runs in tmux, with hooks and tools that report to the daemon.
pub trait Harness {
    /// The program's name, as a person types it.
    fn program(&self) -> &'static str;
    /// The program's arguments for `launch`, whose hooks and MCP server run `exe`.
    fn args(&self, exe: &Path, launch: &Launch) -> Result<Vec<String>, String>;
    /// What a person does once, in `clone` and the folder `worktrees` that holds Priory's
    /// worktrees, before the harness runs Priory's hooks there.
    fn trust(&self, exe: &Path, clone: &str, worktrees: &str) -> String;
    /// Whether `screen` shows the harness's dialog asking to trust its folder.
    fn asks_trust(&self, _screen: &str) -> bool {
        false
    }
    /// Whether a person must trust Priory's hooks too, which a folder grant does not cover.
    fn reviews_hooks(&self) -> bool {
        false
    }
    /// Whether `screen` shows the harness at its own prompt, which it reaches only past its dialogs.
    fn at_prompt(&self, _screen: &str) -> bool {
        false
    }
    /// Whether `screen` shows the harness refusing to resume `session` because it has no record
    /// of it.
    fn lost(&self, _screen: &str, _session: &str) -> bool {
        false
    }
    /// Records the harness's trust in `worktree` and its `clone`, each a real path Priory owns.
    /// `account` is the config folder of the run's Claude account, when it is not the daemon's.
    fn grant_trust(
        &self,
        worktree: &Path,
        clone: &Path,
        account: Option<&Path>,
    ) -> Vec<crate::trust::Grant>;
    /// Whether the harness's config still holds the trust `grant_trust` recorded.
    fn holds_trust(&self, worktree: &Path, clone: &Path) -> Result<bool, String>;
    /// A file the harness reads at start, and its text, which `launch` writes first.
    fn file(&self, _launch: &Launch) -> Option<(PathBuf, String)> {
        None
    }
    /// A file only the person may read, which `launch` writes first, since its text can hold tokens.
    fn private_file(&self, _exe: &Path, _launch: &Launch) -> Option<(PathBuf, String)> {
        None
    }
    /// The harness's own home under the person's `home`: its login, sessions, transcripts and
    /// trusted folders, which a jailed run keeps, each with how the jail binds it.
    /// `account` is the config folder of the run's Claude account, when it is not the daemon's.
    fn own_home(&self, home: Option<&Path>, account: Option<&Path>) -> Vec<(PathBuf, Own)>;
    /// The variables that move the harness's own home, which a jailed run keeps.
    fn home_env(&self) -> &'static [&'static str];
}

/// How a jailed run gets a path of its harness's own home. Each folder is made when missing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Own {
    /// A folder the run reads only.
    Read,
    /// A folder the run writes.
    Write,
    /// A folder the run writes in an empty copy of its own, gone when the run ends.
    Scratch,
    /// A file the run reads only, when it exists.
    File,
}

/// The folder a variable names, else `fallback` under `home`.
fn named_or(variable: &str, home: Option<&Path>, fallback: &str) -> Option<PathBuf> {
    std::env::var_os(variable)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| home.map(|home| home.join(fallback)))
}

/// Each link in the account folder `dir` other than `projects`, read-only, so the jail binds the
/// part of the main folder it leads to.
fn linked(dir: &Path) -> Vec<(PathBuf, Own)> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_symlink()))
        .filter(|entry| entry.file_name() != "projects")
        .map(|entry| {
            let own = match entry.path().is_dir() {
                true => Own::Read,
                false => Own::File,
            };
            (entry.path(), own)
        })
        .collect()
}

/// The factory's instructions, then the agent's own prompt.
fn system_prompt(launch: &Launch) -> String {
    [launch.instructions, launch.body]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// The Claude Code tools an investigator's run never gets: each writes, or starts a subagent,
/// which can carry its own permission mode.
pub const INVESTIGATOR_DENIED: [&str; 7] = [
    "Edit",
    "MultiEdit",
    "Write",
    "NotebookEdit",
    "Bash",
    "Agent",
    "Task",
];

pub struct ClaudeCode;

impl Harness for ClaudeCode {
    fn program(&self) -> &'static str {
        "claude"
    }

    /// Claude Code runs hooks, plugins, MCP servers and scripts that its settings, plugins and
    /// `.claude.json` name, so those stay read-only. It writes its transcripts in `projects`, and
    /// the scripts its shell sources in `session-env` and `shell-snapshots`, which stay in the jail.
    /// Another account's folder links parts of the main one, so each link's target is bound too.
    fn own_home(&self, home: Option<&Path>, account: Option<&Path>) -> Vec<(PathBuf, Own)> {
        let named = account.map(PathBuf::from).or_else(|| {
            std::env::var_os("CLAUDE_CONFIG_DIR")
                .filter(|dir| !dir.is_empty())
                .map(PathBuf::from)
        });
        let Some(dir) = named.clone().or_else(|| Some(home?.join(".claude"))) else {
            return Vec::new();
        };
        let mut own = vec![
            (dir.join("projects"), Own::Write),
            (dir.join("session-env"), Own::Scratch),
            (dir.join("shell-snapshots"), Own::Scratch),
            (dir.clone(), Own::Read),
        ];
        if account.is_some() {
            own.extend(linked(&dir));
        }
        if named.is_none() {
            own.extend(home.map(|home| (home.join(".claude.json"), Own::File)));
        }
        own
    }

    fn home_env(&self) -> &'static [&'static str] {
        &["CLAUDE_CONFIG_DIR"]
    }

    fn args(&self, exe: &Path, launch: &Launch) -> Result<Vec<String>, String> {
        let mut args = match launch.resume {
            Some(id) => vec!["--resume".to_owned(), id.to_owned()],
            None => vec!["--session-id".to_owned(), launch.session.to_owned()],
        };
        if let Some(model) = launch.model {
            args.extend(["--model".to_owned(), model.to_owned()]);
        }
        if let Some(effort) = launch.effort {
            args.extend(["--effort".to_owned(), effort.to_owned()]);
        }
        if let Some(plugin) = launch.plugin {
            args.extend(["--plugin-dir".to_owned(), plugin.display().to_string()]);
        }
        if let Some(memories) = launch.memories {
            args.extend(["--add-dir".to_owned(), memories.display().to_string()]);
        }
        if let Some((file, _)) = self.file(launch) {
            args.extend([
                "--append-system-prompt-file".to_owned(),
                file.display().to_string(),
            ]);
        } else if !launch.body.is_empty() {
            args.extend(["--append-system-prompt".to_owned(), launch.body.to_owned()]);
        }
        // Without the flag, the user's own mode, such as auto, would decide the run's prompts (R7.2).
        args.extend([
            "--permission-mode".to_owned(),
            launch.permission_mode.to_owned(),
        ]);
        if launch.tools == crate::mcp::Tools::Investigator {
            // Claude merges `allow` across the person's, the repository's and the flag's settings,
            // so a person's `Bash(git:*)` would reach an investigator. An empty list loads none
            // but `--settings`, and the denied tools beat any `allow` (docs/design/consult.md).
            args.extend(["--setting-sources".to_owned(), String::new()]);
            args.extend([
                "--disallowedTools".to_owned(),
                INVESTIGATOR_DENIED.join(","),
            ]);
        }
        let mut permissions = launch.permissions.clone();
        if !launch.servers.denied.is_empty() {
            let deny = permissions["deny"]
                .as_array_mut()
                .expect("deny is an array");
            deny.extend(
                launch
                    .servers
                    .denied
                    .iter()
                    .map(|rule| rule.as_str().into()),
            );
        }
        args.extend(["--settings".to_owned(), settings(exe, &permissions)]);
        // Without the flag, every server of the person's own Claude config would reach the run too.
        // Under it Claude Code loads no claude.ai connector and no server it provides itself, so a
        // run with one goes without it and denies the other servers by rule and in the tool guard.
        if !launch.servers.open() {
            args.push("--strict-mcp-config".to_owned());
        }
        let (file, _) = self
            .private_file(exe, launch)
            .expect("Claude Code reads its MCP servers from a file");
        args.extend(["--mcp-config".to_owned(), file.display().to_string()]);
        Ok(args)
    }

    /// Claude 2.1.42 trusts a worktree by a trusted folder above it, and 2.1.310 by its trusted
    /// clone, so only both folders cover every version.
    fn trust(&self, _exe: &Path, clone: &str, worktrees: &str) -> String {
        format!(
            "trust the worktrees folder and the clone once: cd {worktrees} && claude, accept, exit, then cd {clone} && claude, accept, exit"
        )
    }

    /// Claude 2.1.330 reads the trust of the exact folder before it walks up, and keys a
    /// worktree's project by its clone, so the two keys cover the versions in the table.
    fn grant_trust(
        &self,
        worktree: &Path,
        clone: &Path,
        account: Option<&Path>,
    ) -> Vec<crate::trust::Grant> {
        let config = account.map_or_else(crate::servers::claude_config, |dir| {
            dir.join(".claude.json")
        });
        crate::trust::claude(&config, &[worktree, clone])
    }

    fn holds_trust(&self, worktree: &Path, clone: &Path) -> Result<bool, String> {
        let config = crate::servers::claude_config();
        let config = fs::canonicalize(&config).unwrap_or(config);
        crate::trust::claude_holds(&config, &[worktree, clone])
    }

    /// 2.1.358 heads the dialog "Trust this folder?", or "Trust this repository?" for a worktree
    /// whose clone it asks about, where older versions wrote "Accessing workspace:".
    fn asks_trust(&self, screen: &str) -> bool {
        [
            "Accessing workspace:",
            "Trust this folder?",
            "Trust this repository?",
        ]
        .iter()
        .any(|title| screen.contains(title))
            && [
                "Yes, I trust this folder",
                "Yes, I trust this repository",
                "Quick safety check",
            ]
            .iter()
            .any(|option| screen.contains(option))
    }

    /// Claude draws its input box between two rules; a dialog's `❯` has no rule right above it.
    fn at_prompt(&self, screen: &str) -> bool {
        let lines: Vec<_> = screen.lines().collect();
        lines.windows(2).enumerate().any(|(at, pair)| {
            pair[0].starts_with("───")
                && pair[1].starts_with('❯')
                && lines[at + 2..].iter().any(|line| line.starts_with("───"))
        })
    }

    /// `claude --resume` prints this and exits when it has no transcript of the session.
    fn lost(&self, screen: &str, session: &str) -> bool {
        screen.contains(&format!("No conversation found with session ID: {session}"))
    }

    /// The servers' definitions can hold tokens, which a command line would show to every process.
    fn private_file(&self, exe: &Path, launch: &Launch) -> Option<(PathBuf, String)> {
        let name = format!("{}.mcp.json", launch.session);
        Some((
            launch.home.join("prompts").join(name),
            mcp_config(exe, launch),
        ))
    }

    /// tmux refuses a command over about 16 KiB, so instructions reach Claude through a file.
    fn file(&self, launch: &Launch) -> Option<(PathBuf, String)> {
        (!launch.instructions.is_empty()).then(|| {
            let name = format!("{}.system.md", launch.session);
            (
                launch.home.join("prompts").join(name),
                system_prompt(launch),
            )
        })
    }
}

pub struct Codex;

impl Harness for Codex {
    fn own_home(&self, home: Option<&Path>, _account: Option<&Path>) -> Vec<(PathBuf, Own)> {
        // Priory's trust profile stays read-only, so a run cannot turn it into a link the daemon
        // would write through.
        named_or("CODEX_HOME", home, ".codex")
            .map(|dir| {
                let profile = dir.join(format!("{}.config.toml", crate::trust::CODEX_PROFILE));
                vec![(dir, Own::Write), (profile, Own::File)]
            })
            .unwrap_or_default()
    }

    fn home_env(&self) -> &'static [&'static str] {
        &["CODEX_HOME"]
    }

    fn program(&self) -> &'static str {
        "codex"
    }

    fn args(&self, exe: &Path, launch: &Launch) -> Result<Vec<String>, String> {
        // Without these, the user's own config, such as an auto reviewer, would decide the prompts (R7.2).
        let (sandbox, approval, reviewer) = match launch.permission_mode {
            "acceptEdits" => ("workspace-write", "on-request", "user"),
            "auto" => ("workspace-write", "on-request", "auto_review"),
            "dontAsk" => ("read-only", "never", "user"),
            _ => ("read-only", "on-request", "user"),
        };
        let mut config = vec![
            ("sandbox_mode", json!(sandbox)),
            ("approval_policy", json!(approval)),
            ("approvals_reviewer", json!(reviewer)),
            (
                "mcp_servers.priory",
                json!({
                    "command": exe,
                    "args": mcp_args(launch),
                    "env": mcp_env(launch.home),
                    "default_tools_approval_mode": "approve",
                }),
            ),
        ];
        config.extend(codex_hooks(exe));
        if let Some(model) = launch.model {
            config.push(("model", json!(model)));
        }
        if let Some(effort) = launch.effort {
            config.push(("model_reasoning_effort", json!(effort)));
        }
        let instructions = system_prompt(launch);
        if !instructions.is_empty() {
            config.push(("developer_instructions", json!(instructions)));
        }
        let mut args = match launch.resume {
            Some(thread) => vec!["resume".to_owned(), thread.to_owned()],
            None => Vec::new(),
        };
        for (key, value) in config {
            args.extend(["-c".to_owned(), override_of(key, value)?]);
        }
        // Codex has no strict flag, so each server of the person's config the agent leaves out is turned off.
        for name in &launch.servers.off {
            args.extend(["-c".to_owned(), format!("mcp_servers.{name}.enabled=false")]);
        }
        // A shared server would lend the run another session's environment and hook trust.
        args.push("--no-daemon".to_owned());
        if launch.trust {
            // Codex 0.170 ignores a `-c projects.<path>.trust_level` override, but reads a profile.
            args.splice(
                0..0,
                ["-p".to_owned(), crate::trust::CODEX_PROFILE.to_owned()],
            );
        }
        Ok(args)
    }

    /// Codex keys trust on the repository root, which is the clone for every worktree.
    fn grant_trust(
        &self,
        _worktree: &Path,
        clone: &Path,
        _account: Option<&Path>,
    ) -> Vec<crate::trust::Grant> {
        match named_or("CODEX_HOME", Some(&crate::servers::home()), ".codex") {
            Some(codex_home) => crate::trust::codex(&codex_home, clone),
            None => Vec::new(),
        }
    }

    fn holds_trust(&self, _worktree: &Path, clone: &Path) -> Result<bool, String> {
        let codex_home = named_or("CODEX_HOME", Some(&crate::servers::home()), ".codex")
            .ok_or("no CODEX_HOME and no HOME")?;
        crate::trust::codex_holds(&codex_home, clone)
    }

    fn asks_trust(&self, screen: &str) -> bool {
        screen.contains("Trust this folder?") && screen.contains("Trust and continue")
    }

    fn reviews_hooks(&self) -> bool {
        true
    }

    /// Codex runs only hooks a person trusted in its `/hooks` review, by their hash, so Priory's
    /// hooks never change between runs and this command shows the same ones.
    fn trust(&self, exe: &Path, clone: &str, _worktrees: &str) -> String {
        let overrides: String = codex_hooks(exe)
            .into_iter()
            .filter_map(|(key, value)| override_of(key, value).ok())
            .map(|over| format!(" -c '{}'", over.replace('\'', r"'\''")))
            .collect();
        format!(
            "trust the clone and Priory's hooks once: cd {clone} && codex{overrides}, accept the folder, type /hooks and trust Priory's hooks, then exit"
        )
    }
}

/// Codex's `-c key=value`, with the value as TOML.
fn override_of(key: &str, value: serde_json::Value) -> Result<String, String> {
    let value = toml::Value::try_from(value).map_err(|error| error.to_string())?;
    Ok(format!("{key}={value}"))
}

/// The same hooks for every run: the run's session reaches them as `PRIORY_SESSION`.
fn codex_hooks(exe: &Path) -> Vec<(&'static str, serde_json::Value)> {
    let quoted = quote(exe);
    let hook = |command: String, matcher: Option<&str>| {
        let mut group = json!({ "hooks": [{ "type": "command", "command": command }] });
        if let Some(matcher) = matcher {
            group["matcher"] = matcher.into();
        }
        json!([group])
    };
    let signal = |event: &str| hook(format!("{quoted} hook {event}"), None);
    let respond = |output: &str| format!("printf '%s' '{output}'");
    vec![
        ("hooks.SessionStart", signal("SessionStart")),
        ("hooks.UserPromptSubmit", signal("UserPromptSubmit")),
        ("hooks.Stop", signal("Stop")),
        // Codex 0.170 fires SessionStart with source compact only with the next turn.
        ("hooks.PostCompact", signal("PostCompact")),
        (
            "hooks.PreToolUse",
            json!([
                hook(respond(ASK_INSTEAD), Some("^request_user_input$"))[0],
                guard(&quoted, None),
            ]),
        ),
        ("hooks.PermissionRequest", hook(respond(DENY), None)),
    ]
}

/// The first line `program --version` prints, when it runs within the command timeout.
pub fn version(program: &str) -> Option<String> {
    let output = fed_within(
        Command::new(program).arg("--version"),
        None,
        command_timeout(),
    )
    .ok()??;
    let text = String::from_utf8_lossy(&output.stdout);
    let line = text.lines().next()?.trim();
    (!line.is_empty()).then(|| line.to_owned())
}

/// Why a run did not start: one line, the cause first, and the tmux command when it ran one.
#[derive(Debug)]
pub struct NotStarted {
    pub reason: String,
    pub command: Option<String>,
}

impl From<String> for NotStarted {
    fn from(reason: String) -> Self {
        Self {
            reason,
            command: None,
        }
    }
}
