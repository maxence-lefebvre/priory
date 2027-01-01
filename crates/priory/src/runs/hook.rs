//! `priory hook` and the outside hook and MCP server: what a run's session calls.

use crate::exit;
use crate::runs::asking_session;
use priory_core::state;
use priory_factory::factory;
use priory_runtime::{mcp, runtime};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::Duration;

/// How long the tool guard waits for the daemon before it denies the call. The daemon answers
/// between two passes, and one pass takes over 10 seconds when its log is slow.
const GUARD_WAIT: Duration = Duration::from_secs(20);

/// How long the whole tool guard hook may take, under Claude's 30-second hook timeout.
const GUARD_DEADLINE: Duration = Duration::from_secs(23);

/// The `PreToolUse` hook's reason to deny the call, if any: none for a call no guard matches, and
/// the daemon's answer for one that matches. Anything but the daemon's yes denies, since a hook
/// that fails lets the call through. Also whether a guard matched it, and the command to run in
/// its place when the guard read a `gh api --input` file: see `guard::pin`.
fn guard(input: &Value) -> (Option<String>, bool, Option<String>) {
    let deny = |reason: &str| (Some(reason.to_owned()), true, None);
    let guards: priory_factory::guard::Guards = match std::env::var("PRIORY_GUARD") {
        Ok(json) if !json.is_empty() => match serde_json::from_str(&json) {
            Ok(guards) => guards,
            Err(error) => {
                return deny(&format!(
                    "Priory's tool guard could not read PRIORY_GUARD ({error}), so it denied this call."
                ));
            }
        },
        _ => Default::default(),
    };
    let tool = input["tool_name"].as_str().unwrap_or_default();
    if let Some(reason) = unnamed_server(tool, std::env::var("PRIORY_MCP_SERVERS").ok().as_deref())
    {
        return deny(&reason);
    }
    let command = shell_command(input);
    if std::env::var("PRIORY_CHECKOUT").as_deref() == Ok("detached")
        && let Some(publish) =
            priory_factory::publish::calls(tool, command.as_deref(), &input["tool_input"]).first()
    {
        return deny(&format!(
            "Priory denied `{}`: this run checks the change in a detached checkout, and nothing it does reaches the task's branch or GitHub. Report what you found in your result instead.",
            publish.call
        ));
    }
    let cwd = input["cwd"].as_str().map(PathBuf::from);
    let git = |dir: Option<&str>, args: &[&str]| {
        let mut git = Command::new("git");
        if let Some(cwd) = &cwd {
            git.current_dir(cwd);
        }
        if let Some(dir) = dir {
            git.args(["-C", dir]);
        }
        let output = git
            .args(args)
            .output()
            .ok()
            .filter(|output| output.status.success())?;
        Some(String::from_utf8_lossy(&output.stdout).trim().to_owned())
    };
    // The hook can rewrite only a command it gets as one string, and lets a call run unsandboxed
    // only after the prompt that gates it.
    let rewritable = input["tool_input"]["command"].is_string()
        && input["tool_input"]["dangerouslyDisableSandbox"] != true;
    let pinned = std::cell::RefCell::new(None);
    // The guard reads only a body the hook can then send itself: see `guard::pin`.
    let read_input = |path: &str| {
        let root = git(None, &["rev-parse", "--show-toplevel"]);
        let text = input_file(cwd.as_deref(), root.as_deref(), path).filter(|_| rewritable)?;
        let command = priory_factory::guard::pin(command.as_deref()?, &text)?;
        pinned.replace(Some(command));
        Some(text)
    };
    let hits = guards.hits(tool, command.as_deref(), &git, &read_input);
    let guarded = !hits.is_empty();
    let moves_head = command
        .as_deref()
        .is_some_and(priory_factory::guard::moves_head);
    let session = std::env::var("PRIORY_SESSION")
        .ok()
        .filter(|id| !id.is_empty())
        .or_else(|| input["session_id"].as_str().map(str::to_owned))
        .unwrap_or_default();
    // Each guard the call hits needs its own yes: one allowed command must not carry another.
    for hit in hits {
        let line = serde_json::json!({ "guard": {
            "session": session, "guard": hit.guard, "call": hit.call, "tool": tool,
            "moves_head": moves_head,
        } });
        let reply =
            runtime::call(&runtime::home(), &line.to_string(), GUARD_WAIT).and_then(|reply| {
                serde_json::from_str::<Result<String, String>>(&reply)
                    .map_err(|error| format!("unreadable reply {reply:?}: {error}"))
            });
        match reply {
            Ok(Ok(_)) => {}
            Ok(Err(reason)) => return deny(&reason),
            Err(error) => {
                return deny(&format!(
                    "Priory denied `{}`: it is irreversible (guard `{}`) and the daemon did not confirm an approval within {}s ({error}). Run the call again in a minute. If that fails too, call the ask tool of the priory MCP server.",
                    hit.call,
                    hit.guard,
                    GUARD_WAIT.as_secs()
                ));
            }
        }
    }
    if let Some(reason) = staged_publish(input, tool, command.as_deref(), &session, &git) {
        return deny(&reason);
    }
    if let Some(reason) = private_terms(input, tool, command.as_deref(), &session) {
        return deny(&reason);
    }
    report_connector_use(tool);
    (None, guarded, pinned.into_inner())
}

