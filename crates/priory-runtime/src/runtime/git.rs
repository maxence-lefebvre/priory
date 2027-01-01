use super::*;

/// The variable each git command Priory runs carries, set to the pid of the Priory process that
/// runs it, so the sweep tells Priory's own short checks in a worktree, such as the desk's, from a
/// process that keeps the worktree.
pub(crate) const OWN_GIT: &str = "PRIORY_GIT";

/// Git in `dir`, as Priory runs it on a clone or a worktree. It runs no hook and no file system
/// monitor, since a jailed agent can write both into the clone it shares with the host. A program
/// the clone's configuration names, such as a content filter, is a run's own on the daemon's socket.
/// It takes no repository from its environment, as git sets one for an alias or a hook it runs:
/// such a variable wins over `-C`, and would point a checkout at another repository's files.
pub fn git(dir: &Path) -> Command {
    let mut command = Command::new("git");
    for name in ANOTHER_REPOSITORY {
        command.env_remove(name);
    }
    command
        .env(OWN_GIT, std::process::id().to_string())
        .env(crate::peer::COMMAND, "git")
        .arg("-C")
        .arg(dir)
        .args([
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "core.fsmonitor=false",
        ]);
    command
}

/// `gh`, as Priory runs it: the git it starts in a clone, and what that clone's configuration
/// names, are a run's own on the daemon's socket, as with [`git`].
pub fn gh() -> Command {
    let mut command = Command::new("gh");
    for name in ANOTHER_REPOSITORY {
        command.env_remove(name);
    }
    command.env(crate::peer::COMMAND, "gh");
    command
}

/// Refuses `repo` unless it is a GitHub `owner/name`: an owner of letters, digits and `-`, a name of
/// letters, digits, `-`, `_` and `.`, neither starting with `-`, and a name other than `.` or `..`.
/// Priory joins it onto folders under its home, so anything else could leave that home.
pub fn check_repo(repo: &str) -> Result<(), String> {
    let part = |part: &str, allowed: fn(char) -> bool| {
        !part.is_empty() && !part.starts_with('-') && part.chars().all(allowed)
    };
    let valid = repo.split_once('/').is_some_and(|(owner, name)| {
        part(owner, |c| c.is_ascii_alphanumeric() || c == '-')
            && part(name, |c| c.is_ascii_alphanumeric() || "-_.".contains(c))
            && name != "."
            && name != ".."
    });
    if !valid {
        return Err(format!("repo {repo:?} is not a GitHub owner/name"));
    }
    Ok(())
}

/// How `worktree` found or made a task's worktree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Added {
    /// The folder was there, on its branch, or put back on it as the recovery says.
    Kept(Option<Recovery>),
    /// The branch was there and its folder was not, as after a retirement or a sweep.
    Restored,
    /// A new branch, from this commit.
    New(String),
}

impl Added {
    /// The commit a new branch starts from; `None` when the branch already existed.
    pub fn base(&self) -> Option<&str> {
        match self {
            Added::New(base) => Some(base),
            Added::Kept(_) | Added::Restored => None,
        }
    }
}

/// How `worktree` put a task's worktree, found off its branch, back on it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recovery {
    /// The commit the worktree had checked out.
    pub head: String,
    /// The branch it was on; `None` when its HEAD was detached.
    pub from_branch: Option<String>,
    /// The task's branch it went back to.
    pub branch: String,
    /// The branch made to keep the commits at risk of a detached HEAD.
    pub kept_branch: Option<String>,
    /// How many commits of the old HEAD no remote holds, as is or rebased. `kept_branch` keeps
    /// them, or `from_branch` when the HEAD was on one.
    pub kept_commits: usize,
}

