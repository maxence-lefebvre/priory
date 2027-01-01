use super::*;

/// How long one git read of a diff may take.
pub const DIFF_TIME: Duration = Duration::from_secs(10);

/// The variables that would point git at another repository, another config, other objects or
/// another program.
const NOT_PASSED: [&str; 18] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_COMMON_DIR",
    "GIT_INDEX_FILE",
    "GIT_NAMESPACE",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_REPLACE_REF_BASE",
    "GIT_EXTERNAL_DIFF",
    "GIT_DIFF_OPTS",
    "GIT_CONFIG_PARAMETERS",
    "GIT_CONFIG_COUNT",
    "GIT_ATTR_SOURCE",
    "GIT_PAGER",
    "GIT_SSH",
    "GIT_SSH_COMMAND",
    "GIT_PROXY_COMMAND",
    "GIT_ASKPASS",
];

/// The variables that would point git at another repository or other objects. Git sets them for
/// the aliases and hooks it runs, so [`git`] removes them, and a caller that needs one sets it.
pub(crate) const ANOTHER_REPOSITORY: [&str; 7] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_COMMON_DIR",
    "GIT_INDEX_FILE",
    "GIT_NAMESPACE",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
];

/// Why a git read of a diff failed: a sentence a page can show, and the rest for the log.
#[derive(Debug, Clone, PartialEq)]
pub struct DiffFailed {
    pub short: &'static str,
    pub detail: String,
}

fn failed(detail: String) -> DiffFailed {
    let short = match detail.contains("timed out") {
        true => "git ran past 10 s reading the diff",
        false => "git could not read the diff",
    };
    DiffFailed { short, detail }
}

/// Git on the repository folder `git_dir`, as a bare repository, for reading two commits. It
/// reads no system or global config and no worktree, honours no replace object, graft or commit
/// graph, fetches no missing object and speaks no protocol, and runs no program the repository
/// names. A diff reads the mirror that `pin_commits` fetched from GitHub, which no jailed run can
/// write. The task's clone, which an agent can write, is read for its branch's head alone.
/// `attributes` is the commit whose `.gitattributes` git reads, which a git before 2.42 ignores:
/// it then reads only `info/attributes`.
fn reading(git_dir: &Path, attributes: Option<&str>) -> Command {
    let mut command = git(git_dir);
    for name in NOT_PASSED {
        command.env_remove(name);
    }
    command
        .env("GIT_DIR", git_dir)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_ATTR_NOSYSTEM", "1")
        .env("GIT_NO_REPLACE_OBJECTS", "1")
        .env("GIT_GRAFT_FILE", "/dev/null")
        .env("GIT_NO_LAZY_FETCH", "1")
        // A protocol by this name does not exist, so a git without GIT_NO_LAZY_FETCH speaks none.
        .env("GIT_ALLOW_PROTOCOL", "priory-none")
        .env("GIT_TERMINAL_PROMPT", "0")
        .args(["-c", "core.bare=true", "-c", "protocol.allow=never"])
        .args(["-c", "core.commitGraph=false"])
        .args([
            "-c",
            "core.bigFileThreshold=8m",
            "-c",
            "core.quotePath=false",
        ])
        .args(["-c", "color.ui=false", "-c", "diff.noprefix=false"])
        .args([
            "-c",
            "diff.mnemonicPrefix=false",
            "-c",
            "diff.relative=false",
        ])
        .args(["-c", "core.attributesFile=/dev/null"]);
    if let Some(commit) = attributes {
        command.env("GIT_ATTR_SOURCE", commit);
    }
    command
}

/// The options of every diff read: no external diff, no text conversion, no colour, no order
/// file, full blob ids, and submodules as one line. Every submodule bump shows, whatever the
/// `.gitmodules` of the clone's HEAD says to ignore.
const DIFF_OPTIONS: [&str; 10] = [
    "--no-ext-diff",
    "--no-textconv",
    "--no-color",
    "--no-relative",
    "-O/dev/null",
    "--submodule=short",
    "--ignore-submodules=none",
    "--find-renames",
    "--full-index",
    "--src-prefix=a/",
];