/// The largest `gh api --input` file the tool guard reads: the hook sends the body as one
/// argument, which Linux caps at 128 KiB.
const INPUT_LIMIT: u64 = 100 * 1024;

/// The text of the `gh api --input` file at `path`, resolved from `cwd`, when it is a regular file
/// of at most `INPUT_LIMIT` bytes inside the worktree `root` or the temp directory.
fn input_file(cwd: Option<&Path>, root: Option<&str>, path: &str) -> Option<String> {
    use std::io::Read;
    let path = cwd.map_or_else(|| PathBuf::from(path), |cwd| cwd.join(path));
    let path = path.canonicalize().ok()?;
    let inside = root
        .map(PathBuf::from)
        .into_iter()
        .chain([std::env::temp_dir()])
        .filter_map(|dir| dir.canonicalize().ok())
        .any(|dir| path.starts_with(dir));
    // Checked before the open, which would wait on a FIFO.
    let metadata = std::fs::metadata(&path).ok()?;
    if !inside || !metadata.is_file() || metadata.len() > INPUT_LIMIT {
        return None;
    }
    let mut text = String::new();
    std::fs::File::open(&path)
        .ok()?
        .take(INPUT_LIMIT + 1)
        .read_to_string(&mut text)
        .ok()?;
    (text.len() as u64 <= INPUT_LIMIT).then_some(text)
}

/// The daemon's denial of a call that may write outside the machine, at the irreversible step of
/// a staged task, whose pane sets `PRIORY_STAGED`. Staging denies by default: every call but the
/// reads `staged::writes` lists goes to the daemon, which records it as what the step would do.
/// Anything but the daemon's yes denies.
fn staged_publish(
    input: &Value,
    tool: &str,
    command: Option<&str>,
    session: &str,
    git: priory_factory::guard::Git,
) -> Option<String> {
    std::env::var_os("PRIORY_STAGED").filter(|flag| !flag.is_empty())?;
    let path = input["tool_input"]["file_path"]
        .as_str()
        .or_else(|| input["tool_input"]["notebook_path"].as_str());
    for call in priory_factory::staged::writes(tool, command, path, git) {
        // An MCP call's arguments are what it would write.
        let call = match tool.starts_with("mcp__") {
            true => format!("{call} {}", input["tool_input"]),
            false => call,
        };
        let line = serde_json::json!({ "guard": {
            "session": session, "guard": priory_factory::guard::STAGED_PUBLISH,
            "call": call, "tool": tool, "moves_head": false,
        } });
        let reply =
            runtime::call(&runtime::home(), &line.to_string(), GUARD_WAIT).and_then(|reply| {
                serde_json::from_str::<Result<String, String>>(&reply)
                    .map_err(|error| format!("unreadable reply {reply:?}: {error}"))
            });
        match reply {
            Ok(Ok(_)) => {}
            Ok(Err(reason)) => return Some(reason),
            Err(error) => {
                return Some(format!(
                    "Priory denied `{call}`: this task is a staged trial, and the daemon did not record the call within {}s ({error}).",
                    GUARD_WAIT.as_secs()
                ));
            }
        }
    }
    None
}

