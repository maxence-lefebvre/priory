//! The pictures and videos an ask shows: each `![alt](path)` of its question, its text and its plan
//! whose file lies beneath `.priory/` of the asker's folder. Priory reads each one when the ask is
//! asked, under the evidence store's size limit and type check, and serves the bytes it stored
//! then, so a person approves what they saw (docs/daemon/asks.md#pictures-in-an-ask).

use crate::plan::{Refused, read_bounded};
use regex::Regex;
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

mod measure;

/// The most pictures one ask shows.
pub(crate) const MOST: usize = 20;
/// The most bytes one ask's pictures hold together, as a task's evidence.
const ASK_BYTES: u64 = crate::evidence::TASK_BYTES;
/// The folder of the asker's folder that every picture lies beneath.
const FOLDER: &str = ".priory";

/// What a picture is, by its first bytes, or why it is refused.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Kind {
    kind: &'static str,
    media: &'static str,
}

const GIF: Kind = Kind {
    kind: "image",
    media: "image/gif",
};

/// The type of `bytes`: a PNG, JPEG, WebP or GIF image, or an MP4 or WebM video.
fn sniff(bytes: &[u8]) -> Result<Kind, String> {
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return Ok(GIF);
    }
    match crate::evidence::sniff(bytes) {
        Ok(sniffed) if sniffed.kind != "cast" => Ok(Kind {
            kind: sniffed.kind,
            media: sniffed.media,
        }),
        Err(refused) if refused.starts_with("an SVG") => Err(refused),
        _ => Err("it is not a PNG, JPEG, WebP, GIF, MP4 or WebM file".to_owned()),
    }
}

/// A picture as the text names it, and what Priory read of it or why it shows none.
struct Picture {
    path: String,
    alt: String,
    found: Result<Read, String>,
}

/// A picture's bytes and what Priory measured of them.
struct Read {
    sha256: String,
    kind: Kind,
    bytes: Vec<u8>,
    size: Option<(u32, u32)>,
    duration_ms: Option<u64>,
}

/// The pictures an ask shows, read beneath `.priory/` of `folder`.
pub(crate) struct Pictures {
    folder: Option<PathBuf>,
    items: Vec<Picture>,
}

static IMAGE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"!\[([^\]\n]{0,500})\]\(\s*(?:<([^>\n]*)>|([^\s)]*))(?:\s+"[^"\n]*")?\s*\)"#)
        .expect("the image pattern compiles")
});
static FENCE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^ {0,3}(```|~~~)").expect("the fence pattern compiles"));
static SCHEME: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^[A-Za-z][A-Za-z0-9+.-]*:").expect("the scheme pattern compiles")
});

/// Each local picture `texts` name, once each, in the order they name them, as `(alt, path)`. A
/// picture inside a fenced block, an address with a scheme such as `https:`, and one that starts
/// with `//` or `#` are not local.
pub(crate) fn named<'a>(texts: impl IntoIterator<Item = &'a str>) -> Vec<(String, String)> {
    let mut found: Vec<(String, String)> = Vec::new();
    for text in texts {
        let mut fenced = false;
        for line in text.split('\n') {
            if FENCE.is_match(line) {
                fenced = !fenced;
                continue;
            }
            if fenced {
                continue;
            }
            for image in IMAGE.captures_iter(line) {
                let path = image
                    .get(2)
                    .or(image.get(3))
                    .map_or("", |path| path.as_str());
                let local = !path.is_empty()
                    && !SCHEME.is_match(path)
                    && !path.starts_with("//")
                    && !path.starts_with('#');
                if local && !found.iter().any(|(_, seen)| seen == path) {
                    found.push((image[1].to_owned(), path.to_owned()));
                }
            }
        }
    }
    found
}

