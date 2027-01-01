use super::*;

/// The checkout of `repo` that the count of runbook `slug` keeps, `<home>/counts/<slug>`, at the
/// head of its default branch: cloned once, then fetched and reset before each count, with no change
/// of its own. Ignored files, such as installed packages, stay between counts. A checkout of another
/// repository, once the count file names a new one, is cloned again. Returns its folder, the commit
/// and the branch's name.
pub fn count_checkout(
    home: &Path,
    repo: &str,
    slug: &str,
) -> Result<(PathBuf, String, String), String> {
    check_repo(repo)?;
    let plain = slug.starts_with(|char: char| char.is_ascii_lowercase())
        && slug
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-');
    if !plain {
        return Err(format!("{slug} is no runbook slug"));
    }
    let counts = home.join("counts");
    let path = counts.join(slug);
    let url = github(repo);
    // The URL as cloned, before any `insteadOf` rewrites it. A checkout with no origin is cloned
    // again too.
    let origin = || run(git(&path).args(["config", "--get", "remote.origin.url"]));
    if !path.join(".git").exists() || !origin().is_ok_and(|origin| origin.trim() == url) {
        // A slug has no dot, so no runbook's checkout is ever named this.
        let partial = counts.join(format!(".{slug}.partial"));
        let _ = fs::remove_dir_all(&partial);
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&counts).map_err(|error| error.to_string())?;
        run(Command::new("git")
            .args(["clone", "--quiet", "--no-checkout"])
            .arg(&url)
            .arg(&partial))?;
        fs::rename(&partial, &path).map_err(|error| error.to_string())?;
    }
    soon(
        git(&path)
            .env("LC_ALL", "C")
            .args(["fetch", "--quiet", "--prune", "origin"]),
    )?;
    soon(git(&path).args(["remote", "set-head", "origin", "--auto"]))?;
    let head = run(git(&path).args(["rev-parse", "--abbrev-ref", "origin/HEAD"]))?;
    let branch = head.trim().trim_start_matches("origin/").to_owned();
    run(git(&path).args(["checkout", "--quiet", "--force", "--detach", "origin/HEAD"]))?;
    run(git(&path).args(["clean", "--quiet", "-fd"]))?;
    let commit = run(git(&path).args(["rev-parse", "HEAD"]))?
        .trim()
        .to_owned();
    Ok((path, commit, branch))
}