/// The files whose presence in a worktree's git folder says an operation is in progress, with the
/// operation's name and the commands that finish it and drop it.
const OPERATIONS: [(&str, &str, &str, &str); 7] = [
    (
        "rebase-merge",
        "a rebase",
        "rebase --continue",
        "rebase --abort",
    ),
    (
        "rebase-apply",
        "a rebase",
        "rebase --continue",
        "rebase --abort",
    ),
    ("MERGE_HEAD", "a merge", "merge --continue", "merge --abort"),
    (
        "CHERRY_PICK_HEAD",
        "a cherry-pick",
        "cherry-pick --continue",
        "cherry-pick --abort",
    ),
    (
        "REVERT_HEAD",
        "a revert",
        "revert --continue",
        "revert --abort",
    ),
    ("BISECT_LOG", "a bisect", "bisect reset", "bisect reset"),
    // A sequence of picks or reverts leaves this folder between its commits, and after a crash.
    (
        "sequencer",
        "a cherry-pick or revert sequence",
        "cherry-pick --continue",
        "cherry-pick --quit",
    ),
];

/// Puts the worktree at `path`, on `from` or detached, back on `branch` when no work can be lost:
/// no uncommitted change and no operation in progress. Commits of a detached HEAD that no remote
/// holds, as is or rebased, stay on a new `<branch>-kept-<short sha>` first. Refuses otherwise,
/// with the commands a person runs.
pub(super) fn recover(path: &Path, branch: &str, from: Option<String>) -> Result<Recovery, String> {
    let head = run(git(path).args(["rev-parse", "HEAD"]))?
        .trim()
        .to_owned();
    let short = run(git(path).args(["rev-parse", "--short", "HEAD"]))?
        .trim()
        .to_owned();
    let place = match &from {
        Some(from) => format!("is on branch {from}"),
        None => format!("is detached at {short}"),
    };
    let shown = path.display();
    let dir = quote(path);
    for (file, operation, finish, drop) in OPERATIONS {
        let marker = run(git(path).args(["rev-parse", "--git-path", file]))?;
        if path.join(marker.trim()).exists() {
            let how = if finish == drop {
                format!("End it with git -C {dir} {finish}")
            } else {
                format!("Finish it with git -C {dir} {finish}, or drop it with git -C {dir} {drop}")
            };
            return Err(format!(
                "{shown} has {operation} in progress at {short}, not on {branch}. {how}, then \
                 resume the task."
            ));
        }
    }
    let status = run(git(path).args(["status", "--porcelain=v1", "--untracked-files=all"]))?;
    let changed = changes(&status);
    if !changed.is_empty() {
        let kept = format!("{branch}-kept-{short}");
        return Err(format!(
            "{shown} {place}, not on {branch}, and has {changed}. Keep them on a branch: \
             git -C {dir} switch -c {kept} && git -C {dir} add -A && git -C {dir} commit -m \
             \"Kept by hand\". Or drop them: git -C {dir} reset --hard && git -C {dir} clean -fd. \
             Then resume the task, and Priory puts the worktree back on {branch}."
        ));
    }
    if self::head(path, branch).is_none() {
        return Err(format!(
            "{shown} {place}, not on {branch}, and {branch} is gone"
        ));
    }
    let at_risk = at_risk(path, Some(branch), SCAN, PATCHES)?;
    let kept_branch = match (&from, at_risk) {
        (None, 1..) => {
            let kept = format!("{branch}-kept-{short}");
            match self::head(path, &kept) {
                Some(commit) if commit == head => {}
                Some(_) => {
                    return Err(format!(
                        "{shown} {place}, not on {branch}, with commits no remote holds, and \
                         {kept} to keep them is on another commit"
                    ));
                }
                None => {
                    run(git(path).args(["branch", &kept, &head]))?;
                }
            }
            Some(kept)
        }
        _ => None,
    };
    run(git(path).args(["switch", "--quiet", branch]))?;
    Ok(Recovery {
        head,
        from_branch: from,
        branch: branch.to_owned(),
        kept_branch,
        kept_commits: at_risk,
    })
}

