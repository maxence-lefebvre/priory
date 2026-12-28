use super::*;

/// The task's worktree folder `name` on `priory/<name>`, from the local branch `from` of Priory's
/// own clone of `repo` (`owner/name`), else from its default branch. The clone has no checkout: a person trusts it and the worktrees
/// folder once in Claude, which covers its worktrees. Git makes a new or added-back worktree in a
/// staging folder, which then moves into place, so a start interrupted midway leaves no half
/// worktree there; the next start clears what it left. `vouch` reads the default branch's head from GitHub outside the clone, for a base
/// that no agent chose. `keep_branches` keeps each branch that `origin`
/// deletes in the clone. The third value says whether the folder was kept, added back, or new.
pub fn worktree(
    home: &Path,
    repo: &str,
    name: &str,
    from: Option<&str>,
    vouch: bool,
    keep_branches: bool,
) -> Result<(PathBuf, String, Added), String> {
    check_repo(repo)?;
    let clone = home.join("repos").join(repo);
    let branch = format!("priory/{name}");
    let path = home.join("worktrees").join(repo).join(name);
    // Two starts of a repository not yet cloned clone it once: the other waits for the rename.
    let cloning = fetching(&clone);
    let cloning = cloning
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if !clone.exists() {
        // A clone interrupted before the rename leaves only the partial directory, which is replaced.
        // It lives apart from `repos`, where `<name>.partial` can be another repository's clone.
        let partial = home.join("partial").join(repo);
        let _ = fs::remove_dir_all(&partial);
        for dir in [&partial, &clone] {
            fs::create_dir_all(dir.parent().expect("a clone has a parent"))
                .map_err(|error| error.to_string())?;
        }
        phased("clone", || {
            run(Command::new("git")
                .args(["clone", "--quiet", "--no-checkout"])
                .arg(github(repo))
                .arg(&partial))
        })?;
        fs::rename(&partial, &clone).map_err(|error| error.to_string())?;
    }
    drop(cloning);
    if keep_branches {
        as_one(|| never_prune(&clone));
    }
    clear_staged(home, repo, name)?;
    if let Some(reason) = mounted_orphan(home, repo, name) {
        return Err(reason);
    }
    // What is there now is not the worktree, which may come back.
    if crate::worktrees::removes_at(&path) {
        return Err(sweep_removes(repo));
    }
    if orphaned(&path, &clone) {
        crate::worktrees::clear_orphan(home, &path, &crate::worktrees::mountinfo)?;
    }
    if path.exists() {
        let common =
            run(git(&path).args(["rev-parse", "--path-format=absolute", "--git-common-dir"]))?;
        let current = run(git(&path).args(["branch", "--show-current"]))?;
        let ours =
            fs::canonicalize(common.trim()).ok() == fs::canonicalize(clone.join(".git")).ok();
        if !ours {
            return Err(format!(
                "{} exists but is not {branch} of {}",
                path.display(),
                clone.display()
            ));
        }
        let current = current.trim();
        if current == branch {
            return Ok((path, branch, Added::Kept(None)));
        }
        let from = (!current.is_empty()).then(|| current.to_owned());
        let recovery = recover(&path, &branch, from)?;
        return Ok((path, branch, Added::Kept(Some(recovery))));
    }
    // A revived task whose worktree the sweep removed carries on from the branch it left.
    if head(&clone, &branch).is_some() {
        // The prune would drop the entry of a worktree the sweep moved aside.
        if crate::worktrees::removes_in(&clone) {
            return Err(sweep_removes(repo));
        }
        let staged = stage(home, repo, RESTORED, name);
        phased("checkout", || {
            // A worktree folder a person deleted stays registered, and git refuses to add it again.
            run(git(&clone).args(["worktree", "prune"]))?;
            run(git(&clone)
                .args(["worktree", "add", "--quiet"])
                .arg(&staged)
                .arg(&branch))?;
            place(&clone, &staged, &path)
        })?;
        return Ok((path, branch, Added::Restored));
    }
    // Starts make worktrees on threads of their own: one waits for another's fetch of the clone.
    let fetching = fetching(&clone);
    let _fetching = fetching
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let trunk = phased("fetch", || {
        // Before the fetch, which then brings the commit.
        let vouched = (vouch && from.is_none())
            .then(|| phased("fetch.trunk", || trunk_named(repo, loop_timeout())))
            .transpose()?;
        let named = vouched.as_ref().and_then(|(_, branch)| branch.as_deref());
        fetch_default(&clone, named)?;
        let trunk = vouched.map(|(commit, _)| commit);
        if let Some(trunk) = &trunk
            && run(git(&clone).args(["cat-file", "-e", trunk])).is_err()
        {
            phased("fetch.vouched", || {
                soon(git(&clone).args(["fetch", "--quiet", "origin", trunk]))
            })?;
        }
        Ok(trunk)
    })
    .inspect(|_| fetched(repo))
    .map_err(|error| {
        if timed_out(&error) {
            put_off(repo)
        } else {
            error
        }
    })?;
    let start = match (from, trunk) {
        (Some(from), _) => {
            head(&clone, from).ok_or_else(|| format!("branch {from} to start from is gone"))?
        }
        (None, Some(trunk)) => trunk,
        (None, None) => run(git(&clone).args(["rev-parse", "--verify", "origin/HEAD"]))?
            .trim()
            .to_owned(),
    };
    // Git locks each new worktree's entry, so another start of the clone adds its own meanwhile.
    drop(_fetching);
    let staged = stage(home, repo, NEW, name);
    phased("checkout", || {
        run(git(&clone)
            // An agent can write the clone's replace refs, which would swap the commit's content.
            .arg("--no-replace-objects")
            .args(["worktree", "add", "--quiet", "--detach"])
            .arg(&staged)
            .arg(&start))?;
        // Made once the worktree is whole, so a start that stopped before leaves no branch to
        // add back. Made from a commit, it tracks no branch, and a bare `git push` lands nowhere.
        run(git(&staged).args(["switch", "--quiet", "--create", &branch]))?;
        place(&clone, &staged, &path)
    })?;
    // Not the branch's head: every worktree shares the clone's refs, so an agent can have moved it.
    Ok((path, branch, Added::New(start)))
}

