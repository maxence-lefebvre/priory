//! The pictures and videos an ask shows: each `![alt](path)` of its question, its text and its plan
//! whose file lies beneath `.priory/` of the asker's folder, named from beside its plan, from
//! `.priory/` itself or from that folder. Priory reads each one when the ask is asked, under the evidence store's size
//! limit and type check, and serves the bytes it stored then, so a person approves what they saw
//! (docs/daemon/asks.md#pictures-in-an-ask).

use crate::plan::{Refused, read_bounded};
use regex::Regex;
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

mod measure;

/// The most pictures one ask shows, and one task's asks together, as a task's evidence.
pub(crate) const MOST: usize = crate::evidence::TASK_ITEMS as usize;
/// The most bytes one task's asks' pictures hold together, as a task's evidence.
const TASK_BYTES: u64 = crate::evidence::TASK_BYTES;
/// The folder of the asker's folder that every picture lies beneath.
const FOLDER: &str = ".priory";
/// The reason a row keeps once the sweep dropped its bytes: its hash stays, so an answer still
/// checks against it and an identical ask asked again is not a change.
const NOT_KEPT: &str = "no longer kept";
/// Days an outside ask that nobody answers keeps its pictures' bytes.
pub(crate) const OPEN_DAYS: u32 = 90;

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

/// What a task's pictures already take of its limits: each stored file once, by its hash, with its
/// size. An outside ask has no task, so its own pictures are all it counts.
struct Room {
    held: HashMap<String, u64>,
    whose: &'static str,
}

impl Room {
    fn ask() -> Self {
        Room {
            held: HashMap::new(),
            whose: "ask's",
        }
    }

    /// The files the other asks of ask `ask`'s task show and still keep.
    fn of_task(tx: &Transaction, ask: i64) -> rusqlite::Result<Self> {
        let task: Option<i64> =
            tx.query_row("SELECT task FROM asks WHERE id = ?1", [ask], |row| {
                row.get(0)
            })?;
        Self::held(tx, task, ask)
    }

    /// The files the asks of `task` other than `except` show and still keep.
    fn held(tx: &Transaction, task: Option<i64>, except: i64) -> rusqlite::Result<Self> {
        let held = tx
            .prepare(
                "SELECT DISTINCT shown.sha256, shown.bytes FROM ask_pictures shown
                 JOIN asks other ON other.id = shown.ask
                 WHERE other.task = ?1 AND shown.ask != ?2
                   AND shown.sha256 IS NOT NULL AND shown.reason IS NULL",
            )?
            .query_map(params![task, except], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)? as u64))
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(Room {
            held,
            whose: "task's",
        })
    }

    fn bytes(&self) -> u64 {
        self.held.values().sum()
    }

    /// Why a file of `len` bytes cannot fit, judged from its size alone, before it is read: unless
    /// a file already counted has that size, since an identical file counts once.
    fn refuses(&self, len: u64) -> Option<String> {
        if self.held.values().any(|held| *held == len) {
            return None;
        }
        if self.held.len() >= MOST {
            return Some(self.past_items());
        }
        (self.bytes() + len > TASK_BYTES).then(|| self.past_bytes())
    }

    /// Counts in a file of `len` bytes whose hash is `sha256`, or says which limit it passes.
    fn take(&mut self, sha256: &str, len: u64) -> Result<(), String> {
        if self.held.contains_key(sha256) {
            return Ok(());
        }
        if self.held.len() >= MOST {
            return Err(self.past_items());
        }
        if self.bytes() + len > TASK_BYTES {
            return Err(self.past_bytes());
        }
        self.held.insert(sha256.to_owned(), len);
        Ok(())
    }

    fn past_items(&self) -> String {
        format!("it takes the {} pictures past {MOST}", self.whose)
    }

    fn past_bytes(&self) -> String {
        format!("it takes the {} pictures past 50 MB", self.whose)
    }
}

