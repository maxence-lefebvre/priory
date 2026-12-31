//! The phases of one commit: build the commit, test it, build the parent with the hidden files,
//! and test it. The state folder keeps the steps each run finished, so a later run resumes where a
//! cut or a fault left off, and runs an interrupted step again.

use super::{
    Found, Miner, Ran, STOPPED, Selection, cargo, command, diff, git, pin, writable, write,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

/// Why a commit is tried again when this run's time ran out during one of its phases.
pub const CUT: &str = "the run's time ran out";

/// What one run of the miner made of a commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mined {
    Case {
        found: Found,
        tries: u32,
    },
    /// Not a case, for good.
    Not {
        why: String,
        tries: u32,
    },
    /// No verdict yet: a later run tries the commit again.
    Again {
        why: String,
        tries: u32,
    },
    /// Cargo or the machine failed a step. It counts as a try only through [`Miner::settle`],
    /// once another cargo step of the run worked, since an outage fails every step.
    Fault {
        why: String,
    },
}

/// What a commit's earlier runs did.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Progress {
    /// The tries that ended without a verdict and counted against the limit.
    tries: u32,
    /// Each finished step, by its name, with what it found.
    steps: BTreeMap<String, String>,
}

/// How a commit's phases ended in this run.
enum Ended {
    Verdict(Result<Found, String>),
    Again { why: &'static str, counts: bool },
    Fault(&'static str),
}

/// Writes `bytes` to `path` through a new file renamed over it, so a reader never sees half of it
/// and a link at `path` is replaced, never followed.
pub(crate) fn replace(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder).map_err(|error| format!("{}: {error}", folder.display()))?;
    }
    let new = path.with_extension("new");
    let _ = fs::remove_file(&new);
    write(&new, bytes)?;
    fs::rename(&new, path).map_err(|error| format!("{}: {error}", path.display()))
}

impl Miner {
    fn progress_file(&self, commit: &str) -> PathBuf {
        self.state.join("doing").join(format!("{commit}.json"))
    }

    fn progress(&self, commit: &str) -> Result<Progress, String> {
        let path = self.progress_file(commit);
        match fs::read(&path) {
            Ok(bytes) => Ok(serde_json::from_slice(&bytes).unwrap_or_default()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Progress::default()),
            Err(error) => Err(format!("{}: {error}", path.display())),
        }
    }

    fn save(&self, commit: &str, progress: &Progress) -> Result<(), String> {
        let bytes = serde_json::to_vec(progress).map_err(|error| error.to_string())?;
        replace(&self.progress_file(commit), &bytes)
    }

