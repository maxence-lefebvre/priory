//! How the daemon finds a cloud run's branch on `origin` before it recorded one: by the run's
//! `Priory-Run` trailer on a commit since the run's start, or by the name older prompts gave.

use priory_runtime::cloud::{self, NotTaken};
use priory_runtime::runtime;
use std::collections::BTreeMap;
use std::path::Path;

/// What the daemon learned of each tip it looked at since the run's start moved last. A tip's
/// commits never change, so each tip costs its checks once per start.
#[derive(Default, Clone)]
pub(super) struct Known {
    head: String,
    verdicts: BTreeMap<String, Verdict>,
}

#[derive(Clone, Copy)]
struct Verdict {
    /// It is the start or descends from it.
    descends: bool,
    /// A commit of it that the start lacks carries the run's trailer.
    marked: bool,
    /// Its commits since the start hold the cloud key.
    leaks: bool,
}

/// The branch a search found.
pub(super) struct On {
    pub name: String,
    /// Another candidate branch is at the same commit, so the daemon cannot tell which one the
    /// session pushed, and records neither.
    pub tied: bool,
}

/// What a search found, and what it learned.
pub(super) struct Searched {
    pub known: Known,
    pub found: Result<Option<(On, String)>, NotTaken>,
    /// The branches that descend from the start with no commit of the run's trailer.
    pub unmarked: Vec<String>,
}

/// Looks on `origin` for the branch of the run whose token is `token` and whose session started at
/// `head`. A candidate is a `claude/` branch with a commit since `head` that carries the trailer,
/// or `legacy`. A branch whose commits since `head` hold the cloud key whose hash is `hash` fails the
/// step, and so does a candidate off `head` when no candidate descends from it. Of the candidates,
/// one behind another is dropped, and two at different commits are an error: Priory takes neither.
/// With no candidate, a tip it could not read is an error, so a poll after it looks again.
pub(super) fn search(
    worktree: &Path,
    head: &str,
    token: &str,
    legacy: &str,
    hash: Option<&str>,
    mut known: Known,
) -> Searched {
    if known.head != head {
        known = Known {
            head: head.to_owned(),
            verdicts: BTreeMap::new(),
        };
    }
    let mut unmarked = Vec::new();
    let found = find(
        worktree,
        head,
        token,
        legacy,
        hash,
        &mut known,
        &mut unmarked,
    );
    Searched {
        known,
        found,
        unmarked,
    }
}

