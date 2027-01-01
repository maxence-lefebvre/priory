use super::*;

/// The MCP server that serves Priory's tools to the run, `priory mcp --session <id>`, and the
/// servers its agent names.
pub(super) fn mcp_config(exe: &Path, launch: &Launch) -> String {
    let mut servers = launch.servers.defined.clone();
    servers.insert(
        "priory".to_owned(),
        json!({
            "command": exe,
            "args": mcp_args(launch),
            "env": mcp_env(launch.home),
        }),
    );
    json!({ "mcpServers": servers }).to_string()
}

/// Writes `text` to `file`, readable by its owner alone, even when an older file was not.
pub(crate) fn write_private(file: &Path, text: &[u8]) -> std::io::Result<()> {
    fs::create_dir_all(file.parent().expect("the file has a parent"))?;
    let mut written = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(file)?;
    written.set_permissions(fs::Permissions::from_mode(0o600))?;
    written.write_all(text)
}

/// `priory mcp --session <id>`, with `--debate` for a debate turn, `--gives-up` when the memory gate has
/// a limit and the flag of its tool set, if any.
pub(super) fn mcp_args<'a>(launch: &Launch<'a>) -> Vec<&'a str> {
    let mut args = vec!["mcp", "--session", launch.session];
    if launch.debate {
        args.push("--debate");
    }
    if launch.gives_up {
        args.push("--gives-up");
    }
    args.extend(launch.tools.flag());
    args
}

/// What `priory mcp` needs from the daemon: its home, and its state file as an absolute path, since
/// the bridge reads that file itself from the agent's worktree.
pub(super) fn mcp_env(home: &Path) -> serde_json::Value {
    let mut env = json!({ "PRIORY_HOME": home });
    if let Some(run) = std::env::var_os("XDG_RUNTIME_DIR").filter(|run| !run.is_empty()) {
        env["XDG_RUNTIME_DIR"] = json!(run.to_string_lossy());
    }
    if let Some(db) = std::env::var_os("PRIORY_DB").and_then(|db| std::path::absolute(db).ok()) {
        env["PRIORY_DB"] = json!(db);
    }
    env
}

pub(super) fn quote(exe: &Path) -> String {
    format!("'{}'", exe.display().to_string().replace('\'', r"'\''"))
}

/// The hook group that asks Priory's tool guard about each call `matcher` matches. Its timeout
/// stays well above the hook's own deadline, since a hook Claude kills lets the call through.
pub(super) fn guard(quoted: &str, matcher: Option<&str>) -> serde_json::Value {
    let mut group = json!({ "hooks": [{
        "type": "command",
        "command": format!("{quoted} hook PreToolUse"),
        "timeout": 30,
    }] });
    if let Some(matcher) = matcher {
        group["matcher"] = matcher.into();
    }
    group
}

/// The Claude tools whose calls reach `priory hook PreToolUse`: the guard reads the commands and
/// MCP calls, and the file tools bring in the skills and memories whose `paths` match their file.
const CLAUDE_HOOKED: &str = "Bash|mcp__.*|Read|Edit|Write|MultiEdit|NotebookEdit";

pub(super) const ASK_INSTEAD: &str = r#"{"hookSpecificOutput":{"hookEventName":"PreToolUse","permissionDecision":"deny","permissionDecisionReason":"Priory runs this session unattended. Call the ask tool of the priory MCP server instead."}}"#;

pub(super) const DENY: &str = r#"{"hookSpecificOutput":{"hookEventName":"PermissionRequest","decision":{"behavior":"deny","message":"Priory runs this session unattended and never approves a permission prompt, so it denied this one. Go on without it. If the task cannot go on without it, call the ask or result tool of the priory MCP server."}}}"#;

