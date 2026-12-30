use super::*;

/// The keys that make a clone partial, so that each fetch leaves the filtered objects out.
const PARTIAL: &str = r"^(remote\..*\.(promisor|partialclonefilter)|extensions\.partialclone)$";

/// How many rounds of fetching what is missing, and of reading the keys again, `fill_partial` takes.
const ROUNDS: usize = 4;

/// Makes Priory's `clone` whole again when a filtered fetch in one of its worktrees made it
/// partial: it fetches every object the clone lacks, then unsets the keys. A clone never filtered
/// costs one config read. A partial clone serves no missing object to a clone of it, and a checkout
/// of a `--shared` clone of it has no remote to fetch one from.
pub fn fill_partial(clone: &Path) -> Result<(), String> {
    if partial(clone)?.is_empty() {
        return Ok(());
    }
    let fetching = fetching(clone);
    let _fetching = fetching
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    for _ in 0..ROUNDS {
        let keys = partial(clone)?;
        if keys.is_empty() {
            return Ok(());
        }
        let missing = missing(clone)?;
        // While a promisor is set, a download of a missing object may set the filter again.
        if missing.is_empty() {
            for key in keys {
                run(git(clone).args(["config", "--local", "--unset-all", &key]))?;
            }
        } else {
            fetch_missing(clone, &missing)?;
        }
    }
    match partial(clone)?.is_empty() {
        true => Ok(()),
        false => Err(format!(
            "{} is still a partial clone after {ROUNDS} rounds of fetching the objects it lacks",
            clone.display()
        )),
    }
}

/// The partial-clone keys set in `clone`'s own config.
fn partial(clone: &Path) -> Result<Vec<String>, String> {
    let mut read = git(clone);
    read.args(["config", "--local", "--name-only", "--get-regexp", PARTIAL]);
    let output = fed_within(&mut read, None, command_timeout())
        .map_err(|error| format!("{read:?}: {error}"))?
        .ok_or_else(|| format!("{read:?}: timed out"))?;
    // Git exits 1 when no key matches.
    if !output.status.success() && output.status.code() != Some(1) {
        return Err(format!(
            "{read:?}: {}",
            one_line(&String::from_utf8_lossy(&output.stderr))
        ));
    }
    let names = String::from_utf8_lossy(&output.stdout);
    Ok(names.lines().map(str::to_owned).collect())
}

/// Each object that a ref or a worktree's HEAD reaches and that `clone` lacks.
fn missing(clone: &Path) -> Result<Vec<String>, String> {
    let listed = run(git(clone).env("GIT_NO_LAZY_FETCH", "1").args([
        "rev-list",
        "--objects",
        "--all",
        "--missing=print",
    ]))?;
    let missing = listed.lines().filter_map(|line| line.strip_prefix('?'));
    Ok(missing.map(str::to_owned).collect())
}

/// Fetches `objects` by id from origin, with no filter.
fn fetch_missing(clone: &Path, objects: &[String]) -> Result<(), String> {
    let wanted: String = objects.iter().map(|object| format!("{object}\n")).collect();
    fed(
        git(clone)
            .args(["-c", "remote.origin.partialclonefilter="])
            .args(["-c", "fetch.negotiationAlgorithm=noop"])
            .args(["fetch", "--quiet", "--no-tags", "--no-write-fetch-head"])
            .args(["--recurse-submodules=no", "--stdin", "origin"]),
        Some(wanted.into_bytes()),
    )
    .map(drop)
}
