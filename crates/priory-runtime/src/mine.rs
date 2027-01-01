//! `priory cases mine`: a past commit that added Rust tests becomes a case whose hidden tests pass
//! at the commit and fail, or do not compile, on its parent with only the tests applied. No model
//! runs. [cases.md](../../../docs/reference/cases.md#mined-cases) lists what a mined case holds.

pub mod cargo;
pub mod diff;
mod phases;
pub mod pin;
pub mod rust;
pub mod seal;

pub use phases::{CUT, Mined};

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The tests of one cargo target that a case hides.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub package: String,
    /// `--lib`, `--bins`, or `--test` and the test target's name.
    pub flags: Vec<String>,
    pub names: Vec<String>,
}

/// A valid case.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub commit: String,
    pub parent: String,
    /// `fails` when a hidden test fails on the parent, `compile` when the parent does not build it.
    pub kind: &'static str,
    pub targets: Vec<Target>,
    /// The hidden tests and their fixtures, as a patch on the parent. Its bytes are kept as git
    /// wrote them, since a fixture need not be UTF-8.
    pub patch: Vec<u8>,
}

/// Where the miner works: one worktree of `repo`, reused by each case, and one cargo target folder
/// for each side, so that neither side rebuilds the crates the other side changed.
pub struct Miner {
    pub repo: PathBuf,
    pub work: PathBuf,
    /// Holds the target folders `commit` and `parent`.
    pub target: PathBuf,
    /// Holds what each commit's phases did, and the version pin.
    pub state: PathBuf,
    /// When this run started.
    pub began: Instant,
    /// How long this run may work. Once it passes, the phase underway is cut and runs again on
    /// the next run.
    pub limit: Duration,
    /// How many tries a commit gets before a cut, a fault of the machine or an early cargo error
    /// is its verdict.
    pub tries: u32,
    /// How many times the hidden tests must pass at the commit.
    pub runs: usize,
    /// Set when the miner must stop: its cargo and the tests cargo runs are killed.
    pub stop: Arc<AtomicBool>,
    /// Set once a cargo step of this run ended without a fault, so a fault is the commit's and
    /// not an outage's.
    pub worked: AtomicBool,
    /// The locks this miner holds: on its state folder and on its worktree's mark.
    pub held: Mutex<Vec<fs::File>>,
}

/// Refuses `state` inside a git work tree, `state` or one of `paths` inside `bank`, and `bank`
/// inside one of `paths`: committed with the bank, the log in `state` would tell which cases were
/// sealed, and a clean of the worktree would delete the bank.
pub fn state(state: &Path, bank: &Path, paths: &[&Path]) -> Result<(), String> {
    let whole = full(state)?;
    if let Some(tree) = seal::work_tree(&whole) {
        return Err(format!(
            "{} is inside the git work tree {}: keep the miner's state outside every checkout",
            state.display(),
            tree.display()
        ));
    }
    let bank_whole = full(bank)?;
    for path in paths {
        if bank_whole.starts_with(full(path)?) {
            return Err(format!(
                "the case bank {} is inside {}: keep it outside the miner's worktree and target",
                bank.display(),
                path.display()
            ));
        }
    }
    let mut all = vec![state];
    all.extend(paths);
    outside(bank, &all)
}

const STOPPED: &str = "stopped by a signal: cargo and its tests were killed";

/// How one cargo of a phase ended.
enum Ran {
    Done(cargo::Run),
    /// The run's time ran out first. `counts` is true when the cut counts as one of the
    /// commit's tries.
    Cut {
        counts: bool,
    },
}

/// What a commit hides: the test hunks of each Rust file, and the targets whose tests they add.
pub struct Selection {
    pub hidden: Vec<(diff::File, Vec<diff::Hunk>)>,
    pub targets: Vec<Target>,
    /// True when a test the commit adds was already on the parent.
    pub moved: bool,
    /// The fixtures the commit changes, each with true when it deletes it.
    pub fixtures: Vec<(String, bool)>,
    /// True when a fixture is a submodule, which a patch cannot carry.
    pub submodule: bool,
}

/// One file a commit changes, from `git diff --raw`.
struct Change {
    path: String,
    status: char,
    /// True when either side of the file is a submodule.
    submodule: bool,
}

