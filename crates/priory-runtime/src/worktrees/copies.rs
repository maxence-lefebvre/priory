//! Whether a nested repository is a downloaded copy, such as a package manager's clone of a
//! dependency, whose every commit a remote holds.

use crate::runtime::{git, soon, soon_raw};
use std::fs;
use std::io::Read;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

/// The entries a clone's `.git` holds when no operation is under way and nothing refers elsewhere.
const LAYOUT: [&str; 15] = [
    "HEAD",
    "ORIG_HEAD",
    "FETCH_HEAD",
    "COMMIT_EDITMSG",
    "config",
    "description",
    "branches",
    "hooks",
    "info",
    "logs",
    "objects",
    "refs",
    "packed-refs",
    "index",
    "shallow",
];

/// The `core` keys a clone's configuration may hold, none of which names a program.
const CORE: [&str; 7] = [
    "repositoryformatversion",
    "bare",
    "filemode",
    "logallrefupdates",
    "ignorecase",
    "precomposeunicode",
    "symlinks",
];

/// The most bytes of refs, reflogs and `FETCH_HEAD` copied to the scratch git folder.
const COPIED: u64 = 64 << 20;

/// Why the repository of the work tree `folder` may hold the only copy of a commit or a file, or
/// `Ok` when it has nothing to lose: nothing changed, untracked or under way, and every object its
/// refs, `HEAD` and reflogs reach is on a remote that is not a local path. Its configuration is read
/// as data, and git runs on a scratch git folder of Priory's own, so no program it names runs.
pub(super) fn downloaded(folder: &Path) -> Result<(), String> {
    let gitdir = folder.join(".git");
    let unread =
        |path: &Path, error: std::io::Error| format!("cannot read {}: {error}", path.display());
    let meta = fs::symlink_metadata(&gitdir).map_err(|error| unread(&gitdir, error))?;
    if !meta.is_dir() {
        return Err("its .git is not a folder".to_owned());
    }
    for entry in fs::read_dir(&gitdir).map_err(|error| unread(&gitdir, error))? {
        let name = entry.map_err(|error| unread(&gitdir, error))?.file_name();
        if !LAYOUT.iter().any(|known| name == *known) {
            return Err(format!("its .git holds {}", name.to_string_lossy()));
        }
    }
    let hooks = gitdir.join("hooks");
    let listed = match fs::read_dir(&hooks) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        listed => Some(listed.map_err(|error| unread(&hooks, error))?),
    };
    for hook in listed.into_iter().flatten() {
        let name = hook.map_err(|error| unread(&hooks, error))?.file_name();
        if !name.to_string_lossy().ends_with(".sample") {
            return Err("it has a hook".to_owned());
        }
    }
    let present = |path: &str| fs::symlink_metadata(gitdir.join(path)).is_ok();
    if present("objects/info/alternates") {
        return Err("it borrows objects from another repository".to_owned());
    }
    if present("refs/stash") || present("logs/refs/stash") {
        return Err("it has a stash".to_owned());
    }
    let scratch = Scratch::new(&gitdir)?;
    let mut listed = scratch.git(folder);
    listed.args(["config", "--no-includes", "-z", "--list", "--file"]);
    let remotes = remotes(listed.arg(gitdir.join("config")))?;
    if remotes.is_empty() {
        return Err("it has no remote".to_owned());
    }
    let status = soon_raw(scratch.git(folder).args([
        "--no-optional-locks",
        "status",
        "--porcelain=v1",
        "-z",
        "--untracked-files=all",
        "--ignore-submodules=all",
    ]))?;
    if !status.is_empty() {
        return Err("it has uncommitted changes or untracked files".to_owned());
    }
    // Status passes over an edit of a file that either flag marks.
    let flags = soon_raw(scratch.git(folder).args(["ls-files", "-v", "-z"]))?;
    for entry in flags.split(|byte| *byte == 0) {
        let (tag, file) = (entry.first(), entry.get(2..).unwrap_or_default());
        if tag.is_some_and(u8::is_ascii_lowercase) {
            return Err("its index marks a file assume-unchanged".to_owned());
        }
        let file = Path::new(std::ffi::OsStr::from_bytes(file));
        if tag == Some(&b'S') && in_work_tree(folder, file) {
            let file = file.display();
            return Err(format!(
                "its index marks {file} skip-worktree and it is in the work tree"
            ));
        }
    }
    let mut unpushed = scratch.git(folder);
    // Objects, not only commits: a local annotated tag, or a ref to a blob or a tree, holds data too.
    unpushed.args(["rev-list", "--objects", "--all", "--reflog"]);
    if present("ORIG_HEAD") {
        unpushed.arg("ORIG_HEAD");
    }
    unpushed.arg("--not");
    for (name, _) in &remotes {
        unpushed.arg(format!("--glob=refs/remotes/{name}/*"));
    }
    unpushed.args(fetched(&scratch.path, &remotes)?);
    if !soon(unpushed.arg("--"))?.trim().is_empty() {
        return Err("an object of it is on no remote".to_owned());
    }
    Ok(())
}

