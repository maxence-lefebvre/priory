use super::*;

/// The bytes of `path` on the default branch of Priory's clone of `repo`.
pub fn repo_file(home: &Path, repo: &str, path: &str) -> Result<Vec<u8>, String> {
    let clone = home.join("repos").join(repo);
    soon_raw(git(&clone).args(["show", &format!("origin/HEAD:{path}")]))
}

/// Writes `files`, by their paths inside the plugin, into `<dir>/plugin` unless that folder holds
/// them already, and returns it.
pub fn plugin(dir: &Path, files: &[(PathBuf, &[u8])]) -> Result<PathBuf, String> {
    write_once(dir, "plugin", files)
}

/// Writes `files`, by their paths inside `folder`, into `<dir>/<folder>` unless that folder holds
/// exactly them, read-only, and returns it. The files go to a staging folder renamed into place,
/// so a crash never leaves a half-written snapshot for a later run, and a snapshot a run edited is
/// replaced before another run reads it.
pub fn write_once(dir: &Path, folder: &str, files: &[(PathBuf, &[u8])]) -> Result<PathBuf, String> {
    let target = dir.join(folder);
    let wanted: Files = files
        .iter()
        .map(|(path, bytes)| (Path::new(folder).join(path), bytes.to_vec()))
        .collect();
    if sealed(dir).as_ref() == Some(&wanted) {
        return Ok(target);
    }
    let name = dir
        .file_name()
        .map(|name| name.to_string_lossy().into_owned());
    let staging = dir.with_file_name(format!(
        ".{}.{}",
        name.unwrap_or_default(),
        std::process::id()
    ));
    remove_sealed(&staging);
    let written = files
        .iter()
        .try_for_each(|(path, bytes)| {
            let file = staging.join(folder).join(path);
            fs::create_dir_all(file.parent().expect("the file has a parent"))?;
            fs::write(file, bytes)
        })
        .and_then(|()| seal(&staging))
        .and_then(|()| replace(&staging, dir));
    remove_sealed(&staging);
    match written {
        Ok(()) => Ok(target),
        Err(_) if sealed(dir).as_ref() == Some(&wanted) => Ok(target),
        Err(error) => Err(format!("{}: {error}", target.display())),
    }
}

/// Every file under a folder, by its path inside it, with its bytes.
type Files = std::collections::BTreeMap<PathBuf, Vec<u8>>;

/// The files under `dir`, or none when `dir`, a folder or a file under it has a write bit, or
/// it holds anything but folders and files.
fn sealed(dir: &Path) -> Option<Files> {
    let mut files = Files::new();
    let mut folders = vec![dir.to_path_buf()];
    while let Some(folder) = folders.pop() {
        let meta = fs::symlink_metadata(&folder).ok()?;
        if !meta.is_dir() || meta.permissions().mode() & 0o222 != 0 {
            return None;
        }
        for entry in fs::read_dir(&folder).ok()? {
            let path = entry.ok()?.path();
            let meta = fs::symlink_metadata(&path).ok()?;
            if meta.is_dir() {
                folders.push(path);
            } else if meta.is_file() && meta.permissions().mode() & 0o222 == 0 {
                let inside = path.strip_prefix(dir).ok()?.to_path_buf();
                files.insert(inside, fs::read(&path).ok()?);
            } else {
                return None;
            }
        }
    }
    Some(files)
}

/// Makes every file under `dir` 0444 and every folder 0555, `dir` included, so a run's tools
/// cannot write to it without changing its mode first.
fn seal(dir: &Path) -> std::io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if fs::symlink_metadata(&path)?.is_dir() {
            seal(&path)?;
        } else {
            fs::set_permissions(&path, fs::Permissions::from_mode(0o444))?;
        }
    }
    fs::set_permissions(dir, fs::Permissions::from_mode(0o555))
}