/// A flag that SIGINT, SIGTERM and SIGHUP set, for [`Miner::stop`].
pub fn stop_on_signals() -> Result<Arc<AtomicBool>, String> {
    use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};
    let stop = Arc::new(AtomicBool::new(false));
    for signal in [SIGINT, SIGTERM, SIGHUP] {
        signal_hook::flag::register(signal, stop.clone())
            .map_err(|error| format!("cannot catch signal {signal}: {error}"))?;
    }
    Ok(stop)
}

/// `path` in full: its nearest folder that exists, with links resolved, then the rest as given.
pub(crate) fn full(path: &Path) -> Result<PathBuf, String> {
    let path = std::path::absolute(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let mut rest = Vec::new();
    let mut at = path.as_path();
    loop {
        if let Ok(mut found) = fs::canonicalize(at) {
            found.extend(rest.iter().rev());
            return Ok(found);
        }
        let (Some(name), Some(parent)) = (at.file_name(), at.parent()) else {
            // A `..` after a folder that does not exist: nothing tells where it leads.
            if path
                .components()
                .any(|part| part == std::path::Component::ParentDir)
            {
                return Err(format!(
                    "{}: a `..` after a folder that does not exist",
                    path.display()
                ));
            }
            return Ok(path.clone());
        };
        rest.push(name);
        at = parent;
    }
}

/// Refuses each of `paths` that sits in `bank`, so nothing in the bank tells which cases were
/// sealed.
pub fn outside(bank: &Path, paths: &[&Path]) -> Result<(), String> {
    let whole = full(bank)?;
    for path in paths {
        if full(path)?.starts_with(&whole) {
            return Err(format!(
                "{} is inside the case bank {}: keep the miner's log, worktree and target outside it",
                path.display(),
                bank.display()
            ));
        }
    }
    Ok(())
}

/// The file in the git folder of a worktree the miner made, which tells it apart from a checkout
/// it must never check out or clean.
const MARK: &str = "priory-cases-mine";

/// The settings each diff needs, whatever the repository's config says.
const DIFF: [&str; 8] = [
    "--inter-hunk-context=0",
    "--no-ext-diff",
    "--no-textconv",
    "--no-relative",
    "--no-renames",
    "--no-color",
    "--src-prefix=a/",
    "--dst-prefix=b/",
];

/// Git in `dir` with no hook and no file system monitor, and with names left unquoted.
fn command(dir: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    let output = crate::runtime::git(dir)
        .args(["-c", "core.quotePath=false"])
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|error| format!("git: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "git {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(output.stdout)
}

fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    command(dir, args).map(|out| String::from_utf8_lossy(&out).into_owned())
}

/// Makes `path`, a file of `work`, safe to write, or says why the commit is not a case: a folder
/// on its way that is a link or a file. A link at the path itself is removed, never followed.
fn writable(work: &Path, path: &str) -> Result<Result<PathBuf, String>, String> {
    let parts: Vec<_> = Path::new(path).components().collect();
    let Some((last, folders)) = parts.split_last() else {
        return Ok(Err("a hidden file with no name".to_owned()));
    };
    let mut at = work.to_path_buf();
    for part in folders {
        let std::path::Component::Normal(name) = part else {
            return Ok(Err("a hidden file outside the worktree".to_owned()));
        };
        at.push(name);
        match fs::symlink_metadata(&at) {
            Ok(meta) if meta.file_type().is_symlink() => {
                return Ok(Err(
                    "a symlink on the parent's path to a hidden file".to_owned()
                ));
            }
            Ok(meta) if !meta.is_dir() => {
                return Ok(Err(
                    "a file on the parent's path to a hidden file".to_owned()
                ));
            }
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                fs::create_dir(&at).map_err(|error| format!("{}: {error}", at.display()))?;
            }
            Err(error) => return Err(format!("{}: {error}", at.display())),
        }
    }
    let std::path::Component::Normal(name) = last else {
        return Ok(Err("a hidden file outside the worktree".to_owned()));
    };
    at.push(name);
    if fs::symlink_metadata(&at).is_ok_and(|meta| meta.file_type().is_symlink()) {
        fs::remove_file(&at).map_err(|error| format!("{}: {error}", at.display()))?;
    }
    Ok(Ok(at))
}

/// Writes `bytes` to `path` without following a link there.
fn write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)
        .map_err(|error| format!("{}: {error}", path.display()))?;
    std::io::Write::write_all(&mut file, bytes)
        .map_err(|error| format!("{}: {error}", path.display()))
}