/// Whether anything is at `file` in the work tree `folder`, or in place of a folder above it. It
/// follows no link, and any error but "not found" counts as something there.
fn in_work_tree(folder: &Path, file: &Path) -> bool {
    let mut at = folder.to_path_buf();
    let mut parts = file.components().peekable();
    while let Some(part) = parts.next() {
        if !matches!(part, Component::Normal(_)) {
            return true;
        }
        at.push(part);
        match fs::symlink_metadata(&at) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return false,
            Ok(meta) if meta.is_dir() && parts.peek().is_some() => {}
            _ => return true,
        }
    }
    true
}

/// The remotes a clone's configuration `listed` names, each with its URL, when every key is one a
/// clone holds: any other, such as a filter, a hook path or an include, fails. A remote at a local
/// path is left out, since that path can be in the folder that goes.
fn remotes(listed: &mut Command) -> Result<Vec<(String, String)>, String> {
    let listed = soon_raw(listed)?;
    let mut remotes = Vec::new();
    for entry in listed
        .split(|byte| *byte == 0)
        .filter(|entry| !entry.is_empty())
    {
        let entry = String::from_utf8_lossy(entry);
        let (key, value) = entry.split_once('\n').unwrap_or((&entry, ""));
        let (section, rest) = key.split_once('.').unwrap_or((key, ""));
        let (subsection, name) = rest.rsplit_once('.').unwrap_or(("", rest));
        let allowed = match (section, name) {
            ("core", "repositoryformatversion") => value == "0",
            ("core", "bare") => value == "false",
            ("core", "sparsecheckout" | "sparsecheckoutcone") => {
                subsection.is_empty() && ["true", "false"].contains(&value)
            }
            ("core", name) => subsection.is_empty() && CORE.contains(&name),
            ("remote", "url") => {
                if remote_name(subsection) && network(value) {
                    remotes.push((subsection.to_owned(), value.to_owned()));
                }
                true
            }
            ("remote", "fetch" | "tagopt") | ("branch", "remote" | "merge" | "rebase") => {
                !subsection.is_empty()
            }
            _ => false,
        };
        if !allowed {
            return Err(format!("its configuration sets {key}"));
        }
    }
    Ok(remotes)
}

fn remote_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
}

/// Whether git reaches `url` over the network, as a URL or an scp-like `host:path`, not a path.
fn network(url: &str) -> bool {
    // `<transport>::<address>` runs a remote helper, such as `ext::`, which runs any command.
    if url.contains("::") {
        return false;
    }
    if let Some((scheme, _)) = url.split_once("://") {
        return ["https", "http", "ssh", "git", "git+ssh", "ssh+git"].contains(&scheme);
    }
    let Some((host, _)) = url.split_once(':') else {
        return false;
    };
    !host.is_empty() && !host.contains('/')
}