/// Moves `path`, a worktree folder the daemon could not remove (a container can leave root-owned
/// files under an ignored folder), into `home/trash`, so the task's worktree can be added back. A
/// rename needs write access on the parent folder only. Returns where it went.
pub(crate) fn move_aside(home: &Path, path: &Path) -> Result<PathBuf, String> {
    let trash = home.join("trash");
    fs::create_dir_all(&trash).map_err(|error| format!("{}: {error}", trash.display()))?;
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    let aside = trash.join(format!("{name}-{stamp}"));
    fs::rename(path, &aside).map_err(|error| {
        format!(
            "{} could not be removed or moved aside ({error}): remove it by hand",
            path.display()
        )
    })?;
    Ok(aside)
}

/// Removes `dir` and everything under it, a sealed folder included. Use it for any folder that
/// can hold a `PRIORY_HOME`: a user other than root cannot remove a sealed kit, plugin or memory
/// folder with `fs::remove_dir_all` alone.
pub fn remove_sealed(dir: &Path) {
    unseal(dir);
    let _ = fs::remove_dir_all(dir);
}

/// Makes `dir` and every folder under it writable by its owner, so their files can be removed.
pub fn unseal(dir: &Path) {
    let mut folders = vec![dir.to_path_buf()];
    while let Some(folder) = folders.pop() {
        if !fs::symlink_metadata(&folder).is_ok_and(|meta| meta.is_dir()) {
            continue;
        }
        let _ = fs::set_permissions(&folder, fs::Permissions::from_mode(0o755));
        for entry in fs::read_dir(&folder).into_iter().flatten().flatten() {
            folders.push(entry.path());
        }
    }
}

/// Renames `staging` to `target`, and moves aside and removes what `target` held before.
fn replace(staging: &Path, target: &Path) -> std::io::Result<()> {
    if fs::symlink_metadata(target).is_err() {
        return fs::rename(staging, target);
    }
    let name = target
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let old = target.with_file_name(format!(".{name}.{}.old", std::process::id()));
    remove_sealed(&old);
    fs::rename(target, &old)?;
    let renamed = fs::rename(staging, target);
    remove_sealed(&old);
    renamed
}

/// Runs git `args` and returns its stdout, or an error naming `what` with git's first line of
/// complaint, short enough for a banner.
fn kit_git(what: &str, command: &mut Command) -> Result<String, String> {
    kit_git_fed(what, command, None)
}

/// As `kit_git`, with `input` on git's stdin.
fn kit_git_fed(
    what: &str,
    command: &mut Command,
    input: Option<Vec<u8>>,
) -> Result<String, String> {
    let stdout = kit_git_bytes(what, command, input)?;
    Ok(String::from_utf8_lossy(&stdout).trim().to_owned())
}

/// As `kit_git_fed`, with git's stdout byte for byte.
fn kit_git_bytes(
    what: &str,
    command: &mut Command,
    input: Option<Vec<u8>>,
) -> Result<Vec<u8>, String> {
    let output = fed_within(
        command.env("GIT_TERMINAL_PROMPT", "0"),
        input,
        command_timeout(),
    )
    .map_err(|error| format!("{what}: {error}"))?
    .ok_or_else(|| format!("{what}: timed out after {}s", command_timeout().as_secs()))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let line = stderr
            .lines()
            .map(str::trim)
            .find(|line| !line.is_empty())
            .unwrap_or("failed");
        return Err(format!("{what}: {line}"));
    }
    Ok(output.stdout)
}

/// Fetches `reference` of `repo` into the bare mirror `mirror`, made on first use, and returns the
/// commit it names. Git's own credentials fetch it, and a prompt for one fails instead of waiting.
pub fn kit_fetch(mirror: &Path, repo: &str, reference: &str) -> Result<String, String> {
    bare_repository(mirror)?;
    kit_git(
        &format!("git fetch {repo} {reference}"),
        git(mirror).args(["fetch", "--quiet", "--no-tags", "--", repo, reference]),
    )?;
    kit_git(
        "git rev-parse",
        git(mirror).args(["rev-parse", "--verify", "--quiet", "FETCH_HEAD^{commit}"]),
    )
}

