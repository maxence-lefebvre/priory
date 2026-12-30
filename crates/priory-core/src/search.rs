pub mod http;

use crate::embed::{Counter, Lazy};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Sender};

/// The most words a TL;DR holds when no tokenizer counts it.
pub const WORDS: usize = 180;

/// How many tasks a search prints when the caller sets no limit.
pub const LIMIT: usize = 10;

/// Reciprocal rank fusion's constant: a match's score is `1 / (K + rank)` in each ranking.
const K: f64 = 60.0;

/// The most matches each ranking hands to the fusion.
const RANKED: usize = 200;

// shortcut: one fixed floor for every model; make it a `[search]` field if a model needs another.
/// The least cosine similarity a task needs to match by vector.
const SIMILAR: f32 = 0.3;

/// The length of `text` and the limit it must stay under, in the unit that limit counts.
struct Measure {
    count: usize,
    limit: usize,
    unit: &'static str,
}

/// Counts `text` against the TL;DR limit: in tokens with the model's tokenizer, else in words.
fn measure(text: &str, counter: Option<&Counter>) -> Measure {
    match counter.and_then(|counter| counter(text)) {
        Some((count, limit)) => Measure {
            count,
            limit,
            unit: "tokens",
        },
        None => Measure {
            count: text.split_whitespace().count(),
            limit: WORDS,
            unit: "words",
        },
    }
}

/// `text` cut to the word limit.
pub fn cut(text: &str) -> String {
    text.split_whitespace()
        .take(WORDS)
        .collect::<Vec<_>>()
        .join(" ")
}

/// `text` cut to the TL;DR limit, word by word.
pub fn fit(text: &str, counter: Option<&Counter>) -> String {
    let mut words: Vec<&str> = text.split_whitespace().collect();
    while !words.is_empty() && {
        let Measure { count, limit, .. } = measure(&words.join(" "), counter);
        count > limit
    } {
        words.pop();
    }
    words.join(" ")
}

/// The factory's token counter for a process that never downloads, such as the CLI.
/// A model whose tokenizer is not downloaded yet counts words.
pub fn counter(db: &Connection, home: &Path) -> Option<Counter> {
    let (name, _) = embedder(db).ok()??;
    crate::embed::counter(&name, home).ok()?
}

/// Sets task `task`'s TL;DR, refusing one over the limit with its count.
pub fn set(
    db: &Connection,
    task: i64,
    text: &str,
    counter: Option<&Counter>,
) -> Result<String, String> {
    write_tldr(db, task, checked(text, counter)?)
}

/// `text` trimmed, or why it cannot be a TL;DR: empty, or over the limit, with its count.
fn checked<'a>(text: &'a str, counter: Option<&Counter>) -> Result<&'a str, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("a TL;DR needs text".to_owned());
    }
    let Measure { count, limit, unit } = measure(text, counter);
    if count > limit {
        return Err(format!(
            "the TL;DR has {count} {unit}, over the limit of {limit}: shorten it"
        ));
    }
    Ok(text)
}

fn write_tldr(db: &Connection, task: i64, text: &str) -> Result<String, String> {
    let changed = db
        .execute(
            "UPDATE tasks SET tldr = ?2 WHERE id = ?1",
            params![task, text],
        )
        .map_err(|error| error.to_string())?;
    if changed == 0 {
        return Err(format!("no task {task}"));
    }
    Ok(format!("task {task} has its TL;DR"))
}

/// Records the factory's embedder, by name, or that embeddings are off. A new embedder forgets the
/// last one's error.
pub fn configure(db: &Connection, name: Option<&str>) -> rusqlite::Result<()> {
    match name {
        Some(name) => db.execute(
            "INSERT INTO embedder (id, name) VALUES (1, ?1)
             ON CONFLICT (id) DO UPDATE SET name = ?1, error = NULL WHERE name IS NOT ?1",
            [name],
        ),
        None => db.execute("DELETE FROM embedder", []),
    }
    .map(drop)
}