fn hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Why Priory reads no file for `path`, a path the text names, beneath `.priory/` of `folder`.
fn read_one(folder: &Path, path: &str) -> Result<Read, String> {
    if !path
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || b"._/-".contains(&byte))
    {
        return Err(
            "Priory reads only a path of letters, digits, dots, dashes, underscores and slashes"
                .to_owned(),
        );
    }
    let outside = || {
        format!(
            "it is not a regular file beneath {FOLDER}/ of {}, such as a symlink or a file elsewhere",
            folder.display()
        )
    };
    let root = folder.join(FOLDER);
    match std::fs::symlink_metadata(&root) {
        Ok(listed) if listed.is_dir() => {}
        Ok(_) => return Err(outside()),
        Err(_) => return Err(format!("there is no file {path}")),
    }
    let root = root.canonicalize().map_err(|_| outside())?;
    let file = Path::new(path);
    let file = if file.is_absolute() {
        file.to_path_buf()
    } else {
        folder.join(file)
    };
    let most = crate::evidence::MOST_BYTES;
    let document = match read_bounded(&root, &file, most) {
        Ok(Some(document)) => document,
        Ok(None) => return Err(format!("there is no file {path}")),
        Err(Refused::Outside) => return Err(outside()),
        Err(Refused::Long) => {
            let bytes = std::fs::symlink_metadata(&file).map_or(most + 1, |found| found.len());
            return Err(format!(
                "the file is {:.1} MB, over the limit of 10 MB",
                bytes as f64 / 1_000_000.0
            ));
        }
        Err(Refused::Unread) => return Err("it could not be read".to_owned()),
    };
    let bytes = document.bytes;
    let kind = sniff(&bytes)?;
    Ok(Read {
        sha256: hex(&bytes),
        kind,
        size: (kind.kind == "image")
            .then(|| measure::size(&bytes))
            .flatten(),
        duration_ms: (kind.kind == "video")
            .then(|| measure::duration_ms(&bytes))
            .flatten(),
        bytes,
    })
}

impl Pictures {
    /// Reads each local picture `texts` name, beneath `.priory/` of `folder`.
    pub(crate) fn read<'a>(
        folder: Option<&Path>,
        texts: impl IntoIterator<Item = &'a str>,
    ) -> Self {
        let folder = folder.and_then(|folder| folder.canonicalize().ok());
        let mut weight = 0;
        let items = named(texts)
            .into_iter()
            .enumerate()
            .map(|(at, (alt, path))| {
                let found = match &folder {
                    _ if at >= MOST => Err(format!("an ask shows at most {MOST} pictures")),
                    None => Err("this ask has no folder to read a picture from".to_owned()),
                    Some(folder) => read_one(folder, &path).and_then(|read| {
                        weight += read.bytes.len() as u64;
                        if weight > ASK_BYTES {
                            return Err("it takes the ask's pictures past 50 MB".to_owned());
                        }
                        Ok(read)
                    }),
                };
                Picture { path, alt, found }
            })
            .collect();
        Pictures { folder, items }
    }

    /// What each picture is, for a stored ask to compare with: its hash or why it shows none.
    pub(crate) fn digest(&self) -> Option<String> {
        (!self.items.is_empty()).then(|| {
            self.items
                .iter()
                .map(|item| match &item.found {
                    Ok(read) => format!("{} {}", item.path, read.sha256),
                    Err(why) => format!("{} {why}", item.path),
                })
                .collect::<Vec<_>>()
                .join("\n")
        })
    }

    /// A line for the asker per picture that shows none, naming it and why.
    pub(crate) fn refused(&self) -> Vec<String> {
        self.items
            .iter()
            .filter_map(|item| {
                let why = item.found.as_ref().err()?;
                Some(format!("{} shows no picture: {why}", item.path))
            })
            .collect()
    }

    /// Stores the pictures as the ones ask `ask` shows, in place of any it showed.
    pub(crate) fn store(&self, tx: &Transaction, ask: i64) -> rusqlite::Result<()> {
        tx.execute("DELETE FROM ask_pictures WHERE ask = ?1", [ask])?;
        let folder = self
            .folder
            .as_ref()
            .map(|folder| folder.to_string_lossy().into_owned());
        for (n, item) in self.items.iter().enumerate() {
            let read = item.found.as_ref().ok();
            if let Some(read) = read {
                tx.execute(
                    "INSERT OR IGNORE INTO picture_bytes (sha256, bytes) VALUES (?1, ?2)",
                    params![read.sha256, read.bytes],
                )?;
            }
            tx.execute(
                "INSERT INTO ask_pictures (ask, n, folder, path, alt, sha256, kind, media, bytes,
                   width, height, duration_ms, reason)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
                params![
                    ask,
                    n as i64,
                    folder,
                    item.path,
                    item.alt,
                    read.map(|read| &read.sha256),
                    read.map(|read| read.kind.kind),
                    read.map(|read| read.kind.media),
                    read.map(|read| read.bytes.len() as i64),
                    read.and_then(|read| read.size).map(|size| size.0),
                    read.and_then(|read| read.size).map(|size| size.1),
                    read.and_then(|read| read.duration_ms).map(|ms| ms as i64),
                    item.found.as_ref().err(),
                ],
            )?;
        }
        Ok(())
    }
}

