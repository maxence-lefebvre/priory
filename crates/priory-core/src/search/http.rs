//! `GET /api/search`: the tasks, abbots, runbooks and workflows a person's words name, best first,
//! quick enough to ask on each keystroke.

use rusqlite::{Connection, ErrorCode, OptionalExtension, params};
use serde_json::{Value, json};
use std::time::Duration;

/// The most characters `q` holds.
pub const QUERY_CHARS: usize = 200;

/// The most words of `q` the index is asked for; the rest are left out.
pub const WORDS: usize = 8;

/// How many tasks a search returns when it sets no `limit`, and the most it may ask for.
pub const LIMIT: usize = 20;
pub const MOST: usize = 50;

/// The most abbots, runbooks and workflows each, after the tasks.
const OTHERS: usize = 5;

/// The most index rows one search reads.
const RANKED: usize = 200;

/// The longest a search may run before it answers `503`.
pub const BUDGET: Duration = Duration::from_millis(200);

/// How many SQLite instructions run between two looks at the clock.
const STEPS: i32 = 1_000;

/// The marks `snippet` puts around a match, from Unicode's private use area.
const OPEN: char = '\u{E000}';
const CLOSE: char = '\u{E001}';

/// A search a person asked for: its text, its words in lower case, and how many tasks it wants.
#[derive(Debug)]
pub struct Asked {
    text: String,
    words: Vec<String>,
    limit: usize,
}

impl Asked {
    /// Reads `q=TEXT` and an optional `limit=N`, each percent-encoded and given once.
    pub fn of(query: &str) -> Result<Asked, String> {
        let (mut text, mut limit) = (None, None);
        for pair in query.split('&').filter(|pair| !pair.is_empty()) {
            let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
            let slot = match name {
                "q" => &mut text,
                "limit" => &mut limit,
                _ => return Err("search takes q and limit only".to_owned()),
            };
            let value = crate::serve::decode(value)
                .ok_or_else(|| format!("{name} is not percent-encoded UTF-8"))?;
            if slot.replace(value).is_some() {
                return Err(format!("{name} is given twice"));
            }
        }
        let text = text
            .ok_or_else(|| "search needs q".to_owned())?
            .trim()
            .to_owned();
        if !(1..=QUERY_CHARS).contains(&text.chars().count()) {
            return Err(format!("q must hold 1 to {QUERY_CHARS} characters"));
        }
        let limit = match limit {
            None => LIMIT,
            Some(limit) => limit
                .parse()
                .ok()
                .filter(|limit| (1..=MOST).contains(limit))
                .ok_or_else(|| format!("limit must be 1 to {MOST}"))?,
        };
        let words = text
            .split(|c: char| !c.is_alphanumeric())
            .filter(|word| !word.is_empty())
            .take(WORDS)
            .map(str::to_lowercase)
            .collect();
        Ok(Asked { text, words, limit })
    }

    /// The FTS5 query for the words joined by `joiner`, each quoted, the last one a prefix.
    fn matching(&self, joiner: &str) -> Option<String> {
        let (last, rest) = self.words.split_last()?;
        let mut terms: Vec<String> = rest.iter().map(|word| format!("\"{word}\"")).collect();
        terms.push(format!("\"{last}\"*"));
        Some(terms.join(joiner))
    }

    /// The number a `#212` or `212` names.
    fn number(&self) -> Option<i64> {
        let digits = self.text.strip_prefix('#').unwrap_or(&self.text);
        digits
            .bytes()
            .all(|byte| byte.is_ascii_digit())
            .then(|| digits.parse().ok())
            .flatten()
    }
}

/// What a search found no time for, or could not read.
#[derive(Debug)]
pub enum Refused {
    Slow,
    Failed(String),
}

/// The abbots and workflows of the factory, which the server holds in memory.
pub struct Names {
    /// Each abbot's id and name.
    pub abbots: Vec<(String, String)>,
    pub workflows: Vec<String>,
}

/// Searches within [`BUDGET`]: the tasks whose key the text names first, then those the index
/// ranks, then the abbots, runbooks and workflows whose names hold every word.
pub fn search(db: &Connection, asked: &Asked, names: &Names) -> Result<Value, Refused> {
    let deadline = priory_runtime::clock::stopwatch() + BUDGET;
    let failed = |error: rusqlite::Error| match error.sqlite_error_code() {
        Some(ErrorCode::OperationInterrupted) => Refused::Slow,
        _ => Refused::Failed(error.to_string()),
    };
    db.progress_handler(
        STEPS,
        Some(move || priory_runtime::clock::stopwatch() > deadline),
    )
    .map_err(failed)?;
    let found = found(db, asked, names);
    db.progress_handler(0, None::<fn() -> bool>)
        .map_err(failed)?;
    found.map_err(failed)
}

