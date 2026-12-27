//! Priory's own words for a tool call: a fixed template that names the program and its subcommand,
//! a file or a tool, and never a command's arguments.

use priory_factory::guard;
use priory_runtime::transcript::Act;
use std::path::Path;

/// The programs whose second word is a subcommand worth naming, such as `cargo test`.
const SUBCOMMANDS: &[&str] = &[
    "cargo", "git", "gh", "pnpm", "npm", "corepack", "yarn", "docker", "go", "priory", "make",
    "just", "kubectl", "nix", "uv",
];
/// Commands that only set up the shell, so the call names the one after them.
const SET_UP: &[&str] = &[
    "cd", "pushd", "popd", "export", "unset", "set", "source", ".", "true", ":", "local", "declare",
];

/// The sentence for `act`, a tool call of a run in `worktree`, or None for a message.
pub(super) fn tool(act: &Act, worktree: Option<&Path>) -> Option<String> {
    Some(match act {
        Act::Shell(command) => format!("Running {}", program(command)),
        Act::File(verb, path) => {
            let verb = match *verb {
                "read" => "Reading",
                "write" => "Writing",
                _ => "Editing",
            };
            format!("{verb} `{}`", file(path, worktree))
        }
        Act::Tool(name) => named(name),
        Act::Message(_) => return None,
    })
}

/// The program of the first command of `script` that does more than set up the shell, with its
/// subcommand when the program is one of `SUBCOMMANDS`, in backticks; "a command" when none reads
/// as a plain name.
fn program(script: &str) -> String {
    let words = guard::commands(script)
        .into_iter()
        .find(|words| !words[0].starts_with('\0') && !SET_UP.contains(&words[0].as_str()));
    let Some(words) = words.filter(|words| plain(&words[0], 32)) else {
        return "a command".to_owned();
    };
    let sub = words.get(1).filter(|sub| {
        SUBCOMMANDS.contains(&words[0].as_str())
            && sub.len() <= 24
            && sub.starts_with(|c: char| c.is_ascii_lowercase())
            && sub.chars().all(|c| c.is_ascii_lowercase() || c == '-')
    });
    match sub {
        Some(sub) => format!("`{} {sub}`", words[0]),
        None => format!("`{}`", words[0]),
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
        None => path.file_name().map_or_else(
            || "a file".to_owned(),
            |name| name.to_string_lossy().into_owned(),
        ),
    }
}

/// A tool by its name: an MCP tool as its tool and server.
fn named(name: &str) -> String {
    if let Some((server, tool)) = name
        .strip_prefix("mcp__")
        .and_then(|rest| rest.split_once("__"))
    {
        if plain(server, 40) && plain(tool, 40) {
            return format!("Calling `{tool}` on `{server}`");
        }
        return "Calling a tool".to_owned();
    }
    match name {
        "Grep" | "Glob" | "LS" => "Searching the files".to_owned(),
        "WebFetch" | "WebSearch" | "web_search" => "Searching the web".to_owned(),
        "Task" | "Agent" => "Starting a subagent".to_owned(),
        "TodoWrite" | "update_plan" => "Updating its plan".to_owned(),
        _ if plain(name, 40) => format!("Using `{name}`"),
        _ => "Using a tool".to_owned(),
    }
}

/// Whether `word` is a plain name of at most `longest` bytes: letters, digits, `.`, `_`, `+` and
/// `-`, starting with a letter or digit.
fn plain(word: &str, longest: usize) -> bool {
    !word.is_empty()
        && word.len() <= longest
        && word.starts_with(|c: char| c.is_ascii_alphanumeric())
        && word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '+' | '-'))
}