/// The texts ask `ask` shows: its question, its text and each part of its plan.
fn texts(tx: &Transaction, ask: i64) -> rusqlite::Result<Vec<String>> {
    let (question, text): (String, Option<String>) = tx.query_row(
        "SELECT question, text FROM asks WHERE id = ?1",
        [ask],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let mut texts = vec![question];
    texts.extend(text);
    texts.extend(crate::plan::shown_texts(tx, ask)?);
    Ok(texts)
}

/// The folder ask `ask`'s pictures are read beneath: the one they were read beneath, its
/// attached plan's, or its task's worktree.
fn folder(tx: &Transaction, ask: i64) -> rusqlite::Result<Option<PathBuf>> {
    tx.query_row(
        "SELECT coalesce(
           (SELECT folder FROM ask_pictures WHERE ask = ?1 AND folder IS NOT NULL LIMIT 1),
           (SELECT folder FROM ask_attachments WHERE ask = ?1),
           (SELECT tasks.worktree FROM asks JOIN tasks ON tasks.id = asks.task WHERE asks.id = ?1))",
        [ask],
        |row| row.get::<_, Option<String>>(0),
    )
    .map(|folder| folder.map(PathBuf::from))
}

/// Reads the pictures ask `ask` shows now, beneath `.priory/` of `folder`, and stores them as its
/// own. Returns a line per picture that shows none.
pub(crate) fn take(
    tx: &Transaction,
    ask: i64,
    folder: Option<&Path>,
) -> rusqlite::Result<Vec<String>> {
    let texts = texts(tx, ask)?;
    let pictures = Pictures::read(folder, texts.iter().map(String::as_str));
    pictures.store(tx, ask)?;
    Ok(pictures.refused())
}

/// Reads ask `ask`'s pictures again, as when the ask is asked again.
pub(crate) fn again(tx: &Transaction, ask: i64) -> rusqlite::Result<()> {
    let folder = folder(tx, ask)?;
    take(tx, ask, folder.as_deref()).map(drop)
}

/// A stored picture's folder, path, hash and reason.
type Stored = (Option<String>, String, Option<String>, Option<String>);

