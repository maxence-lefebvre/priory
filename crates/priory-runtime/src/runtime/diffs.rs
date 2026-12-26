use super::*;

/// How long one git read of a diff may take.
const DIFF_TIME: Duration = Duration::from_secs(10);

/// The variables that would point git at another repository, another config or another program.
const NOT_PASSED: [&str; 10] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_NAMESPACE",
    "GIT_EXTERNAL_DIFF",
    "GIT_DIFF_OPTS",
    "GIT_CONFIG_PARAMETERS",
    "GIT_CONFIG_COUNT",
    "GIT_ATTR_SOURCE",
    "GIT_PAGER",
];

/// Git in `dir` for reading a diff of two commits: it reads no system or global config and runs no
/// program the repository names, so a branch an agent wrote can make it run nothing.
fn reading(dir: &Path) -> Command {
    let mut command = git(dir);
    for name in NOT_PASSED {
        command.env_remove(name);
    }
    command
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_ATTR_NOSYSTEM", "1")
        .args(["-c", "core.quotePath=false", "-c", "color.ui=false"])
        .args([
            "-c",
            "diff.noprefix=false",
            "-c",
            "diff.mnemonicPrefix=false",
        ])
        .args([
            "-c",
            "diff.relative=false",
            "-c",
            "core.attributesFile=/dev/null",
        ]);
    command
}

/// The options of every diff read: no external diff, no text conversion, no colour, no order
/// file, and submodules as one line.
const DIFF_OPTIONS: [&str; 8] = [
    "--no-ext-diff",
    "--no-textconv",
    "--no-color",
    "--no-relative",
    "-O/dev/null",
    "--submodule=short",
    "--find-renames",
    "--src-prefix=a/",
];

fn diff(dir: &Path) -> Command {
    let mut command = reading(dir);
    command
        .arg("diff")
        .args(DIFF_OPTIONS)
        .arg("--dst-prefix=b/");
    command
}

/// The full sha of the commit `name` names in `dir`, or `None` when it names none.
pub fn commit_of(dir: &Path, name: &str) -> Option<String> {
    let deadline = Instant::now() + DIFF_TIME;
    let found = capped(
        reading(dir)
            .args(["rev-parse", "--verify", "--quiet", "--end-of-options"])
            .arg(format!("{name}^{{commit}}")),
        deadline,
        256,
    );
    let found = String::from_utf8(found.ok()??).ok()?;
    Some(found.trim().to_owned()).filter(|sha| !sha.is_empty())
}

/// The object each ref of `refs`, a full name such as `refs/heads/main`, points to in `dir`, in
/// one git process; none for a ref `dir` lacks.
pub fn ref_targets(dir: &Path, refs: &[&str]) -> Result<Vec<Option<String>>, String> {
    let deadline = Instant::now() + DIFF_TIME;
    let listed = capped(
        reading(dir)
            .args([
                "for-each-ref",
                "--format=%(refname)%00%(objectname)",
                "--end-of-options",
            ])
            .args(refs),
        deadline,
        1 << 20,
    )?
    .ok_or_else(|| "git for-each-ref printed too much".to_owned())?;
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

/// The commit `base` and `head` last shared in `dir`, or `None` when they share none.
pub fn merge_base(dir: &Path, base: &str, head: &str) -> Result<Option<String>, String> {
    let deadline = Instant::now() + DIFF_TIME;
    let found = capped(
        reading(dir)
            .args(["merge-base", "--end-of-options"])
            .args([base, head]),
        deadline,
        256,
    );
    match found {
        Ok(Some(found)) => Ok(Some(String::from_utf8_lossy(&found).trim().to_owned())),
        Ok(None) => Err("git merge-base printed too much".to_owned()),
        // Exit 1 with no output means the two share no commit.
        Err(why) if why.contains("exit status: 1") => Ok(None),
        Err(why) => Err(why),
    }
}

/// `git diff --raw --numstat -z` of `base` and `head`, or `None` when it passes `cap` bytes.
pub fn diff_files(
    dir: &Path,
    base: &str,
    head: &str,
    cap: usize,
) -> Result<Option<Vec<u8>>, String> {
    let deadline = Instant::now() + DIFF_TIME;
    capped(
        diff(dir)
            .args(["--raw", "--numstat", "-z", "--no-abbrev"])
            .args([base, head, "--"]),
        deadline,
        cap,
    )
}

/// The patch of `paths` between `base` and `head`, or `None` when it passes `cap` bytes.
pub fn diff_patch(
    dir: &Path,
    base: &str,
    head: &str,
    paths: &[&str],
    cap: usize,
) -> Result<Option<Vec<u8>>, String> {
    let deadline = Instant::now() + DIFF_TIME;
    capped(
        diff(dir)
            .arg("--unified=3")
            .args([base, head, "--"])
            .args(paths.iter().map(|path| format!(":(literal){path}"))),
        deadline,
        cap,
    )
}

/// The size in bytes of the blob `sha` in `dir`.
pub fn blob_size(dir: &Path, sha: &str) -> Option<u64> {
    let deadline = Instant::now() + DIFF_TIME;
    let found = capped(
        reading(dir).args(["cat-file", "-s", "--end-of-options", sha]),
        deadline,
        64,
    );
    String::from_utf8(found.ok()??).ok()?.trim().parse().ok()
}
