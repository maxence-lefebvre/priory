use super::*;

/// The keys that make a clone partial, so that each fetch leaves the filtered objects out.
const PARTIAL: &str = r"^(remote\..*\.(promisor|partialclonefilter)|extensions\.partialclone)$";

/// How many rounds of fetching what is missing, and of reading the keys again, `fill_partial` takes.
const ROUNDS: usize = 4;

/// Makes Priory's `clone` whole again when a filtered fetch in one of its worktrees made it
/// partial: it fetches every object the clone lacks, then unsets the keys. It fetches what
/// `wanted` reaches first, so an object that origin refuses elsewhere never keeps those. A clone
/// never filtered costs one config read. A partial clone serves no missing object to a clone of
/// it, and a checkout of a `--shared` clone of it has no remote to fetch one from. An error, as one
/// line, leaves the keys set: what reads the clone may still find all it needs.
pub fn fill_partial(clone: &Path, wanted: &str) -> Result<(), String> {
    if partial(clone)?.is_empty() {
        return Ok(());
    }
    let fetching = fetching(clone);
    let _fetching = fetching
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let lacked = missing(clone, wanted)?;
    if !lacked.is_empty() {
        fetch_missing(clone, &lacked)?;
    }
    for _ in 0..ROUNDS {
        let keys = partial(clone)?;
        if keys.is_empty() {
            return Ok(());
        }
        let missing = missing(clone, "--all")?;
        // While a promisor is set, a download of a missing object may set the filter again.
        if missing.is_empty() {
            for key in keys {
                checked(
                    "git config --unset-all",
                    git(clone).args(["config", "--local", "--unset-all", &key]),
                    None,
                )?;
            }
        } else {
            fetch_missing(clone, &missing)?;
        }
    }
    match partial(clone)?.is_empty() {
        true => Ok(()),
        false => Err(format!(
            "the clone is still partial after {ROUNDS} rounds of fetching the objects it lacks"
        )),
    }
}

/// `error`, as one line, followed by why the clone it read stayed partial, if it did.
pub fn stays_partial(error: &str, filled: Result<(), String>) -> String {
    let error = one_line(error);
    match filled {
        Ok(()) => error,
        Err(unfilled) => format!("{error}; the clone stays partial: {unfilled}"),
    }
}

/// The partial-clone keys set in `clone`'s own config.
fn partial(clone: &Path) -> Result<Vec<String>, String> {
    let what = "git config --get-regexp";
    let mut read = git(clone);
    read.args(["config", "--local", "--name-only", "--get-regexp", PARTIAL]);
    let output = ran(what, &mut read, None)?;
    // Git exits 1 when no key matches.
    if !output.status.success() && output.status.code() != Some(1) {
        return Err(failed(what, &output));
    }
    let names = String::from_utf8_lossy(&output.stdout);
    Ok(names.lines().map(str::to_owned).collect())
}

/// Each object that `revision` reaches and that `clone` lacks.
fn missing(clone: &Path, revision: &str) -> Result<Vec<String>, String> {
    let listed = checked(
        "git rev-list --missing=print",
        git(clone).env("GIT_NO_LAZY_FETCH", "1").args([
            "rev-list",
            "--objects",
            "--missing=print",
            revision,
        ]),
        None,
    )?;
    let missing = listed.lines().filter_map(|line| line.strip_prefix('?'));
    Ok(missing.map(str::to_owned).collect())
}

/// Fetches `objects` by id from origin, with no filter.
fn fetch_missing(clone: &Path, objects: &[String]) -> Result<(), String> {
    let wanted: String = objects.iter().map(|object| format!("{object}\n")).collect();
    checked(
        &format!("git fetch of missing objects ({})", objects.len()),
        git(clone)
            .args(["-c", "remote.origin.partialclonefilter="])
            .args(["-c", "fetch.negotiationAlgorithm=noop"])
            .args(["fetch", "--quiet", "--no-tags", "--no-write-fetch-head"])
            .args(["--recurse-submodules=no", "--stdin", "origin"]),
        Some(wanted.into_bytes()),
    )
    .map(drop)
}

/// The stdout of `command`, or an error that names it as `what` with its first `fatal:` line.
fn checked(what: &str, command: &mut Command, input: Option<Vec<u8>>) -> Result<String, String> {
    let output = ran(what, command, input)?;
    match output.status.success() {
        true => Ok(String::from_utf8_lossy(&output.stdout).into_owned()),
        false => Err(failed(what, &output)),
    }
}

fn ran(what: &str, command: &mut Command, input: Option<Vec<u8>>) -> Result<Output, String> {
    fed_within(command, input, command_timeout())
        .map_err(|error| format!("{what}: {error}"))?
        .ok_or_else(|| {
            format!(
                "{what} did not exit within {}s",
                command_timeout().as_secs()
            )
        })
}

fn failed(what: &str, output: &Output) -> String {
    format!(
        "{what}: {}",
        fatal_line(&String::from_utf8_lossy(&output.stderr))
    )
}
