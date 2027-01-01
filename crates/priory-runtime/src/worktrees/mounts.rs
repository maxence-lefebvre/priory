//! The mount table, and orphan checkouts cleared only when nothing is mounted under them.

use super::{WALK, discard_aside, no_repository, slow_walk};
use crate::room::{TOOL, tool};
use crate::runtime::{ORPHAN_WAITS, fed_raw_within, loop_left, move_aside};
use std::fs;
use std::os::unix::ffi::OsStringExt;
use std::path::{Path, PathBuf};

/// As `no_repository` for a worktree without its gitdir, whose own `.git` does not count.
fn orphan_without_repository(path: &Path) -> Result<(), String> {
    let deadline = crate::clock::stopwatch() + WALK;
    let unread = |error| format!("cannot read {}: {error}", path.display());
    for entry in fs::read_dir(path).map_err(unread)? {
        if crate::clock::stopwatch() >= deadline {
            return Err(slow_walk(path));
        }
        let entry = entry.map_err(unread)?;
        if entry.file_name() != ".git" && entry.file_type().map_err(unread)?.is_dir() {
            no_repository(&entry.path(), Some(path), Some(deadline), false)?;
        }
    }
    Ok(())
}

/// Clears the place of the worktree `path` without its gitdir: deletes it, or moves it to the trash
/// and logs why when it holds a repository or cannot go.
pub(crate) fn clear_orphan(home: &Path, path: &Path, mounts: Mounts) -> Result<(), String> {
    let checked = orphan_without_repository(path);
    // The walk takes a while, in which a mount can appear.
    unmounted(path, mounts).map_err(|reason| format!("{ORPHAN_WAITS}{reason}"))?;
    if checked.is_ok() {
        discard_aside(home, path);
    }
    if path.exists() {
        let to = move_aside(home, path)?;
        let why = checked
            .err()
            .unwrap_or_else(|| "it cannot move to the reclaim folder".to_owned());
        eprintln!(
            "priory daemon: moved {}, which has no entry in its clone, to {}: {why}",
            path.display(),
            to.display()
        );
    }
    Ok(())
}

/// Reads a `mountinfo` table.
pub(super) type Mounts<'a> = &'a dyn Fn() -> std::io::Result<Vec<u8>>;

pub(crate) fn mountinfo() -> std::io::Result<Vec<u8>> {
    if cfg!(target_os = "macos") {
        let listed = fed_raw_within(&mut tool("mount", &[]), None, TOOL.min(loop_left()));
        return mountinfo_of_mount(&listed.map_err(std::io::Error::other)?);
    }
    fs::read("/proc/self/mountinfo")
}

/// A `mountinfo` table from the text of macOS `mount`, such as `/dev/disk3s1 on /w/a b (apfs, local)`.
/// Either name may hold ` on `, so each place it can split gives a mount point.
fn mountinfo_of_mount(listed: &[u8]) -> std::io::Result<Vec<u8>> {
    const ON: &[u8] = b" on ";
    const DATA: &[u8] = b"/System/Volumes/Data";
    let mut table = Vec::new();
    for line in listed.split(|byte| *byte == b'\n') {
        let end = line.windows(2).rposition(|pair| pair == b" (");
        let line = &line[..end.unwrap_or(line.len())];
        for at in (0..line.len()).filter(|at| line[*at..].starts_with(ON)) {
            let point = &line[at + ON.len()..];
            // The data volume's folders are also at the root, where worktrees see them.
            for point in [Some(point), point.strip_prefix(DATA)]
                .into_iter()
                .flatten()
            {
                table.extend_from_slice(b"0 0 0:0 / ");
                for byte in point {
                    match byte {
                        b' ' | b'\t' | b'\\' => table.extend(format!("\\{byte:03o}").bytes()),
                        byte => table.push(*byte),
                    }
                }
                table.push(b'\n');
            }
        }
    }
    // The root is always mounted.
    if table.is_empty() {
        return Err(std::io::Error::other("mount listed nothing"));
    }
    Ok(table)
}

/// Refuses a folder with a mount at or under it, which a rename carries along and a delete empties.
pub(crate) fn unmounted(path: &Path, mounts: Mounts) -> Result<(), String> {
    let unread = |error| format!("cannot check {} for mounts: {error}", path.display());
    let real = fs::canonicalize(path).map_err(unread)?;
    let table = mounts().map_err(unread)?;
    match mount_under(&table, &real) {
        Some(mount) => Err(format!("{} is a mount", mount.display())),
        None => Ok(()),
    }
}

/// The first mount point at or under `path` in a `mountinfo` table.
fn mount_under(table: &[u8], path: &Path) -> Option<PathBuf> {
    mount_points(table).find(|point| point.starts_with(path))
}

/// Every mount point strictly under the real path `path`, from this host's mount table.
pub fn mounts_under(path: &Path) -> std::io::Result<Vec<PathBuf>> {
    let table = mountinfo()?;
    Ok(mount_points(&table)
        .filter(|point| point.starts_with(path) && point != path)
        .collect())
}

/// The mount points of a `mountinfo` table.
fn mount_points(table: &[u8]) -> impl Iterator<Item = PathBuf> + '_ {
    table
        .split(|byte| *byte == b'\n')
        .filter_map(|line| line.split(|byte| *byte == b' ').nth(4))
        .map(|point| PathBuf::from(std::ffi::OsString::from_vec(unescaped(point))))
}