/// The staged, unstaged and untracked files of `git status --porcelain=v1`, in words, or an empty
/// string when there are none.
pub(crate) fn changes(status: &str) -> String {
    let (mut staged, mut unstaged, mut untracked) = (0, 0, 0);
    for line in status.lines() {
        let mut codes = line.chars();
        match (codes.next(), codes.next()) {
            (Some('?'), Some('?')) => untracked += 1,
            (Some(index), Some(tree)) => {
                staged += usize::from(index != ' ');
                unstaged += usize::from(tree != ' ');
            }
            _ => {}
        }
    }
    let parts: Vec<String> = [
        (staged, "staged"),
        (unstaged, "unstaged"),
        (untracked, "untracked"),
    ]
    .into_iter()
    .filter(|(count, _)| *count > 0)
    .map(|(count, kind)| {
        let files = if count == 1 { "file" } else { "files" };
        format!("{count} {kind} {files}")
    })
    .collect();
    match parts.split_last() {
        None => String::new(),
        Some((last, [])) => last.clone(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
    }
}

/// The most remote commits a recovery compares by patch; past it, a detached HEAD's commits are
/// kept on a branch unread.
pub(crate) const SCAN: usize = 2000;

/// How many commits on the HEAD of `path` are neither on `branch`, when given, nor on a
/// remote-tracking ref, nor patch-equivalent to a commit there. A merge commit has no patch id, so
/// it always counts. When more than `scan` remote commits could match, or
/// their patches take more than `cap` bytes, none is compared and every commit counts. The whole scan
/// gives up after `loop_timeout`.
pub(crate) fn at_risk(
    path: &Path,
    branch: Option<&str>,
    scan: usize,
    cap: usize,
) -> Result<usize, String> {
    let deadline = crate::clock::stopwatch() + loop_left();
    let local: Vec<String> = branch
        .map(|branch| format!("refs/heads/{branch}"))
        .into_iter()
        .collect();
    let listed = |merges: bool| -> Result<Vec<String>, String> {
        let mut command = git(path);
        command.arg("rev-list");
        if !merges {
            command.arg("--no-merges");
        }
        let out = by(
            command
                .args(["HEAD", "--not"])
                .args(&local)
                .arg("--remotes"),
            deadline,
        )?;
        Ok(out.lines().map(str::to_owned).collect())
    };
    let all = listed(true)?;
    if all.is_empty() {
        return Ok(0);
    }
    let plain = listed(false)?;
    let merges = all.len() - plain.len();
    if plain.is_empty() {
        return Ok(merges);
    }
    let dates = by(
        git(path)
            .args(["log", "--no-walk=unsorted", "--format=%at"])
            .args(&plain),
        deadline,
    )?;
    let oldest = dates
        .lines()
        .filter_map(|date| date.trim().parse::<i64>().ok())
        .min()
        .unwrap_or(0);
    // A rebase keeps the author date, so a rebased copy was committed after it.
    let since = format!("--max-age={oldest}");
    let mut window = vec!["--no-merges".to_owned(), since, "--remotes".to_owned()];
    window.extend(local);
    window.extend(["--not".to_owned(), "HEAD".to_owned()]);
    let count = by(
        git(path).args(["rev-list", "--count"]).args(&window),
        deadline,
    )?;
    if count
        .trim()
        .parse::<usize>()
        .map_or(true, |count| count > scan)
    {
        return Ok(all.len());
    }
    let Some(ours) = patch_ids(path, &[], &plain, deadline, cap)? else {
        return Ok(all.len());
    };
    let Some(theirs) = patch_ids(path, &window, &[], deadline, cap)? else {
        return Ok(all.len());
    };
    let held: std::collections::HashSet<_> = theirs.into_iter().map(|(id, _)| id).collect();
    let unmatched = plain
        .iter()
        .filter(|commit| {
            !ours
                .iter()
                .any(|(id, ours)| ours == *commit && held.contains(id))
        })
        .count();
    Ok(merges + unmatched)
}

/// The `(patch id, commit)` pairs of the commits that `walk` reaches, or of the `commits` alone,
/// as `git patch-id --verbatim` reads them from `git log -p`. Whitespace counts, so a commit amended
/// only in its indentation is a different patch. A commit with an empty diff has none.
/// `None` when the patches take more than `cap` bytes.
fn patch_ids(
    path: &Path,
    walk: &[String],
    commits: &[String],
    deadline: Instant,
    cap: usize,
) -> Result<Option<Vec<(String, String)>>, String> {
    let mut log = git(path);
    log.args([
        "log",
        "-p",
        "--no-color",
        "--no-ext-diff",
        "--format=commit %H",
    ]);
    if !commits.is_empty() {
        log.arg("--no-walk=unsorted").args(commits);
    }
    let Some(patches) = capped(log.args(walk), deadline, cap)? else {
        return Ok(None);
    };
    let ids = fed_raw_within(
        git(path).args(["patch-id", "--verbatim"]),
        Some(patches),
        left(deadline),
    )?;
    Ok(Some(
        String::from_utf8_lossy(&ids)
            .lines()
            .filter_map(|line| line.split_once(' '))
            .map(|(id, commit)| (id.to_owned(), commit.to_owned()))
            .collect(),
    ))
}

pub(super) fn left(deadline: Instant) -> Duration {
    deadline.saturating_duration_since(crate::clock::stopwatch())
}

/// As `run`, giving up at `deadline`.
fn by(command: &mut Command, deadline: Instant) -> Result<String, String> {
    within(command, left(deadline))
}

/// The output of `command`, or `None` when it prints more than `cap` bytes. It ends at `deadline`.
pub(super) fn capped(
    command: &mut Command,
    deadline: Instant,
    cap: usize,
) -> Result<Option<Vec<u8>>, String> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .map_err(|error| format!("{command:?}: {error}"))?;
    let _running = crate::ticks::running(command);
    let group = child.id();
    let stdout = child.stdout.take().expect("stdout is piped");
    let (sender, receiver) = mpsc::channel();
    crate::clock::spawn(move || {
        let mut read = Vec::new();
        let done = stdout.take(cap as u64 + 1).read_to_end(&mut read);
        if read.len() > cap {
            crate::script::kill(group);
        }
        sender.send(done.and_then(|_| child.wait()).map(|status| (read, status)))
    });
    match receiver.recv_timeout(left(deadline)) {
        Ok(Ok((read, _))) if read.len() > cap => Ok(None),
        Ok(Ok((read, status))) if status.success() => Ok(Some(read)),
        Ok(Ok((_, status))) => Err(format!("{command:?}: {status}")),
        Ok(Err(error)) => Err(format!("{command:?}: {error}")),
        Err(_) => {
            crate::script::kill(group);
            let _ = receiver.recv_timeout(REAP);
            Err(format!(
                "{command:?}: timed out after {}s",
                loop_timeout().as_secs()
            ))
        }
    }
}

