//! Which calls the irreversible step of a staged task records instead of running. Staging denies
//! by default: it lets through only the reads listed here, so a call it cannot read, a `gh`
//! subcommand it does not know or a git alias that pushes is recorded, never run.

use crate::guard::{
    Git, NAMED_TOOLS, SIGN_IN_TOOLS, TOOLS, commands, dry_run, gh_request, help, positional,
    takes_value,
};

/// The `gh` calls a staged run lets through: each the leading positional words of a read.
const GH_READS: &[&[&str]] = &[
    &["pr", "view"],
    &["pr", "list"],
    &["pr", "diff"],
    &["pr", "checks"],
    &["pr", "status"],
    &["issue", "view"],
    &["issue", "list"],
    &["issue", "status"],
    &["run", "view"],
    &["run", "list"],
    &["run", "watch"],
    &["repo", "view"],
    &["release", "view"],
    &["release", "list"],
    &["workflow", "view"],
    &["workflow", "list"],
    &["label", "list"],
    &["search"],
    &["status"],
    &["auth", "status"],
];

/// The git built-ins that send nothing to a remote. A built-in's name cannot be an alias.
const GIT_LOCAL: &[&str] = &[
    "add",
    "am",
    "annotate",
    "apply",
    "archive",
    "bisect",
    "blame",
    "branch",
    "bundle",
    "cat-file",
    "check-attr",
    "check-ignore",
    "checkout",
    "cherry",
    "cherry-pick",
    "clean",
    "clone",
    "commit",
    "commit-tree",
    "config",
    "count-objects",
    "describe",
    "diff",
    "diff-files",
    "diff-index",
    "diff-tree",
    "fetch",
    "for-each-ref",
    "format-patch",
    "fsck",
    "gc",
    "grep",
    "hash-object",
    "help",
    "init",
    "log",
    "ls-files",
    "ls-remote",
    "ls-tree",
    "maintenance",
    "merge",
    "merge-base",
    "merge-file",
    "merge-tree",
    "mktree",
    "mv",
    "name-rev",
    "notes",
    "prune",
    "pull",
    "range-diff",
    "read-tree",
    "rebase",
    "reflog",
    "remote",
    "repack",
    "rerere",
    "reset",
    "restore",
    "rev-list",
    "rev-parse",
    "revert",
    "rm",
    "shortlog",
    "show",
    "show-branch",
    "show-ref",
    "sparse-checkout",
    "stash",
    "status",
    "submodule",
    "switch",
    "symbolic-ref",
    "tag",
    "update-index",
    "update-ref",
    "var",
    "verify-commit",
    "verify-tag",
    "version",
    "whatchanged",
    "worktree",
    "write-tree",
];

/// The git subcommands that send to a remote or a mail server.
const GIT_SENDS: &[&str] = &["push", "send-email", "svn", "p4"];

/// How many aliases deep git resolution goes before the call counts as a write.
const ALIASES: usize = 4;

/// The MCP tool name prefixes of a read, for a tool no built-in guard names.
const MCP_READS: &[&str] = &["get_", "list_", "search_", "read_"];

/// Programs that send HTTP requests.
const HTTP: &[&str] = &["curl", "wget", "http", "https", "xh", "xhs"];

/// Every call in a tool call that the irreversible step of a staged task records instead of
/// running. `command` is a shell tool's command, and `git` runs git to read aliases.
pub fn writes(tool: &str, command: Option<&str>, git: Git) -> Vec<String> {
    if let Some(name) = tool.strip_prefix("mcp__") {
        return (!mcp_reads(name))
            .then(|| tool.to_owned())
            .into_iter()
            .collect();
    }
    let Some(command) = command else {
        return Vec::new();
    };
    commands(command)
        .into_iter()
        .filter(|words| writes_words(words, git))
        .map(|words| match words[0].strip_prefix('\0') {
            Some(note) => note.to_owned(),
            None => words.join(" "),
        })
        .collect()
}

/// Whether one simple command may write outside the machine.
fn writes_words(words: &[String], git: Git) -> bool {
    // The splitter's note for a script it could not read.
    if words[0].starts_with('\0') {
        return true;
    }
    if help(words) {
        return false;
    }
    match words[0].as_str() {
        "gh" => !gh_reads(words),
        "git" => git_sends(words, git, 0),
        program if HTTP.contains(&program) => http_sends(words),
        _ => false,
    }
}

