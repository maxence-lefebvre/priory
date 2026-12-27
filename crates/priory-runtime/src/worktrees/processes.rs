//! Whether a process holds a worktree open.

use crate::room::{TOOL, tool};
use crate::runtime::{OWN_GIT, loop_left, within};
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

/// The start of the reason a process keeps a worktree.
pub const OCCUPIED: &str = "a process runs in it";

/// Why a process keeps the worktree at `path`: `a process runs in it`, with the first one's name, pid
/// and run scope on Linux, such as `a process runs in it: node 505656 in run-p4-i1.scope`.
pub(super) fn occupant(path: &Path) -> Result<Option<String>, String> {
    if cfg!(target_os = "macos") {
        return Ok(occupied(path)?.then(|| OCCUPIED.to_owned()));
    }
    let Ok(path) = fs::canonicalize(path) else {
        return Ok(None);
    };
    let within = |process: &Path| {
        fs::read_link(process.join("cwd")).is_ok_and(|cwd| cwd.starts_with(&path)) && !own(process)
    };
    let Some(process) = processes().find(|process| within(process)) else {
        return Ok(None);
    };
    let Some(pid) = process
        .file_name()
        .and_then(|pid| pid.to_str()?.parse().ok())
    else {
        return Ok(Some(OCCUPIED.to_owned()));
    };
    let scope = fs::read_to_string(process.join("cgroup"))
        .ok()
        .and_then(|text| crate::cgroup::scope_in(&text, &crate::slice::name()));
    let unit = scope.as_deref().and_then(|scope| scope.rsplit('/').next());
    let mut reason = format!("{OCCUPIED}: {}", named(&[pid]));
    if let Some(unit) = unit {
        reason.push_str(&format!(" in {unit}"));
    }
    Ok(Some(reason))
}

/// The process and the scope unit a reason of `occupant` names, such as `node 505656` and
/// `run-p4-i1.scope`.
pub fn occupant_of(reason: &str) -> Option<(&str, Option<&str>)> {
    let named = reason.strip_prefix(OCCUPIED)?.strip_prefix(": ")?;
    Some(match named.split_once(" in ") {
        Some((process, unit)) if unit.ends_with(".scope") => (process, Some(unit)),
        _ => (named, None),
    })
}

/// The command names and pids of `pids`, such as `node 505656, esbuild 505990`, at most five.
pub fn named(pids: &[u32]) -> String {
    let name = |pid: &u32| {
        let comm = fs::read_to_string(format!("/proc/{pid}/comm")).unwrap_or_default();
        match comm.trim() {
            "" => format!("process {pid}"),
            comm => format!("{comm} {pid}"),
        }
    };
    let mut listed: Vec<String> = pids.iter().take(5).map(name).collect();
    if pids.len() > 5 {
        listed.push(format!("{} more", pids.len() - 5));
    }
    listed.join(", ")
}

/// Whether a process other than Priory's own git commands has its working directory, its program
/// or an open file inside the folder `path`. A process this user cannot read does not count.
pub(super) fn used(path: &Path) -> bool {
    let Ok(path) = fs::canonicalize(path) else {
        return false;
    };
    let inside = |link: PathBuf| fs::read_link(link).is_ok_and(|to| to.starts_with(&path));
    processes().any(|process| {
        let open = || {
            fs::read_dir(process.join("fd"))
                .into_iter()
                .flatten()
                .flatten()
                .any(|fd| inside(fd.path()))
        };
        (inside(process.join("cwd")) || inside(process.join("exe")) || open()) && !own(&process)
    })
}

/// The folder in `/proc` of each process.
fn processes() -> impl Iterator<Item = PathBuf> {
    fs::read_dir("/proc")
        .into_iter()
        .flatten()
        .flatten()
        .map(|process| process.path())
        .filter(|process| {
            process
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.bytes().all(|byte| byte.is_ascii_digit()))
        })
}

/// Whether a process other than Priory's own git commands has its working directory inside `path`.
pub(super) fn occupied(path: &Path) -> Result<bool, String> {
    let Ok(path) = fs::canonicalize(path) else {
        return Ok(false);
    };
    if cfg!(target_os = "macos") {
        return occupied_of_lsof(&path, &|| {
            within(
                &mut tool("lsof", &["-w", "-a", "-d", "cwd", "-Fn"]),
                TOOL.min(loop_left()),
            )
        });
    }
    Ok(fs::read_dir("/proc")
        .into_iter()
        .flatten()
        .flatten()
        .any(|process| {
            fs::read_link(process.path().join("cwd")).is_ok_and(|cwd| cwd.starts_with(&path))
                && !own(&process.path())
        }))
}