/// True when `path` is a file the tests read rather than Rust, whatever the commit's tests name:
/// a file under a `tests` folder, or a snapshot.
fn fixture(path: &str) -> bool {
    !path.ends_with(".rs")
        && (path.ends_with(".snap")
            || Path::new(path)
                .iter()
                .any(|part| part == "tests" || part == "snapshots"))
}

/// True when the hidden lines name `path`, a file the commit adds, by its folder and its name,
/// such as `examples/n.txt`. A file of a `src` folder and a manifest are the code's, not fixtures.
fn named(path: &str, hidden: &[(diff::File, Vec<diff::Hunk>)]) -> bool {
    let path = Path::new(path);
    let (Some(name), Some(folder)) = (path.file_name(), path.parent().and_then(Path::file_name))
    else {
        return false;
    };
    if path.iter().any(|part| part == "src") || name == "Cargo.toml" || name == "Cargo.lock" {
        return false;
    }
    let needle = format!("{}/{}", folder.to_string_lossy(), name.to_string_lossy());
    hidden
        .iter()
        .flat_map(|(_, hunks)| hunks.iter().flat_map(|hunk| hunk.added.iter()))
        .any(|line| line.contains(&needle))
}

/// The cargo package that holds `path`, a file of the repository, with the folder of its manifest
/// from the repository's root. `read` reads a file of the commit.
fn package(read: &dyn Fn(&Path) -> Option<String>, path: &str) -> Option<(String, PathBuf)> {
    for folder in Path::new(path).ancestors().skip(1) {
        let Some(text) = read(&folder.join("Cargo.toml")) else {
            continue;
        };
        let manifest: toml::Table = text.parse().ok()?;
        if let Some(name) = manifest
            .get("package")
            .and_then(|package| package.get("name"))
            .and_then(|name| name.as_str())
        {
            return Some((name.to_owned(), folder.to_path_buf()));
        }
    }
    None
}

/// The flags that pick the cargo target `path` is compiled into, from its package's folder.
fn flags(read: &dyn Fn(&Path) -> Option<String>, folder: &Path, relative: &Path) -> Vec<String> {
    let mut parts = relative
        .iter()
        .map(|part| part.to_string_lossy().into_owned());
    if parts.next().as_deref() == Some("tests") {
        let name = parts.next().unwrap_or_default();
        return vec!["--test".to_owned(), name.trim_end_matches(".rs").to_owned()];
    }
    let binary = relative == Path::new("src/main.rs") || relative.starts_with("src/bin");
    match !binary && read(&folder.join("src/lib.rs")).is_some() {
        true => vec!["--lib".to_owned()],
        false => vec!["--bins".to_owned()],
    }
}

impl Miner {
    /// The non-merge commits after `since`, newest first, without release commits.
    pub fn candidates(&self, since: Option<&str>) -> Result<Vec<String>, String> {
        let range = since.map_or("HEAD".to_owned(), |since| format!("{since}..HEAD"));
        let log = git(
            &self.repo,
            &[
                "log",
                "--no-merges",
                "--no-show-signature",
                "--format=%H %s",
                &range,
            ],
        )?;
        Ok(log
            .lines()
            .filter_map(|line| line.split_once(' '))
            .filter(|(_, subject)| !subject.starts_with("Release "))
            .map(|(commit, _)| commit.to_owned())
            .collect())
    }

    /// The full SHA of the commit `rev` names in the repository.
    pub fn resolve(&self, rev: &str) -> Result<String, String> {
        let named = format!("{rev}^{{commit}}");
        git(
            &self.repo,
            &[
                "rev-parse",
                "--verify",
                "--quiet",
                "--end-of-options",
                &named,
            ],
        )
        .map(|sha| sha.trim().to_owned())
        .map_err(|_| format!("{rev} names no commit in {}", self.repo.display()))
    }

    /// True when `work` is a worktree this miner made, by the mark in its git folder.
    fn made(&self) -> bool {
        self.work.join(".git").is_file()
            && git(&self.work, &["rev-parse", "--absolute-git-dir"])
                .is_ok_and(|dir| Path::new(dir.trim()).join(MARK).is_file())
    }