/// Every version that `folder` of the bare mirror `mirror` held in the history of `commit`: each
/// file's path, bytes and the Unix time of the newest commit that wrote it, once per distinct content.
pub fn kit_history(
    mirror: &Path,
    commit: &str,
    folder: &str,
) -> Result<Vec<(String, Vec<u8>, i64)>, String> {
    let log = kit_git(
        "git log",
        git(mirror).args([
            "log",
            "--no-renames",
            "--format=%ct",
            "--raw",
            "--no-abbrev",
            commit,
            "--",
            &format!(":(literal){folder}"),
        ]),
    )?;
    let mut versions: std::collections::BTreeMap<(String, String), i64> =
        std::collections::BTreeMap::new();
    let mut time = 0;
    for line in log.lines() {
        if let Ok(at) = line.parse() {
            time = at;
            continue;
        }
        let Some((meta, path)) = line.split_once('\t') else {
            continue;
        };
        let Some(blob) = meta.split_whitespace().nth(3) else {
            continue;
        };
        if blob.bytes().any(|byte| byte != b'0') {
            let newest = versions
                .entry((blob.to_owned(), path.to_owned()))
                .or_insert(time);
            *newest = (*newest).max(time);
        }
    }
    if versions.is_empty() {
        return Ok(Vec::new());
    }
    let ids = versions
        .keys()
        .map(|(blob, _)| format!("{blob}\n"))
        .collect::<String>();
    let batch = kit_git_bytes(
        "git cat-file",
        git(mirror).args(["cat-file", "--batch"]),
        Some(ids.into_bytes()),
    )?;
    let mut rest = batch.as_slice();
    let mut files = Vec::new();
    for ((_, path), time) in versions {
        let end = rest
            .iter()
            .position(|&byte| byte == b'\n')
            .ok_or("git cat-file: short output")?;
        let header = String::from_utf8_lossy(&rest[..end]).into_owned();
        let size: usize = header
            .rsplit(' ')
            .next()
            .and_then(|size| size.parse().ok())
            .ok_or_else(|| format!("git cat-file printed {header:?}"))?;
        let body = rest
            .get(end + 1..end + 1 + size)
            .ok_or("git cat-file: short output")?;
        files.push((path, body.to_vec(), time));
        rest = rest.get(end + 2 + size..).unwrap_or_default();
    }
    Ok(files)
}

/// Makes the bare repository `mirror` unless it exists.
pub(super) fn bare_repository(mirror: &Path) -> Result<(), String> {
    if !mirror.join("HEAD").is_file() {
        fs::create_dir_all(mirror).map_err(|error| format!("{}: {error}", mirror.display()))?;
        kit_git(
            "git init",
            Command::new("git")
                .args(["init", "--bare", "-q"])
                .arg(mirror),
        )?;
    }
    Ok(())
}

/// A commit that `kit_commit` made on a kit's ref, and the files it changed, each as git's status
/// letter (`A`, `M` or `D`) and path.
pub struct KitCommit {
    pub commit: String,
    pub changed: Vec<(char, String)>,
}

/// Fetches `reference` of `repo` into the bare mirror `mirror` and returns the commit it names,
/// the base of `kit_commit`. Git's own credentials fetch it.
pub fn kit_base(mirror: &Path, repo: &str, reference: &str) -> Result<String, String> {
    bare_repository(mirror)?;
    // A ref of its own, and no FETCH_HEAD, so the kit's own fetch on the daemon's tick never reads
    // this one's.
    let base_ref = "refs/priory/memories-base";
    kit_git(
        &format!("git fetch {repo} {reference}"),
        git(mirror).args([
            "fetch",
            "--quiet",
            "--no-tags",
            "--no-write-fetch-head",
            "--",
            repo,
            &format!("+{reference}:{base_ref}"),
        ]),
    )?;
    kit_git(
        "git rev-parse",
        git(mirror).args([
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("{base_ref}^{{commit}}"),
        ]),
    )
}