/// The type of `bytes`, which another runner sent for a picture its post names as `posted`, a
/// `sha256` and a `media`, or why they show none here. `held` is what the copies of the other
/// pictures of the same task, or of the same outside ask, take of the limits.
pub(crate) fn copied(
    bytes: &[u8],
    runner: &str,
    posted: (&str, Option<&str>),
    held: HashMap<String, u64>,
    task: bool,
) -> Result<&'static str, String> {
    let (sha256, media) = posted;
    let len = bytes.len() as u64;
    if len > crate::evidence::MOST_BYTES {
        return Err(format!(
            "the file {runner} sent is {:.1} MB, over the limit of 10 MB",
            len as f64 / 1_000_000.0
        ));
    }
    if hex(bytes) != sha256 {
        eprintln!("priory: the bytes {runner} sent do not match the hash {sha256} it posted");
        return Err(format!(
            "what {runner} sent is not the picture this ask named"
        ));
    }
    let kind = sniff(bytes)?;
    if media.is_some_and(|media| media != kind.media) {
        return Err(format!(
            "the bytes {runner} sent are {}, not the {} it posted",
            kind.media,
            media.unwrap_or_default()
        ));
    }
    let whose = if task { "task's" } else { "ask's" };
    Room { held, whose }.take(sha256, len)?;
    Ok(kind.media)
}

/// Whether `reason` refused a picture by the limits, which other asks move, rather than by its
/// own file: an answer's check skips such a picture.
fn weighed(reason: &str) -> bool {
    reason.starts_with("it takes the ") || reason.starts_with("an ask shows at most ")
}

static IMAGE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"!\[([^\]\n]{0,500})\]\(\s*(?:<([^>\n]*)>|([^\s)]*))(?:\s+"[^"\n]*")?\s*\)"#)
        .expect("the image pattern compiles")
});
// A fence opens after up to three spaces, or after a list item's markers, and closes with a run of
// its own character at least as long, alone on its line.
static OPENS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^ {0,3}(?:(?:[-*+]|\d{1,9}[.)])[ \t]+)*(`{3,}|~{3,})(.*)$")
        .expect("the fence pattern compiles")
});
static CLOSES: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^[ \t]*(`{3,}|~{3,})[ \t]*$").expect("the fence pattern compiles")
});
static SCHEME: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^[A-Za-z][A-Za-z0-9+.-]*:").expect("the scheme pattern compiles")
});

/// A text that names pictures, and the file of the plan it is a part of, if it is one.
#[derive(Clone, Copy)]
pub(crate) struct Text<'a> {
    pub(crate) plan: Option<&'a str>,
    pub(crate) text: &'a str,
}

impl<'a> From<&'a str> for Text<'a> {
    fn from(text: &'a str) -> Self {
        Text { plan: None, text }
    }
}

/// A local picture as a text names it, and the plan file of the first text that names it.
#[derive(Debug, PartialEq)]
pub(crate) struct Named<'a> {
    pub(crate) alt: String,
    pub(crate) path: String,
    pub(crate) plan: Option<&'a str>,
}