    /// Makes the miner's worktree at `commit` in an empty folder, or checks that `work` is one.
    fn ready(&self, commit: &str) -> Result<(), String> {
        let shown = self.work.display();
        let empty = match fs::read_dir(&self.work) {
            Ok(mut entries) => entries.next().is_none(),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => true,
            Err(error) => return Err(format!("{shown}: {error}")),
        };
        if empty {
            let work = self.work.to_string_lossy();
            // `--force` adds it again when a removed folder left git's entry for this path.
            git(
                &self.repo,
                &["worktree", "add", "--force", "--detach", &work, commit],
            )?;
            let dir = git(&self.work, &["rev-parse", "--absolute-git-dir"])?;
            fs::write(Path::new(dir.trim()).join(MARK), "")
                .map_err(|error| format!("{}: {error}", dir.trim()))?;
        } else if !self.made() {
            return Err(format!(
                "{shown}: not a worktree priory cases mine made, so it is never checked out or \
                 cleaned: give --work a new folder"
            ));
        }
        let dir = git(&self.work, &["rev-parse", "--absolute-git-dir"])?;
        self.lock(&Path::new(dir.trim()).join(MARK), "worktree")?;
        if full(&self.target)?.starts_with(full(&self.work)?) {
            return Err(format!(
                "{}: the target folder is inside the worktree {shown}",
                self.target.display()
            ));
        }
        Ok(())
    }

    /// Locks `path` for this miner, once, or says that another miner holds it.
    fn lock(&self, path: &Path, what: &str) -> Result<(), String> {
        let mut held = self.held.lock().map_err(|error| error.to_string())?;
        let file = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .custom_flags(libc::O_NOFOLLOW)
            .open(path)
            .map_err(|error| format!("{}: {error}", path.display()))?;
        let meta = file.metadata().map_err(|error| error.to_string())?;
        let mine = held.iter().any(|kept| {
            kept.metadata().is_ok_and(|kept| {
                std::os::unix::fs::MetadataExt::ino(&kept)
                    == std::os::unix::fs::MetadataExt::ino(&meta)
            })
        });
        if mine {
            return Ok(());
        }
        match file.try_lock() {
            Ok(()) => {
                held.push(file);
                Ok(())
            }
            Err(fs::TryLockError::WouldBlock) => Err(format!(
                "another priory cases mine uses this {what}: {}",
                path.display()
            )),
            Err(fs::TryLockError::Error(error)) => Err(format!("{}: {error}", path.display())),
        }
    }

    /// Locks the state folder for this miner, or says that another miner uses it.
    pub fn claim(&self) -> Result<(), String> {
        fs::create_dir_all(&self.state)
            .map_err(|error| format!("{}: {error}", self.state.display()))?;
        self.lock(&self.state.join("lock"), "state folder")
    }

    /// Puts the worktree at `commit`. A worktree already there, whose only changes are files in
    /// `own`, is kept as it is, so a phase that runs again rebuilds nothing.
    fn checkout(&self, commit: &str, own: &BTreeSet<String>) -> Result<(), String> {
        self.ready(commit)?;
        if self.at(commit, own)? {
            return Ok(());
        }
        git(
            &self.work,
            &["checkout", "--quiet", "--detach", "--force", commit],
        )?;
        git(&self.work, &["clean", "-ffdxq"])?;
        Ok(())
    }

    /// True when the worktree is at `commit` with no change but to files in `own`.
    fn at(&self, commit: &str, own: &BTreeSet<String>) -> Result<bool, String> {
        let head = git(&self.work, &["rev-parse", "HEAD"])?;
        if head.trim() != commit {
            return Ok(false);
        }
        let status = git(
            &self.work,
            &[
                "-c",
                "status.renames=false",
                "status",
                "--porcelain=v1",
                "-z",
                "--untracked-files=all",
                "--ignored=matching",
            ],
        )?;
        Ok(status
            .split('\0')
            .filter(|entry| !entry.is_empty())
            .all(|entry| entry.get(3..).is_some_and(|path| own.contains(path))))
    }

    fn side(&self, side: &str) -> PathBuf {
        self.target.join(side)
    }