fn diff(git_dir: &Path, head: &str) -> Command {
    let mut command = reading(git_dir, Some(head));
    command
        .arg("diff")
        .args(DIFF_OPTIONS)
        .arg("--dst-prefix=b/");
    command
}

fn read(command: &mut Command, cap: usize) -> Result<Option<Vec<u8>>, DiffFailed> {
    capped(command, crate::clock::stopwatch() + DIFF_TIME, cap).map_err(failed)
}

/// The full sha of the commit `name` names in `git_dir`, or `None` when it names none.
pub fn commit_of(git_dir: &Path, name: &str) -> Option<String> {
    let found = read(
        reading(git_dir, None)
            .args(["rev-parse", "--verify", "--quiet", "--end-of-options"])
            .arg(format!("{name}^{{commit}}")),
        256,
    );
    let found = String::from_utf8(found.ok()??).ok()?;
    Some(found.trim().to_owned()).filter(|sha| !sha.is_empty())
}

/// The object each ref of `refs`, a full name such as `refs/heads/main`, points to in `git_dir`,
/// in one git process that may take `time`; none for a ref it lacks.
pub fn ref_targets(
    git_dir: &Path,
    refs: &[&str],
    time: Duration,
) -> Result<Vec<Option<String>>, DiffFailed> {
    let listed = capped(
        reading(git_dir, None)
            .args([
                "for-each-ref",
                "--format=%(refname)%00%(objectname)",
                "--end-of-options",
            ])
            .args(refs),
        crate::clock::stopwatch() + time,
        1 << 20,
    )
    .map_err(failed)?
    .ok_or_else(|| failed("git for-each-ref printed too much".to_owned()))?;
    let listed = String::from_utf8_lossy(&listed);
    let found: Vec<(&str, &str)> = listed
        .lines()
        .filter_map(|line| line.split_once('\0'))
        .collect();
    Ok(refs
        .iter()
        .map(|name| {
            let found = found.iter().find(|(listed, _)| listed == name);
            found.map(|(_, sha)| (*sha).to_owned())
        })
        .collect())
}

/// The commit `base` and `head` last shared in `git_dir`, or `None` when they share none.
pub fn merge_base(git_dir: &Path, base: &str, head: &str) -> Result<Option<String>, DiffFailed> {
    let found = capped(
        reading(git_dir, None)
            .args(["merge-base", "--end-of-options"])
            .args([base, head]),
        crate::clock::stopwatch() + DIFF_TIME,
        256,
    );
    match found {
        Ok(Some(found)) => Ok(Some(String::from_utf8_lossy(&found).trim().to_owned())),
        Ok(None) => Err(failed("git merge-base printed too much".to_owned())),
        // Exit 1 with no output means the two share no commit.
        Err(why) if exited_1(&why) => Ok(None),
        Err(why) => Err(failed(why)),
    }
}

/// Whether `why` is of a git that exited with status 1, and not 128 or any other.
fn exited_1(why: &str) -> bool {
    why.split("exit status: ").skip(1).any(|rest| {
        let code: String = rest.chars().take_while(char::is_ascii_digit).collect();
        code == "1"
    })
}

/// `git diff --raw --numstat -z` of `base` and `head`, or `None` when it passes `cap` bytes.
pub fn diff_files(
    git_dir: &Path,
    base: &str,
    head: &str,
    cap: usize,
) -> Result<Option<Vec<u8>>, DiffFailed> {
    read(
        diff(git_dir, head)
            .args(["--raw", "--numstat", "-z", "--no-abbrev"])
            .args([base, head, "--"]),
        cap,
    )
}

/// The patch of `paths`, each a path's bytes, between `base` and `head`, or `None` when it passes
/// `cap` bytes.
pub fn diff_patch(
    git_dir: &Path,
    base: &str,
    head: &str,
    paths: &[&[u8]],
    cap: usize,
) -> Result<Option<Vec<u8>>, DiffFailed> {
    let mut command = diff(git_dir, head);
    command.arg("--unified=3").args([base, head, "--"]);
    for path in paths {
        let mut spec = b":(literal)".to_vec();
        spec.extend_from_slice(path);
        command.arg(std::ffi::OsStr::from_bytes(&spec));
    }
    read(&mut command, cap)
}

