//! The host side of a cloud run: what reaches GitHub before `claude --cloud`, the isolated clone it
//! runs in, and the commit its session pushes. Nothing here moves a commit it did not check.

use crate::runtime::{
    ClaudeCode, Found, Harness, NESTED, as_one, changes, command_timeout, descends, fatal_line,
    fed_soon, fed_within, fill_partial, git, has_session, kill, new_session, one_line, run, soon,
    stays_partial, tmux, tmux_socket, tmux_socket_fits, typable,
};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime};

/// How long the `git ls-remote` of a poll may take.
const POLL_TIMEOUT: Duration = Duration::from_secs(15);

/// Why a start gave no session id.
pub enum NotStarted {
    /// No session exists.
    Refused(String),
    /// No session exists, and a person must act before one may.
    Denied(String),
    /// A session may exist, so a second start could double it.
    Uncertain(String),
}

impl From<String> for NotStarted {
    fn from(reason: String) -> Self {
        NotStarted::Refused(reason)
    }
}

/// A cloud session that started.
pub struct Started {
    pub id: String,
    /// The line that says the CLI uploaded the clone, where GitHub gave the session no access.
    pub upload: Option<String>,
}

/// What a start needs: the task's branch at `head`, which the session starts from.
pub struct Start {
    pub tmux: String,
    pub home: PathBuf,
    pub repo: String,
    pub worktree: PathBuf,
    pub branch: String,
    pub head: String,
    /// The session's first message. It reaches the CLI on stdin, never its arguments, which another
    /// user of the machine can read.
    pub prompt: String,
    /// The task's cloud session a feedback round reuses: the prompt goes to it, and no session
    /// starts.
    pub session: Option<String>,
    /// The environment of each `claude -p --cloud` call that sends the session a message.
    pub env: crate::script::Env,
    /// The other Claude account a new session starts on: none for the main account.
    pub account: Option<Account>,
}

/// A Claude account other than the main one, with its own cloud environment.
pub struct Account {
    /// Its config folder, set as `CLAUDE_CONFIG_DIR`.
    pub dir: PathBuf,
    /// The `env_` id of its cloud environment. Its `settings.json` may be a link to the main
    /// account's, so the create names this one with `--settings`, which outranks that file.
    pub environment: String,
}

/// The folder `claude --cloud` runs in for `repo`: a clone of one branch, made anew per start.
pub fn folder(home: &Path, repo: &str) -> PathBuf {
    home.join("cloud").join(repo)
}

/// The commit `branch` is at, or why `worktree` is not on it with nothing uncommitted. Its git
/// commands share one `loop_timeout`.
pub fn clean_head(worktree: &Path, branch: &str) -> Result<String, String> {
    as_one(|| clean_head_now(worktree, branch))
}

fn clean_head_now(worktree: &Path, branch: &str) -> Result<String, String> {
    let on = soon(git(worktree).args(["branch", "--show-current"]))?;
    let on = on.trim();
    if on != branch {
        return Err(format!(
            "{} is on {}, not on {branch}",
            worktree.display(),
            if on.is_empty() { "no branch" } else { on }
        ));
    }
    let changed = changes(&soon(git(worktree).args([
        "status",
        "--porcelain=v1",
        "--untracked-files=all",
    ]))?);
    if !changed.is_empty() {
        return Err(format!(
            "{} has {changed}, which a cloud session would not see. Commit, ignore or remove them",
            worktree.display()
        ));
    }
    let commit = format!("refs/heads/{branch}^{{commit}}");
    soon(git(worktree).args(["rev-parse", "--verify", &commit])).map(|head| head.trim().to_owned())
}

/// Whether `at` holds a commit of the local branch `parent`, or of one of the commits `started` the
/// task started from, that no branch of `origin` has, as Priory's clone last saw `origin`. The
/// branch may have lost such a commit to an amend, or be gone. Its git commands share one
/// `loop_timeout`.
pub fn holds_unpushed(
    worktree: &Path,
    at: &str,
    parent: &str,
    started: &[String],
) -> Result<bool, String> {
    as_one(|| holds_unpushed_now(worktree, at, parent, started))
}