/// `field` with each `\` and 3 octal digits, as the kernel writes a space, back to its byte.
fn unescaped(field: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(field.len());
    let mut rest = field;
    while let Some((first, after)) = rest.split_first() {
        let octal = (*first == b'\\')
            .then(|| after.get(..3))
            .flatten()
            .filter(|digits| digits.iter().all(|digit| (b'0'..=b'7').contains(digit)))
            .and_then(|digits| u8::from_str_radix(std::str::from_utf8(digits).ok()?, 8).ok());
        bytes.push(octal.unwrap_or(*first));
        rest = if octal.is_some() { &after[3..] } else { after };
    }
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::worktrees::tests::Home;
    use crate::worktrees::{
        Found, deletable, expendable, occupied_of_lsof, remove_checkout, remove_unmounted,
    };
    use proptest::prelude::*;
    use std::fs;
    use std::path::{Path, PathBuf};

    const TABLE: &[u8] = b"22 1 8:1 / / rw - ext4 /dev/sda1 rw\n\
        23 22 0:5 / /w/a\\040b/target/mnt rw shared:1 - tmpfs tmpfs rw\n";

    #[test]
    fn a_mount_at_or_under_a_folder_is_found_and_one_beside_or_above_it_is_not() {
        let under = |path: &str| mount_under(TABLE, Path::new(path));
        let mount = Some(PathBuf::from("/w/a b/target/mnt"));
        assert_eq!(under("/w/a b/target"), mount);
        assert_eq!(under("/w/a b/target/mnt"), mount);
        assert_eq!(under("/w/a b/target/mn"), None);
        assert_eq!(under("/w/a b/target/mnt/deep"), None);
        assert_eq!(under("/w/other"), None);
    }

    #[test]
    fn a_mounted_folder_is_neither_taken_nor_deleted() {
        let found = Found {
            path: PathBuf::from("/"),
            repo: "o/r".to_owned(),
            name: "1".to_owned(),
            entry: None,
        };
        let proc = Path::new("/proc");
        let refused = deletable(&found, proc).unwrap_err();
        assert!(refused.ends_with("is a mount"), "{refused}");
        let refused = expendable(proc).unwrap_err();
        assert!(refused.ends_with("is a mount"), "{refused}");
        let refused = remove_unmounted(proc).unwrap_err();
        assert!(refused.ends_with("is a mount"), "{refused}");
        let refused = remove_checkout(Path::new("/"), proc).unwrap_err();
        assert!(refused.ends_with("is a mount"), "{refused}");
    }

    #[test]
    fn a_mount_that_appears_during_an_orphans_walk_moves_nothing() {
        let (home, found) = Home::new("orphan-mount");
        let point = fs::canonicalize(&found.path).unwrap().join("target");
        fs::create_dir_all(&point).unwrap();
        let table = format!("23 22 0:5 / {} rw - tmpfs tmpfs rw\n", point.display());
        let read = || Ok(table.clone().into_bytes());

        let refused = clear_orphan(&home.0, &found.path, &read).unwrap_err();

        let waits = "waits to add its worktree back: ";
        assert_eq!(refused, format!("{waits}{} is a mount", point.display()));
        assert!(crate::runtime::waits(&refused));
        assert!(point.exists());
        assert!(!home.0.join("trash").exists() && !home.0.join("reclaim").exists());
    }

    proptest! {
        #[test]
        fn mount_under_never_panics(table in proptest::collection::vec(any::<u8>(), 0..200)) {
            let _ = mount_under(&table, Path::new("/w"));
        }

        #[test]
        fn mount_under_reads_back_any_mount_point(name in "[a-z \\\\\t]{1,20}") {
            let escaped: String = name
                .bytes()
                .map(|byte| match byte {
                    b'a'..=b'z' => char::from(byte).to_string(),
                    byte => format!("\\{byte:03o}"),
                })
                .collect();
            let table = format!("23 22 0:5 / /w/{escaped} rw - tmpfs tmpfs rw\n");
            let point = Path::new("/w").join(&name);
            prop_assert_eq!(mount_under(table.as_bytes(), Path::new("/w")), Some(point));
        }
    }

    #[test]
    fn a_mount_macos_lists_at_or_under_a_folder_is_found() {
        let table = mountinfo_of_mount(
            b"/dev/disk3s1s1 on / (apfs, sealed, local, read-only, journaled)\n\
              map auto_home on /System/Volumes/Data/home (autofs, automounted, nobrowse)\n\
              /dev/disk4 on /System/Volumes/Data/w/data (apfs, local)\n\
              //u@h/a on b on /w/a on b (1)/t (smbfs, nodev)\n",
        )
        .unwrap();
        let under = |path: &str| mount_under(&table, Path::new(path));
        assert_eq!(under("/w/a on b (1)"), Some("/w/a on b (1)/t".into()));
        assert_eq!(under("/w/data"), Some("/w/data".into()));
        assert_eq!(under("/w/a"), None);
        assert_eq!(under("/w/a on b (1)/t/deep"), None);
        assert!(mountinfo_of_mount(b"").is_err());
    }

    proptest! {
        #[test]
        fn a_mount_macos_lists_reads_back_whatever_its_name(name in "[a-z() \\\\\t]{1,20}") {
            let line = format!("/dev/disk4 on /w/{name} (apfs, local)\n");
            let table = mountinfo_of_mount(line.as_bytes()).unwrap();
            prop_assert_eq!(
                mount_under(&table, Path::new("/w")),
                Some(Path::new("/w").join(&name))
            );
        }

        #[test]
        fn mountinfo_of_mount_never_panics(listed in proptest::collection::vec(any::<u8>(), 0..200)) {
            let _ = mountinfo_of_mount(&listed);
        }

        #[test]
        fn occupied_of_lsof_reads_any_text_without_panicking(listed in "[pn0-9/a\\n]{0,200}") {
            let _ = occupied_of_lsof(Path::new("/a"), &|| Ok(listed.clone()));
        }
    }
}