/// Commits `files` on top of `base`, a commit of the bare mirror `mirror`: each path with its
/// bytes, or none to remove it. The commit is dated `date` and authored by Priory, so the same
/// files on the same base make the same commit. Returns none when the files leave the base's tree
/// as it is.
pub fn kit_commit(
    mirror: &Path,
    base: &str,
    files: &[(String, Option<Vec<u8>>)],
    message: &str,
    date: &str,
) -> Result<Option<KitCommit>, String> {
    let index = mirror.join(format!("priory-memories.{}.index", std::process::id()));
    let _ = fs::remove_file(&index);
    let indexed = |args: &[&str]| {
        let mut command = git(mirror);
        command.args(args).env("GIT_INDEX_FILE", &index);
        command
    };
    let made = (|| {
        kit_git("git read-tree", &mut indexed(&["read-tree", base]))?;
        // A zero mode removes the path; `--index-info` needs no work tree, which a mirror lacks.
        let mut info = Vec::new();
        for (path, bytes) in files {
            let entry = match bytes {
                Some(bytes) => {
                    let blob = kit_git_fed(
                        "git hash-object",
                        git(mirror).args(["hash-object", "-w", "--stdin"]),
                        Some(bytes.clone()),
                    )?;
                    format!("100644 {blob}\t{path}\n")
                }
                None => format!("0 {}\t{path}\n", "0".repeat(40)),
            };
            info.extend(entry.into_bytes());
        }
        kit_git_fed(
            "git update-index",
            &mut indexed(&["update-index", "--index-info"]),
            Some(info),
        )?;
        let tree = kit_git("git write-tree", &mut indexed(&["write-tree"]))?;
        let changed = kit_git(
            "git diff-tree",
            git(mirror).args(["diff-tree", "-r", "--name-status", base, &tree]),
        )?;
        let changed: Vec<(char, String)> = changed
            .lines()
            .filter_map(|line| {
                let (status, path) = line.split_once('\t')?;
                Some((status.chars().next()?, path.to_owned()))
            })
            .collect();
        if changed.is_empty() {
            return Ok(None);
        }
        let mut command = git(mirror);
        command.args(["commit-tree", &tree, "-p", base, "-F", "-"]);
        for (name, value) in [
            ("GIT_AUTHOR_NAME", "Priory"),
            ("GIT_AUTHOR_EMAIL", "priory@localhost"),
            ("GIT_AUTHOR_DATE", date),
            ("GIT_COMMITTER_NAME", "Priory"),
            ("GIT_COMMITTER_EMAIL", "priory@localhost"),
            ("GIT_COMMITTER_DATE", date),
        ] {
            command.env(name, value);
        }
        let commit = kit_git_fed(
            "git commit-tree",
            &mut command,
            Some(message.as_bytes().to_vec()),
        )?;
        Ok(Some(KitCommit { commit, changed }))
    })();
    let _ = fs::remove_file(&index);
    made
}

/// Pushes `commit` of the bare mirror `mirror` to `branch` of `repo`, replacing what it held. Git's
/// own credentials push it, and a prompt for one fails instead of waiting.
pub fn kit_push(mirror: &Path, repo: &str, commit: &str, branch: &str) -> Result<(), String> {
    kit_git(
        &format!("git push {repo} {branch}"),
        git(mirror).args([
            "push",
            "--quiet",
            "--force",
            "--",
            repo,
            &format!("{commit}:refs/heads/{branch}"),
        ]),
    )
    .map(|_| ())
}