/// Claude Code settings whose hooks call `priory hook <event>`, `StopFailure` for a turn an API
/// error ended among them, that allow Priory's tools, deny the
/// built-in question tool in favour of `ask` (R6.4), deny every permission request (R7.2), report
/// a permission prompt that shows anyway, turn off the auto mode setup offer, and turn off `@path`
/// mentions, which read a file past the tool guard.
pub(super) fn settings(exe: &Path, permissions: &serde_json::Value) -> String {
    let quoted = quote(exe);
    let hooks: serde_json::Map<_, _> = ["SessionStart", "UserPromptSubmit", "Stop", "StopFailure"]
        .into_iter()
        .map(|event| {
            let command = format!("{quoted} hook {event}");
            (
                event.to_owned(),
                json!([{ "hooks": [{ "type": "command", "command": command }] }]),
            )
        })
        .collect();
    let mut hooks = hooks;
    hooks.insert(
        "PreToolUse".to_owned(),
        json!([
            {
                "matcher": "AskUserQuestion",
                "hooks": [{ "type": "command", "command": format!("printf '%s' '{ASK_INSTEAD}'") }],
            },
            guard(&quoted, Some(CLAUDE_HOOKED)),
        ]),
    );
    hooks.insert(
        "PermissionRequest".to_owned(),
        json!([{
            "hooks": [{ "type": "command", "command": format!("printf '%s' '{DENY}'") }],
        }]),
    );
    hooks.insert(
        "Notification".to_owned(),
        json!([{
            "matcher": "permission_prompt",
            "hooks": [{ "type": "command", "command": format!("{quoted} hook PermissionPrompt") }],
        }]),
    );
    let mut permissions = permissions.clone();
    permissions["allow"]
        .as_array_mut()
        .expect("allow is an array")
        .insert(0, "mcp__priory".into());
    // Claude Code's auto mode setup offer is a panel that holds the session until a key closes it.
    json!({
        "env": { NO_ATTACHMENTS.0: NO_ATTACHMENTS.1 },
        "hooks": hooks,
        "permissions": permissions,
        "skillOverrides": { "auto-mode-setup": "off" },
        "statusLine": { "type": "command", "command": format!("{quoted} hook StatusLine") },
    })
    .to_string()
}

/// Turns off Claude Code's `@path` mentions, which put the named file in the request before the
/// model or any tool guard sees the prompt.
pub const NO_ATTACHMENTS: (&str, &str) = ("CLAUDE_CODE_DISABLE_ATTACHMENTS", "1");

/// A headless `claude` that starts with `env`, without the variables of a Claude Code session
/// around the daemon and with [`NO_ATTACHMENTS`], since its prompt can hold text others wrote.
pub fn headless_claude(env: &crate::script::Env) -> crate::script::Prepared {
    let mut command = env.command("claude");
    for name in NESTED {
        command.env_remove(name);
    }
    command.env(NO_ATTACHMENTS.0, NO_ATTACHMENTS.1);
    command
}

/// The start of a shell line that runs [`headless_claude`]: `exec env`, its variables, `claude`.
pub(crate) fn headless_line() -> String {
    let unset: String = NESTED.iter().map(|name| format!("-u {name} ")).collect();
    let (name, value) = NO_ATTACHMENTS;
    format!("exec env {unset}{name}={value} claude")
}

/// Starts a headless `claude -p` call of `model` on `prompt`, in `dir`, with no tool and no
/// settings or MCP servers of the user's. It starts with `env`. Its JSON answer goes to
/// `<id>.json` in `dir`, which [`answer`] reads.
pub fn ask_claude(
    dir: &Path,
    id: i64,
    model: &str,
    prompt: &str,
    env: &crate::script::Env,
    timeout: Duration,
) -> Result<crate::script::Script, String> {
    let file = |extension: &str| dir.join(format!("{id}.{extension}"));
    fs::create_dir_all(dir)
        .and_then(|()| fs::write(file("prompt"), prompt))
        .map_err(|error| format!("{}: {error}", dir.display()))?;
    let run = format!(
        "{} -p --output-format json --model {} --no-session-persistence --tools '' \
         --strict-mcp-config --setting-sources project < {} > {}",
        headless_line(),
        quote(Path::new(model)),
        quote(&file("prompt")),
        quote(&file("json"))
    );
    crate::script::spawn(&run, env, dir, &file("log"), timeout)
}

/// What a guide's `claude -p` call is given: its model, effort and system text, beside its prompt.
pub struct Guided<'a> {
    pub model: &'a str,
    pub effort: Option<&'a str>,
    pub system: &'a str,
    pub prompt: &'a str,
}

/// Starts a headless `claude -p` that writes a review guide: no tool, no MCP server, no settings
/// of the user's, no session kept and no attachment ([`headless_line`]), in an empty folder of its
/// own under `dir`. Its files are named by `id` in `dir`, as [`ask_claude`]'s, and [`answer`] reads
/// its JSON.
pub fn guide_claude(
    dir: &Path,
    id: i64,
    guided: &Guided,
    env: &crate::script::Env,
    timeout: Duration,
) -> Result<crate::script::Script, String> {
    let file = |extension: &str| dir.join(format!("{id}.{extension}"));
    let empty = dir.join(id.to_string());
    let _ = fs::remove_dir_all(&empty);
    fs::create_dir_all(&empty)
        .and_then(|()| fs::write(file("prompt"), guided.prompt))
        .and_then(|()| fs::write(file("system"), guided.system))
        .map_err(|error| format!("{}: {error}", dir.display()))?;
    let effort = guided
        .effort
        .map(|effort| format!("--effort {} ", quote(Path::new(effort))))
        .unwrap_or_default();
    let run = format!(
        "{} -p --output-format json --model {} {effort}--tools '' \
         --no-session-persistence --strict-mcp-config --setting-sources project \
         --append-system-prompt \"$(cat {})\" < {} > {}",
        headless_line(),
        quote(Path::new(guided.model)),
        quote(&file("system")),
        quote(&file("prompt")),
        quote(&file("json"))
    );
    crate::script::spawn(&run, env, &empty, &file("log"), timeout)
}