/// The factory's embedder and why it is unavailable, if it is; `None` with embeddings off.
pub fn embedder(db: &Connection) -> rusqlite::Result<Option<(String, Option<String>)>> {
    db.query_row("SELECT name, error FROM embedder", [], |row| {
        Ok((row.get(0)?, row.get(1)?))
    })
    .optional()
}

/// Records why the embedder `name` failed, or `None` once it works. Returns whether that changed.
pub fn failed(db: &Connection, name: &str, error: Option<&str>) -> rusqlite::Result<bool> {
    db.execute(
        "UPDATE embedder SET error = ?2 WHERE name = ?1 AND error IS NOT ?2",
        params![name, error],
    )
    .map(|changed| changed > 0)
}

/// Each task whose vector is missing, or was made from another text or by another embedder than
/// `name`, with the text to embed: its TL;DR, else its request's title and opening text.
pub fn stale(db: &Connection, name: &str) -> rusqlite::Result<Vec<(i64, String)>> {
    let mut statement = db.prepare(
        "SELECT task_text.task, tasks.tldr, task_text.title, task_text.request, vectors.text,
           vectors.embedder IS ?1
         FROM task_text JOIN tasks ON tasks.id = task_text.task
         LEFT JOIN vectors ON vectors.task = task_text.task ORDER BY task_text.task",
    )?;
    let rows = statement.query_map([name], |row| {
        let tldr: Option<String> = row.get(1)?;
        let text = match tldr {
            Some(tldr) => tldr,
            None => fallback(&row.get::<_, String>(2)?, &row.get::<_, String>(3)?),
        };
        let current = row.get::<_, Option<String>>(4)?.as_deref() == Some(text.as_str())
            && row.get::<_, bool>(5)?;
        Ok((row.get(0)?, text, current))
    })?;
    let mut stale = Vec::new();
    for row in rows {
        let (task, text, current) = row?;
        if !current && !text.is_empty() {
            stale.push((task, text));
        }
    }
    Ok(stale)
}

/// Stores task `task`'s vector of `text`, made by the embedder `name`.
pub fn store(
    db: &Connection,
    task: i64,
    name: &str,
    text: &str,
    vector: &[f32],
) -> rusqlite::Result<()> {
    let bytes: Vec<u8> = vector
        .iter()
        .flat_map(|value| value.to_le_bytes())
        .collect();
    db.execute(
        "INSERT INTO vectors (task, embedder, text, vector) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT (task) DO UPDATE SET embedder = ?2, text = ?3, vector = ?4",
        params![task, name, text, bytes],
    )
    .map(drop)
}

/// The FTS5 query for a person's words: any of them, each quoted, so no word reads as syntax.
fn any_word(query: &str) -> Option<String> {
    let words: Vec<String> = query
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(|word| format!("\"{word}\""))
        .collect();
    (!words.is_empty()).then(|| words.join(" OR "))
}

const IN_STATES: &str =
    "(json_array_length(?2) = 0 OR tasks.state IN (SELECT value FROM json_each(?2)))";

/// What a search found, and why it compared no vectors when embeddings are on but unavailable.
pub struct Found {
    pub table: String,
    pub unavailable: Option<String>,
}