    /// Mines `commit`: the case, why it is not one, or why a later run must try it again. An error
    /// is a fault of the miner's own work, such as a stop.
    pub fn mine(&self, commit: &str) -> Result<Mined, String> {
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
            return Ok(Mined::Not {
                why: "has no parent".to_owned(),
                tries: 1,
            });
        };
        self.claim()?;
        self.ready(commit)?;
        let mut progress = self.progress(commit)?;
        let ended = self.phases(commit, &parent, &mut progress)?;
        let (why, counts) = match ended {
            Ended::Verdict(verdict) => {
                let _ = fs::remove_file(self.progress_file(commit));
                let tries = progress.tries + 1;
                return Ok(match verdict {
                    Ok(found) => Mined::Case { found, tries },
                    Err(why) => Mined::Not { why, tries },
                });
            }
            Ended::Again { why, counts } => (why, counts),
            Ended::Fault(why) => {
                return Ok(Mined::Fault {
                    why: why.to_owned(),
                });
            }
        };
        self.count(commit, progress, why, counts)
    }

    /// Counts a fault of `commit` as one of its tries, once [`Miner::worked`] says that the
    /// machine and cargo worked in this run.
    pub fn settle(&self, commit: &str, why: &str) -> Result<Mined, String> {
        let progress = self.progress(commit)?;
        self.count(commit, progress, why, true)
    }

    /// True once a cargo step of this run ended without a fault.
    pub fn worked(&self) -> bool {
        self.worked.load(Ordering::SeqCst)
    }

    fn count(
        &self,
        commit: &str,
        mut progress: Progress,
        why: &str,
        counts: bool,
    ) -> Result<Mined, String> {
        progress.tries += u32::from(counts);
        if progress.tries >= self.tries {
            let _ = fs::remove_file(self.progress_file(commit));
            let why = if why == CUT { "timeout" } else { why };
            return Ok(Mined::Not {
                why: why.to_owned(),
                tries: progress.tries,
            });
        }
        self.save(commit, &progress)?;
        Ok(Mined::Again {
            why: why.to_owned(),
            tries: progress.tries,
        })
    }

    /// Runs the phases the commit's earlier runs did not finish.
    fn phases(&self, commit: &str, parent: &str, progress: &mut Progress) -> Result<Ended, String> {
        let selection = self.select(parent, commit)?;
        if selection.targets.is_empty() {
            let why = match selection.moved {
                true => "only moves tests",
                false => "adds no Rust test",
            };
            return Ok(Ended::Verdict(Err(why.to_owned())));
        }
        if selection.submodule {
            return Ok(Ended::Verdict(Err(
                "a submodule among the hidden files".to_owned()
            )));
        }
        let mut at_commit = false;
        let mut commit_side = || -> Result<(), String> {
            if !at_commit {
                self.checkout(commit, &pin::FILES.map(str::to_owned).into())?;
                pin::pin(&self.work, &self.state)?;
                at_commit = true;
            }
            Ok(())
        };
        for (index, target) in selection.targets.iter().enumerate() {
            let step = format!("commit build {index}");
            if !progress.steps.contains_key(&step) {
                commit_side()?;
                let run = match self.run("commit", target, true)? {
                    Ran::Cut { counts } => return Ok(Ended::Again { why: CUT, counts }),
                    Ran::Done(run) => run,
                };
                if let Some(again) = again(&run) {
                    return Ok(again);
                }
                if !run.compiled {
                    return Ok(Ended::Verdict(Err("broken at the commit".to_owned())));
                }
                self.done(commit, progress, step, "built")?;
            }
            for time in 0..self.runs {
                let step = format!("commit test {index} {time}");
                if progress.steps.contains_key(&step) {
                    continue;
                }
                commit_side()?;
                let run = match self.run("commit", target, false)? {
                    Ran::Cut { counts } => return Ok(Ended::Again { why: CUT, counts }),
                    Ran::Done(run) => run,
                };
                if let Some(again) = again(&run) {
                    return Ok(again);
                }
                if let Some(why) = run.refuses(&target.names) {
                    let why = if time == 0 {
                        why
                    } else {
                        "flaky at the commit"
                    };
                    return Ok(Ended::Verdict(Err(why.to_owned())));
                }
                self.done(commit, progress, step, "passed")?;
            }
        }
        let patch = match self.parent_side(parent, commit, &selection)? {
            Ok(patch) => patch,
            Err(why) => return Ok(Ended::Verdict(Err(why))),
        };
        let mut kinds = BTreeSet::new();
        for (index, target) in selection.targets.iter().enumerate() {
            let step = format!("parent build {index}");
            let built = match progress.steps.get(&step) {
                Some(found) => found.clone(),
                None => {
                    let run = match self.run("parent", target, true)? {
                        Ran::Cut { counts } => return Ok(Ended::Again { why: CUT, counts }),
                        Ran::Done(run) => run,
                    };
                    if let Some(again) = again(&run) {
                        return Ok(again);
                    }
                    let found = if run.compiled { "built" } else { "compile" };
                    self.done(commit, progress, step, found)?;
                    found.to_owned()
                }
            };
            if built == "compile" {
                kinds.insert("compile");
                continue;
            }
            let step = format!("parent test {index}");
            let found = match progress.steps.get(&step) {
                Some(found) => found.clone(),
                None => {
                    let run = match self.run("parent", target, false)? {
                        Ran::Cut { counts } => return Ok(Ended::Again { why: CUT, counts }),
                        Ran::Done(run) => run,
                    };
                    if let Some(again) = again(&run) {
                        return Ok(again);
                    }
                    let found = if !run.compiled {
                        "compile"
                    } else if run.fails(&target.names) {
                        "fails"
                    } else if run.refuses(&target.names).is_some() {
                        "did not run"
                    } else {
                        "passes"
                    };
                    self.done(commit, progress, step, found)?;
                    found.to_owned()
                }
            };
            if found == "did not run" {
                return Ok(Ended::Verdict(Err(
                    "a named test did not run on the parent".to_owned(),
                )));
            }
            if found != "passes" {
                kinds.insert(if found == "compile" {
                    "compile"
                } else {
                    "fails"
                });
            }
        }
        let kind = match (kinds.contains("compile"), kinds.contains("fails")) {
            (true, _) => "compile",
            (false, true) => "fails",
            (false, false) => return Ok(Ended::Verdict(Err("passes on the parent".to_owned()))),
        };
        Ok(Ended::Verdict(Ok(Found {
            commit: commit.to_owned(),
            parent: parent.to_owned(),
            kind,
            targets: selection.targets,
            patch,
        })))
    }

    fn done(
        &self,
        commit: &str,
        progress: &mut Progress,
        step: String,
        found: &str,
    ) -> Result<(), String> {
        progress.steps.insert(step, found.to_owned());
        self.save(commit, progress)
    }

    /// Puts the worktree at `parent` with the hidden files of `commit`, and returns them as a
    /// patch on `parent`, or why the commit is not a case. Only the hidden files are staged, so
    /// the patch never holds the version pin.
    pub(super) fn parent_side(
        &self,
        parent: &str,
        commit: &str,
        selection: &Selection,
    ) -> Result<Result<Vec<u8>, String>, String> {
        let mut own: BTreeSet<String> = pin::FILES.map(str::to_owned).into();
        own.extend(selection.hidden.iter().map(|(file, _)| file.path.clone()));
        own.extend(selection.fixtures.iter().map(|(path, _)| path.clone()));
        self.checkout(parent, &own)?;
        for (file, picked) in &selection.hidden {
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
            let text = diff::splice(&old, &hunks);
            // Written only when it changed, so a resumed phase does not rebuild it.
            if fs::read(&path).ok().as_deref() != Some(text.as_bytes()) {
                write(&path, text.as_bytes())?;
            }
        }
        for (fixture, deleted) in &selection.fixtures {
            if *deleted {
                self.remove(fixture)?;
                continue;
            }
            let path = match writable(&self.work, fixture)? {
                Ok(path) => path,
                Err(why) => return Ok(Err(why)),
            };
            if fs::symlink_metadata(&path).is_ok_and(|meta| meta.is_dir()) {
                fs::remove_dir_all(&path)
                    .map_err(|error| format!("{}: {error}", path.display()))?;
            }
            // Checked out from the commit, so it keeps its mode, its link and its bytes.
            let literal = format!(":(top,literal){fixture}");
            if git(&self.work, &["checkout", "--quiet", commit, "--", &literal]).is_err() {
                if self.stop.load(Ordering::SeqCst) {
                    return Err(STOPPED.to_owned());
                }
                return Ok(Err(
                    "a fixture git cannot check out on the parent".to_owned()
                ));
            }
        }
        // Gone files leave the index first, so a folder that became a file can be added.
        let (present, gone): (Vec<&String>, Vec<&String>) = own
            .iter()
            .filter(|path| !pin::FILES.contains(&path.as_str()))
            .partition(|path| self.exists(path));
        for (paths, verb) in [
            (
                gone,
                &["rm", "--cached", "-r", "-q", "--ignore-unmatch", "--"][..],
            ),
            (present, &["add", "-A", "-f", "--"][..]),
        ] {
            if paths.is_empty() {
                continue;
            }
            let literal: Vec<String> = paths
                .iter()
                .map(|path| format!(":(top,literal){path}"))
                .collect();
            let mut args = verb.to_vec();
            args.extend(literal.iter().map(String::as_str));
            git(&self.work, &args)?;
        }
        let mut args = vec!["diff", "--cached", "--binary"];
        args.extend(super::DIFF);
        let patch = command(&self.work, &args);
        git(&self.work, &["reset", "--quiet"])?;
        pin::pin(&self.work, &self.state)?;
        Ok(Ok(patch?))
    }

    /// True when `path` is in the worktree itself: each folder on its way is a real folder, not
    /// a link, and the path is there. A path beyond a link counts as gone.
    fn exists(&self, path: &str) -> bool {
        let mut at = self.work.clone();
        let parts: Vec<_> = Path::new(path).components().collect();
        let Some((last, folders)) = parts.split_last() else {
            return false;
        };
        for part in folders {
            at.push(part);
            if !fs::symlink_metadata(&at).is_ok_and(|meta| meta.is_dir()) {
                return false;
            }
        }
        at.push(last);
        fs::symlink_metadata(&at).is_ok()
    }

    /// Removes the file `path` of the worktree, then each folder it leaves empty.
    fn remove(&self, path: &str) -> Result<(), String> {
        if !self.exists(path) {
            return Ok(());
        }
        let at = self.work.join(path);
        if fs::symlink_metadata(&at).is_ok_and(|meta| !meta.is_dir()) {
            fs::remove_file(&at).map_err(|error| format!("{}: {error}", at.display()))?;
        }
        for folder in at.ancestors().skip(1) {
            if folder == self.work || !folder.starts_with(&self.work) {
                break;
            }
            if fs::remove_dir(folder).is_err() {
                break;
            }
        }
        Ok(())
    }
}

/// The reason to try again when the machine or cargo failed `run`, rather than the code.
fn again(run: &cargo::Run) -> Option<Ended> {
    match (run.fault, run.early) {
        (true, _) => Some(Ended::Fault(cargo::FAULT)),
        (false, true) => Some(Ended::Fault(cargo::EARLY)),
        (false, false) => None,
    }
}