/// Whether worktree `name` of `repo` is in place, so `worktree` finds it with no clone, fetch or
/// checkout.
pub fn worktree_found(home: &Path, repo: &str, name: &str) -> bool {
    let clone = home.join("repos").join(repo);
    let path = home.join("worktrees").join(repo).join(name);
    clone.exists() && path.exists() && !orphaned(&path, &clone)
}

/// The staging folder of a worktree on a new branch, and of one added back on its branch.
const NEW: &str = "new";
const RESTORED: &str = "restored";

/// Where git makes worktree `name` of `repo`, of kind `kind`, before it moves into place.
fn stage(home: &Path, repo: &str, kind: &str, name: &str) -> PathBuf {
    home.join("adding").join(repo).join(kind).join(name)
}

/// Moves the worktree git made at `staged` to `path`, and points git's entry in `clone` at it. A
/// rename keeps a worktree with submodules, which `git worktree move` refuses.
fn place(clone: &Path, staged: &Path, path: &Path) -> Result<(), String> {
    let parent = path.parent().expect("a worktree has a parent");
    fs::create_dir_all(parent).map_err(|error| format!("{}: {error}", parent.display()))?;
    fs::rename(staged, path)
        .map_err(|error| format!("{} to {}: {error}", staged.display(), path.display()))?;
    run(git(clone).args(["worktree", "repair"]).arg(path)).map(drop)
}

/// Clears what a start that stopped midway left of worktree `name` of `repo`: its staging folder
/// and, for one on a new branch, that branch, which no run used.
fn clear_staged(home: &Path, repo: &str, name: &str) -> Result<(), String> {
    let clone = home.join("repos").join(repo);
    for kind in [NEW, RESTORED] {
        let staged = stage(home, repo, kind, name);
        if !staged.exists() {
            continue;
        }
        // The prune below would drop the entry of a worktree the sweep moved aside.
        if crate::worktrees::removes_in(&clone) {
            return Err(sweep_removes(repo));
        }
        let branch = format!("priory/{name}");
        let made = run(git(&staged).args(["rev-parse", "HEAD"])).ok();
        if kind == NEW && made.is_some_and(|made| head(&clone, &branch) == Some(made.trim().into()))
        {
            // A worktree's checked-out branch is one `git branch -D` refuses.
            run(git(&clone).args(["update-ref", "-d", &format!("refs/heads/{branch}")]))?;
        }
        if run(git(&clone)
            .args(["worktree", "remove", "--force", "--force"])
            .arg(&staged))
        .is_err()
        {
            // An add killed midway leaves its entry locked, which a prune keeps.
            let _ = run(git(&clone).args(["worktree", "unlock"]).arg(&staged));
            fs::remove_dir_all(&staged)
                .map_err(|error| format!("{}: {error}", staged.display()))?;
            run(git(&clone).args(["worktree", "prune"]))?;
        }
    }
    Ok(())
}