/// Why the call may not publish, when the factory has private terms: one is in what it would
/// publish to a repository the factory lists, or Priory cannot read what it would publish.
fn private_terms(
    input: &Value,
    tool: &str,
    command: Option<&str>,
    session: &str,
) -> Option<String> {
    std::env::var_os("PRIORY_PRIVATE").filter(|flag| !flag.is_empty())?;
    let publishes = priory_factory::publish::calls(tool, command, &input["tool_input"]);
    if publishes.is_empty() {
        return None;
    }
    let asked = runtime::call(&runtime::home(), r#"{"private":{}}"#, GUARD_WAIT)
        .and_then(|reply| {
            serde_json::from_str::<Result<String, String>>(&reply)
                .map_err(|_| "unreadable reply".to_owned())
        })
        .and_then(|rules| rules)
        .and_then(|rules| serde_json::from_str(&rules).map_err(|_| "unreadable rules".to_owned()));
    let rules: priory_factory::private::Private = match asked {
        Ok(rules) => rules,
        Err(error) => {
            return Some(format!(
                "Priory denied this call: it publishes, and the daemon did not give the factory's private terms ({error}). Try again."
            ));
        }
    };
    let cwd = input["cwd"]
        .as_str()
        .map_or_else(|| PathBuf::from("."), PathBuf::from);
    publishes.iter().find_map(|publish| {
        let reason = priory_core::private::screen(&rules, &cwd, publish).err()?;
        let line = serde_json::json!({ "guard": {
            "session": session, "guard": priory_factory::guard::PRIVATE,
            "call": publish.call, "tool": tool, "moves_head": false,
        } });
        // Best effort: the daemon records the denial, which stands either way.
        let _ = runtime::call(&runtime::home(), &line.to_string(), Duration::from_secs(1));
        Some(reason)
    })
}

/// The denial of an MCP tool whose server is none of `servers`, the comma-separated servers a run
/// with claude.ai connectors or a server Claude Code provides gets, as its tools name them. It starts without
/// `--strict-mcp-config`, so every connector of the person's account and every plugin's server
/// load too, and no permission rule can name the ones Priory cannot list.
fn unnamed_server(tool: &str, servers: Option<&str>) -> Option<String> {
    let servers = servers.filter(|servers| !servers.is_empty())?;
    let name = tool.strip_prefix("mcp__")?;
    if servers
        .split(',')
        .any(|server| name.starts_with(&format!("{server}__")))
    {
        return None;
    }
    let server = name.rsplit_once("__").map_or(name, |(server, _)| server);
    Some(format!(
        "Priory denied `{tool}`: this run gets only the MCP servers and claude.ai connectors its agent names ({}), and `{server}` is none of them. Do not try it another way: carry on with your other sources.",
        servers.split(',').collect::<Vec<_>>().join(", ")
    ))
}

/// A shell tool's command in a hook's input: Claude's string, or Codex's words quoted for a shell.
fn shell_command(input: &Value) -> Option<String> {
    match &input["tool_input"]["command"] {
        Value::String(command) => Some(command.clone()),
        Value::Array(words) => Some(
            words
                .iter()
                .map(|word| {
                    format!(
                        "'{}'",
                        word.as_str().unwrap_or_default().replace('\'', r"'\''")
                    )
                })
                .collect::<Vec<_>>()
                .join(" "),
        ),
        _ => None,
    }
}

/// Prints the `PreToolUse` hook's deny for `reason`.
fn print_deny(reason: &str) {
    let output = serde_json::json!({ "hookSpecificOutput": {
        "hookEventName": "PreToolUse",
        "permissionDecision": "deny",
        "permissionDecisionReason": reason,
    } });
    println!("{output}");
}

/// The `PreToolUse` hook of a person's own session: it denies a verb only a person runs, since the
/// model decided the call, and asks no daemon. It exits 0 with a deny, as a failed hook lets a call through.
pub(crate) fn outside_hook() -> ExitCode {
    let reason = match serde_json::from_reader::<_, Value>(std::io::stdin()) {
        Err(error) => Some(format!(
            "Priory's person guard could not read this call ({error}), so it denied it."
        )),
        Ok(input) => shell_command(&input)
            .and_then(|command| priory_factory::guard::person(&command).into_iter().next())
            .map(|hit| match hit.guard.as_str() {
                priory_factory::guard::PERSON => format!(
                    "Priory denied `{}`: only a person runs it, and a model decided this call. Tell the person, who can run it themselves: ! {}",
                    hit.call, hit.call
                ),
                _ => format!(
                    "Priory denied {}: the guard cannot read it, so it cannot tell whether it runs a verb only a person runs.",
                    hit.call
                ),
            }),
    };
    if let Some(reason) = reason {
        print_deny(&reason);
    }
    ExitCode::SUCCESS
}

/// `priory mcp --outside`: the MCP server of a session Priory did not start, a person verb that
/// `main` refuses in a run. The daemon's home and state name the factory it reaches.
pub(crate) fn outside_mcp() -> ExitCode {
    let set = |name: &str| std::env::var_os(name).is_some_and(|value| !value.is_empty());
    if !set("PRIORY_HOME") || !set("PRIORY_DB") {
        eprintln!(
            "priory mcp --outside: set PRIORY_HOME and PRIORY_DB to the daemon's, so the server reaches its factory"
        );
        return ExitCode::from(2);
    }
    exit("mcp", mcp::serve_outside(asking_session().as_deref()))
}

/// How long a call that news cannot hold waits for the daemon to show it.
const NEWS_WAIT: Duration = Duration::from_secs(1);

/// What the hook keeps of its deadline to print its answer.
const NEWS_MARGIN: Duration = Duration::from_millis(500);

/// One unread news item: its id, whether no call showed it yet, and its text.
type News = (i64, bool, String);

/// The run's session, as the pane or the hook's input names it.
fn hook_session(input: &Value) -> Option<String> {
    std::env::var("PRIORY_SESSION")
        .ok()
        .filter(|id| !id.is_empty())
        .or_else(|| input["session_id"].as_str().map(str::to_owned))
}

/// `wait`, or what is left of the hook's deadline `by` when less.
fn within(wait: Duration, by: std::time::Instant) -> Duration {
    wait.min(by.saturating_duration_since(std::time::Instant::now()))
}

/// The unread news of `session`, waiting `wait` for the daemon: none without the marker the daemon
/// writes, or when the daemon does not answer, since news is no approval and must not stop a call.
fn news(session: &str, wait: Duration) -> Vec<News> {
    let marker = priory_runtime::jail::news_dir(&runtime::home(), session).join("news");
    if wait.is_zero() || session.is_empty() || !marker.exists() {
        return Vec::new();
    }
    let line = serde_json::json!({ "news": { "session": session } });
    runtime::call(&runtime::home(), &line.to_string(), wait)
        .ok()
        .and_then(|reply| serde_json::from_str::<Result<String, String>>(&reply).ok())
        .and_then(Result::ok)
        .and_then(|news| serde_json::from_str(&news).ok())
        .unwrap_or_default()
}

/// Tells the daemon that the hook has `news`, as `mark`: `shown`, or `read` when it refuses the call
/// with it. Returns the texts. Best effort: news left unmarked comes with the next call too.
fn got_news(session: &str, mark: &str, news: Vec<News>, by: std::time::Instant) -> Option<String> {
    if news.is_empty() {
        return None;
    }
    let ids: Vec<i64> = news.iter().map(|(id, ..)| *id).collect();
    let line = serde_json::json!({ "news": { "session": session, mark: ids } });
    let _ = runtime::call(&runtime::home(), &line.to_string(), within(NEWS_WAIT, by));
    let texts: Vec<String> = news.into_iter().map(|(.., text)| text).collect();
    Some(texts.join("\n"))
}

/// The says a person sent during this turn that this call shows, each with its token, waiting
/// `wait` for the daemon: none without the marker, or when the daemon does not answer, since the
/// prompt queued for after the turn still carries them.
fn says(session: &str, wait: Duration) -> Option<Vec<(String, String)>> {
    let marker = priory_runtime::jail::news_dir(&runtime::home(), session).join("says");
    if wait.is_zero() || session.is_empty() || !marker.exists() {
        return None;
    }
    let line = json!({ "says": { "session": session } });
    let said: Vec<(String, String)> = serde_json::from_str(&daemon_text(&line, wait)?).ok()?;
    (!said.is_empty()).then_some(said)
}

/// The words of `said`, each under the token that proves the agent got it.
fn said_lines(said: &[(String, String)]) -> String {
    let lines: Vec<String> = said
        .iter()
        .map(|(token, said)| format!("[Priory message {token}]\n{said}"))
        .collect();
    lines.join("\n\n")
}

/// What a call adds when it shows `said`.
fn said_shown(said: &[(String, String)]) -> String {
    format!(
        "A person sent you this through Priory while you worked. Take it into account now, before your next step. It reaches you once: Priory does not type it again after this turn.\n{}",
        said_lines(said)
    )
}

/// Why an irreversible call is refused once while a say waits.
fn said_held(said: &[(String, String)]) -> String {
    format!(
        "Priory held this call once: a person sent you this through Priory while you worked, and this call cannot be undone. Take it into account first. It reaches you once: Priory does not type it again after this turn.\n{}\nCall again if the call still makes sense.",
        said_lines(said)
    )
}

/// Whether the call opens a pull request, pushes, or ends or sleeps the run.
fn holds_for_news(input: &Value) -> bool {
    let tool = input["tool_name"].as_str().unwrap_or_default();
    priory_factory::guard::holds_for_news(tool, shell_command(input).as_deref())
}

/// How long the hook waits for the daemon's answer to its gauge reading.
const GAUGE_WAIT: Duration = Duration::from_secs(1);

/// The context gauge's line for this call: the daemon's warning once the session's context, read
/// from its transcript's tail, reaches the agent's `contextGauge` (`PRIORY_CONTEXT_GAUGE`), with the
/// line that tells the daemon the call showed it. A subagent's call hears none.
fn gauge_context(input: &Value) -> Option<(String, Value)> {
    let threshold: u64 = std::env::var("PRIORY_CONTEXT_GAUGE").ok()?.parse().ok()?;
    if input["agent_id"].as_str().is_some_and(|id| !id.is_empty()) {
        return None;
    }
    let usage = priory_runtime::transcript::tail(Path::new(input["transcript_path"].as_str()?))?;
    let context = usage.context?;
    let window = std::env::var("PRIORY_CONTEXT_WINDOW")
        .ok()
        .and_then(|window| window.parse().ok())
        .or_else(|| factory::context_window(usage.model.as_deref()?))?;
    if priory_core::gauge::percent(context, window) < threshold {
        return None;
    }
    let mut line = json!({ "gauge": {
        "session": hook_session(input)?, "context": context, "model": usage.model,
    } });
    let text = daemon_text(&line, GAUGE_WAIT)?;
    line["gauge"]["heard"] = true.into();
    Some((text, line))
}

/// The daemon's non-empty text for the hook's `line`, if it answers within `wait`.
fn daemon_text(line: &Value, wait: Duration) -> Option<String> {
    runtime::call(&runtime::home(), &line.to_string(), wait)
        .ok()
        .and_then(|reply| serde_json::from_str::<Result<String, String>>(&reply).ok())
        .and_then(Result::ok)
        .filter(|text| !text.is_empty())
}

/// The budget notice the daemon left for this run's main agent, which the hook then tells the daemon
/// it showed, so it shows once. None
/// without the file the daemon writes, so a call costs no round trip without one.
fn budget_context(input: &Value) -> Option<String> {
    if input["agent_id"].as_str().is_some_and(|id| !id.is_empty()) {
        return None;
    }
    let session = hook_session(input)?;
    if !priory_core::notice::marker(&runtime::home(), &session).exists() {
        return None;
    }
    let text = daemon_text(&json!({ "budget": { "session": session } }), GAUGE_WAIT)?;
    let heard = json!({ "budget": { "session": session, "heard": true } });
    let _ = daemon_text(&heard, GAUGE_WAIT);
    Some(text)
}

/// How long the hook waits for the daemon to say which matching files a run has not got yet.
const SCOPED_WAIT: Duration = Duration::from_secs(1);

/// How long the whole lookup of a file tool's skills and memories may take.
const SCOPED_DEADLINE: Duration = Duration::from_secs(3);

/// What the added text says when the daemon recorded that the run got the file.
const SCOPED_ONCE: &str = "This run gets it once.";

/// What it says when the daemon did not answer within `SCOPED_WAIT`, so a later call may add it again.
const SCOPED_UNCHECKED: &str = "Priory could not check whether this run already got it.";

/// The Claude tools that read, edit or create the file their input names.
const FILE_TOOLS: [&str; 5] = ["Read", "Edit", "Write", "MultiEdit", "NotebookEdit"];

/// The text of each skill and memory whose `paths` match the file a file tool's call names, that
/// the run has not got yet. Without a daemon to ask, every match counts as new.
fn scoped_context(input: &Value) -> Option<String> {
    let tool = input["tool_name"].as_str()?;
    if !FILE_TOOLS.contains(&tool) {
        return None;
    }
    let arguments = &input["tool_input"];
    let path = arguments["file_path"]
        .as_str()
        .or_else(|| arguments["notebook_path"].as_str())?;
    let listed = std::env::var_os("PRIORY_PATHS").filter(|file| !file.is_empty())?;
    let root = std::env::var_os("PRIORY_WORKTREE").filter(|root| !root.is_empty())?;
    let cwd = input["cwd"]
        .as_str()
        .map_or_else(|| PathBuf::from(&root), PathBuf::from);
    let relative = relative_path(&cwd.join(path), Path::new(&root))?;
    let scoped: Vec<priory_factory::paths::Scoped> =
        serde_json::from_slice(&std::fs::read(listed).ok()?).ok()?;
    let matched: Vec<(&priory_factory::paths::Scoped, &str)> = scoped
        .iter()
        .filter_map(|entry| {
            let glob = entry
                .globs
                .iter()
                .find(|glob| priory_factory::paths::matches(glob, &relative))?;
            Some((entry, glob.as_str()))
        })
        .collect();
    if matched.is_empty() {
        return None;
    }
    let session = std::env::var("PRIORY_SESSION")
        .ok()
        .filter(|id| !id.is_empty())
        .or_else(|| input["session_id"].as_str().map(str::to_owned))
        .unwrap_or_default();
    let files: Vec<&str> = matched
        .iter()
        .map(|(entry, _)| entry.file.as_str())
        .collect();
    let line = serde_json::json!({ "scoped": { "session": session, "files": files } });
    let new: Option<Vec<String>> = runtime::call(&runtime::home(), &line.to_string(), SCOPED_WAIT)
        .ok()
        .and_then(|reply| serde_json::from_str::<Result<String, String>>(&reply).ok())
        .and_then(Result::ok)
        .map(|new| new.lines().map(str::to_owned).collect());
    let once = match new {
        Some(_) => SCOPED_ONCE,
        None => SCOPED_UNCHECKED,
    };
    let texts: Vec<String> = matched
        .iter()
        .filter(|(entry, _)| new.as_ref().is_none_or(|new| new.contains(&entry.file)))
        .map(|(entry, glob)| {
            format!(
                "Priory adds the {} `{}` ({}) because `{relative}` matches `{glob}`. {once}\n\n{}",
                entry.kind,
                entry.name,
                entry.file,
                entry.text.trim_end()
            )
        })
        .collect();
    (!texts.is_empty()).then(|| texts.join("\n\n"))
}

/// `path` relative to `root`, with `/` between its parts, once `.` and `..` are resolved; none for
/// a path outside `root`. A link in either, such as macOS's `/tmp`, resolves through the parts
/// that exist.
fn relative_path(path: &Path, root: &Path) -> Option<String> {
    let lexical = |path: &Path| {
        let mut out = PathBuf::new();
        for part in path.components() {
            match part {
                std::path::Component::ParentDir => {
                    out.pop();
                }
                std::path::Component::CurDir => {}
                part => out.push(part),
            }
        }
        out
    };
    let resolved = |path: &Path| {
        let path = lexical(path);
        let mut existing = path.as_path();
        let mut rest = Vec::new();
        loop {
            if let Ok(real) = existing.canonicalize() {
                return Some(
                    rest.iter()
                        .rev()
                        .fold(real, |real: PathBuf, part| real.join(part)),
                );
            }
            rest.push(existing.file_name()?.to_owned());
            existing = existing.parent()?;
        }
    };
    let inside = |path: &Path, root: &Path| {
        let relative = path.strip_prefix(root).ok()?;
        let parts: Option<Vec<&str>> = relative
            .components()
            .map(|part| part.as_os_str().to_str())
            .collect();
        Some(parts?.join("/")).filter(|relative| !relative.is_empty())
    };
    inside(&lexical(path), &lexical(root)).or_else(|| inside(&resolved(path)?, &resolved(root)?))
}

/// Tells the daemon a run used a connector with an open sign-in to-do, so it can clear the item.
/// Best effort after the guards allowed the call: a daemon that does not answer holds it for 1s at most.
fn report_connector_use(tool: &str) {
    let Some(name) = tool.strip_prefix("mcp__") else {
        return;
    };
    let Some((server, short)) = name.rsplit_once("__") else {
        return;
    };
    let watched = std::env::var("PRIORY_CONNECTORS").unwrap_or_default();
    if priory_factory::guard::SIGN_IN_TOOLS.contains(&short)
        || !watched.split(',').any(|name| name == server)
    {
        return;
    }
    let line = serde_json::json!({ "connector_used": server });
    let _ = runtime::call(&runtime::home(), &line.to_string(), Duration::from_secs(1));
}

/// Sends the plan's rate limits in a Claude Code status line's input to the daemon, as a usage
/// cap's reading of the run in `PRIORY_SESSION`. It prints nothing and never fails, so the run's
/// status line stays empty. The daemon names the account, so this never reads `.claude.json`.
fn status_line() {
    use priory_core::plan_usage::readings;
    let Some(session) = std::env::var("PRIORY_SESSION")
        .ok()
        .filter(|s| !s.is_empty())
    else {
        return;
    };
    let Ok(input) = serde_json::from_reader::<_, Value>(std::io::stdin()) else {
        return;
    };
    let Some(snapshot) = readings::status_line(&input, jiff::Timestamp::now()) else {
        return;
    };
    if let Some(line) = readings::line(&session, &snapshot) {
        let _ = runtime::call(&runtime::home(), &line, Duration::from_secs(1));
    }
}

/// Reports a harness hook to the daemon: `event`, with the session and prompt from the hook's JSON
/// on stdin. A run's pane sets `PRIORY_SESSION`; a stdin session apart from it is the harness's own.
pub(crate) fn hook(event: &str) -> ExitCode {
    if event == "StatusLine" {
        status_line();
        return ExitCode::SUCCESS;
    }
    if event == "PreToolUse" {
        // A hook that fails or that Claude kills lets the call through, so a guard that panics or
        // hangs anywhere, in git, the connect or the reply, denies before Claude's timeout.
        let (sender, receiver) = std::sync::mpsc::channel();
        // News takes only what the guard leaves, so a slow daemon never denies a call over it.
        let by = std::time::Instant::now() + GUARD_DEADLINE - NEWS_MARGIN;
        std::thread::spawn(move || {
            let checked = match serde_json::from_reader::<_, Value>(std::io::stdin()) {
                Ok(input) => match guard(&input) {
                    (None, guarded, pinned) => {
                        let hold = guarded || holds_for_news(&input);
                        let session = hook_session(&input).unwrap_or_default();
                        // A call that news holds waits for it as long as the hook may.
                        let wait = if hold { Duration::MAX } else { NEWS_WAIT };
                        // A subagent's call must not use up the main agent's news.
                        let subagent = input["agent_id"].as_str().is_some_and(|id| !id.is_empty());
                        // The acknowledgement keeps its own second of what is left.
                        let mut news = match subagent && !hold {
                            true => Vec::new(),
                            false => news(&session, within(wait, by - NEWS_WAIT)),
                        };
                        if subagent && !news.is_empty() {
                            let held = priory_core::news::SUBAGENT.to_owned();
                            let _ = sender.send((Some(held), None, None, None, None));
                            return;
                        }
                        let mark = if hold { "read" } else { "shown" };
                        news.retain(|(_, new, _)| hold || *new);
                        let news = got_news(&session, mark, news, by);
                        // A subagent's call must not take the main agent's says either.
                        let said = match subagent {
                            true => None,
                            false => says(&session, within(NEWS_WAIT, by)),
                        };
                        match (news, said) {
                            (Some(lines), _) if hold => (
                                Some(priory_core::news::held(&lines)),
                                None,
                                None,
                                None,
                                None,
                            ),
                            // An irreversible call waits for the person's words, once.
                            (_, Some(said)) if guarded => {
                                (Some(said_held(&said)), None, None, None, None)
                            }
                            (lines, said) => {
                                let updated = pinned.map(|pinned| {
                                    let mut updated = input["tool_input"].clone();
                                    updated["command"] = pinned.into();
                                    updated
                                });
                                (None, lines, said, Some(input), updated)
                            }
                        }
                    }
                    (denied, ..) => (denied, None, None, None, None),
                },
                Err(error) => (
                    Some(format!(
                        "Priory's tool guard could not read this call ({error}), so it denied it."
                    )),
                    None,
                    None,
                    None,
                    None,
                ),
            };
            let _ = sender.send(checked);
        });
        let (denied, news, said, input, updated) = receiver.recv_timeout(GUARD_DEADLINE).unwrap_or_else(|_| {
            let reason = format!(
                "Priory's tool guard failed or did not finish within {}s on this call, so it denied it. If it pushes, fetch the remote first, or push fewer commits at a time.",
                GUARD_DEADLINE.as_secs()
            );
            (Some(reason), None, None, None, None)
        });
        let budget = input.as_ref().and_then(budget_context);
        let gauge = input.clone().and_then(|input| {
            // Best effort too: a slow daemon adds nothing.
            let (sender, receiver) = std::sync::mpsc::channel();
            std::thread::spawn(move || sender.send(gauge_context(&input)));
            let (text, heard) = receiver.recv_timeout(GAUGE_WAIT * 2).ok().flatten()?;
            // Only a warning this call shows is heard, so a late one comes with the next call.
            let _ = daemon_text(&heard, GAUGE_WAIT);
            Some(text)
        });
        let scoped = input.and_then(|input| {
            // Best effort: a lookup that fails or hangs adds nothing and never holds the call.
            let (sender, receiver) = std::sync::mpsc::channel();
            std::thread::spawn(move || sender.send(scoped_context(&input)));
            receiver.recv_timeout(SCOPED_DEADLINE).ok().flatten()
        });
        let news = news.map(|news| {
            format!("Priory news for this task, which may end its work. {}\n{news}\nDecide with it before you open a pull request, push or end the step.", priory_core::news::DATA)
        });
        let said = said.map(|said| said_shown(&said));
        let context: Vec<String> = said
            .into_iter()
            .chain(news)
            .chain(budget)
            .chain(scoped)
            .chain(gauge)
            .collect();
        if let Some(reason) = denied {
            print_deny(&reason);
        } else if !context.is_empty() || updated.is_some() {
            let mut output = serde_json::json!({ "hookEventName": "PreToolUse" });
            if !context.is_empty() {
                output["additionalContext"] = context.join("\n\n").into();
            }
            // The daemon allowed each hit, and `pin` rewrote only a pending review's body.
            if let Some(updated) = updated {
                output["permissionDecision"] = "allow".into();
                output["updatedInput"] = updated;
            }
            println!("{}", serde_json::json!({ "hookSpecificOutput": output }));
        }
        return ExitCode::SUCCESS;
    }
    let input: serde_json::Value = match serde_json::from_reader(std::io::stdin()) {
        Ok(input) => input,
        Err(error) => {
            eprintln!("priory hook: stdin: {error}");
            return ExitCode::FAILURE;
        }
    };
    let Some(session) = input["session_id"].as_str() else {
        eprintln!("priory hook: stdin has no session_id");
        return ExitCode::FAILURE;
    };
    let priory = std::env::var("PRIORY_SESSION")
        .ok()
        .filter(|id| !id.is_empty());
    let thread = priory
        .as_ref()
        .filter(|id| *id != session)
        .map(|_| session.to_owned());
    // A subagent's API error ends no turn of the run.
    let error = match event {
        "StopFailure" => match priory_core::api_errors::failure(&input) {
            Some(error) => Some(error),
            None => return ExitCode::SUCCESS,
        },
        _ => None,
    };
    let signal = state::Signal {
        event: event.to_owned(),
        session: priory.unwrap_or_else(|| session.to_owned()),
        prompt: input["prompt"].as_str().map(str::to_owned),
        message: input["message"].as_str().map(str::to_owned),
        transcript: input["transcript_path"].as_str().map(str::to_owned),
        thread,
        source: input["source"].as_str().map(str::to_owned),
        error,
    };
    let line = serde_json::to_string(&signal).expect("signal serializes");
    match runtime::send(&runtime::home(), &line) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("priory hook: {error}");
            ExitCode::FAILURE
        }
    }
}
