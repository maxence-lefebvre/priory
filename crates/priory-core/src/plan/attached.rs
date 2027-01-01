//! The plan documents an asker attaches to an ask of the `ask` tool or `priory ask`: read beneath
//! the asker's folder by the approval step's rule, and compared again when the ask is answered.

use super::{Contents, Refused, Shown, hash, read, say_refused};
use rusqlite::{OptionalExtension, Transaction, params};
use serde_json::Value;
use std::path::{Path, PathBuf};

/// The most documents one ask attaches.
pub(crate) const MOST: usize = super::FILES.len();

/// The documents an asker attached, each resolved to the path Priory reads, and the folder each
/// must lie beneath.
pub(crate) struct Attachment {
    folder: PathBuf,
    paths: Vec<String>,
    files: Vec<Shown>,
    contents: Contents,
}

impl Attachment {
    /// The documents `plans`, a list of paths, names, read beneath `folder`. None when it names
    /// none. Refused when a path is not one Priory reads, so the asker can fix it.
    pub(crate) fn read(plans: &Value, folder: Option<&Path>) -> Result<Option<Self>, String> {
        let paths = match plans {
            Value::Null => return Ok(None),
            Value::Array(paths) => paths
                .iter()
                .map(|path| path.as_str().filter(|path| !path.trim().is_empty()))
                .collect::<Option<Vec<_>>>()
                .ok_or("plans must be a list of file paths")?,
            _ => return Err("plans must be a list of file paths".to_owned()),
        };
        if paths.is_empty() {
            return Ok(None);
        }
        if paths.len() > MOST {
            return Err(format!(
                "plans takes at most {MOST} files, not {}",
                paths.len()
            ));
        }
        let folder = folder
            .and_then(|folder| folder.canonicalize().ok())
            .ok_or("plans: this ask has no folder to read a plan from")?;
        let paths: Vec<String> = paths
            .iter()
            .map(|path| resolved(&folder, path).to_string_lossy().into_owned())
            .collect();
        if paths[1..].contains(&paths[0]) {
            return Err("plans names the same file twice".to_owned());
        }
        let found = documents(&folder, &paths);
        let mut files = Vec::new();
        for (path, found) in paths.iter().zip(found.iter()) {
            match found {
                Ok(Some((shown, _))) => files.push(shown.clone()),
                Ok(None) => return Err(format!("plans: there is no file {path}")),
                Err(refused) => {
                    return Err(format!(
                        "plans: Priory does not attach {path}: {}",
                        why(*refused, &folder)
                    ));
                }
            }
        }
        Ok(Some(Attachment {
            contents: contents(&found),
            folder,
            paths,
            files,
        }))
    }

    /// The text the ask shows of each document.
    pub(crate) fn texts(&self) -> impl Iterator<Item = crate::pictures::Text<'_>> {
        self.files.iter().map(|file| crate::pictures::Text {
            plan: file.path.as_deref(),
            text: &file.text,
        })
    }

    /// The hash of each document, as `ask_outside` compares it with the stored one.
    pub(crate) fn hashes(&self) -> String {
        serde_json::to_string(&self.contents).expect("hashes serialize")
    }

    /// Stores the documents as the plan ask `ask` shows, in place of any it showed.
    pub(crate) fn store(&self, tx: &Transaction, ask: i64) -> rusqlite::Result<()> {
        tx.execute(
            "INSERT OR REPLACE INTO ask_attachments (ask, folder, paths, files, contents)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                ask,
                self.folder.to_string_lossy(),
                serde_json::to_string(&self.paths).expect("paths serialize"),
                serde_json::to_string(&self.files).expect("plans serialize"),
                self.hashes(),
            ],
        )
        .map(drop)
    }
}

/// `path` as the asker named it: from `~/`, absolute, or from `folder`.
fn resolved(folder: &Path, path: &str) -> PathBuf {
    let home = std::env::var_os("HOME").filter(|home| !home.is_empty());
    match (path.strip_prefix("~/"), home) {
        (Some(rest), Some(home)) => Path::new(&home).join(rest),
        _ => folder.join(path),
    }
}

/// Why Priory does not read a document beneath `folder`.
fn why(refused: Refused, folder: &Path) -> String {
    match refused {
        Refused::Outside => format!(
            "it is not a regular file beneath {}, such as a symlink or a file outside it",
            folder.display()
        ),
        Refused::Long => "it is over 1 MB".to_owned(),
        Refused::Unread => "it could not be read".to_owned(),
    }
}