/// Clears every staging folder a stopped daemon's starts left under Priory `home`, and returns
/// why each it could not clear stays.
pub fn clear_all_staged(home: &Path) -> Vec<String> {
    let folders = |path: &Path| -> Vec<(String, PathBuf)> {
        fs::read_dir(path)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|entry| entry.path().is_dir())
            .map(|entry| {
                (
                    entry.file_name().to_string_lossy().into_owned(),
                    entry.path(),
                )
            })
            .collect()
    };
    let mut failed = Vec::new();
    for (owner, owner_path) in folders(&home.join("adding")) {
        for (repo_name, repo_path) in folders(&owner_path) {
            let repo = format!("{owner}/{repo_name}");
            for kind in [NEW, RESTORED] {
                for (name, _) in folders(&repo_path.join(kind)) {
                    if let Err(error) = clear_staged(home, &repo, &name) {
                        failed.push(format!("worktree {name} of {repo}: {error}"));
                    }
                }
            }
        }
    }
    failed
}

/// The folder that holds each detached checkout under Priory `home`, one per live run's session.
pub fn checkouts(home: &Path) -> PathBuf {
    home.join("checkouts")
}

/// The folder that holds the empty folder of each investigator's task under Priory `home`.
pub fn consults(home: &Path) -> PathBuf {
    home.join("consults")
}

/// The empty folder an investigator's task `task` runs in, made when missing. An investigator
/// reads outside systems only, so it gets no worktree, branch or clone.
pub fn consult_folder(home: &Path, task: i64) -> Result<PathBuf, String> {
    let path = consults(home).join(task.to_string());
    fs::create_dir_all(&path).map_err(|error| format!("{}: {error}", path.display()))?;
    Ok(path)
}

/// A checkout of `sha` for the run `session`, detached. It is a clone of Priory's clone of `repo`
/// with no remote: a worktree would share the clone's refs, so a `git branch -f` there would move
/// the task's branch. It borrows the clone's objects rather than copying them.
pub fn checkout(home: &Path, repo: &str, session: &str, sha: &str) -> Result<PathBuf, String> {
    check_repo(repo)?;
    let folder = checkouts(home);
    fs::create_dir_all(&folder).map_err(|error| format!("{}: {error}", folder.display()))?;
    let path = folder.join(session);
    run(Command::new("git")
        .args(["clone", "--quiet", "--shared", "--no-checkout"])
        .arg(home.join("repos").join(repo))
        .arg(&path))?;
    run(git(&path).args(["remote", "remove", "origin"]))?;
    run(git(&path).args(["checkout", "--quiet", "--detach", sha]))?;
    Ok(path)
}

/// Turns off a person's `fetch.prune` in `clone`, which would drop a merged branch, whose commits
/// then look never pushed. Best effort.
pub(super) fn never_prune(clone: &Path) {
    const PRUNE: &str = "remote.origin.prune";
    let config = || {
        let mut command = git(clone);
        command.args(["config", "--local"]);
        command
    };
    match soon(config().args(["--get", PRUNE])) {
        Ok(set) if set.trim() == "false" => {}
        // A write killed midway leaves a lock file, so a slow disk gets none.
        Err(error) if timed_out(&error) => {}
        _ => {
            let _ = soon(config().args(["--replace-all", PRUNE, "false"]));
        }
    }
}

/// How a task's reason starts while its worktree waits for a fetch that timed out.
pub const FETCH_WAITS: &str = "waits to fetch ";

/// How a task's reason starts while a mount is in the folder its worktree would replace.
pub const ORPHAN_WAITS: &str = "waits to add its worktree back: ";