/// The size in bytes of the blob `sha` in `git_dir`.
pub fn blob_size(git_dir: &Path, sha: &str) -> Option<u64> {
    let found = read(
        reading(git_dir, None).args(["cat-file", "-s", "--end-of-options", sha]),
        64,
    );
    String::from_utf8(found.ok()??).ok()?.trim().parse().ok()
}

/// Git on `mirror`, a bare repository only Priory writes, for a fetch from GitHub. It keeps the
/// daemon's environment and the person's system and global config, which hold the credentials
/// the clone's fetch uses, and reads no clone. Git checks every object it receives.
fn fetching(mirror: &Path) -> Command {
    let mut command = git(mirror);
    for name in ANOTHER_REPOSITORY {
        command.env_remove(name);
    }
    command
        .env("GIT_DIR", mirror)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("LC_ALL", "C")
        .args(["-c", "core.bare=true", "-c", "transfer.fsckObjects=true"])
        .args(["-c", "gc.autoDetach=false"])
        // A transfer under 1 KB/s for a minute ends, so no fetch outlives its server for long.
        .args([
            "-c",
            "http.lowSpeedLimit=1000",
            "-c",
            "http.lowSpeedTime=60",
        ]);
    for (id, _why) in HARMLESS {
        command.args(["-c", &format!("fetch.fsck.{id}=ignore")]);
    }
    command
}

/// The object checks a fetch skips: old tools wrote these into real histories, and none of them
/// changes what a diff reads.
const HARMLESS: [(&str, &str); 5] = [
    (
        "zeroPaddedFilemode",
        "git before 1.5 wrote tree modes such as 040000",
    ),
    (
        "badTimezone",
        "old importers wrote zones such as +5000 into a commit's date",
    ),
    (
        "zeroPaddedDate",
        "old importers wrote dates with leading zeros",
    ),
    (
        "missingSpaceBeforeDate",
        "cvs and svn importers left no space before a date",
    ),
    (
        "missingTaggerEntry",
        "git before 0.99.9 wrote tags with no tagger",
    ),
];

/// Whether `mirror` holds a ref under `prefix`: none before its first fetch succeeds.
pub fn holds_refs(mirror: &Path, prefix: &str) -> bool {
    let found = read(
        reading(mirror, None)
            .args(["for-each-ref", "--count=1", "--format=%(refname)", "--"])
            .arg(prefix),
        4096,
    );
    found.ok().flatten().is_some_and(|found| !found.is_empty())
}

/// Whether `mirror` itself is broken: git cannot open it, or git's `error` names one of its own
/// objects or packs as corrupt or unreadable. Lines git's server sent never count.
pub fn mirror_damaged(mirror: &Path, error: &str) -> bool {
    const LOCAL: [&str; 9] = [
        "not a git repository",
        "is corrupt",
        "object file",
        "does not match index",
        "bad packed object CRC",
        "inflate: data stream error",
        "cannot be accessed",
        "index file",
        "fatal: bad object",
    ];
    let opened = read(reading(mirror, None).args(["rev-parse", "--git-dir"]), 4096);
    let local = error
        .lines()
        .filter(|line| !line.starts_with("remote:"))
        .any(|line| LOCAL.iter().any(|said| line.contains(said)));
    !matches!(opened, Ok(Some(_))) || local
}

/// Deletes the `.lock` files of refs that a killed git left in `mirror`: each makes every later
/// update of its ref fail. Only call it under the mirror's own lock.
pub fn drop_ref_locks(mirror: &Path) {
    fn walk(dir: &Path) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            match entry.file_type() {
                Ok(kind) if kind.is_dir() => walk(&path),
                _ if path
                    .extension()
                    .is_some_and(|extension| extension == "lock") =>
                {
                    let _ = fs::remove_file(&path);
                }
                _ => {}
            }
        }
    }
    walk(&mirror.join("refs"));
    let _ = fs::remove_file(mirror.join("packed-refs.lock"));
}