/// The tasks matching `query`, best first, in `states` when it names any, as a table with a header.
/// With embeddings on, `embedders` turns the query into a vector, and the keyword and vector
/// rankings merge by reciprocal rank fusion. A task whose current text has no vector yet matches by
/// keyword alone.
pub fn search(
    db: &Connection,
    query: &str,
    states: &[String],
    limit: usize,
    embedders: &mut Lazy,
) -> Result<Found, String> {
    let states = serde_json::to_string(states).expect("states serialize");
    let depth = limit.max(RANKED);
    let keyword = match any_word(query) {
        Some(words) => {
            keyword_ranking(db, &words, &states, depth).map_err(|error| error.to_string())?
        }
        None => Vec::new(),
    };
    let (vector, unavailable) = match embedder(db).map_err(|error| error.to_string())? {
        None => (Vec::new(), None),
        Some((_, Some(error))) => (Vec::new(), Some(error)),
        Some((name, None)) => match embedders.embed(&name, query) {
            Ok(query) => (
                vector_ranking(db, &name, &query, &states, depth)
                    .map_err(|error| error.to_string())?,
                None,
            ),
            Err(error) => (Vec::new(), Some(error)),
        },
    };
    let mut scores: HashMap<i64, f64> = HashMap::new();
    for ranking in [&keyword, &vector] {
        for (rank, task) in ranking.iter().enumerate() {
            *scores.entry(*task).or_default() += 1.0 / (K + rank as f64 + 1.0);
        }
    }
    let mut ranked: Vec<(i64, f64)> = scores.into_iter().collect();
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    ranked.truncate(limit);
    let mut table = String::from("task\tkey\tstate\tstep\ttldr\n");
    for (task, _) in ranked {
        let row = db
            .query_row(
                "SELECT tasks.key, tasks.state, tasks.step, tasks.tldr, task_text.title, task_text.request
                 FROM tasks JOIN task_text ON task_text.task = tasks.id WHERE tasks.id = ?1",
                [task],
                |row| {
                    let tldr: Option<String> = row.get(3)?;
                    let shown = match tldr {
                        Some(tldr) => tldr,
                        None => fallback(&row.get::<_, String>(4)?, &row.get::<_, String>(5)?),
                    };
                    let key: String = row.get(0)?;
                    Ok([
                        task.to_string(),
                        crate::listing::visible(&key).into_owned(),
                        row.get(1)?,
                        row.get(2)?,
                        crate::listing::visible(&shown.replace(['\n', '\t'], " ")).into_owned(),
                    ])
                },
            )
            .map_err(|error| error.to_string())?;
        table.push_str(&row.join("\t"));
        table.push('\n');
    }
    Ok(Found { table, unavailable })
}

/// The tasks whose text matches `words`, best bm25 score first.
fn keyword_ranking(
    db: &Connection,
    words: &str,
    states: &str,
    depth: usize,
) -> rusqlite::Result<Vec<i64>> {
    let mut statement = db.prepare(&format!(
        "SELECT tasks.id FROM search JOIN tasks ON tasks.id = search.rowid
         WHERE search MATCH ?1 AND {IN_STATES} ORDER BY bm25(search), tasks.id LIMIT ?3"
    ))?;
    statement
        .query_map(params![words, states, depth as i64], |row| row.get(0))?
        .collect()
}

/// The tasks whose vector by the embedder `name`, of their current text, is similar enough to
/// `query`, most similar first.
fn vector_ranking(
    db: &Connection,
    name: &str,
    query: &[f32],
    states: &str,
    depth: usize,
) -> rusqlite::Result<Vec<i64>> {
    let mut statement = db.prepare(&format!(
        "SELECT tasks.id, vectors.vector, vectors.text, tasks.tldr, task_text.title,
           task_text.request
         FROM vectors JOIN tasks ON tasks.id = vectors.task
         JOIN task_text ON task_text.task = tasks.id
         WHERE vectors.embedder = ?1 AND {IN_STATES}"
    ))?;
    let mut similar: Vec<(i64, f32)> = statement
        .query_map(params![name, states], |row| {
            let current = match row.get::<_, Option<String>>(3)? {
                Some(tldr) => tldr,
                None => fallback(&row.get::<_, String>(4)?, &row.get::<_, String>(5)?),
            };
            let fresh = row.get::<_, String>(2)? == current;
            Ok((row.get::<_, i64>(0)?, row.get::<_, Vec<u8>>(1)?, fresh))
        })?
        .filter_map(|row| {
            let (task, bytes, fresh) = row.ok()?;
            if !fresh {
                return None;
            }
            let vector: Vec<f32> = bytes
                .chunks_exact(4)
                .map(|chunk| f32::from_le_bytes(chunk.try_into().expect("4 bytes")))
                .collect();
            Some((task, cosine(query, &vector)?))
        })
        .filter(|(_, similarity)| *similarity >= SIMILAR)
        .collect();
    similar.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    similar.truncate(depth);
    Ok(similar.into_iter().map(|(task, _)| task).collect())
}