/// Whether `reason`, which `worktree` gave, passes by itself, so the start waits.
pub fn waits(reason: &str) -> bool {
    reason.starts_with(FETCH_WAITS) || reason.starts_with(ORPHAN_WAITS)
}

/// Each repository whose fetch timed out: when it may be tried again, and how long that wait is.
static SLOW: std::sync::Mutex<std::collections::BTreeMap<String, (Instant, Duration)>> =
    std::sync::Mutex::new(std::collections::BTreeMap::new());

pub(super) fn slow()
-> std::sync::MutexGuard<'static, std::collections::BTreeMap<String, (Instant, Duration)>> {
    SLOW.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

static FETCHING: Mutex<std::collections::BTreeMap<PathBuf, Arc<Mutex<()>>>> =
    Mutex::new(std::collections::BTreeMap::new());

/// What a fetch of `clone` holds, since the sweep fetches on a thread.
pub(crate) fn fetching(clone: &Path) -> Arc<Mutex<()>> {
    FETCHING
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .entry(clone.to_owned())
        .or_default()
        .clone()
}

static SWEEPS: Mutex<std::collections::BTreeSet<PathBuf>> =
    Mutex::new(std::collections::BTreeSet::new());

fn sweeps() -> std::sync::MutexGuard<'static, std::collections::BTreeSet<PathBuf>> {
    SWEEPS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Marks `clone` as one the sweep fetches until it drops, so a start waits for it with that reason.
/// A start's thread fetches the clone under the same lock, and marks nothing.
pub(crate) struct Sweeping(PathBuf);

impl Sweeping {
    pub(crate) fn of(clone: &Path) -> Sweeping {
        sweeps().insert(clone.to_owned());
        Sweeping(clone.to_owned())
    }
}

impl Drop for Sweeping {
    fn drop(&mut self) {
        sweeps().remove(&self.0);
    }
}

pub(super) fn fetched(repo: &str) {
    slow().remove(repo);
}

/// Waits 1 minute before `repo` is fetched again, twice as long after each next timeout, 10 minutes
/// at most. Returns why its tasks wait.
pub(super) fn put_off(repo: &str) -> String {
    let mut slow = slow();
    let wait = slow.get(repo).map_or(Duration::from_secs(60), |(_, wait)| {
        (*wait * 2).min(Duration::from_secs(600))
    });
    slow.insert(repo.to_owned(), (Instant::now() + wait, wait));
    fetch_reason(repo)
}

fn fetch_reason(repo: &str) -> String {
    format!(
        "{FETCH_WAITS}{repo}: timed out after {}s",
        loop_timeout().as_secs()
    )
}

fn sweep_fetches(repo: &str) -> String {
    format!("{FETCH_WAITS}{repo}: the sweep fetches it")
}

fn sweep_removes(repo: &str) -> String {
    format!("{FETCH_WAITS}{repo}: the sweep removes a worktree of it")
}

/// Why worktree `name` of `repo` waits. The last fetch timed out a short while ago or the sweep runs
/// one, when a fetch would make it. Else the sweep removes a worktree, when it would be added back.
pub fn fetch_waits(home: &Path, repo: &str, name: &str) -> Option<String> {
    let waits = slow()
        .get(repo)
        .is_some_and(|(again, _)| *again > Instant::now());
    let clone = home.join("repos").join(repo);
    let path = home.join("worktrees").join(repo).join(name);
    if crate::worktrees::removes_at(&path) {
        return Some(sweep_removes(repo));
    }
    let exists = path.exists();
    let branch = || {
        soon(git(&clone).args([
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("refs/heads/priory/{name}^{{commit}}"),
        ]))
        .is_ok()
    };
    if !exists && crate::worktrees::removes_in(&clone) && branch() {
        return Some(sweep_removes(repo));
    }
    // A start's own thread waits for the sweep's fetch: only the pass's starts inline wait here.
    let swept = sweeps().contains(&clone);
    let reason = if waits {
        fetch_reason(repo)
    } else if swept {
        sweep_fetches(repo)
    } else {
        return None;
    };
    (!exists && !branch()).then_some(reason)
}

