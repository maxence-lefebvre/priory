//! Sizes and deletes of folders, and the scratch a stopped delete leaves.

use super::{Found, Mounts, mountinfo, no_repository, unmounted, unsettled, used};
use crate::runtime::{git, soon, unseal};
use std::collections::HashSet;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

/// The disk the folder takes, in bytes, without following symbolic links.
pub fn size(path: &Path) -> u64 {
    use std::os::unix::fs::MetadataExt;
    let Ok(meta) = fs::symlink_metadata(path) else {
        return 0;
    };
    let own = meta.blocks() * 512;
    if !meta.is_dir() {
        return own;
    }
    own + fs::read_dir(path)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| size(&entry.path()))
        .sum::<u64>()
}

/// The folders of `build` that exist in the worktree, each with the disk it takes in bytes, or why
/// none may go: the same checks as a retirement, on any branch, where untracked files inside `build`
/// do not count, and a process counts only when it uses that folder.
/// A folder in `skip`, or one that must stay, is left out. It walks every file, so call it off the
/// tick.
pub fn build_output(
    home: &Path,
    found: &Found,
    build: &[String],
    skip: &HashSet<PathBuf>,
) -> Result<Vec<(PathBuf, u64)>, String> {
    if let Some(reason) = unsettled(home, found, build, true)? {
        return Err(reason);
    }
    Ok(build
        .iter()
        .map(|folder| found.path.join(folder))
        .filter(|path| !skip.contains(path) && !used(path))
        .filter(|path| {
            let copies = ignored(found, path);
            deletable(found, path).is_ok()
                && no_repository(path, Some(&found.path), None, copies).is_ok()
        })
        .map(|path| {
            let bytes = size(&path);
            (path, bytes)
        })
        .collect())
}

/// Why the build folder `path` must stay: a symlink on the way leads out, a mount is at or under it,
/// it is in a nested repository or a submodule, or git tracks a file in it.
pub(super) fn deletable(found: &Found, path: &Path) -> Result<(), String> {
    let worktree = &found.path;
    let (Ok(root), Ok(rest)) = (fs::canonicalize(worktree), path.strip_prefix(worktree)) else {
        return Err(format!("{} is not inside the worktree", path.display()));
    };
    let real = fs::symlink_metadata(path).is_ok_and(|meta| meta.is_dir())
        && fs::canonicalize(path).ok() == Some(root.join(rest));
    if !real {
        return Err(format!(
            "{} is not a folder inside the worktree",
            path.display()
        ));
    }
    unmounted(path, &mountinfo)?;
    let nested = || Err(format!("{} is in a nested repository", path.display()));
    let within = || rest.ancestors().filter(|part| !part.as_os_str().is_empty());
    if within().any(|part| fs::symlink_metadata(worktree.join(part).join(".git")).is_ok()) {
        return nested();
    }
    let staged = soon(
        git(worktree)
            .args(["ls-files", "--stage", "-z", "--"])
            .args(within()),
    )?;
    let gitlink = |entry: &str| {
        entry
            .strip_prefix("160000 ")
            .and_then(|entry| entry.split_once('\t'))
            .is_some_and(|(_, at)| within().any(|part| part == Path::new(at)))
    };
    if staged.split('\0').any(gitlink) {
        return nested();
    }
    let tracked = soon(git(worktree).args(["ls-files", "--"]).arg(rest))?;
    if !tracked.is_empty() {
        return Err(format!("{} holds tracked files", path.display()));
    }
    Ok(())
}

/// Whether the worktree's git ignores the folder `path`, so a downloaded copy in it may go.
fn ignored(found: &Found, path: &Path) -> bool {
    let rest = path.strip_prefix(&found.path).unwrap_or(path);
    let mut check = git(&found.path);
    check.args(["check-ignore", "-q", "--"]).arg(rest);
    soon(&mut check).is_ok()
}

/// Why the folder `path`, already moved aside, must not be deleted: a mount is at or under it, or it
/// holds a git repository other than a downloaded copy, which the reclaim took only from an ignored
/// folder. It walks every file, so call it off the tick.
pub fn expendable(path: &Path) -> Result<(), String> {
    unmounted(path, &mountinfo)?;
    no_repository(path, None, None, true)
}

/// Deletes the folder `path`, which `expendable` allows. The `tmp` of a cargo target goes first, so
/// what a stopped delete leaves still has the tag that exempts the repositories in it.
pub fn discard(path: &Path) -> Result<(), String> {
    discard_under(path, &mountinfo)
}

fn discard_under(path: &Path, mounts: Mounts) -> Result<(), String> {
    // Whole, since a sealed folder would keep the `tmp` in it.
    unseal(path);
    let gone = |path: &Path| {
        // The walk takes a while, in which a mount can appear.
        unmounted(path, mounts)?;
        let _ = fs::remove_dir_all(path);
        match fs::symlink_metadata(path) {
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
            _ => Err(format!("cannot delete {}", path.display())),
        }
    };
    for scratch in scratches(path) {
        gone(&scratch)?;
    }
    gone(path)
}

/// The `tmp` of each cargo target at or under `path`, a worktree or a folder of one.
fn scratches(path: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut folders = vec![path.to_path_buf()];
    while let Some(folder) = folders.pop() {
        let scratch = scratch(Some(path), &folder);
        for entry in fs::read_dir(&folder).into_iter().flatten().flatten() {
            let path = entry.path();
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) && Some(&path) != scratch.as_ref()
            {
                folders.push(path);
            }
        }
        found.extend(scratch);
    }
    found
}