/// Opens a pull request from `branch` of the GitHub repository `repo` onto `base`, or its default
/// branch without one, titled `title` and described by `body`. An open one from `branch` is edited
/// to that title and body instead. Returns its number.
pub fn kit_pull_request(
    repo: &str,
    branch: &str,
    base: Option<&str>,
    title: &str,
    body: &str,
) -> Result<u64, String> {
    let open = run(Command::new("gh").args([
        "pr", "list", "-R", repo, "--head", branch, "--state", "open", "--json", "number",
    ]))?;
    let open: Vec<serde_json::Value> = serde_json::from_str(&open)
        .map_err(|error| format!("gh pr list printed {open:?}: {error}"))?;
    if let Some(number) = open.first().and_then(|pull| pull["number"].as_u64()) {
        let shown = number.to_string();
        run(Command::new("gh").args([
            "pr", "edit", &shown, "-R", repo, "--title", title, "--body", body,
        ]))?;
        return Ok(number);
    }
    let mut command = Command::new("gh");
    command.args(["pr", "create", "-R", repo]);
    if let Some(base) = base {
        command.args(["--base", base]);
    }
    command.args(["--head", branch, "--title", title, "--body", body]);
    let url = run(&mut command)?;
    url.trim()
        .rsplit('/')
        .next()
        .and_then(|number| number.parse().ok())
        .ok_or_else(|| format!("gh pr create printed {url:?}, not a pull request URL"))
}

/// Checks the files of `commit` under `paths` of the bare mirror `mirror` out into `target`,
/// read-only, unless that folder holds them already, and returns it. A path names a file or a
/// folder; one the commit lacks gives nothing. It goes to a staging folder renamed into place, so a
/// crash never leaves half a checkout, and a symbolic link becomes a file that holds its target. An
/// edited checkout is replaced before its files are read again.
pub fn kit_checkout(
    mirror: &Path,
    target: &Path,
    commit: &str,
    paths: &[&str],
) -> Result<PathBuf, String> {
    let dir = target.parent().unwrap_or(target);
    let name = target
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    // The fetch thread and the memories pull request may check out one commit at once.
    static CALLS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let call = CALLS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let staging = dir.join(format!(".{name}.{}.{call}", std::process::id()));
    let index = dir.join(format!(".{name}.{}.{call}.index", std::process::id()));
    remove_sealed(&staging);
    fs::create_dir_all(&staging).map_err(|error| format!("{}: {error}", staging.display()))?;
    let git = |args: &[&str]| {
        let mut command = Command::new("git");
        command
            .current_dir(&staging)
            .arg("--git-dir")
            .arg(mirror)
            .arg("--work-tree")
            .arg(&staging)
            .args(["-c", "core.symlinks=false"])
            .args(args)
            .env("GIT_INDEX_FILE", &index);
        command
    };
    let at = |error: std::io::Error| format!("{}: {error}", target.display());
    let pathspecs: Vec<String> = paths
        .iter()
        .map(|path| {
            format!(
                ":(literal){}",
                path.trim_start_matches("./").trim_end_matches('/')
            )
        })
        .collect();
    let written = kit_git("git read-tree", &mut git(&["read-tree", commit]))
        .and_then(|_| {
            let mut args = vec!["ls-files", "-z", "--"];
            args.extend(pathspecs.iter().map(String::as_str));
            kit_git_bytes("git ls-files", &mut git(&args), None)
        })
        .and_then(|files| {
            kit_git_fed(
                "git checkout-index",
                &mut git(&["checkout-index", "-f", "-z", "--stdin"]),
                Some(files),
            )
        })
        .and_then(|_| seal(&staging).map_err(at))
        .and_then(|()| {
            let kept = sealed(target);
            if kept.is_some() && kept == sealed(&staging) {
                return Ok(());
            }
            replace(&staging, target).map_err(at)
        });
    let _ = fs::remove_file(&index);
    remove_sealed(&staging);
    match written {
        Ok(()) => Ok(target.to_path_buf()),
        Err(_) if sealed(target).is_some() => Ok(target.to_path_buf()),
        Err(error) => Err(error),
    }
}