/// Whether an MCP tool is a read: a tool of Priory's own server, or one whose name reads.
fn mcp_reads(name: &str) -> bool {
    let Some((server, short)) = name.rsplit_once("__") else {
        return false;
    };
    let named = TOOLS.contains(&short)
        || SIGN_IN_TOOLS.contains(&short)
        || NAMED_TOOLS.iter().any(|(names, _)| names.contains(&short));
    server == "priory" || !named && MCP_READS.iter().any(|prefix| short.starts_with(prefix))
}

/// Whether a `gh` call is a read on the list, or a `gh api` call that sends no write.
fn gh_reads(words: &[String]) -> bool {
    let positional = positional(words);
    if positional.is_empty() {
        return true;
    }
    if positional[0] == "api" {
        return match gh_request(words) {
            None => true,
            Some(request) => {
                request.endpoint == "graphql"
                    && !request.opaque
                    && words.iter().all(|word| !word.contains(['$', '`']))
                    && request
                        .fields
                        .iter()
                        .any(|field| field.starts_with("query="))
                    && request
                        .fields
                        .iter()
                        .all(|field| !field.contains("mutation"))
            }
        };
    }
    GH_READS.iter().any(|read| {
        positional.len() >= read.len() && read.iter().zip(&positional).all(|(a, b)| a == b)
    })
}

/// Whether a git call may send to a remote: a push, or a command git runs that Priory cannot read.
/// An alias is resolved first, and one Priory cannot resolve counts as sending.
fn git_sends(words: &[String], git: Git, depth: usize) -> bool {
    let mut dir = None;
    let mut args = words[1..].iter().enumerate();
    let (at, sub) = loop {
        let Some((at, arg)) = args.next() else {
            return false;
        };
        if arg == "-C" {
            dir = args.next().map(|(_, dir)| dir.as_str());
        } else if arg == "-c" || arg == "--config-env" {
            let setting = args.next().map_or("", |(_, setting)| setting.as_str());
            if setting.starts_with("alias.") {
                return true;
            }
        } else if arg.starts_with("--config-env=alias.") {
            return true;
        } else if takes_value("git", arg) {
            args.next();
        } else if !arg.starts_with('-') {
            break (at + 1, arg.as_str());
        }
    };
    let rest = &words[at + 1..];
    if GIT_SENDS.contains(&sub) {
        return !dry_run(rest);
    }
    if GIT_LOCAL.contains(&sub) {
        return match sub {
            "submodule" => rest.iter().any(|arg| arg == "foreach"),
            "rebase" => rest
                .iter()
                .any(|arg| arg == "-x" || arg.starts_with("--exec") || arg.starts_with("-x")),
            "bisect" => rest.first().is_some_and(|arg| arg == "run"),
            _ => false,
        };
    }
    if depth >= ALIASES {
        return true;
    }
    let key = format!("alias.{sub}");
    let Some(alias) = git(dir, &["config", "--get", &key]) else {
        // Not a built-in and not an alias: a `git-<sub>` program, which Priory cannot read.
        return true;
    };
    if alias.starts_with('!') || alias.contains(['"', '\'', '\\', '$', '`']) {
        return true;
    }
    let mut expanded: Vec<String> = words[..at].to_vec();
    expanded.extend(alias.split_whitespace().map(str::to_owned));
    expanded.extend(rest.iter().cloned());
    git_sends(&expanded, git, depth + 1)
}

/// Whether an HTTP call sends a body, a method other than GET or HEAD, or a file, to a host other
/// than this machine.
fn http_sends(words: &[String]) -> bool {
    let args = &words[1..];
    let urls: Vec<&str> = args
        .iter()
        .filter_map(|arg| arg.split_once("://").map(|(_, rest)| rest))
        .collect();
    let local = |rest: &str| LOCAL.iter().any(|host| rest.starts_with(host));
    if !urls.is_empty() && urls.iter().all(|rest| local(rest)) {
        return false;
    }
    match words[0].as_str() {
        "curl" => curl_sends(args),
        "wget" => wget_sends(args),
        _ => httpie_sends(args),
    }
}