/// The `tmp` folder of a cargo target, where tests keep scratch files: in a folder with cargo's
/// tag, or in `target` beside the `Cargo.toml` of the worktree `root`, whose tag a failed delete took.
pub(super) fn scratch(root: Option<&Path>, path: &Path) -> Option<PathBuf> {
    let tag = path.join("CACHEDIR.TAG");
    let tmp = path.join("tmp");
    let tagged = || {
        fs::symlink_metadata(&tag).is_ok_and(|meta| meta.is_file())
            && fs::read_to_string(&tag).is_ok_and(|tag| {
                tag.starts_with("Signature: 8a477f597d28d172789f06886806bc55")
                    && tag.contains("created by cargo")
            })
    };
    let default = || {
        root.is_some_and(|root| {
            path == root.join("target")
                && fs::symlink_metadata(root.join("Cargo.toml")).is_ok_and(|meta| meta.is_file())
        })
    };
    let cargo =
        (tagged() || default()) && fs::symlink_metadata(&tmp).is_ok_and(|meta| meta.is_dir());
    cargo.then_some(tmp)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::worktrees::tests::{Home, detached, sh};
    use crate::worktrees::{dispose, removable, retire};
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;

    fn cargo_target(folder: &Path) {
        fs::create_dir_all(folder.join("tmp")).unwrap();
        let tag = "Signature: 8a477f597d28d172789f06886806bc55\n# created by cargo\n";
        fs::write(folder.join("CACHEDIR.TAG"), tag).unwrap();
    }

    #[test]
    fn a_stopped_delete_took_the_tmp_of_a_nested_cargo_target_first() {
        let (home, _found) = Home::new("stopped-delete");
        let path = home.0.join("gone");
        let nested = path.join("a/target");
        cargo_target(&nested);
        // A sealed target is no reason to fail.
        fs::set_permissions(&nested, fs::Permissions::from_mode(0o555)).unwrap();
        let checks = std::cell::Cell::new(0);
        let stops = || {
            checks.set(checks.get() + 1);
            match checks.get() {
                1 => Ok(Vec::new()),
                _ => Err(std::io::Error::other("stopped")),
            }
        };

        discard_under(&path, &stops).unwrap_err();

        assert!(!nested.join("tmp").exists() && nested.join("CACHEDIR.TAG").exists());
    }

    #[test]
    fn the_tmp_of_a_tracked_cargo_target_counts() {
        let (home, found) = Home::new("tracked-target");
        cargo_target(&found.path.join("kept"));
        sh(&found.path, &["add", "."]);
        sh(&found.path, &["commit", "-q", "-m", "b"]);
        let taken = detached(&home.0, &found, None, false).unwrap();
        sh(&taken.aside, &["init", "-q", "kept/tmp/n"]);

        let refused = dispose(&home.0, &taken).unwrap_err();

        assert!(refused.contains("holds a git repository"), "{refused}");
        let kept = fs::read_dir(home.0.join("trash")).unwrap().next().unwrap();
        assert!(kept.unwrap().path().join("kept/tmp/n/.git").exists());
    }

    #[test]
    fn the_tmp_of_a_nested_cargo_target_does_not_count() {
        let (home, found) = Home::new("nested-target");
        let nested = found.path.join("target/inner/target");
        cargo_target(&nested);
        sh(&nested, &["init", "-q", "tmp/n"]);
        assert_eq!(scratches(&found.path), [nested.join("tmp")]);
        sh(&nested, &["init", "-q", "beside"]);
        let refused = removable(&home.0, &found, false).unwrap_err();
        assert!(
            refused.ends_with("beside holds a git repository: it has no remote"),
            "{refused}"
        );
        fs::remove_dir_all(nested.join("beside")).unwrap();

        retire(&home.0, &found).unwrap();

        assert!(!found.path.exists() && !home.0.join("trash").exists());
    }

    #[test]
    fn a_repository_in_the_tmp_of_a_root_target_without_its_tag_does_not_count() {
        let (home, found) = Home::new("tagless-target");
        let tree = &found.path;
        fs::write(tree.join("Cargo.toml"), "[workspace]\n").unwrap();
        fs::write(tree.join(".gitignore"), "target\n/split/HEAD\nvendor\n").unwrap();
        sh(tree, &["add", "."]);
        sh(tree, &["commit", "-q", "-m", "cargo"]);
        fs::create_dir_all(tree.join("target/tmp/rt")).unwrap();
        sh(
            tree,
            &["init", "-q", "--bare", "target/tmp/rt/origin/repo.git"],
        );
        removable(&home.0, &found, false).unwrap();
        for kept in ["target/n", "vendor/n"] {
            sh(tree, &["init", "-q", kept]);
            let refused = removable(&home.0, &found, false).unwrap_err();
            let folder = tree.join(kept);
            assert_eq!(
                refused,
                format!(
                    "{} holds a git repository: it has no remote",
                    folder.display()
                )
            );
            fs::remove_dir_all(folder).unwrap();
        }

        retire(&home.0, &found).unwrap();

        assert!(!found.path.exists() && !home.0.join("trash").exists());
    }
}