/// The most bytes of patches a comparison reads, 5 times the largest seen.
pub(crate) const PATCHES: usize = 64 << 20;

/// Whether `path` is a worktree of `clone` whose gitdir is gone, as a `git worktree remove` that
/// failed partway leaves it: git deleted the tracked files and the gitdir, not the rest.
pub(super) fn orphaned(path: &Path, clone: &Path) -> bool {
    let Ok(link) = fs::read_to_string(path.join(".git")) else {
        return false;
    };
    let Some(gitdir) = link.trim().strip_prefix("gitdir: ").map(Path::new) else {
        return false;
    };
    let Ok(registry) = fs::canonicalize(clone.join(".git").join("worktrees")) else {
        return false;
    };
    gitdir.parent() == Some(registry.as_path()) && !gitdir.exists()
}

/// Why the folder `worktree` would replace must stay for now: it has no gitdir, and a mount is at or
/// under it.
pub fn mounted_orphan(home: &Path, repo: &str, name: &str) -> Option<String> {
    let path = home.join("worktrees").join(repo).join(name);
    if !orphaned(&path, &home.join("repos").join(repo)) {
        return None;
    }
    crate::worktrees::unmounted(&path, &crate::worktrees::mountinfo)
        .err()
        .map(|reason| format!("{ORPHAN_WAITS}{reason}"))
}