/// Fetches only the default branch of `clone`'s origin: `named` when GitHub just named it, else the
/// one `origin/HEAD` names. Asks origin which branch that is only when neither names one or the
/// fetch fails, as after the branch was renamed or deleted; the sweep's full fetch asks every time.
/// When asking fails too, the error names both failures.
fn fetch_default(clone: &Path, named: Option<&str>) -> Result<(), String> {
    let known = origin_head(clone);
    let mut failed = None;
    if let Some(branch) = named.map(str::to_owned).or_else(|| known.clone()) {
        match phased("fetch.refs", || fetch_branch(clone, &branch)) {
            Ok(()) if known.as_deref() == Some(branch.as_str()) => return Ok(()),
            Ok(()) => return name_head(clone, &branch),
            Err(error) if timed_out(&error) => return Err(error),
            Err(error) => failed = Some(format!("fetch {branch}: {error}")),
        }
    }
    ask_default(clone).map_err(|error| match failed {
        Some(fetch) => format!("{fetch}; ask origin: {error}"),
        None => error,
    })
}

/// Asks origin for its default branch, fetches it and points `origin/HEAD` at it.
fn ask_default(clone: &Path) -> Result<(), String> {
    let refs = phased("fetch.head", || {
        soon(git(clone).args(["ls-remote", "--symref", "origin", "HEAD"]))
    })?;
    let branch = branch_of(&refs).ok_or("origin names no default branch")?;
    phased("fetch.refs", || fetch_branch(clone, branch))?;
    name_head(clone, branch)
}

/// Points `origin/HEAD` at `branch`, whose remote-tracking ref is there, with no network.
fn name_head(clone: &Path, branch: &str) -> Result<(), String> {
    soon(git(clone).args(["remote", "set-head", "origin", branch])).map(drop)
}

fn fetch_branch(clone: &Path, branch: &str) -> Result<(), String> {
    let refspec = format!("+refs/heads/{branch}:refs/remotes/origin/{branch}");
    soon(git(clone).args(["fetch", "--quiet", "origin", &refspec])).map(drop)
}

/// The branch `origin/HEAD` names in `clone`, without its `origin/`.
fn origin_head(clone: &Path) -> Option<String> {
    let target = soon(git(clone).args(["symbolic-ref", "--quiet", "refs/remotes/origin/HEAD"]));
    let target = target.ok()?;
    let branch = target.trim().strip_prefix("refs/remotes/origin/")?;
    (!branch.is_empty()).then(|| branch.to_owned())
}

/// The head of `repo`'s default branch as GitHub has it. It runs outside the clone, whose refs and
/// config an agent can write.
pub(crate) fn trunk(repo: &str, within: Duration) -> Result<String, String> {
    trunk_named(repo, within).map(|(commit, _)| commit)
}

/// The head of `repo`'s default branch as GitHub has it, and that branch's name when GitHub says.
fn trunk_named(repo: &str, within: Duration) -> Result<(String, Option<String>), String> {
    let url = github(repo);
    let refs = fed_raw_within(
        git(Path::new("/")).args(["ls-remote", "--symref", &url, "HEAD"]),
        None,
        within,
    )?;
    let refs = String::from_utf8_lossy(&refs);
    let commit = head_of(&refs).ok_or_else(|| format!("{url} names no HEAD commit"))?;
    Ok((commit.to_owned(), branch_of(&refs).map(str::to_owned)))
}

/// The commit of HEAD in `refs`, the output of `git ls-remote`.
pub(super) fn head_of(refs: &str) -> Option<&str> {
    refs.lines()
        .filter_map(|line| line.split_once('\t'))
        .filter(|(_, name)| *name == "HEAD")
        .map(|(commit, _)| commit)
        .find(|commit| {
            matches!(commit.len(), 40 | 64) && commit.bytes().all(|byte| byte.is_ascii_hexdigit())
        })
}

/// The branch HEAD names in `refs`, the output of `git ls-remote --symref`.
pub(super) fn branch_of(refs: &str) -> Option<&str> {
    refs.lines()
        .filter_map(|line| {
            line.strip_prefix("ref: refs/heads/")?
                .strip_suffix("\tHEAD")
        })
        .find(|branch| !branch.is_empty() && !branch.contains(['\t', ':']))
}

/// The URL Priory clones and reads `repo` from.
fn github(repo: &str) -> String {
    #[cfg(test)]
    if let Some(dir) = tests::GITHUB.with(|github| github.borrow().clone()) {
        return format!("{}/{repo}.git", dir.display());
    }
    format!("https://github.com/{repo}.git")
}