fn holds_unpushed_now(
    worktree: &Path,
    at: &str,
    parent: &str,
    started: &[String],
) -> Result<bool, String> {
    let mut asked = format!("refs/heads/{parent}\n");
    for commit in started {
        asked.push_str(commit);
        asked.push('\n');
    }
    let mut check = git(worktree);
    check.args(["cat-file", "--batch-check=%(objectname)"]);
    let found = fed_soon(&mut check, asked.into_bytes())?;
    // A commit the clone no longer has is not below `at`.
    for tip in found.lines().filter(|line| !line.ends_with(" missing")) {
        let shared = soon(git(worktree).args(["merge-base", at, tip]))?;
        let listed = ["rev-list", "--max-count=1", shared.trim()];
        let unpushed = soon(
            git(worktree)
                .args(listed)
                .args(["--not", "--remotes=origin"]),
        )?;
        if !unpushed.trim().is_empty() {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Pushes the task's branch, then runs `claude --cloud` in an isolated clone of that branch alone.
/// The CLI uploads the whole clone it runs in when the Claude GitHub App is not on the repository,
/// and a Priory worktree shares its clone with every other task. `live` is read right before the push
/// and right before the CLI runs: a run that ended starts nothing.
pub fn start(
    start: &Start,
    live: impl Fn() -> Result<bool, String>,
) -> Result<Started, NotStarted> {
    let goes_on = || match live()? {
        true => Ok(()),
        false => Err("its run ended during the start".to_owned()),
    };
    let target = format!("{}:refs/heads/{}", start.head, start.branch);
    // A person's git settings may add tags or submodules, which nobody screened.
    let pushed = [
        "push",
        "--quiet",
        "--no-follow-tags",
        "--no-recurse-submodules",
        "origin",
        &target,
    ];
    remote_if(&start.worktree, &pushed, command_timeout(), goes_on)?;
    let found = remote_head(&start.worktree, &start.branch, command_timeout())?;
    if found.as_deref() != Some(&start.head) {
        return Err(NotStarted::Refused(format!(
            "origin has {} at {}, not at {}",
            start.branch,
            found.as_deref().unwrap_or("no commit"),
            start.head
        )));
    }
    if let Some(session) = &start.session {
        goes_on().map_err(NotStarted::Refused)?;
        wake(session, &start.prompt, &start.env).map_err(|error| {
            NotStarted::Uncertain(format!(
                "cloud session {session} may not have its message: {error}"
            ))
        })?;
        return Ok(Started {
            id: session.clone(),
            upload: None,
        });
    }
    let dir = folder(&start.home, &start.repo);
    let started = isolate(start, &dir)
        .map_err(NotStarted::Refused)
        .and_then(|()| create(start, &dir, goes_on));
    let _ = fs::remove_dir_all(&dir);
    let started = started?;
    // A run cancelled while the CLI ran gets no prompt.
    goes_on()
        .and_then(|()| wake(&started.id, &start.prompt, &start.env))
        .map_err(|error| {
            NotStarted::Uncertain(format!(
                "cloud session {} started, but its prompt was not sent: {error}",
                started.id
            ))
        })?;
    Ok(started)
}

/// Removes the MCP server files with run grant tokens and the prompt files an older Priory left
/// under `home`: `claude --cloud` never passed `--mcp-config` on to the session. No start runs
/// while the daemon starts.
pub fn sweep_servers(home: &Path) {
    let Ok(entries) = fs::read_dir(home.join("prompts")) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with("priory-cloud-") {
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// Sends cloud session `session` the message `text` on the stdin of `claude -p --cloud SESSION`,
/// which starts its next turn. The text loses its control characters, as a prompt typed to a local
/// run does.
pub fn wake(session: &str, text: &str, env: &crate::script::Env) -> Result<(), String> {
    let mut command = wake_command(session, env);
    let output = fed_within(&mut command, Some(typable(text).into()), command_timeout())
        .map_err(|error| format!("claude -p --cloud: {error}"))?
        .ok_or_else(|| {
            format!(
                "claude -p --cloud did not exit within {}s",
                command_timeout().as_secs()
            )
        })?;
    match output.status.success() {
        true => Ok(()),
        false => Err(format!(
            "claude -p --cloud: {}",
            one_line(&String::from_utf8_lossy(&output.stderr))
        )),
    }
}

fn wake_command(session: &str, env: &crate::script::Env) -> crate::script::Prepared {
    let mut command = crate::runtime::headless_claude(env);
    command.args(["-p", "--cloud", session]);
    command
}

pub(crate) fn isolate(start: &Start, dir: &Path) -> Result<(), String> {
    let failed = |error: std::io::Error| format!("{}: {error}", dir.display());
    if dir.exists() {
        fs::remove_dir_all(dir).map_err(failed)?;
    }
    fs::create_dir_all(dir.parent().expect("the folder has a parent")).map_err(failed)?;
    let clone = start.home.join("repos").join(&start.repo);
    let filled = fill_partial(&clone, &start.head);
    // `--no-local` copies only what the branch reaches, never the clone's other objects.
    let mut cloning = git(&start.home);
    cloning
        .args(["clone", "--quiet", "--no-checkout", "--no-local"])
        .args(["--no-tags", "--single-branch", "--template=", "--branch"])
        .arg(&start.branch)
        .arg(&clone)
        .arg(dir);
    let cloned = fed_within(&mut cloning, None, command_timeout())
        .map_err(|error| format!("git clone: {error}"))?
        .ok_or_else(|| {
            format!(
                "git clone did not exit within {}s",
                command_timeout().as_secs()
            )
        })?;
    if !cloned.status.success() {
        let failed = format!(
            "git clone: {}",
            fatal_line(&String::from_utf8_lossy(&cloned.stderr))
        );
        return Err(stays_partial(&failed, filled));
    }
    let url = format!("https://github.com/{}.git", start.repo);
    run(git(dir).args(["remote", "set-url", "origin", &url]))?;
    let tracking = format!("refs/remotes/origin/{}", start.branch);
    run(git(dir).args(["update-ref", &tracking, &start.head]))?;
    run(git(dir).args(["reset", "--quiet", "--hard", &start.head]))?;
    Ok(())
}

/// The first message `claude --cloud` gets as an argument: no task text, since argv is public on
/// the machine. The prompt follows as the session's next message.
fn description(start: &Start) -> String {
    format!(
        "Priory run {}. Do nothing and end your turn; your task comes in the next message.",
        start.tmux
    )
}

/// Runs `claude --cloud DESCRIPTION` in `dir` inside a detached tmux session, since the CLI creates
/// a cloud session only in a terminal, and waits up to the command timeout for it to exit.
fn create(
    start: &Start,
    dir: &Path,
    goes_on: impl Fn() -> Result<(), String>,
) -> Result<Started, NotStarted> {
    tmux_socket_fits(&tmux_socket())?;
    let name = start.tmux.as_str();
    let since = crate::clock::system().duration_since(SystemTime::UNIX_EPOCH);
    let mark = format!("{EXIT}{:x}=", since.unwrap_or_default().as_nanos());
    let mut new = launch(start, dir, &mark);
    let late = || NotStarted::Uncertain("tmux did not start claude --cloud in time".into());
    goes_on()?;
    let opened = fed_within(&mut new, None, command_timeout())
        .map_err(|error| format!("tmux new-session: {error}"))?
        .ok_or_else(|| {
            kill(name);
            late()
        })?;
    if !opened.status.success() {
        return Err(NotStarted::Refused(format!(
            "tmux new-session: {}",
            one_line(&String::from_utf8_lossy(&opened.stderr))
        )));
    }
    let deadline = crate::clock::stopwatch() + command_timeout();
    loop {
        let screen = run(tmux()
            .args(["capture-pane", "-p", "-J", "-S", "-", "-t"])
            .arg(format!("={name}:")))
        .unwrap_or_default();
        let printed = unechoed(&screen, &description(start));
        if let Some(code) = printed.iter().find_map(|line| line.strip_prefix(&*mark)) {
            kill(name);
            let said: Vec<_> = printed
                .iter()
                .copied()
                .filter(|line| !line.starts_with(&*mark))
                .collect();
            return read(code, &said.join("\n"));
        }
        if ClaudeCode.asks_trust(&printed.join("\n")) {
            kill(name);
            return Err(NotStarted::Refused(format!(
                "claude --cloud asked whether to trust {}; Priory never answers it. Set trust_worktrees = true in factory.toml, or trust the folder by hand",
                dir.display()
            )));
        }
        // A check that got no answer says nothing, so the deadline below still kills the session.
        if has_session(name) == Found::Gone {
            return Err(NotStarted::Uncertain(
                "claude --cloud was killed before it exited".into(),
            ));
        }
        if crate::clock::stopwatch() >= deadline {
            kill(name);
            return Err(NotStarted::Uncertain(format!(
                "claude --cloud did not exit within {}s",
                command_timeout().as_secs()
            )));
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

const EXIT: &str = "priory-cloud-exit-";

/// The tmux command that runs `claude --cloud` in `dir` and then prints `mark`, on the start's
/// account. It passes no MCP server: the session loads the repository's `.mcp.json`, and nothing
/// else from this machine.
fn launch(start: &Start, dir: &Path, mark: &str) -> Command {
    let upload = ["CCR_FORCE_BUNDLE", "CCR_ENABLE_BUNDLE"];
    let mut new = new_session();
    new.args(["-d", "-x", "200", "-y", "50", "-s", &start.tmux])
        .arg("-c")
        .arg(dir)
        .args(["--", "sh", "-c", SCRIPT, mark, "env"])
        .args(
            NESTED
                .iter()
                .chain(&upload)
                .flat_map(|variable| ["-u", variable]),
        );
    if let Some(account) = &start.account {
        new.arg(format!("CLAUDE_CONFIG_DIR={}", account.dir.display()));
    }
    new.arg("claude");
    if let Some(account) = &start.account {
        let settings = serde_json::json!({"remote": {"defaultEnvironmentId": account.environment}});
        new.arg("--settings").arg(settings.to_string());
    }
    new.arg("--cloud").arg(description(start));
    new
}

/// Runs the CLI, then prints the mark `$0` and its exit code and stays, so the pane still shows
/// what it printed.
const SCRIPT: &str = r#"m=$0; "$@"; echo "$m$?"; exec sleep 600"#;

/// The lines of `screen` the CLI printed itself, without those that echo a part of `prompt`.
fn unechoed<'s>(screen: &'s str, prompt: &str) -> Vec<&'s str> {
    screen
        .lines()
        .map(str::trim)
        .filter(|line| {
            let text = line.trim_start_matches(|c: char| !c.is_alphanumeric());
            !line.is_empty() && (text.is_empty() || !prompt.contains(text))
        })
        .collect()
}

/// What Claude Code 2.1.331 prints when it made no session. Any other error may come after it asked
/// for one, so it counts as uncertain.
const REFUSALS: [&str; 14] = [
    "Not logged in",
    "Please run /login",
    "Cloud sessions require a claude.ai login",
    "Cloud sessions need a claude.ai login",
    "Cloud sessions need a sign-in with a Claude account",
    "Cloud sessions aren't available with this API provider",
    "Cloud sessions are only available on the first-party Anthropic API provider",
    "Cloud sessions are disabled by your organization's policy",
    "cloud sessions are unavailable",
    "Cloud sessions are unavailable",
    "--cloud requires",
    "no cloud session was started",
    "Cancelled before a cloud session was created",
    "Could not create a cloud environment",
];

/// What a `claude --cloud` that exited with `code` and `printed` started.
fn read(code: &str, printed: &str) -> Result<Started, NotStarted> {
    let id = session(printed);
    let said = one_line(printed);
    if code != "0" {
        let reason = format!("claude --cloud exited {code}: {said}");
        // 128 and up is a signal, which may land after the request went out.
        let refused = id.is_none()
            && !printed.contains("may still exist")
            && own_lines(printed).any(|line| REFUSALS.iter().any(|text| line.contains(text)))
            && code.parse::<u32>().is_ok_and(|code| code < 128);
        return Err(if refused {
            NotStarted::Refused(reason)
        } else {
            NotStarted::Uncertain(reason)
        });
    }
    let Some(id) = id else {
        return Err(NotStarted::Uncertain(format!(
            "claude --cloud printed no session id: {said}"
        )));
    };
    let line = |marks: &[&str]| {
        own_lines(printed)
            .find(|line| marks.iter().any(|mark| line.contains(mark)))
            .map(str::to_owned)
    };
    if let Some(elsewhere) = line(&["is not on GitHub", "starts empty", "session starts from"]) {
        return Err(NotStarted::Uncertain(format!(
            "session https://claude.ai/code/{id} did not start from the task's branch: {elsewhere}"
        )));
    }
    let upload = line(&[
        "Uploading your working tree",
        "Uploaded your working tree",
        "Uploading this repository",
        "Uploaded this repository",
        "Packaging this repository",
        "Packaged this repository",
        "Left on this machine",
        "Left out of this upload",
    ]);
    Ok(Started { id, upload })
}

/// The lines of `printed` that hold no text of the session's title.
fn own_lines(printed: &str) -> impl Iterator<Item = &str> {
    printed
        .lines()
        .map(str::trim)
        .filter(|line| !line.contains("Created cloud session:"))
}

/// The `session_<id>` in the `View:` URL or the `Resume with:` line of `printed`, after the last
/// line that says the CLI created a session, when one does.
pub fn session(printed: &str) -> Option<String> {
    let printed = match printed.rfind("Created cloud session:") {
        Some(at) => &printed[at..],
        None => printed,
    };
    own_lines(printed).find_map(|line| {
        let rest = match line.split_once("https://claude.ai/code/session_") {
            Some((_, rest)) => rest,
            None => line.strip_prefix("Resume with:")?.split_once("session_")?.1,
        };
        let id: String = rest
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
            .collect();
        (!id.is_empty()).then(|| format!("session_{id}"))
    })
}

/// Runs git against `origin` in `dir`, where nothing may prompt: the daemon has no terminal.
fn remote(dir: &Path, args: &[&str], timeout: Duration) -> Result<String, String> {
    remote_if(dir, args, timeout, || Ok(()))
}

/// As `remote`, unless `goes_on` refuses right before git runs.
fn remote_if(
    dir: &Path,
    args: &[&str],
    timeout: Duration,
    goes_on: impl Fn() -> Result<(), String>,
) -> Result<String, String> {
    let ssh = std::env::var("GIT_SSH_COMMAND")
        .ok()
        .or_else(|| {
            run(Command::new("git").args(["config", "--global", "core.sshCommand"]))
                .ok()
                .map(|set| set.trim().to_owned())
        })
        .filter(|set| !set.is_empty())
        .unwrap_or_else(|| "ssh".into());
    let mut command = git(dir);
    command
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_SSH_COMMAND", format!("{ssh} -oBatchMode=yes"))
        .args(args);
    let said = format!("git {}", args.join(" "));
    goes_on()?;
    let output = fed_within(&mut command, None, timeout)
        .map_err(|error| format!("{said}: {error}"))?
        .ok_or_else(|| format!("{said}: timed out after {}s", timeout.as_secs()))?;
    if !output.status.success() {
        return Err(format!(
            "{said}: {}",
            one_line(&String::from_utf8_lossy(&output.stderr))
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// The commit `branch` points at on the worktree's `origin`, or none while it is not there.
fn remote_head(worktree: &Path, branch: &str, timeout: Duration) -> Result<Option<String>, String> {
    let name = format!("refs/heads/{branch}");
    let listed = remote(worktree, &["ls-remote", "origin", &name], timeout)?;
    Ok(listed.split_whitespace().next().map(str::to_owned))
}

/// Whether the `origin` of `repo`'s clone has the task's `branch`. It reads the clone: a sweep may
/// move the worktree of a task that ended.
pub fn on_origin(home: &Path, repo: &str, branch: &str) -> Result<bool, String> {
    let clone = home.join("repos").join(repo);
    remote_head(&clone, branch, POLL_TIMEOUT).map(|head| head.is_some())
}

/// The commit `branch` has on `origin`, fetched by that SHA, or none while it is not there.
pub fn poll(worktree: &Path, branch: &str) -> Result<Option<String>, String> {
    let Some(commit) = remote_head(worktree, branch, POLL_TIMEOUT)? else {
        return Ok(None);
    };
    let fetch = [
        "fetch",
        "--quiet",
        "--no-tags",
        "--no-write-fetch-head",
        "--no-recurse-submodules",
        "origin",
        &commit,
    ];
    remote(worktree, &fetch, command_timeout())?;
    Ok(Some(commit))
}

/// Each `claude/` branch on `origin`, with its tip, but those at `head`. A name with a control
/// character or a backtick is left out, since a summary shows it as code.
pub fn claude_branches(worktree: &Path, head: &str) -> Result<Vec<(String, String)>, String> {
    let listed = remote(
        worktree,
        &["ls-remote", "origin", "refs/heads/claude/*"],
        POLL_TIMEOUT,
    )?;
    Ok(listed
        .lines()
        .filter_map(|line| line.split_once('\t'))
        .filter_map(|(tip, name)| Some((name.strip_prefix("refs/heads/")?, tip)))
        .filter(|(name, tip)| {
            name.starts_with("claude/")
                && !name.contains(|c: char| c.is_control() || c == '`')
                && tip.len() >= 40
                && tip.bytes().all(|b| b.is_ascii_hexdigit())
                && *tip != head
        })
        .map(|(name, tip)| (name.to_owned(), tip.to_owned()))
        .collect())
}

/// Fetches each of `tips` the clone lacks, in one fetch, or one at a time when that one fails.
/// Says each tip it could not fetch, and why, so one bad tip stops no other.
pub fn fetch_tips(worktree: &Path, tips: &[&str]) -> Result<Vec<(String, String)>, String> {
    let missing = absent(worktree, tips)?;
    let fetch = |tips: &[&str]| {
        let mut fetch = vec![
            "fetch",
            "--quiet",
            "--no-tags",
            "--no-write-fetch-head",
            "--no-recurse-submodules",
            "origin",
        ];
        fetch.extend(tips);
        remote(worktree, &fetch, command_timeout())
    };
    if missing.is_empty() || fetch(&missing).is_ok() {
        return Ok(Vec::new());
    }
    Ok(missing
        .iter()
        .filter_map(|tip| fetch(&[tip]).err().map(|error| (tip.to_string(), error)))
        .collect())
}

/// Whether a commit of `tip` that `head` lacks carries the trailer `Priory-Run: <token>`.
pub fn carries(worktree: &Path, head: &str, tip: &str, token: &str) -> Result<bool, String> {
    let format = format!("--format=%(trailers:key={RUN},valueonly,separator=%x20)");
    let mut log = git(worktree);
    log.args(["log", &format, tip, &format!("^{head}"), "--"]);
    Ok(run(&mut log)?
        .split_whitespace()
        .any(|value| value == token))
}

/// Whether commit `commit` is `head` or descends from it, in the repository of `worktree`.
pub fn descends_from(worktree: &Path, head: &str, commit: &str) -> Result<bool, String> {
    descends(worktree, head, commit)
}

/// Which of `commits` the repository of `worktree` lacks.
fn absent<'a>(worktree: &Path, commits: &[&'a str]) -> Result<Vec<&'a str>, String> {
    let input = commits
        .iter()
        .map(|commit| format!("{commit}\n"))
        .collect::<String>();
    let mut check = git(worktree);
    check.args(["cat-file", "--batch-check=%(objectname)"]);
    let output = fed_within(&mut check, Some(input.into_bytes()), command_timeout())
        .map_err(|error| format!("git cat-file: {error}"))?
        .ok_or_else(|| "git cat-file: timed out".to_owned())?;
    let said = String::from_utf8_lossy(&output.stdout);
    Ok(commits
        .iter()
        .copied()
        .filter(|commit| said.lines().any(|line| line == format!("{commit} missing")))
        .collect())
}

/// What a sweep of a task's cloud branches did: the branches it deleted, and those it kept with
/// why.
pub struct Swept {
    pub deleted: Vec<String>,
    pub kept: Vec<(String, String)>,
}

/// Deletes each branch on `origin` among `names` whose tip `base` on `origin` holds. Each delete
/// holds only while the branch is still at that tip, so a push made meanwhile keeps it. The caller
/// makes sure no live run pushes to such a branch.
pub fn sweep(worktree: &Path, names: &[String], base: &str) -> Result<Swept, String> {
    let mut swept = Swept {
        deleted: Vec::new(),
        kept: Vec::new(),
    };
    // With no pattern, `ls-remote` lists every ref.
    if names.is_empty() {
        return Ok(swept);
    }
    let patterns: Vec<String> = names
        .iter()
        .map(|name| format!("refs/heads/{name}"))
        .collect();
    let mut listing = vec!["ls-remote", "origin"];
    listing.extend(patterns.iter().map(String::as_str));
    let listed = remote(worktree, &listing, POLL_TIMEOUT)?;
    let branches: Vec<(&str, &str)> = listed
        .lines()
        .filter_map(|line| line.split_once('\t'))
        .filter_map(|(tip, name)| Some((name.strip_prefix("refs/heads/")?, tip)))
        .filter(|(name, _)| names.iter().any(|named| named == name))
        .collect();
    if branches.is_empty() {
        return Ok(swept);
    }
    let Some(held) = remote_head(worktree, base, POLL_TIMEOUT)? else {
        swept.kept = branches
            .iter()
            .map(|(name, _)| (name.to_string(), format!("origin has no {base}")))
            .collect();
        return Ok(swept);
    };
    let mut fetch = vec![
        "fetch",
        "--quiet",
        "--no-tags",
        "--no-write-fetch-head",
        "--no-recurse-submodules",
        "origin",
        &held,
    ];
    fetch.extend(branches.iter().map(|(_, tip)| *tip));
    remote(worktree, &fetch, command_timeout())?;
    for (name, tip) in branches {
        let kept = match descends(worktree, tip, &held) {
            Ok(true) => {
                let lease = format!("--force-with-lease=refs/heads/{name}:{tip}");
                let gone = format!(":refs/heads/{name}");
                let pushed = ["push", "--quiet", &lease, "origin", &gone];
                remote(worktree, &pushed, command_timeout()).err()
            }
            Ok(false) => Some(format!("it holds work that {base} on origin does not")),
            Err(error) => Some(error),
        };
        match kept {
            None => swept.deleted.push(name.to_owned()),
            Some(why) => swept.kept.push((name.to_owned(), why)),
        }
    }
    Ok(swept)
}

/// The trailer that names the run a pushed commit belongs to.
pub const RUN: &str = "Priory-Run";

/// The trailer that marks a session's last commit, and its value.
pub const DONE: &str = "Priory-Result";
const DONE_VALUE: &str = "pushed";

/// A commit a cloud session pushed: its full SHA, subject, body, and whether it carries the
/// trailer that says the session is done.
pub struct Pushed {
    pub commit: String,
    pub subject: String,
    pub body: String,
    pub done: bool,
}

/// Why a pushed commit was not taken. Either way nothing moved.
pub enum NotTaken {
    /// The worktree cannot take it now; a person can change that.
    Later(String),
    Never(String),
}

/// Moves the worktree's own `branch` from `base`, where the session started, forward to the
/// fetched `commit`, unless `live` says just before that the run ended. A push of `base` itself is
/// no work yet.
pub fn adopt(
    worktree: &Path,
    branch: &str,
    base: &str,
    commit: &str,
    live: impl Fn() -> Result<bool, String>,
) -> Result<Option<Pushed>, NotTaken> {
    if commit == base {
        return Ok(None);
    }
    if !descends(worktree, base, commit).map_err(NotTaken::Later)? {
        return Err(NotTaken::Never(format!(
            "{commit} does not descend from {base}, where the session started"
        )));
    }
    let at = clean_head(worktree, branch).map_err(NotTaken::Later)?;
    if !live().map_err(NotTaken::Later)? {
        return Ok(None);
    }
    // A daemon that stopped after the merge finds the branch at `commit` already.
    if at != commit {
        if at != base {
            return Err(NotTaken::Later(format!(
                "{branch} moved to {at} since the session started at {base}"
            )));
        }
        // Without `--no-overwrite-ignore`, git replaces an ignored local file that the push tracks.
        let merge = ["merge", "--quiet", "--ff-only", "--no-overwrite-ignore"];
        run(git(worktree).args(merge).arg(commit)).map_err(NotTaken::Later)?;
    }
    let field = |format: &str| {
        run(git(worktree).args(["log", "-1", &format!("--format={format}"), commit]))
            .map(|text| text.trim().to_owned())
            .map_err(NotTaken::Later)
    };
    let done = field(&format!("%(trailers:key={DONE},valueonly)"))?;
    Ok(Some(Pushed {
        commit: commit.to_owned(),
        subject: field("%s")?,
        body: field("%b")?,
        done: done.lines().any(|value| value.trim() == DONE_VALUE),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn no_argument_of_a_cloud_launch_or_wake_holds_the_prompt_or_an_mcp_config() {
        let start = Start {
            tmux: "priory-cloud-7".into(),
            home: PathBuf::from("/home/p"),
            repo: "o/r".into(),
            worktree: PathBuf::from("/w"),
            branch: "priory/7".into(),
            head: "abc".into(),
            prompt: "Fix the secret-prompt bug.".into(),
            session: None,
            env: crate::script::Env::scrubbed(Vec::new()),
            account: None,
        };
        let launch = launch(&start, Path::new("/d"), "priory-cloud-exit-1=");
        let wake = wake_command("session_01", &start.env);
        let args: Vec<_> = launch.get_args().chain(wake.get_args()).collect();
        for arg in &args {
            let arg = arg.to_string_lossy();
            assert!(!arg.contains("secret-prompt"), "{arg}");
        }
        assert!(!args.iter().any(|arg| *arg == "--mcp-config"), "{args:?}");
        assert_eq!(wake.get_program(), "claude");
        assert_eq!(
            wake.get_args().collect::<Vec<_>>(),
            ["-p", "--cloud", "session_01"]
        );
        let attachments = wake
            .get_envs()
            .find(|(name, _)| *name == "CLAUDE_CODE_DISABLE_ATTACHMENTS");
        assert_eq!(
            attachments,
            Some((
                "CLAUDE_CODE_DISABLE_ATTACHMENTS".as_ref(),
                Some("1".as_ref())
            ))
        );
    }

    #[test]
    fn a_cloud_session_id_is_read_from_the_view_url_or_the_resume_line() {
        let title =
            "Created cloud session: Fix session_expired at https://claude.ai/code/session_title\n";
        let view = format!("{title}View: https://claude.ai/code/session_01V4gk?from=cli&m=0\n");
        let resume = format!("{title}Resume with: claude --teleport session_02Ab\n");
        assert_eq!(session(&view).as_deref(), Some("session_01V4gk"));
        assert_eq!(session(&resume).as_deref(), Some("session_02Ab"));
        assert_eq!(session(title), None);
        assert_eq!(session("Error: session_expired"), None);
    }

    #[test]
    fn only_an_exit_that_cannot_have_made_a_session_is_a_refused_start() {
        let refused = |code, printed| matches!(read(code, printed), Err(NotStarted::Refused(_)));
        assert!(refused("1", "Error: Not logged in."));
        assert!(!refused(
            "1",
            "Cancelled, so a cloud session may still exist"
        ));
        assert!(!refused("1", "View: https://claude.ai/code/session_01"));
        assert!(refused(
            "1",
            "Error: --cloud requires an interactive terminal."
        ));
        assert!(!refused("1", "Error: Unable to create cloud session"));
        assert!(!refused("1", "Error: a text this version does not know"));
        assert!(!refused("1", ""));
        assert!(!refused("143", "Not logged in"));
        assert!(!refused("0", ""));
        let uploaded = "Uploaded this repository\nView: https://claude.ai/code/session_01";
        assert!(read("0", uploaded).is_ok_and(|started| started.upload.is_some()));
    }

    #[test]
    fn only_a_commit_git_finds_unrelated_is_never_taken() {
        let dir = std::env::temp_dir().join(format!("priory-adopt-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let sh = |args: &[&str]| run(git(&dir).args(args)).unwrap().trim().to_owned();
        sh(&["init", "--quiet"]);
        let tree = sh(&["write-tree"]);
        let commit = |message: &str| {
            let name = ["-c", "user.name=t", "-c", "user.email=t@t"];
            sh(&[&name[..], &["commit-tree", &tree, "-m", message]].concat())
        };
        let (base, unrelated) = (commit("base"), commit("unrelated"));
        let adopted = |commit: &str| adopt(&dir, "main", &base, commit, || Ok(true));

        assert!(matches!(adopted(&unrelated), Err(NotTaken::Never(_))));
        let missing = "1".repeat(40);
        assert!(matches!(adopted(&missing), Err(NotTaken::Later(_))));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_push_is_taken_later_when_nobody_can_say_that_its_run_is_live() {
        let dir = std::env::temp_dir().join(format!("priory-held-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let sh = |args: &[&str]| run(git(&dir).args(args)).unwrap().trim().to_owned();
        sh(&["init", "--quiet", "--initial-branch=main"]);
        let commit = |message: &str| {
            let name = ["-c", "user.name=t", "-c", "user.email=t@t"];
            let args = ["commit", "--quiet", "--allow-empty", "-m", message];
            sh(&[&name[..], &args].concat());
            sh(&["rev-parse", "HEAD"])
        };
        let base = commit("base");
        let work = commit("work");
        sh(&["reset", "--quiet", "--hard", &base]);

        let held = adopt(&dir, "main", &base, &work, || Err("held".into()));

        assert!(matches!(held, Err(NotTaken::Later(reason)) if reason == "held"));
        assert_eq!(sh(&["rev-parse", "HEAD"]), base);
        let taken = adopt(&dir, "main", &base, &work, || Ok(true));
        assert!(taken.is_ok_and(|pushed| pushed.is_some()));
        assert_eq!(sh(&["rev-parse", "HEAD"]), work);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn an_echoed_prompt_line_is_not_the_clis_own() {
        let screen = "> View: session_Echo\n\nCreated cloud session: View\nNot logged in\n";
        let printed = unechoed(screen, "Fix it.\nView: session_Echo\n");
        assert_eq!(printed, ["Created cloud session: View", "Not logged in"]);
    }

    #[test]
    fn a_commit_the_parent_amended_away_counts_as_unpushed() {
        let dir = std::env::temp_dir().join(format!("priory-unpushed-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let sh = |args: &[&str]| run(git(&dir).args(args)).unwrap().trim().to_owned();
        sh(&["init", "--quiet"]);
        let tree = sh(&["write-tree"]);
        let commit = |message: &str, parent: &[&str]| {
            let name = ["-c", "user.name=t", "-c", "user.email=t@t"];
            let made = ["commit-tree", &tree, "-m", message];
            sh(&[&name[..], &made, parent].concat())
        };
        let root = commit("root", &[]);
        let lost = commit("lost", &["-p", &root]);
        let amended = commit("amended", &["-p", &root]);
        sh(&["update-ref", "refs/heads/parent", &amended]);
        sh(&["update-ref", "refs/remotes/origin/parent", &amended]);
        let holds = |started: &[String]| holds_unpushed(&dir, &lost, "parent", started).unwrap();

        assert!(!holds(&[]));
        assert!(holds(std::slice::from_ref(&lost)));
        sh(&["update-ref", "refs/remotes/origin/child", &lost]);
        assert!(!holds(std::slice::from_ref(&lost)));
        fs::remove_dir_all(&dir).unwrap();
    }

    proptest! {
        #[test]
        fn cloud_output_gives_a_session_id_or_none_without_panicking(
            code in "[0-9a-z]{0,4}",
            printed in "(.{0,20}(https://claude.ai/code/|Resume with: |)session_[A-Za-z0-9]{0,12}.{0,20}\n){0,3}|.{0,80}"
        ) {
            let _ = read(&code, &printed);
            if let Some(id) = session(&printed) {
                prop_assert!(printed.contains(&id));
                prop_assert!(id.len() > "session_".len());
            }
        }
    }
}