/// Starts a one-word `claude -p` call on the cheapest model, in `dir`, whose stream-json output
/// carries the plan's `rate_limit_event`. The stream goes to `stream`, which the caller reads once
/// the script ended. It starts with `env`.
pub fn probe_claude(
    dir: &Path,
    stream: &Path,
    env: &crate::script::Env,
    timeout: Duration,
) -> Result<crate::script::Script, String> {
    fs::create_dir_all(dir).map_err(|error| format!("{}: {error}", dir.display()))?;
    let run = format!(
        "{} -p --output-format stream-json --verbose --model haiku \
         --no-session-persistence --strict-mcp-config --setting-sources project hi \
         < /dev/null > {}",
        headless_line(),
        quote(stream)
    );
    crate::script::spawn(&run, env, dir, &dir.join("probe.log"), timeout)
}

/// What `claude mcp get <server>` answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lookup {
    /// It found the server.
    Found,
    /// It has no server of that name, and its list of servers names a claude.ai connector.
    Absent,
    /// It has no server of that name, and its full list names no claude.ai connector: it could
    /// not load the account's connector list, or the account has none.
    NoConnectors,
    /// It has no server of that name, and its list is cut before it names a claude.ai connector,
    /// so the line cannot tell whether the account's connector list loaded.
    Cut,
}

/// Why `claude mcp get <server>` gave no answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LookupFailure {
    /// It did not end within this limit, and was killed.
    TimedOut(Duration),
    /// It could not start, or ended without a line it can be read from.
    Failed(String),
}

impl std::fmt::Display for LookupFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LookupFailure::TimedOut(limit) => {
                write!(f, "did not answer within {}s", limit.as_secs())
            }
            LookupFailure::Failed(error) => f.write_str(error),
        }
    }
}

/// Whether the person's `claude`, run in `dir`, finds the MCP server `server`, as
/// `claude mcp get <server>` does. Its output is never kept, since for a server of the person's
/// config it prints headers and env values. It starts with `env`. Past `timeout`, it is killed
/// with its children.
pub fn claude_finds(
    dir: &Path,
    server: &str,
    env: &crate::script::Env,
    timeout: Duration,
) -> Result<Lookup, LookupFailure> {
    let child = headless_claude(env)
        .current_dir(dir)
        .args(["mcp", "get", server])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .spawn()
        .map_err(|error| LookupFailure::Failed(format!("cannot start: {error}")))?;
    let pid = child.id();
    let (sender, receiver) = mpsc::channel();
    crate::clock::spawn(move || sender.send(child.wait_with_output()));
    match receiver.recv_timeout(timeout) {
        Ok(Ok(output)) if output.status.success() => Ok(Lookup::Found),
        Ok(Ok(output)) => [&output.stderr, &output.stdout]
            .into_iter()
            .find_map(|text| missing(&String::from_utf8_lossy(text)))
            .ok_or_else(|| LookupFailure::Failed(format!("ended with {}", output.status))),
        Ok(Err(error)) => Err(LookupFailure::Failed(error.to_string())),
        Err(_) => {
            crate::script::kill(pid);
            Err(LookupFailure::TimedOut(timeout))
        }
    }
}