/// Whether a picture ask `ask` shows changed, appeared or went since the ask was asked. A retired
/// task has no worktree to read, so what it showed stands.
pub(crate) fn changed(tx: &Transaction, ask: i64) -> rusqlite::Result<bool> {
    let stored: Vec<Stored> = tx
        .prepare("SELECT folder, path, sha256, reason FROM ask_pictures WHERE ask = ?1 ORDER BY n")?
        .query_map([ask], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let Some((Some(folder), ..)) = stored.first() else {
        return Ok(false);
    };
    let retired: bool = tx.query_row(
        "SELECT coalesce((SELECT retired IS NOT NULL FROM tasks WHERE tasks.id = asks.task), 0)
         FROM asks WHERE id = ?1",
        [ask],
        |row| row.get(0),
    )?;
    if retired {
        return Ok(false);
    }
    let folder = Path::new(folder);
    let mut weight = 0;
    Ok(stored
        .iter()
        .enumerate()
        .any(|(at, (_, path, sha256, reason))| {
            let now = match at {
                _ if at >= MOST => Err(format!("an ask shows at most {MOST} pictures")),
                _ => read_one(folder, path).and_then(|read| {
                    weight += read.bytes.len() as u64;
                    if weight > ASK_BYTES {
                        return Err("it takes the ask's pictures past 50 MB".to_owned());
                    }
                    Ok(read.sha256)
                }),
            };
            match now {
                Ok(now) => sha256.as_deref() != Some(&*now),
                Err(why) => reason.as_deref() != Some(&*why),
            }
        }))
}

/// The pictures ask `ask` shows, as its listing carries them: each with the address that serves
/// its bytes, or with why it shows none.
pub(crate) fn listed(db: &Connection, ask: i64) -> rusqlite::Result<Value> {
    let rows = db
        .prepare(
            "SELECT n, path, alt, kind, media, bytes, width, height, duration_ms, reason
             FROM ask_pictures WHERE ask = ?1 ORDER BY n",
        )?
        .query_map([ask], |row| {
            let reason: Option<String> = row.get(9)?;
            let n: i64 = row.get(0)?;
            Ok(json!({
                "path": row.get::<_, String>(1)?,
                "alt": row.get::<_, String>(2)?,
                "kind": row.get::<_, Option<String>>(3)?,
                "media": row.get::<_, Option<String>>(4)?,
                "bytes": row.get::<_, Option<i64>>(5)?,
                "width": row.get::<_, Option<i64>>(6)?,
                "height": row.get::<_, Option<i64>>(7)?,
                "duration_ms": row.get::<_, Option<i64>>(8)?,
                "url": reason.is_none().then(|| format!("/api/asks/{ask}/pictures/{n}")),
                "reason": reason,
            }))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(Value::Array(rows))
}

/// The content type a stored picture is served with: one of the types `sniff` accepts.
pub(crate) fn media(stored: &str) -> &'static str {
    const MEDIA: [&str; 6] = [
        "image/png",
        "image/jpeg",
        "image/webp",
        "image/gif",
        "video/mp4",
        "video/webm",
    ];
    MEDIA
        .into_iter()
        .find(|known| *known == stored)
        .unwrap_or("application/octet-stream")
}

/// Picture `n` of ask `ask`: its content type and the bytes stored when the ask was asked.
pub(crate) fn served(
    db: &Connection,
    ask: i64,
    n: i64,
) -> rusqlite::Result<Option<(String, Vec<u8>)>> {
    db.query_row(
        "SELECT ask_pictures.media, picture_bytes.bytes FROM ask_pictures
         JOIN picture_bytes ON picture_bytes.sha256 = ask_pictures.sha256
         WHERE ask_pictures.ask = ?1 AND ask_pictures.n = ?2",
        params![ask, n],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
    .optional()
}

/// Removes the pictures of each ask whose task ended, or whose outside ask was answered or
/// withdrawn, 30 days ago, and every stored file no ask shows.
pub(crate) fn sweep(db: &Connection) -> rusqlite::Result<()> {
    let days = crate::evidence::KEPT_DAYS;
    db.execute(
        &format!(
            "DELETE FROM ask_pictures WHERE ask IN (SELECT asks.id FROM asks
               LEFT JOIN tasks ON tasks.id = asks.task
               WHERE CASE WHEN asks.task IS NULL
                 THEN coalesce(asks.answered, asks.withdrawn_at)
                   < strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-{days} days')
                 ELSE tasks.state IN ('done', 'failed', 'dropped')
                   AND tasks.changed < strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-{days} days') END)"
        ),
        [],
    )?;
    db.execute(
        "DELETE FROM picture_bytes WHERE sha256 NOT IN
           (SELECT sha256 FROM ask_pictures WHERE sha256 IS NOT NULL)",
        [],
    )
    .map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn only_local_pictures_outside_fences_are_named_once() {
        let text = "![Before](.priory/a.png) ![After](<.priory/b.png> \"t\")\n\
                    ![web](https://example.com/x.png) ![proto](//host/x.png) ![anchor](#x)\n\
                    ```\n![fenced](.priory/c.png)\n```\n![again](.priory/a.png) ![](/abs/.priory/d.gif)";
        assert_eq!(
            named([text]),
            [
                ("Before".to_owned(), ".priory/a.png".to_owned()),
                ("After".to_owned(), ".priory/b.png".to_owned()),
                (String::new(), "/abs/.priory/d.gif".to_owned()),
            ]
        );
    }

    #[test]
    fn a_gif_is_a_picture_and_svg_html_and_a_cast_are_refused() {
        assert_eq!(sniff(b"GIF89a\x01\0\x01\0").unwrap(), GIF);
        assert_eq!(sniff(b"\x89PNG\r\n\x1a\n").unwrap().media, "image/png");
        assert!(
            sniff(b"<svg xmlns='http://www.w3.org/2000/svg'/>")
                .unwrap_err()
                .contains("SVG")
        );
        assert!(sniff(b"{\"version\": 2, \"width\": 80, \"height\": 24}\n").is_err());
        assert!(sniff(b"API_KEY=1").unwrap_err().contains("GIF"));
    }

    proptest! {
        #[test]
        fn any_text_names_pictures_without_a_panic(text in r"(!\[[a-z \]]{0,8}\]\(<?[a-z./:# ]{0,12}>?( \x22t\x22)?\)|```|\n|.){0,30}") {
            for (_, path) in named([text.as_str()]) {
                prop_assert!(!path.is_empty() && !SCHEME.is_match(&path) && !path.starts_with("//"));
            }
        }
    }
}
