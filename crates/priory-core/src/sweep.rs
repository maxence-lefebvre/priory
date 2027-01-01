mod builds;
mod fetching;
mod judging;
mod limits;
mod reclaim;
mod records;
mod sweeping;

use builds::*;
pub use fetching::*;
use judging::*;
pub use limits::*;
pub use reclaim::*;
pub use records::*;
pub(crate) use sweeping::*;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::trace::Trace;
    use priory_factory::factory::Factory;
    use priory_runtime::runtime::{self, remove_sealed};
    use rusqlite::Connection;
    use std::collections::BTreeMap;
    use std::path::{Path, PathBuf};
    use std::time::Duration;

    /// A home with a clone of `o/r` and the worktree of each task it adds, removed on drop.
    pub(super) struct Home {
        pub(super) dir: PathBuf,
        pub(super) db: Connection,
        pub(super) factory: Factory,
        pub(super) reclaim: Reclaim,
        pub(super) sweeping: Sweeping,
    }

    impl Home {
        pub(super) fn new(name: &str) -> Home {
            let dir =
                std::env::temp_dir().join(format!("priory-reclaim-{name}-{}", std::process::id()));
            remove_sealed(&dir);
            let clone = dir.join("repos/o/r");
            std::fs::create_dir_all(&clone).unwrap();
            std::fs::write(
                dir.join("factory.toml"),
                "name = \"demo\"\n[repos.\"o/r\"]\nbuild = [\"target\"]\n",
            )
            .unwrap();
            git(&clone, &["init", "-q"]);
            std::fs::write(clone.join("a.txt"), "a\n").unwrap();
            git(&clone, &["add", "."]);
            git(&clone, &["commit", "-q", "-m", "a"]);
            let factory = priory_factory::factory::load(&dir).0;
            Home {
                db: crate::state::memory(),
                factory,
                reclaim: Reclaim::default(),
                sweeping: Sweeping::default(),
                dir,
            }
        }

        /// Adds `task` in `state` with its worktree, which holds build output, and returns the worktree.
        pub(super) fn task(&self, task: i64, state: &str) -> PathBuf {
            let tree = self.dir.join(format!("worktrees/o/r/{task}"));
            let branch = format!("priory/{task}");
            git(
                &self.dir.join("repos/o/r"),
                &[
                    "worktree",
                    "add",
                    "-q",
                    "-b",
                    &branch,
                    tree.to_str().unwrap(),
                ],
            );
            std::fs::create_dir_all(tree.join("target/debug")).unwrap();
            std::fs::write(tree.join("target/debug/lib.rlib"), "built").unwrap();
            self.db
                .execute(
                    "INSERT INTO tasks (id, key, workflow, step, state, trigger, source, worktree)
                     VALUES (?1, 'cli:' || ?1, 'build', 'code', ?2, 'cli', 'a', ?3)",
                    rusqlite::params![task, state, tree.to_str()],
                )
                .unwrap();
            tree
        }

        /// Reloads the factory with `build = []`.
        pub(super) fn opt_out(&mut self) {
            let text = "name = \"demo\"\n[repos.\"o/r\"]\nbuild = []\n";
            std::fs::write(self.dir.join("factory.toml"), text).unwrap();
            self.factory = priory_factory::factory::load(&self.dir).0;
        }

        /// Ticks as the daemon does and returns whether it retires.
        pub(super) fn tick(&mut self, due: bool, under: bool) -> bool {
            let trace = Trace {
                factory: &self.factory,
                revision: None,
                machine: None,
                runner: None,
                usage: |_, _| None,
            };
            self.reclaim
                .tick(&mut self.db, &self.factory, &self.dir, &trace, due, || {
                    under
                })
                .unwrap();
            self.reclaim.retires()
        }

        /// Runs a due tick and waits for the walk it starts. The next tick takes its first folder.
        pub(super) fn walk(&mut self) {
            self.tick(true, true);
            let walk = self.reclaim.walk.as_ref().expect("a walk runs");
            until(|| walk.is_finished());
        }

        /// Waits for the delete in flight.
        pub(super) fn deleted(&self) {
            let delete = self.reclaim.delete.as_ref().expect("a delete runs");
            until(|| delete.thread.is_finished());
        }

        pub(super) fn traced(&self) -> i64 {
            self.db
                .query_row(
                    "SELECT count(*) FROM trace WHERE type = 'factory.worktree.reclaimed'",
                    [],
                    |row| row.get(0),
                )
                .unwrap()
        }

        /// One tick of the sweep, on a disk that is short. Returns whether the sweep ended.
        pub(super) fn sweep_tick(&mut self) -> bool {
            self.sweeping
                .tick(&self.db, &self.factory, &self.dir, || true)
                .unwrap()
        }

        pub(super) fn start_sweep(&mut self) -> bool {
            self.sweeping
                .start(&self.db, &self.factory, &self.dir)
                .unwrap()
        }

        /// Runs a sweep to its end.
        pub(super) fn sweep(&mut self) {
            assert!(self.start_sweep());
            let deadline = priory_runtime::clock::stopwatch() + Duration::from_secs(60);
            while !self.sweep_tick() {
                assert!(
                    priory_runtime::clock::stopwatch() < deadline,
                    "the sweep does not end"
                );
                std::thread::sleep(Duration::from_millis(5));
            }
        }

        /// Runs a retirement to its end.
        pub(super) fn retire(&mut self) {
            self.sweeping.retire(&self.db).unwrap();
            let deadline = priory_runtime::clock::stopwatch() + Duration::from_secs(60);
            while self.sweeping.busy() {
                assert!(
                    priory_runtime::clock::stopwatch() < deadline,
                    "the retirement does not end"
                );
                self.sweep_tick();
                std::thread::sleep(Duration::from_millis(5));
            }
        }

        /// Ticks once after a walk and asserts that nothing goes.
        pub(super) fn keeps(&mut self, tree: &Path) {
            self.tick(false, true);
            assert!(self.reclaim.delete.is_none());
            assert!(tree.join("target/debug/lib.rlib").exists());
        }
    }

    impl Drop for Home {
        fn drop(&mut self) {
            remove_sealed(&self.dir);
        }
    }

    pub(super) fn until(done: impl Fn() -> bool) {
        let deadline = priory_runtime::clock::stopwatch() + Duration::from_secs(20);
        while !done() {
            assert!(priory_runtime::clock::stopwatch() < deadline, "timed out");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    pub(super) fn git(dir: &Path, args: &[&str]) {
        let out = runtime::git(dir)
            .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
            .args(["-c", "commit.gpgsign=false"])
            // Detached maintenance would outlive a commit and occupy the worktree.
            .args(["-c", "maintenance.auto=false"])
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "{args:?}: {out:?}");
    }

    /// Walks, then takes the first folder and waits for its delete and the tick after it.
    pub(super) fn take(home: &mut Home) {
        home.walk();
        home.tick(false, true);
        home.deleted();
        home.tick(false, true);
    }

    pub(super) fn ignoring_target(name: &str) -> Home {
        let home = Home::new(name);
        std::fs::write(home.dir.join("repos/o/r/.git/info/exclude"), "target\n").unwrap();
        git(
            &home.dir.join("repos/o/r"),
            &["update-ref", "refs/remotes/origin/main", "HEAD"],
        );
        // An origin that has the default branch alone.
        git(
            &home.dir,
            &["clone", "-q", "--bare", "repos/o/r", "origin.git"],
        );
        let origin = home.dir.join("origin.git");
        git(
            &home.dir.join("repos/o/r"),
            &["remote", "add", "origin", origin.to_str().unwrap()],
        );
        home
    }

    /// The reasons of the desk's rows, by the last part of each path.
    pub(super) fn rows(home: &Home) -> BTreeMap<String, String> {
        stays(&home.db, &home.dir)
            .unwrap()
            .into_iter()
            .map(|(path, _, reason)| (path.rsplit('/').next().unwrap().to_owned(), reason))
            .collect()
    }
}
