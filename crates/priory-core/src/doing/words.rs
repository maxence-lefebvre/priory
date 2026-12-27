//! Priory's own words for a tool call: a fixed template that names only what a list in this file
//! knows to be safe, a program and its subcommand, or a plain file or tool name, and nothing else
//! of the call.

use priory_factory::guard;
use priory_runtime::transcript::Act;
use std::path::Path;

/// The programs a sentence may name, each with the subcommands it may name after it.
const PROGRAMS: &[(&str, &[&str])] = &[
    (
        "cargo",
        &[
            "add", "bench", "build", "check", "clippy", "deny", "doc", "fmt", "install",
            "metadata", "mutants", "nextest", "remove", "run", "test", "tree", "update",
        ],
    ),
    (
        "git",
        &[
            "add",
            "blame",
            "branch",
            "checkout",
            "cherry-pick",
            "clone",
            "commit",
            "diff",
            "fetch",
            "grep",
            "log",
            "ls-files",
            "merge",
            "pull",
            "push",
            "rebase",
            "remote",
            "reset",
            "restore",
            "rev-parse",
            "revert",
            "show",
            "stash",
            "status",
            "switch",
            "tag",
            "worktree",
        ],
    ),
    (
        "gh",
        &[
            "api", "issue", "pr", "release", "repo", "run", "search", "workflow",
        ],
    ),
    (
        "pnpm",
        &["add", "build", "exec", "install", "remove", "run", "test"],
    ),
    ("npm", &["ci", "exec", "install", "run", "test"]),
    ("yarn", &["add", "build", "install", "run", "test"]),
    ("corepack", &["npm", "pnpm", "yarn"]),
    ("npx", &[]),
    ("node", &[]),
    ("python", &[]),
    ("python3", &[]),
    ("uv", &["pip", "run", "sync"]),
    ("go", &["build", "mod", "run", "test", "vet"]),
    (
        "docker",
        &[
            "build", "compose", "exec", "images", "logs", "ps", "pull", "push", "run",
        ],
    ),
    ("kubectl", &["apply", "describe", "get", "logs"]),
    ("nix", &["build", "develop", "flake", "run", "shell"]),
    (
        "priory",
        &[
            "asks", "check", "daemon", "desk", "draw", "memory", "runs", "serve", "show", "status",
            "tasks", "trace",
        ],
    ),
    ("make", &[]),
    ("just", &[]),
    ("rg", &[]),
    ("grep", &[]),
    ("ls", &[]),
    ("find", &[]),
    ("sed", &[]),
    ("awk", &[]),
    ("cat", &[]),
    ("head", &[]),
    ("tail", &[]),
    ("wc", &[]),
    ("sort", &[]),
    ("diff", &[]),
    ("jq", &[]),
    ("curl", &[]),
    ("echo", &[]),
    ("printf", &[]),
    ("mkdir", &[]),
    ("rm", &[]),
    ("cp", &[]),
    ("mv", &[]),
    ("touch", &[]),
    ("chmod", &[]),
    ("tar", &[]),
    ("sqlite3", &[]),
    ("tmux", &[]),
    ("ps", &[]),
    ("sleep", &[]),
    ("stat", &[]),
    ("du", &[]),
    ("df", &[]),
    ("which", &[]),
    ("bash", &[]),
    ("sh", &[]),
];
/// Commands that only set up the shell, so the sentence names the command after them.
const SET_UP: &[&str] = &[
    "cd", "pushd", "popd", "export", "unset", "set", "source", ".", "true", ":",
];
/// The longest file or tool name a sentence shows.
const NAME: usize = 60;

/// The sentence for `act`, a tool call of a run in `worktree`, or None for a message.
pub(super) fn tool(act: &Act, worktree: Option<&Path>) -> Option<String> {
    Some(match act {
        Act::Shell(script) => {
            let words = guard::commands(script)
                .into_iter()
                .find(|words| !words[0].starts_with('\0') && !SET_UP.contains(&words[0].as_str()));
            running(words.as_deref().unwrap_or_default())
        }
        Act::Argv(words) => running(words),
        Act::File(verb, path) => {
            let verb = match *verb {
                "read" => "Reading",
                "write" => "Writing",
                _ => "Editing",
            };
            format!("{verb} {}", quoted(&file(path, worktree), "a file"))
        }
        Act::Tool(name) => named(name),
        Act::Message(_) => return None,
    })
}

