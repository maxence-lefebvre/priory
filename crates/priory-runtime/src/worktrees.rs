//! The worktrees of tasks under `PRIORY_HOME`: what each one is, when it can go and how it goes.

mod copies;
mod deletion;
mod disposal;
mod entry;
mod holds;
mod listing;
mod mounts;
mod processes;
mod reclaim;
mod repositories;
mod unmade;
mod verdicts;

use copies::*;
pub use deletion::*;
pub use disposal::*;
pub use entry::*;
pub use holds::*;
pub use listing::*;
pub use mounts::*;
use processes::*;
pub use processes::{OCCUPIED, named, occupant_of};
pub use reclaim::*;
use repositories::*;
pub use unmade::*;
pub use verdicts::*;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::remove_sealed;
    use crate::runtime::{git, run};
    use std::fs;
    use std::path::{Path, PathBuf};

    /// A home with a clone of `o/n` and task 1's worktree, which ignores `target` and `HEAD`.
    pub(super) struct Home(pub(super) PathBuf);

    impl Drop for Home {
        fn drop(&mut self) {
            remove_sealed(&self.0);
        }
    }

    impl Home {
        pub(super) fn new(name: &str) -> (Home, Found) {
            let dir =
                std::env::temp_dir().join(format!("priory-removal-{name}-{}", std::process::id()));
            remove_sealed(&dir);
            let clone = dir.join("repos/o/n");
            fs::create_dir_all(clone.join("fixture/refs")).unwrap();
            fs::create_dir_all(clone.join("fixture/objects")).unwrap();
            for file in ["HEAD", "refs/a", "objects/a"] {
                fs::write(clone.join("fixture").join(file), "x\n").unwrap();
            }
            fs::write(clone.join(".gitignore"), "target\n/split/HEAD\n").unwrap();
            let path = dir.join("worktrees/o/n/1");
            sh(&clone, &["init", "-q"]);
            sh(&clone, &["add", "."]);
            sh(&clone, &["commit", "-q", "-m", "a"]);
            let tree = path.to_str().unwrap();
            sh(&clone, &["worktree", "add", "-q", "-b", "priory/1", tree]);
            let found = Found {
                path,
                repo: "o/n".to_owned(),
                name: "1".to_owned(),
                entry: None,
            };
            (Home(dir), found)
        }
    }

    /// Gives the clone of `home` an origin, so a start on a new branch fetches it.
    pub(super) fn with_origin(home: &Home) {
        let clone = home.0.join("repos/o/n");
        let origin = home.0.join("origin.git");
        let (clone_at, origin_at) = (clone.to_str().unwrap(), origin.to_str().unwrap());
        sh(&home.0, &["clone", "-q", "--bare", clone_at, origin_at]);
        sh(&clone, &["remote", "add", "origin", origin_at]);
        sh(&clone, &["fetch", "-q", "origin"]);
        sh(&clone, &["remote", "set-head", "origin", "--auto"]);
    }

    pub(super) fn detached(
        home: &Path,
        found: &Found,
        tip: Option<&str>,
        branch: bool,
    ) -> Result<Taken, String> {
        let mut taken = take(home, found)?;
        detach(home, &mut taken, tip, branch)?;
        Ok(taken)
    }

    pub(super) fn sh(dir: &Path, args: &[&str]) {
        run(git(dir)
            .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
            .args(["-c", "commit.gpgsign=false"])
            // Detached maintenance would outlive a commit and occupy the worktree.
            .args(["-c", "maintenance.auto=false"])
            .args(args))
        .unwrap();
    }

    /// The change `late` makes in the worktree after its walk keeps it whole, for `reason`.
    pub(super) fn kept_by(name: &str, reason: &str, late: impl FnOnce(&Found)) {
        let (home, found) = Home::new(name);
        removable(&home.0, &found, false).unwrap();
        let tip = run(git(&found.path).args(["rev-parse", "HEAD"])).unwrap();
        late(&found);

        let refused = detached(&home.0, &found, Some(tip.trim()), true)
            .err()
            .unwrap();

        assert!(refused.contains(reason), "{refused}");
        assert!(found.path.join("fixture/HEAD").exists());
        assert!(home.0.join("repos/o/n/.git/worktrees/1").exists());
    }

    /// Whether a folder in the trash of `home` holds `file`.
    pub(super) fn in_trash(home: &Path, file: &str) -> bool {
        let trash = fs::read_dir(home.join("trash"));
        let mut kept = trash.into_iter().flatten().flatten();
        kept.any(|entry| entry.path().join(file).exists())
    }
}