/// The task of the live run with harness session `session`.
fn live(db: &Connection, session: &str) -> Result<i64, String> {
    db.query_row(
        "SELECT task FROM runs WHERE ended IS NULL AND session = ?1",
        [session],
        |row| row.get::<_, i64>(0),
    )
    .optional()
    .map_err(|error| error.to_string())?
    .ok_or_else(|| format!("no live run has session {session}"))
}

fn text(arguments: &Value, name: &str) -> Result<String, String> {
    arguments[name]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| format!("{name} must be a string"))
}

/// The `tldr` tool: sets the TL;DR of the task of the live run with harness session `session`.
pub(crate) fn tldr(
    db: &mut Connection,
    session: &str,
    arguments: &Value,
    counter: Option<&Counter>,
) -> Result<String, String> {
    let at = |error: rusqlite::Error| error.to_string();
    let text = text(arguments, "text")?;
    let text = checked(&text, counter)?;
    let tx = db
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(at)?;
    let done = write_tldr(&tx, live(&tx, session)?, text)?;
    tx.commit().map_err(at)?;
    Ok(done)
}

/// A `search` call, and where its reply goes.
pub(crate) type Asked = (crate::tools::Call, Sender<String>);

/// Starts the thread that answers `search` calls on its own connection `db`, so a slow embedder
/// holds up no other line. It never downloads a model: the embedding thread does.
pub(crate) fn answering(
    db: Connection,
    home: PathBuf,
    env: priory_runtime::script::Env,
) -> Sender<Asked> {
    let (sender, asked) = mpsc::channel::<Asked>();
    priory_runtime::clock::spawn(move || {
        let mut embedder = Lazy::new(&home, false, env);
        for (call, reply) in asked {
            let found = tool(&db, &call.session, &call.arguments, &mut embedder);
            let _ = reply.send(serde_json::to_string(&found).expect("a result serializes"));
        }
    });
    sender
}

/// The `search` tool, for the live run with harness session `session`.
fn tool(
    db: &Connection,
    session: &str,
    arguments: &Value,
    embedder: &mut Lazy,
) -> Result<String, String> {
    live(db, session)?;
    let limit = arguments["limit"].as_u64().map_or(LIMIT, |n| n as usize);
    let states: Vec<String> = arguments["states"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|state| state.as_str().map(str::to_owned))
        .collect();
    let found = search(db, &text(arguments, "query")?, &states, limit, embedder)?;
    Ok(match found.unavailable {
        Some(why) => format!(
            "embeddings are unavailable, so this matched keywords only: {why}\n{}",
            found.table
        ),
        None => found.table,
    })
}

/// The cosine similarity of two vectors of one length, if neither is zero.
fn cosine(a: &[f32], b: &[f32]) -> Option<f32> {
    if a.len() != b.len() {
        return None;
    }
    let dot: f32 = a.iter().zip(b).map(|(x, y)| x * y).sum();
    let norm = |v: &[f32]| v.iter().map(|x| x * x).sum::<f32>().sqrt();
    let norms = norm(a) * norm(b);
    (norms > 0.0).then(|| dot / norms)
}

/// What stands for a task's TL;DR until it has one: its request's title and opening text.
pub(crate) fn fallback(title: &str, request: &str) -> String {
    cut(&format!("{title} {request}"))
}