fn found(db: &Connection, asked: &Asked, names: &Names) -> rusqlite::Result<Value> {
    let mut hits = keyed(db, asked)?;
    let wanted = (asked.limit + hits.len()).min(RANKED);
    let mut matched = None;
    for joiner in [" AND ", " OR "] {
        let Some(query) = asked.matching(joiner) else {
            break;
        };
        let ranked = indexed(db, &query, wanted)?;
        if !ranked.is_empty() {
            let new: Vec<i64> = ranked
                .into_iter()
                .filter(|task| !hits.contains(task))
                .collect();
            hits.extend(new);
            matched = Some(query);
            break;
        }
        if asked.words.len() < 2 {
            break;
        }
    }
    hits.truncate(asked.limit);
    let mut results = Vec::new();
    let mut statement = db.prepare_cached(&format!(
        "SELECT tasks.key, tasks.state, tasks.changed, {} FROM tasks WHERE tasks.id = ?1",
        crate::listing::TITLE
    ))?;
    for task in hits {
        let passage = match &matched {
            Some(query) => passage(db, query, task)?,
            None => Vec::new(),
        };
        let (key, state, at, title) = statement.query_row([task], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<String>>(2)?,
                row.get::<_, Option<String>>(3)?,
            ))
        })?;
        results.push(json!({
            "kind": "task", "task": task, "key": key, "title": title, "state": state,
            "passage": passage, "at": at, "href": format!("/tasks/{task}"),
        }));
    }
    if !results.is_empty() {
        // A search answers within BUDGET, so its turns name no queue place: that sorts the queue.
        crate::turn::attach_unplaced(db, &mut results, "task")?;
    }
    let room = asked.limit.saturating_sub(results.len());
    results.extend(mirrored(db, asked, room)?);
    results.extend(others(db, asked, names)?);
    Ok(json!({ "results": results }))
}

/// The tasks whose key the text names, best first: the whole key in any case and spacing, the
/// key's number or the task's id, then the keys the text starts. Newer tasks first within each.
fn keyed(db: &Connection, asked: &Asked) -> rusqlite::Result<Vec<i64>> {
    let squeezed: String = squeeze(&asked.text).collect();
    let number = asked.number();
    let mut statement = db.prepare_cached("SELECT id, key FROM tasks")?;
    let mut rows = statement.query([])?;
    let mut ranked: Vec<(u8, i64)> = Vec::new();
    while let Some(row) = rows.next()? {
        let task: i64 = row.get(0)?;
        let key = row.get_ref(1)?.as_str()?;
        let readable = key.split_once(':').map_or(key, |(_, rest)| rest);
        let mut key = squeeze(readable);
        let starts = squeezed.chars().all(|c| key.next() == Some(c));
        let rank = if !squeezed.is_empty() && starts && key.next().is_none() {
            0
        } else if number.is_some() && number == trailing_number(readable) {
            1
        } else if number == Some(task) {
            2
        } else if squeezed.chars().nth(1).is_some() && starts {
            3
        } else {
            continue;
        };
        ranked.push((rank, task));
    }
    ranked.sort_by_key(|&(rank, task)| (rank, std::cmp::Reverse(task)));
    Ok(ranked.into_iter().map(|(_, task)| task).collect())
}

/// Other runners' tasks, from their newest posts, whose key names the text or whose key and title
/// hold every word, newest post first, at most `room`. Each opens its page on this machine.
fn mirrored(db: &Connection, asked: &Asked, room: usize) -> rusqlite::Result<Vec<Value>> {
    if room == 0 || asked.words.is_empty() {
        return Ok(Vec::new());
    }
    let squeezed: String = squeeze(&asked.text).collect();
    let mut statement = db.prepare_cached(
        "SELECT runner, key, coalesce(json_extract(data, '$.tldr'),
           json_extract(data, '$.brief.title')), json_extract(data, '$.state'),
           json_extract(data, '$.since')
         FROM remote_task_posts ORDER BY version DESC",
    )?;
    let mut rows = statement.query([])?;
    let mut found = Vec::new();
    while let Some(row) = rows.next()?
        && found.len() < room
    {
        let (runner, key): (String, String) = (row.get(0)?, row.get(1)?);
        let title: Option<String> = row.get(2)?;
        let readable = key.split_once(':').map_or(key.as_str(), |(_, rest)| rest);
        let named = format!("{key} {}", title.as_deref().unwrap_or_default()).to_lowercase();
        let keyed = !squeezed.is_empty() && squeeze(readable).collect::<String>() == squeezed;
        if !keyed && !asked.words.iter().all(|word| named.contains(word.as_str())) {
            continue;
        }
        let href = format!("/tasks/{runner}:{}", component(&key));
        let title = title.unwrap_or_else(|| readable.to_owned());
        found.push(json!({
            "kind": "task", "task": null, "runner": runner, "key": key, "title": title,
            "state": row.get::<_, Option<String>>(3)?, "passage": [],
            "at": row.get::<_, Option<String>>(4)?, "href": href,
        }));
    }
    Ok(found)
}