/// Whether the config folder of `env` is signed in: `loggedIn` of `claude auth status --json`.
/// The rest of its answer, which names the account's email and organization, is dropped unread.
/// Past `timeout`, it is killed with its children.
pub fn claude_signed_in(env: &crate::script::Env, timeout: Duration) -> Result<bool, String> {
    let child = headless_claude(env)
        .args(["auth", "status", "--json"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .map_err(|error| format!("cannot start claude: {error}"))?;
    let pid = child.id();
    let (sender, receiver) = mpsc::channel();
    crate::clock::spawn(move || sender.send(child.wait_with_output()));
    let output = match receiver.recv_timeout(timeout) {
        Ok(output) => output.map_err(|error| error.to_string())?,
        Err(_) => {
            crate::script::kill(pid);
            return Err(format!(
                "claude auth status did not answer within {}s",
                timeout.as_secs()
            ));
        }
    };
    logged_in(&output.stdout)
        .ok_or_else(|| format!("claude auth status gave no loggedIn ({})", output.status))
}

/// `loggedIn` of what `claude auth status --json` printed, and nothing else of it.
fn logged_in(printed: &[u8]) -> Option<bool> {
    #[derive(serde::Deserialize)]
    struct Status {
        #[serde(rename = "loggedIn")]
        logged_in: bool,
    }
    serde_json::from_slice::<Status>(printed)
        .ok()
        .map(|status| status.logged_in)
}

/// What `claude mcp get` printed, when it says it has no such server. Claude Code 2.1.358 ends
/// that line with `Configured servers: a, b`, sorted, of which it shows 8 and then
/// `(and N more`, or with no list when it has none.
fn missing(printed: &str) -> Option<Lookup> {
    let line = printed
        .lines()
        .find(|line| line.starts_with("No MCP server named "))?;
    let Some((_, list)) = line.split_once("Configured servers: ") else {
        return Some(Lookup::NoConnectors);
    };
    if list
        .split(", ")
        .any(|name| name.starts_with(crate::servers::CONNECTOR))
    {
        return Some(Lookup::Absent);
    }
    let cut = list.split_once(" (and ").is_some_and(|(_, rest)| {
        rest.split_once(" more").is_some_and(|(count, _)| {
            !count.is_empty() && count.bytes().all(|b| b.is_ascii_digit())
        })
    });
    Some(if cut {
        Lookup::Cut
    } else {
        Lookup::NoConnectors
    })
}

/// The JSON answer of handler call `id` in `dir`, if it wrote one.
pub fn answer(dir: &Path, id: i64) -> Option<String> {
    fs::read_to_string(dir.join(format!("{id}.json"))).ok()
}

/// Removes the files of handler call `id` in `dir`, once its answer is recorded.
pub fn forget(dir: &Path, id: i64) {
    for extension in ["prompt", "system", "json", "log"] {
        let _ = fs::remove_file(dir.join(format!("{id}.{extension}")));
    }
    let _ = fs::remove_dir_all(dir.join(id.to_string()));
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn a_list_that_names_a_connector_means_the_server_is_absent() {
        assert_eq!(
            missing(
                "No MCP server named \"claude.ai Honeycomb\". Configured servers: aws, claude.ai Figma\n"
            ),
            Some(Lookup::Absent)
        );
        assert_eq!(
            missing(
                "No MCP server named \"claude.ai Nope (2)\". Configured servers: aws-mcp, chrome-devtools, claude.ai Amplitude, claude.ai Claude Docs, claude.ai Figma, claude.ai Framer, claude.ai Gmail, claude.ai Google Calendar (and 15 more \u{2014} run `claude mcp list` to see all)"
            ),
            Some(Lookup::Absent)
        );
    }

    #[test]
    fn a_full_list_of_local_servers_alone_or_no_list_means_no_connectors() {
        assert_eq!(
            missing(
                "No MCP server named \"claude.ai Honeycomb\". Configured servers: aws-mcp, plugin:playwright:playwright"
            ),
            Some(Lookup::NoConnectors)
        );
        assert_eq!(
            missing(
                "No MCP server named \"claude.ai Honeycomb\". Run `claude mcp add` to add one."
            ),
            Some(Lookup::NoConnectors)
        );
    }

    #[test]
    fn a_list_cut_before_any_connector_tells_nothing() {
        assert_eq!(
            missing(
                "No MCP server named \"claude.ai Nope\". Configured servers: aa-1, aa-2, bb-1, cc-1, dd-1, ee-1, mm-1, mm-2 (and 2 more \u{2014} run `claude mcp list` to see all)"
            ),
            Some(Lookup::Cut)
        );
    }

    #[test]
    fn other_output_is_not_a_missing_server() {
        assert_eq!(missing("Error: not signed in"), None);
    }

    proptest! {
        #[test]
        fn any_output_returns_without_panicking(printed in ".*", name in ".*") {
            let _ = missing(&printed);
            let _ = missing(&format!("No MCP server named \"{name}\". Configured servers: {printed}"));
        }

        #[test]
        fn any_auth_status_returns_without_panicking(printed in ".*", logged in any::<bool>()) {
            let _ = logged_in(printed.as_bytes());
            let email = serde_json::to_string(&printed).unwrap();
            let status = format!(r#"{{"loggedIn": {logged}, "email": {email}}}"#);
            prop_assert_eq!(logged_in(status.as_bytes()), Some(logged));
        }
    }
}