/// `url` as git writes it in `FETCH_HEAD`: without a user or password, a trailing `/` or `.git`.
fn as_fetched(url: &str) -> String {
    let mut url = url.to_owned();
    if let Some(start) = url.find("://").map(|at| at + 3) {
        let host_end = url[start..].find('/').map_or(url.len(), |at| start + at);
        if let Some(at) = url[start..host_end].rfind('@') {
            url.replace_range(start..=start + at, "");
        }
    }
    let url = url.trim_end_matches('/');
    url.strip_suffix(".git").unwrap_or(url).to_owned()
}

/// The objects that the copy of `FETCH_HEAD` in `gitdir` says the last fetch took from the URL of
/// one of `remotes`, tags included. A package manager that fetches one commit by its id, as mix
/// does, leaves no remote-tracking ref.
fn fetched(gitdir: &Path, remotes: &[(String, String)]) -> Result<Vec<String>, String> {
    let urls: Vec<String> = remotes.iter().map(|(_, url)| as_fetched(url)).collect();
    let path = gitdir.join("FETCH_HEAD");
    let text = match fs::read(&path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        text => text.map_err(|error| format!("cannot read {}: {error}", path.display()))?,
    };
    let text = String::from_utf8_lossy(&text);
    let ids = text
        .lines()
        .filter_map(|line| {
            let mut fields = line.splitn(3, '\t');
            let (id, _, what) = (fields.next()?, fields.next()?, fields.next()?);
            let (_, from) = what.rsplit_once(" of ")?;
            let id_like = matches!(id.len(), 40 | 64) && id.bytes().all(|b| b.is_ascii_hexdigit());
            (id_like && urls.iter().any(|url| url == from)).then(|| id.to_owned())
        })
        .collect();
    Ok(ids)
}

/// A git folder of Priory's own, with copies of a clone's refs and reflogs, whose objects and
/// index git reads in place. Its configuration is empty, so git runs no filter, hook or monitor
/// that the clone's configuration names.
struct Scratch {
    path: PathBuf,
    of: PathBuf,
}

impl Scratch {
    fn new(gitdir: &Path) -> Result<Scratch, String> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let name = format!(
            "priory-copy-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let path = std::env::temp_dir().join(name);
        let shown = path.display().to_string();
        let made = |error: std::io::Error| format!("cannot make {shown}: {error}");
        fs::create_dir(&path).map_err(made)?;
        let scratch = Scratch {
            path,
            of: gitdir.to_path_buf(),
        };
        let config = "[core]\n\trepositoryformatversion = 0\n\tbare = false\n";
        fs::write(scratch.path.join("config"), config).map_err(made)?;
        let mut budget = COPIED;
        for name in [
            "HEAD",
            "ORIG_HEAD",
            "FETCH_HEAD",
            "packed-refs",
            "shallow",
            "refs",
            "logs",
            "info/exclude",
        ] {
            copy(&gitdir.join(name), &scratch.path.join(name), &mut budget)?;
        }
        Ok(scratch)
    }