/// Deletes the packs a fetch that was cut short left in `mirror`.
pub fn drop_partial_packs(mirror: &Path) {
    let Ok(packs) = fs::read_dir(mirror.join("objects/pack")) else {
        return;
    };
    for pack in packs.flatten() {
        if pack.file_name().as_encoded_bytes().starts_with(b"tmp_") {
            let _ = fs::remove_file(pack.path());
        }
    }
}

fn until(command: &mut Command, deadline: Instant) -> Result<String, String> {
    within(
        command,
        deadline.saturating_duration_since(crate::clock::stopwatch()),
    )
}

/// What GitHub's `url` names: the commit each ref of `refs` points to, none for a ref it lacks,
/// and the branch `HEAD` names when `refs` holds `HEAD`. Makes the bare repository `mirror` first.
pub fn remote_tips(
    mirror: &Path,
    url: &str,
    refs: &[&str],
    deadline: Instant,
) -> Result<(Vec<Option<String>>, Option<String>), String> {
    bare_repository(mirror)?;
    let listed = until(
        fetching(mirror)
            .args(["ls-remote", "--symref", "--", url])
            .args(refs),
        deadline,
    )?;
    let mut found = Vec::new();
    let mut head = None;
    for line in listed.lines() {
        if let Some(symbolic) = line.strip_prefix("ref: ") {
            if let Some((target, "HEAD")) = symbolic.split_once('\t') {
                head = target.strip_prefix("refs/heads/").map(str::to_owned);
            }
        } else if let Some((sha, name)) = line.split_once('\t') {
            found.push((name, sha));
        }
    }
    let tips = refs.iter().map(|name| {
        let sha = found.iter().find(|(listed, _)| listed == name);
        sha.map(|(_, sha)| (*sha).to_owned())
    });
    Ok((tips.collect(), head))
}

/// Points each ref of `pins`, as `(commit, ref)`, at its commit in `mirror`, fetching the commits
/// from `url` unless `mirror` holds them all.
pub fn pin_commits(
    mirror: &Path,
    url: &str,
    pins: &[(&str, &str)],
    deadline: Instant,
) -> Result<(), String> {
    let held = pins
        .iter()
        .all(|(sha, _)| commit_of(mirror, sha).as_deref() == Some(*sha));
    if held {
        let updates: String = pins
            .iter()
            .map(|(sha, name)| format!("update {name} {sha}\n"))
            .collect();
        let mut command = fetching(mirror);
        command.args(["update-ref", "--stdin"]);
        return fed_raw_within(
            &mut command,
            Some(updates.into_bytes()),
            deadline.saturating_duration_since(crate::clock::stopwatch()),
        )
        .map(drop);
    }
    let specs = pins.iter().map(|(sha, name)| format!("+{sha}:{name}"));
    until(
        fetching(mirror)
            .args(["fetch", "--quiet", "--no-tags", "--no-write-fetch-head"])
            .args(["--", url])
            .args(specs),
        deadline,
    )
    .map(drop)
}

/// Deletes each ref under `prefix` in `mirror` that `keep` refuses, then lets git pack and prune
/// what is left once enough loose objects gather.
pub fn tidy_mirror(
    mirror: &Path,
    prefix: &str,
    keep: impl Fn(&str) -> bool,
    deadline: Instant,
) -> Result<(), String> {
    let listed = until(
        fetching(mirror).args(["for-each-ref", "--format=%(refname)", "--", prefix]),
        deadline,
    )?;
    let dropped: String = listed
        .lines()
        .filter(|name| !keep(name))
        .map(|name| format!("delete {name}\n"))
        .collect();
    if !dropped.is_empty() {
        let mut command = fetching(mirror);
        command.args(["update-ref", "--stdin"]);
        fed_raw_within(
            &mut command,
            Some(dropped.into_bytes()),
            deadline.saturating_duration_since(crate::clock::stopwatch()),
        )?;
    }
    until(fetching(mirror).args(["gc", "--auto", "--quiet"]), deadline).map(drop)
}
