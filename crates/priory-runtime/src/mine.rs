//! `priory cases mine`: a past commit that added Rust tests becomes a case whose hidden tests pass
//! at the commit and fail, or do not compile, on its parent with only the tests applied. No model
//! runs. [cases.md](../../../docs/reference/cases.md#mined-cases) lists what a mined case holds.

pub mod cargo;
pub mod diff;
pub mod rust;
pub mod seal;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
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

/// Where the miner works: one worktree of `repo` and one cargo target folder, reused by each case.
pub struct Miner {
    pub repo: PathBuf,
    pub work: PathBuf,
    pub target: PathBuf,
    /// How long one `cargo test` may run.
    pub timeout: Duration,
    /// How many times the hidden tests must pass at the commit.
    pub runs: usize,
    /// Set when the miner must stop: its cargo and the tests cargo runs are killed.
    pub stop: Arc<AtomicBool>,
}

/// Why a commit is not a case when it changes a fixture outside a `tests` folder.
pub const OUTSIDE_TESTS: &str = "changes a fixture outside a tests folder";

/// Refuses `state` inside a git work tree, and `state` or one of `paths` inside `bank`: committed
/// with the bank, the log in `state` would tell which cases were sealed.
pub fn state(state: &Path, bank: &Path, paths: &[&Path]) -> Result<(), String> {
    let whole = full(state)?;
    if let Some(tree) = seal::work_tree(&whole) {
        return Err(format!(
            "{} is inside the git work tree {}: keep the miner's state outside every checkout",
            state.display(),
            tree.display()
        ));
    }
    let mut all = vec![state];
    all.extend(paths);
    outside(bank, &all)
}

const STOPPED: &str = "stopped by a signal: cargo and its tests were killed";

