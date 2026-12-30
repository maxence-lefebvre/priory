//! Fetching the clones before a sweep, and the banner for a clone that fails to fetch.

use super::tried;
use priory_runtime::runtime::{lost_lock, remote_gone, timed_out};
use priory_runtime::worktrees::{self};
use std::path::{Path, PathBuf};

/// How long the sweep waits before it fetches again a clone whose fetch failed.
const RETRY: jiff::SignedDuration = jiff::SignedDuration::from_hours(1);

/// A clone whose last fetch failed, kept in `<home>/fetches/<owner>/<name>.json`.
#[derive(serde::Serialize, serde::Deserialize)]
pub(super) struct Failing {
    since: jiff::Timestamp,
    tried: jiff::Timestamp,
    error: String,
    /// Whether git said the remote repository is missing.
    #[serde(default)]
    gone: bool,
}

fn failing_file(home: &Path, repo: &str) -> PathBuf {
    home.join("fetches").join(format!("{repo}.json"))
}

pub(super) fn failing(home: &Path, repo: &str) -> Option<Failing> {
    serde_json::from_slice(&std::fs::read(failing_file(home, repo)).ok()?).ok()
}

/// The key of `TRIED` for the last good fetch of `repo`.
pub(super) fn fetched(home: &Path, repo: &str) -> PathBuf {
    home.join("fetches").join(repo)
}

/// Fetches the clone of each of `repos` and returns those it did not fetch. A clone whose fetch
/// failed is logged once, kept as failing, and fetched again only an hour after its last try. A
/// fetch that lost a ref lock twice waits for the next sweep, kept as it was. A failure of a
/// repository with no worktree left is forgotten.
pub(super) fn fetch(home: &Path, repos: &[String], now: jiff::Timestamp) -> Vec<String> {
    let now = jiff::Timestamp::from_second(now.as_second()).unwrap_or(now);
    let mut unfetched = Vec::new();
    let mut hung = false;
    let mut oldest: Vec<&String> = repos.iter().collect();
    {
        let tried = tried();
        oldest.sort_by_key(|repo| tried.get(&home.join("repos").join(repo)).copied());
    }
    for repo in oldest {
        // One timeout says the network hangs: the other clones wait for the next sweep.
        if hung {
            // Its refs from an earlier sweep still say what merged.
            let fresh = tried().contains_key(&fetched(home, repo));
            if !fresh {
                unfetched.push(repo.clone());
            }
            continue;
        }
        let failed = failing(home, repo);
        if failed
            .as_ref()
            .is_some_and(|failed| failed.tried + RETRY > now)
        {
            unfetched.push(repo.clone());
            continue;
        }
        let file = failing_file(home, repo);
        tried().insert(
            home.join("repos").join(repo),
            priory_runtime::clock::instant(),
        );
        let outcome = worktrees::fetch(home, repo);
        if outcome.is_ok() {
            tried().insert(fetched(home, repo), priory_runtime::clock::instant());
        }
        match outcome {
            Ok(()) if failed.is_some() => {
                let _ = std::fs::remove_file(&file);
                eprintln!("priory daemon: fetching {repo} works again");
            }
            Ok(()) => {}
            Err(error) if lost_lock(&error) => {
                eprintln!(
                    "priory daemon: fetching {repo}: another fetch moved its refs; the next sweep tries again"
                );
                unfetched.push(repo.clone());
            }
            Err(error) => {
                hung = timed_out(&error);
                if failed.is_none() {
                    eprintln!(
                        "priory daemon: fetching {repo}: {error}; the sweep tries it again every hour"
                    );
                }
                let failing = Failing {
                    since: failed.map_or(now, |failed| failed.since),
                    tried: now,
                    error: git_error(&error),
                    gone: remote_gone(&error),
                };
                let written = std::fs::create_dir_all(file.parent().expect("a repo has an owner"))
                    .and_then(|()| {
                        std::fs::write(&file, serde_json::to_vec(&failing).expect("serializes"))
                    });
                if let Err(written) = written {
                    eprintln!("priory daemon: recording {}: {written}", file.display());
                }
                unfetched.push(repo.clone());
            }
        }
    }
    for (repo, file) in failing_files(home) {
        if !repos.contains(&repo) {
            let _ = std::fs::remove_file(file);
        }
    }
    unfetched
}

/// The first line git printed, without the command `run` puts first.
fn git_error(error: &str) -> String {
    let first = error.lines().next().unwrap_or_default();
    first
        .split_once("\": ")
        .map_or(first, |(_, said)| said)
        .to_owned()
}

/// Each `owner/name` with a failing fetch on record, and its file.
fn failing_files(home: &Path) -> Vec<(String, PathBuf)> {
    let read = |dir: &Path| {
        std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| {
                (
                    entry.file_name().to_string_lossy().into_owned(),
                    entry.path(),
                )
            })
            .collect::<Vec<_>>()
    };
    let mut found = Vec::new();
    for (owner, dir) in read(&home.join("fetches")) {
        for (file, path) in read(&dir) {
            if let Some(name) = file.strip_suffix(".json") {
                found.push((format!("{owner}/{name}"), path));
            }
        }
    }
    found.sort();
    found
}

/// One line per repository whose clone fails to fetch while it still has worktrees: since when,
/// git's error, and the folders to remove when git said its remote is missing. Joined by `; `.
pub fn fetch_banner(home: &Path) -> Option<String> {
    let lines: Vec<String> = failing_files(home)
        .into_iter()
        .filter(|(repo, _)| home.join("worktrees").join(repo).is_dir())
        .filter_map(|(repo, _)| {
            let failed = failing(home, &repo)?;
            let line = format!(
                "fetching {repo} fails since {}: {}; the sweep tries it again every hour",
                failed.since, failed.error
            );
            if !failed.gone {
                return Some(line);
            }
            Some(format!(
                "{line}. If its remote is gone, remove {} and {}",
                home.join("worktrees").join(&repo).display(),
                home.join("repos").join(&repo).display()
            ))
        })
        .collect();
    (!lines.is_empty()).then(|| lines.join("; "))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sweep::tests::Home;
    use priory_runtime::runtime;
    use std::process::Command;
    use std::time::Duration;

    #[test]
    fn a_fetch_that_hangs_leaves_the_other_clones_for_the_next_sweep() {
        let home = Home::new("hung-fetch");
        let config = home.dir.join("repos/o/r/.git/config");
        std::fs::remove_file(&config).unwrap();
        runtime::run(Command::new("mkfifo").arg(&config)).unwrap();
        let repos = ["o/r".to_owned(), "o/other".to_owned()];
        let started = priory_runtime::clock::stopwatch();

        let unfetched = fetch(&home.dir, &repos, priory_runtime::clock::wall());

        assert_eq!(unfetched, repos);
        assert!(started.elapsed() < Duration::from_secs(45));
        assert!(
            failing(&home.dir, "o/r")
                .unwrap()
                .error
                .contains("timed out after 30s")
        );
        assert!(failing(&home.dir, "o/other").is_none(), "it was not tried");
    }
}