    /// The `cargo test` of `target`'s hidden tests on `side`, or its build alone.
    pub(crate) fn cargo(&self, side: &str, target: &Target, build: bool) -> Command {
        let mut command = Command::new("cargo");
        // Old tests run git too: none may reach the repository a caller's git named.
        for name in crate::runtime::ANOTHER_REPOSITORY {
            command.env_remove(name);
        }
        command
            .current_dir(&self.work)
            .args(["test", "--color", "never", "-p", &target.package])
            .args(&target.flags);
        match build {
            true => command.arg("--no-run"),
            false => command.arg("--").args(&target.names),
        };
        command
            .env("CARGO_TARGET_DIR", self.side(side))
            .env("CARGO_INCREMENTAL", "0")
            .env("CARGO_PROFILE_DEV_DEBUG", "0")
            .env("CARGO_PROFILE_TEST_DEBUG", "0");
        command
    }

    /// Runs one cargo of `side`, or tells that the run's time ran out first.
    fn run(&self, side: &str, target: &Target, build: bool) -> Result<Ran, String> {
        if self.stop.load(Ordering::SeqCst) {
            return Err(STOPPED.to_owned());
        }
        let until = self.began.checked_add(self.limit);
        let started = crate::clock::stopwatch();
        if until.is_some_and(|until| started >= until) {
            return Ok(Ran::Cut { counts: false });
        }
        let folder = self.side(side);
        fs::create_dir_all(&folder).map_err(|error| format!("{}: {error}", folder.display()))?;
        let log = folder.join(if build { "build.log" } else { "test.log" });
        let out = fs::File::create(&log).map_err(|error| error.to_string())?;
        let err = out.try_clone().map_err(|error| error.to_string())?;
        let mut child = self
            .cargo(side, target, build)
            .stdin(Stdio::null())
            .stdout(out)
            .stderr(err)
            .process_group(0)
            .spawn()
            .map_err(|error| format!("cargo: {error}"))?;
        let status = loop {
            if let Some(status) = child.try_wait().map_err(|error| error.to_string())? {
                break status;
            }
            if self.stop.load(Ordering::SeqCst) {
                crate::script::kill(child.id());
                let _ = child.wait();
                return Err(STOPPED.to_owned());
            }
            if until.is_some_and(|until| crate::clock::stopwatch() >= until) {
                crate::script::kill(child.id());
                let _ = child.wait();
                // A phase that started late in the run is no sign that the commit is slow.
                return Ok(Ran::Cut {
                    counts: started.duration_since(self.began) <= self.limit / 2,
                });
            }
            std::thread::sleep(Duration::from_millis(250));
        };
        // Tests that cargo left behind, as when a signal killed cargo alone.
        crate::script::kill(child.id());
        if self.stop.load(Ordering::SeqCst) {
            return Err(STOPPED.to_owned());
        }
        let output = fs::read(&log).map_err(|error| error.to_string())?;
        let mut run = cargo::read(&String::from_utf8_lossy(&output));
        run.fault |= std::os::unix::process::ExitStatusExt::signal(&status).is_some();
        if !run.fault && !run.early {
            self.worked.store(true, Ordering::SeqCst);
        }
        Ok(Ran::Done(run))
    }