/// What a commit hides: the test hunks of each Rust file, and the targets whose tests they add.
pub struct Selection {
    pub hidden: Vec<(diff::File, Vec<diff::Hunk>)>,
    pub targets: Vec<Target>,
    /// True when a test the commit adds was already on the parent.
    pub moved: bool,
    /// The fixtures the commit changes, each with true when it deletes it.
    pub fixtures: Vec<(String, bool)>,
    /// The files other than Rust the commit changes in a fixture folder outside `tests`.
    pub outside_tests: Vec<String>,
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
const DIFF: [&str; 7] = [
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

/// True when `path` is a file the tests read rather than Rust: a non-`.rs` file under a `tests`
/// folder.
fn fixture(path: &str) -> bool {
    !path.ends_with(".rs") && Path::new(path).iter().any(|part| part == "tests")
}

/// True when `path` is a file other than Rust in a folder that holds fixtures, outside `tests`:
/// `examples`, `fixtures` or `testdata`. The hidden patch does not hold such a file.
fn fixture_outside_tests(path: &str) -> bool {
    !path.ends_with(".rs")
        && !fixture(path)
        && Path::new(path)
            .iter()
            .any(|part| part == "examples" || part == "fixtures" || part == "testdata")
}

/// The cargo package that holds `path`, a file of the worktree, with the folder of its manifest.
fn package(work: &Path, path: &str) -> Option<(String, PathBuf)> {
    let file = work.join(path);
    for folder in file.ancestors().skip(1) {
        if !folder.starts_with(work) {
            break;
        }
        let Ok(text) = fs::read_to_string(folder.join("Cargo.toml")) else {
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
fn flags(folder: &Path, relative: &Path) -> Vec<String> {
    let mut parts = relative
        .iter()
        .map(|part| part.to_string_lossy().into_owned());
    if parts.next().as_deref() == Some("tests") {
        let name = parts.next().unwrap_or_default();
        return vec!["--test".to_owned(), name.trim_end_matches(".rs").to_owned()];
    }
    let binary = relative == Path::new("src/main.rs") || relative.starts_with("src/bin");
    match !binary && folder.join("src/lib.rs").exists() {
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
            &["log", "--no-merges", "--format=%H %s", &range],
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

    fn checkout(&self, commit: &str) -> Result<(), String> {
        let shown = self.work.display();
        let empty = match fs::read_dir(&self.work) {
            Ok(mut entries) => entries.next().is_none(),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => true,
            Err(error) => return Err(format!("{shown}: {error}")),
        };
        if empty {
            let work = self.work.to_string_lossy();
            git(&self.repo, &["worktree", "add", "--detach", &work, commit])?;
            let dir = git(&self.work, &["rev-parse", "--absolute-git-dir"])?;
            fs::write(Path::new(dir.trim()).join(MARK), "")
                .map_err(|error| format!("{}: {error}", dir.trim()))?;
        } else if !self.made() {
            return Err(format!(
                "{shown}: not a worktree priory cases mine made, so it is never checked out or \
                 cleaned: give --work a new folder"
            ));
        }
        if full(&self.target)?.starts_with(full(&self.work)?) {
            return Err(format!(
                "{}: the target folder is inside the worktree {shown}",
                self.target.display()
            ));
        }
        git(
            &self.work,
            &["checkout", "--quiet", "--detach", "--force", commit],
        )?;
        git(&self.work, &["clean", "-ffdxq"])?;
        Ok(())
    }

    /// Runs one target's hidden tests, or None when the run passed the timeout.
    /// The `cargo test` of `target`'s hidden tests.
    pub(crate) fn cargo(&self, target: &Target) -> Command {
        let mut command = Command::new("cargo");
        // Old tests run git too: none may reach the repository a caller's git named.
        for name in crate::runtime::ANOTHER_REPOSITORY {
            command.env_remove(name);
        }
        command
            .current_dir(&self.work)
            .args(["test", "--color", "never", "-p", &target.package])
            .args(&target.flags)
            .arg("--")
            .args(&target.names)
            .env("CARGO_TARGET_DIR", &self.target)
            .env("CARGO_INCREMENTAL", "0")
            .env("CARGO_PROFILE_DEV_DEBUG", "0")
            .env("CARGO_PROFILE_TEST_DEBUG", "0");
        command
    }

    fn test(&self, target: &Target) -> Result<Option<cargo::Run>, String> {
        if self.stop.load(Ordering::SeqCst) {
            return Err(STOPPED.to_owned());
        }
        let log = self.target.join("mine.log");
        fs::create_dir_all(&self.target).map_err(|error| error.to_string())?;
        let out = fs::File::create(&log).map_err(|error| error.to_string())?;
        let err = out.try_clone().map_err(|error| error.to_string())?;
        let mut child = self
            .cargo(target)
            .stdin(Stdio::null())
            .stdout(out)
            .stderr(err)
            .process_group(0)
            .spawn()
            .map_err(|error| format!("cargo: {error}"))?;
        let started = Instant::now();
        loop {
            if child
                .try_wait()
                .map_err(|error| error.to_string())?
                .is_some()
            {
                break;
            }
            if self.stop.load(Ordering::SeqCst) {
                crate::script::kill(child.id());
                let _ = child.wait();
                return Err(STOPPED.to_owned());
            }
            if started.elapsed() > self.timeout {
                crate::script::kill(child.id());
                let _ = child.wait();
                return Ok(None);
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        let output = fs::read(&log).map_err(|error| error.to_string())?;
        Ok(Some(cargo::read(&String::from_utf8_lossy(&output))))
    }

    /// Checks out `commit` and picks the hunks it hides from `parent`.
    pub fn select(&self, parent: &str, commit: &str) -> Result<Selection, String> {
        let mut args = vec!["diff", "-U0"];
        args.extend(DIFF);
        // `:(top)`, so a repository named by a subfolder reads every folder's files.
        args.extend([parent, commit, "--", ":(top)*.rs"]);
        let text = git(&self.repo, &args)?;
        let names = git(
            &self.repo,
            &[
                "diff",
                "--name-status",
                "--no-renames",
                "--no-relative",
                "-z",
                parent,
                commit,
            ],
        )?;
        let words: Vec<&str> = names.split('\0').collect();
        let fixtures = words
            .chunks(2)
            .filter_map(|pair| match pair {
                [status, path] if fixture(path) => Some(((*path).to_owned(), *status == "D")),
                _ => None,
            })
            .collect();
        let outside_tests = words
            .chunks(2)
            .filter_map(|pair| match pair {
                [_, path] if fixture_outside_tests(path) => Some((*path).to_owned()),
                _ => None,
            })
            .collect();
        self.checkout(commit)?;
        let mut hidden: Vec<(diff::File, Vec<diff::Hunk>)> = Vec::new();
        let mut groups: BTreeMap<(String, Vec<String>), BTreeSet<String>> = BTreeMap::new();
        let mut moved = false;
        for file in diff::parse(&text) {
            if file.deleted {
                continue;
            }
            let new = fs::read_to_string(self.work.join(&file.path)).unwrap_or_default();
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
            let Some((name, folder)) = package(&self.work, &file.path) else {
                continue;
            };
            let relative = self.work.join(&file.path);
            let relative = relative.strip_prefix(&folder).unwrap_or(&relative);
            let crate_dir = folder.strip_prefix(&self.work).unwrap_or(&folder);
            let crate_dir = match crate_dir.as_os_str().is_empty() {
                true => ".".to_owned(),
                false => crate_dir.to_string_lossy().into_owned(),
            };
            for test in rust::tests_named(&new, &added) {
                let pattern = format!("fn {test}\\b");
                let before = git(
                    &self.repo,
                    &[
                        "grep",
                        "-q",
                        "-E",
                        &pattern,
                        parent,
                        "--",
                        &format!(":(top){crate_dir}"),
                    ],
                );
                if before.is_ok() {
                    moved = true;
                    continue;
                }
                groups
                    .entry((name.clone(), flags(&folder, relative)))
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
        Ok(Selection {
            hidden,
            targets,
            moved,
            fixtures,
            outside_tests,
        })
    }

    /// Mines `commit`: the case, or why it is not one. An error is a fault of the miner's own work.
    pub fn mine(&self, commit: &str) -> Result<Result<Found, String>, String> {
        if self.stop.load(Ordering::SeqCst) {
            return Err(STOPPED.to_owned());
        }
        // A git that fails, as on a stop, is the miner's fault and no verdict on the commit.
        let parents = git(
            &self.repo,
            &[
                "rev-list",
                "--parents",
                "-n",
                "1",
                "--end-of-options",
                commit,
            ],
        )?;
        let Some(parent) = parents.split_whitespace().nth(1).map(str::to_owned) else {
            return Ok(Err("has no parent".to_owned()));
        };
        let Selection {
            hidden,
            targets,
            moved,
            fixtures,
            outside_tests,
        } = self.select(&parent, commit)?;
        if targets.is_empty() {
            let why = match moved {
                true => "only moves tests",
                false => "adds no Rust test",
            };
            return Ok(Err(why.to_owned()));
        }
        if !outside_tests.is_empty() {
            return Ok(Err(OUTSIDE_TESTS.to_owned()));
        }
        for target in &targets {
            for run in 0..self.runs {
                let Some(result) = self.test(target)? else {
                    return Ok(Err("timeout".to_owned()));
                };
                if let Some(why) = result.refuses(&target.names) {
                    let settled = run == 0 || why == cargo::FAULT || why == cargo::EARLY;
                    let why = if settled { why } else { "flaky at the commit" };
                    return Ok(Err(why.to_owned()));
                }
            }
        }
        self.checkout(&parent)?;
        for (file, picked) in &hidden {
            let old = match file.added {
                true => String::new(),
                false => git(
                    &self.repo,
                    &["cat-file", "blob", &format!("{parent}:{}", file.path)],
                )?,
            };
            let hunks: Vec<&diff::Hunk> = picked.iter().collect();
            let path = match writable(&self.work, &file.path)? {
                Ok(path) => path,
                Err(why) => return Ok(Err(why)),
            };
            write(&path, diff::splice(&old, &hunks).as_bytes())?;
        }
        for (fixture, deleted) in &fixtures {
            let path = match writable(&self.work, fixture)? {
                Ok(path) => path,
                Err(why) => return Ok(Err(why)),
            };
            if *deleted {
                if fs::symlink_metadata(&path).is_ok() {
                    fs::remove_file(&path)
                        .map_err(|error| format!("{}: {error}", path.display()))?;
                }
                continue;
            }
            // Checked out from the commit, so it keeps its mode, its link and its bytes.
            git(
                &self.work,
                &[
                    "checkout",
                    "--quiet",
                    commit,
                    "--",
                    &format!(":(top,literal){fixture}"),
                ],
            )?;
        }
        // `-f`, so a fixture that `.gitignore` covers is in the patch too.
        git(&self.work, &["add", "-A", "-f"])?;
        let mut args = vec!["diff", "--cached", "--binary"];
        args.extend(DIFF);
        let patch = command(&self.work, &args)?;
        let mut kind = None;
        for target in &targets {
            let Some(result) = self.test(target)? else {
                return Ok(Err("timeout".to_owned()));
            };
            if result.early || result.fault {
                git(&self.work, &["reset", "--quiet"])?;
                let why = if result.fault {
                    cargo::FAULT
                } else {
                    cargo::EARLY
                };
                return Ok(Err(why.to_owned()));
            }
            if !result.compiled {
                kind = Some("compile");
            } else if result.fails(&target.names) {
                kind = kind.or(Some("fails"));
            } else if result.refuses(&target.names).is_some() {
                git(&self.work, &["reset", "--quiet"])?;
                return Ok(Err("a named test did not run on the parent".to_owned()));
            }
        }
        git(&self.work, &["reset", "--quiet"])?;
        Ok(match kind {
            Some(kind) => Ok(Found {
                commit: commit.to_owned(),
                parent,
                kind,
                targets,
                patch,
            }),
            None => Err("passes on the parent".to_owned()),
        })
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