/// Hosts on this machine, which a staged run may send to.
const LOCAL: &[&str] = &["localhost", "127.0.0.1", "[::1]"];

fn curl_sends(args: &[String]) -> bool {
    const DATA: &[&str] = &[
        "-d",
        "--data",
        "--data-raw",
        "--data-binary",
        "--data-ascii",
        "--data-urlencode",
        "--json",
        "-F",
        "--form",
        "--form-string",
        "-T",
        "--upload-file",
    ];
    let get = args.iter().any(|arg| arg == "-G" || arg == "--get");
    let mut sends = false;
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let (option, attached) = match arg.split_once('=') {
            Some((option, value)) if arg.starts_with("--") => (option, Some(value)),
            _ => (arg.as_str(), None),
        };
        if option == "-X" || option == "--request" {
            let method = attached.map(str::to_owned).or_else(|| args.next().cloned());
            if method.is_none_or(|method| !is_read(&method)) {
                return true;
            }
        } else if let Some(method) = arg.strip_prefix("-X").filter(|method| !method.is_empty()) {
            if !is_read(method) {
                return true;
            }
        } else if DATA.contains(&option)
            || ["-d", "-F", "-T"]
                .iter()
                .any(|short| arg.starts_with(short) && arg.len() > 2 && !arg.starts_with("--"))
        {
            sends = true;
        }
    }
    sends && !get
}

fn wget_sends(args: &[String]) -> bool {
    args.iter().any(|arg| {
        let option = arg
            .split_once('=')
            .map_or(arg.as_str(), |(option, _)| option);
        match option {
            "--post-data" | "--post-file" | "--body-data" | "--body-file" => true,
            "--method" => arg
                .split_once('=')
                .is_none_or(|(_, method)| !is_read(method)),
            _ => false,
        }
    })
}

/// HTTPie and xh: a method word, or a request item that sends data, as `a=b`, `a:=1` or `a@file`.
fn httpie_sends(args: &[String]) -> bool {
    let items: Vec<&String> = args.iter().filter(|arg| !arg.starts_with('-')).collect();
    if let Some(method) = items.first()
        && method.chars().all(|c| c.is_ascii_uppercase())
    {
        return !is_read(method);
    }
    let form = args
        .iter()
        .any(|arg| ["-f", "--form", "--raw", "--multipart"].contains(&arg.as_str()));
    form || items.iter().skip(1).any(|item| {
        !item.contains("==")
            && (item.contains(":=") || item.contains('=') || item.contains('@'))
            && !item.contains("://")
    })
}