    /// Picks the hunks `commit` hides from `parent`.
    pub fn select(&self, parent: &str, commit: &str) -> Result<Selection, String> {
        let mut args = vec!["diff", "-U0"];
        args.extend(DIFF);
        // `:(top)`, so a repository named by a subfolder reads every folder's files.
        args.extend([parent, commit, "--", ":(top)*.rs"]);
        let text = git(&self.repo, &args)?;
        let changes = self.changes(parent, commit)?;
        let read = |path: &Path| {
            git(
                &self.repo,
                &["cat-file", "blob", &format!("{commit}:{}", path.display())],
            )
            .ok()
        };
        let mut hidden: Vec<(diff::File, Vec<diff::Hunk>)> = Vec::new();
        let mut groups: BTreeMap<(String, Vec<String>), BTreeSet<String>> = BTreeMap::new();
        let mut moved = false;
        for file in diff::parse(&text) {
            if file.deleted {
                continue;
            }
            let new = read(Path::new(&file.path)).unwrap_or_default();
            let whole = rust::test_file(&file.path);
            let regions = rust::test_regions(&new);
            let inside = |line: usize| whole || regions.iter().any(|region| region.contains(&line));
            let picked: Vec<diff::Hunk> = file
                .hunks
                .iter()
                .filter_map(|hunk| test_part(hunk, &inside))
                .collect();
            if picked.is_empty() {
                continue;
            }
            let added: BTreeSet<usize> = picked.iter().flat_map(diff::Hunk::new_lines).collect();
            let Some((name, folder)) = package(&read, &file.path) else {
                continue;
            };
            let relative = Path::new(&file.path);
            let relative = relative.strip_prefix(&folder).unwrap_or(relative);
            // `:(top)` alone names the whole repository, and `:(top).` names nothing.
            let crate_dir = match folder.as_os_str().is_empty() {
                true => ":(top)".to_owned(),
                false => format!(":(top){}", folder.to_string_lossy()),
            };
            for test in rust::tests_named(&new, &added) {
                let pattern = format!("fn {test}\\b");
                let before = git(
                    &self.repo,
                    &["grep", "-q", "-E", &pattern, parent, "--", &crate_dir],
                );
                if before.is_ok() {
                    moved = true;
                    continue;
                }
                groups
                    .entry((name.clone(), flags(&read, &folder, relative)))
                    .or_default()
                    .insert(test);
            }
            hidden.push((file, picked));
        }
        let targets: Vec<Target> = groups
            .into_iter()
            .map(|((package, flags), names)| Target {
                package,
                flags,
                names: names.into_iter().collect(),
            })
            .collect();
        // A file the commit adds and a hidden line names is a fixture too, wherever it is.
        let picked: Vec<&Change> = changes
            .iter()
            .filter(|change| !change.path.ends_with(".rs"))
            .filter(|change| {
                fixture(&change.path) || change.status == 'A' && named(&change.path, &hidden)
            })
            .collect();
        Ok(Selection {
            submodule: picked.iter().any(|change| change.submodule),
            fixtures: picked
                .iter()
                .map(|change| (change.path.clone(), change.status == 'D'))
                .collect(),
            hidden,
            targets,
            moved,
        })
    }

    /// Each file `commit` changes from `parent`, with its status and whether it is a submodule.
    fn changes(&self, parent: &str, commit: &str) -> Result<Vec<Change>, String> {
        let raw = git(
            &self.repo,
            &[
                "diff",
                "--raw",
                "--no-renames",
                "--no-relative",
                "--no-ext-diff",
                "-z",
                parent,
                commit,
            ],
        )?;
        let words: Vec<&str> = raw.split('\0').collect();
        Ok(words
            .chunks(2)
            .filter_map(|pair| {
                let [meta, path] = pair else {
                    return None;
                };
                // `:<old mode> <new mode> <old blob> <new blob> <status>`
                let parts: Vec<&str> = meta.trim_start_matches(':').split(' ').collect();
                let [old, new, _, _, status] = parts[..] else {
                    return None;
                };
                Some(Change {
                    path: (*path).to_owned(),
                    status: status.chars().next()?,
                    submodule: old == "160000" || new == "160000",
                })
            })
            .collect())
    }
}

/// The part of `hunk` whose new lines `inside` keeps: all of it when every line is inside, the
/// lines inside when the hunk only adds lines, and nothing when it changes lines and is partly out.
fn test_part(hunk: &diff::Hunk, inside: &dyn Fn(usize) -> bool) -> Option<diff::Hunk> {
    let kept: Vec<usize> = hunk.new_lines().filter(|&line| inside(line)).collect();
    if kept.len() == hunk.new_len && (hunk.new_len > 0 || inside(hunk.new_start.max(1))) {
        return Some(hunk.clone());
    }
    if hunk.old_len > 0 || kept.is_empty() || kept.windows(2).any(|pair| pair[1] != pair[0] + 1) {
        return None;
    }
    let first = kept[0] - hunk.new_start;
    Some(diff::Hunk {
        old_start: hunk.old_start,
        old_len: 0,
        new_start: kept[0],
        new_len: kept.len(),
        added: hunk.added[first..first + kept.len()].to_vec(),
    })
}

#[cfg(test)]
mod tests;
