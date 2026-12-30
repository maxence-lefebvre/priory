//! Which idle worktrees the reclaim may take build output from, and the walk that checks them.

use super::{Output, task_of};
use priory_factory::factory::Factory;
use priory_runtime::worktrees::{self, Found};
use rusqlite::Connection;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread::JoinHandle;

/// Whether nothing of a task can be at work in its worktree: no live run and no memory grant.
const UNUSED: &str =
    "NOT EXISTS (SELECT 1 FROM runs WHERE runs.task = tasks.id AND runs.ended IS NULL)
     AND NOT EXISTS (SELECT 1 FROM grants WHERE grants.task = tasks.id)";

/// Why the worktree of `task` cannot go now: its state left `states`, a quoted list, or it is in use.
pub(super) fn busy(db: &Connection, task: i64, states: &str) -> rusqlite::Result<Option<String>> {
    let free = db
        .prepare(&format!(
            "SELECT 1 FROM tasks WHERE id = ?1 AND state IN ({states}) AND {UNUSED}"
        ))?
        .exists([task])?;
    Ok((!free).then(|| format!("task {task} has a live run or a memory grant, or left its state")))
}

/// The idle tasks and their worktree paths, longest idle first.
pub(super) fn idle(db: &Connection) -> rusqlite::Result<Vec<(i64, String)>> {
    db.prepare(&format!(
        "SELECT id, worktree FROM tasks
         WHERE state IN ('done', 'dropped', 'held', 'asleep') AND worktree IS NOT NULL
           AND {UNUSED} ORDER BY changed, id"
    ))?
    .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
    .collect()
}

/// Each idle task's worktree with the build folders its repository names, longest idle first. A
/// worktree with a `Cargo.toml` defaults to `target`.
pub(super) fn idle_build(
    db: &Connection,
    factory: &Factory,
    home: &Path,
) -> rusqlite::Result<Vec<(i64, Found, Vec<String>)>> {
    let mut found = worktrees::found(home);
    let mut worktrees = Vec::new();
    for (task, worktree) in idle(db)? {
        let Some(at) = found.iter().position(|found| {
            found.path.to_str() == Some(&worktree) && task_of(found) == Some(task)
        }) else {
            continue;
        };
        let found = found.swap_remove(at);
        if let Some(build) = build_of(factory, &found) {
            worktrees.push((task, found, build));
        }
    }
    Ok(worktrees)
}

/// The build folders of the worktree, `target` by default when it has a `Cargo.toml`.
pub(super) fn build_of(factory: &Factory, found: &Found) -> Option<Vec<String>> {
    match factory.build(&found.repo) {
        Some(build) => Some(build.to_vec()),
        None => found
            .path
            .join("Cargo.toml")
            .is_file()
            .then(|| vec![String::from("target")]),
    }
}

/// Lists and sizes the build folders of `worktrees` on a thread, largest first.
/// It skips the folders `elsewhere`.
pub(super) fn walk(
    home: &Path,
    worktrees: Vec<(i64, Found, Vec<String>)>,
    elsewhere: HashSet<PathBuf>,
) -> JoinHandle<Vec<Output>> {
    let home = home.to_path_buf();
    priory_runtime::clock::spawn(move || {
        let mut outputs = Vec::new();
        for (task, found, build) in worktrees {
            let Ok(folders) = worktrees::build_output(&home, &found, &build, &elsewhere) else {
                continue;
            };
            let found = Arc::new(found);
            outputs.extend(folders.into_iter().map(|(path, bytes)| Output {
                task,
                found: found.clone(),
                build: build.clone(),
                path,
                bytes,
            }));
        }
        // Stable, so equal sizes keep the longest idle first.
        outputs.sort_by_key(|output| std::cmp::Reverse(output.bytes));
        outputs
    })
}

#[cfg(test)]
mod tests {
    use crate::sweep::tests::{Home, git, until};
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::time::Duration;

    #[test]
    fn reclaim_keeps_a_worktree_changed_after_the_walk() {
        let mut home = Home::new("changed");
        let tree = home.task(1, "asleep");
        home.walk();
        std::fs::write(tree.join("a.txt"), "edited\n").unwrap();
        home.keeps(&tree);
    }

    #[test]
    fn reclaim_takes_the_build_output_of_a_sleeping_tasks_worktree_on_another_branch() {
        let mut home = Home::new("stacked");
        let tree = home.task(1, "asleep");
        git(&tree, &["switch", "-q", "-c", "priory/1-top"]);
        home.walk();
        home.tick(false, true);
        home.deleted();
        assert!(!tree.join("target").exists());
        assert!(tree.join("a.txt").exists());
    }