fn find(
    worktree: &Path,
    head: &str,
    token: &str,
    legacy: &str,
    hash: Option<&str>,
    known: &mut Known,
    unmarked: &mut Vec<String>,
) -> Result<Option<(On, String)>, NotTaken> {
    let branches = cloud::claude_branches(worktree, head).map_err(NotTaken::Later)?;
    let mut new: Vec<&str> = branches
        .iter()
        .map(|(_, tip)| tip.as_str())
        .filter(|tip| !known.verdicts.contains_key(*tip))
        .collect();
    new.sort_unstable();
    new.dedup();
    let mut skipped = cloud::fetch_tips(worktree, &new).map_err(NotTaken::Later)?;
    let fetched: Vec<&str> = new
        .into_iter()
        .filter(|tip| !skipped.iter().any(|(bad, _)| bad == tip))
        .collect();
    for tip in fetched {
        let old_name = branches
            .iter()
            .any(|(name, at)| at == tip && name == legacy);
        match judge(worktree, head, tip, token, old_name, hash) {
            Ok(verdict) => {
                known.verdicts.insert(tip.to_owned(), verdict);
            }
            Err(error) => skipped.push((tip.to_owned(), error)),
        }
    }
    for (tip, error) in &skipped {
        eprintln!("priory daemon: skipped the cloud branch tip {tip}: {error}");
    }
    known
        .verdicts
        .retain(|tip, _| branches.iter().any(|(_, listed)| listed == tip));
    let mut candidates: Vec<(&str, &str)> = Vec::new();
    let mut off_start: Vec<(&str, &str)> = Vec::new();
    for (name, tip) in &branches {
        let Some(verdict) = known.verdicts.get(tip) else {
            continue;
        };
        if verdict.leaks {
            return Err(NotTaken::Never(format!(
                "`{name}` has commits since {head}, where the session started, that hold the cloud key, so Priory took none of them. Make a new key"
            )));
        }
        let ours = verdict.marked || name == legacy;
        match (ours, verdict.descends) {
            (true, true) => candidates.push((name, tip)),
            (true, false) => off_start.push((name, tip)),
            (false, true) => unmarked.push(name.clone()),
            (false, false) => {}
        }
    }
    // A candidate behind another, such as a copy of an earlier push, is not the session's last.
    let tips: Vec<&str> = candidates.iter().map(|(_, tip)| *tip).collect();
    let behind = |tip: &str| {
        tips.iter().any(|other| {
            *other != tip && cloud::descends_from(worktree, tip, other).unwrap_or(false)
        })
    };
    candidates.retain(|(_, tip)| !behind(tip));
    // The session's own branch goes before the name older prompts gave.
    candidates.sort_by_key(|(name, _)| *name == legacy);
    let Some((_, tip)) = candidates.first().copied() else {
        if let Some((name, tip)) = off_start.first() {
            return Err(NotTaken::Never(format!(
                "`{name}` holds this run's push at {tip}, which does not descend from {head}, where the session started"
            )));
        }
        if let Some((tip, error)) = skipped.first() {
            return Err(NotTaken::Later(format!(
                "Priory could not read the branch tip {tip}: {error}"
            )));
        }
        return Ok(None);
    };
    if candidates.iter().any(|(_, other)| *other != tip) {
        let names: Vec<_> = candidates
            .iter()
            .map(|(name, _)| format!("`{name}`"))
            .collect();
        return Err(NotTaken::Later(format!(
            "branches {} each hold a push of this run at different commits, so Priory took neither. Delete all but one",
            names.join(", ")
        )));
    }
    let on = On {
        name: candidates[0].0.to_owned(),
        tied: candidates.len() > 1,
    };
    Ok(Some((on, tip.to_owned())))
}

/// What `tip` is to the run whose token is `token` and whose session started at `head`. Its
/// commits are screened for the key whose hash is `hash` when the tip descends from `head`, carries
/// the token, or is at the run's `old_name`.
fn judge(
    worktree: &Path,
    head: &str,
    tip: &str,
    token: &str,
    old_name: bool,
    hash: Option<&str>,
) -> Result<Verdict, String> {
    let descends = cloud::descends_from(worktree, head, tip)?;
    let marked = cloud::carries(worktree, head, tip, token)?;
    let leaks = match hash.filter(|_| descends || marked || old_name) {
        Some(hash) => holds_key(worktree, head, tip, hash)?,
        None => false,
    };
    Ok(Verdict {
        descends,
        marked,
        leaks,
    })
}

/// Whether the commits of `commit` that `head` lacks hold the cloud key whose hash is `hash`.
pub(super) fn holds_key(
    worktree: &Path,
    head: &str,
    commit: &str,
    hash: &str,
) -> Result<bool, String> {
    let range = format!("{head}..{commit}");
    // Every change in full: a merge's against each parent, binary and `-diff` files as text,
    // and no diff driver or textconv of the repository's.
    let log = [
        "log",
        "-p",
        "-m",
        "--text",
        "--no-textconv",
        "--no-ext-diff",
        "--no-color",
        "--format=commit %H%nAuthor: %an <%ae>%nCommitter: %cn <%ce>%n%B",
        &range,
    ];
    let shown = runtime::run(runtime::git(worktree).args(log))?;
    Ok(crate::diocese::holds_token(&shown, hash))
}