/// Whether any process has its working directory inside `path`, from the fields `lsof -Fn` prints.
/// Priory's own git counts too: macOS shows no environment, so nothing proves a git is Priory's.
pub(super) fn occupied_of_lsof(
    path: &Path,
    lsof: &dyn Fn() -> Result<String, String>,
) -> Result<bool, String> {
    let unsure = |why: &str| format!("cannot check {} for processes: {why}", path.display());
    // lsof escapes the other bytes and the backslash, so such a path would match no process.
    let plain = |byte: u8| (b' '..=b'~').contains(&byte) && byte != b'\\';
    if !path.as_os_str().as_bytes().iter().copied().all(plain) {
        return Err(unsure("lsof escapes its path"));
    }
    let listed = lsof().map_err(|error| unsure(&error))?;
    let cwds: Vec<&str> = listed
        .lines()
        .filter_map(|line| line.strip_prefix('n'))
        .collect();
    // Every process has one, this one included.
    if cwds.is_empty() {
        return Err(unsure("lsof listed nothing"));
    }
    if cwds.iter().any(|cwd| Path::new(cwd).starts_with(path)) {
        return Ok(true);
    }
    // An error in place of a folder, such as `cwd|rtd info error: ...`, could be of any folder.
    match cwds.iter().find(|cwd| !cwd.starts_with('/')) {
        Some(row) => Err(unsure(&format!("lsof printed {row:?}"))),
        None => Ok(false),
    }
}

/// Whether the process is a git command Priory runs, or a child of one, which ends on its own: its
/// `PRIORY_GIT` names a running Priory process, which is its ancestor, and the ancestor's child on
/// the way carries the same marker. Any process can set the variable, but only Priory's own git
/// commands are both its children and carry it.
pub(super) fn own(process: &Path) -> bool {
    let Some(value) = marker(process) else {
        return false;
    };
    let Ok(priory) = value.parse::<u32>() else {
        return false;
    };
    if !is_priory(priory) {
        return false;
    }
    let mut below = process.to_owned();
    // A bound on the walk, since pids can be reused while it reads.
    for _ in 0..64 {
        let Some(parent) = parent(&below) else {
            return false;
        };
        if parent == priory {
            return marker(&below).as_deref() == Some(value.as_str());
        }
        if parent <= 1 {
            return false;
        }
        below = Path::new("/proc").join(parent.to_string());
    }
    false
}

/// The value of `PRIORY_GIT` in the process's environment.
fn marker(process: &Path) -> Option<String> {
    let environ = fs::read(process.join("environ")).ok()?;
    let prefix = format!("{OWN_GIT}=");
    environ
        .split(|byte| *byte == 0)
        .find_map(|var| var.strip_prefix(prefix.as_bytes()))
        .map(|value| String::from_utf8_lossy(value).into_owned())
}

/// The pid of the process's parent, read from its `stat`, whose command name may hold any byte.
pub(super) fn parent(process: &Path) -> Option<u32> {
    let stat = fs::read(process.join("stat")).ok()?;
    let after = stat.iter().rposition(|byte| *byte == b')')?;
    let rest = String::from_utf8_lossy(&stat[after + 1..]).into_owned();
    rest.split_whitespace().nth(1)?.parse().ok()
}

/// Whether process `pid` runs the same program as this process, Priory, even one replaced on disk
/// since it started.
fn is_priory(pid: u32) -> bool {
    let program = |link: PathBuf| {
        fs::read_link(link).ok().map(|path| {
            let path = path.to_string_lossy().into_owned();
            path.strip_suffix(" (deleted)").unwrap_or(&path).to_owned()
        })
    };
    let own = program(PathBuf::from("/proc/self/exe"));
    own.is_some() && own == program(Path::new("/proc").join(pid.to_string()).join("exe"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn a_process_lsof_lists_inside_a_worktree_occupies_it_whatever_it_runs() {
        let in_w = |listed: &str| occupied_of_lsof(Path::new("/w/1"), &|| Ok(listed.to_owned()));
        assert_eq!(in_w("p12\nfcwd\nn/\np13\nfcwd\nn/w/1/a b\n"), Ok(true));
        assert_eq!(in_w("p12\nfcwd\nn/w/1\n"), Ok(true));
        assert_eq!(in_w("p12\nfcwd\nn/w/10\np13\nfcwd\nn/w\n"), Ok(false));
    }

    #[test]
    fn a_worktree_lsof_cannot_answer_for_is_not_called_free() {
        let of = |path: &str, listed: Result<String, String>| {
            occupied_of_lsof(Path::new(path), &|| listed.clone()).unwrap_err()
        };
        let refused = of("/w/1", Err("lsof: not found".to_owned()));
        assert!(refused.ends_with("lsof: not found"), "{refused}");
        let refused = of("/w/1", Ok(String::new()));
        assert!(refused.ends_with("lsof listed nothing"), "{refused}");
        let row = "cwd|rtd info error: Operation not permitted";
        let refused = of("/w/1", Ok(format!("n/\nn{row}\n")));
        assert!(
            refused.ends_with(&format!("lsof printed {row:?}")),
            "{refused}"
        );
        let refused = of("/w/1", Ok("n/\nn\n".to_owned()));
        assert!(refused.ends_with("lsof printed \"\""), "{refused}");
        for path in ["/w/\u{e9}/1", "/w/a\\b", "/w/a\tb"] {
            let refused = of(path, Ok("n/\n".to_owned()));
            assert!(refused.ends_with("lsof escapes its path"), "{refused}");
        }
    }
}