type Found = Result<Option<(Shown, String)>, Refused>;

/// Each of `paths` beneath `folder`, as shown and hashed.
fn documents(folder: &Path, paths: &[String]) -> Vec<Found> {
    paths
        .iter()
        .map(|path| {
            let document = read(folder, path)?;
            Ok(document.map(|document| {
                let shown = Shown::new(Some(&document.path), &document.bytes);
                (shown, hash(&document.bytes))
            }))
        })
        .collect()
}

/// The hashes of `found`, in the shape of a step plan's: a refused one reads as unreadable.
fn contents(found: &[Found]) -> Contents {
    std::array::from_fn(|at| match found.get(at) {
        Some(Ok(document)) => document.as_ref().map(|(_, hash)| hash.clone()),
        Some(Err(_)) => Some("unreadable".to_owned()),
        None => None,
    })
}

/// What ask `ask`'s asker attached: its folder, its paths and the hashes it showed.
fn stored(tx: &Transaction, ask: i64) -> rusqlite::Result<Option<(PathBuf, Vec<String>, String)>> {
    tx.query_row(
        "SELECT folder, paths, contents FROM ask_attachments WHERE ask = ?1",
        [ask],
        |row| {
            let paths: String = row.get(1)?;
            Ok((
                PathBuf::from(row.get::<_, String>(0)?),
                serde_json::from_str(&paths).expect("paths are stored as JSON"),
                row.get(2)?,
            ))
        },
    )
    .optional()
}

/// The parts of the plan ask `ask`'s asker attached, if any.
pub(crate) fn files(tx: &Transaction, ask: i64) -> rusqlite::Result<Option<Vec<Shown>>> {
    tx.query_row(
        "SELECT files FROM ask_attachments WHERE ask = ?1",
        [ask],
        |row| row.get::<_, String>(0),
    )
    .optional()
    .map(|files| files.map(|files| serde_json::from_str(&files).expect("plans are stored as JSON")))
}

/// Whether a document ask `ask`'s asker attached changed, appeared or went since the ask showed
/// it. None when its asker attached none. A retired task's ask keeps what it showed.
pub(crate) fn changed(tx: &Transaction, ask: i64) -> rusqlite::Result<Option<bool>> {
    let Some((folder, paths, shown)) = stored(tx, ask)? else {
        return Ok(None);
    };
    let retired: bool = tx.query_row(
        "SELECT coalesce((SELECT retired IS NOT NULL FROM tasks WHERE tasks.id = asks.task), 0)
         FROM asks WHERE id = ?1",
        [ask],
        |row| row.get(0),
    )?;
    let now =
        serde_json::to_string(&contents(&documents(&folder, &paths))).expect("hashes serialize");
    Ok(Some(!retired && now != shown))
}

/// Reads ask `ask`'s attached documents again, as when the ask is asked again: a document Priory
/// now refuses, or that went, is named in the ask's text. False when its asker attached none.
pub(crate) fn again(tx: &Transaction, ask: i64) -> rusqlite::Result<bool> {
    let Some((folder, paths, _)) = stored(tx, ask)? else {
        return Ok(false);
    };
    let found = documents(&folder, &paths);
    let files: Vec<Shown> = found
        .iter()
        .filter_map(|found| Some(found.as_ref().ok()?.as_ref()?.0.clone()))
        .collect();
    let line = |path: &str, why: &str| {
        format!("This ask does not show {path}: {why}. An answer does not check its content.")
    };
    let stale: Vec<String> = paths
        .iter()
        .flat_map(|path| {
            Refused::ALL
                .map(|refused| line(path, &why(refused, &folder)))
                .into_iter()
                .chain([line(path, GONE)])
        })
        .collect();
    let refused = paths
        .iter()
        .zip(&found)
        .filter_map(|(path, found)| match found {
            Ok(Some(_)) => None,
            Ok(None) => Some(line(path, GONE)),
            Err(refused) => Some(line(path, &why(*refused, &folder))),
        })
        .collect();
    say_refused(tx, ask, &stale, refused)?;
    tx.execute(
        "UPDATE ask_attachments SET files = ?2, contents = ?3 WHERE ask = ?1",
        params![
            ask,
            serde_json::to_string(&files).expect("plans serialize"),
            serde_json::to_string(&contents(&found)).expect("hashes serialize"),
        ],
    )?;
    Ok(true)
}

/// Why an attached document that went is not shown.
const GONE: &str = "it is gone";