/// `text` as JavaScript's `encodeURIComponent` writes it, so a key's address matches the page's.
fn component(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' => out.push(byte as char),
            b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')' => out.push(byte as char),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// `text`'s letters and digits in lower case: `ENG-212` and `eng 212` are both `eng212`.
fn squeeze(text: &str) -> impl Iterator<Item = char> + '_ {
    text.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
}

/// The number that ends a key after a `-` or `#`, as `212` ends `ENG-212` and `owner/repo#212`.
fn trailing_number(key: &str) -> Option<i64> {
    let start = key.trim_end_matches(|c: char| c.is_ascii_digit()).len();
    key[..start]
        .ends_with(['-', '#'])
        .then(|| key[start..].parse().ok())
        .flatten()
}

/// The `wanted` tasks the index ranks best for `query`.
fn indexed(db: &Connection, query: &str, wanted: usize) -> rusqlite::Result<Vec<i64>> {
    let mut statement = db.prepare_cached(
        "SELECT rowid FROM typeahead WHERE typeahead MATCH ?1 ORDER BY bm25(typeahead), rowid LIMIT ?2",
    )?;
    statement
        .query_map(params![query, wanted as i64], |row| row.get(0))?
        .collect()
}

/// Task `task`'s best passage for `query`, or none when the index matched it by key alone. Asked
/// per kept task, since `snippet` in the ranking would mark every match before the sort.
fn passage(db: &Connection, query: &str, task: i64) -> rusqlite::Result<Vec<Value>> {
    let mut statement = db.prepare_cached(
        "SELECT snippet(typeahead, -1, ?3, ?4, '…', 16) FROM typeahead
         WHERE typeahead MATCH ?1 AND rowid = ?2",
    )?;
    let marked = statement
        .query_row(
            params![query, task, OPEN.to_string(), CLOSE.to_string()],
            |row| row.get::<_, String>(0),
        )
        .optional()?;
    Ok(marked.map_or_else(Vec::new, |marked| spans(&marked)))
}

/// A passage marked by `snippet` as spans of `text`, each saying whether it is a match.
fn spans(marked: &str) -> Vec<Value> {
    let mut spans = Vec::new();
    let mut text = String::new();
    let mut push = |text: &mut String, matched: bool| {
        if !text.is_empty() {
            spans.push(json!({ "text": std::mem::take(text), "match": matched }));
        }
    };
    for c in marked.chars() {
        match c {
            OPEN => push(&mut text, false),
            CLOSE => push(&mut text, true),
            '\n' | '\r' | '\t' => text.push(' '),
            c => text.push(c),
        }
    }
    push(&mut text, false);
    spans
}

