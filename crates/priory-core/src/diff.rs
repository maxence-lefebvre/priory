//! A task's diff as its pull request shows it: from the merge base with the branch it goes into,
//! read from the task's worktree or, once that is gone, from its clone. Git runs on that folder
//! only, and runs no program the repository names (`runtime::diff_files`).

use priory_runtime::runtime;
use rusqlite::{Connection, OptionalExtension};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

mod parse;

/// The most files the file list returns.
pub const FILES: usize = 3_000;
/// The most lines, and bytes of their text, one read of a file's hunks returns.
pub const LINES: usize = 2_000;
pub const BYTES: usize = 256 * 1024;
/// A side of a file over this size is too large to show.
pub const BLOB: u64 = 8 << 20;
/// The most bytes git may print for a file list or for one file's patch.
const LISTED: usize = 32 << 20;
const PATCHED: usize = 16 << 20;
/// The file lists kept in memory, newest last. A pair of commits always has the same list.
const KEPT: usize = 16;

/// Where a task's diff is read from.
#[derive(Debug, Clone)]
pub struct At {
    dir: PathBuf,
    source: &'static str,
    /// The branch the pull request goes into, as the API names it.
    onto: String,
    base: String,
    head: String,
}

/// Why a task has no diff to show: `none` when there is nothing to read, `failed` when git failed.
#[derive(Debug, Clone)]
pub struct Missing {
    state: &'static str,
    reason: String,
}

fn none(reason: String) -> Missing {
    Missing {
        state: "none",
        reason,
    }
}

fn failed(reason: String) -> Missing {
    Missing {
        state: "failed",
        reason,
    }
}