fn is_read(method: &str) -> bool {
    method.eq_ignore_ascii_case("GET") || method.eq_ignore_ascii_case("HEAD")
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn no_git(_: Option<&str>, _: &[&str]) -> Option<String> {
        None
    }

    /// A repository whose config sets `alias.p = push`, `alias.st = status` and `alias.pp = p`.
    fn aliased(_: Option<&str>, args: &[&str]) -> Option<String> {
        match args {
            ["config", "--get", "alias.p"] => Some("push".to_owned()),
            ["config", "--get", "alias.pp"] => Some("p".to_owned()),
            ["config", "--get", "alias.st"] => Some("status -sb".to_owned()),
            ["config", "--get", "alias.sh"] => Some("!git push".to_owned()),
            _ => None,
        }
    }

    fn bash(command: &str, git: Git) -> Vec<String> {
        writes("Bash", Some(command), git)
    }

    #[test]
    fn a_git_alias_that_pushes_is_recorded() {
        for command in [
            "git p origin feature",
            "git pp",
            "git sh",
            "git -c alias.q=push q origin feature",
            "git --config-env=alias.q=PUSH q",
            "git unknown-subcommand",
            "git submodule foreach 'git push'",
            "git rebase -x 'git push' main",
        ] {
            assert_eq!(bash(command, &aliased).len(), 1, "{command}");
        }
        assert_eq!(bash("git st", &aliased), Vec::<String>::new());
        assert_eq!(
            bash("git push origin feature", &no_git),
            ["git push origin feature"]
        );
        assert!(bash("git push --dry-run origin feature", &no_git).is_empty());
    }

    #[test]
    fn an_http_write_to_github_is_recorded() {
        for command in [
            r#"curl -X POST https://api.github.com/repos/o/r/issues -d '{"title":"x"}'"#,
            r#"curl -XPATCH https://api.github.com/repos/o/r/pulls/1"#,
            "curl --request=DELETE https://api.github.com/repos/o/r/labels/x",
            "curl -d x=1 https://api.github.com/repos/o/r/issues",
            "curl --json '{}' https://example.com/hook",
            "curl -T notes.txt https://uploads.github.com/x",
            "wget --post-data=x https://api.github.com/repos/o/r/issues",
            "wget --method=PUT https://api.github.com/x",
            "http POST api.github.com/repos/o/r/issues title=x",
            "xh api.github.com/repos/o/r/issues title=x",
        ] {
            assert_eq!(bash(command, &no_git).len(), 1, "{command}");
        }
    }

    #[test]
    fn a_gh_write_or_unknown_subcommand_is_recorded() {
        for command in [
            "gh pr review 12 --comment --body hi",
            "gh pr review 12 --request-changes --body hi",
            "gh pr close 12",
            "gh pr edit 12 --add-label x",
            "gh issue create --title T --body B",
            "gh issue close 3",
            "gh issue edit 3 --add-label bug",
            "gh label create bug",
            "gh release create v1",
            "gh workflow run ci.yml",
            "gh repo delete o/r --yes",
            "gh some-alias 12",
            "gh api -X POST repos/o/r/issues -f title=x",
            "gh api graphql -f query='mutation { x }'",
            "env FOO=1 gh issue create --title T",
            "bash -c 'gh issue close 3'",
        ] {
            assert_eq!(bash(command, &no_git).len(), 1, "{command}");
        }
    }

    #[test]
    fn an_mcp_write_off_the_lists_is_recorded() {
        for tool in [
            "mcp__github__add_labels",
            "mcp__github__create_branch",
            "mcp__github__create_repository",
            "mcp__github__create_pull_request",
            "mcp__github__add_pull_request_review_comment",
            "mcp__slack__post",
        ] {
            assert_eq!(writes(tool, None, &no_git), [tool], "{tool}");
        }
    }

    #[test]
    fn the_read_list_passes() {
        for command in [
            "gh pr view 12",
            "gh pr view 12 --comments",
            "gh pr diff 12",
            "gh pr checks 12 --watch",
            "gh pr list --state open",
            "gh issue view 3",
            "gh run view 9 --log-failed",
            "gh api repos/o/r/pulls/1",
            "gh api -X GET search/issues -f q=x",
            "gh api graphql -f query='query { viewer { login } }'",
            "gh --version",
            "gh pr create --help",
            "git status",
            "git fetch origin",
            "git log --oneline -3",
            "git -C sub commit -m x",
            "git -c user.name=x commit -m x",
            "curl -s https://api.github.com/repos/o/r",
            "curl -G -d q=x https://api.github.com/search",
            "curl -X POST http://localhost:8080/run",
            "wget https://example.com/file",
            "cargo test --lib foo",
            "http api.github.com/repos/o/r",
        ] {
            assert_eq!(bash(command, &aliased), Vec::<String>::new(), "{command}");
        }
        for tool in [
            "mcp__github__get_pull_request",
            "mcp__github__list_issues",
            "mcp__github__search_code",
            "mcp__priory__result",
        ] {
            assert!(writes(tool, None, &no_git).is_empty(), "{tool}");
        }
    }

    #[test]
    fn a_tool_with_no_command_records_nothing() {
        assert!(writes("Read", None, &no_git).is_empty());
    }

    proptest! {
        #[test]
        fn writes_never_panics(command in ".{0,200}", tool in "[a-z_]{0,20}") {
            let _ = writes("Bash", Some(&command), &aliased);
            let _ = writes(&format!("mcp__{tool}"), None, &aliased);
        }

        #[test]
        fn mutated_git_and_gh_calls_never_panic(
            program in prop::sample::select(vec!["git", "gh", "curl", "wget", "http"]),
            args in prop::collection::vec("[-a-zA-Z=.:/@ ]{0,12}", 0..8),
        ) {
            let command = format!("{program} {}", args.join(" "));
            let _ = writes("Bash", Some(&command), &aliased);
        }
    }
}