/// The lines git printed in `error`, an error of `run` or `soon`, without the command it puts first.
fn said(error: &str) -> impl Iterator<Item = &str> {
    let mut lines = error.lines();
    let first = lines.next().unwrap_or_default();
    let first = first.split_once("\": ").map_or(first, |(_, said)| said);
    std::iter::once(first).chain(lines).map(str::trim)
}

/// Whether every `error:` line of a failed fetch says another process moved a ref under it, as
/// `cannot lock ref '<ref>': is at <commit> but expected <commit>`, with at least one such line.
pub fn lost_lock(error: &str) -> bool {
    let commit = |id: &str| !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_hexdigit());
    let lost = |line: &str| {
        line.strip_prefix("error: cannot lock ref '")
            .and_then(|rest| rest.split_once("': is at "))
            .and_then(|(_, rest)| rest.split_once(" but expected "))
            .is_some_and(|(at, expected)| commit(at) && commit(expected))
    };
    let mut errors = said(error)
        .filter(|line| line.starts_with("error:"))
        .peekable();
    errors.peek().is_some() && errors.all(lost)
}

/// Whether a failed fetch says its remote repository is missing, under `LC_ALL=C`.
pub fn remote_gone(error: &str) -> bool {
    said(error).any(|line| {
        let line = line.to_ascii_lowercase();
        line.contains("repository not found")
            || (line.starts_with("fatal: repository '") && line.ends_with("' not found"))
            || line.contains("does not appear to be a git repository")
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    const COMMAND: &str =
        "PRIORY_GIT=\"1\" \"git\" \"-C\" \"/h/repos/o/r\" \"fetch\" \"--quiet\" \"origin\"";
    const LOST: &str = "error: cannot lock ref 'refs/remotes/origin/main': is at \
                        163841b2163841b2163841b2163841b2163841b2 but expected \
                        f7193ecff7193ecff7193ecff7193ecff7193ecf";

    fn failed(stderr: &str) -> String {
        format!("{COMMAND}: {stderr}")
    }

    #[test]
    fn a_fetch_whose_only_errors_are_lost_locks_lost_a_lock() {
        assert!(lost_lock(&failed(LOST)));
        assert!(lost_lock(&failed(&format!(
            "{LOST}\n{}",
            LOST.replace("main", "other")
        ))));
    }

    #[test]
    fn a_fetch_with_another_error_or_none_did_not_lose_a_lock() {
        assert!(!lost_lock(&failed(&format!(
            "error: unable to write file\n{LOST}"
        ))));
        assert!(!lost_lock(&failed("fatal: unable to access the remote")));
        assert!(!lost_lock(&failed(
            "error: cannot lock ref 'refs/remotes/origin/main': is at x but expected y"
        )));
        assert!(!lost_lock(&format!("{COMMAND}: timed out after 30s")));
    }

    #[test]
    fn git_and_github_say_a_remote_is_missing() {
        assert!(remote_gone(&failed(
            "fatal: repository 'https://github.com/o/r.git/' not found"
        )));
        assert!(remote_gone(&failed(
            "remote: Repository not found.\nfatal: repository 'https://github.com/o/r/' not found"
        )));
        assert!(remote_gone(&failed(
            "ERROR: Repository not found.\nfatal: Could not read from remote repository."
        )));
        assert!(remote_gone(&failed(
            "fatal: '/gone/r.git' does not appear to be a git repository"
        )));
    }

    #[test]
    fn a_network_failure_or_a_lost_lock_is_no_missing_remote() {
        assert!(!remote_gone(&failed(
            "ssh: Could not resolve hostname github.com: Name or service not known\n\
             fatal: Could not read from remote repository."
        )));
        assert!(!remote_gone(&failed(LOST)));
    }

    proptest! {
        #[test]
        fn reading_any_error_never_panics(error in "\\PC*(\n\\PC*){0,4}") {
            let _ = lost_lock(&error);
            let _ = remote_gone(&error);
        }

        #[test]
        fn any_other_error_line_beside_a_lost_lock_is_no_lost_lock(other in "[a-z ]{1,30}") {
            let error = failed(&format!("{LOST}\nerror: {other}"));
            prop_assert!(!lost_lock(&error));
        }
    }
}