/// Where task `task`'s diff is, or why it has none; `None` when there is no such task.
pub fn locate(
    db: &Connection,
    home: &Path,
    task: i64,
) -> rusqlite::Result<Option<Result<At, Missing>>> {
    let found: Option<(Option<String>, Option<String>, Option<String>)> = db
        .query_row(
            "SELECT worktree, branch,
               (SELECT base FROM pull_requests WHERE task = ?1 ORDER BY rowid DESC LIMIT 1)
             FROM tasks WHERE id = ?1",
            [task],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
    Ok(
        found.map(|(worktree, branch, onto)| match (worktree, branch) {
            (Some(worktree), Some(branch)) => {
                at(home, Path::new(&worktree), &branch, onto.as_deref())
            }
            _ => Err(none("the task has no branch yet".to_owned())),
        }),
    )
}

fn at(home: &Path, worktree: &Path, branch: &str, onto: Option<&str>) -> Result<At, Missing> {
    let clone = worktree
        .parent()
        .and_then(|parent| parent.strip_prefix(home.join("worktrees")).ok())
        .map(|repo| home.join("repos").join(repo));
    let (dir, source) = match clone {
        _ if worktree.join(".git").exists() => (worktree.to_path_buf(), "worktree"),
        Some(clone) if clone.join(".git").exists() => (clone, "clone"),
        _ => {
            return Err(none(
                "the task's worktree and its clone are gone".to_owned(),
            ));
        }
    };
    let branch_ref = format!("refs/heads/{branch}");
    let onto_ref = onto.map(|onto| format!("refs/remotes/origin/{onto}"));
    let mut refs = vec![branch_ref.as_str(), "refs/remotes/origin/HEAD"];
    refs.extend(onto_ref.as_deref());
    let mut found = runtime::ref_targets(&dir, &refs)
        .map_err(failed)?
        .into_iter();
    let (head, default, named) = (
        found.next().flatten(),
        found.next().flatten(),
        found.next().flatten(),
    );
    let Some(head) = head else {
        return Err(none(format!("branch {branch} is gone from the {source}")));
    };
    let named = onto.zip(named).map(|(onto, tip)| (onto.to_owned(), tip));
    let default = default.map(|tip| ("origin/HEAD".to_owned(), tip));
    let Some((onto, tip)) = named.or(default) else {
        return Err(none(format!(
            "the {source} has no origin/HEAD to diff against"
        )));
    };
    match merge_base(&dir, &tip, &head) {
        Ok(Some(base)) => Ok(At {
            dir,
            source,
            onto,
            base,
            head,
        }),
        Ok(None) => Err(none(format!(
            "branch {branch} shares no commit with {onto}"
        ))),
        Err(why) => Err(failed(why)),
    }
}

/// A folder and two commits.
type Key = (PathBuf, String, String);
/// What was read for each key, newest last.
type Kept<T> = LazyLock<Mutex<VecDeque<(Key, T)>>>;

static KEPT_BASES: Kept<Option<String>> = LazyLock::new(Mutex::default);

/// `runtime::merge_base`, kept for the next read of the same two commits.
fn merge_base(dir: &Path, tip: &str, head: &str) -> Result<Option<String>, String> {
    let key = (dir.to_path_buf(), tip.to_owned(), head.to_owned());
    let kept = KEPT_BASES.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((_, base)) = kept.iter().find(|(kept, _)| *kept == key) {
        return Ok(base.clone());
    }
    drop(kept);
    let base = runtime::merge_base(dir, tip, head)?;
    let mut kept = KEPT_BASES.lock().unwrap_or_else(PoisonError::into_inner);
    if kept.len() >= KEPT {
        kept.pop_front();
    }
    kept.push_back((key, base.clone()));
    Ok(base)
}
type Listed = Arc<Vec<parse::File>>;

static KEPT_LISTS: Kept<Listed> = LazyLock::new(Mutex::default);

/// The files `base` to `head` changes in `dir`, kept for the next read of the same pair.
fn listed(dir: &Path, base: &str, head: &str) -> Result<Listed, Missing> {
    let key = (dir.to_path_buf(), base.to_owned(), head.to_owned());
    let kept = KEPT_LISTS.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((_, files)) = kept.iter().find(|(kept, _)| *kept == key) {
        return Ok(files.clone());
    }
    drop(kept);
    let output = runtime::diff_files(dir, base, head, LISTED)
        .map_err(failed)?
        .ok_or_else(|| {
            failed(format!(
                "git printed over {} MB of file names",
                LISTED >> 20
            ))
        })?;
    let files = Arc::new(parse::files(&output).map_err(failed)?);
    let mut kept = KEPT_LISTS.lock().unwrap_or_else(PoisonError::into_inner);
    if !kept.iter().any(|(kept, _)| *kept == key) {
        if kept.len() >= KEPT {
            kept.pop_front();
        }
        kept.push_back((key, files.clone()));
    }
    Ok(files)
}

fn missing(missing: Missing) -> Value {
    json!({ "state": missing.state, "reason": missing.reason })
}

/// The `diff` of a task's detail: where it comes from, its commits and its totals, without its
/// files, which `files` lists.
pub fn totals(at: Result<At, Missing>) -> Value {
    let at = match at {
        Ok(at) => at,
        Err(why) => return missing(why),
    };
    let files = match listed(&at.dir, &at.base, &at.head) {
        Ok(files) => files,
        Err(why) => return missing(why),
    };
    let counted = files.iter().filter_map(|file| file.counts);
    let (added, deleted) =
        counted.fold((0, 0), |(a, d), (added, deleted)| (a + added, d + deleted));
    json!({
        "state": "ready",
        "source": at.source,
        "onto": at.onto,
        "base": at.base,
        "head": at.head,
        "files": files.len(),
        "added": added,
        "deleted": deleted,
        "binary": files.iter().filter(|file| file.counts.is_none()).count(),
    })
}

/// `task`, task `id`'s detail, with its `diff`, which the endpoint and `priory task --json` both
/// show. Read after the detail's snapshot, since git reads no state.
pub fn attach(
    db: &Connection,
    home: &Path,
    id: i64,
    task: Option<Value>,
) -> rusqlite::Result<Option<Value>> {
    let Some(mut task) = task else {
        return Ok(None);
    };
    task["diff"] = match locate(db, home, id)? {
        Some(at) => totals(at),
        None => Value::Null,
    };
    Ok(Some(task))
}

/// A read the client asked for that cannot be answered: its status and why.
pub type Refused = (u16, String);

/// The pair of commits a read names, both or neither, each a full sha that `dir` holds.
fn named_pair(
    at: &At,
    base: Option<&str>,
    head: Option<&str>,
) -> Result<(String, String), Refused> {
    match (base, head) {
        (None, None) => Ok((at.base.clone(), at.head.clone())),
        (Some(base), Some(head)) => {
            for (name, sha) in [("base", base), ("head", head)] {
                let full = (sha.len() == 40 || sha.len() == 64)
                    && sha
                        .bytes()
                        .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'));
                if !full {
                    return Err((400, format!("{name} is not a full commit sha")));
                }
                // The current pair was just read from the refs; another pair is checked.
                let current = sha == at.base || sha == at.head;
                if !current && runtime::commit_of(&at.dir, sha).as_deref() != Some(sha) {
                    return Err((404, format!("the {} holds no commit {sha}", at.source)));
                }
            }
            Ok((base.to_owned(), head.to_owned()))
        }
        _ => Err((400, "name both base and head, or neither".to_owned())),
    }
}

fn file_json(file: &parse::File) -> Value {
    json!({
        "path": file.path,
        "old_path": file.old_path,
        "status": file.status,
        "added": file.counts.map(|(added, _)| added),
        "deleted": file.counts.map(|(_, deleted)| deleted),
        "binary": file.counts.is_none(),
    })
}

/// `GET /api/tasks/{id}/files`: the first `FILES` files of the diff at its current commits, or at
/// `base` and `head`.
pub fn files(
    at: Result<At, Missing>,
    base: Option<&str>,
    head: Option<&str>,
) -> Result<Value, Refused> {
    let at = match at {
        Ok(at) => at,
        Err(why) => return Ok(missing(why)),
    };
    let (base, head) = named_pair(&at, base, head)?;
    let files = match listed(&at.dir, &base, &head) {
        Ok(files) => files,
        Err(why) => return Ok(missing(why)),
    };
    Ok(json!({
        "state": "ready",
        "source": at.source,
        "onto": at.onto,
        "base": base,
        "head": head,
        "total": files.len(),
        "cut": files.len() > FILES,
        "files": files.iter().take(FILES).map(file_json).collect::<Vec<_>>(),
    }))
}

/// What a read of one file's hunks asks for.
pub struct Asked<'a> {
    pub path: &'a str,
    pub base: &'a str,
    pub head: &'a str,
    /// The first line to return, counted over the file's hunks from 0.
    pub from: usize,
}