    /// Starts `sleep` in `tree`, through `sh -c` with `redirect`, and waits until it runs.
    fn sleeping(tree: &Path, redirect: &str) -> std::process::Child {
        let process = Command::new("sh")
            .args(["-c", &format!("exec sleep 60 {redirect}")])
            .current_dir(tree)
            .spawn()
            .unwrap();
        let comm = PathBuf::from(format!("/proc/{}/comm", process.id()));
        until(|| std::fs::read_to_string(&comm).is_ok_and(|comm| comm.trim() == "sleep"));
        process
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn reclaim_takes_the_build_output_of_a_worktree_a_process_sits_in_outside_it() {
        let mut home = Home::new("process");
        let tree = home.task(1, "done");
        let mut process = sleeping(&tree, "");
        home.walk();
        home.tick(false, true);
        home.deleted();
        assert!(!tree.join("target").exists());
        process.kill().unwrap();
        process.wait().unwrap();
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn reclaim_keeps_a_build_folder_a_process_opened_a_file_in_after_the_walk() {
        let mut home = Home::new("process-file");
        let tree = home.task(1, "done");
        home.walk();
        let mut process = sleeping(&tree, "3<target/debug/lib.rlib");
        home.keeps(&tree);
        process.kill().unwrap();
        process.wait().unwrap();
    }

    #[test]
    fn reclaim_keeps_a_worktree_whose_task_revived_after_the_walk() {
        for state in ["ready", "running"] {
            let mut home = Home::new(state);
            let tree = home.task(1, "done");
            home.walk();
            home.db
                .execute("UPDATE tasks SET state = ?1 WHERE id = 1", [state])
                .unwrap();
            home.keeps(&tree);
        }
    }

    #[test]
    fn reclaim_keeps_a_worktree_whose_task_has_a_live_run_after_the_walk() {
        let mut home = Home::new("run");
        let tree = home.task(1, "asleep");
        home.walk();
        home.db
            .execute(
                "INSERT INTO runs (task, step, tmux, session) VALUES (1, 'code', 't', 's')",
                [],
            )
            .unwrap();
        home.keeps(&tree);
    }

    #[test]
    fn reclaim_keeps_a_worktree_with_an_untracked_file_outside_the_build_folder() {
        let mut home = Home::new("untracked");
        let tree = home.task(1, "asleep");
        std::fs::write(tree.join("notes.txt"), "mine\n").unwrap();
        home.walk();
        home.keeps(&tree);

        std::fs::remove_file(tree.join("notes.txt")).unwrap();
        home.walk();
        std::fs::write(tree.join("notes.txt"), "mine\n").unwrap();
        home.keeps(&tree);
    }

    #[test]
    fn reclaim_skips_a_repository_with_an_empty_build_list() {
        let mut home = Home::new("opt-out");
        let tree = home.task(1, "asleep");
        // A committed Cargo.toml and an ignored target, so only the empty list keeps it.
        std::fs::write(tree.join("Cargo.toml"), "").unwrap();
        std::fs::write(tree.join(".gitignore"), "target\n").unwrap();
        git(&tree, &["add", "Cargo.toml", ".gitignore"]);
        git(&tree, &["commit", "-q", "-m", "cargo"]);
        home.opt_out();
        home.walk();
        home.keeps(&tree);
    }

    #[test]
    fn reclaim_stops_when_the_repository_opts_out_after_the_walk() {
        let mut home = Home::new("reload");
        let tree = home.task(1, "asleep");
        home.walk();
        home.opt_out();
        home.keeps(&tree);
    }

    #[test]
    fn reclaim_never_takes_a_blocked_or_failed_task() {
        for state in ["blocked", "failed"] {
            let mut home = Home::new(state);
            let tree = home.task(1, state);
            home.walk();
            home.keeps(&tree);

            // A task that turns blocked or failed after the walk keeps its output too.
            home.db
                .execute("UPDATE tasks SET state = 'asleep' WHERE id = 1", [])
                .unwrap();
            home.walk();
            home.db
                .execute("UPDATE tasks SET state = ?1 WHERE id = 1", [state])
                .unwrap();
            home.keeps(&tree);
        }
    }

    #[test]
    fn the_walk_leaves_the_index_of_a_worktree_alone() {
        use std::os::unix::fs::MetadataExt;
        let mut home = Home::new("index");
        let tree = home.task(1, "asleep");
        let index = home.dir.join("repos/o/r/.git/worktrees/1/index");
        let before = std::fs::metadata(&index).unwrap().ino();
        // A new timestamp with the same content, which a plain status writes into the index.
        std::fs::File::open(tree.join("a.txt"))
            .and_then(|file| file.set_modified(std::time::UNIX_EPOCH + Duration::from_secs(1)))
            .unwrap();
        home.walk();
        assert_eq!(std::fs::metadata(&index).unwrap().ino(), before);
    }
}