/// Each local picture `texts` name, once each, in the order they name them, and at most one past
/// the limit, which stands for the rest. A picture inside a fenced block, an address with a scheme
/// such as `https:`, and one that starts with `//` or `#` are not local.
pub(crate) fn named<'a, T: Into<Text<'a>>>(texts: impl IntoIterator<Item = T>) -> Vec<Named<'a>> {
    let mut found: Vec<Named<'a>> = Vec::new();
    for Text { plan, text } in texts.into_iter().map(Into::into) {
        // The open fence's character and length.
        let mut fence: Option<(u8, usize)> = None;
        for line in text.split('\n') {
            match fence {
                Some((mark, length)) => {
                    if let Some(closing) = CLOSES.captures(line)
                        && closing[1].as_bytes()[0] == mark
                        && closing[1].len() >= length
                    {
                        fence = None;
                    }
                    continue;
                }
                None => {
                    if let Some(opening) = OPENS.captures(line) {
                        let run = &opening[1];
                        // A backtick fence's info string holds no backtick: such a line is code.
                        if !(run.starts_with('`') && opening[2].contains('`')) {
                            fence = Some((run.as_bytes()[0], run.len()));
                            continue;
                        }
                    }
                }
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
                if local && !found.iter().any(|seen| seen.path == path) {
                    found.push(Named {
                        alt: image[1].to_owned(),
                        path: path.to_owned(),
                        plan,
                    });
                    if found.len() > MOST {
                        return found;
                    }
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

/// The start of the reason a release before this one stored for a file outside `.priory/`.
const OLD_OUTSIDE: &str = "it is not a regular file beneath .priory/ of ";

/// Why one place holds no picture.
enum Why {
    Missing,
    Outside,
    /// Refused by the limits a task's pictures share: no other place is tried.
    Weighed(String),
    Other(String),
}

/// The folder beneath `folder` that holds `plan`, such as `.priory/shots`, when it is in `.priory/`.
fn beside(folder: &Path, plan: Option<&str>) -> Option<PathBuf> {
    let dir = Path::new(plan?).parent()?.strip_prefix(folder).ok()?;
    let plain = dir
        .components()
        .all(|part| matches!(part, std::path::Component::Normal(_)));
    (plain && dir.starts_with(FOLDER)).then(|| dir.to_path_buf())
}

/// Reads `path`, a path a text names, beneath `.priory/` of `folder`, a canonical folder, or says
/// why it shows none. A relative path is read from the folder of `plan`, the plan the text is a
/// part of, when it lies in `.priory/`, then from `.priory/`, then from `folder`: the first that
/// shows wins. A path that starts with `.priory/` is read from `folder` only. `room`, when given,
/// refuses a file its size alone takes past the limits, before it is read.
fn read_one(
    folder: &Path,
    path: &str,
    plan: Option<&str>,
    room: Option<&Room>,
) -> Result<Read, String> {
    let file = Path::new(path);
    let dir = beside(folder, plan).unwrap_or_else(|| PathBuf::from(FOLDER));
    let mut places = vec![folder.join(file)];
    if !file.is_absolute() && !file.starts_with(FOLDER) {
        places.splice(
            0..0,
            [folder.join(&dir).join(file), folder.join(FOLDER).join(file)],
        );
        places.dedup();
    }
    let home = format!("{}/", dir.display());
    read_first(folder, path, &places, &home, room)
}

/// Reads `path` as a release before this one did: from `folder`, or from `.priory/` when `folder`
/// has no such file. An answer to an ask that release stored still checks against it.
fn read_old(folder: &Path, path: &str) -> Result<Read, String> {
    let file = Path::new(path);
    let from_folder = folder.join(file);
    let place = match std::fs::symlink_metadata(&from_folder).is_err() && !file.starts_with(FOLDER)
    {
        true => folder.join(FOLDER).join(file),
        false => from_folder,
    };
    read_first(folder, path, &[place], &format!("{FOLDER}/"), None)
}

/// The first of `places` that shows a picture, or why none does: the first refused place, else
/// that there is no file. `home` is the folder the reason tells the asker to put it in.
fn read_first(
    folder: &Path,
    path: &str,
    places: &[PathBuf],
    home: &str,
    room: Option<&Room>,
) -> Result<Read, String> {
    if !path
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || b"._/-".contains(&byte))
    {
        return Err(
            "Priory reads only a path of letters, digits, dots, dashes, underscores and slashes"
                .to_owned(),
        );
    }
    let root = folder.join(FOLDER);
    let opened = match std::fs::symlink_metadata(&root) {
        Err(_) => Err(Why::Missing),
        Ok(listed) if !listed.is_dir() => Err(Why::Outside),
        // `.priory` may turn into a link after the check above: its canonical path must be itself.
        Ok(_) if root.canonicalize().ok().as_deref() != Some(&*root) => Err(Why::Outside),
        Ok(_) => Ok(()),
    };
    let refused = match opened {
        Err(why) => why,
        Ok(()) => {
            let mut first = None;
            for place in places {
                match read_at(&root, place, room) {
                    Ok(read) => return Ok(read),
                    Err(Why::Weighed(why)) => return Err(why),
                    Err(Why::Missing) => {}
                    Err(why) => {
                        first.get_or_insert(why);
                    }
                }
            }
            first.unwrap_or(Why::Missing)
        }
    };
    let named_from_folder = Path::new(path).is_absolute() || Path::new(path).starts_with(FOLDER);
    Err(match refused {
        Why::Missing if named_from_folder => format!("there is no file {path}"),
        Why::Missing => format!("there is no file {path} in {home}"),
        Why::Outside => {
            format!("put the file itself in {home}, not a symlink or a file outside {FOLDER}/")
        }
        Why::Weighed(why) | Why::Other(why) => why,
    })
}

/// The picture at `file`, if it is a regular file beneath `root` within the limits.
fn read_at(root: &Path, file: &Path, room: Option<&Room>) -> Result<Read, Why> {
    let most = crate::evidence::MOST_BYTES;
    let over = |bytes: u64| {
        Why::Other(format!(
            "the file is {:.1} MB, over the limit of 10 MB",
            bytes as f64 / 1_000_000.0
        ))
    };
    if let Ok(listed) = std::fs::symlink_metadata(file)
        && listed.is_file()
    {
        if listed.len() > most {
            return Err(over(listed.len()));
        }
        if let Some(why) = room.and_then(|room| room.refuses(listed.len())) {
            return Err(Why::Weighed(why));
        }
    }
    let document = match read_bounded(root, file, most) {
        Ok(Some(document)) => document,
        Ok(None) => return Err(Why::Missing),
        Err(Refused::Outside) => return Err(Why::Outside),
        Err(Refused::Long) => {
            return Err(over(
                std::fs::symlink_metadata(file).map_or(most + 1, |found| found.len()),
            ));
        }
        Err(Refused::Unread) => return Err(Why::Other("it could not be read".to_owned())),
    };
    let bytes = document.bytes;
    let kind = sniff(&bytes).map_err(Why::Other)?;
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
    /// Reads each local picture `texts` name, beneath `.priory/` of `folder`, for an outside ask,
    /// which has no task: its own pictures are all its limits count.
    pub(crate) fn read<'a>(
        folder: Option<&Path>,
        texts: impl IntoIterator<Item = Text<'a>>,
    ) -> Self {
        Self::read_in(folder, texts, Room::ask())
    }

    /// Reads each local picture `texts` name, beneath `.priory/` of `folder`, for an ask of `task`
    /// not stored yet, within what the task's asks leave of the limits.
    pub(crate) fn read_for_task<'a>(
        tx: &Transaction,
        task: i64,
        folder: Option<&Path>,
        texts: impl IntoIterator<Item = Text<'a>>,
    ) -> rusqlite::Result<Self> {
        Ok(Self::read_in(folder, texts, Room::held(tx, Some(task), 0)?))
    }

    fn read_in<'a>(
        folder: Option<&Path>,
        texts: impl IntoIterator<Item = Text<'a>>,
        mut room: Room,
    ) -> Self {
        let folder = folder.and_then(|folder| folder.canonicalize().ok());
        let items = named(texts)
            .into_iter()
            .enumerate()
            .map(|(at, Named { alt, path, plan })| {
                let found = match &folder {
                    _ if at >= MOST => Err(format!(
                        "an ask shows at most {MOST} pictures, so this one and the rest are not shown"
                    )),
                    None => Err("this ask has no folder to read a picture from".to_owned()),
                    Some(folder) => read_one(folder, &path, plan, Some(&room))
                        .and_then(|read| {
                            room.take(&read.sha256, read.bytes.len() as u64)
                                .map(|()| read)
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

    /// A line per picture its own file keeps from showing, which the asker can fix: none when
    /// there is no folder to read from, and none for a picture only the shared limits refuse.
    pub(crate) fn unfit(&self) -> Vec<String> {
        if self.folder.is_none() {
            return Vec::new();
        }
        self.items
            .iter()
            .filter_map(|item| {
                let why = item.found.as_ref().err().filter(|why| !weighed(why))?;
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

/// The texts ask `ask` shows: its question, its text and each part of its plan, with the plan
/// file of each part that has one.
fn texts(tx: &Transaction, ask: i64) -> rusqlite::Result<Vec<(Option<String>, String)>> {
    let (question, text): (String, Option<String>) = tx.query_row(
        "SELECT question, text FROM asks WHERE id = ?1",
        [ask],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let mut texts = vec![(None, question)];
    texts.extend(text.map(|text| (None, text)));
    texts.extend(crate::plan::shown_texts(tx, ask)?);
    Ok(texts)
}

fn text((plan, text): &(Option<String>, String)) -> Text<'_> {
    Text {
        plan: plan.as_deref(),
        text,
    }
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

/// Reads the pictures ask `ask` shows now, beneath `.priory/` of `folder`, within what its task's
/// other asks leave of the limits, and stores them as its own. Returns a line per picture that
/// shows none.
pub(crate) fn take(
    tx: &Transaction,
    ask: i64,
    folder: Option<&Path>,
) -> rusqlite::Result<Vec<String>> {
    let texts = texts(tx, ask)?;
    let room = Room::of_task(tx, ask)?;
    let pictures = Pictures::read_in(folder, texts.iter().map(text), room);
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

/// Whether a picture ask `ask` shows changed, appeared or went since the ask was asked. A picture
/// that showed none and still shows none is no change, whatever the reason. A picture the limits
/// refused is not compared, since other asks move them. A retired task has no worktree
/// to read, so what it showed stands.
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
    let texts = texts(tx, ask)?;
    let named = named(texts.iter().map(text));
    Ok(stored.iter().any(|(_, path, sha256, reason)| {
        if sha256.is_none() && reason.as_deref().is_some_and(weighed) {
            return false;
        }
        let shows = |read: Result<Read, String>| match (read, sha256) {
            (Ok(now), Some(sha256)) => now.sha256 == *sha256,
            (Err(_), None) => true,
            _ => false,
        };
        let plan = named
            .iter()
            .find(|named| named.path == *path)
            .and_then(|named| named.plan);
        if shows(read_one(folder, path, plan, None)) {
            return false;
        }
        // A row a release before this one stored keeps its answer when it read the same file.
        let old = sha256.is_some()
            || reason
                .as_deref()
                .is_some_and(|why| why.starts_with(OLD_OUTSIDE));
        !(old && shows(read_old(folder, path)))
    }))
}

/// The pictures ask `ask` shows, as its listing carries them: each with the address that serves
/// its bytes, which names their hash, or with why it shows none.
pub(crate) fn listed(db: &Connection, ask: i64) -> rusqlite::Result<Value> {
    let rows = db
        .prepare(
            "SELECT n, path, alt, kind, media, bytes, width, height, duration_ms, reason, sha256
             FROM ask_pictures WHERE ask = ?1 ORDER BY n",
        )?
        .query_map([ask], |row| {
            let reason: Option<String> = row.get(9)?;
            let sha256: Option<String> = row.get(10)?;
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
                "url": sha256
                    .filter(|_| reason.is_none())
                    .map(|sha256| format!("/api/asks/{ask}/pictures/{n}?v={sha256}")),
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

/// Picture `n` of ask `ask`, when its hash is `sha256`: its content type and the bytes stored when
/// the ask was asked.
pub(crate) fn served(
    db: &Connection,
    ask: i64,
    n: i64,
    sha256: &str,
) -> rusqlite::Result<Option<(String, Vec<u8>)>> {
    db.query_row(
        "SELECT ask_pictures.media, picture_bytes.bytes FROM ask_pictures
         JOIN picture_bytes ON picture_bytes.sha256 = ask_pictures.sha256
         WHERE ask_pictures.ask = ?1 AND ask_pictures.n = ?2 AND ask_pictures.sha256 = ?3
           AND ask_pictures.reason IS NULL",
        params![ask, n, sha256],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
    .optional()
}

/// Drops the bytes of each ask closed 30 days ago, or whose task ended then, and of each outside
/// ask still open after 90 days. The rows stay, with their hashes and the reason "no longer kept",
/// so an answer still checks against them. A stored file no kept row shows goes.
pub(crate) fn sweep(db: &Connection) -> rusqlite::Result<()> {
    let days = crate::evidence::KEPT_DAYS;
    let ago = |days: u32| format!("strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-{days} days')");
    db.execute(
        &format!(
            "UPDATE ask_pictures SET reason = ?1 WHERE sha256 IS NOT NULL AND reason IS NULL
               AND ask IN (SELECT asks.id FROM asks LEFT JOIN tasks ON tasks.id = asks.task
                 WHERE coalesce(asks.answered, asks.withdrawn_at) < {closed}
                   OR (tasks.state IN ('done', 'failed', 'dropped') AND tasks.changed < {closed})
                   OR (asks.task IS NULL AND asks.answered IS NULL AND asks.withdrawn_at IS NULL
                     AND asks.created < {open}))",
            closed = ago(days),
            open = ago(OPEN_DAYS),
        ),
        [NOT_KEPT],
    )?;
    db.execute(
        "DELETE FROM picture_bytes WHERE sha256 NOT IN
           (SELECT sha256 FROM ask_pictures WHERE sha256 IS NOT NULL AND reason IS NULL)",
        [],
    )
    .map(drop)
}

#[cfg(test)]
mod limits_tests;
#[cfg(test)]
mod refusals_tests;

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
            named([text])
                .into_iter()
                .map(|named| (named.alt, named.path))
                .collect::<Vec<_>>(),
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
            for Named { path, .. } in named([text.as_str()]) {
                prop_assert!(!path.is_empty() && !SCHEME.is_match(&path) && !path.starts_with("//"));
            }
        }
    }
}