/// `GET /api/tasks/{id}/diff`: one file's hunks between `base` and `head`, from line `from`, at
/// most `LINES` lines and `BYTES` bytes of text. The path must be one the pair's file list names.
pub fn hunks(at: Result<At, Missing>, asked: &Asked) -> Result<Value, Refused> {
    let at = match at {
        Ok(at) => at,
        Err(why) => return Ok(missing(why)),
    };
    let (base, head) = named_pair(&at, Some(asked.base), Some(asked.head))?;
    let files = listed(&at.dir, &base, &head).map_err(|why| (500, why.reason))?;
    let Some(file) = files.iter().find(|file| file.path == asked.path) else {
        return Err((
            404,
            format!("{} is not a file this diff changes", asked.path),
        ));
    };
    let mut shown = file_json(file);
    shown["state"] = json!("ready");
    shown["base"] = json!(base);
    shown["head"] = json!(head);
    let sizes = [&file.old_blob, &file.new_blob]
        .into_iter()
        .filter(|blob| blob.bytes().any(|byte| byte != b'0'))
        .map(|blob| runtime::blob_size(&at.dir, blob).unwrap_or(0));
    let too_large = sizes.into_iter().any(|size| size > BLOB);
    let mut paths = vec![file.path.as_str()];
    paths.extend(file.old_path.as_deref());
    // A file git counts as binary has no lines to show.
    let patch = match (too_large, file.counts) {
        (true, _) => None,
        (false, None) => Some(Vec::new()),
        (false, Some(_)) => {
            runtime::diff_patch(&at.dir, &base, &head, &paths, PATCHED).map_err(|why| (500, why))?
        }
    };
    shown["too_large"] = json!(too_large || patch.is_none());
    let patch = match patch {
        Some(output) => parse::patch(&output).map_err(|why| (500, why))?,
        None => parse::Patch::default(),
    };
    shown["binary"] = json!(file.counts.is_none() || patch.binary);
    let (hunks, next) = page(&patch.hunks, asked.from);
    shown["hunks"] = json!(hunks);
    shown["cut"] = json!(next.is_some());
    shown["next"] = json!(next);
    Ok(shown)
}

/// The hunks' lines from line `from` on, at most `LINES` lines and `BYTES` bytes of text, each
/// hunk that has a line among them with its header, and the line the next read starts at.
fn page(hunks: &[parse::Hunk], from: usize) -> (Vec<Value>, Option<usize>) {
    let (mut shown, mut at, mut lines, mut bytes) = (Vec::new(), 0, 0, 0);
    for hunk in hunks {
        let mut kept = Vec::new();
        for line in &hunk.lines {
            if at >= from {
                if lines >= LINES || bytes + line.text.len() > BYTES && lines > 0 {
                    if !kept.is_empty() {
                        shown.push(hunk_json(hunk, kept));
                    }
                    return (shown, Some(at));
                }
                lines += 1;
                bytes += line.text.len();
                kept.push(json!({
                    "kind": line.kind.name(),
                    "old": line.old,
                    "new": line.new,
                    "text": line.text,
                    "clipped": line.clipped,
                    "no_newline": line.no_newline,
                }));
            }
            at += 1;
        }
        if !kept.is_empty() {
            shown.push(hunk_json(hunk, kept));
        }
    }
    (shown, None)
}

fn hunk_json(hunk: &parse::Hunk, lines: Vec<Value>) -> Value {
    json!({
        "old_start": hunk.old_start,
        "old_lines": hunk.old_lines,
        "new_start": hunk.new_start,
        "new_lines": hunk.new_lines,
        "header": hunk.header,
        "lines": lines,
    })
}
