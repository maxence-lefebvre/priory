//! `priory cases mine`: a past commit that added Rust tests becomes a case whose hidden tests pass
//! at the commit and fail, or do not compile, on its parent with only the tests applied. No model
//! runs. [cases.md](../../../docs/reference/cases.md#mined-cases) lists what a mined case holds.

pub mod cargo;
pub mod diff;
pub mod rust;
pub mod seal;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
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
    /// The hidden tests, as a patch on the parent.
    pub patch: String,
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
}

fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(dir)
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
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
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

    fn checkout(&self, commit: &str) -> Result<(), String> {
        if !self.work.join(".git").exists() {
            let work = self.work.to_string_lossy();
            git(&self.repo, &["worktree", "add", "--detach", &work, commit])?;
        }
        git(
            &self.work,
            &["checkout", "--quiet", "--detach", "--force", commit],
        )?;
        git(&self.work, &["clean", "-fdq"])?;
        Ok(())
    }

    /// Runs one target's hidden tests, or None when the run passed the timeout.
    fn test(&self, target: &Target) -> Result<Option<cargo::Run>, String> {
        let log = self.target.join("mine.log");
        fs::create_dir_all(&self.target).map_err(|error| error.to_string())?;
        let out = fs::File::create(&log).map_err(|error| error.to_string())?;
        let err = out.try_clone().map_err(|error| error.to_string())?;
        let mut child = Command::new("cargo")
            .current_dir(&self.work)
            .args(["test", "--color", "never", "-p", &target.package])
            .args(&target.flags)
            .arg("--")
            .args(&target.names)
            .env("CARGO_TARGET_DIR", &self.target)
            .env("CARGO_INCREMENTAL", "0")
            .env("CARGO_PROFILE_DEV_DEBUG", "0")
            .env("CARGO_PROFILE_TEST_DEBUG", "0")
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

    /// Mines `commit`: the case, or why it is not one. An error is a fault of the miner's own work.
    pub fn mine(&self, commit: &str) -> Result<Result<Found, String>, String> {
        let parent = match git(&self.repo, &["rev-parse", &format!("{commit}^")]) {
            Ok(parent) => parent.trim().to_owned(),
            Err(_) => return Ok(Err("has no parent".to_owned())),
        };
        let text = git(
            &self.repo,
            &[
                "diff",
                "-U0",
                "--no-renames",
                "--no-color",
                &parent,
                commit,
                "--",
                "*.rs",
            ],
        )?;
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
                    &["grep", "-q", "-E", &pattern, &parent, "--", &crate_dir],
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
        if targets.is_empty() {
            let why = match moved {
                true => "only moves tests",
                false => "adds no Rust test",
            };
            return Ok(Err(why.to_owned()));
        }
        for target in &targets {
            for run in 0..self.runs {
                let Some(result) = self.test(target)? else {
                    return Ok(Err("timeout".to_owned()));
                };
                if let Some(why) = result.refuses(&target.names) {
                    let why = if run == 0 { why } else { "flaky at the commit" };
                    return Ok(Err(why.to_owned()));
                }
            }
        }
        self.checkout(&parent)?;
        for (file, picked) in &hidden {
            let old = match file.added {
                true => String::new(),
                false => git(&self.repo, &["show", &format!("{parent}:{}", file.path)])?,
            };
            let hunks: Vec<&diff::Hunk> = picked.iter().collect();
            let path = self.work.join(&file.path);
            if let Some(folder) = path.parent() {
                fs::create_dir_all(folder).map_err(|error| error.to_string())?;
            }
            fs::write(&path, diff::splice(&old, &hunks)).map_err(|error| error.to_string())?;
        }
        git(&self.work, &["add", "-A"])?;
        let patch = git(&self.work, &["diff", "--cached", "--no-color"])?;
        let mut kind = None;
        for target in &targets {
            let Some(result) = self.test(target)? else {
                return Ok(Err("timeout".to_owned()));
            };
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
mod tests {
    use super::*;

    fn added(new_start: usize, lines: &[&str]) -> diff::Hunk {
        diff::Hunk {
            old_start: 3,
            old_len: 0,
            new_start,
            new_len: lines.len(),
            added: lines.iter().map(|line| (*line).to_owned()).collect(),
        }
    }

    #[test]
    fn an_added_hunk_keeps_only_its_lines_inside_a_test_region() {
        let hunk = added(
            4,
            &["", "pub fn two() {}", "", "#[cfg(test)]", "mod tests {}"],
        );

        let part = test_part(&hunk, &|line| line >= 7).unwrap();

        assert_eq!(part, added(7, &["#[cfg(test)]", "mod tests {}"]));
        assert_eq!(test_part(&hunk, &|_| true), Some(hunk.clone()));
        assert_eq!(test_part(&hunk, &|_| false), None);
        let changed = diff::Hunk { old_len: 1, ..hunk };
        assert_eq!(test_part(&changed, &|line| line >= 7), None);
    }
}