/// The abbots, open runbooks and workflows whose id or name holds every word, [`OTHERS`] of each.
fn others(db: &Connection, asked: &Asked, names: &Names) -> rusqlite::Result<Vec<Value>> {
    let runbooks: Vec<(String, String)> = db
        .prepare_cached(
            "SELECT key, title FROM runbooks WHERE closed IS NULL ORDER BY opened, key",
        )?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let holds = |id: &str, title: &str| {
        let named = format!("{id} {title}").to_lowercase();
        !asked.words.is_empty() && asked.words.iter().all(|word| named.contains(word.as_str()))
    };
    let named = |kind: &str, id: &str, title: &str, href: String| json!({ "kind": kind, "id": id, "title": title, "href": href });
    let abbots = names.abbots.iter().filter(|(id, name)| holds(id, name));
    let abbots = abbots
        .take(OTHERS)
        .map(|(id, name)| named("abbot", id, name, format!("/abbots/{id}")));
    let runbooks = runbooks.iter().filter(|(key, title)| holds(key, title));
    let runbooks = runbooks.take(OTHERS).map(|(key, title)| {
        let slug = key.strip_prefix("runbook:").unwrap_or(key);
        named("runbook", key, title, format!("/runbooks/{slug}"))
    });
    let workflows = names.workflows.iter().filter(|name| holds(name, name));
    // The anchor the Flows page gives a workflow's section: ASCII word characters and `-` kept.
    let workflows = workflows.take(OTHERS).map(|name| {
        let anchor: String = name
            .chars()
            .map(|c| match c {
                'a'..='z' | 'A'..='Z' | '0'..='9' | '_' | '-' => c,
                _ => '_',
            })
            .collect();
        named("workflow", name, name, format!("/workflow#flow-{anchor}"))
    });
    Ok(abbots.chain(runbooks).chain(workflows).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn index() -> Connection {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE VIRTUAL TABLE typeahead USING fts5 (title, request, tldr, results,
               tokenize = 'porter unicode61', prefix = '1 2 3');
             INSERT INTO typeahead (rowid, title, request, tldr, results)
               VALUES (1, 'Export invoices', 'as PDF \"quoted\" NEAR(a b)', '', '');",
        )
        .unwrap();
        db
    }

    #[test]
    fn a_prefix_of_the_last_word_matches_and_its_match_is_marked() {
        let db = index();
        let asked = Asked::of("q=export%20invo").unwrap();
        let query = asked.matching(" AND ").unwrap();
        assert_eq!(indexed(&db, &query, 10).unwrap(), [1]);
        let passage = passage(&db, &query, 1).unwrap();
        let matched: Vec<&Value> = passage
            .iter()
            .filter(|span| span["match"] == true)
            .collect();
        assert_eq!(
            matched,
            [
                &json!({"text": "Export", "match": true}),
                &json!({"text": "invoices", "match": true})
            ]
        );
    }

    #[test]
    fn every_usual_form_of_a_key_reads_as_that_key() {
        for (key, typed) in [
            ("ENG-212", "eng212"),
            ("ENG-212", "ENG-212"),
            ("owner/repo#212", "owner/repo#212"),
        ] {
            let asked = Asked::of(&format!("q={typed}")).unwrap();
            assert!(squeeze(key).eq(squeeze(&asked.text)));
        }
        assert_eq!(Asked::of("q=%23212").unwrap().number(), Some(212));
        assert_eq!(trailing_number("owner/repo#212"), Some(212));
        assert_eq!(trailing_number("ENG-212"), Some(212));
        assert_eq!(trailing_number("v2"), None);
    }

    #[test]
    fn another_runners_task_matches_by_its_key_or_title_and_opens_its_page_here() {
        let db = crate::state::memory();
        for (key, version, tldr) in [
            ("github:owner/repo#212", 2, "Retry failed invoice emails"),
            ("cli:9", 1, "Export reports"),
        ] {
            let data = json!({ "tldr": tldr, "state": "running", "since": "2026-12-28T10:00:00Z" });
            db.execute(
                "INSERT INTO remote_task_posts (runner, key, version, data) VALUES ('a', ?1, ?2, ?3)",
                params![key, version, data.to_string()],
            )
            .unwrap();
        }
        let titled = |query: &str| -> Vec<Value> {
            let asked = Asked::of(query).unwrap();
            mirrored(&db, &asked, 5)
                .unwrap()
                .iter()
                .map(|hit| hit["title"].clone())
                .collect()
        };
        assert_eq!(
            titled("q=invoice%20retry"),
            [json!("Retry failed invoice emails")]
        );
        assert_eq!(
            titled("q=owner%2Frepo%23212"),
            [json!("Retry failed invoice emails")]
        );
        assert_eq!(titled("q=shipping"), Vec::<Value>::new());
        let asked = Asked::of("q=export").unwrap();
        let hit = &mirrored(&db, &asked, 5).unwrap()[0];
        assert_eq!(hit["href"], "/tasks/a:cli%3A9");
        assert_eq!(hit["runner"], "a");
        assert_eq!(hit["task"], Value::Null);
        assert!(mirrored(&db, &asked, 0).unwrap().is_empty());
    }

    proptest! {
        #[test]
        fn any_query_parses_or_refuses_and_its_match_never_errors(query in any::<String>()) {
            let db = index();
            let encoded: String = query.bytes().map(|byte| format!("%{byte:02X}")).collect();
            for query in [query.clone(), format!("q={query}"), format!("q={encoded}")] {
                if let Ok(asked) = Asked::of(&query) {
                    prop_assert!(asked.words.len() <= WORDS);
                    for joiner in [" AND ", " OR "] {
                        if let Some(matching) = asked.matching(joiner) {
                            prop_assert!(indexed(&db, &matching, 10).is_ok(), "{matching}");
                        }
                    }
                }
            }
        }
    }
}
