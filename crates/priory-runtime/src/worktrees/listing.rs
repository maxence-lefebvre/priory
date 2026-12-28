//! Task worktree folders: what each one is and the fetch of its clone.

use crate::runtime::{as_one, fetching, git, lost_lock, soon};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// A folder under `PRIORY_HOME/worktrees/<owner>/<name>/`, named for a task.
#[derive(Clone)]
pub struct Found {
    pub path: PathBuf,
    pub repo: String,
    pub name: String,
    /// Its entry in the clone, when the folder moved and its `.git` no longer leads there.
    pub(crate) entry: Option<PathBuf>,
}

impl Found {
    pub(super) fn git(&self) -> Command {
        let mut command = git(&self.path);
        if let Some(entry) = &self.entry {
            command
                .env("GIT_DIR", entry)
                .env("GIT_WORK_TREE", &self.path);
        }
        command
    }

    pub(super) fn clone_in(&self, home: &Path) -> PathBuf {
        home.join("repos").join(&self.repo)
    }

    pub(super) fn branch(&self) -> String {
        format!("priory/{}", self.name)
    }
}

/// Every task folder under `home/worktrees`.
pub fn found(home: &Path) -> Vec<Found> {
    let dirs = |path: &Path| -> Vec<(String, PathBuf)> {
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
    let mut all = Vec::new();
    for (owner, owner_path) in dirs(&home.join("worktrees")) {
        for (name, repo_path) in dirs(&owner_path) {
            for (task, path) in dirs(&repo_path) {
                all.push(Found {
                    path,
                    repo: format!("{owner}/{name}"),
                    name: task,
                    entry: None,
                });
            }
        }
    }
    all.sort_by(|a, b| a.path.cmp(&b.path));
    all
}

/// Fetches `origin` into Priory's clone of `repo` and refreshes `origin/HEAD`. A fetch that lost a
/// ref lock to another process fetches once more at once.
pub fn fetch(home: &Path, repo: &str) -> Result<(), String> {
    let clone = home.join("repos").join(repo);
    // Two fetches of one ref at a time would fail one of them.
    let fetching = fetching(&clone);
    let _fetching = fetching
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let _sweeping = crate::runtime::Sweeping::of(&clone);
    as_one(|| {
        // Callers read git's messages, which `LC_ALL=C` keeps in English.
        let fetch = || {
            soon(
                git(&clone)
                    .env("LC_ALL", "C")
                    .args(["fetch", "--quiet", "origin"]),
            )
        };
        fetch().or_else(|error| {
            if lost_lock(&error) {
                fetch()
            } else {
                Err(error)
            }
        })?;
        soon(git(&clone).args(["remote", "set-head", "origin", "--auto"])).map(drop)
    })
}