    /// Git on the work tree `folder`, with this folder as its git folder, and no system or global
    /// configuration, whose filters a clone's attributes could name.
    fn git(&self, folder: &Path) -> Command {
        let mut command = git(&self.path);
        for name in ["GIT_CONFIG_PARAMETERS", "GIT_CONFIG_COUNT", "GIT_CONFIG"] {
            command.env_remove(name);
        }
        command
            .env("GIT_DIR", &self.path)
            .env("GIT_WORK_TREE", folder)
            .env("GIT_OBJECT_DIRECTORY", self.of.join("objects"))
            .env("GIT_INDEX_FILE", self.of.join("index"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_ATTR_NOSYSTEM", "1")
            .env("GIT_NO_REPLACE_OBJECTS", "1")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_PAGER", "cat")
            .env("LC_ALL", "C");
        command
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

/// Copies the file or folder `from`, if it exists, to `to`, within `budget` bytes. A symbolic link
/// or any other kind of file fails, since it can lead out of the clone.
fn copy(from: &Path, to: &Path, budget: &mut u64) -> Result<(), String> {
    let failed = |error: std::io::Error| format!("cannot copy {}: {error}", from.display());
    let meta = match fs::symlink_metadata(from) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        meta => meta.map_err(failed)?,
    };
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent).map_err(failed)?;
    }
    if meta.is_dir() {
        fs::create_dir(to).map_err(failed)?;
        for entry in fs::read_dir(from).map_err(failed)? {
            let name = entry.map_err(failed)?.file_name();
            copy(&from.join(&name), &to.join(&name), budget)?;
        }
        return Ok(());
    }
    let not_file = || format!("{} is not a file", from.display());
    if !meta.is_file() {
        return Err(not_file());
    }
    // Without following a link or waiting on a pipe that took the file's place since.
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(from)
        .map_err(failed)?;
    if !file.metadata().map_err(failed)?.is_file() {
        return Err(not_file());
    }
    let mut bytes = Vec::new();
    file.take(*budget + 1)
        .read_to_end(&mut bytes)
        .map_err(failed)?;
    *budget = budget
        .checked_sub(bytes.len() as u64)
        .ok_or_else(|| format!("its refs, reflogs and FETCH_HEAD take over {COPIED} bytes"))?;
    fs::write(to, bytes).map_err(failed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::run;
    use crate::worktrees::tests::{Home, detached, in_trash, sh};
    use crate::worktrees::{Found, build_output, dispose, held, retire};
    use std::collections::HashSet;
    use std::os::unix::fs::PermissionsExt;

    fn source(home: &Home, name: &str) -> PathBuf {
        let source = home.0.join("sources").join(name);
        fs::create_dir_all(&source).unwrap();
        sh(&source, &["init", "-q"]);
        fs::write(source.join("lib.ex"), "a\n").unwrap();
        sh(&source, &["add", "."]);
        sh(&source, &["commit", "-q", "-m", "a"]);
        source
    }

    fn url(name: &str) -> String {
        format!("https://example.invalid/{name}.git")
    }

    /// A clone in the ignored `target/<name>`, whose origin is a URL no test reaches.
    fn clone(home: &Home, found: &Found, name: &str) -> PathBuf {
        let source = source(home, name);
        let dep = found.path.join("target").join(name);
        let (from, to) = (source.to_str().unwrap(), dep.to_str().unwrap());
        sh(&home.0, &["clone", "-q", from, to]);
        sh(&dep, &["remote", "set-url", "origin", &url(name)]);
        dep
    }

    /// As mix leaves a dependency: one commit fetched by its id with the remote's annotated tags,
    /// and checked out detached, with no branch and no remote-tracking ref.
    fn fetched_by_id(home: &Home, found: &Found, name: &str, from: &str) -> PathBuf {
        let source = source(home, name);
        sh(&source, &["tag", "-a", "-m", "release", "v1"]);
        let dep = found.path.join("target").join(name);
        fs::create_dir_all(&dep).unwrap();
        sh(&dep, &["init", "-q"]);
        sh(&dep, &["remote", "add", "origin", &url(name)]);
        sh(
            &dep,
            &["fetch", "-q", "--tags", source.to_str().unwrap(), "HEAD"],
        );
        sh(&dep, &["checkout", "-q", "--detach", "FETCH_HEAD"]);
        let id = run(git(&dep).args(["rev-parse", "HEAD"])).unwrap();
        let id = id.trim();
        let tag = run(git(&dep).args(["rev-parse", "refs/tags/v1"])).unwrap();
        let tag = tag.trim();
        let lines = format!("{id}\t\t'{id}' of {from}\n{tag}\tnot-for-merge\ttag 'v1' of {from}\n");
        fs::write(dep.join(".git/FETCH_HEAD"), lines).unwrap();
        dep
    }

    /// What a case does to a clean clone.
    type Change = fn(&Path);

    fn holds(dep: &Path) -> String {
        format!("{} holds a git repository", dep.display())
    }

    /// What `retire` says of a worktree that the clone `dep` keeps, for `why`.
    fn kept_for(dep: &Path, why: &str) -> Result<(), String> {
        Err(format!("{}: {why}", holds(dep)))
    }

    /// As mix leaves a dependency with `sparse:`: one shallow commit fetched by its id, checked out
    /// with `core.sparsecheckout` and one folder in `info/sparse-checkout`. Only `optimized` is in
    /// the work tree: `lib.ex`, `outline/a.svg` and `outline/solid/b.svg` are skip-worktree.
    fn sparse(home: &Home, found: &Found, name: &str) -> PathBuf {
        let source = source(home, name);
        for file in ["optimized/a.svg", "outline/a.svg", "outline/solid/b.svg"] {
            let path = source.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "<svg/>\n").unwrap();
        }
        sh(&source, &["add", "."]);
        sh(&source, &["commit", "-q", "-m", "icons"]);
        let dep = found.path.join("target").join(name);
        fs::create_dir_all(&dep).unwrap();
        sh(&dep, &["init", "-q"]);
        sh(&dep, &["remote", "add", "origin", &url(name)]);
        let from = format!("file://{}", source.display());
        sh(&dep, &["fetch", "-q", "--depth", "1", &from, "HEAD"]);
        sh(&dep, &["config", "core.sparsecheckout", "true"]);
        fs::write(dep.join(".git/info/sparse-checkout"), "optimized\n").unwrap();
        sh(&dep, &["checkout", "-q", "--detach", "FETCH_HEAD"]);
        let id = run(git(&dep).args(["rev-parse", "HEAD"])).unwrap();
        let id = id.trim();
        let line = format!("{id}\t\t'{id}' of https://example.invalid/{name}\n");
        fs::write(dep.join(".git/FETCH_HEAD"), line).unwrap();
        assert!(!dep.join("lib.ex").exists() && dep.join("optimized/a.svg").exists());
        dep
    }

    #[test]
    fn a_worktree_whose_nested_repositories_are_downloaded_copies_goes() {
        let (home, found) = Home::new("copies");
        let dep = clone(&home, &found, "plain");
        let mix = fetched_by_id(&home, &found, "mix", "https://example.invalid/mix");
        assert_eq!(downloaded(&dep), Ok(()));
        assert_eq!(downloaded(&mix), Ok(()));

        retire(&home.0, &found).unwrap();

        assert!(!found.path.exists());
    }

    #[test]
    fn a_clone_that_can_hold_the_only_copy_of_something_keeps_its_worktree() {
        let on_no_remote = "an object of it is on no remote";
        let unclean = "it has uncommitted changes or untracked files";
        let cases: &[(&str, &str, Change)] = &[
            ("tag", on_no_remote, |dep| {
                sh(dep, &["tag", "-a", "-m", "a note", "v9"]);
            }),
            ("blob", on_no_remote, |dep| {
                let kept = dep.parent().unwrap().join("kept.txt");
                fs::write(&kept, "kept\n").unwrap();
                let id = run(git(dep).args(["hash-object", "-w"]).arg(&kept)).unwrap();
                sh(dep, &["update-ref", "refs/kept", id.trim()]);
            }),
            ("notes", on_no_remote, |dep| {
                sh(dep, &["notes", "add", "-m", "a note"]);
            }),
            ("replace", on_no_remote, |dep| {
                sh(dep, &["commit", "-q", "--allow-empty", "-m", "b"]);
                sh(dep, &["replace", "HEAD", "HEAD~1"]);
            }),
            ("helper", "it has no remote", |dep| {
                sh(dep, &["remote", "set-url", "origin", "ext::sh -c x"]);
            }),
            ("fifo", "is not a file", |dep| {
                let fetched = dep.join(".git/FETCH_HEAD");
                let made = std::process::Command::new("mkfifo").arg(&fetched).status();
                assert!(made.unwrap().success());
            }),
            ("huge", "take over", |dep| {
                let fetched = fs::File::create(dep.join(".git/FETCH_HEAD")).unwrap();
                fetched.set_len(COPIED + 1).unwrap();
            }),
            ("commit", on_no_remote, |dep| {
                sh(dep, &["commit", "-q", "--allow-empty", "-m", "b"]);
            }),
            ("reflog", on_no_remote, |dep| {
                sh(dep, &["commit", "-q", "--allow-empty", "-m", "b"]);
                sh(dep, &["reset", "-q", "--hard", "HEAD~1"]);
            }),
            ("stash", "it has a stash", |dep| {
                fs::write(dep.join("lib.ex"), "b\n").unwrap();
                sh(dep, &["stash", "-q"]);
            }),
            ("untracked", unclean, |dep| {
                fs::write(dep.join("new.ex"), "b\n").unwrap();
            }),
            ("changed", unclean, |dep| {
                fs::write(dep.join("lib.ex"), "b\n").unwrap();
            }),
            ("merge", "its .git holds MERGE_HEAD", |dep| {
                fs::copy(dep.join(".git/HEAD"), dep.join(".git/MERGE_HEAD")).unwrap();
            }),
            ("inside", "it has no remote", |dep| {
                let inside = dep.parent().unwrap().join("server.git");
                sh(
                    dep,
                    &["remote", "set-url", "origin", inside.to_str().unwrap()],
                );
            }),
        ];
        for &(name, reason, change) in cases {
            let (home, found) = Home::new(&format!("kept-{name}"));
            let dep = clone(&home, &found, name);
            change(&dep);

            let why = downloaded(&dep).unwrap_err();
            assert!(why.contains(reason), "{name}: {why}");
            assert_eq!(retire(&home.0, &found), kept_for(&dep, &why), "{name}");
        }

        let (home, found) = Home::new("kept-elsewhere");
        let mix = fetched_by_id(&home, &found, "mix", "https://example.invalid/other");
        assert_eq!(downloaded(&mix), Err(on_no_remote.to_owned()));
        assert_eq!(retire(&home.0, &found), kept_for(&mix, on_no_remote));
    }

    #[test]
    fn a_sparse_clone_in_the_layout_mix_leaves_goes() {
        let (home, found) = Home::new("sparse");
        let dep = sparse(&home, &found, "icons");
        assert_eq!(downloaded(&dep), Ok(()));

        retire(&home.0, &found).unwrap();

        assert!(!found.path.exists());
    }

    #[test]
    fn a_sparse_clone_that_can_hold_an_edit_keeps_its_worktree() {
        let edited = "its index marks lib.ex skip-worktree and it is in the work tree";
        let above = "its index marks outline/a.svg skip-worktree and it is in the work tree";
        let assumed = "its index marks a file assume-unchanged";
        let cases: &[(&str, &str, Change)] = &[
            ("edited", edited, |dep| {
                fs::write(dep.join("lib.ex"), "edited\n").unwrap();
            }),
            ("link", edited, |dep| {
                std::os::unix::fs::symlink("/nonexistent", dep.join("lib.ex")).unwrap();
            }),
            ("folder", edited, |dep| {
                fs::create_dir(dep.join("lib.ex")).unwrap();
            }),
            ("linked-folder", above, |dep| {
                fs::write(dep.join(".git/info/exclude"), "outline\n").unwrap();
                std::os::unix::fs::symlink("/nonexistent", dep.join("outline")).unwrap();
            }),
            ("file-above", above, |dep| {
                fs::write(dep.join(".git/info/exclude"), "outline\n").unwrap();
                fs::write(dep.join("outline"), "edited\n").unwrap();
            }),
            ("assumed", assumed, |dep| {
                sh(
                    dep,
                    &["update-index", "--assume-unchanged", "optimized/a.svg"],
                );
            }),
            ("both", assumed, |dep| {
                sh(dep, &["update-index", "--assume-unchanged", "lib.ex"]);
            }),
            ("yes", "its configuration sets core.sparsecheckout", |dep| {
                sh(dep, &["config", "core.sparsecheckout", "yes"]);
            }),
            (
                "cone",
                "its configuration sets core.sparsecheckoutcone",
                |dep| {
                    sh(dep, &["config", "core.sparseCheckoutCone", "1"]);
                },
            ),
            ("index", "its configuration sets index.sparse", |dep| {
                sh(dep, &["config", "index.sparse", "true"]);
            }),
            (
                "extension",
                "its configuration sets extensions.worktreeconfig",
                |dep| {
                    sh(dep, &["config", "extensions.worktreeConfig", "true"]);
                },
            ),
        ];
        for &(name, reason, change) in cases {
            let (home, found) = Home::new(&format!("sparse-{name}"));
            let dep = sparse(&home, &found, name);
            change(&dep);

            assert_eq!(downloaded(&dep), Err(reason.to_owned()), "{name}");
            assert_eq!(retire(&home.0, &found), kept_for(&dep, reason), "{name}");
        }
    }

    #[test]
    fn a_sparse_index_is_read_in_full() {
        let (home, found) = Home::new("sparse-index");
        let dep = sparse(&home, &found, "icons");
        sh(
            &dep,
            &[
                "sparse-checkout",
                "set",
                "--cone",
                "--sparse-index",
                "optimized",
            ],
        );
        assert_eq!(
            downloaded(&dep),
            Err("its .git holds config.worktree".to_owned())
        );
        // The same index, with the keys git wrote to `config.worktree` left out.
        fs::remove_file(dep.join(".git/config.worktree")).unwrap();
        sh(&dep, &["config", "--unset", "extensions.worktreeConfig"]);
        sh(&dep, &["config", "core.repositoryformatversion", "0"]);
        sh(&dep, &["config", "core.sparsecheckout", "true"]);
        sh(&dep, &["config", "core.sparsecheckoutcone", "true"]);
        let index = fs::read(dep.join(".git/index")).unwrap();
        assert!(
            index.windows(4).any(|part| part == b"sdir"),
            "the index is sparse"
        );
        assert_eq!(downloaded(&dep), Ok(()));

        fs::create_dir(dep.join("outline")).unwrap();
        fs::write(dep.join("outline/a.svg"), "edited\n").unwrap();

        let why = "its index marks outline/a.svg skip-worktree and it is in the work tree";
        assert_eq!(downloaded(&dep), Err(why.to_owned()));
        assert_eq!(retire(&home.0, &found), kept_for(&dep, why));
    }

    /// A script that leaves the file `ran` in `home` when it runs.
    fn marker(home: &Home) -> (PathBuf, PathBuf) {
        let (script, ran) = (home.0.join("program"), home.0.join("ran"));
        fs::write(
            &script,
            format!("#!/bin/sh\ntouch '{}'\ncat\n", ran.display()),
        )
        .unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
        (script, ran)
    }

    #[test]
    fn a_clone_whose_configuration_names_a_program_keeps_its_worktree_and_never_runs_it() {
        for (key, listed) in [
            ("core.fsmonitor", "core.fsmonitor"),
            ("filter.x.clean", "filter.x.clean"),
            ("core.hooksPath", "core.hookspath"),
            ("include.path", "include.path"),
        ] {
            let (home, found) = Home::new(&format!("program-{listed}"));
            let (script, ran) = marker(&home);
            let dep = clone(&home, &found, "dep");
            sh(&dep, &["config", key, script.to_str().unwrap()]);
            fs::write(dep.join(".git/info/attributes"), "* filter=x\n").unwrap();
            // A new stat makes status read the file again, through a clean filter if it had one.
            fs::write(dep.join("lib.ex"), "a\n").unwrap();

            let refused = downloaded(&dep);

            assert_eq!(refused, Err(format!("its configuration sets {listed}")));
            let why = format!("its configuration sets {listed}");
            assert_eq!(retire(&home.0, &found), kept_for(&dep, &why));
            assert!(!ran.exists(), "{key} ran");
        }

        let (home, found) = Home::new("program-hook");
        let (script, ran) = marker(&home);
        let dep = clone(&home, &found, "dep");
        fs::copy(&script, dep.join(".git/hooks/post-checkout")).unwrap();
        assert_eq!(downloaded(&dep), Err("it has a hook".to_owned()));
        assert!(!ran.exists());
    }

    #[test]
    fn the_scratch_git_folder_runs_no_program_the_clone_names() {
        let (home, found) = Home::new("scratch");
        let (script, ran) = marker(&home);
        let dep = clone(&home, &found, "dep");
        let script = script.to_str().unwrap();
        sh(&dep, &["config", "filter.x.clean", script]);
        sh(&dep, &["config", "filter.x.required", "true"]);
        sh(&dep, &["config", "core.fsmonitor", script]);
        fs::write(dep.join(".git/info/attributes"), "* filter=x\n").unwrap();
        fs::write(dep.join("lib.ex"), "b\n").unwrap();
        let status = ["--no-optional-locks", "status", "--porcelain"];

        let scratch = Scratch::new(&dep.join(".git")).unwrap();
        let seen = run(scratch.git(&dep).args(status)).unwrap();

        assert_eq!(seen.trim(), "M lib.ex");
        assert!(!ran.exists());
        run(git(&dep).args(status)).unwrap();
        assert!(ran.exists(), "git in the clone itself runs its filter");
    }

    #[test]
    fn a_clone_that_changed_after_the_move_goes_to_the_trash() {
        let (home, found) = Home::new("copy-late");
        clone(&home, &found, "dep");
        let taken = detached(&home.0, &found, None, false).unwrap();
        let moved = taken.aside.join("target/dep");
        sh(&moved, &["commit", "-q", "--allow-empty", "-m", "late"]);

        let refused = dispose(&home.0, &taken).unwrap_err();

        assert!(refused.contains(&holds(&moved)), "{refused}");
        assert!(in_trash(&home.0, "target/dep/.git"));
    }

    #[test]
    fn the_build_reclaim_takes_an_ignored_folder_that_holds_only_downloaded_copies() {
        let (home, found) = Home::new("copy-build");
        let dep = clone(&home, &found, "dep");
        let build = ["target".to_owned()];
        let reclaimed = || build_output(&home.0, &found, &build, &HashSet::new()).unwrap();
        let taken: Vec<_> = reclaimed().into_iter().map(|(path, _)| path).collect();
        assert_eq!(taken, [found.path.join("target")]);

        sh(&dep, &["commit", "-q", "--allow-empty", "-m", "b"]);
        assert!(reclaimed().is_empty());
    }

    #[test]
    #[ignore = "a measurement: run it with --ignored"]
    fn held_checks_a_worktree_with_100_downloaded_copies() {
        let (home, found) = Home::new("copies-100");
        let source = source(&home, "dep");
        for index in 0..100 {
            let dep = found.path.join(format!("target/dep-{index}"));
            let (from, to) = (source.to_str().unwrap(), dep.to_str().unwrap());
            sh(&home.0, &["clone", "-q", from, to]);
            sh(&dep, &["remote", "set-url", "origin", &url("dep")]);
        }

        let start = crate::clock::stopwatch();
        let held = held(&found);
        let took = crate::clock::stopwatch().duration_since(start);

        assert_eq!(held, Ok(None));
        eprintln!("held took {took:?} for 100 downloaded copies");
    }
}