/// "Running" and the program of `words`, with its subcommand, when `PROGRAMS` names both.
fn running(words: &[String]) -> String {
    let program = words
        .first()
        .and_then(|program| Path::new(program).file_name())
        .and_then(|program| program.to_str());
    let Some((program, subcommands)) = PROGRAMS.iter().find(|(name, _)| Some(*name) == program)
    else {
        return "Running a command".to_owned();
    };
    match words
        .get(1)
        .filter(|sub| subcommands.contains(&sub.as_str()))
    {
        Some(sub) => format!("Running `{program} {sub}`"),
        None => format!("Running `{program}`"),
    }
}

/// `path` relative to `worktree`, or its base name when it lies outside it.
fn file(path: &str, worktree: Option<&Path>) -> String {
    let path = Path::new(path);
    let inside = match (path.is_absolute(), worktree) {
        (true, Some(worktree)) => path.strip_prefix(worktree).ok(),
        (false, _) => Some(path),
        (true, None) => None,
    };
    let inside = inside.filter(|inside| {
        !inside.as_os_str().is_empty()
            && inside
                .components()
                .all(|part| matches!(part, std::path::Component::Normal(_)))
    });
    match inside {
        Some(inside) => inside.to_string_lossy().into_owned(),
        None => path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default(),
    }
}

/// A tool by a fixed phrase, or by its name: an MCP tool as its tool and server.
fn named(name: &str) -> String {
    if let Some((server, tool)) = name
        .strip_prefix("mcp__")
        .and_then(|rest| rest.split_once("__"))
    {
        if safe_name(server) && safe_name(tool) {
            return format!("Calling `{tool}` on `{server}`");
        }
        return "Calling a tool".to_owned();
    }
    match name {
        "Grep" | "Glob" | "LS" => "Searching the files".to_owned(),
        "WebFetch" | "WebSearch" | "web_search" => "Searching the web".to_owned(),
        "Task" | "Agent" => "Starting a subagent".to_owned(),
        "TodoWrite" | "update_plan" => "Updating its plan".to_owned(),
        _ => format!("Using {}", quoted(name, "a tool")),
    }
}

/// `name` in backticks when it is safe to show, else `instead`.
fn quoted(name: &str, instead: &str) -> String {
    match safe_name(name) {
        true => format!("`{name}`"),
        false => instead.to_owned(),
    }
}

/// Whether `name` holds only letters, digits, `.`, `_`, `-` and `/`, and at most `NAME` of them.
pub(super) fn safe_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= NAME
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '/'))
}

/// Whether `text` is one of the sentences `tool` writes, with names it may show. Another machine
/// keeps a `tool` sentence only then, since a runner of another release may write others.
pub(super) fn written(text: &str) -> bool {
    let fixed = [
        "Running a command",
        "Reading a file",
        "Editing a file",
        "Writing a file",
        "Calling a tool",
        "Using a tool",
        "Searching the files",
        "Searching the web",
        "Starting a subagent",
        "Updating its plan",
    ];
    if fixed.contains(&text) {
        return true;
    }
    let ticked = |rest: &str| {
        rest.strip_prefix('`')
            .and_then(|rest| rest.strip_suffix('`'))
            .filter(|name| !name.contains('`'))
            .map(str::to_owned)
    };
    if let Some(command) = text.strip_prefix("Running ").and_then(ticked) {
        let words: Vec<String> = command.split(' ').map(str::to_owned).collect();
        return words.len() <= 2 && running(&words) == text;
    }
    for verb in ["Reading ", "Editing ", "Writing ", "Using "] {
        if let Some(name) = text.strip_prefix(verb).and_then(ticked) {
            return safe_name(&name);
        }
    }
    text.strip_prefix("Calling ")
        .and_then(|rest| rest.split_once(" on "))
        .and_then(|(tool, server)| Some((ticked(tool)?, ticked(server)?)))
        .is_some_and(|(tool, server)| safe_name(&tool) && safe_name(&server))
}
